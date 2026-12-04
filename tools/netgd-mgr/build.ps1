<#
.SYNOPSIS  Builds netgd-mgr.elf (and optionally netgd-mgr.cdi) with the DreamSDK toolchain (KallistiOS).
.EXAMPLE   .\build.ps1                    # release ELF
           .\build.ps1 -Cdi               # ELF + CDI for GDmenu (standalone)
           .\build.ps1 -Debug             # -g -O0
           .\build.ps1 -NetIp 192.168.10.2
           .\build.ps1 -BbaTools H:\DC\tools\dc-bba-tools
.NOTES     Needs Dreamcast-Dev-Tools-for-BBA (scripts\_common.ps1: the DreamSDK location and Invoke-DreamSdkBash).
           -BbaTools, $env:BBA_TOOLS, or the default H:\DC\tools\dc-bba-tools.
           netgd-recv's sources are compiled in place (read-only); objects go to build\kos.
#>
param(
    [switch]$Debug,
    [switch]$Cdi,
    [string]$NetIp = '',
    [string]$BbaTools = $(if ($env:BBA_TOOLS) { $env:BBA_TOOLS } else { 'H:\DC\tools\dc-bba-tools' })
)

if (-not $BbaTools -or -not (Test-Path (Join-Path $BbaTools 'scripts\_common.ps1'))) {
    throw 'Dreamcast-Dev-Tools-for-BBA not found. Pass -BbaTools <folder> or set $env:BBA_TOOLS.'
}
. (Join-Path $BbaTools 'scripts\_common.ps1')

$opts = @()
if ($Debug) { $opts += 'DEBUG=1' }
if ($NetIp) { $opts += "NET_IP=$NetIp" }
$goal = if ($Cdi) { 'cdi' } else { 'all' }
Invoke-DreamSdkBash "make clean >/dev/null; make $goal $($opts -join ' ')" $PSScriptRoot
Write-Host "Built $(Join-Path $PSScriptRoot 'netgd-mgr.elf')"
if ($Cdi) {
    Write-Host "Built $(Join-Path $PSScriptRoot 'netgd-mgr.cdi')"
    Write-Host "SD folder: $(Join-Path $PSScriptRoot 'build\sd\netgd-mgr') (copy its files into a new folder on the card)"
}
