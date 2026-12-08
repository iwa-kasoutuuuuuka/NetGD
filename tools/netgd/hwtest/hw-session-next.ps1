<#
.SYNOPSIS  The PC side of the next NetGD hardware session (runbook: docs\research\hw-session-next.md, LOG R242).
           (a) rstgrace firmware, (b) netgd-menu boots and resets, (c) the GUI on the hardware, (d) R239 CMD18 A/B,
           (z) the final firmware.  Every step prints what to do ON THE DREAMCAST, what the TV must show, runs the PC
           commands, checks them and logs everything to H:\netgd-test\hw-next-<time>.txt.  Stops at the first step
           that does not match; rerun with -Section / -From to continue.
.EXAMPLE   .\hw-session-next.ps1 -AllowFlash              # everything, in order (flashing needs -AllowFlash)
           .\hw-session-next.ps1 -From M                  # continue from section M
           .\hw-session-next.ps1 -Section G3,G4           # only these sections
           .\hw-session-next.ps1 -Section R -AllowFlash   # rollback
           .\hw-session-next.ps1 -List                    # the sections and what they need
.NOTES     Windows PowerShell 5.1, ASCII only.  Kit: H:\netgd-test\hwkit (build-hwkit.ps1 + the rstgrace files).
  Safety:
  - firmware only through netgd-ogfput under dcload-ip (dc_run.ps1) or the GUI, and only with -AllowFlash;
  - the only SD writes are the renumber test folders (-RnFolders, default 900 and 905, plus -RnTarget 903): they
    must not exist at P0, no numbered folder >= the lowest of them may exist, and each holds one small text file
    (no disc image, so no GDmenu position moves);
  - deletes: /NGHWTEST and the renumber test folders only, each after a typed DELETE at that moment;
  - after the GUI renumber, the whole card listing is compared with the one taken before (diffsnap): any change
    outside the test folders stops the session;
  - G0 re-lists the card itself and needs a P0 of this sitting (state folder session-next\<P0 time>, max 12 h);
    G4 deletes a test folder only while it holds nothing but NGRNTEST.TXT;
  - every OGF is compared with its expected sha256 ($FwKit, -RstgraceSha256) before it is flashed.
#>
param(
    [string[]]$Section = @(),
    [string]$From = '',
    [switch]$List,
    [string]$Kit = 'H:\netgd-test\hwkit',
    [string]$DcHost = '192.168.10.2',
    [int]$Port = 80,
    [int]$MgrSlot = 180,
    [int]$MgrMenuPos = 34,   # 33 until 2026-12-08; folder 18 (CD-DA test game) moved it to 34
    [int]$CtFolder = 16,
    [int]$CtPos = 15,
    [int]$CueFolder = 179,
    [int[]]$RnFolders = @(900, 905),
    [int]$RnTarget = 903,
    [int]$ResetAfterS = 12,
    [string]$OgfputElf = '',
    [switch]$AllowFlash,
    [string]$BbaTools = $(if ($env:BBA_TOOLS) { $env:BBA_TOOLS } else { 'H:\DC\tools\dc-bba-tools' }),
    [string]$LogDir = 'H:\netgd-test',
    [string]$SessionDir = '',
    [string]$SessionId = '',
    [string]$RstgraceSha256 = '553a60179f05a6a9e08b0b68062617d9886d035b51d756d2bac007c1d3069c53',
    [string]$MenuSha256 = '1b58ee03ada0454974c3bcdd7ec369c63a9f4d169c360a00026842bedc83aed4'
)
$ErrorActionPreference = 'Stop'
$netgdDir = Split-Path $PSScriptRoot -Parent                 # tools\netgd
$util = Join-Path $PSScriptRoot 'hwkit_util.py'
# state per P0 run: <SessionDir>\<id>\ (existing.txt, created.txt, fw.txt, listings, results.txt, cmd18.csv);
# <SessionDir>\current.txt names the id of the last P0.  Every other section works in that folder.
$sessRoot = if ($SessionDir) { $SessionDir } else { Join-Path $Kit 'session-next' }
New-Item -ItemType Directory -Force $sessRoot, $LogDir | Out-Null
$sess = $null
$LogFile = Join-Path $LogDir ('hw-next-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.txt')
$Scratch = '/NGHWTEST'
if (-not $OgfputElf) { $OgfputElf = Join-Path $Kit 'ogfput\netgd-ogfput.elf' }
$RnAll = @($RnFolders + $RnTarget | Sort-Object -Unique)
$RnLow = ($RnAll | Measure-Object -Minimum).Minimum

# firmware builds of this session: name -> kit OGF, the netgd-ogfput ELF that reads it, what it is, the OGF sha256
# that must match before anything is flashed (kit 2026-12-06; R239 / R242 / MANIFEST)
# (named $FwKit: PowerShell names ignore case, a local $fw in a section would hide it for the functions it calls)
$FwKit = [ordered]@{
    'rstgrace'       = @('fw\NETGD-rstgrace.OGF', 'ogfput\netgd-ogfput-rstgrace.elf', 'R242 rst-grace: product + reset grace after 52 82', $RstgraceSha256)
    'cmd18-inj2-old' = @('fw\NETGD-cmd18-inj2-old.OGF', 'ogfput\netgd-ogfput-cmd18-inj2-old.elf', 'R239 A: 2 injected SD errors, old CMD17-until-power-off', 'efd2735344800ae82938fc52232aca39e90369f40ae822f05cb67a9731545e7e')
    'cmd18-inj2'     = @('fw\NETGD-cmd18-inj2.OGF', 'ogfput\netgd-ogfput-cmd18-inj2.elf', 'R239 B: 2 injected SD errors, CMD18 comes back', 'e00684b064db59317c663e5201cb6beed7a79f76d741c1a3300ae88dc3aa6b03')
    'cmd18'          = @('fw\NETGD-cmd18.OGF', 'ogfput\netgd-ogfput-cmd18.elf', 'R239 C: product config with the CMD18 recovery', '0d28416e9b80c7711dc3c2b923a603895a355bfc258775596f8825956d882553')
    'b8i-v7n'        = @('fw\rollback-b8i-v7n.OGF', 'ogfput\netgd-ogfput-rollback-b8i-v7n.elf', 'rollback: R225/R226 product v7n (H1-H5 passed, R235)', 'b2276f84e8c3660973c593a994dedd1738dd5275cec702c31a7b7234238f1973')
    'b8i-v6'         = @('fw\rollback-b8i-v6.OGF', 'ogfput\netgd-ogfput-rollback-b8i-v6.elf', 'rollback: R226 product v6', '74b01fb2441dd85c372fde43672a82032333e302cf4f9f10cda7422469fa8e21')
    'b7v14'          = @('fw\rollback-b7v14.OGF', 'ogfput\netgd-ogfput-rollback-b7v14.elf', 'rollback: older product b7v14', 'e352aad1f5b5eeeb0055e216fcf25847dc2c5f079b01e105cfe569cb221690a4')
}

# ---------------------------------------------------------------- output helpers (same style as hw-session.ps1)
function Log([string]$s, [string]$color = '') {
    if ($color) { Write-Host $s -ForegroundColor $color } else { Write-Host $s }
    Add-Content -Path $LogFile -Value $s -Encoding UTF8
}
function Step([string]$title, [string]$onDc, [string]$tv = '') {
    Log ''
    Log "=== $title   [$(Get-Date -Format 'HH:mm:ss')]" 'Cyan'
    if ($onDc) { Log "    ON THE DREAMCAST: $onDc" 'Yellow' }
    if ($tv) { Log "    THE TV MUST SHOW: $tv" 'Yellow' }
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
function Choose([string]$q, [string[]]$options) {
    # numbered choice; returns the chosen option text
    Log "    ??? $q"
    for ($i = 0; $i -lt $options.Count; $i++) { Log ("        {0} = {1}" -f ($i + 1), $options[$i]) }
    while ($true) {
        $a = Read-Host '    number'
        $n = 0
        if ([int]::TryParse($a, [ref]$n) -and $n -ge 1 -and $n -le $options.Count) {
            Log "    answer: $($options[$n - 1])"
            return $options[$n - 1]
        }
    }
}
function Confirm-Typed([string]$what) {
    # destructive steps: the user types DELETE (anything else = no)
    Log "    !!! $what" 'Red'
    $a = Read-Host '    type DELETE to allow it (anything else skips)'
    $ok = ($a -ceq 'DELETE')
    Log "    typed confirmation for [$what] -> $ok"
    return $ok
}
function Result([string]$s) {
    Log "    RESULT: $s" 'Green'
    $line = "{0}  {1}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm'), $s
    if ($script:sess) { Add-Content -Path (Join-Path $script:sess 'results.txt') -Value $line -Encoding UTF8 }
    Add-Content -Path (Join-Path $sessRoot 'results-all.txt') -Value $line -Encoding UTF8
}
function Fail([string]$what) { Log "    FAILED: $what" 'Red'; throw "step failed: $what" }
function Expect([int]$code, [int]$want, [string]$what, [string]$text = '') {
    if ($text -and $script:LastOut -notmatch $text) { Fail "$what (exit $code, but the output does not say /$text/)" }
    if ($code -eq $want) { Log "    ok: $what (exit $code)" 'Green' } else { Fail "$what (exit $code, wanted $want)" }
}
function Stopwatch([string]$what, [string]$startCue, [string]$stopCue) {
    # the user presses Enter at both moments; a number typed at the second prompt (phone stopwatch) wins
    Log "    STOPWATCH $what" 'Yellow'
    Read-Host "    >>> press Enter at the moment: $startCue" | Out-Null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $a = Read-Host "    >>> press Enter at the moment: $stopCue   (or type the seconds from a phone stopwatch)"
    $sw.Stop()
    $s = $sw.Elapsed.TotalSeconds
    $typed = 0.0
    if ($a -and [double]::TryParse($a, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$typed)) { $s = $typed }
    Log ("    stopwatch {0}: {1:N1} s" -f $what, $s)
    return [math]::Round($s, 1)
}
function Countdown([int]$seconds, [string]$then) {
    for ($i = $seconds; $i -gt 0; $i--) { Write-Host -NoNewline ("`r    waiting {0,3} s ... " -f $i); Start-Sleep -Seconds 1 }
    Write-Host ''
    Log "    >>> NOW: $then" 'Yellow'
}

# ---------------------------------------------------------------- netgd
function Invoke-Netgd {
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
function Invoke-Util {
    Push-Location $netgdDir
    $ErrorActionPreference = 'Continue'
    try {
        $lines = & py -3 $util @args 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -ne 'System.Management.Automation.RemoteException' }
        $code = $LASTEXITCODE
        $script:LastOut = ($lines -join "`n")
        Add-Content -Path $LogFile -Value ('    $ hwkit_util ' + ($args -join ' ')) -Encoding UTF8
        foreach ($l in $lines) { Write-Host "      $l"; Add-Content -Path $LogFile -Value "      $l" -Encoding UTF8 }
        return $code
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
function Start-Mgr([string]$why) {
    Step "start netgd-mgr from GDmenu ($why)" "RESET (or power on); GDmenu -> entry #$MgrMenuPos (folder $MgrSlot, NetGD Manager)" "the netgd-mgr screen with IP $DcHost"
    Wait-Enter 'netgd-mgr screen is up'
    Wait-Mgr 90
    # a fresh netgd-mgr ARMs by itself; after an `end` without a reset it needs `arm` (harmless when armed)
    if ((Invoke-Netgd arm) -ne 0) { Log '    (arm did not succeed: the next SD step will say why)' 'Yellow' }
}
function End-Mgr {
    $c = Invoke-Netgd end
    if ($c -ne 0) { Log '    (end did not answer: fine if netgd-mgr is not running)' 'Yellow' }
}

# ---------------------------------------------------------------- state, kit and the folder guard
function New-Session {
    $id = Get-Date -Format 'yyyyMMdd-HHmmss'
    $script:sess = Join-Path $sessRoot $id
    New-Item -ItemType Directory -Force $script:sess | Out-Null
    Set-Content -Path (Join-Path $sessRoot 'current.txt') -Value $id -Encoding ASCII
    Log "    new session state: $script:sess"
}
function Use-Session {
    # the P0 session to continue: -SessionId, else current.txt; none -> only P0 can run
    $id = $SessionId
    $cur = Join-Path $sessRoot 'current.txt'
    if (-not $id -and (Test-Path $cur)) { $id = (Get-Content $cur -TotalCount 1).Trim() }
    if ($id -and (Test-Path (Join-Path $sessRoot $id))) { $script:sess = Join-Path $sessRoot $id; Log "session state: $script:sess" }
}
function Need-P0([int]$maxHours = 12) {
    # sections that write or delete need a P0 of this sitting: its listing, and not older than $maxHours
    if (-not $script:sess -or -not (Test-Path (Join-Path $script:sess 'p0-root.json'))) { Fail 'no P0 state: run -Section P0 first' }
    $id = Split-Path $script:sess -Leaf
    $t = [datetime]::ParseExact($id, 'yyyyMMdd-HHmmss', [Globalization.CultureInfo]::InvariantCulture)
    if (((Get-Date) - $t).TotalHours -gt $maxHours) { Fail "the P0 state $id is older than $maxHours h: run -Section P0 again" }
}
function Read-List([string]$name) {
    if (-not $script:sess) { return @() }
    $p = Join-Path $script:sess $name
    if (Test-Path $p) { return @(Get-Content $p | Where-Object { $_ }) } else { return @() }
}
function Add-List([string]$name, [string]$v) {
    if (-not $script:sess) { Fail 'no session state (run P0)' }
    if ((Read-List $name) -notcontains $v) { Add-Content -Path (Join-Path $script:sess $name) -Value $v -Encoding ASCII }
}
function Remove-List([string]$name, [string]$v) {
    if (-not $script:sess) { Fail 'no session state (run P0)' }
    $keep = @(Read-List $name | Where-Object { $_ -ne $v })
    Set-Content -Path (Join-Path $script:sess $name) -Value $keep -Encoding ASCII
}
function Kit([string]$rel) {
    $p = Join-Path $Kit $rel
    if (-not (Test-Path $p)) { Fail "kit file missing: $p" }
    return $p
}
function Sha([string]$p) { return (Get-FileHash $p -Algorithm SHA256).Hash.ToLower() }
function Test-ElfReads([string]$elf, [string]$ogfRel) {
    # the netgd-ogfput ELF must carry the /pc/ path of exactly this OGF (built with OGF_PATH=/pc/netgd-test/hwkit/...)
    $want = '/pc/' + ((Join-Path $Kit $ogfRel).Substring(3) -replace '\\', '/')
    $bytes = [IO.File]::ReadAllBytes($elf)
    $text = [Text.Encoding]::ASCII.GetString($bytes)
    return ($text.IndexOf($want, [StringComparison]::OrdinalIgnoreCase) -ge 0)
}
function Assert-FwKit([string]$name) {
    $f = $FwKit[$name]
    if (-not $f) { Fail "unknown firmware $name" }
    $ogf = Kit $f[0]; $elf = Kit $f[1]
    if ((Get-Item $ogf).Length -ne 114688) { Fail "$ogf is not a filled 114,688-byte OGF" }
    $h = Sha $ogf
    if ($h -ne $f[3]) { Fail "$ogf sha256 $h is not the expected $($f[3]): refused (rebuilt? update `$FwKit / -RstgraceSha256 after a review)" }
    if (-not (Test-ElfReads $elf $f[0])) { Fail "$elf does not read $($f[0]) (OGF_PATH mismatch): rebuild it" }
    Log "    kit $name : $($f[2])"
    Log "      $ogf  sha256 $(Sha $ogf)"
    Log "      $elf  sha256 $(Sha $elf)"
    return @($ogf, $elf)
}
function Get-CardFw {
    # hash of the card NETGD.OGF (= the installed firmware after a power cycle) -> kit name or 'unknown'
    $card = Join-Path $sess 'card-NETGD.OGF'
    if (Test-Path $card) { Remove-Item $card -Force }
    Expect (Invoke-Netgd get /NETGD.OGF $card) 0 'get /NETGD.OGF'
    $h = Sha $card
    $match = 'unknown'
    foreach ($k in $FwKit.Keys) {
        if ($FwKit[$k][3] -eq $h) { $match = $k; break }
    }
    Set-Content -Path (Join-Path $sess 'fw.txt') -Value @($match, $h, (Get-Item $card).Length) -Encoding ASCII
    return @($match, $h)
}
function Assert-RnFolder([int]$n) {
    if ($RnAll -notcontains $n) { Fail "refused: folder $n is not a renumber test folder ($($RnAll -join ', '))" }
    if ($n -lt 900) { Fail "refused: renumber test folders must be numbered 900 or higher (got $n)" }
    if ((Read-List 'existing.txt') -contains "$n") { Fail "refused: folder $n existed at P0" }
}
function Get-Entries([string]$path) {
    # live listing of one SD folder through netgd-mgr: [{name,type,size}], $null when it does not exist / no answer
    $c = Invoke-Netgd --json ls $path
    if ($c -ne 0) { return $null }
    try { return @($script:LastOut | ConvertFrom-Json) } catch { Fail "ls $path --json: unreadable answer" }
}
function Assert-OnlyMarker([int]$n) {
    # a renumber test folder may be deleted / reused only while it holds nothing but NGRNTEST.TXT
    $e = Get-Entries "/$n"
    if ($null -eq $e) { return $false }
    $other = @($e | Where-Object { $_.name -ine 'NGRNTEST.TXT' })
    if ($other.Count) { Fail "refused: /$n holds more than NGRNTEST.TXT ($(($other | ForEach-Object { $_.name }) -join ', ')): not a test folder of this script" }
    return $true
}
function Menu-Elf {
    # the netgd-menu build of this session (8f52655b: R240 + no E0 08 on b4); the R240 build is netgd-menu-r240.elf
    $elf = Kit 'menu\netgd-menu.elf'
    $h = Sha $elf
    if ($h -ne $MenuSha256) {
        Log "    $elf sha256 $h is not the expected $MenuSha256 (-MenuSha256)" 'Red'
        if (-not (Ask 'Run this netgd-menu build anyway (it only reads the card)?')) { Fail 'netgd-menu.elf is not the expected build' }
    }
    return $elf
}
function Stop-StaleDcTool {
    $p = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -like 'dc-tool*' })
    if ($p.Count) {
        Log "    a dc-tool-ip is already running (PID $(($p | ForEach-Object { $_.Id }) -join ' ')); only one can talk to the Dreamcast" 'Yellow'
        if (Ask 'Stop it now?') { $p | ForEach-Object { & taskkill /T /F /PID $_.Id 2>&1 | Out-Null }; Log '    stopped' }
        else { Fail 'stale dc-tool-ip still running' }
    }
}
function Start-DcRun([string]$elf) {
    Stop-StaleDcTool
    $run = Join-Path $BbaTools 'scripts\dc_run.ps1'
    if (-not (Test-Path $run)) { Fail "dc_run.ps1 not found under $BbaTools" }
    Log "    starting: dc_run.ps1 $elf -PcRoot H:\ -NoLog  (own window)"
    # PowerShell 5.1 joins -ArgumentList with spaces and does not quote: quote the paths ourselves
    return (Start-Process powershell -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $run + '"'), ('"' + $elf + '"'), '-PcRoot', 'H:\', '-NoLog') -PassThru)
}
function Stop-Tree($p) {
    if ($p -and -not $p.HasExited) { & taskkill /T /F /PID $p.Id 2>&1 | Out-Null; Log "    stopped process tree $($p.Id)" }
}
function Flash([string]$name, [string]$tag) {
    # one netgd-ogfput run under dcload-ip, then the power cycle; returns $true when the user saw "Installed"
    if (-not $AllowFlash) { Fail "flashing $name needs -AllowFlash (only after the pre-flash review)" }
    $k = Assert-FwKit $name
    Step "$tag flash $name with netgd-ogfput" 'RESET; GDmenu -> DCLOAD-IP (set 44); wait for the dcload-ip screen with 192.168.10.2' 'dcload-ip waiting (IP 192.168.10.2)'
    Wait-Enter 'dcload-ip is waiting'
    $p = Start-DcRun $k[1]
    Log '    THE TV: "NetGD firmware update over the BBA" -> Drive: NetGD ... -> File /pc/...: version, CRC -> "Writing NETGD.OGF ... Do not power off." (about 10 s)' 'Yellow'
    Log '            -> "Written and verified by the drive" -> "Hold A or START to install now" -> HOLD A until "Installed: the drive runs the new firmware" (about 3 s)' 'Yellow'
    Log '    If it says "The drive already runs this firmware. Nothing to do." that is fine too (answer 2).' 'Yellow'
    $r = Choose "What did netgd-ogfput end with?" @('Installed: the drive runs the new firmware', 'already runs this firmware (nothing written)', 'an error (red text) / nothing written', 'did not answer in time')
    Stop-Tree $p
    Result "$tag netgd-ogfput $name : $r"
    if ($r -like 'an error*' -or $r -like 'did not*') { Fail "netgd-ogfput $name did not install (see the TV; runbook section e)" }
    Wait-Enter 'POWER the Dreamcast OFF, wait 5 s, ON (GDmenu comes up)'
    return $true
}

# ---------------------------------------------------------------- sections
$Sections = [ordered]@{}

$Sections['P0'] = @{ need = "netgd-mgr (folder $MgrSlot, GDmenu #$MgrMenuPos) running"; run = {
    Step 'P0  preflight: kit, card listing, GDmenu positions, firmware on the card' "power on; GDmenu -> #$MgrMenuPos (folder $MgrSlot)" "the netgd-mgr screen with IP $DcHost"
    New-Session
    Log '    kit files (sha256):'
    foreach ($rel in @('fw\NETGD-rstgrace.OGF', 'ogfput\netgd-ogfput-rstgrace.elf', 'fw\NETGD-cmd18-inj2-old.OGF', 'fw\NETGD-cmd18-inj2.OGF', 'fw\NETGD-cmd18.OGF',
            'ogfput\netgd-ogfput-cmd18-inj2-old.elf', 'ogfput\netgd-ogfput-cmd18-inj2.elf', 'ogfput\netgd-ogfput-cmd18.elf',
            'fw\rollback-b8i-v7n.OGF', 'ogfput\netgd-ogfput-rollback-b8i-v7n.elf', 'menu\netgd-menu.elf', 'menu\netgd-menu-r240.elf', 'mgr-pipe\netgd-mgr.cdi', 'ogfput\netgd-ogfput.elf')) {
        $p = Join-Path $Kit $rel
        if (Test-Path $p) { Log ("      {0,-44} {1}" -f $rel, (Sha $p)) } else { Log ("      {0,-44} MISSING" -f $rel) 'Red' }
    }
    foreach ($k in @('rstgrace', 'cmd18-inj2-old', 'cmd18-inj2', 'cmd18', 'b8i-v7n')) {
        $f = $FwKit[$k]
        if ((Test-Path (Join-Path $Kit $f[0])) -and (Test-Path (Join-Path $Kit $f[1]))) {
            if (-not (Test-ElfReads (Join-Path $Kit $f[1]) $f[0])) { Fail "$($f[1]) does not read $($f[0])" }
            $h = Sha (Join-Path $Kit $f[0])
            if ($h -ne $f[3]) { Log "      $($f[0]) sha256 differs from the expected $($f[3]): flashing $k will be refused" 'Red' }
        }
    }
    Wait-Enter 'netgd-mgr screen is up'
    Wait-Mgr 60
    $i = Get-InfoJson
    if (-not $i) { Fail 'info --json' }
    Result ("P0 netgd-mgr {0} mode={1}" -f $i.version, $i.mode)
    Expect (Invoke-Netgd df) 0 'df'
    $snap = Join-Path $sess 'p0-root.json'
    Expect (Invoke-Util positions --host $DcHost --port $Port --save $snap --titles) 0 'positions (read only)'
    Set-Content -Path (Join-Path $sess 'p0-positions.txt') -Value $script:LastOut -Encoding UTF8
    $root = Get-Content $snap -Raw | ConvertFrom-Json
    $dirs = @($root | Where-Object { $_.type -eq 'dir' } | ForEach-Object { $_.name })
    $created = Read-List 'created.txt'
    Set-Content -Path (Join-Path $sess 'existing.txt') -Value @($dirs | Where-Object { $created -notcontains $_ }) -Encoding ASCII
    if ($dirs -notcontains "$MgrSlot") { Fail "folder $MgrSlot (the pipelined netgd-mgr) is not on the card" }
    foreach ($n in $dirs) {
        if ($n -match '^\d{2,4}$' -and [int]$n -ge $RnLow -and $created -notcontains $n) {
            Fail "numbered folder $n (>= $RnLow) exists: pick other -RnFolders / -RnTarget (all must be above every real folder)"
        }
    }
    if ($dirs -contains $Scratch.TrimStart('/')) { Expect (Invoke-Netgd ls -l $Scratch) 0 "ls $Scratch (left from 12-06)" }
    else { Log "    $Scratch is not on the card (already deleted)" }
    $cardfw = Get-CardFw
    Result "P0 card NETGD.OGF = $($cardfw[0]) (sha256 $($cardfw[1]))"
    Log "    GDmenu: CRAZY TAXI = folder $CtFolder (position $CtPos), cue folder = $CueFolder, netgd-mgr = folder $MgrSlot (#$MgrMenuPos)" 'Yellow'
    End-Mgr
} }

$Sections['F'] = @{ need = '-AllowFlash; dcload-ip (GDmenu set 44)'; run = {
    Step '(a) F  install the rstgrace firmware' ''
    $cardfw = Read-List 'fw.txt'
    if ($cardfw -and $cardfw[0] -eq 'rstgrace') { Result 'F card already holds rstgrace: no flash'; return }
    $null = Flash 'rstgrace' 'F'
    Start-Mgr 'confirm the card NETGD.OGF'
    $now = Get-CardFw
    $i = Get-InfoJson
    Result "F after the power cycle: card NETGD.OGF = $($now[0]); firmware string: $($i.firmware.fwstr)"
    if ($now[0] -ne 'rstgrace') { Fail "the card NETGD.OGF is $($now[0]), not rstgrace" }
    End-Mgr
} }

function Run-Menu([string]$tag, [string]$pick, [string]$expectTv) {
    Step "$tag netgd-menu -> $pick" 'RESET; GDmenu -> DCLOAD-IP (set 44); wait for the dcload-ip screen' 'dcload-ip waiting'
    Wait-Enter 'dcload-ip is waiting'
    $p = Start-DcRun (Menu-Elf)
    Log '    THE TV: netgd-menu game list within about 10 s ("A:Start  X:Info ... START:BIOS menu" at the bottom)' 'Yellow'
    Log '    X (Info) shows "Hand-off: BIOS menu" (the default; A toggles - leave it on BIOS menu unless this step says otherwise); B back to the list' 'Yellow'
    $listNo = Note "netgd-menu: the number / position shown next to $pick (for G1)"
    $s = Stopwatch "$tag A -> title" "you press A on $pick in netgd-menu" "the game's first logo / title appears (or GDmenu appears)"
    $r = Choose 'What came up?' @("the game ($expectTv)", 'GDmenu (the old bug)', 'the BIOS menu / black screen / other')
    Stop-Tree $p
    Result "$tag netgd-menu $pick (shown as $listNo): $r after $s s"
    return $r
}

$Sections['M'] = @{ need = 'rstgrace installed (F); dcload-ip; GDmenu'; run = {
    Step '(b) M  netgd-menu with the rstgrace firmware: hand-off boots, resets go back to GDmenu' ''
    $r1 = Run-Menu 'M1' "CRAZY TAXI (folder $CtFolder, position $CtPos)" 'SEGA logo -> Crazy Taxi title'
    $r2 = Run-Menu 'M2' "the cue folder $CueFolder" 'its title screen'
    Step "M3 in-game reset after more than $ResetAfterS s (reset_goto must still work after the grace)" "the game from M2 is running; do nothing until the script says RESET" 'the game keeps running; after RESET: GDmenu'
    Countdown $ResetAfterS 'press RESET on the Dreamcast'
    $r3 = Choose 'After RESET, what came up?' @('GDmenu', 'the same game again', 'other')
    Result "M3 reset $ResetAfterS s into the game booted by netgd-menu: $r3 (expected GDmenu)"
    Step "M4 H5 regression: GDmenu -> CRAZY TAXI -> reset after more than $ResetAfterS s" "in GDmenu choose CRAZY TAXI (folder $CtFolder) with A" 'Crazy Taxi title, then after RESET: GDmenu'
    $s = Stopwatch 'M4 GDmenu A -> title' 'you press A on CRAZY TAXI in GDmenu' 'the SEGA logo / title appears'
    Countdown $ResetAfterS 'press RESET on the Dreamcast'
    $r4 = Choose 'After RESET, what came up?' @('GDmenu', 'Crazy Taxi again', 'other')
    Result "M4 GDmenu -> CT ($s s) -> reset after $ResetAfterS s: $r4 (expected GDmenu)"
    if (Ask 'Optional M5: reset INSIDE the grace (about 3 s after pressing A in GDmenu) - run it?') {
        Step 'M5 reset inside the grace (8 s, R242 GD_GRACE_MS)' 'GDmenu -> CRAZY TAXI with A, then press RESET when the script says' 'the game boots AGAIN once (expected), the second RESET -> GDmenu'
        Wait-Enter 'about to press A on CRAZY TAXI in GDmenu (press Enter together with A)'
        Countdown 3 'press RESET'
        $a = Choose 'After the first RESET?' @('Crazy Taxi again (the grace kept the disc)', 'GDmenu', 'other')
        Countdown $ResetAfterS 'press RESET again'
        $b = Choose 'After the second RESET?' @('GDmenu', 'Crazy Taxi again', 'other')
        Result "M5 reset inside the grace: first=$a second=$b (expected: game again, then GDmenu)"
    }
    if (Ask 'Optional M6: netgd-menu with Hand-off "restart the console" (X, then A in Info) -> CRAZY TAXI - run it?') {
        $r6 = Run-Menu 'M6' "CRAZY TAXI with Hand-off = restart the console" 'SEGA logo -> Crazy Taxi title'
    }
    if (Ask 'Optional M7: netgd-menu START -> "Go back to the BIOS menu" (no 52 82) - run it?') {
        Step 'M7 START -> BIOS menu without a launch (R242 did not change this path)' 'RESET; GDmenu -> DCLOAD-IP; the script starts netgd-menu; press START, then A (Yes)' 'GDmenu (as before, expected)'
        Wait-Enter 'dcload-ip is waiting'
        $p = Start-DcRun (Menu-Elf)
        $r7 = Choose 'After START -> A, what came up?' @('GDmenu (expected, unchanged)', 'the BIOS menu', 'other')
        Stop-Tree $p
        Result "M7 netgd-menu START -> BIOS menu: $r7"
    }
    $pass = ($r1 -like 'the game*') -and ($r2 -like 'the game*') -and ($r3 -eq 'GDmenu') -and ($r4 -eq 'GDmenu')
    Result "M summary: rstgrace pass=$pass (M1 $r1 / M2 $r2 / M3 $r3 / M4 $r4)"
    if (-not $pass) { Log '    rstgrace did not pass everything: continue with G (the GUI does not depend on it); the final firmware (Z) is then cmd18 or b8i-v7n' 'Red' }
} }

function Start-Gui {
    if ($script:Gui -and -not $script:Gui.HasExited) { return }
    Log "    starting the GUI from this worktree: py -3 -m netgd.gui  (in $netgdDir)"
    $script:Gui = Start-Process py -ArgumentList @('-3', '-m', 'netgd.gui') -WorkingDirectory $netgdDir -PassThru
    Log "    GUI: connect to $DcHost (Connect). The SD tree, free space and VMUs must appear." 'Yellow'
}

$Sections['G0'] = @{ need = "P0 of this sitting; netgd-mgr folder $MgrSlot running (rstgrace or any SDW firmware)"; run = {
    Need-P0
    Start-Mgr 'GUI checks'
    Step "G0 create the renumber test folders $($RnFolders -join ', ') (one small text file each, no disc image)" 'if the Dreamcast asks for A, press A'
    # the guard is decided on a LIVE listing, not only on P0's: no numbered folder >= the lowest test number may exist,
    # except test folders this session created that still hold only NGRNTEST.TXT
    $pre = Join-Path $sess 'g0-pre.json'
    Expect (Invoke-Util positions --host $DcHost --port $Port --save $pre) 0 'live listing before G0'
    $live = @((Get-Content $pre -Raw | ConvertFrom-Json) | Where-Object { $_.type -eq 'dir' } | ForEach-Object { $_.name })
    $created = Read-List 'created.txt'
    foreach ($d in $live) {
        if ($d -match '^\d{2,4}$' -and [int]$d -ge $RnLow) {
            if ($created -notcontains $d) { Fail "refused: numbered folder $d (>= $RnLow) is on the card and was not created by this session" }
            $null = Assert-OnlyMarker ([int]$d)
        }
    }
    $tag = 'A'
    foreach ($n in $RnFolders) {
        Assert-RnFolder $n
        $isThere = $live -contains "$n"
        Add-List 'created.txt' "$n"
        $local = Join-Path $sess "NGRNTEST-$tag.TXT"
        Set-Content -Path $local -Value "NetGD renumber test folder, created as /$n (marker $tag). Safe to delete." -Encoding ASCII
        if (-not $isThere) { Expect (Invoke-Netgd mkdir "/$n") 0 "mkdir /$n" }
        Expect (Invoke-Netgd put --overwrite $local "/$n/NGRNTEST.TXT") 0 "put /$n/NGRNTEST.TXT"
        $null = Assert-OnlyMarker $n
        $tag = [string][char]([int][char]$tag + 1)
    }
    Expect (Invoke-Util positions --host $DcHost --port $Port --save (Join-Path $sess 'g0-root.json')) 0 'positions after G0'
    Set-Content -Path (Join-Path $sess 'g0-positions.txt') -Value $script:LastOut -Encoding UTF8
    if ((Invoke-Util diffsnap $pre (Join-Path $sess 'g0-root.json') --allow ($RnAll -join ',')) -ne 0) { Fail 'G0 changed something outside the test folders' }
    if ((Invoke-Util diffsnap (Join-Path $sess 'p0-root.json') (Join-Path $sess 'g0-root.json') --allow ($RnAll -join ',')) -ne 0) {
        Log '    the card differs from P0 outside the test folders (lines DIFF above; NETGD.OGF keeps its size when flashed)' 'Yellow'
        if (-not (Ask 'Are these differences expected (e.g. a checkpoint / log file)? n stops here')) { Fail 'unexpected card changes since P0' }
    }
} }

$Sections['G1'] = @{ need = 'netgd-mgr running, GUI'; run = {
    Step 'G1 GDmenu # column vs the firmware count vs netgd-menu' '' 'nothing (look at the PC)'
    Start-Gui
    Log '    expected positions (hwkit_util positions, the same rule as the firmware, the GUI and netgd-menu):'
    Get-Content (Join-Path $sess 'g0-positions.txt') | ForEach-Object { Log "      $_" }
    Get-Content (Join-Path $sess 'results.txt') | Where-Object { $_ -match 'netgd-menu .* \(shown as' } | ForEach-Object { Log "      from M: $_" }
    $ok = Ask "The GUI's GDmenu # column equals the table above (CRAZY TAXI $CtPos, folder $MgrSlot = $MgrMenuPos, the test folders show skip)?"
    $menu = Ask 'And netgd-menu showed the same numbers (from M; y if not looked at)?'
    $gd = Ask "GDmenu on the TV lists folder $MgrSlot as entry #$MgrMenuPos (34 since folder 18 was added on 12-08)?"
    Result "G1 GUI GDmenu # = table: $ok; netgd-menu: $menu; GDmenu #${MgrMenuPos}: $gd"
} }

$Sections['G2'] = @{ need = 'netgd-mgr running, GUI, a VMU in A1'; run = {
    Step 'G2 VMU icons (READ ONLY)' 'a VMU in A1 (any; nothing is written)' 'nothing (look at the PC)'
    Start-Gui
    Expect (Invoke-Netgd vmu ls a1) 0 'vmu ls a1 (for comparison)'
    Log '    In the GUI: VMU pane -> A1. Every save shows an icon (animated while selected if it has several), name, blocks, description.' 'Yellow'
    Log '    Do NOT press Restore / Add save / Delete file.' 'Red'
    $ok = Ask 'Icons and descriptions shown for the saves listed above (none missing, no crash)?'
    $n = Note 'G2: saves with the "?" icon / "no VMS header" (Enter = none)'
    Result "G2 VMU icons A1: ok=$ok; odd: $n"
} }

$Sections['G3'] = @{ need = 'G0 done (test folders), GUI connected and ARMed'; run = {
    Step "G3 renumber - ONLY the test folders $($RnAll -join ' / ')" '' 'nothing (look at the PC)'
    Need-P0
    Start-Gui
    foreach ($n in $RnFolders) { if ((Read-List 'created.txt') -notcontains "$n") { Fail "test folder $n was not created by G0" } }
    $before = Join-Path $sess 'g3-before.json'
    Expect (Invoke-Util positions --host $DcHost --port $Port --save $before) 0 'listing before the renumber'
    Log '    1) GUI: SD -> "Renumber..." -> "Compact".  LOOK at the preview only (it may move REAL game folders).' 'Yellow'
    Log '       Do NOT press Run.  Press "Start over" (reset) afterwards so nothing is planned.' 'Red'
    $c1 = Ask 'Compact preview shown (old -> new, GDmenu # before -> after) and reset WITHOUT running?'
    Log "    2) select folder $($RnFolders[-1]) -> ""Set number..."" -> $RnTarget.  The table must change ONLY $($RnFolders[-1]) -> $RnTarget." 'Yellow'
    Log "       Run... -> the confirmation lists the renames: it must be exactly '$($RnFolders[-1]) -> $RnTarget'. Anything else: answer No." 'Red'
    Wait-Enter 'step 2 done (or refused)'
    Log "    3) Renumber... again -> select $($RnFolders[0]) -> ""Down"": the table must swap ONLY $($RnFolders[0]) <-> $RnTarget." 'Yellow'
    Log "       Run... -> the confirmation must list exactly '$($RnFolders[0]) -> $RnTarget' and '$RnTarget -> $($RnFolders[0])'. Anything else: No." 'Red'
    Wait-Enter 'step 3 done (or refused)'
    $after = Join-Path $sess 'g3-after.json'
    Expect (Invoke-Util positions --host $DcHost --port $Port --save $after) 0 'listing after the renumber'
    $d = Invoke-Util diffsnap $before $after --allow ($RnAll -join ',')
    if ($d -ne 0) { Fail 'THE RENUMBER CHANGED SOMETHING OUTSIDE THE TEST FOLDERS: stop, do not end the session, use the GUI "Undo" of the journal (runbook e)' }
    Result 'G3 diffsnap: nothing outside the test folders changed'
    # where did the markers go?  expected after 2) and 3): first folder holds B, the target holds A
    $where = @{}
    foreach ($n in $RnAll) {
        $loc = Join-Path $sess "g3-$n.txt"
        if (Test-Path $loc) { Remove-Item $loc -Force }
        if ((Invoke-Netgd get "/$n/NGRNTEST.TXT" $loc) -eq 0) { $where["$n"] = ((Get-Content $loc -Raw) -replace '.*marker (\w).*', '$1').Trim() }
    }
    $desc = ($where.Keys | Sort-Object | ForEach-Object { "/$_=$($where[$_])" }) -join ' '
    $want = ($where["$($RnFolders[0])"] -eq 'B') -and ($where["$RnTarget"] -eq 'A') -and (-not $where.ContainsKey("$($RnFolders[-1])"))
    foreach ($n in $RnAll) { if ($where.ContainsKey("$n")) { Add-List 'created.txt' "$n" } }
    Result "G3 renumber markers: $desc (expected /$($RnFolders[0])=B /$RnTarget=A): $want; compact preview ok=$c1"
} }

$Sections['G4'] = @{ need = 'netgd-mgr running, GUI'; run = {
    Step "G4 delete $Scratch (12-06 test files) and the renumber test folders - in the GUI, after your typed OK" '' 'nothing (look at the PC)'
    Need-P0
    Start-Gui
    $c = Invoke-Netgd ls -l $Scratch
    if ($c -eq 0) {
        if (Confirm-Typed "delete $Scratch with everything listed above (PIPEBIG.BIN, PIPE2M.BIN: synthetic test data)") {
            Log "    GUI: right-click $Scratch -> Delete -> the confirmation must list only $Scratch/... -> Yes" 'Yellow'
            Wait-Enter 'deleted in the GUI (or refused)'
            if ((Invoke-Netgd ls $Scratch) -eq 0) {
                Log "    $Scratch is still there" 'Yellow'
                if (Ask "Delete it from the command line instead (netgd rm -r $Scratch)?") {
                    $e = @(Get-Entries $Scratch)
                    $other = @($e | Where-Object { @('PIPEBIG.BIN', 'PIPE2M.BIN') -notcontains $_.name.ToUpper() })
                    if ($other.Count) { Fail "refused: $Scratch holds more than PIPEBIG.BIN / PIPE2M.BIN ($(($other | ForEach-Object { $_.name }) -join ', ')): delete it yourself" }
                    Expect (Invoke-Netgd rm -r -y $Scratch) 0 "rm -r $Scratch"
                }
            }
            Result "G4 $Scratch deleted: $((Invoke-Netgd ls $Scratch) -ne 0)"
        } else { Result "G4 $Scratch kept (no typed OK)" }
    } else { Log "    $Scratch is not on the card" }
    $mine = @(Read-List 'created.txt' | Where-Object { $_ -match '^\d+$' -and $RnAll -contains [int]$_ })
    $there = @($mine | Where-Object { Assert-OnlyMarker ([int]$_) })     # fails on anything but NGRNTEST.TXT inside
    if ($there.Count) {
        if (Confirm-Typed "delete the renumber test folders created by this script: $(($there | ForEach-Object { "/$_" }) -join ' ')") {
            Log "    GUI: delete $(($there | ForEach-Object { "/$_" }) -join ' ') (each holds only NGRNTEST.TXT), or let the script do it" 'Yellow'
            Wait-Enter 'deleted in the GUI (or press Enter to let the script delete what is left)'
            foreach ($n in $there) {
                Assert-RnFolder ([int]$n)
                if (Assert-OnlyMarker ([int]$n)) { Expect (Invoke-Netgd rm -r -y "/$n") 0 "rm -r /$n" }
                Remove-List 'created.txt' $n
            }
            Result "G4 test folders deleted: $($there -join ' ')"
        } else { Result "G4 test folders kept: $($there -join ' ')" }
    }
    $fin = Join-Path $sess 'g4-root.json'
    Expect (Invoke-Util positions --host $DcHost --port $Port --save $fin) 0 'listing after G4'
    $allow = (@($RnAll | ForEach-Object { "$_" }) + @($Scratch.TrimStart('/'))) -join ','
    $same = (Invoke-Util diffsnap (Join-Path $sess 'p0-root.json') $fin --allow $allow) -eq 0
    if (-not $same) { Log '    the card differs from P0 outside NGHWTEST and the test folders (DIFF lines above): report them' 'Yellow' }
    Result "G4 card = P0 apart from NGHWTEST and the test folders: $same"
} }

$Sections['G5'] = @{ need = 'GUI; rstgrace running; dcload-ip when the GUI asks'; run = {
    Step 'G5 GUI firmware update with the SAME rstgrace OGF: the "already runs" path (nothing is written)' '' ''
    $ogf = Kit 'fw\NETGD-rstgrace.OGF'
    if (-not (Test-Path $OgfputElf)) { Fail "generic netgd-ogfput.elf (reads /pc/NETGD.OGF) missing: $OgfputElf" }
    $cardfw = Read-List 'fw.txt'
    if (-not $cardfw -or $cardfw[0] -ne 'rstgrace') { Log "    the card was $($cardfw[0]) at the last check, not rstgrace: the GUI would really write. Answer n to skip." 'Red'; if (-not (Ask 'Continue anyway?')) { Result 'G5 skipped (card not rstgrace)'; return } }
    Start-Gui
    Log "    GUI: File -> Firmware update... ; .ogf = $ogf ; netgd-ogfput.elf = $OgfputElf" 'Yellow'
    Log '    The window shows version / CRC / size (green). Start -> it ends the netgd-mgr session and asks you to RESET and start DCLOAD-IP.' 'Yellow'
    Log '    ON THE DREAMCAST: RESET; GDmenu -> DCLOAD-IP (set 44). THE TV: "The drive already runs this firmware. Nothing to do."; START ends the program.' 'Yellow'
    Log '    If the TV instead says "Hold A or START to install" -> press B (not now) and answer 2.' 'Red'
    $r = Choose 'What did the GUI / TV end with?' @('already runs this firmware (nothing written)', 'it wanted to install (pressed B)', 'an error')
    Result "G5 GUI firmware update, same OGF: $r"
    $ok = Ask 'GUI closed / still usable without a crash? (close it now)'
    if ($script:Gui -and -not $script:Gui.HasExited) { Stop-Tree $script:Gui }
    Result "G5 GUI fine afterwards: $ok"
} }

function Measure-Build([string]$name) {
    $t = @()
    foreach ($run in 1, 2) {
        Step "C $name run $run" "power is freshly cycled; GDmenu -> CRAZY TAXI (folder $CtFolder) with A" 'SEGA logo -> Crazy Taxi title'
        $title = Stopwatch "$name run $run GDmenu A -> title" 'you press A on CRAZY TAXI in GDmenu' 'the Crazy Taxi title screen (logo with the music)'
        Log '    the in-game load: title -> START -> ARCADE (normal settings) -> pick AXEL -> the moment you confirm the driver, until the race starts (car on the road, timer runs)' 'Yellow'
        $load = Stopwatch "$name run $run driver confirmed -> race starts" 'you confirm the driver (A)' 'the race starts (car on the road)'
        $odd = Note "$name run ${run}: anything odd (pause, stutter, freeze)? (Enter = nothing)"
        Add-Content -Path (Join-Path $sess 'cmd18.csv') -Value ("{0},{1},{2},{3},{4}" -f $name, $run, $title, $load, ($odd -replace ',', ';')) -Encoding ASCII
        Result "C $name run ${run}: title $title s, load $load s $odd"
        $t += , @($title, $load)
        Wait-Enter 'POWER OFF, wait 5 s, ON (every run starts from a power-on: the injection counter restarts)'
    }
    return $t
}

$Sections['C'] = @{ need = '-AllowFlash; dcload-ip; a stopwatch helper (Enter key)'; run = {
    Step '(d) C  R239 CMD18 A/B: inj2-old (A), inj2 (B), cmd18 (C); stopwatch title + one load, twice each, power-cycle between' ''
    Log '    NOTE: stopping inside C leaves an INJECTION build (SDW off: netgd-mgr cannot use the card) on the drive.' 'Red'
    Log '          Then continue with -From C, or install the final firmware (-Section Z) or roll back (-Section R).' 'Red'
    foreach ($n in 'cmd18-inj2-old', 'cmd18-inj2', 'cmd18') {
        $null = Flash $n "C-$n"
        $null = Measure-Build $n
    }
    Log '    C table (name, run, title s, load s, notes):'
    Get-Content (Join-Path $sess 'cmd18.csv') | ForEach-Object { Log "      $_" }
    $rows = @(Get-Content (Join-Path $sess 'cmd18.csv') | ForEach-Object { $f = $_ -split ','; [pscustomobject]@{ n = $f[0]; title = [double]$f[2]; load = [double]$f[3] } })
    foreach ($n in 'cmd18-inj2-old', 'cmd18-inj2', 'cmd18') {
        $r = @($rows | Where-Object { $_.n -eq $n })
        if ($r.Count) { Result ("C mean {0,-15} title {1,6:N1} s  load {2,6:N1} s  ({3} runs)" -f $n, ($r | Measure-Object title -Average).Average, ($r | Measure-Object load -Average).Average, $r.Count) }
    }
    Log '    expected: inj2 (B) about equal to cmd18 (C); inj2-old (A) visibly slower (CMD17 after the 2 injected errors)' 'Yellow'
} }

$Sections['Z'] = @{ need = '-AllowFlash; after M and C'; run = {
    Step '(z) Z  final firmware' ''
    Get-Content (Join-Path $sess 'results.txt') | Where-Object { $_ -match 'M summary|C mean' } | ForEach-Object { Log "      $_" }
    $pick = Choose 'Which firmware stays on the drive?' @('rstgrace (M passed, C: B ~ C)', 'cmd18 (rstgrace failed M; C fine)', 'b8i-v7n (both new builds had problems)')
    $name = ($pick -split ' ')[0]
    $how = Choose 'How to install it?' @('netgd-ogfput ELF under dcload-ip (as in C)', 'the GUI firmware update (tests its real write path)')
    if ($how -like 'netgd-ogfput*') { $null = Flash $name 'Z' }
    else {
        if (-not $AllowFlash) { Fail 'the final install needs -AllowFlash' }
        $k = Assert-FwKit $name
        Start-Gui
        Log "    GUI: File -> Firmware update... ; .ogf = $($k[0]) ; netgd-ogfput.elf = $OgfputElf ; Start; RESET -> DCLOAD-IP; HOLD A on the TV when asked" 'Yellow'
        $r = Choose 'What did the GUI end with?' @('Installed', 'already runs this firmware', 'an error / not applied')
        Result "Z GUI install $name : $r"
        if ($r -like 'an error*') { Fail 'GUI install failed: use netgd-ogfput (rerun -Section Z) or the SD route (runbook e)' }
        Wait-Enter 'POWER OFF, wait 5 s, ON'
    }
    Start-Mgr 'confirm the final firmware'
    $now = Get-CardFw
    Result "Z final: card NETGD.OGF = $($now[0]) (wanted $name)"
    if ($now[0] -ne $name) { Fail "card NETGD.OGF is $($now[0]), not $name" }
    End-Mgr
    Wait-Enter 'RESET; GDmenu -> CRAZY TAXI once to the title (last check), then RESET back to GDmenu'
    Result "Z last boot check: $(Ask 'Crazy Taxi title reached and RESET went back to GDmenu?')"
} }

$Sections['R'] = @{ need = 'only to roll back; -AllowFlash; dcload-ip'; run = {
    Step '(e) R  ROLLBACK: a known firmware back with netgd-ogfput' ''
    $pick = Choose 'Which one?' @('b8i-v7n (R226 product, H1-H5 passed)', 'b8i-v6 (R226 product, v6)', 'b7v14 (older product)', 'cmd18 (R239 product)', 'rstgrace')
    $null = Flash (($pick -split ' ')[0]) 'R'
    Result "R rollback to $pick done (check GDmenu)"
} }

# ---------------------------------------------------------------- run
$order = @('P0', 'F', 'M', 'G0', 'G1', 'G2', 'G3', 'G4', 'G5', 'C', 'Z')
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
foreach ($n in $RnAll) { if ($n -lt 900 -or $n -gt 2047) { throw "-RnFolders / -RnTarget must be 900..2047 (got $n)" } }
if ($RnFolders.Count -ne 2 -or $RnAll.Count -ne 3) { throw '-RnFolders takes two numbers and -RnTarget a third, all different' }
if ($RnTarget -le $RnFolders[0] -or $RnTarget -ge $RnFolders[1]) { throw '-RnTarget must lie between the two -RnFolders (e.g. 900, 905 and 903)' }
Log "NetGD hardware session (next)  $(Get-Date -Format 'yyyy-MM-dd HH:mm')  kit $Kit  host $DcHost  sections: $($run -join ' ')  flash allowed: $([bool]$AllowFlash)"
$script:Gui = $null
Use-Session
if (-not $sess -and $run -notcontains 'P0') { New-Session; Log '    (no P0 state: sections that write or delete on the card will ask for P0)' 'Yellow' }
foreach ($s in $run) {
    try { & $Sections[$s].run }
    catch {
        Log ''
        Log "STOPPED in section ${s}: $($_.Exception.Message)" 'Red'
        if ($s -eq 'C') { Log 'the drive may now run an INJECTION build (SDW off): continue with -From C, or -Section Z (final firmware) / -Section R (rollback), both with -AllowFlash' 'Red' }
        Log "fix the cause, then continue with:  .\hw-session-next.ps1 -From $s   (or -Section $s)   log: $LogFile" 'Red'
        exit 1
    }
}
Log ''
Log "SESSION DONE ($($run -join ' ')).  Results: $(Join-Path $sess 'results.txt')   Log: $LogFile" 'Green'
