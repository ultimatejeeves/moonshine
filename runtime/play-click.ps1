# What the desktop shortcut "VODKA (custom settings)" runs: play.ps1 with no window, and a message box
# if the game could not be started (already running, game folder missing).
try {
    & (Join-Path $PSScriptRoot 'play.ps1') | Out-Null
} catch {
    Add-Type -AssemblyName System.Windows.Forms
    [void][System.Windows.Forms.MessageBox]::Show("$($_.Exception.Message)", 'VODKA could not start', 'OK', 'Warning')
}
