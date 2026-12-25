//! One tracing setup for every binary.
//!
//! Filter with `BOGDY_LOG` (falls back to `RUST_LOG`), e.g.
//! `BOGDY_LOG=bogdy_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! `BOGDY_LOG_FILE` (an absolute path outside the source tree) also writes
//! the same lines to that file, anew each run: Proton can lose stderr (from
//! upstream vodka's `LARP_LOG_FILE`). Unset or empty: stderr only.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `BOGDY_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use std::fs::File;
use std::path::Path;
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `BOGDY_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `bogdy`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,bogdy=debug"
} else {
    "info"
};

pub fn init() {
    init_with_fallback(None);
}

/// [`init`], with `fallback` as the log file when `BOGDY_LOG_FILE` is not
/// set at all (set and empty still means stderr only). Its folder is made.
pub fn init_with_fallback(fallback: Option<&Path>) {
    let filter = std::env::var("BOGDY_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT));
    let path = log_path(std::env::var_os("BOGDY_LOG_FILE"), fallback);
    let _ = subscriber(filter, path.as_deref()).try_init();
}

fn log_path(configured: Option<std::ffi::OsString>, fallback: Option<&Path>) -> Option<std::path::PathBuf> {
    match configured {
        Some(path) => Some(path.into()),
        None => {
            let path = fallback?;
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            Some(path.to_owned())
        }
    }
}

/// `<LOCALAPPDATA>/MorelarpvnzAMD/amd-preload-v1/logs/direct-<ms>-<pid>-runtime.log`:
/// the log of a run started without the start script (which sends stderr
/// to its own file), so a custom runner that starts the executable
/// directly still leaves a log in the runner's own folder.
pub fn direct_run_log(local_app_data: Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    let base = local_app_data.filter(|v| !v.is_empty())?;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    Some(
        std::path::PathBuf::from(base)
            .join("MorelarpvnzAMD")
            .join("amd-preload-v1")
            .join("logs")
            .join(format!("direct-{ms}-{}-runtime.log", std::process::id())),
    )
}

fn open_log(path: &Path) -> Result<File, String> {
    if !path.is_absolute() {
        return Err("expected an absolute log path".to_owned());
    }
    crate::ensure_outside_repo(path).map_err(|e| e.to_string())?;
    File::create(path).map_err(|e| e.to_string())
}

fn subscriber(filter: EnvFilter, path: Option<&Path>) -> impl tracing::Subscriber + Send + Sync {
    let file = path
        .filter(|path| !path.as_os_str().is_empty())
        .and_then(|path| match open_log(path) {
            Ok(file) => Some(
                tracing_subscriber::fmt::layer()
                    .with_target(true)
                    .with_ansi(false)
                    .with_writer(Mutex::new(file))
                    .log_internal_errors(false),
            ),
            Err(error) => {
                eprintln!(
                    "logging: cannot open {}: {error}; stderr only",
                    path.display()
                );
                None
            }
        });
    tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(std::io::stderr)
                // A full disk makes writes to the log fail; the library would then report that
                // with eprintln!, which panics when stderr fails too and ends the game (#199).
                .log_internal_errors(false),
        )
        .with(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Scratch;

    #[test]
    fn log_file_takes_the_filtered_lines_of_the_current_run() {
        let dir = Scratch::new("log");
        let path = dir.0.join("last run.log");
        std::fs::write(&path, "previous run").unwrap();
        let sub = subscriber(EnvFilter::new("warn"), Some(&path));
        tracing::subscriber::with_default(sub, || {
            tracing::info!("filtered out");
            tracing::warn!("current run");
        });
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(log.contains("current run"));
        assert!(!log.contains("previous run"));
        assert!(!log.contains("filtered out"));
        assert!(!log.contains('\x1b'));
    }

    #[test]
    fn fallback_log_only_when_the_variable_is_absent() {
        let dir = Scratch::new("log-default");
        let fallback = dir.0.join("logs").join("direct.log");
        // Absent: the fallback, with its folder made.
        assert_eq!(log_path(None, Some(&fallback)).as_deref(), Some(fallback.as_path()));
        assert!(dir.0.join("logs").is_dir());
        // Set, even empty: what was set (empty = stderr only).
        assert_eq!(log_path(Some("".into()), Some(&fallback)).as_deref(), Some(Path::new("")));
        assert_eq!(log_path(Some("C:/x.log".into()), Some(&fallback)).as_deref(), Some(Path::new("C:/x.log")));
        assert_eq!(log_path(None, None), None);
        let direct = direct_run_log(Some("C:/local".into())).unwrap();
        assert!(direct.starts_with(Path::new("C:/local").join("MorelarpvnzAMD").join("amd-preload-v1").join("logs")));
        assert!(direct.to_string_lossy().ends_with("-runtime.log"));
        assert_eq!(direct_run_log(Some("".into())), None);
        assert_eq!(direct_run_log(None), None);
    }

    #[test]
    fn no_or_bad_log_file_leaves_stderr_logging() {
        let dir = Scratch::new("log-fallback");
        let path = dir.0.join("last-run.log");
        std::fs::write(&path, "keep").unwrap();
        for dest in [None, Some(Path::new("")), Some(dir.0.as_path())] {
            let sub = subscriber(EnvFilter::new("info"), dest);
            tracing::subscriber::with_default(sub, || {
                assert!(tracing::enabled!(tracing::Level::INFO))
            });
        }
        std::fs::write(dir.0.join(crate::policy::ROOT_MARKER), "").unwrap();
        assert!(open_log(&path).is_err());
        assert!(open_log(Path::new("relative.log")).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "keep");
    }
}
