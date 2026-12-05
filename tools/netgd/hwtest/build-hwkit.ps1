<#
.SYNOPSIS  Builds everything for the combined NetGD hardware session (docs\research\hw-session-2026-12.md) into one kit
           folder OUTSIDE the repository (default H:\netgd-test\hwkit) and prints sizes + SHA-256.  Re-runnable: run
           it again after merging fixes and the kit is rebuilt from the repository this script lives in.
.EXAMPLE   powershell -ExecutionPolicy Bypass -File tools\netgd\hwtest\build-hwkit.ps1
           ... -Skip exe,h8          # leave parts out (mgr, menu, fw, h8, ogfput, exe, files)
           ... -BigMiB 512           # a smaller big test file (default 1024 MiB)
.NOTES     Windows PowerShell 5.1, ASCII only.  Touches no hardware: no BBA, no dc-tool-ip, no probe, no SD card.
  Kit layout:
    mgr\      netgd-mgr.cdi / .elf (+ name.txt etc. from build\sd\netgd-mgr) - the NEW netgd-mgr for folder 178
    menu\     netgd-menu.elf (run from dcload-ip, test C)
    fw\       NETGD-v7n.OGF  product config with NETGD_B8_RD=v7n (filled, 114,688 B) + app ELF
              NETGD-h8-sderr50.OGF  (optional H8 test build: SD error injection, DIAG, no SDW)
              rollback-b8i-v7n.OGF / rollback-b8i-v6.OGF / rollback-b7v14.OGF  copies of the known OGFs
    ogfput\   netgd-ogfput-<name>.elf, one per OGF above (reads /pc/<kit>/fw/<name>.OGF; dc-tool-ip with /pc/ = H:\)
    exe\netgd\ netgd.exe, netgd-gui.exe (+ netgd-mgr.cdi/.elf next to them for install-mgr / start)
    files\    big-<N>MiB.bin, rnd-2MiB.bin (seeded pseudo-random bytes, no game data)
    MANIFEST.txt  commit, build switches, sizes, sha256, CRC32 of the test files
  The product switches are the b8i build's (LOG R225): features b4,resident, NETGD_B4_DIR=01, NETGD_B4_NOP=auto,
  DEFMT_RTT_BUFFER_SIZE=4096, everything else default (SDW on, DIAG off, CUE on, CDRD_PAD on), tag b8i7n.
#>
param(
    [string]$Out = 'H:\netgd-test\hwkit',
    [string[]]$Skip = @(),
    [int]$BigMiB = 1024,
    [string]$BbaTools = $(if ($env:BBA_TOOLS) { $env:BBA_TOOLS } else { 'H:\DC\tools\dc-bba-tools' }),
    [string]$BuildTag = 'b8i7n',
    # known OGFs copied into the kit as rollback / reference (a missing source keeps the kit's earlier copy)
    [string]$B8iV7n = 'H:\OpenGDEmu-wt-int\tools\pinfind\out\NETGD-b8i-v7n.OGF',
    [string]$B8iV6 = 'H:\OpenGDEmu-wt-int\tools\pinfind\out\NETGD-b8i-v6.OGF',
    [string]$B7v14 = 'H:\OpenGDEmu-b4\tools\pinfind\out\NETGD-b7v14.OGF'
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$Out = [IO.Path]::GetFullPath($Out)
if ($Out.StartsWith($repo.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase) -or $Out -ieq $repo) {
    throw "the kit folder $Out is inside the repository ${repo}: choose a folder outside it"
}
$util = Join-Path $PSScriptRoot 'hwkit_util.py'
$t0 = Get-Date
function Want([string]$part) { return -not ($Skip -contains $part) }
function Section([string]$s) { Write-Host ''; Write-Host "=== $s" -ForegroundColor Cyan }
function Run-Py([string[]]$a) {
    & py -3 @a | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "py -3 $($a -join ' ') failed ($LASTEXITCODE)" }
}
foreach ($d in 'mgr', 'menu', 'fw', 'ogfput', 'exe', 'files') { New-Item -ItemType Directory -Force (Join-Path $Out $d) | Out-Null }
$commit = (& git -C $repo rev-parse --short=8 HEAD).Trim()
$dirty = (& git -C $repo status --porcelain --untracked-files=no | Measure-Object).Count
Write-Host "repo $repo  commit $commit$(if ($dirty) { " (+$dirty modified files)" })  ->  $Out"
$fwNotes = @()

# ---------------------------------------------------------------- netgd-mgr (new, for folder 178)
if (Want 'mgr') {
    Section 'netgd-mgr: build.ps1 -Cdi (DreamSDK)'
    & (Join-Path $repo 'tools\netgd-mgr\build.ps1') -Cdi -BbaTools $BbaTools
    $m = Join-Path $repo 'tools\netgd-mgr'
    Copy-Item (Join-Path $m 'netgd-mgr.cdi'), (Join-Path $m 'netgd-mgr.elf') (Join-Path $Out 'mgr') -Force
}

# ---------------------------------------------------------------- netgd-menu (dcload, test C)
if (Want 'menu') {
    Section 'netgd-menu: build.ps1 (DreamSDK)'
    & (Join-Path $repo 'tools\netgd-menu\build.ps1') -BbaTools $BbaTools
    Copy-Item (Join-Path $repo 'tools\netgd-menu\netgd-menu.elf') (Join-Path $Out 'menu') -Force
}

# ---------------------------------------------------------------- firmware
function Build-Fw([string]$name, [hashtable]$envs, [string]$tag) {
    # one b4,resident build with exactly these NETGD_* switches (all others cleared), sealed, measured, filled
    $fwDir = Join-Path $repo 'mcu\netgd'
    $saved = @{}
    Get-ChildItem env: | Where-Object { $_.Name -like 'NETGD_*' -or $_.Name -like 'DEFMT_*' } | ForEach-Object { $saved[$_.Name] = $_.Value; Remove-Item "env:$($_.Name)" }
    try {
        foreach ($k in $envs.Keys) { Set-Item "env:$k" $envs[$k] }
        $env:NETGD_BUILD_TAG = $tag
        $env:DEFMT_RTT_BUFFER_SIZE = '4096'
        Write-Host ("  env: " + (($envs.Keys | Sort-Object | ForEach-Object { "$_=$($envs[$_])" }) -join ' ') + " NETGD_BUILD_TAG=$tag DEFMT_RTT_BUFFER_SIZE=4096")
        Push-Location $fwDir
        try {
            $ErrorActionPreference = 'Continue'      # cargo writes its progress to stderr
            & cargo build --release --no-default-features --features b4,resident 2>&1 | ForEach-Object { "$_" } | Select-String -Pattern 'error|warning: unused|Finished' | Out-Host
            $code = $LASTEXITCODE
            $ErrorActionPreference = 'Stop'
            if ($code -ne 0) { throw "cargo build failed ($code) for $name" }
        } finally { Pop-Location }
    } finally {
        Get-ChildItem env: | Where-Object { $_.Name -like 'NETGD_*' -or $_.Name -like 'DEFMT_*' } | ForEach-Object { Remove-Item "env:$($_.Name)" }
        foreach ($k in $saved.Keys) { Set-Item "env:$k" $saved[$k] }
    }
    $elf = Join-Path $fwDir 'target\thumbv7m-none-eabi\release\netgd'
    $fw = Join-Path $Out 'fw'
    $appElf = Join-Path $fw "$name-app.elf"
    $raw = Join-Path $env:TEMP "netgd-hwkit-$name-raw.OGF"
    $ogf = Join-Path $fw "NETGD-$name.OGF"
    $fwi = Join-Path $repo 'tools\fwimage\fwimage.py'
    Run-Py @($fwi, '--layout', '16k', 'seal', $elf, '-o', $appElf)
    Run-Py @($fwi, '--layout', '16k', 'build', '--elf', $appElf, '--target', '2e', '--format', '3', '-o', $raw)
    $insp = & py -3 $fwi --layout 16k inspect $raw | Out-String
    if ($insp -notmatch 'image 0: code .* len=(\d+)') { throw "fwimage inspect: no image length for $name" }
    $len = [int]$Matches[1]
    Remove-Item $raw -Force
    Run-Py @($fwi, '--layout', '16k', 'build', '--elf', $appElf, '--target', '2e', '--format', '3', '--fill', '-o', $ogf)
    $chk = & py -3 $fwi --layout 16k inspect $ogf | Out-String
    if ($chk -notmatch 'OK for SAM3U2E') { throw "fwimage inspect refused $ogf`n$chk" }
    $size = (Get-Item $ogf).Length
    if ($size -ne 114688) { throw "$ogf is $size bytes, a filled 6.0 image is 114688" }
    $limit = 114176
    $msg = "{0}: image {1:N0} B, limit {2:N0} B, margin {3:N0} B; filled OGF {4:N0} B" -f $name, $len, $limit, ($limit - $len), $size
    if ($len -gt $limit) { throw "too big: $msg" }
    Write-Host "  $msg" -ForegroundColor Green
    return $msg
}
if (Want 'fw') {
    Section 'firmware: product config, NETGD_B8_RD=v7n'
    $fwNotes += Build-Fw 'v7n' @{ NETGD_B4_DIR = '01'; NETGD_B4_NOP = 'auto'; NETGD_B8_RD = 'v7n' } $BuildTag
}
if (Want 'h8') {
    Section 'firmware: optional H8 test build (SD error injection every 50 reads, DIAG, no SDW, v7n)'
    $fwNotes += Build-Fw 'h8-sderr50' @{ NETGD_B4_DIR = '01'; NETGD_B4_NOP = 'auto'; NETGD_B8_RD = 'v7n'; NETGD_B7_SDERR_N = '50'; NETGD_B4_DIAG = '1'; NETGD_B4_SDW = '0' } 'h8sderr'
}
Section 'rollback / reference OGFs'
foreach ($p in @(@($B8iV7n, 'rollback-b8i-v7n.OGF'), @($B8iV6, 'rollback-b8i-v6.OGF'), @($B7v14, 'rollback-b7v14.OGF'))) {
    $dst = Join-Path $Out "fw\$($p[1])"
    if (Test-Path $p[0]) { Copy-Item $p[0] $dst -Force; Write-Host "  $($p[1]) <- $($p[0])" }
    elseif (Test-Path $dst) { Write-Host "  $($p[1]): source $($p[0]) missing, keeping the kit's copy" -ForegroundColor Yellow }
    else { Write-Host "  $($p[1]): source $($p[0]) missing and no copy in the kit" -ForegroundColor Red }
}

# ---------------------------------------------------------------- netgd-ogfput, one per OGF
if (Want 'ogfput') {
    Section 'netgd-ogfput (DreamSDK), one ELF per OGF in fw\'
    if (-not (Test-Path (Join-Path $BbaTools 'scripts\_common.ps1'))) { throw "Dreamcast-Dev-Tools-for-BBA not found at $BbaTools (-BbaTools)" }
    . (Join-Path $BbaTools 'scripts\_common.ps1')
    $og = Join-Path $repo 'tools\netgd-ogfput'
    if ($Out.Substring(0, 2) -ine 'H:') { Write-Host "  note: /pc/ paths assume dc-tool-ip runs on drive $($Out.Substring(0,2))" -ForegroundColor Yellow }
    foreach ($f in Get-ChildItem (Join-Path $Out 'fw') -Filter '*.OGF') {
        if ($f.FullName -match '\s') { throw "no spaces allowed in $($f.FullName) (dc-tool-ip /pc/ path)" }
        $name = $f.BaseName -replace '^NETGD-', ''
        $pc = '/pc' + (ConvertTo-PcPath $f.FullName)
        $env:MSYS2_ARG_CONV_EXCL = '-DOGF_PATH_RAW='
        Invoke-DreamSdkBash "make clean >/dev/null; make OGF_PATH='$pc'" $og
        Copy-Item (Join-Path $og 'netgd-ogfput.elf') (Join-Path $Out "ogfput\netgd-ogfput-$name.elf") -Force
        Write-Host "  netgd-ogfput-$name.elf reads $pc"
    }
    Invoke-DreamSdkBash 'make clean >/dev/null' $og
}

# ---------------------------------------------------------------- the GUI / CLI exe
if (Want 'exe') {
    Section 'netgd.exe / netgd-gui.exe (PyInstaller)'
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repo 'tools\netgd\packaging\build_exe.ps1')
    if ($LASTEXITCODE -ne 0) { throw "build_exe.ps1 failed ($LASTEXITCODE)" }
    $dst = Join-Path $Out 'exe\netgd'
    if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
    Copy-Item (Join-Path $repo 'tools\netgd\dist\netgd') $dst -Recurse
    foreach ($f in 'netgd-mgr.cdi', 'netgd-mgr.elf') {
        $s = Join-Path $Out "mgr\$f"
        if (Test-Path $s) { Copy-Item $s $dst -Force }
    }
}

# ---------------------------------------------------------------- synthetic test files
if (Want 'files') {
    Section "synthetic test files (seeded random, $BigMiB MiB + 2 MiB)"
    Run-Py @($util, 'gen', (Join-Path $Out "files\big-${BigMiB}MiB.bin"), "$BigMiB")
    Run-Py @($util, 'gen', (Join-Path $Out 'files\rnd-2MiB.bin'), '2', '--seed', '2')
}

# ---------------------------------------------------------------- manifest
Section 'manifest'
$lines = @("NetGD hardware kit  built $(Get-Date -Format 'yyyy-MM-dd HH:mm')  repo $repo  commit $commit$(if ($dirty) { " (+$dirty modified)" })")
$lines += $fwNotes
$lines += ''
$files = Get-ChildItem $Out -Recurse -File | Where-Object {
    $_.FullName -notlike "*\exe\netgd\_internal\*" -and $_.Extension -ne '.seed' -and $_.FullName -notlike "*\session\*" -and $_.Name -ne 'MANIFEST.txt'
} | Sort-Object FullName
foreach ($f in $files) {
    $rel = $f.FullName.Substring($Out.Length + 1)
    if ($f.Extension -eq '.bin' -and $rel -like 'files\*') {
        $j = & py -3 $util sums $f.FullName | ConvertFrom-Json
        $lines += ('{0,-44} {1,14:N0}  {2}  crc32 {3}' -f $rel, $f.Length, $j.sha256, $j.crc32)
    } else {
        $h = (Get-FileHash $f.FullName -Algorithm SHA256).Hash.ToLower()
        $lines += ('{0,-44} {1,14:N0}  {2}' -f $rel, $f.Length, $h)
    }
}
$ex = Join-Path $Out 'exe\netgd'
if (Test-Path $ex) { $lines += ('exe\netgd (whole folder)                     {0,14:N0}' -f ((Get-ChildItem $ex -Recurse -File | Measure-Object -Sum Length).Sum)) }
$lines | Set-Content -Encoding ASCII (Join-Path $Out 'MANIFEST.txt')
$lines | ForEach-Object { Write-Host $_ }
Write-Host ''
Write-Host ("done in {0:N0} s: {1}" -f ((Get-Date) - $t0).TotalSeconds, (Join-Path $Out 'MANIFEST.txt')) -ForegroundColor Green
