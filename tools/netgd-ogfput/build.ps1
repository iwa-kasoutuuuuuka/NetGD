<#
.SYNOPSIS  Builds netgd-ogfput.elf with the DreamSDK toolchain (same layout as tools\netgd-fwupd\build.ps1) and
           prepares its host\ folder (the /pc/ folder the program reads NETGD.OGF from).
.DESCRIPTION
  Needs the Dreamcast-Dev-Tools-for-BBA scripts: set $env:BBA_TOOLS to that repository's folder (or pass -BbaTools).
  -Image <NETGD.OGF> copies a FILLED update image (tools\fwimage\fwimage.py --layout 16k build --format 3 --fill,
  or fwimage.py --layout 16k fill) to host\NETGD.OGF and checks it with fwimage.py inspect when python is available.
  The program writes nothing before the drive identified itself as NetGD b4 with the update feature, and installs
  nothing before A or START is held on the confirmation screen.
.EXAMPLE   .\build.ps1 -BbaTools H:\DC\tools\dc-bba-tools -Image ..\..\out\b8\NETGD.OGF
#>
param([string]$BbaTools = $env:BBA_TOOLS, [string]$Image = '')
if (-not $BbaTools -or -not (Test-Path (Join-Path $BbaTools 'scripts\_common.ps1'))) {
    throw 'Set $env:BBA_TOOLS (or -BbaTools) to the Dreamcast-Dev-Tools-for-BBA folder.'
}
. (Join-Path $BbaTools 'scripts\_common.ps1')

$hostDir = Join-Path $PSScriptRoot 'host'
New-Item -ItemType Directory -Force $hostDir | Out-Null

if ($Image) {
    $img = (Resolve-Path $Image).Path
    $len = (Get-Item $img).Length
    if ($len -ne 114688) { Write-Host "warning: $img is $len bytes; a filled 6.0 image is 114688" -ForegroundColor Yellow }
    $py = Get-Command python -ErrorAction SilentlyContinue
    if ($py) {
        $fwimage = Join-Path $PSScriptRoot '..\fwimage\fwimage.py'
        & $py.Source $fwimage --layout 16k inspect $img | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "fwimage.py inspect refused $img" }
    }
    Copy-Item $img (Join-Path $hostDir 'NETGD.OGF') -Force
    Write-Host "Copied $img to $(Join-Path $hostDir 'NETGD.OGF')"
}

$rel = ConvertTo-PcPath $hostDir
$env:MSYS2_ARG_CONV_EXCL = '-DOGF_PATH_RAW='
Invoke-DreamSdkBash "make clean >/dev/null; make OGF_PATH='/pc$rel/NETGD.OGF'" $PSScriptRoot
Write-Host "Built $(Join-Path $PSScriptRoot 'netgd-ogfput.elf')  (reads /pc$rel/NETGD.OGF)"
Write-Host 'Send it with dc_run.ps1 (one shot), not under a watching dc_auto preset.'
