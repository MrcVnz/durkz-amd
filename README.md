# VIctory Bogdy

**Español** · [English](#english)

VIctory Bogdy es un entorno de ejecución en Rust (capa de compatibilidad HLE con traducción de Direct3D 12) que
ejecuta en PC la versión de Xbox Series X del título, para tarjetas gráficas **AMD Radeon**. Funciona en
**Windows** (nativo) y en **Linux** (el mismo `victory-amd.exe` bajo Proton). No incluye ningún fichero del juego:
hace falta tu propia copia autorizada.

Código abierto bajo GPL-3.0-only. Repositorio oficial: <https://git.victorybogdy.com/victory-bogdy/victory-bogdy>
(código, incidencias, PR y releases).

## Qué hay en este repositorio

| Carpeta | Contenido |
|---|---|
| `apps/bogdy` | El programa (`victory-amd.exe`): carga el ejecutable del título y engancha el sistema |
| `crates/` | Núcleo, HLE, GPU (D3D12), traducción de shaders, formatos, audio, pantalla ancha, etc. |
| `shaders/` | Sustituciones de shaders en HLSL (`replace`, `replace-amd`) |
| `scripts/` | Scripts de arranque y herramientas (PowerShell): `PLAY_AMD.ps1`, `PREPARE_AMD.ps1`, `BUILD_AMD.ps1`, `PACKAGE_AMD.ps1`, comprobaciones |
| `linux/` | Arranque en Linux (bash + Proton): ver `linux/README.md` |
| `third-party/` | Opus y libdeflate (con sus licencias) |
| `docs/`, `packaging/` | Documentación y plantillas del paquete |

El launcher (Windows y Linux) y Bogdy Menu (menú en juego, tecla F2) viven en sus propios repositorios; el menú del
motor es F10. Todo es código abierto.

## Requisitos

- AMD Radeon RX 6000 o más nueva (Direct3D 12 nivel 12_0, Shader Model 6.6; el arranque lo comprueba) y procesador
  x86-64 con AVX2, BMI1/2 y FMA (Ryzen, o Intel Core desde Haswell). Con tarjeta NVIDIA o Intel el programa se
  detiene (solo AMD).
- Tu copia del juego (`game_scarlett_master.exe`). Nada del juego va en este repositorio.

## Compilar en Windows (la forma soportada)

Necesitas Windows 10/11 x64, [rustup](https://rustup.rs) (el compilador exacto lo fija `rust-toolchain.toml` y se
instala solo), Visual Studio Build Tools con "Desarrollo de escritorio con C++" y el Windows SDK (aporta también
`dxc`, el compilador de shaders; otra ruta: variable `DXC`), y PowerShell 7.

```powershell
git clone https://git.victorybogdy.com/victory-bogdy/victory-bogdy.git
cd victory-bogdy
pwsh scripts\BUILD_AMD.ps1       # build\artifacts\<commit>-x86-64-v3-<hora>\victory-amd.exe + SHA-256
pwsh scripts\PACKAGE_AMD.ps1     # paquete listo para jugar (necesita las DLL de terceros, ver abajo)
cargo test --workspace           # pruebas (CARGO_BUILD_JOBS=3 en un PC de 6 núcleos)
```

Las DLL de terceros que acompañan al programa en un paquete (DirectX Agility SDK, AMD FidelityFX, Intel XeSS, SDL3)
**no están en el repositorio** (`*.dll` está en `.gitignore`): se descargan de sus fabricantes y se rigen por sus
licencias, resumidas en `THIRD_PARTY_NOTICES.txt` y `packaging/licenses/`.

## Linux

No hay compilación nativa del motor: el `.exe` de Windows se ejecuta con Proton (Direct3D 12 a Vulkan con
vkd3d-proton). Pasos exactos, interruptores y estado de las pruebas: [`linux/README.md`](linux/README.md).
Compilar el `.exe` desde Linux no está soportado.

## Comprobaciones antes de contribuir

```powershell
pwsh scripts\CHECK_SWITCHES.ps1        # interruptores BOGDY_* y claves del launcher
pwsh scripts\CHECK_LINUX_PARITY.ps1    # paridad Windows / Linux (tarda varios minutos)
pwsh scripts\CHECK_OPEN_SOURCE.ps1     # sin rutas ni correos personales, sin secretos, sin binarios
bash linux/tests/syntax.sh             # sintaxis de los scripts de Linux
```

## Licencia y créditos

GPL-3.0-only (`LICENSE`). VIctory Bogdy es una versión modificada de VODKA (skuza y colaboradores), vodka-rdna
(VGLALALA), larp (larpcity y colaboradores), larp-amd (iceboerg00) y otros proyectos GPL; el detalle fichero a
fichero está en [`NOTICE.md`](NOTICE.md). Las licencias del código permisivo enlazado (crates de Rust, Opus,
libdeflate, D3D12 Memory Allocator) están en [`THIRD_PARTY_NOTICES.txt`](THIRD_PARTY_NOTICES.txt). FidelityFX
(AMD), XeSS (Intel) y DirectX Agility SDK (Microsoft) se redistribuyen sin modificar, solo en binario, con las
condiciones de sus licencias. Para contribuir: [`CONTRIBUTING.md`](CONTRIBUTING.md).

---

## English

VIctory Bogdy is a Rust runtime (an HLE compatibility layer with Direct3D 12 translation) that runs the Xbox Series X
build of the title on PC, for **AMD Radeon** graphics cards. It runs on **Windows** (native) and on **Linux** (the same
`victory-amd.exe` under Proton). No game file is included: you need your own authorized copy.

Open source under GPL-3.0-only. Official repository: <https://git.victorybogdy.com/victory-bogdy/victory-bogdy> (code,
issues, pull requests, releases).

**Layout.** `apps/bogdy` (the program), `crates/` (core, HLE, GPU/D3D12, shader translation, formats, audio,
ultrawide), `shaders/` (HLSL replacements), `scripts/` (start scripts and tools, PowerShell), `linux/` (bash + Proton
start, see `linux/README.md`), `third-party/` (Opus, libdeflate), `docs/` and `packaging/`. The launcher (Windows and
Linux) and Bogdy Menu (in-game menu, key F2; the engine's own menu is F10) are in their own repositories. All of it is
open source.

**Requirements.** AMD Radeon RX 6000 or newer (Direct3D 12 feature level 12_0, Shader Model 6.6; the start checks it)
and an x86-64 processor with AVX2, BMI1/2 and FMA. NVIDIA and Intel cards are not supported (the program stops: AMD only).

**Build on Windows (the supported way).** Windows 10/11 x64, [rustup](https://rustup.rs) (the exact compiler is pinned in
`rust-toolchain.toml` and installs itself), Visual Studio Build Tools with "Desktop development with C++" and the Windows
SDK (it also provides `dxc`, the shader compiler; or set `DXC`), and PowerShell 7:

```powershell
git clone https://git.victorybogdy.com/victory-bogdy/victory-bogdy.git
cd victory-bogdy
pwsh scripts\BUILD_AMD.ps1       # build\artifacts\<commit>-x86-64-v3-<time>\victory-amd.exe + SHA-256
pwsh scripts\PACKAGE_AMD.ps1     # a package ready to play (needs the third-party DLLs, see below)
cargo test --workspace           # tests (set CARGO_BUILD_JOBS=3 on a 6-core PC)
```

The third-party DLLs that ship beside the program in a package (DirectX Agility SDK, AMD FidelityFX, Intel XeSS, SDL3) are
**not in the repository** (`*.dll` is in `.gitignore`): get them from their makers; their licences are summarised in
`THIRD_PARTY_NOTICES.txt` and `packaging/licenses/`.

**Linux.** There is no native build of the engine: the Windows `.exe` runs under Proton (Direct3D 12 to Vulkan with
vkd3d-proton). Exact steps, switches and the state of testing: [`linux/README.md`](linux/README.md). Building the `.exe`
on Linux is not supported.

**Checks before contributing:** `scripts\CHECK_SWITCHES.ps1`, `scripts\CHECK_LINUX_PARITY.ps1` (several minutes),
`scripts\CHECK_OPEN_SOURCE.ps1`, `bash linux/tests/syntax.sh`.

**Licence and credits.** GPL-3.0-only (`LICENSE`). VIctory Bogdy is a modified version of VODKA (skuza and
contributors), vodka-rdna (VGLALALA), larp (larpcity and contributors), larp-amd (iceboerg00) and other GPL projects; the
file-by-file detail is in [`NOTICE.md`](NOTICE.md). Notices of the permissively licensed code linked in (Rust crates,
Opus, libdeflate, D3D12 Memory Allocator) are in [`THIRD_PARTY_NOTICES.txt`](THIRD_PARTY_NOTICES.txt). FidelityFX (AMD),
XeSS (Intel) and the DirectX Agility SDK (Microsoft) are redistributed unmodified, in binary form only, under their own
licence terms. Contributing: [`CONTRIBUTING.md`](CONTRIBUTING.md).
