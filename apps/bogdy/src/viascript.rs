//! Durkz-AMD: a game run started without the start script (a launcher's
//! custom runner that names `durkz-amd.exe` itself) goes through the
//! package's own `scripts\PLAY_AMD.ps1` once, so it gets the same start as
//! the script's: the AMD environment of `ENV_AMD.ps1` (frame generation's
//! colour without the interface and pacing, card memory target, the wave
//! size the prepared pipelines were made with), the output size of the
//! settings file, a log of its own and the safety net after a GPU hang.
//!
//! The script marks the engine it starts (`DURKZ_VIA_SCRIPT`), so this is
//! done once. `DURKZ_DIRECT=1` runs as asked, without the script. Where the
//! script or PowerShell 7 is not there, the run goes on as asked.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The engine started by the start script carries this.
pub(crate) const MARK: &str = "DURKZ_VIA_SCRIPT";
/// The engine that asked the script to start the game: the script's
/// "already running" check leaves it out.
const PARENT: &str = "DURKZ_PARENT_PID";

/// What the script is told of a `run ... --execute` command line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Start {
    pub(crate) game: PathBuf,
    pub(crate) console: Option<String>,
}

/// The game run's executable and console, or `None` for any other command
/// line (a tool command, a run without `--execute`, one with options the
/// script cannot pass on).
pub(crate) fn parse(args: &[OsString]) -> Option<Start> {
    let mut it = args.iter().skip(1);
    if it.next()? != "run" {
        return None;
    }
    let (mut game, mut console, mut execute) = (None, None, false);
    while let Some(a) = it.next() {
        match a.to_str() {
            // The title's own arguments: the script gives only `-skipToIIS`
            // (by `skip_intro`); any other is kept by running as asked.
            Some("--") => {
                if it.any(|t| t != "-skipToIIS") {
                    return None;
                }
                break;
            }
            Some("--execute") => execute = true,
            Some("--console") => console = Some(it.next()?.to_str()?.to_owned()),
            // The script sets these itself (or the run needs them as asked).
            Some("--strict" | "--unimplemented" | "--stream-budget" | "--card-budget") => return None,
            Some(flag) if flag.starts_with("--") => return None,
            _ if game.is_none() => game = Some(PathBuf::from(a)),
            _ => return None,
        }
    }
    let console = match console.as_deref() {
        None => None,
        Some(c @ ("series-x" | "series-s")) => Some(c.to_owned()),
        Some(_) => return None,
    };
    (execute && game.is_some()).then(|| Start { game: game.unwrap(), console })
}

/// Whether this start should go through the script: not already started
/// by it, not told to run directly.
pub(crate) fn wanted(var: impl Fn(&str) -> Option<OsString>) -> bool {
    let set = |k: &str| var(k).is_some_and(|v| !v.is_empty());
    !set(MARK) && var("DURKZ_DIRECT").is_none_or(|v| v != "1")
}

/// `pwsh.exe` on the PATH, else PowerShell 7's own folder.
fn pwsh(path: Option<OsString>, program_files: Option<OsString>) -> Option<PathBuf> {
    path.iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("pwsh.exe"))
        .chain(program_files.map(|p| Path::new(&p).join("PowerShell").join("7").join("pwsh.exe")))
        .find(|p| p.is_file())
}

/// Starts the game through the script beside `exe` and waits for it: the
/// exit code to end with, or `None` (said on stderr) where it cannot.
pub(crate) fn run(exe: &Path, start: &Start) -> Option<i32> {
    let root = exe.parent()?;
    let script = root.join("scripts").join("PLAY_AMD.ps1");
    if !script.is_file() {
        return None;
    }
    let game_dir = start.game.parent().filter(|d| !d.as_os_str().is_empty())?;
    let Some(pwsh) = pwsh(std::env::var_os("PATH"), std::env::var_os("ProgramFiles")) else {
        eprintln!("durkz-amd: PowerShell 7 (pwsh.exe) not found: started without scripts\\PLAY_AMD.ps1 (no AMD start settings)");
        return None;
    };
    let mut cmd = std::process::Command::new(pwsh);
    cmd.args([OsStr::new("-NoProfile"), OsStr::new("-ExecutionPolicy"), OsStr::new("Bypass"), OsStr::new("-File")])
        .arg(&script)
        .arg("-GameDirectory")
        .arg(game_dir)
        .arg("-Executable")
        .arg(exe)
        .current_dir(root)
        .env(MARK, "1")
        .env(PARENT, std::process::id().to_string());
    if let Some(console) = &start.console {
        cmd.arg("-Console").arg(console);
    }
    eprintln!("durkz-amd: started without the start script: running {} (DURKZ_DIRECT=1 skips it)", script.display());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("durkz-amd: could not start {}: {e}; started without it", script.display());
            return None;
        }
    };
    // The script and the game it starts end with this process (a launcher
    // that stops the runner stops this one).
    let _job = kill_on_close(&child);
    match child.wait() {
        Ok(status) => Some(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("durkz-amd: lost the start script: {e}");
            Some(1)
        }
    }
}

/// A job that ends `child` and what it starts when this process ends.
/// Kept for the life of the wait; `None` where Windows refuses it.
#[cfg(windows)]
fn kill_on_close(child: &std::process::Child) -> Option<Job> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    // SAFETY: a new unnamed job; the limit structure is plain data, sized;
    // the child's handle is valid while `child` lives.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let job = Job(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) != 0
            && AssignProcessToJobObject(job.0, child.as_raw_handle()) != 0;
        ok.then_some(job)
    }
}

#[cfg(not(windows))]
fn kill_on_close(_: &std::process::Child) -> Option<()> {
    None
}

#[cfg(windows)]
struct Job(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the job's own handle, closed once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_a_plain_game_run_goes_through_the_script() {
        let start = parse(&args(&["durkz-amd.exe", "run", r"C:\g\game.exe", "--execute"])).unwrap();
        assert_eq!(start, Start { game: PathBuf::from(r"C:\g\game.exe"), console: None });
        let start = parse(&args(&["x", "run", "--execute", "--console", "series-s", "g.exe", "--", "-skipToIIS"])).unwrap();
        assert_eq!(start.console.as_deref(), Some("series-s"));
        assert_eq!(parse(&args(&["x", "run", "g.exe", "--execute", "--", "-other"])), None, "a title argument kept");
        assert_eq!(parse(&args(&["x", "run", "g.exe"])), None, "not executed");
        assert_eq!(parse(&args(&["x", "run", "g.exe", "--execute", "--card-budget", "8000"])), None);
        assert_eq!(parse(&args(&["x", "run", "g.exe", "--execute", "--console", "xbox"])), None);
        assert_eq!(parse(&args(&["x", "prepare"])), None);
        assert_eq!(parse(&args(&["x"])), None);
    }

    #[test]
    fn the_script_start_is_done_once_and_can_be_skipped() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| OsString::from(*v))
        };
        assert!(wanted(env(&[])));
        assert!(!wanted(env(&[(MARK, "1")])));
        assert!(!wanted(env(&[("DURKZ_DIRECT", "1")])));
        assert!(wanted(env(&[("DURKZ_DIRECT", "0"), (MARK, "")])));
    }

    #[test]
    fn pwsh_is_found_on_the_path_or_not_at_all() {
        assert_eq!(pwsh(None, None), None);
        assert_eq!(pwsh(Some(OsString::from(r"Z:\nowhere")), Some(OsString::from(r"Z:\nowhere"))), None);
    }
}
