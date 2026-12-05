<#
.SYNOPSIS  Hardware test of the VMU writes through netgd-mgr (the A / B approval on the Dreamcast screen).
           Use a THROWAWAY VMU: the test writes to it, deletes from it and restores it.
.EXAMPLE   .\vmu-write-test.ps1                       # VMU in a1
           .\vmu-write-test.ps1 -Slot b1
           .\vmu-write-test.ps1 -Slot a2 -ProtSlot a1 -ProtName SONICADV_SYS
                                                      # + the copy-protected refusal: ProtName is a copy-protected
                                                      #   save on the VMU in ProtSlot (nothing is written there)
.NOTES     Windows PowerShell 5.1 (this file is ASCII only).  netgd-mgr must be running (py -3 -m netgd start, or
           the CDI from GDmenu).  Every step says what to press on the Dreamcast and what the result must be; the
           script stops at the first step that does not match.  The procedure and the expected screens are in
           ..\README_ja.md (the section on the VMU write hardware test).
#>
param(
    [string]$Slot = 'a1',
    [string]$ProtSlot = '',
    [string]$ProtName = '',
    [string]$DcHost = '192.168.10.2',
    [int]$Port = 80,
    [string]$Work = (Join-Path $env:TEMP 'netgd-vmu-hwtest')
)
$ErrorActionPreference = 'Stop'
$netgdDir = Split-Path $PSScriptRoot -Parent

function Invoke-Netgd {
    # runs `py -3 -m netgd ...` from tools\netgd; returns the exit code (the output goes to the console)
    Push-Location $netgdDir
    $ErrorActionPreference = 'Continue'      # netgd's stderr (the "press A" line) is not an error
    # the output is kept in $script:LastOut too, so that a step can tell "denied (B)" from "expired" (both exit 1)
    try {
        $script:LastOut = $(& py -3 -m netgd --host $DcHost --port $Port @args 2>&1 | ForEach-Object { "$_" } | Tee-Object -Variable t | Out-Host; $t) -join "`n"
        return $LASTEXITCODE
    } finally { Pop-Location }
}

function Step([string]$title, [string]$onDc) {
    Write-Host ''
    Write-Host "=== $title" -ForegroundColor Cyan
    Write-Host ("    started " + (Get-Date -Format 'HH:mm:ss'))
    if ($onDc) { Write-Host "    ON THE DREAMCAST: $onDc" -ForegroundColor Yellow }
}

function Expect([int]$code, [int]$want, [string]$what, [string]$text = '') {
    if ($text -and $script:LastOut -notmatch $text) {
        Write-Host "    FAILED: $what (exit $code, but the output does not say /$text/)" -ForegroundColor Red
        throw "step failed: $what"
    }
    if ($code -eq $want) { Write-Host "    ok: $what (exit $code)" -ForegroundColor Green }
    else { Write-Host "    FAILED: $what (exit $code, wanted $want)" -ForegroundColor Red; throw "step failed: $what" }
}

New-Item -ItemType Directory -Force $Work | Out-Null
$bk = Join-Path $Work 'backup'
$before = Join-Path $Work 'before.bin'
$after = Join-Path $Work 'after.bin'
$vms = Join-Path $Work 'NGTEST.vms'

# a 2-block data save: a VMS header (description, no icon) and a pattern
$b = New-Object byte[] 1024
$enc = [Text.Encoding]::ASCII
[Array]::Copy($enc.GetBytes('NETGD HW TEST   '), 0, $b, 0, 16)
[Array]::Copy($enc.GetBytes('netgd-mgr VMU write test        '), 0, $b, 16, 32)
[Array]::Copy($enc.GetBytes('NETGD           '), 0, $b, 48, 16)
for ($i = 128; $i -lt 1024; $i++) { $b[$i] = [byte](($i * 7) -band 0xFF) }
[IO.File]::WriteAllBytes($vms, $b)

Step '0. netgd-mgr answers, the VMU is there' ''
Expect (Invoke-Netgd info) 0 'info'
Expect (Invoke-Netgd vmu ls $Slot) 0 "vmu ls $Slot"

Step "1. backup of $Slot (read only: no question on the Dreamcast)" ''
Expect (Invoke-Netgd vmu backup $Slot --dir $bk) 0 'vmu backup'
Expect (Invoke-Netgd vmu pull $Slot -o $before) 0 'vmu pull (the image before the test)'

Step '2. push NGTEST, answer B' 'the screen shows "APPROVAL NEEDED (.. s left):" and "Write to VMU .. file NGTEST (.. blocks)?"  ->  press B'
Expect (Invoke-Netgd vmu push $Slot $vms --dir $bk) 1 'push refused with B (denied)' 'denied on the Dreamcast'

Step '3. push NGTEST, answer nothing for 60 s' 'do NOT press anything: watch the countdown reach 0 (about 60 s)'
Expect (Invoke-Netgd vmu push $Slot $vms --dir $bk) 1 'push expired (no answer)' 'no answer on the Dreamcast'

Step '4. push NGTEST, answer A' 'press A'
Expect (Invoke-Netgd vmu push $Slot $vms --dir $bk) 0 'push written'
Write-Host '    the list below must show NGTEST (2 blocks):'
Expect (Invoke-Netgd vmu ls $Slot) 0 'vmu ls'

Step '5. push NGTEST again without --overwrite' 'nothing appears on the Dreamcast'
Expect (Invoke-Netgd vmu push $Slot $vms --dir $bk) 1 'push refused: exists'

Step '6. delete NGTEST, answer B' '"Delete NGTEST from VMU ..?"  ->  press B'
Expect (Invoke-Netgd vmu rm -y $Slot NGTEST --dir $bk) 1 'delete refused with B' 'denied on the Dreamcast'

Step '7. delete NGTEST, answer A' 'press A'
Expect (Invoke-Netgd vmu rm -y $Slot NGTEST --dir $bk) 0 'deleted'
Write-Host '    the list below must NOT show NGTEST:'
Expect (Invoke-Netgd vmu ls $Slot) 0 'vmu ls'

Step '8. push NGTEST once more (A), then restore the image from step 1 (A)' 'press A twice (the push, then "Write VMU .. (128 KiB image, .. blocks change)?")'
Expect (Invoke-Netgd vmu push $Slot $vms --dir $bk) 0 'push written'
Expect (Invoke-Netgd vmu restore -y $Slot $before --dir $bk) 0 'restore written'

Step '9. compare the VMU with the image from step 1' ''
Expect (Invoke-Netgd vmu pull $Slot -o $after) 0 'vmu pull (the image after the test)'
$h1 = (Get-FileHash $before -Algorithm SHA256).Hash
$h2 = (Get-FileHash $after -Algorithm SHA256).Hash
if ($h1 -eq $h2) { Write-Host "    ok: the VMU is byte-identical to the backup ($h1)" -ForegroundColor Green }
else { Write-Host "    FAILED: the VMU differs from the backup (before $h1, after $h2)" -ForegroundColor Red; throw 'compare failed' }

if ($ProtSlot -and $ProtName) {
    Step "10. copy-protected: $ProtName from $ProtSlot to $Slot must be refused" 'nothing appears on the Dreamcast'
    Expect (Invoke-Netgd vmu copy $ProtSlot $Slot $ProtName --dir $bk) 1 'copy refused: copy_protected'
    Expect (Invoke-Netgd vmu pull $Slot -o $after) 0 'vmu pull'
    if ((Get-FileHash $after -Algorithm SHA256).Hash -eq $h1) { Write-Host '    ok: nothing was written' -ForegroundColor Green }
    else { Write-Host '    FAILED: the destination VMU changed' -ForegroundColor Red; throw 'copy-protected test failed' }
} else {
    Write-Host ''
    Write-Host 'step 10 (copy-protected refusal) skipped: pass -ProtSlot <slot> -ProtName <a copy-protected save on it>' -ForegroundColor DarkYellow
    Write-Host '   (py -3 -m netgd vmu ls <slot> marks them [protected])'
}

Write-Host ''
Write-Host "ALL STEPS PASSED.  Files: $Work" -ForegroundColor Green
