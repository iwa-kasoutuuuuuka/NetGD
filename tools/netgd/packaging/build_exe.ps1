# Build the NetGD Manager GUI as a one-folder app: tools\netgd\packaging\dist\netgd\netgd.exe
# Needs (once, with the user's OK):  py -3 -m pip install PySide6 pyinstaller
# Usage (PowerShell 5.1):  powershell -ExecutionPolicy Bypass -File tools\netgd\packaging\build_exe.ps1
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location $here
try {
    py -3 -c "import PySide6, PyInstaller" 2>$null
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'PySide6 / PyInstaller not installed:  py -3 -m pip install PySide6 pyinstaller'
        exit 2
    }
    py -3 -m PyInstaller --noconfirm --clean --distpath "$here\dist" --workpath "$here\build" "$here\netgd.spec"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Host "built: $here\dist\netgd\netgd.exe   (try: netgd.exe --demo)"
} finally {
    Pop-Location
}
