# Starts the game as F:\Vodka\bin\launch.ps1 did, with VODKA's vodka.exe (options.ini's frame rate, the package's cache, DLSS
# and FSR folders, intro skipped), plus a scripted pad and the layer's frame capture, and waits for it to
# end. stdout and stderr go to separate files so the tracing lines can be read live.
#   -Set 'LARP_CARD_TIMES=1','LARP_UPSCALER_SCALE=performance'   further switches for this run
#   -Ini 'vrs_enabled=on','water_quality=low'                    settings.ini lines for this run
param(
    [string]$Root = 'F:\Vodka',
    [Parameter(Mandatory)][string]$InputScript,
    [Parameter(Mandatory)][string]$Capture,
    [string]$Name = 'test-run',
    [string[]]$Set = @(),
    # 'baseline': every run starts from a fresh copy of F:\Vodka\baseline\data (the manual save in the
    # open world, with this install's settings) in F:\Vodka\test-data. 'live': the player's own data folder.
    # 'copy': a fresh copy of the player's own data folder in F:\Vodka\test-data (the live folder is not written).
    [ValidateSet('baseline', 'live', 'copy')][string]$Data = 'baseline',
    # Close the game this many seconds after its start (0: run until it ends).
    [int]$Seconds = 0,
    # settings.ini lines for this run, 'key=value' (baseline data only; the pristine copy is not changed).
    [string[]]$Ini = @(),
    [ValidateSet('series-x', 'series-s')][string]$Console = 'series-x',
    # The binary to run, for trying a build without installing it.
    [string]$Exe = ''
)
$ErrorActionPreference = 'Stop'
$bin = $Root
if (-not $Exe) { $Exe = Join-Path $bin 'vodka.exe' }
$gameDir = (Get-Content (Join-Path $Root 'game-dir.txt') -TotalCount 1).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at $title" }

# The test copy is never deleted: the one before is moved to save-backups\test-data-<time>, so a session
# played in a test run keeps its saves (a 56-minute session was lost this way on 2026-12-09).
function Reset-Work {
    $w = Join-Path $Root 'test-data'
    if (-not (Test-Path $w)) { return }
    $keep = Join-Path $Root 'save-backups'
    New-Item -ItemType Directory -Force $keep | Out-Null
    Move-Item -LiteralPath $w -Destination (Join-Path $keep ("test-data-" + (Get-Date -Format 'yyyyMMdd-HHmmss')))
}

Get-ChildItem env:LARP_*, env:LARPX_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:LARP_CACHE_DIR = Join-Path $Root 'cache'
if ($Data -eq 'baseline') {
    $pristine = Join-Path $Root 'baseline\data'
    $work = Join-Path $Root 'test-data'
    if (-not (Test-Path (Join-Path $pristine '7952987A\saves'))) { throw "no baseline save at $pristine" }
    Reset-Work
    Copy-Item -LiteralPath $pristine -Destination $work -Recurse
    $env:LARP_DATA_DIR = $work
    if ($Ini) {
        $iniPath = Join-Path $work '7952987A\settings.ini'
        $lines = Get-Content -LiteralPath $iniPath
        foreach ($pair in $Ini) {
            $k, $v = $pair -split '=', 2
            $pattern = '^' + [regex]::Escape($k) + '\s*='
            if (-not ($lines -match $pattern)) { throw "settings.ini has no key $k" }
            $lines = $lines | ForEach-Object { if ($_ -match $pattern) { "$k = $v" } else { $_ } }
        }
        Set-Content -LiteralPath $iniPath -Value $lines
    }
} elseif ($Data -eq 'copy') {
    if ($Ini) { throw '-Ini changes only the baseline copy' }
    $work = Join-Path $Root 'test-data'
    Reset-Work
    robocopy (Join-Path $Root 'data') $work /E /XF *.dmp /NFL /NDL /NJH /NJS /NP | Out-Null
    $env:LARP_DATA_DIR = $work
} else {
    if ($Ini) { throw '-Ini changes only the baseline copy' }
    $env:LARP_DATA_DIR = Join-Path $Root 'data'
}
$env:LARP_FRAME_RATE = '60'
$env:LARP_DLSS_PATH = Join-Path $bin 'dlss'
$env:LARP_FSR_PATH = Join-Path $bin 'fsr'
$sl = Join-Path $bin 'streamline'
if (Test-Path (Join-Path $sl 'sl.interposer.dll')) { $env:LARP_STREAMLINE_DIR = $sl }
$env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace'
$env:LARP_LOG = 'info'
$env:NO_COLOR = '1'
$env:LARP_INPUT_SCRIPT = $InputScript
$env:LARP_CAPTURE = $Capture
foreach ($s in $Set) {
    $k, $v = $s -split '=', 2
    if (-not $k -or $null -eq $v) { throw "-Set takes NAME=value, not $s" }
    Set-Item "env:$k" $v
}
New-Item -ItemType Directory -Force $Capture | Out-Null
Remove-Item (Join-Path $Capture 'watch-offset.txt') -ErrorAction SilentlyContinue

$logs = Join-Path $Root 'logs'
$out = Join-Path $logs "$Name.out.log"
$err = Join-Path $logs "$Name.err.log"
Set-Location $Root
$p = Start-Process -FilePath $Exe -ArgumentList @('run', "`"$title`"", '--execute', '--console', $Console, '--', '-skipToIIS') `
    -NoNewWindow -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
$null = $p.Handle
"started pid $($p.Id) at $(Get-Date -Format 'HH:mm:ss'); switches: $($Set -join ' ') $($Ini -join ' '); stderr: $err"
if ($Seconds -gt 0) {
    # A timed run: a frame is asked for 12 s before the end (the capture folder's 'now' file), then the game is closed.
    if (-not $p.WaitForExit([Math]::Max(1, $Seconds - 12) * 1000)) { Set-Content -LiteralPath (Join-Path $Capture 'now') -Value '' }
    if (-not $p.WaitForExit(12000)) {
        $null = $p.CloseMainWindow()
        if (-not $p.WaitForExit(8000)) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
        "closed after $Seconds s"
    }
} else {
    $p.WaitForExit()
}
"exit $($p.ExitCode) (0x$('{0:X8}' -f $p.ExitCode)) at $(Get-Date -Format 'HH:mm:ss')"
Get-Content -LiteralPath $err -Tail 4 | ForEach-Object { $_.Substring(0, [Math]::Min(500, $_.Length)) }
