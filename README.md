<img src="docs/logo.png" alt="Morelarpvnz-AMD logo" width="96">

# Morelarpvnz-AMD

Morelarpvnz-AMD is an unofficial compatibility layer that runs the Xbox Series version of GTA 6 (GTA VI) on Windows PCs with AMD Radeon graphics cards. It is written in Rust on Direct3D 12 and is a fork of [VIctory Bogdy](https://git.victorybogdy.com/victory-bogdy/victory-bogdy) V3.1.

It is not a port made from the game's source and not a recompilation: the game's own x86-64 code runs as it is, and the runner answers the console system and graphics calls it makes. You need your own legally obtained copy of the game.

[Status](#status) · [What is different here](#what-is-different-from-victory-bogdy) · [How it works](#how-it-works) · [Frame generation](#frame-generation) · [Measurements](#measurements) · [Known limits](#known-limits) · [Build](#build-on-windows) · [Legal](#legal)

## Status

Version 1.0. Changes are in [CHANGELOG.md](CHANGELOG.md).

| Feature | Status | Notes |
|---|---|---|
| Starting and playing on an RX 9070 | Working | The only card this fork has been tested on |
| RX 6000 and RX 7000 | Not tested here | Meant to work; reports with logs are welcome |
| NVIDIA and Intel cards | Not supported | |
| FSR upscaling | Working | Newest version the card and AMD's runtime offer: 4.1.2 on the test card, FSR 3.1 on cards without FSR 4 |
| Frame generation 2x | Working | AMD FSR |
| Frame generation 3x and 4x | Experimental | See [Frame generation](#frame-generation) |
| Hardware ray tracing | Working | The game's structures are rebuilt as host DXR ones |
| AMD Anti-Lag 2 | Working | Optional. Runs together with FSR 2x on cards that use AMD's own frame generation swap chain (RX 9000); paused with the Experimental generator |
| HDR10 | Not tested here | Follows the Windows HDR setting |
| Ultrawide | Not tested here | |
| Intel XeSS and XeSS frame generation | Not tested here | Needs Intel's DLLs |
| Keyboard and mouse, Xbox pad, DualSense | Included from upstream | Keys can be changed in the F10 menu |
| F10 settings menu and F9 performance panel | Working | English by default; Spanish, French and Portuguese in the F10 menu |
| Linux under Proton | Experimental | Never confirmed to start, see `linux/README.md` |

## What is different from VIctory Bogdy

- **4x frame generation**: on cards with FSR 4 frame generation, all three generated pictures come from it. Upstream warps the pictures it has to make the 1/4 and 3/4 ones. What leaves the screen at speed is drawn whole by following the camera.
- **4K output**: the game lays its interface into the picture there. It is taken off before frames are generated and laid back over them, so it does not smear and 4x stays with FSR.
- **Frames made at the window's size**: with 4K output on a 1080p screen, generated frames are made at 1080p instead of being shrunk afterwards.
- **Anti-Lag 2 with FSR 2x**: where AMD's frame generation swap chain is in use, the driver is told which pictures are generated, so both can stay on. It is still paused with the Experimental generator.
- **Base frame rate cap with frame generation**: the base is held so that the shown pictures stay inside the display's refresh rate.
- **Fewer stalls**: upload memory comes in 32 MiB heaps made ahead of time, and a frame no longer waits for one to be made.
- **Lower RAM use**: cold parts of AMD's shader cache are taken out of the working set. This matters on PCs with 16 GB.
- **Ray tracing safety**: hits are guarded and structures in use stay mapped, against GPU hangs.
- **First start**: missing runtime libraries and PowerShell 7 are fetched from their makers and checked by SHA-256.
- **Its own place**: separate cache, settings, saves and logs under `%LOCALAPPDATA%\MorelarpvnzAMD`, and its own look in the F9 and F10 panels.

The start scripts refuse to build or prepare while either Morelarpvnz-AMD or VIctory Bogdy is running, because both target the same game process. This fork does not replace or change the install of another runner.

## How it works

1. **Loader** (`bogdy-loader`, `bogdy-pe`): Xbox Series executables are x86-64 PE32+ images, so the processor code needs no translation. The loader maps a working copy of the image and binds its imports.
2. **System calls** (`bogdy-hle`): our own implementation of the console API the game imports: XGameRuntime, GameInput, DirectStorage, audio, video, saves and memory.
3. **Graphics** (`bogdy-gpu`): D3D12.X (`d3d12_xs`) command streams and GPU memory are translated to standard D3D12 command lists, resources and barriers. A bounded number of submissions is prepared ahead on another thread.
4. **Shaders** (`bogdy-shader`): console shader containers (DXBC and DXIL with precompiled GFX10) are translated to DXIL that the Radeon driver compiles. Programs whose translation is wrong or slow use a replacement from `shaders`.
5. **Pipelines**: made in the background and kept on disk with their driver blobs, so later starts reuse them. The first start makes all of them before the game takes input.
6. **Ray tracing**: calls to the console's structure builder are answered with host DXR builds, and shader walks become ray queries.

### Card memory

- One budget covers textures, geometry, ray tracing and frame generation, and follows what Windows grants at the moment.
- The default target is 88% of that budget. Past it, cached fine texture levels go first.
- Cards with a budget of 8.5 GiB or less get a step-down ladder. It never touches trees and foliage.
- Textures and structures are mapped in tiles, only where they are used.

## Frame generation

Choose the amount and the generator in the F10 menu, under Upscaling & FG. It is off by default.

| Mode | How the pictures are made |
|---|---|
| 2x | AMD FSR makes the middle picture |
| 3x (Experimental generator) | FSR's middle picture, with the 1/3 and 2/3 ones made by our own passes from depth and motion |
| 4x with FSR 4 frame generation (RX 9000) | FSR 4 makes the middle picture, then a second FSR 4 context makes the 1/4 and 3/4 ones |
| 4x without FSR 4 frame generation | FSR's middle picture, with the 1/4 and 3/4 ones made by our own passes; more artifacts |

Frame generation makes motion look smoother but does not lower latency: the game still responds at its base frame rate. The Experimental generator drops to 2x when the base goes under a limit, 20 fps with the start scripts.

## Measurements

One recorded route through the city, played back three times on 2026-12-24 with the release build. Pedestrians and traffic at the game's default. The first 30 seconds in the world are left out, which leaves about 80 seconds a run.

| Run | Average base fps | 1% low | Frames over 50 ms | Frames over 100 ms |
|---|---:|---:|---:|---:|
| 1 | 38.0 | 8.8 | 8 | 2 |
| 2 | 38.2 | 20.2 | 5 | 1 |
| 3 | 36.7 | 21.2 | 8 | 0 |

With 4x on, about four times as many pictures reach the screen, around 150 a second. The base was capped at 40 fps by the display's 165 Hz, so these figures are not the most the card can do.

- PC: Radeon RX 9070 16 GB, Ryzen 7 5700X, 16 GB RAM, Windows 11, driver 32.0.32029.2010
- Picture: 2560x1440 output, 1968x1104 render (FSR ultra quality), 4x Experimental (Anti-Lag 2 is paused with it)
- Cost of 4x on the card: about 1.4 ms for the middle picture and 3.2 ms for the other two, each base frame

One PC and one route: other places and PCs will differ. `scripts\ROUTE_TEST.ps1` records and plays back a route, and `scripts\FRAME_STATS.ps1` reads the result.

## Known limits

- Stutter is not gone, as the 1% lows above show. Recording with a heavy encoder makes it worse.
- 4x can still leave trails on vehicles leaving the picture and on walls or buses very close to the camera.
- The first start takes several minutes while pipelines are made. A driver update makes them again.
- 16 GB of RAM works but leaves little free.
- Only one game build is supported by the in-memory changes. Other builds may start without them or not at all.

## Source layout

- `apps/bogdy`: executable front end
- `crates`: HLE, D3D12 translation, GPU memory, shader, audio and format code
- `shaders`: replacement HLSL shaders
- `scripts`: build, start, prepare and package scripts
- `linux`: experimental Proton start path
- `third-party`: permissively licensed source dependencies
- `docs` and `packaging`: technical notes, licenses and package templates

The crates keep the names they have upstream. `NOTICE.md` keeps the upstream and port credits.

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

`BUILD_AMD.ps1` creates a uniquely named `morelarpvnz-amd.exe` artifact and checksum. The target variable is optional when the pinned toolchain already targets MSVC. If the build machine uses the GNU Windows host toolchain, set the MSVC target as above.

`PACKAGE_AMD.ps1` can assemble a standalone package after the required runtime DLLs are supplied. It builds nothing and publishes nothing.

## Add it as a custom runner

Point the launcher at this fork's `scripts\PLAY_AMD.ps1` and `morelarpvnz-amd.exe`. Keep both in this fork's release folder so its FSR, shader and start files resolve beside the executable. Do not point the custom runner at the Victory-Bogdy executable.

The default paths remain isolated:

- data and settings: `%LOCALAPPDATA%\MorelarpvnzAMD\data`
- cache: `%LOCALAPPDATA%\MorelarpvnzAMD\bogdy-cache`
- logs: `%LOCALAPPDATA%\MorelarpvnzAMD\amd-preload-v1\logs`

## Checks

```powershell
pwsh scripts\CHECK_SWITCHES.ps1
pwsh scripts\CHECK_LINUX_PARITY.ps1
pwsh scripts\CHECK_OPEN_SOURCE.ps1
```

`CHECK_LINUX_PARITY.ps1` fails today, because the Linux start scripts are behind the Windows ones, and so does `CHECK_SWITCHES.ps1`, which runs it. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Legal

Morelarpvnz-AMD is an unofficial, community project. It is not made, endorsed, sponsored or approved by Rockstar Games, Take-Two Interactive, Microsoft, Sony or AMD, and has no connection with them. Grand Theft Auto, GTA, Xbox, PlayStation, Radeon and other names are trademarks of their owners, used here only to say what the program works with.

What this repository does not contain: the game, its executable, its models, textures, sound, music, video or text, console system files, or keys. It gives no way to download or unlock the game. You need your own legally obtained copy, and following the law and the terms that apply to it where you live is up to you.

What the runner does to the game: your installation is only read, its files are not changed. To start the game, the runner makes a lightly modified working copy of its executable in the runner's own folder on your PC, which is not sent anywhere. While the game runs, it does replace or adjust parts of it in memory, such as system calls, graphics programs and some functions, so that it works on this hardware.

What was made by studying the game: many files under `shaders` are HLSL made from a translation of the game's own shader programs and then changed to run on Radeon cards, and a few functions in the source reproduce the behaviour of the game's own. The GPL licence of this repository covers the work of its authors. It grants no rights over anything that belongs to the game's owners.

## License

GPL-3.0-only. See `LICENSE`, `NOTICE.md`, `THIRD_PARTY_NOTICES.txt` and `packaging/licenses/`.
