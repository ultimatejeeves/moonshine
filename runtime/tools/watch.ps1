# Waits (until a pattern shows in the game's stderr log, the process ends, or the time passes), asks the
# layer for a frame capture (a file named `now` in the capture folder), and prints the state: process and
# system memory, the latest frame-rate lines, and the warnings and errors since the last call.
param(
    [string]$Err = 'F:\Vodka\logs\test-run.err.log',
    [string]$Capture = 'F:\Vodka\capture',
    [int]$WaitSeconds = 0,
    [string]$Until = '',
    [switch]$NoShot
)
$state = Join-Path $Capture 'watch-offset.txt'
$from = if (Test-Path $state) { [int](Get-Content $state) } else { 0 }
$sw = [Diagnostics.Stopwatch]::StartNew()
while ($sw.Elapsed.TotalSeconds -lt $WaitSeconds) {
    if (-not (Get-Process vodka -ErrorAction SilentlyContinue)) { break }
    if ($Until -and (Test-Path $Err) -and (Get-Content -LiteralPath $Err | Select-Object -Skip $from | Select-String -Pattern $Until -Quiet)) { break }
    Start-Sleep -Seconds 2
}
$g = Get-Process vodka -ErrorAction SilentlyContinue | Select-Object -First 1
if ($g) {
    $age = [int]((Get-Date) - $g.StartTime).TotalSeconds
    "vodka pid $($g.Id): age $age s, private $([int]($g.PrivateMemorySize64 / 1MB)) MB, working set $([int]($g.WorkingSet64 / 1MB)) MB"
} else { 'vodka: NOT RUNNING' }
$os = Get-CimInstance Win32_OperatingSystem
"system commit: {0:N0} of {1:N0} MB; free RAM {2:N0} MB" -f (($os.TotalVirtualMemorySize - $os.FreeVirtualMemory) / 1KB), ($os.TotalVirtualMemorySize / 1KB), ($os.FreePhysicalMemory / 1KB)
$shot = $null
if ($g -and -not $NoShot) {
    $before = @(Get-ChildItem $Capture -Filter 'frame-*.png' -ErrorAction SilentlyContinue | ForEach-Object Name)
    New-Item -ItemType File -Force (Join-Path $Capture 'now') | Out-Null
    $t = [Diagnostics.Stopwatch]::StartNew()
    while ($t.Elapsed.TotalSeconds -lt 8 -and -not $shot) {
        Start-Sleep -Milliseconds 400
        $shot = Get-ChildItem $Capture -Filter 'frame-*.png' -ErrorAction SilentlyContinue | Where-Object { $_.Name -notin $before } |
            Sort-Object LastWriteTime | Select-Object -Last 1
    }
    if ($shot) { Start-Sleep -Milliseconds 500; "capture: $($shot.FullName)" } else { 'capture: none written' }
}
if (Test-Path $Err) {
    $all = Get-Content -LiteralPath $Err
    $new = $all | Select-Object -Skip $from
    "log lines: $($all.Count) (+$($new.Count) new)"
    $cut = { param($s) $s.Substring(0, [Math]::Min(430, $s.Length)) }
    $new | Select-String -Pattern ' WARN | ERROR |panicked|input script|pipelines: every|pipelines: those|larp build|vodka|VODKA|save|storage:' |
        Where-Object { $_.Line -notmatch 'shader replaced' } | Select-Object -Last 25 | ForEach-Object { & $cut $_.Line }
    '--- latest ---'
    $all | Select-String -Pattern ' fps, ' | Select-Object -Last 2 | ForEach-Object { & $cut $_.Line }
    $all | Select-String -Pattern 'times between presents' | Select-Object -Last 1 | ForEach-Object { & $cut $_.Line }
    $all | Select-String -Pattern 'card memory' | Select-Object -Last 1 | ForEach-Object { & $cut $_.Line }
    $all | Select-String -Pattern 'memory: process' | Select-Object -Last 1 | ForEach-Object { & $cut $_.Line }
    $all.Count | Set-Content $state
}
