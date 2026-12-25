# Durkz-AMD

Durkz-AMD is a local AMD focused fork of the VIctory Bogdy V3 engine source. It builds as `durkz-amd.exe` for use as a separate custom runner beside the original runner.

The fork keeps its own cache, settings, saves and logs under `%LOCALAPPDATA%\DurkzAMD`. The start scripts also refuse to build or prepare while either Durkz-AMD or VIctory Bogdy is running, because both runners target the same game process.

## Legal

Durkz-AMD is an unofficial, community project. It is not made, endorsed, sponsored or approved by Rockstar Games, Take-Two Interactive, Microsoft, Sony or AMD, and has no connection with them. Grand Theft Auto, GTA, Xbox, PlayStation, Radeon and other names are trademarks of their owners, used here only to say what the program works with.

What this repository does not contain: the game, its executable, its models, textures, sound, music, video or text, console system files, or keys. It gives no way to download or unlock the game. You need your own legally obtained copy, and following the law and the terms that apply to it where you live is up to you.

What the runner does to the game: your installation is only read, its files are not changed. To start the game, the runner makes a lightly modified working copy of its executable in the runner's own folder on your PC, which is not sent anywhere. While the game runs, it does replace or adjust parts of it in memory, such as system calls, graphics programs and some functions, so that it works on this hardware.

What was made by studying the game: many files under `shaders` are HLSL made from a translation of the game's own shader programs and then changed to run on Radeon cards, and a few functions in the source reproduce the behaviour of the game's own. The GPL licence of this repository covers the work of its authors. It grants no rights over anything that belongs to the game's owners.

## Source layout

- `apps/bogdy`: executable front end
- `crates`: HLE, D3D12 translation, GPU memory, shader, audio and format code
- `shaders`: replacement HLSL shaders
- `scripts`: build, start, prepare and package scripts
- `linux`: experimental Proton start path
- `third-party`: permissively licensed source dependencies
- `docs` and `packaging`: technical notes, licenses and package templates

The engine source originates from [VIctory Bogdy](https://git.victorybogdy.com/victory-bogdy/victory-bogdy). `NOTICE.md` keeps the upstream and port credits. This folder does not replace or modify the install of another runner.

## Requirements

- AMD Radeon RX 6000 or newer, Direct3D 12 feature level 12_0 and Shader Model 6.6
- x86-64 CPU with AVX2, BMI1/2 and FMA
- Windows 10/11 x64, Rust toolchain pinned by `rust-toolchain.toml`, Visual Studio Build Tools with C++ and Windows SDK, PowerShell 7
- Your own legally obtained copy of the game

NVIDIA and Intel GPUs are not supported by this AMD runner.

## Build on Windows

```powershell
$env:CARGO_BUILD_TARGET = 'x86_64-pc-windows-msvc'
pwsh scripts\BUILD_AMD.ps1
cargo test --offline --target x86_64-pc-windows-msvc --workspace
```

`BUILD_AMD.ps1` creates a uniquely named `durkz-amd.exe` artifact and checksum. The target variable is optional when the pinned toolchain already targets MSVC. If the build machine uses the GNU Windows host toolchain, set the MSVC target as above.

`PACKAGE_AMD.ps1` can assemble a standalone package after the required runtime DLLs are supplied. It builds nothing and publishes nothing.

## Add it as a custom runner

Point the launcher at this fork's `scripts\PLAY_AMD.ps1` and `durkz-amd.exe`. Keep both in this fork's release folder so its FSR, shader and start files resolve beside the executable. Do not point the custom runner at the Victory-Bogdy executable.

The default paths remain isolated:

- data and settings: `%LOCALAPPDATA%\DurkzAMD\data`
- cache: `%LOCALAPPDATA%\DurkzAMD\bogdy-cache`
- logs: `%LOCALAPPDATA%\DurkzAMD\amd-preload-v1\logs`

## Checks

```powershell
pwsh scripts\CHECK_SWITCHES.ps1
pwsh scripts\CHECK_LINUX_PARITY.ps1
pwsh scripts\CHECK_OPEN_SOURCE.ps1
```

GPL-3.0-only. See `LICENSE`, `NOTICE.md`, `THIRD_PARTY_NOTICES.txt` and `packaging/licenses/`.
