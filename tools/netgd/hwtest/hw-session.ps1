<#
.SYNOPSIS  The PC side of the combined NetGD hardware session (runbook: docs\research\hw-session-2026-12.md).
           Every step prints what to do ON THE DREAMCAST, runs the PC commands, checks their output and logs
           everything to H:\netgd-test\hw-session-<time>.txt.  Stops at the first step that does not match; rerun
           with -Section / -From to continue.
.EXAMPLE   .\hw-session.ps1 -Cue 'D:\redump\Crazy Taxi (USA)\Crazy Taxi (USA).cue'      # everything, in order
           .\hw-session.ps1 -From A3 -Cue ...       # continue from section A3
           .\hw-session.ps1 -Section A5,A9          # only these sections
           .\hw-session.ps1 -Section B -AllowFlash  # firmware step (only after the pre-flash review said OK)
           .\hw-session.ps1 -List                   # the sections and what they need
.NOTES     Windows PowerShell 5.1, ASCII only.  Kit from build-hwkit.ps1 (default H:\netgd-test\hwkit).
  Safety: writes only to the folders this script creates (-MgrSlot 178, -CueSlot 179, /NGHWTEST), refuses any
  folder that existed before (session\existing.txt) and always refuses 01 150 0151 0152 160-163 170 172-177.  It
  deletes only /NGHWTEST (section A9).  It never writes NETGD.OGF / NETGD.BIT through netgd-mgr; firmware goes only
  through netgd-ogfput under dcload-ip, and only with -AllowFlash.
#>
param(
    [string[]]$Section = @(),
    [string]$From = '',
    [switch]$List,
    [string]$Kit = 'H:\netgd-test\hwkit',
    [string]$Cue = '',
    [string]$DcHost = '192.168.10.2',
    [int]$Port = 80,
    [int]$MgrSlot = 178,
    [int]$CueSlot = 179,
    [int]$InterruptAfterS = 150,
    [switch]$AllowFlash,
    [switch]$ReadBack,
    [string]$BbaTools = $(if ($env:BBA_TOOLS) { $env:BBA_TOOLS } else { 'H:\DC\tools\dc-bba-tools' }),
    [string]$LogDir = 'H:\netgd-test'
)
$ErrorActionPreference = 'Stop'
$netgdDir = Split-Path $PSScriptRoot -Parent                 # tools\netgd
$util = Join-Path $PSScriptRoot 'hwkit_util.py'
$sess = Join-Path $Kit 'session'
New-Item -ItemType Directory -Force $sess, $LogDir | Out-Null
$LogFile = Join-Path $LogDir ('hw-session-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.txt')
$Scratch = '/NGHWTEST'
$Forbidden = @(1, 150, 151, 152, 160, 161, 162, 163, 170, 172, 173, 174, 175, 176, 177)

# ---------------------------------------------------------------- output helpers
function Log([string]$s, [string]$color = '') {
    if ($color) { Write-Host $s -ForegroundColor $color } else { Write-Host $s }
    Add-Content -Path $LogFile -Value $s -Encoding UTF8
}
function Step([string]$title, [string]$onDc) {
    Log ''
    Log "=== $title   [$(Get-Date -Format 'HH:mm:ss')]" 'Cyan'
    if ($onDc) { Log "    ON THE DREAMCAST: $onDc" 'Yellow' }
}
function Wait-Enter([string]$what) {
    Log "    >>> $what  -- press Enter when done" 'Yellow'
    [void](Read-Host)
}
function Ask([string]$q) {
    while ($true) {
        $a = Read-Host "    ??? $q [y/n]"
        if ($a -match '^[yY]') { Log "    answer: $q -> yes"; return $true }
        if ($a -match '^[nN]') { Log "    answer: $q -> NO" 'Red'; return $false }
    }
}
function Note([string]$q) {
    $a = Read-Host "    ??? $q"
    Log "    note: $q -> $a"
    return $a
}
function Result([string]$s) {
    Log "    RESULT: $s" 'Green'
    Add-Content -Path (Join-Path $sess 'results.txt') -Value ("{0}  {1}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm'), $s) -Encoding UTF8
}
function Fail([string]$what) { Log "    FAILED: $what" 'Red'; throw "step failed: $what" }
function Expect([int]$code, [int]$want, [string]$what, [string]$text = '') {
    if ($text -and $script:LastOut -notmatch $text) { Fail "$what (exit $code, but the output does not say /$text/)" }
    if ($code -eq $want) { Log "    ok: $what (exit $code)" 'Green' } else { Fail "$what (exit $code, wanted $want)" }
}

# ---------------------------------------------------------------- netgd
function Invoke-Netgd {
    # py -3 -m netgd (English messages) from tools\netgd; output shown, logged and kept in $script:LastOut
    Push-Location $netgdDir
    $ErrorActionPreference = 'Continue'
    try {
        $lines = & py -3 -m netgd --host $DcHost --port $Port --lang en @args 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -ne 'System.Management.Automation.RemoteException' }
        $code = $LASTEXITCODE
        $script:LastOut = ($lines -join "`n")
        Add-Content -Path $LogFile -Value ('    $ netgd ' + ($args -join ' ')) -Encoding UTF8
        foreach ($l in $lines) { Write-Host "      $l"; Add-Content -Path $LogFile -Value "      $l" -Encoding UTF8 }
        return $code
    } finally { Pop-Location }
}
function Invoke-NetgdLive {
    # long transfers: the progress goes straight to the console (not captured); returns the exit code
    Push-Location $netgdDir
    $ErrorActionPreference = 'Continue'
    try {
        Add-Content -Path $LogFile -Value ('    $ netgd ' + ($args -join ' ') + '   (live)') -Encoding UTF8
        & py -3 -m netgd --host $DcHost --port $Port --lang en @args | Out-Host
        return $LASTEXITCODE
    } finally { Pop-Location }
}
function Get-InfoJson {
    $c = Invoke-Netgd --json info
    if ($c -ne 0) { return $null }
    try { return ($script:LastOut | ConvertFrom-Json) } catch { return $null }
}
function Wait-Mgr([int]$seconds = 90) {
    Log "    waiting up to $seconds s for netgd-mgr at $DcHost ..."
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $seconds) {
        Push-Location $netgdDir
        $ErrorActionPreference = 'Continue'
        $null = & py -3 -m netgd --host $DcHost --port $Port --timeout 3 --retries 0 info 2>&1
        $ok = ($LASTEXITCODE -eq 0)
        $ErrorActionPreference = 'Stop'
        Pop-Location
        if ($ok) { Log ("    netgd-mgr answers after {0:N0} s" -f $sw.Elapsed.TotalSeconds) 'Green'; return }
        Start-Sleep -Seconds 3
    }
    Fail "netgd-mgr did not answer within $seconds s"
}
function Is-NewMgr($info) { return ($info -and $info.image_types -and (@($info.image_types) -contains 'cue')) }

# ---------------------------------------------------------------- state and the folder guard
function Read-List([string]$name) {
    $p = Join-Path $sess $name
    if (Test-Path $p) { return @(Get-Content $p | Where-Object { $_ }) } else { return @() }
}
function Add-List([string]$name, [string]$v) {
    if ((Read-List $name) -notcontains $v) { Add-Content -Path (Join-Path $sess $name) -Value $v -Encoding ASCII }
}
function Remove-List([string]$name, [string]$v) {
    $p = Join-Path $sess $name
    $keep = @(Read-List $name | Where-Object { $_ -ne $v })
    Set-Content -Path $p -Value $keep -Encoding ASCII
}
function Top([string]$path) { return ($path.TrimStart('/') -split '/')[0] }
function Assert-Ours([string]$path) {
    # the top folder of $path must be one this script creates, must not have existed before, never a listed one
    $top = Top $path
    $allowed = @("$MgrSlot", "$CueSlot", $Scratch.TrimStart('/'))
    if ($allowed -notcontains $top) { Fail "refused: $path is not under a folder this script creates ($($allowed -join ', '))" }
    if ($top -match '^\d+$' -and $Forbidden -contains [int]$top) { Fail "refused: folder $top is on the never-touch list" }
    if ((Read-List 'existing.txt') -contains $top -and (Read-List 'created.txt') -notcontains $top) {
        Fail "refused: folder $top existed before this session (not created by this script). Pick another -MgrSlot / -CueSlot."
    }
}
function Kit([string]$rel) {
    $p = Join-Path $Kit $rel
    if (-not (Test-Path $p)) { Fail "kit file missing: $p (run build-hwkit.ps1)" }
    return $p
}
function Get-Sums([string]$file) {
    $cache = Join-Path $sess ((Split-Path $file -Leaf) + '.sums.json')
    if ((Test-Path $cache) -and ((Get-Item $cache).LastWriteTime -gt (Get-Item $file).LastWriteTime)) { return (Get-Content $cache -Raw | ConvertFrom-Json) }
    $j = & py -3 $util sums $file
    if ($LASTEXITCODE -ne 0) { Fail "sums $file" }
    Set-Content -Path $cache -Value $j -Encoding ASCII
    return ($j | ConvertFrom-Json)
}
function Big { $f = @(Get-ChildItem (Join-Path $Kit 'files') -Filter 'big-*MiB.bin'); if (-not $f) { Fail 'no files\big-*MiB.bin in the kit' }; return $f[0].FullName }
function Small { return (Kit 'files\rnd-2MiB.bin') }
function Measure-Put([string]$tag, [string]$local, [string]$remote) {
    Assert-Ours $remote
    $size = (Get-Item $local).Length
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $c = Invoke-NetgdLive put --overwrite $local $remote
    $sw.Stop()
    Expect $c 0 "put $remote"
    $s = $sw.Elapsed.TotalSeconds
    Result ("PUT {0,-4} {1,-24} {2,12:N0} B in {3,8:N1} s = {4,7:N0} KiB/s" -f $tag, $remote, $size, $s, ($size / 1024 / $s))
}
function Ensure-Scratch {
    Assert-Ours "$Scratch/x"
    if ((Read-List 'created.txt') -notcontains $Scratch.TrimStart('/')) {
        Add-List 'created.txt' $Scratch.TrimStart('/')
        Expect (Invoke-Netgd mkdir $Scratch) 0 "mkdir $Scratch"
    }
}
function Start-DcRun([string]$elf) {
    # dc_run.ps1 in its own window (dcload-ip must be on the Dreamcast screen); returns the process (kill the tree)
    $run = Join-Path $BbaTools 'scripts\dc_run.ps1'
    if (-not (Test-Path $run)) { Fail "dc_run.ps1 not found under $BbaTools" }
    Log "    starting: dc_run.ps1 $elf -PcRoot H:\ -NoLog  (own window)"
    return (Start-Process powershell -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $run, $elf, '-PcRoot', 'H:\', '-NoLog') -PassThru)
}
function Stop-Tree($p) {
    if ($p -and -not $p.HasExited) { & taskkill /T /F /PID $p.Id 2>&1 | Out-Null; Log "    stopped process tree $($p.Id)" }
}

# ---------------------------------------------------------------- sections
$Sections = [ordered]@{}

$Sections['A0'] = @{ need = 'old netgd-mgr (folder 176) running'; run = {
    Step 'A0  preflight with the OLD netgd-mgr (folder 176)' 'GDmenu -> folder 176 (netgd-mgr, the old one). VMU in A1 only, A2 empty. Wait for the netgd-mgr screen with its IP.'
    Wait-Enter 'netgd-mgr screen is up'
    Wait-Mgr 60
    $i = Get-InfoJson
    if (-not $i) { Fail 'info --json' }
    Result ("A0 netgd-mgr {0} mode={1} image_types={2} (new build: {3})" -f $i.version, $i.mode, (@($i.image_types) -join ','), (Is-NewMgr $i))
    Expect (Invoke-Netgd info) 0 'info'
    Expect (Invoke-Netgd df) 0 'df'
    # the folders that exist now: never written by this script
    $c = Invoke-Netgd --json ls /
    Expect $c 0 'ls /'
    $ents = $script:LastOut | ConvertFrom-Json
    $created = Read-List 'created.txt'
    $names = @($ents | Where-Object { $_.type -eq 'dir' } | ForEach-Object { $_.name } | Where-Object { $created -notcontains $_ })
    Set-Content -Path (Join-Path $sess 'existing.txt') -Value $names -Encoding ASCII
    Log "    existing folders ($($names.Count)): $($names -join ' ')"
    foreach ($f in @("$MgrSlot", "$CueSlot", $Scratch.TrimStart('/'))) {
        if ($names -contains $f) { Fail "folder $f already exists on the card: choose another -MgrSlot / -CueSlot (or remove it yourself)" }
    }
    Step 'A0b card overview (read only): titles, CD-DA tracks, 2352-byte tracks' ''
    Push-Location $netgdDir
    $ErrorActionPreference = 'Continue'
    $scan = & py -3 $util scan --host $DcHost --port $Port 2>&1 | ForEach-Object { "$_" }
    $ErrorActionPreference = 'Stop'
    Pop-Location
    foreach ($l in $scan) { Log "      $l" }
    Set-Content -Path (Join-Path $sess 'scan.txt') -Value $scan -Encoding UTF8
    Step 'A0c firmware identity: hash of the card NETGD.OGF (= the installed firmware after a power cycle)' ''
    $card = Join-Path $sess 'card-NETGD.OGF'
    Expect (Invoke-Netgd get /NETGD.OGF $card) 0 'get /NETGD.OGF'
    $h = (Get-FileHash $card -Algorithm SHA256).Hash.ToLower()
    $len = (Get-Item $card).Length
    $match = 'unknown'
    foreach ($f in Get-ChildItem (Join-Path $Kit 'fw') -Filter '*.OGF') {
        if ((Get-FileHash $f.FullName -Algorithm SHA256).Hash.ToLower() -eq $h) { $match = $f.Name; break }
    }
    Set-Content -Path (Join-Path $sess 'fw.txt') -Value @($match, $h, $len) -Encoding ASCII
    Result "A0 card NETGD.OGF = $match ($len B, sha256 $h)"
    if ($len -ne 114688) { Log '    note: not a filled 114,688-byte OGF -> netgd-ogfput cannot replace it; use the SD route for firmware' 'Yellow' }
} }

$Sections['A1'] = @{ need = 'old netgd-mgr running'; run = {
    Step 'A1  PUT speed with the OLD netgd-mgr: 2 MiB, then the big file' 'nothing to press; the big file takes a while (about 40 min per GiB at 445 KiB/s)'
    $i = Get-InfoJson
    if (Is-NewMgr $i) { if (-not (Ask 'This netgd-mgr reports image_types cue (a NEW build). Continue anyway as the "old" measurement?')) { Fail 'not the old netgd-mgr' } }
    Ensure-Scratch
    Measure-Put 'old' (Small) "$Scratch/OLD2M.BIN"
    Measure-Put 'old' (Big) "$Scratch/OLDBIG.BIN"
} }

$Sections['A2'] = @{ need = 'any netgd-mgr running (the old one)'; run = {
    Step "A2  install the NEW netgd-mgr into folder $MgrSlot" 'when "Mark folder ... as netgd-mgr" (A to approve) appears -> press A'
    Assert-Ours "/$MgrSlot/x"
    Add-List 'created.txt' "$MgrSlot"
    Expect (Invoke-Netgd install-mgr (Kit 'mgr\netgd-mgr.cdi') --slot $MgrSlot) 0 "install-mgr --slot $MgrSlot" 'netgd-mgr|NETGD-MGR.TAG'
    Expect (Invoke-Netgd ls -l "/$MgrSlot") 0 "ls /$MgrSlot"
    Expect (Invoke-Netgd end) 0 'end'
    Step "A2b start the NEW netgd-mgr with the unresponsive VMU in A2 (R227 bounded maple wait)" "when the screen turns red: plug the VMU into A2 (the port with bad contact) and keep a VMU in A1; press RESET; GDmenu -> folder $MgrSlot. Count the seconds from A to the netgd-mgr screen."
    Wait-Enter 'folder chosen in GDmenu'
    $shown = Ask 'Did the netgd-mgr screen appear (no black screen hang)?'
    $secs = Note 'About how many seconds from A to the netgd-mgr screen?'
    Result "A2 new netgd-mgr with VMU in A2: screen shown=$shown after ~$secs s"
    if (-not $shown) { Fail 'new netgd-mgr did not start with the VMU in A2' }
    Wait-Mgr 90
    $i = Get-InfoJson
    if (-not (Is-NewMgr $i)) { Fail "this netgd-mgr does not report image_types cue: not the new build (version $($i.version))" }
    Result ("A2 new netgd-mgr {0} image_types={1}; VMUs present: {2}" -f $i.version, (@($i.image_types) -join ','), ((@($i.vmu) | Where-Object { $_.present } | ForEach-Object { $_.slot }) -join ' '))
    Expect (Invoke-Netgd vmu ls a1) 0 'vmu ls a1'
} }

$Sections['A3'] = @{ need = 'NEW netgd-mgr running'; run = {
    Step 'A3  PUT speed with the NEW netgd-mgr (R231 contiguous + direct writes)' 'watch the netgd-mgr screen during the first seconds of the big file: does a line with "FIL path" appear?'
    $i = Get-InfoJson
    if (-not (Is-NewMgr $i)) { Fail 'the NEW netgd-mgr is not running (image_types has no cue)' }
    Ensure-Scratch
    Measure-Put 'new' (Small) "$Scratch/NEW2M.BIN"
    Measure-Put 'new' (Big) "$Scratch/NEWBIG.BIN"
    $fil = Ask 'Did "FIL path" appear on the Dreamcast screen for the big file? (expected: no)'
    Result "A3 FIL path shown for the big file: $fil (expected False)"
    Log '    all PUT results so far:'
    Get-Content (Join-Path $sess 'results.txt') | Where-Object { $_ -match ' PUT ' } | ForEach-Object { Log "      $_" }
} }

$Sections['A4'] = @{ need = 'NEW netgd-mgr running'; run = {
    Step 'A4  read back: the Dreamcast computes the CRC32 of each uploaded file (verify --crc32)' ''
    $b = Get-Sums (Big); $s = Get-Sums (Small)
    foreach ($p in @(@("$Scratch/OLD2M.BIN", $s.crc32), @("$Scratch/NEW2M.BIN", $s.crc32), @("$Scratch/OLDBIG.BIN", $b.crc32), @("$Scratch/NEWBIG.BIN", $b.crc32))) {
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $c = Invoke-Netgd verify --crc32 $p[1] $p[0]
        Expect $c 0 "verify $($p[0]) = $($p[1])" 'verify OK'
        Result ("A4 verify {0} CRC32 {1} OK in {2:N0} s" -f $p[0], $p[1], $sw.Elapsed.TotalSeconds)
    }
    if ($ReadBack) {
        Step 'A4b GET the big file back to the PC and compare SHA-256 (-ReadBack)' ''
        $rb = Join-Path $sess 'readback.bin'
        $sw = [Diagnostics.Stopwatch]::StartNew()
        Expect (Invoke-NetgdLive get "$Scratch/NEWBIG.BIN" $rb) 0 'get NEWBIG.BIN'
        $sec = $sw.Elapsed.TotalSeconds
        $h = (Get-FileHash $rb -Algorithm SHA256).Hash.ToLower()
        $size = (Get-Item $rb).Length
        Remove-Item $rb -Force
        if ($h -ne $b.sha256) { Fail "read-back differs: $h vs $($b.sha256)" }
        Result ("A4 GET NEWBIG.BIN {0:N0} B in {1:N0} s = {2:N0} KiB/s, sha256 identical" -f $size, $sec, ($size / 1024 / $sec))
    }
} }

$Sections['A5'] = @{ need = 'NEW netgd-mgr running'; run = {
    Step 'A5  old-PC compatibility (R231 item 3): first PUT range without contig=1 must be answered within 30 s' 'nothing to press'
    Ensure-Scratch
    foreach ($mib in 400, 600) {
        $path = "$Scratch/OLDPC$mib.BIN"
        Assert-Ours $path
        Push-Location $netgdDir
        $ErrorActionPreference = 'Continue'
        $o = & py -3 $util firstrange $path $mib --host $DcHost --port $Port 2>&1 | ForEach-Object { "$_" }
        $code = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        Pop-Location
        foreach ($l in $o) { Log "      $l" }
        if ($code -ne 0) { Fail "first range of a $mib MiB upload (old PC) not answered within 30 s" }
        Result "A5 old-PC first range $mib MiB: $($o -join ' ')"
    }
    Log '    (expected: 400 MiB = contiguous path, 600 MiB = over the 512 MiB budget -> FIL path; both answer quickly)'
} }

$Sections['A9'] = @{ need = 'any netgd-mgr running'; run = {
    Step "A9  cleanup: delete $Scratch (created by this script)" ''
    if ((Read-List 'created.txt') -notcontains $Scratch.TrimStart('/')) { Log "    $Scratch was not created by this script: nothing to do"; return }
    Assert-Ours "$Scratch/x"
    Expect (Invoke-Netgd rm -r -y $Scratch) 0 "rm -r $Scratch"
    Remove-List 'created.txt' $Scratch.TrimStart('/')
    Expect (Invoke-Netgd df) 0 'df'
} }

$Sections['D'] = @{ need = 'NEW netgd-mgr running'; run = {
    Step 'D  netgd.exe / netgd-gui.exe (R232) against the real netgd-mgr' ''
    $exe = Kit 'exe\netgd\netgd.exe'
    foreach ($a in @(@('info'), @('ls', '/'))) {
        $ErrorActionPreference = 'Continue'
        $o = & $exe --host $DcHost --port $Port --lang en @a 2>&1 | ForEach-Object { "$_" }
        $code = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        $script:LastOut = $o -join "`n"
        foreach ($l in $o) { Log "      $l" }
        Expect $code 0 "netgd.exe $($a -join ' ')"
    }
    Log "    starting $(Join-Path (Split-Path $exe) 'netgd-gui.exe')"
    $g = Start-Process (Join-Path (Split-Path $exe) 'netgd-gui.exe') -PassThru
    Wait-Enter 'In the GUI: connect (Connect / host 192.168.10.2) and look at the SD tree, free space and the VMU list; then close the GUI'
    $ok = Ask 'GUI connected and showed the SD tree, free space and the VMUs?'
    if (-not $g.HasExited) { Stop-Tree $g }
    Result "D exe: netgd.exe info/ls OK; GUI ok=$ok"
    if (-not $ok) { Fail 'GUI' }
} }

$Sections['E'] = @{ need = 'NEW netgd-mgr running, a THROWAWAY VMU in A1'; run = {
    Step 'E  VMU write test (vmu-write-test.ps1, optional, ~5 min)' 'a throwaway VMU in A1; the script tells you when to press A / B / nothing'
    if (-not (Ask 'Run the VMU write test now on A1?')) { Result 'E VMU write test skipped'; return }
    & (Join-Path $PSScriptRoot 'vmu-write-test.ps1') -Slot a1 -DcHost $DcHost -Port $Port
    Result 'E VMU write test: ALL STEPS PASSED'
} }

$Sections['A6'] = @{ need = 'NEW netgd-mgr running, -Cue <your Redump .cue>'; run = {
    if (-not $Cue -or -not (Test-Path $Cue)) { Fail 'pass -Cue <path to your own Redump GD-ROM .cue> (the bin files next to it)' }
    Step "A6  cue/bin as an image job (R230) to folder $CueSlot, interrupted after $InterruptAfterS s" 'nothing to press yet'
    Assert-Ours "/$CueSlot/x"
    $i = Get-InfoJson
    if (-not (Is-NewMgr $i)) { Fail 'the NEW netgd-mgr is not running' }
    Add-List 'created.txt' "$CueSlot"
    $outF = Join-Path $sess 'cue-send1.out.txt'; $errF = Join-Path $sess 'cue-send1.err.txt'
    $p = Start-Process py -ArgumentList @('-3', '-m', 'netgd', '--host', $DcHost, '--port', "$Port", '--lang', 'en', 'send', "`"$Cue`"", '--slot', "$CueSlot", '--mode', 'new') -WorkingDirectory $netgdDir -RedirectStandardOutput $outF -RedirectStandardError $errF -PassThru -NoNewWindow
    $null = $p.Handle          # (PowerShell 5.1: keeps ExitCode readable)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not $p.HasExited -and $sw.Elapsed.TotalSeconds -lt $InterruptAfterS) { Start-Sleep -Seconds 5 }
    if ($p.HasExited) { Get-Content $outF, $errF | ForEach-Object { Log "      $_" }; Fail "send ended before the interruption (exit $($p.ExitCode))" }
    Stop-Tree $p
    Get-Content $outF | ForEach-Object { Log "      $_" }
    Result "A6 cue send interrupted after $InterruptAfterS s"
    Step 'A6b restart netgd-mgr (the job must continue from its checkpoint NETGD.CKP)' "press RESET; GDmenu -> folder $MgrSlot again"
    Wait-Enter "netgd-mgr ($MgrSlot) screen is up"
    Wait-Mgr 90
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $c = Invoke-Netgd -q --json send $Cue --slot $CueSlot --mode resume
    Expect $c 0 'send (resume): the job continued (resumed true)' '"resumed": true'
    $kind = if ($script:LastOut -match '"kind": "(\w+)"') { $Matches[1] } else { '?' }
    Result ("A6 cue send resumed (kind {0}) and committed in {1:N0} s" -f $kind, $sw.Elapsed.TotalSeconds)
    Expect (Invoke-Netgd verify "/$CueSlot") 0 "verify /$CueSlot (NETGD.MF)" 'verify OK'
    Expect (Invoke-Netgd ls -l "/$CueSlot") 0 "ls /$CueSlot"
    if ($script:LastOut -notmatch '(?i)disc\.cue') { Fail "no DISC.CUE in /$CueSlot after the commit" }
    Expect (Invoke-Netgd end) 0 'end'
    Step "A6c boot the sent cue/bin from GDmenu" "when the screen turns red press RESET; in GDmenu the new entry $CueSlot shows the game title; choose it"
    $ok = Ask "Did folder $CueSlot boot to the game title screen?"
    Result "A6 boot $CueSlot from GDmenu: $ok"
    if (-not $ok) { Fail "boot $CueSlot" }
} }

$Sections['C'] = @{ need = 'dcload-ip (GDmenu set 44) on the screen'; run = {
    Step 'C  netgd-menu with the maple bound (R227), started from dcload-ip, VMU still in A2' 'VMU stays in A2. RESET; GDmenu -> dcload-ip (set 44); wait for the dcload-ip screen with 192.168.10.2'
    Wait-Enter 'dcload-ip is waiting'
    $p = Start-DcRun (Kit 'menu\netgd-menu.elf')
    $ok = Ask 'Within about 10 s, did netgd-menu show its game list (no black screen hang)?'
    $boot = Ask 'Pick any game in netgd-menu (e.g. the one in folder 174). Did it boot?'
    Stop-Tree $p
    Result "C netgd-menu from dcload with VMU in A2: list=$ok boot=$boot"
    if (-not $ok) { Fail 'netgd-menu did not start with the VMU in A2' }
} }

$Sections['B'] = @{ need = 'A0 done (firmware identity); dcload-ip only when a flash is needed'; run = {
    Step 'B  firmware for H1-H5: product config with NETGD_B8_RD=v7n' ''
    $fw = Read-List 'fw.txt'
    if (-not $fw) { Fail 'no session\fw.txt: run A0 first' }
    $v7n = (Get-FileHash (Kit 'fw\NETGD-v7n.OGF') -Algorithm SHA256).Hash.ToLower()
    $b8i = if (Test-Path (Join-Path $Kit 'fw\rollback-b8i-v7n.OGF')) { (Get-FileHash (Join-Path $Kit 'fw\rollback-b8i-v7n.OGF') -Algorithm SHA256).Hash.ToLower() } else { '' }
    Log "    card NETGD.OGF: $($fw[0]) ($($fw[1]))"
    if ($fw[1] -eq $v7n -or $fw[1] -eq $b8i) {
        Result 'B firmware is already the product v7n build (b8i7n): no flash, run H1-H5 on it'
        return
    }
    Log '    the card holds another firmware: v7n must be installed first' 'Yellow'
    if (-not $AllowFlash) { Fail 'flash needed but -AllowFlash not given (only after the pre-flash review); rerun: -Section B -AllowFlash' }
    if ([int]$fw[2] -ne 114688) { Fail 'the card NETGD.OGF is not 114,688 B: netgd-ogfput cannot replace it. Use the SD route (runbook)' }
    Step 'B1 install v7n with netgd-ogfput' 'RESET; GDmenu -> dcload-ip (set 44); wait for the dcload-ip screen'
    Wait-Enter 'dcload-ip is waiting'
    $p = Start-DcRun (Kit 'ogfput\netgd-ogfput-v7n.elf')
    Log '    ON THE DREAMCAST: the tool writes the card file and verifies it; on the confirmation screen HOLD A (or START) -> "Installed" (about 3 s)' 'Yellow'
    $ok = Ask 'Did netgd-ogfput end with the new firmware installed (no error on screen)?'
    Stop-Tree $p
    Result "B1 v7n installed with netgd-ogfput: $ok"
    if (-not $ok) { Fail 'netgd-ogfput' }
    Wait-Enter 'POWER the Dreamcast OFF and ON (one update request per power-on), GDmenu comes up'
} }

$Sections['H'] = @{ need = 'v7n firmware installed (B), GDmenu on the screen'; run = {
    Step 'H  read-mode v7n checks H1-H5 (memo read-mode-default.md section 7). Your eyes and a stopwatch.' ''
    $scan = Join-Path $sess 'scan.txt'
    if (Test-Path $scan) { Log '    candidates from the card scan (A0b):'; Get-Content $scan | Select-Object -Last 1 | ForEach-Object { Log "      $_" } }
    $tests = @(
        @('H1', 'GDmenu -> Crazy Taxi (the plain copy). Stopwatch from A in GDmenu to the title screen; then the demo or one game for about 10 minutes.', 'Crazy Taxi: title reached and about 10 min without a freeze?'),
        @('H2', 'GDmenu -> Marvel vs. Capcom 2 (2352-byte tracks; see the "HD 2352" candidates). One fight.', 'MvC2: one fight without a freeze or broken graphics?'),
        @('H3', 'GDmenu -> a game with CD-DA music (see the "HD audio trk" candidates). Play a few minutes where music plays.', 'CD-DA: the music plays without dropouts?'),
        @('H4', 'GDmenu -> folder 0151 (fragmented Crazy Taxi), then 174 and 177 (cue/bin) - and 179 if A6 ran. Each to its title screen.', 'H4: all of 0151, 174, 177 (179) reached the title screen?'),
        @('H5', 'In a game: RESET a few times (it must come back to GDmenu / the game as before); press the GDEMU button once briefly (next disc) and see the drive switch.', 'H5: resets and the button behave as before?')
    )
    foreach ($t in $tests) {
        Step "$($t[0])" $t[1]
        Wait-Enter "$($t[0]) done"
        if ($t[0] -eq 'H1') { $null = Note 'H1: seconds from A to the Crazy Taxi title screen?' }
        $ok = Ask $t[2]
        $null = Note "$($t[0]): anything odd (freeze length, glitches)? (Enter = nothing)"
        Result "$($t[0]) pass=$ok"
    }
} }

$Sections['H8'] = @{ need = 'optional; -AllowFlash; dcload-ip; best with RTT on the probe'; run = {
    Step 'H8 (optional) SD error injection with the v7n read-ahead (NETGD_B7_SDERR_N=50, DIAG, no SDW)' ''
    if (-not (Ask 'Run H8 now? (flashes the test build, then v7n back; best with RTT attached)')) { Result 'H8 skipped'; return }
    if (-not $AllowFlash) { Fail 'H8 needs -AllowFlash (after the pre-flash review)' }
    foreach ($leg in @(@('h8-sderr50', 'install the H8 test build'), @('v7n', 'put v7n back'))) {
        Step "H8: $($leg[1])" 'RESET; GDmenu -> dcload-ip (set 44); wait for the dcload-ip screen'
        Wait-Enter 'dcload-ip is waiting'
        $p = Start-DcRun (Kit "ogfput\netgd-ogfput-$($leg[0]).elf")
        $ok = Ask "netgd-ogfput: HOLD A on the confirmation screen. Installed ($($leg[0]))?"
        Stop-Tree $p
        if (-not $ok) { Fail "netgd-ogfput $($leg[0])" }
        Wait-Enter 'POWER OFF and ON'
        if ($leg[0] -ne 'v7n') {
            Step 'H8 run' 'GDmenu -> Crazy Taxi; play about 5 minutes with a reset or two. Short pauses are expected (injected errors, then slower CMD17 reads).'
            Wait-Enter 'H8 run done'
            $g = Ask 'The game kept running (no permanent freeze)?'
            $null = Note 'H8: RTT lines "rec sd fail ... inj=true" / "rec sd end ok=true" seen? (if RTT attached)'
            Result "H8 game kept running=$g"
        }
    }
} }

$Sections['R'] = @{ need = 'only to roll back; -AllowFlash; dcload-ip'; run = {
    Step 'R  ROLLBACK: put a known firmware back with netgd-ogfput' 'RESET; GDmenu -> dcload-ip (set 44)'
    if (-not $AllowFlash) { Fail 'rollback needs -AllowFlash' }
    $which = Note 'Which one? 1 = b8i-v6 (R226, product), 2 = b7v14 (older product), 3 = b8i-v7n'
    $name = @{ '1' = 'rollback-b8i-v6'; '2' = 'rollback-b7v14'; '3' = 'rollback-b8i-v7n' }[$which]
    if (-not $name) { Fail 'no choice' }
    Wait-Enter 'dcload-ip is waiting'
    $p = Start-DcRun (Kit "ogfput\netgd-ogfput-$name.elf")
    $ok = Ask 'HOLD A on the confirmation screen. Installed?'
    Stop-Tree $p
    Result "R rollback to $name installed=$ok"
    Wait-Enter 'POWER OFF and ON'
} }

# ---------------------------------------------------------------- run
$order = @('A0', 'A1', 'A2', 'A3', 'A4', 'A5', 'A9', 'D', 'E', 'A6', 'C', 'B', 'H', 'H8')
if ($List) {
    foreach ($k in $Sections.Keys) { '{0,-3} needs: {1}' -f $k, $Sections[$k].need }
    "default order: $($order -join ' ')   (R = rollback, only on request)"
    return
}
$run = if ($Section.Count) { @($Section | ForEach-Object { $_ -split ',' } | Where-Object { $_ }) } else { $order }
if ($From) {
    $ix = [array]::IndexOf($order, $From)
    if ($ix -lt 0) { throw "unknown -From $From (sections: $($order -join ' '))" }
    $run = $order[$ix..($order.Count - 1)]
}
foreach ($s in $run) { if (-not $Sections.Contains($s)) { throw "unknown section $s (sections: $($Sections.Keys -join ' '))" } }
Log "NetGD hardware session  $(Get-Date -Format 'yyyy-MM-dd HH:mm')  kit $Kit  host $DcHost  sections: $($run -join ' ')"
if (Test-Path (Join-Path $Kit 'MANIFEST.txt')) { Log ('kit: ' + (Get-Content (Join-Path $Kit 'MANIFEST.txt') -TotalCount 1)) }
foreach ($s in $run) {
    try { & $Sections[$s].run }
    catch {
        Log ''
        Log "STOPPED in section ${s}: $($_.Exception.Message)" 'Red'
        Log "fix the cause, then continue with:  .\hw-session.ps1 -From $s   (or -Section $s)   log: $LogFile" 'Red'
        exit 1
    }
}
Log ''
Log "SESSION DONE ($($run -join ' ')).  Results: $(Join-Path $sess 'results.txt')   Log: $LogFile" 'Green'
