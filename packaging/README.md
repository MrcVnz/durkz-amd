# Morelarpvnz-AMD package

The package contains the Morelarpvnz-AMD runner, its scripts, shader replacements and required runtime files. It is separate from the VIctory Bogdy package and uses `morelarpvnz-amd.exe`.

1. Extract the complete package to its own folder, for example `C:\Morelarpvnz-AMD`.
2. Run `PLAY.cmd`. On first launch, select the folder containing `game_scarlett_master.exe`; the path is stored in `game-folder.txt` beside the runner.
3. Optional: run `PREPARAR.cmd` to prepare the shader and pipeline caches of earlier starts without opening the game.

Morelarpvnz-AMD stores data and settings under `%LOCALAPPDATA%\MorelarpvnzAMD\data`, its cache under `%LOCALAPPDATA%\MorelarpvnzAMD\bogdy-cache`, and logs under `%LOCALAPPDATA%\MorelarpvnzAMD\amd-preload-v1\logs`.

Requirements: Windows x64, a CPU with AVX2/BMI2/FMA, an AMD Radeon RX 6000 or newer, PowerShell 7, the x64 Visual C++ Redistributable and a local installation of your own legally obtained copy of the game. NVIDIA and Intel GPUs are unsupported.

Linux under Proton is experimental. See `linux/README.md`.

## Legal

Morelarpvnz-AMD is an unofficial, community project. It is not made, endorsed, sponsored or approved by Rockstar Games, Take-Two Interactive, Microsoft, Sony or AMD, and has no connection with them. Grand Theft Auto, GTA, Xbox, PlayStation, Radeon and other names are trademarks of their owners, used here only to say what the program works with. The package does not contain the game or any way to get it: you need your own legally obtained copy. The runner does not change the files of your installation. It works from a lightly modified copy of the executable, made on your PC, and adjusts the game in memory while it runs.

Licenses and source credits: `LICENSE`, `NOTICE.md`, `THIRD_PARTY_NOTICES.txt` and `licenses/THIRD-PARTY.txt`.
