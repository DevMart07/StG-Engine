param([string]$Destination,[int]$Port=19387)
$ErrorActionPreference='Stop'
# Never attach the debugging port to a daily or already running launcher.
if (Get-Process stg-launcher,larp-launcher,stg-engine -ErrorAction SilentlyContinue) {
    throw 'Close StG before running this isolated launcher check.'
}
$marker = Join-Path $Destination 'stg-portable.txt'
if (!(Test-Path -LiteralPath $marker -PathType Leaf)) {
    throw 'Expected an isolated portable installation'
}
$start=[Diagnostics.ProcessStartInfo]::new((Join-Path $Destination 'stg-launcher.exe'))
$start.WorkingDirectory=$env:WINDIR
$start.UseShellExecute=$false
$start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS']="--remote-debugging-port=$Port --remote-debugging-address=127.0.0.1"
$launcher=[Diagnostics.Process]::Start($start)
try {
    node "$PSScriptRoot\test-stg-launcher-ui.mjs" $Port
    if($LASTEXITCODE){throw 'Installed launcher failed UI probe'}
    if($launcher.HasExited){throw "Launcher exited unexpectedly: $($launcher.ExitCode)"}
} finally {
    if(!$launcher.HasExited){[void]$launcher.CloseMainWindow();if(!$launcher.WaitForExit(5000)){$launcher.Kill();$launcher.WaitForExit()}}
    $launcher.Dispose()
}
