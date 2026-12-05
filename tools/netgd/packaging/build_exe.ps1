# Build the NetGD programs as one folder:  tools\netgd\dist\netgd\{netgd-gui.exe, netgd.exe, _internal\}
#   netgd-gui.exe  the GUI (windowed)        netgd.exe  the command line (console)
# Needs PySide6 and PyInstaller for Windows Python (py -3).
# Usage (PowerShell 5.1):  powershell -ExecutionPolicy Bypass -File tools\netgd\packaging\build_exe.ps1 [-NoSmoke]
param([switch]$NoSmoke)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path      # tools\netgd\packaging
$root = Split-Path -Parent $here                              # tools\netgd
$dist = Join-Path $root 'dist'
$work = Join-Path $root 'build'
Push-Location $root
try {
    & py -3 -c "import PySide6, PyInstaller" 2>$null
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'PySide6 / PyInstaller not installed:  py -3 -m pip install PySide6 pyinstaller'
        exit 2
    }
    & py -3 -m PyInstaller --noconfirm --clean --log-level WARN --distpath $dist --workpath $work (Join-Path $here 'netgd.spec')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $out = Join-Path $dist 'netgd'
    $mb = (Get-ChildItem $out -Recurse -File | Measure-Object -Sum Length).Sum / 1MB
    Write-Host ('built: {0}  ({1:N1} MB)' -f $out, $mb)
    if (-not $NoSmoke) {
        # quick check that both programs start (no network, no Dreamcast)
        & (Join-Path $out 'netgd.exe') --version
        if ($LASTEXITCODE -ne 0) { Write-Host 'netgd.exe --version FAILED'; exit 1 }
        $oldQpa = $env:QT_QPA_PLATFORM
        $env:QT_QPA_PLATFORM = 'offscreen'
        try {
            $p = Start-Process -FilePath (Join-Path $out 'netgd-gui.exe') -ArgumentList '--selftest' -PassThru -Wait
        } finally {
            $env:QT_QPA_PLATFORM = $oldQpa
        }
        if ($p.ExitCode -ne 0) { Write-Host ('netgd-gui.exe --selftest FAILED ({0})' -f $p.ExitCode); exit 1 }
        Write-Host 'smoke: netgd.exe --version OK, netgd-gui.exe --selftest OK'
    }
    Write-Host "next: $out\netgd-gui.exe   (or netgd-gui.exe --demo without a Dreamcast)"
} finally {
    Pop-Location
}
