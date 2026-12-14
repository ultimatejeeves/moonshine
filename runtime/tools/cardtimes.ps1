# Sums a run's LARP_CARD_TIMES reports over a stretch of the log: frame rate, the card's time per frame by
# class (compute, draws, the layer's own, between lists) and the heaviest zones, frame-weighted.
#   cardtimes.ps1 -Log <err.log> -FromSeconds 360 -ToSeconds 520 [-MinDraws 1000] [-Top 25]
# Seconds count from the log's first timestamp. Only reports whose frame line has at least -MinDraws draws
# a frame count (menus and loading screens out).
param(
    [Parameter(Mandatory)][string]$Log,
    [double]$FromSeconds = 0,
    [double]$ToSeconds = 1e9,
    [int]$MinDraws = 1000,
    [int]$Top = 25
)
$lines = Get-Content -LiteralPath $Log
$stamp = { param($l) if ($l -match '^(\d{4}-\d\d-\d\dT[\d:.]+)Z') { [datetime]::Parse($matches[1], [cultureinfo]::InvariantCulture) } }
$t0 = $null
foreach ($l in $lines) { $t0 = & $stamp $l; if ($t0) { break } }
$zones = @{}; $frames = 0.0; $reports = 0
$fps = New-Object System.Collections.Generic.List[double]; $draws = New-Object System.Collections.Generic.List[double]
$gq = 0.0; $p95 = New-Object System.Collections.Generic.List[double]; $longest = 0.0; $reflex = New-Object System.Collections.Generic.List[double]
$prep = New-Object System.Collections.Generic.List[double]
$inWindow = $false; $lastDraws = 0
foreach ($l in $lines) {
    $t = & $stamp $l
    if (-not $t) { continue }
    $s = ($t - $t0).TotalSeconds
    if ($s -lt $FromSeconds -or $s -ge $ToSeconds) { continue }
    if ($l -match 'times between presents over \d+ frames: shortest [\d.]+ ms, median [\d.]+, 95th percentile ([\d.]+), 99th [\d.]+, longest ([\d.]+)') {
        $pendingP95 = [double]$matches[1]; $pendingLong = [double]$matches[2]
    } elseif ($l -match 'larp_gpu::host: ([\d.]+) fps, [\d.]+ ms/frame \(([\d.]+) ms preparing.*?, (\d+) draws/frame') {
        $lastDraws = [int]$matches[3]; $inWindow = $lastDraws -ge $MinDraws
        if ($inWindow) { $fps.Add([double]$matches[1]); $draws.Add($lastDraws); $prep.Add([double]$matches[2]); $p95.Add($pendingP95); if ($pendingLong -gt $longest) { $longest = $pendingLong } }
    } elseif ($inWindow -and $l -match 'Reflex: \d+ sleeps before a game tick since the last line, ([\d.]+) ms on average') {
        $reflex.Add([double]$matches[1])
    } elseif ($inWindow -and $l -match "the card's time by what ran \(LARP_CARD_TIMES\), per frame over (\d+) frames: graphics queue ([\d.]+) ms") {
        $n = [double]$matches[1]; $frames += $n; $reports++; $gq += [double]$matches[2] * $n
        $rest = ($l -split 'the heaviest as ms a frame \(stretches a frame, the longest stretch in ms\): ', 2)[1]
        $z = ($rest -split '; the draws of all pipelines by their last stage', 2)[0]
        foreach ($e in ($z -split '; ')) {
            if ($e -match '^(.*) ([\d.]+) \(([\d.]+), ([\d.]+)\)$') { $zones[$matches[1]] += [double]$matches[2] * $n }
        }
    }
}
if ($frames -eq 0) { "no LARP_CARD_TIMES reports with >= $MinDraws draws between $FromSeconds s and $ToSeconds s"; return }
$med = { param($v) $a = $v | Sort-Object; if ($a.Count) { $a[[int][Math]::Floor(($a.Count - 1) / 2)] } }
"window $FromSeconds-$ToSeconds s: $reports reports, $frames frames; fps median $(& $med $fps) (min $(($fps | Measure-Object -Minimum).Minimum), max $(($fps | Measure-Object -Maximum).Maximum)); draws/frame median $(& $med $draws)"
"present interval: median of window p95 $(& $med $p95) ms, longest $longest ms; layer preparing median $(& $med $prep) ms; Reflex pre-tick sleep median $(& $med $reflex) ms"
"card: graphics queue {0:N2} ms a frame in timed stretches" -f ($gq / $frames)
$rows = $zones.GetEnumerator() | ForEach-Object { [pscustomobject]@{ ms = $_.Value / $frames; name = $_.Key } }
$class = { param($n) if ($n -like 'between lists*') { if ($n -eq 'between lists') { 'between lists (all)' } else { $null } } elseif ($n -like 'compute *') { 'compute dispatches' } elseif ($n -like 'draws*') { 'draws' } elseif ($n -like 'layer:*') { "the layer's own" } else { 'other (list start etc.)' } }
'--- by class, among the forty heaviest of each report (a floor: the long tail below the forty is not listed) ---'
$rows | ForEach-Object { $c = & $class $_.name; if ($c) { [pscustomobject]@{ c = $c; ms = $_.ms } } } | Group-Object c |
    ForEach-Object { '{0,8:N2} ms  {1}' -f (($_.Group.ms | Measure-Object -Sum).Sum), $_.Name } | Sort-Object -Descending
"--- heaviest $Top zones, ms a frame ---"
$rows | Sort-Object ms -Descending | Select-Object -First $Top | ForEach-Object { '{0,8:N3}  {1}' -f $_.ms, $_.name }
