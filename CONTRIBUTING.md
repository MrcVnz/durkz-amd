# Contributing

Thanks for helping. This repository is Morelarpvnz-AMD, a fork of [VIctory Bogdy](https://git.victorybogdy.com/victory-bogdy/victory-bogdy). Issues and pull requests about this runner go in this repository, in the Issues and Pull requests tabs. A problem that also happens in VIctory Bogdy itself is best reported there, and a link here helps.

The license is GPL-3.0-only. By sending a change you agree that it is published under it.

## Reporting a problem

Open an issue with:

- what happened, and what was on the screen at that moment, with the time
- the log of that run, from `%LOCALAPPDATA%\MorelarpvnzAMD\amd-preload-v1\logs`
- your card, driver version, CPU, RAM and Windows version
- resolution, upscaler mode and frame generation mode

Read the log before attaching it: it has folder paths, which can include your Windows user name.

## Before you start

- AMD Radeon only. Changes for other makers are not accepted here.
- Never commit game files, dumps, captures of the game, backups, keys, or DLL and EXE files. `.gitignore` excludes them; do not work around it.
- Check the license of any code you take from another project:
  - GPL-3.0 (VIctory Bogdy, vodka, vodka-rdna, larp, larp-amd): may be adapted, with credit in `NOTICE.md` naming the file, the source, and the commit or PR.
  - GPL-2.0: ideas only, never code.
  - Xenia (BSD-3): may be used, with credit.
- A change of behaviour comes with a `BOGDY_*` switch, a test, and a log line that makes it visible.
- Texture quality is never lowered to gain speed.

## Making a change

1. One branch per topic, from `main`.
2. Write commits as `feat: ...`, `fix: ...` or `chore: ...`. Your email does not have to be real: a `noreply` one is fine.
3. Build as the [README](README.md#build-on-windows) says. The scripts need PowerShell 7 (`pwsh`).
4. Run the tests and the source check. Both must pass:

   ```powershell
   cargo test --target x86_64-pc-windows-msvc --workspace
   pwsh scripts\CHECK_OPEN_SOURCE.ps1
   ```

5. For a new `BOGDY_*` switch, use it in Rust, add its row to `scripts\v26-vendor-table.txt`, then run `pwsh scripts\CHECK_SWITCHES.ps1 -Update`.
6. Keep pull requests small. Say what changes, why, and how it was tested: on which card, and in the game or only in tests.

### Linux

The Linux start scripts are behind the Windows ones, so `CHECK_LINUX_PARITY.ps1` fails on `main` today, and so does `CHECK_SWITCHES.ps1`, which runs it. A failure that is already on `main` does not block a pull request. If you change `ENV_AMD.ps1`, `PLAY_AMD.ps1` or `PREPARE_AMD.ps1`, porting that change to `linux/` is welcome but not required. `linux/README.md` says which file to touch.

## Security

Do not put the details of a vulnerability in a public issue. Open one that only asks for a private contact.
