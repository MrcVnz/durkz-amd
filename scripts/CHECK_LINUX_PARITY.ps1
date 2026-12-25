# VIctory Bogdy: the Linux start scripts (linux\) are a port of ENV_AMD.ps1, PLAY_AMD.ps1, PREPARE_AMD.ps1 and START_CHECKS_AMD.ps1.
# This check keeps the two from drifting apart. Runs on Windows with PowerShell 7 and Git Bash:
#  1. Behaviour: the real PLAY_AMD.ps1 / PREPARE_AMD.ps1 (nothing is started) and linux\env_amd.sh get the same
#     simulated PCs, variables and settings files; the BOGDY_/VICTORY_ environment, the engine's arguments and
#     the written settings.ini must be equal.
#  2. Names: every BOGDY_/VICTORY_ variable and launcher key of the Windows scripts is in linux\, or listed
#     below as Windows-only with its reason.
#  3. Fingerprint: the code lines of the Windows scripts, as of the last port (linux\windows-scripts.sha256).
#     After changing them: port the change to linux\, then run this with -Update.
# Not checked: anything under Wine or Proton (hardware detection, paths, the runner).
[CmdletBinding()]
param([switch]$Update, [string]$Child)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($Child) {
    # One simulated Windows start, in a process of its own (DOTNET_PROCESSOR_COUNT).
    $spec = Get-Content -LiteralPath $Child -Raw | ConvertFrom-Json
    foreach ($item in @(Get-ChildItem env:BOGDY_*, env:VICTORY_* -ErrorAction SilentlyContinue)) { Remove-Item "env:$($item.Name)" }
    foreach ($p in $spec.env.PSObject.Properties) { Set-Item "env:$($p.Name)" $p.Value }
    $global:spec = $spec
    $global:captured = $null
    function Get-CimInstance {
        [CmdletBinding()] param([Parameter(Position = 0)][string]$ClassName)
        if ($ClassName -eq 'Win32_ComputerSystem') { return [pscustomobject]@{ TotalPhysicalMemory = [long]$global:spec.ram } }
        foreach ($gpu in $global:spec.gpus.Split(';')) {
            if (-not $gpu) { continue }
            $id, $name = $gpu.Split('|', 2)
            [pscustomobject]@{ PNPDeviceID = "PCI\VEN_$($id.ToUpperInvariant())&DEV_0000"; Name = $name; CurrentVerticalResolution = [int]$global:spec.height }
        }
    }
    function Get-ItemPropertyValue { [CmdletBinding()] param($LiteralPath, $Name) [long]$global:spec.vram }
    function Get-Process { [CmdletBinding()] param([Parameter(Position = 0)]$Name) }
    function Start-Process {
        [CmdletBinding()] param($FilePath, $ArgumentList, $WorkingDirectory, [switch]$NoNewWindow, [switch]$PassThru, $RedirectStandardOutput, $RedirectStandardError)
        Set-Content -LiteralPath $RedirectStandardOutput -Value 'simulated'
        $seen = [ordered]@{}
        foreach ($item in @(Get-ChildItem env:BOGDY_*, env:VICTORY_* -ErrorAction SilentlyContinue)) { $seen[$item.Name] = $item.Value }
        $global:captured = @{ env = $seen; args = @($ArgumentList | ForEach-Object { "$_".Trim('"') }) }
        $p = [pscustomobject]@{ Handle = 0; ExitCode = 0 }
        $p | Add-Member -MemberType ScriptMethod -Name WaitForExit -Value { } -PassThru
    }
    $script = Join-Path $spec.root "scripts\$(if ($spec.mode -eq 'play') { 'PLAY_AMD.ps1' } else { 'PREPARE_AMD.ps1' })"
    $arguments = @{ Executable = (Join-Path $spec.root 'morelarpvnz-amd.exe'); GameDirectory = $spec.game; CacheDirectory = $spec.cache
        LogDirectory = $spec.logs; DataDirectory = $spec.data }
    # The launcher passes its texture profile to PLAY_AMD.ps1 as an argument too.
    if ($spec.mode -eq 'play' -and $spec.env.PSObject.Properties['VICTORY_TEXTURE_PROFILE']) { $arguments.TextureProfile = $spec.env.VICTORY_TEXTURE_PROFILE }
    & $script @arguments
    if (!$global:captured) { throw 'the script did not reach the engine start' }
    Write-Output "@@PARITY@@$($global:captured | ConvertTo-Json -Compress -Depth 4)"
    exit 0
}

$root = Split-Path -Parent $PSScriptRoot
$linux = Join-Path $root 'linux'
$problems = [System.Collections.Generic.List[string]]::new()
$windows = 'ENV_AMD.ps1', 'PLAY_AMD.ps1', 'PREPARE_AMD.ps1', 'START_CHECKS_AMD.ps1', 'START_PACKAGE.cmd'

function Get-CodeText([string]$Name) {
    $comment = if ($Name -like '*.cmd') { '^\s*rem\b' } else { '^\s*#' }
    (@(Get-Content -LiteralPath (Join-Path $PSScriptRoot $Name)) | Where-Object { $_.Trim() -and $_ -notmatch $comment } |
        ForEach-Object { $_.TrimEnd() }) -join "`n"
}

# 3. Fingerprint.
$record = Join-Path $linux 'windows-scripts.sha256'
$now = @(foreach ($name in $windows) {
    $bytes = [Text.Encoding]::UTF8.GetBytes((Get-CodeText $name))
    "$([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant())  $name"
})
if ($Update) { [IO.File]::WriteAllText($record, (($now -join "`n") + "`n")) }
elseif (!(Test-Path -LiteralPath $record)) { $problems.Add('linux\windows-scripts.sha256 is missing: run with -Update') }
else {
    $old = @(Get-Content -LiteralPath $record)
    foreach ($line in $now) {
        if ($line -notin $old) { $problems.Add("$(($line -split '\s+')[1]) changed since the Linux port: port it to linux\, then run CHECK_LINUX_PARITY.ps1 -Update") }
    }
}

# 2. Names.
$windowsOnly = @{
    'BOGDY_D3D12_DRED'            = 'device-removed data: vkd3d-proton has only stubs'
    'BOGDY_LOG'                   = 'PLAY_AMD -TextureLevelsLog / -MemoryLog: set by hand'
    'BOGDY_DENORMALS'             = 'PLAY_AMD -FlushDenormals: set BOGDY_DENORMALS by hand'
    'BOGDY_ARENA_KEEP'            = 'PLAY_AMD -Experiment: set by hand'
    'BOGDY_NO_SPEED_DROP'         = 'PLAY_AMD -Experiment: set by hand'
    'BOGDY_AMD_VRAM_PCT'          = 'PLAY_AMD -Experiment hang-retreat: set BOGDY_AMD_VRAM_PCT by hand'
    'VICTORY_PWSH'                = 'START_PACKAGE.cmd hands the resolved pwsh.exe to the Windows engine (Discord helper); Linux has no PowerShell 7 to find'
}
$shell = (Get-ChildItem -LiteralPath $linux -Filter *.sh | ForEach-Object { Get-Content -LiteralPath $_.FullName -Raw }) -join "`n"
$codeText = ($windows | ForEach-Object { Get-CodeText $_ }) -join "`n"
foreach ($name in ([regex]::Matches($codeText, '(?<![A-Za-z])(BOGDY|VICTORY)_[A-Z0-9_]*[A-Z0-9]') | ForEach-Object Value | Sort-Object -Unique)) {
    if ($shell -notmatch "\b$name\b" -and !$windowsOnly.ContainsKey($name)) { $problems.Add("$name is in the Windows scripts and not in linux\") }
}
$envText = Get-CodeText 'ENV_AMD.ps1'
$keys = @(
    foreach ($m in [regex]::Matches($envText, '\$k -in @\(([^)]*)\)')) { foreach ($q in [regex]::Matches($m.Groups[1].Value, "'([A-Z0-9_]+)'")) { $q.Groups[1].Value } }
    foreach ($m in [regex]::Matches($envText, "\`$k -eq '([A-Z0-9_]+)'")) { $m.Groups[1].Value }
) | Sort-Object -Unique
if (!$keys) { throw 'Cannot parse the launcher keys' }
$portText = Get-Content -LiteralPath (Join-Path $linux 'env_amd.sh') -Raw
foreach ($k in $keys) { if ($portText -notmatch "(?m)^\s*([A-Z0-9_]+\|)*$k(\|[A-Z0-9_]+)*\)") { $problems.Add("launcher key $k has no case in linux\env_amd.sh") } }

# 1. Behaviour.
$git = (Get-Command git -ErrorAction Stop).Source
$bash = @((Join-Path (Split-Path (Split-Path $git)) 'bin\bash.exe'), (Join-Path (Split-Path (Split-Path (Split-Path $git))) 'bin\bash.exe'),
    "$env:ProgramFiles\Git\bin\bash.exe") | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (!$bash) { throw 'Git Bash not found (bin\bash.exe of Git for Windows)' }
$pwsh = (Get-Process -Id $PID).Path

$gb = 1GB
$xt = '1002|AMD Radeon RX 9060 XT'
$saved = "[video]`r`nresolution = 1920x1080`r`nanisotropy = default`r`ntex_lod_scale_global = default`r`nhost_ray_tracing = off`r`npicture_mode = series-s`r`nultrawide = On`r`n"
$picked = "resolution = 3440x1440`nresolution_picked = 1080p-to-1440p`nanisotropy = 8x`npicture_mode = series-x`n"
$allKeys = 'XESS_FG=1;FRAME_GENERATOR=fsr;HDR=0;RT=hardware;UPSCALER_SCALE=quality;FRAME_GENERATION=2x;GPU_VENDOR=AMD;MFG_UNLOCKER=1;' +
    'VEHICLE_AUTO_CENTER=OFF;REVERB_BYPASS=1;ULTRAWIDE=on;STREAM_BUDGET_MB=3000;CARD_BUDGET_MB=9000;VRAM_TARGET_PCT=80;AMD_VRAM_PCT=75;' +
    'KEPT_MIPS_MB=1500;DSTORAGE_WORKERS=6;INFLATE_CACHE_MB=512;VRAM_GUARD=0;RT=bad value;UNKNOWN=1;noequals'
$scenarios = @(
    @{ name = 'first run, 16 GB Radeon'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440 }
    @{ name = 'first run, 8 GB, 1080p'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080 }
    @{ name = 'first run, 8 GB, 64 GB RAM'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 64 * $gb; cpus = 16; height = 1080 }
    @{ name = 'first run, exactly 8.5 GiB, 64 GB RAM'; gpus = '1002|AMD Radeon RX 6650 XT'; vram = [long](8.5 * $gb); ram = 64 * $gb; cpus = 16; height = 1080 }
    @{ name = 'first run, just above 8.5 GiB, 64 GB RAM'; gpus = '1002|AMD Radeon RX 6650 XT'; vram = [long](8.5 * $gb) + 1; ram = 64 * $gb; cpus = 16; height = 1080 }
    @{ name = 'VRAM saving off, 8 GB, 64 GB RAM'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 64 * $gb; cpus = 16; height = 1080
        env = @{ VICTORY_VRAM_SAVING = '0' } }
    @{ name = 'first run, 10 GB, 64 GB RAM'; gpus = '1002|AMD Radeon RX 6700'; vram = 10 * $gb; ram = 64 * $gb; cpus = 16; height = 1440 }
    @{ name = 'first run, 12 GB, 64 GB RAM'; gpus = '1002|AMD Radeon RX 6700 XT'; vram = 12 * $gb; ram = 64 * $gb; cpus = 16; height = 1440 }
    @{ name = 'first run, 6 GB RDNA 1'; gpus = '1002|AMD Radeon RX 5600 XT'; vram = 6 * $gb; ram = 8 * $gb; cpus = 8; height = 1080 }
    # V2.7: the first install's settings go by the card's own memory (Get-BogdyFirstInstallPlan / bogdy_first_install_plan).
    @{ name = 'first run, 4 GiB'; gpus = '1002|AMD Radeon RX 6500 XT'; vram = 4 * $gb; ram = 16 * $gb; cpus = 8; height = 1080 }
    @{ name = 'first run, exactly 4.5 GiB'; gpus = '1002|AMD Radeon RX 6500 XT'; vram = [long](4.5 * $gb); ram = 16 * $gb; cpus = 8; height = 1080 }
    @{ name = 'first run, 6 GiB RDNA 2'; gpus = '1002|AMD Radeon RX 6600M'; vram = 6 * $gb; ram = 16 * $gb; cpus = 12; height = 1080 }
    @{ name = 'first run, exactly 6.5 GiB'; gpus = '1002|AMD Radeon RX 6600M'; vram = [long](6.5 * $gb); ram = 16 * $gb; cpus = 12; height = 1080 }
    @{ name = 'first run, just under 11 GiB'; gpus = '1002|AMD Radeon RX 6700'; vram = 11 * $gb - 1; ram = 32 * $gb; cpus = 12; height = 1440 }
    @{ name = 'first run, 12282 MiB (a 12 GB card as it reports)'; gpus = '1002|AMD Radeon RX 6700 XT'; vram = 12282 * 1MB; ram = 32 * $gb; cpus = 12; height = 1440 }
    @{ name = 'first run, just under 15 GiB'; gpus = '1002|AMD Radeon RX 6800'; vram = 15 * $gb - 1; ram = 32 * $gb; cpus = 16; height = 1440 }
    @{ name = 'first run, Ryzen graphics, 2 GiB reserve'; gpus = '1002|AMD Radeon(TM) Graphics'; vram = 2 * $gb; ram = 16 * $gb; cpus = 16; height = 1080 }
    @{ name = 'first run, Radeon 8060S, 8 GiB reserve'; gpus = '1002|AMD Radeon(TM) 8060S Graphics'; vram = 8 * $gb; ram = 32 * $gb; cpus = 16; height = 1600 }
    @{ name = 'first run, Radeon 780M, size unknown'; gpus = '1002|AMD Radeon 780M'; vram = 0; ram = 16 * $gb; cpus = 16; height = 1080 }
    @{ name = 'first run, unnamed AMD adapter, 1 GiB'; gpus = '1002|AMD Display Adapter'; vram = 1 * $gb; ram = 16 * $gb; cpus = 8; height = 1080 }
    @{ name = 'first run, Ryzen graphics beside an RX 7600'; gpus = '1002|AMD Radeon(TM) Graphics;1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 32 * $gb; cpus = 16; height = 1440 }
    @{ name = 'first run, RX 480 as its driver names it'; gpus = '1002|Radeon (TM) RX 480 Graphics'; vram = 8 * $gb; ram = 16 * $gb; cpus = 8; height = 1080 }
    @{ name = 'first run, 4 GiB, VRAM saving off'; gpus = '1002|AMD Radeon RX 6500 XT'; vram = 4 * $gb; ram = 16 * $gb; cpus = 8; height = 1080
        env = @{ VICTORY_VRAM_SAVING = '0' } }
    # V3.0: the launcher's ray tracing On no longer writes VICTORY_F10_START (the engine does not read it): never set, a caller's left as it is.
    @{ name = 'launcher RT on, first run, 6 GiB (stays off)'; gpus = '1002|AMD Radeon RX 6600M'; vram = 6 * $gb; ram = 16 * $gb; cpus = 12; height = 1080
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=hardware' }; expect = @{ VICTORY_F10_START = '(unset)'; BOGDY_RT = 'hardware' } }
    @{ name = 'launcher RT on, first run, Ryzen graphics (stays off)'; gpus = '1002|AMD Radeon(TM) Graphics'; vram = 2 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=hardware' }; expect = @{ VICTORY_F10_START = '(unset)' } }
    @{ name = 'launcher RT on, F10 off, 8 GiB (caller''s F10 start kept, no raise)'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        ini = "ray_tracing = off`n"; env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware'; VICTORY_F10_START = 'upscaler=fsr' }
        expect = @{ VICTORY_F10_START = 'upscaler=fsr' } }
    @{ name = 'launcher RT on, F10 off, 4 GiB (stays off)'; gpus = '1002|AMD Radeon RX 6500 XT'; vram = 4 * $gb; ram = 16 * $gb; cpus = 8; height = 1080
        ini = "ray_tracing = off`n"; env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware' }; expect = @{ VICTORY_F10_START = '(unset)' } }
    @{ name = 'launcher RT on, F10 off, 10 GiB (no raise)'; gpus = '1002|AMD Radeon RX 6700'; vram = 10 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = off`n"; env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware' }; expect = @{ VICTORY_F10_START = '(unset)' } }
    @{ name = 'launcher RT on, F10 off, 16 GiB (no raise)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = off`n"; env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware' }; expect = @{ VICTORY_F10_START = '(unset)' } }
    @{ name = 'launcher RT on, F10 off, GeForce 6 GiB (no raise)'; gpus = '10de|NVIDIA GeForce RTX 4050 Laptop GPU'; vram = 6 * $gb; ram = 16 * $gb; cpus = 12; height = 1080
        ini = "ray_tracing = off`n"; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=NVIDIA;RT=hardware' }; expect = @{ VICTORY_F10_START = '(unset)' } }
    # V2.7: the pacing tuning is set on every start, as in V2.6.0 (inert without AMD's swap chain), whatever the proxy says.
    # V2.7 (user-tested 18-12-2026 run M): an RX 9000 gets AMD's swap chain with the hudless copy; an older Radeon the
    # scripts' 0 and no hudless copy, as in V2.6.0; a value the caller set wins.
    @{ name = 'FG proxy not said, RX 9000: AMD''s swap chain, hudless (V2.7 run M)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        expect = @{ BOGDY_FSR_FG_PROXY = '1'; BOGDY_FSR_HUDLESS = '1'; BOGDY_FSR_FG_PROXY_HUDLESS = '1'; BOGDY_FSR_FG_PACING_TUNING = '1'; BOGDY_RETIRE_HOLD = '1'; BOGDY_EMPTY_HEAP_RELEASE_S = '10' } }
    @{ name = 'FG proxy not said, RX 7600 (the scripts'' 0, as V2.6.0)'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        expect = @{ BOGDY_FSR_FG_PROXY = '0'; BOGDY_FSR_HUDLESS = '(unset)'; BOGDY_FSR_FG_PROXY_HUDLESS = '(unset)'; BOGDY_FSR_FG_PACING_TUNING = '1'; BOGDY_ASYNC_SAVES = '1' } }
    @{ name = 'FG proxy 0 set by the caller on an RX 9000 wins'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = '0' }; expect = @{ BOGDY_FSR_FG_PROXY = '0'; BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'FG proxy 1: pacing tuning'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = '1' }; expect = @{ BOGDY_FSR_FG_PROXY = '1'; BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'FG proxy on: pacing tuning'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = ' on ' }; expect = @{ BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'FG proxy auto (the engine''s own pick): pacing tuning'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = 'auto' }; expect = @{ BOGDY_FSR_FG_PROXY = 'auto'; BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'FG proxy OFF in capitals (not read as off by the engine): pacing tuning'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = 'OFF' }; expect = @{ BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'FG proxy 0: pacing tuning as V2.6.0'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = '0' }; expect = @{ BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'FG proxy off: pacing tuning as V2.6.0'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PROXY = 'off' }; expect = @{ BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'pacing tuning set by the caller, proxy 0'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_FSR_FG_PACING_TUNING = '1' }; expect = @{ BOGDY_FSR_FG_PACING_TUNING = '1' } }
    @{ name = 'saved settings, 12 GB'; gpus = '1002|AMD Radeon RX 6700 XT'; vram = 12 * $gb; ram = 16 * $gb; cpus = 16; height = 1440; ini = $saved }
    @{ name = 'GeForce beside a Ryzen'; gpus = '1002|AMD Radeon(TM) Graphics;10de|NVIDIA GeForce RTX 4070'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 2160 }
    @{ name = 'other card'; gpus = '8086|Intel(R) Arc(TM) A770'; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440 }
    @{ name = 'Intel iGPU, launcher sends AMD'; gpus = '8086|Intel(R) UHD Graphics 770'; vram = 1 * $gb; ram = 16 * $gb; cpus = 12; height = 1080; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=off' } }
    @{ name = 'Ryzen iGPU + Arc, launcher sends AMD'; gpus = '1002|AMD Radeon(TM) Graphics;8086|Intel(R) Arc(TM) B580 Graphics'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 1440; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=off' }
        expect = @{ BOGDY_GPU_VENDOR = 'AMD'; BOGDY_HOST_MAX_WAVE = '32' } }
    # V2.8 hybrid laptops: the engine runs on the AMD adapter (vendor.rs amd_verdict), so the AMD values apply and the other
    # card's request and opt-in are dropped (V2.8: GPU_VENDOR=NVIDIA is no longer taken at all, so nothing is set).
    @{ name = 'hybrid: Ryzen iGPU + RTX 4070, other card asked, safe VRAM opt-in'; gpus = '1002|AMD Radeon(TM) Graphics;10de|NVIDIA GeForce RTX 4070'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 1440
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=NVIDIA;RT=off'; VICTORY_NV_SAFE_VRAM = '1' }
        expect = @{ BOGDY_GPU_VENDOR = '(unset)'; BOGDY_HOST_MAX_WAVE = '32'; BOGDY_VRAM_GUARD = '(unset)'; BOGDY_VRAM_TARGET_PCT = '88' } }
    @{ name = 'hybrid: Radeon 780M + Arc A770, no request'; gpus = '1002|AMD Radeon 780M;8086|Intel(R) Arc(TM) A770 Graphics'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        expect = @{ BOGDY_GPU_VENDOR = '(unset)'; BOGDY_HOST_MAX_WAVE = '32'; BOGDY_FEED_QUEUES = '1' } }
    @{ name = 'hybrid: Ryzen iGPU + Arc, Intel asked by hand'; gpus = '1002|AMD Radeon(TM) Graphics;8086|Intel(R) Arc(TM) B580 Graphics'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 1440
        env = @{ BOGDY_GPU_VENDOR = 'INTEL' }; expect = @{ BOGDY_GPU_VENDOR = 'AMD'; BOGDY_HOST_MAX_WAVE = '32' } }
    @{ name = 'Basic Render only, launcher sends AMD'; gpus = 'ROOT|Microsoft Basic Render Driver'; vram = 0; ram = 8 * $gb; cpus = 4; height = 1080; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=off' } }
    @{ name = 'no adapter listed, launcher sends AMD'; gpus = ''; vram = 0; ram = 8 * $gb; cpus = 4; height = 0; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=off' } }
    @{ name = 'no adapter listed, launcher sends NVIDIA'; gpus = ''; vram = 0; ram = 8 * $gb; cpus = 4; height = 0; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=NVIDIA;RT=off' } }
    @{ name = 'Basic Render only, launcher sends NVIDIA'; gpus = 'ROOT|Microsoft Basic Render Driver'; vram = 0; ram = 8 * $gb; cpus = 4; height = 1080; env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=NVIDIA;RT=off' } }
    @{ name = 'every launcher key'; gpus = $xt; vram = 16 * $gb; ram = 64 * $gb; cpus = 16; height = 1440; dlss = $true
        env = @{ VICTORY_LAUNCHER_SWITCHES = $allKeys; VICTORY_TEXTURE_ROOM_PERCENT = '97'; VICTORY_TEXTURE_PROFILE = 'max-distance'
            BOGDY_HOST_MAX_WAVE = '64'; BOGDY_NOT_A_SWITCH = '1'; BOGDY_LOG = 'info'; BOGDY_CACHE_DIR = 'C:/elsewhere' } }
    @{ name = 'picked size, switches off'; gpus = $xt; vram = 8 * $gb; ram = 32 * $gb; cpus = 12; height = 1440; ini = $picked
        env = @{ VICTORY_PICTURE_MODE = '1080p-to-1440p'; VICTORY_VRAM_SAVING = '0'; VICTORY_PREFETCH = '0'; VICTORY_STREAM_BUDGET_MB = '0'
            VICTORY_KEEP_SETTINGS = '1'; VICTORY_CARD_BUDGET_MB = '7000'; VICTORY_TEXTURE_ROOM_PERCENT = '80' } }
    @{ name = 'ray tracing off, RDNA 2'; gpus = '1002|AMD Radeon RX 6600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 12; height = 1080
        env = @{ BOGDY_RT = 'off'; VICTORY_PICTURE_MODE = 'series-s'; VICTORY_TEXTURE_PROFILE = 'detail' } }
    @{ name = 'ray tracing truly off'; gpus = '1002|AMD Radeon RX 6600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 12; height = 1080
        env = @{ BOGDY_RT = 'off'; VICTORY_RT_TRUE_OFF = '1'; BOGDY_RESOLUTION = '1280x720'; BOGDY_ULTRAWIDE = 'off' } }
    @{ name = 'launcher ray tracing on over F10 off'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = Off`r`nresolution = 1920x1080`r`n"
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware;RESOLUTION=1280x720'; VICTORY_F10_START = 'upscaler=fsr' } }
    @{ name = 'launcher ray tracing, F10 key given'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = off`n"
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware;RESOLUTION=bad'; VICTORY_F10_START = '!ray_tracing=low;x=1' } }
    @{ name = 'launcher RT off, resolution kept'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = off`n"
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware;RT=off;RESOLUTION=3440x1440'; BOGDY_RESOLUTION = '1600x900' } }
    # Audit A #2: launcher 2.0.0 (no VICTORY_LAUNCHER_VERSION, no settings.ini writes): its choices are forced for the start;
    # the game menu options win over the Play page's scale; launcher 2.2.0 (the marker) forces nothing.
    @{ name = 'launcher 2.0.0: RT off, PS5 on, scale, FG over a file with full RT'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = full`nbogdy_preset = off`n"
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=off;UPSCALER_SCALE=0.667;FRAME_GENERATION=2x;HDR=0'; BOGDY_PRESET_PS5 = '1'
            VICTORY_F10_START = 'upscaler_mode=balanced;!texture_detail=high'; VICTORY_PICTURE_MODE = 'series-x' }
        expect = @{ VICTORY_FORCE_RAY_TRACING = 'off'; VICTORY_FORCE_UPSCALER_MODE = 'balanced'; VICTORY_FORCE_FRAME_GENERATION = '2x'
            VICTORY_FORCE_HDR = 'off'; VICTORY_FORCE_TEXTURE_DETAIL = 'high'; VICTORY_FORCE_PICTURE_MODE = 'series-x'; ('VICTORY_FORCE_' + 'BOGDY' + '_PRESET') = 'ps5' } }
    @{ name = 'launcher 2.0.0: PS5 off, RT on raises a file''s off, scale alone'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = off`nbogdy_preset = ps5`n"
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'RT=hardware;UPSCALER_SCALE=0.5;PRESET_PS5=0'; VICTORY_FORCE_HDR = 'on' }
        expect = @{ VICTORY_FORCE_RAY_TRACING = 'full'; VICTORY_FORCE_UPSCALER_MODE = 'performance'; ('VICTORY_FORCE_' + 'BOGDY' + '_PRESET') = 'off'; VICTORY_FORCE_HDR = 'on' } }
    @{ name = 'launcher 2.2.0 (marker): nothing forced'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        ini = "ray_tracing = full`n"
        env = @{ VICTORY_LAUNCHER_SWITCHES = 'GPU_VENDOR=AMD;RT=off;UPSCALER_SCALE=0.667'; VICTORY_LAUNCHER_VERSION = '2.2.0'; BOGDY_PRESET_PS5 = '1' }
        expect = @{ VICTORY_FORCE_RAY_TRACING = '(unset)'; VICTORY_FORCE_UPSCALER_MODE = '(unset)'; ('VICTORY_FORCE_' + 'BOGDY' + '_PRESET') = '(unset)' } }
    @{ name = 'GeForce by choice'; gpus = "$xt;10de|NVIDIA GeForce RTX 3060"; vram = 12 * $gb; ram = 16 * $gb; cpus = 8; height = 1440
        env = @{ BOGDY_GPU_VENDOR = 'nvidia'; VICTORY_LAUNCHER_SWITCHES = 'REVERB_BYPASS=1' } }
    # V2.5 test4: pipeline family + drawn hold are AMD defaults only on a card of 8.5 GiB or less; a value the caller set wins; FAMILY=0 turns the pair off.
    # `expect` is checked on the Windows side's environment ('(unset)': must not be there).
    @{ name = 'pipelines default, AMD 16 GiB (test4: not set, every pipeline at the start)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        expect = @{ BOGDY_PIPELINE_FAMILY = '(unset)'; BOGDY_PIPELINE_HOLD = '(unset)' } }
    @{ name = 'pipelines, user forces both, AMD 16 GiB'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_PIPELINE_FAMILY = '1'; BOGDY_PIPELINE_HOLD = 'drawn' }; expect = @{ BOGDY_PIPELINE_FAMILY = '1'; BOGDY_PIPELINE_HOLD = 'drawn' } }
    @{ name = 'pipelines, user forces HOLD only, AMD 16 GiB'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_PIPELINE_HOLD = 'drawn' }; expect = @{ BOGDY_PIPELINE_FAMILY = '(unset)'; BOGDY_PIPELINE_HOLD = 'drawn' } }
    @{ name = 'pipelines, exactly 8.5 GiB'; gpus = '1002|AMD Radeon RX 6650 XT'; vram = [long](8.5 * $gb); ram = 32 * $gb; cpus = 16; height = 1080
        expect = @{ BOGDY_PIPELINE_FAMILY = '1'; BOGDY_PIPELINE_HOLD = 'drawn' } }
    @{ name = 'pipelines, just above 8.5 GiB'; gpus = '1002|AMD Radeon RX 6650 XT'; vram = [long](8.5 * $gb) + 1; ram = 32 * $gb; cpus = 16; height = 1080
        expect = @{ BOGDY_PIPELINE_FAMILY = '(unset)'; BOGDY_PIPELINE_HOLD = '(unset)' } }
    @{ name = 'pipelines default, AMD 8 GiB'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        expect = @{ BOGDY_PIPELINE_FAMILY = '1'; BOGDY_PIPELINE_HOLD = 'drawn' } }
    @{ name = 'pipelines, user FAMILY=0, AMD 16 GiB'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_PIPELINE_FAMILY = '0' }; expect = @{ BOGDY_PIPELINE_FAMILY = '0'; BOGDY_PIPELINE_HOLD = '(unset)' } }
    @{ name = 'pipelines, user FAMILY=0, AMD 8 GiB'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        env = @{ BOGDY_PIPELINE_FAMILY = '0' }; expect = @{ BOGDY_PIPELINE_FAMILY = '0'; BOGDY_PIPELINE_HOLD = '(unset)' } }
    @{ name = 'pipelines, user HOLD=all'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_PIPELINE_HOLD = 'all' }; expect = @{ BOGDY_PIPELINE_FAMILY = '(unset)'; BOGDY_PIPELINE_HOLD = 'all' } }
    @{ name = 'pipelines, user HOLD=all, AMD 8 GiB'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        env = @{ BOGDY_PIPELINE_HOLD = 'all' }; expect = @{ BOGDY_PIPELINE_FAMILY = '1'; BOGDY_PIPELINE_HOLD = 'all' } }
    @{ name = 'pipelines, GeForce is untouched'; gpus = '10de|NVIDIA GeForce RTX 4070'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 1440
        expect = @{ BOGDY_PIPELINE_FAMILY = '(unset)'; BOGDY_PIPELINE_HOLD = '(unset)' } }
    # V2.6 opt-in (PR #55): VICTORY_QUAD_LEAN=1 keeps quad variants only on a card of 20 GiB or more (or unknown).
    @{ name = 'quad default, 16 GiB and 32 GB RAM (as V2.5)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        expect = @{ BOGDY_KEEP_QUAD = 'all' } }
    @{ name = 'quad lean, 16 GiB and 32 GB RAM'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ VICTORY_QUAD_LEAN = '1' }; expect = @{ BOGDY_KEEP_QUAD = '(unset)'; BOGDY_KEEP_DRAWN_PIPELINES = '1' } }
    @{ name = 'quad lean, 24 GiB and 64 GB RAM'; gpus = '1002|AMD Radeon RX 7900 XTX'; vram = 24 * $gb; ram = 64 * $gb; cpus = 16; height = 2160
        env = @{ VICTORY_QUAD_LEAN = 'on' }; expect = @{ BOGDY_KEEP_QUAD = 'all' } }
    @{ name = 'quad lean, VRAM saving off (unknown card memory)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ VICTORY_QUAD_LEAN = '1'; VICTORY_VRAM_SAVING = '0' }; expect = @{ BOGDY_KEEP_QUAD = 'all' } }
    # V2.7 opt-in: VICTORY_LOAD_ALL_COMPUTE=1 sets BOGDY_AMD_LOAD_ALL_COMPUTE=1 with 24 GB of RAM or more; off by default.
    @{ name = 'load all compute, default (off)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        expect = @{ BOGDY_AMD_LOAD_ALL_COMPUTE = '(unset)' } }
    @{ name = 'load all compute, 32 GB RAM'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ VICTORY_LOAD_ALL_COMPUTE = '1' }; expect = @{ BOGDY_AMD_LOAD_ALL_COMPUTE = '1' } }
    @{ name = 'load all compute, exactly 24 GB RAM, 8 GiB card'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 24 * $gb; cpus = 12; height = 1080
        env = @{ VICTORY_LOAD_ALL_COMPUTE = 'On' }; expect = @{ BOGDY_AMD_LOAD_ALL_COMPUTE = '1'; BOGDY_PIPELINE_HOLD = 'drawn' } }
    @{ name = 'load all compute, 16 GB RAM (not set)'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440
        env = @{ VICTORY_LOAD_ALL_COMPUTE = '1' }; expect = @{ BOGDY_AMD_LOAD_ALL_COMPUTE = '(unset)' } }
    @{ name = 'load all compute, the caller''s 0 wins'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ VICTORY_LOAD_ALL_COMPUTE = '1'; BOGDY_AMD_LOAD_ALL_COMPUTE = '0' }; expect = @{ BOGDY_AMD_LOAD_ALL_COMPUTE = '0' } }
    @{ name = 'load all compute, not an AMD card: untouched'; gpus = '10de|NVIDIA GeForce RTX 4070'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 1440
        env = @{ VICTORY_LOAD_ALL_COMPUTE = '1' }; expect = @{ BOGDY_AMD_LOAD_ALL_COMPUTE = '(unset)' } }
    # Issue #87: an explicit skip_intro = off (or VICTORY_SKIP_INTRO=0) drops -skipToIIS; 'default' keeps it.
    @{ name = 'intro, skip_intro = off'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440; ini = "skip_intro = Off`r`n"; skip = $false }
    @{ name = 'intro, skip_intro = default'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440; ini = "skip_intro = default`n"; skip = $true }
    @{ name = 'intro, VICTORY_SKIP_INTRO=0'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440; env = @{ VICTORY_SKIP_INTRO = '0' }; skip = $false }
    @{ name = 'intro, VICTORY_SKIP_INTRO=1 over the file off'; gpus = $xt; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440
        ini = "skip_intro = off`n"; env = @{ VICTORY_SKIP_INTRO = '1' }; skip = $true }
    # V2.6 safety net after a GPU hang (ENV_AMD.ps1 Use-BogdySlabReuseFallback; play only, AMD only). `slab`: the count file
    # left in both sides' logs folders; `reuse`: the BOGDY_COPY_SLAB_REUSE the play start must get ('(unset)': none; the
    # prepare start keeps the caller's); `left`: the count after the play start ('(none)': no file; prepare leaves it).
    @{ name = 'hang safety net, 3 starts left, the caller asks for the reuse'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_COPY_SLAB_REUSE = '1' }; slab = "3`r`n20261217-x-runtime.log: host GPU device removed`r`n"; reuse = '0'; left = '2' }
    @{ name = 'hang safety net, the last start'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        slab = "1`n20261217-x-runtime.log: DXGI_ERROR_DEVICE_HUNG`n"; reuse = '0'; left = '(none)' }
    @{ name = 'hang safety net, a count above 3'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        slab = "9`n"; reuse = '0'; left = '2' }
    @{ name = 'hang safety net, a count not readable, 8 GB'; gpus = '1002|AMD Radeon RX 7600'; vram = 8 * $gb; ram = 16 * $gb; cpus = 16; height = 1080
        slab = "several`n"; reuse = '0'; left = '(none)' }
    @{ name = 'hang safety net, a count spent'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        slab = "0`n"; reuse = '(unset)'; left = '(none)' }
    @{ name = 'hang safety net off (VICTORY_HANG_FALLBACK=0)'; gpus = $xt; vram = 16 * $gb; ram = 32 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_COPY_SLAB_REUSE = '1'; VICTORY_HANG_FALLBACK = '0' }; slab = "3`n"; reuse = '1'; left = '3' }
    @{ name = 'hang safety net, a GeForce is untouched'; gpus = '10de|NVIDIA GeForce RTX 4070'; vram = 12 * $gb; ram = 32 * $gb; cpus = 16; height = 1440
        slab = "3`n"; reuse = '(unset)'; left = '3' }
    @{ name = 'hang safety net, an Intel card is untouched'; gpus = '8086|Intel(R) Arc(TM) A770'; vram = 16 * $gb; ram = 16 * $gb; cpus = 12; height = 1440
        env = @{ BOGDY_COPY_SLAB_REUSE = '1' }; slab = "2`n"; reuse = '1'; left = '2' }
)

function Format-Value([string]$Name, [string]$Value) {
    if ($Name -match '_(DIR|PATH)$') { return $Value.Replace('\', '/') }
    $Value
}

$temp = Join-Path ([IO.Path]::GetTempPath()) "victory-parity-$PID-$([guid]::NewGuid().ToString('N').Substring(0,8))"
$before = @{}
foreach ($item in @(Get-ChildItem env:BOGDY_*, env:VICTORY_*, env:PARITY_*, env:DOTNET_PROCESSOR_COUNT -ErrorAction SilentlyContinue)) { $before[$item.Name] = $item.Value }
function Clear-CheckEnvironment { foreach ($item in @(Get-ChildItem env:BOGDY_*, env:VICTORY_*, env:PARITY_* -ErrorAction SilentlyContinue)) { Remove-Item "env:$($item.Name)" } }
try {
    $n = 0
    foreach ($s in $scenarios) {
        $n++
        foreach ($mode in 'play', 'prepare') {
            $dir = Join-Path $temp "$n-$mode"
            $release = Join-Path $dir 'root'
            New-Item -ItemType Directory -Force (Join-Path $release 'scripts'), (Join-Path $release 'fsr'), (Join-Path $dir 'game'), (Join-Path $dir 'logs'), (Join-Path $dir 'logs-sh') | Out-Null
            if ($s.ContainsKey('dlss')) { New-Item -ItemType Directory -Force (Join-Path $release 'dlss') | Out-Null }
            foreach ($name in 'ENV_AMD.ps1', 'PLAY_AMD.ps1', 'PREPARE_AMD.ps1', 'START_CHECKS_AMD.ps1', 'engine-switches.txt', 'default-settings.ini') {
                Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination (Join-Path $release 'scripts')
            }
            New-Item -ItemType File (Join-Path $release 'morelarpvnz-amd.exe'), (Join-Path $dir 'game\game_scarlett_master.exe') | Out-Null
            foreach ($side in 'win', 'sh') {
                New-Item -ItemType Directory -Force (Join-Path $dir "data-$side") | Out-Null
                if ($s.ContainsKey('ini')) {
                    New-Item -ItemType Directory -Force (Join-Path $dir "data-$side\7952987A") | Out-Null
                    [IO.File]::WriteAllText((Join-Path $dir "data-$side\7952987A\settings.ini"), $s.ini)
                }
            }
            # The safety net's count after a GPU hang, the same in both sides' logs folders (logs: Windows, logs-sh: Linux).
            if ($s.ContainsKey('slab')) { foreach ($l in 'logs', 'logs-sh') { [IO.File]::WriteAllText((Join-Path $dir "$l\gpu-hang-slab-reuse-off.txt"), $s.slab) } }
            $vars = if ($s.ContainsKey('env')) { $s.env } else { @{} }
            $fwd = { param($p) $p.Replace('\', '/') }
            $spec = @{ mode = $mode; root = $release; game = (Join-Path $dir 'game'); cache = (Join-Path $dir 'cache'); data = (Join-Path $dir 'data-win')
                logs = (Join-Path $dir 'logs'); gpus = $s.gpus; vram = [long]$s.vram; ram = [long]$s.ram; height = $s.height; env = $vars }
            $specFile = Join-Path $dir 'spec.json'
            $spec | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $specFile -Encoding utf8

            Clear-CheckEnvironment
            $env:DOTNET_PROCESSOR_COUNT = "$($s.cpus)"
            $out = & $pwsh -NoProfile -File $PSCommandPath -Child $specFile 2>&1
            $line = @($out | ForEach-Object { "$_" } | Where-Object { $_.StartsWith('@@PARITY@@') }) | Select-Object -Last 1
            if (!$line) { throw "$($s.name) ($mode): the Windows side failed:`n$($out -join "`n")" }
            $win = $line.Substring(10) | ConvertFrom-Json

            Clear-CheckEnvironment
            foreach ($k in $vars.Keys) { Set-Item "env:$k" $vars[$k] }
            $env:PARITY_GPUS = $s.gpus; $env:PARITY_VRAM = "$([long]$s.vram)"; $env:PARITY_RAM = "$([long]$s.ram)"
            $env:PARITY_CPUS = "$($s.cpus)"; $env:PARITY_HEIGHT = "$($s.height)"
            $out = & $bash (& $fwd (Join-Path $linux 'tests\parity_dump.sh')) $mode (& $fwd $release) (& $fwd $spec.cache) `
                (& $fwd (Join-Path $dir 'data-sh')) (& $fwd $spec.game) (& $fwd (Join-Path $dir 'logs-sh')) 2>&1
            if ($LASTEXITCODE -ne 0) { throw "$($s.name) ($mode): the Linux side failed:`n$($out -join "`n")" }
            Clear-CheckEnvironment

            $sh = @{}; $shArgs = @()
            foreach ($l in $out | ForEach-Object { "$_" }) {
                if ($l.StartsWith('@E ')) { $k, $v = $l.Substring(3).Split('=', 2); $sh[$k] = Format-Value $k $v }
                elseif ($l.StartsWith('@A ')) { $shArgs += $l.Substring(3) }
            }
            $expected = @{}
            foreach ($p in $win.env.PSObject.Properties) { $expected[$p.Name] = Format-Value $p.Name ($p.Value.Replace('data-win', 'data-sh')) }
            foreach ($k in @($expected.Keys) + @($sh.Keys) | Sort-Object -Unique) {
                $a = if ($expected.ContainsKey($k)) { $expected[$k] } else { '(unset)' }
                $b = if ($sh.ContainsKey($k)) { $sh[$k] } else { '(unset)' }
                if ($a -cne $b) { $problems.Add("$($s.name) ($mode): $k Windows '$a', Linux '$b'") }
            }
            if ($s.ContainsKey('expect')) {
                foreach ($k in $s.expect.Keys) {
                    $prop = $win.env.PSObject.Properties[$k]
                    $got = if ($prop) { "$($prop.Value)" } else { '(unset)' }
                    if ($got -cne $s.expect[$k]) { $problems.Add("$($s.name) ($mode): $k expected '$($s.expect[$k])', Windows gave '$got'") }
                }
            }
            if ($s.ContainsKey('slab')) {
                $prop = $win.env.PSObject.Properties['BOGDY_COPY_SLAB_REUSE']
                $got = if ($prop) { "$($prop.Value)" } else { '(unset)' }
                $want = if ($mode -eq 'play') { $s.reuse } elseif ($vars.ContainsKey('BOGDY_COPY_SLAB_REUSE')) { $vars['BOGDY_COPY_SLAB_REUSE'] } else { '(unset)' }
                if ($got -cne $want) { $problems.Add("$($s.name) ($mode): BOGDY_COPY_SLAB_REUSE expected '$want', Windows gave '$got'") }
                $wantLeft = if ($mode -eq 'play') { $s.left } else { ($s.slab -split "`r?`n")[0].Trim() }
                foreach ($l in 'logs', 'logs-sh') {
                    $f = Join-Path $dir "$l\gpu-hang-slab-reuse-off.txt"
                    $left = if (Test-Path -LiteralPath $f) { "$(Get-Content -LiteralPath $f -TotalCount 1 | Select-Object -First 1)".Trim() } else { '(none)' }
                    if ($left -cne $wantLeft) { $problems.Add("$($s.name) ($mode): safety net count in $l expected '$wantLeft', found '$left'") }
                }
            }
            # The Linux side gets forward-slash paths; the title's path is compared the same way.
            $a = (@($win.args) | ForEach-Object { "$_".Replace('\', '/') }) -join ' '
            $b = ($shArgs | ForEach-Object { "$_".Replace('\', '/') }) -join ' '
            if ($a -cne $b) { $problems.Add("$($s.name) ($mode): arguments Windows '$a', Linux '$b'") }
            # `skip`: whether the play start passes the title's -skipToIIS (issue #87).
            if ($mode -eq 'play' -and $s.ContainsKey('skip') -and ((@($win.args) -contains '-skipToIIS') -ne $s.skip)) { $problems.Add("$($s.name) (play): -skipToIIS expected $($s.skip), arguments '$a'") }
            foreach ($file in '7952987A\settings.ini', '7952987A\victory-tested-settings-v23', '7952987A\settings.ini.bak-v23') {
                $w = Join-Path $dir "data-win\$file"; $l = Join-Path $dir "data-sh\$file"
                $wh = if (Test-Path -LiteralPath $w) { (Get-FileHash -LiteralPath $w).Hash } else { '(none)' }
                $lh = if (Test-Path -LiteralPath $l) { (Get-FileHash -LiteralPath $l).Hash } else { '(none)' }
                if ($wh -ne $lh) { $problems.Add("$($s.name) ($mode): $file differs") }
            }
        }
    }
}
finally {
    Clear-CheckEnvironment
    Remove-Item env:DOTNET_PROCESSOR_COUNT -ErrorAction SilentlyContinue
    foreach ($k in $before.Keys) { Set-Item "env:$k" $before[$k] }
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Recurse -Force }
}

if ($problems.Count) { $problems | ForEach-Object { Write-Output "DRIFT  $_" }; exit 1 }
Write-Output "linux parity: $($scenarios.Count) simulated PCs (play and prepare), $($keys.Count) launcher keys: the same as Windows"
