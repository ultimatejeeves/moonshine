# Starts the game on your own save data (F:\Vodka\data) with this folder's runtimes, and returns at once.
# The same switches the test runs use, without the scripted pad and frame capture:
#   LARP_DLSS_PATH        dlss\       DLSS, Ray Reconstruction and the DLSS 5 runtime (nvngx_dlssnr.dll must be here)
#   LARP_STREAMLINE_DIR   streamline\ DLSS frame generation and Reflex
#   LARP_LAZY_PIPELINES   1           no replay of the whole pipeline list at the start (hours-long black screen
#                                     on this PC while Windows has under 2 GB of commit headroom)
#   LARP_BULK_COMMIT_CHECK 0          pipeline making at full speed: this PC's pagefile grows on demand, so the
#                                     commit headroom the layer watches is always near zero (local switch, 2026-12-13)
# The layer's log: logs\play.err.log.
#   LARP_ULTRAWIDE        1           only while the main display is not 16:9 (the phone's display while streaming
#                                     with Reflect Host, 3120x1440): the built-in VI-Ultrawide then makes the game
#                                     render at that display's own size and shape, no bars and no stretching. Its
#                                     options (HUD size, FOV) are in ultrawide\uw-options.ini. The size is fixed at
#                                     the start: start the game on the display it is to be played on.
#                                     -Wide on / off forces it either way.
param(
    [string]$Root = $PSScriptRoot,
    [ValidateSet('auto', 'on', 'off')][string]$Wide = 'auto'
)
$ErrorActionPreference = 'Stop'
if (Get-Process vodka -ErrorAction SilentlyContinue) { throw 'vodka.exe is already running' }
$gameDir = (Get-Content (Join-Path $Root 'game-dir.txt') -TotalCount 1).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at $title" }

Get-ChildItem env:LARP_*, env:LARPX_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:LARP_CACHE_DIR = Join-Path $Root 'cache'
$env:LARP_DATA_DIR = Join-Path $Root 'data'
$env:LARP_DLSS_PATH = Join-Path $Root 'dlss'
$env:LARP_FSR_PATH = Join-Path $Root 'fsr'
$sl = Join-Path $Root 'streamline'
if (Test-Path (Join-Path $sl 'sl.interposer.dll')) { $env:LARP_STREAMLINE_DIR = $sl }
$env:LARP_SHADER_REPLACE = Join-Path $Root 'shader-replace'
$env:LARP_LAZY_PIPELINES = '1'
$env:LARP_BULK_COMMIT_CHECK = '0'
$env:LARP_LOG = 'info'
$env:NO_COLOR = '1'

# The main display's size in real pixels (not divided by the Windows display scale).
Add-Type -Namespace VodkaPlay -Name Display -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
static extern bool EnumDisplaySettingsW(IntPtr device, int mode, byte[] devmode);
public static int[] MainSize() {
    var dm = new byte[220];
    BitConverter.GetBytes((short)220).CopyTo(dm, 68);              // dmSize
    if (!EnumDisplaySettingsW(IntPtr.Zero, -1, dm)) return null;   // the main display's current mode
    return new[] { BitConverter.ToInt32(dm, 172), BitConverter.ToInt32(dm, 176) };  // dmPelsWidth, dmPelsHeight
}
'@
$main = [VodkaPlay.Display]::MainSize()
$shape = if ($main -and $main[1] -gt 0) { $main[0] / $main[1] } else { 16 / 9 }
$wideOn = switch ($Wide) { 'on' { $true } 'off' { $false } default { [Math]::Abs($shape - 16 / 9) -gt 0.01 } }
if ($wideOn) { $env:LARP_ULTRAWIDE = '1' }

$logs = Join-Path $Root 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
Set-Location $Root
$p = Start-Process -FilePath (Join-Path $Root 'vodka.exe') `
    -ArgumentList @('run', "`"$title`"", '--execute', '--console', 'series-x', '--', '-skipToIIS') `
    -NoNewWindow -PassThru -RedirectStandardOutput (Join-Path $logs 'play.out.log') -RedirectStandardError (Join-Path $logs 'play.err.log')
"started pid $($p.Id) at $(Get-Date -Format 'HH:mm:ss'); main display $($main -join 'x'), widescreen patches $(if ($wideOn) { 'on' } else { 'off' }); log: $(Join-Path $logs 'play.err.log')"
