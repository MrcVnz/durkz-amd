# Durkz-AMD package

The package contains the Durkz-AMD runner, its scripts, shader replacements and required runtime files. It is separate from the VIctory Bogdy package and uses `durkz-amd.exe`.

1. Extract the complete package to its own folder, for example `C:\Durkz-AMD`.
2. Run `PLAY.cmd`. On first launch, select the folder containing `game_scarlett_master.exe`; the path is stored in `game-folder.txt` beside the runner.
3. Run `PREPARAR.cmd` to prepare shader and pipeline caches before launching the game.

Durkz-AMD stores data and settings under `%LOCALAPPDATA%\DurkzAMD\data`, its cache under `%LOCALAPPDATA%\DurkzAMD\bogdy-cache`, and logs under `%LOCALAPPDATA%\DurkzAMD\amd-preload-v1\logs`.

Requirements: Windows x64, a CPU with AVX2/BMI2/FMA, an AMD Radeon RX 6000 or newer, PowerShell 7, the x64 Visual C++ Redistributable and an authorized local game installation. NVIDIA and Intel GPUs are unsupported.

Linux under Proton is experimental. See `linux/README.md`.

Licenses and source credits: `LICENSE`, `NOTICE.md`, `THIRD_PARTY_NOTICES.txt` and `licenses/THIRD-PARTY.txt`.
