# No elevation. Run once while parked, before closing the game.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$expected = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\releases\StG-Engine-0.1.0-dev.3\stg-engine.exe'))
$games = @(Get-Process -Name stg-engine,vodka -ErrorAction SilentlyContinue | Where-Object { $_.Path -iin @($expected,([IO.Path]::ChangeExtension((Join-Path (Split-Path $expected) "vodka"),"exe"))) })
if ($games.Count -ne 1) { throw 'Expected exactly one running StG Engine game.' }
$game = $games[0]
$creation = $game.StartTime.ToUniversalTime().ToFileTimeUtc()
$candidates = @(Get-ChildItem (Join-Path $PSScriptRoot 'telemetry') -Directory -Filter "session-$($game.Id)-*" |
    Where-Object { $_.Name -match '^session-\d+-(\d+)$' -and [long]$Matches[1] -ge $creation })
if ($candidates.Count -ne 1) { throw 'No unique active telemetry directory.' }
$session = $candidates[0].FullName
$manifest = Get-Content -LiteralPath "$session\session-manifest.json" -Raw | ConvertFrom-Json
if ($manifest.SessionId -ne (Split-Path $session -Leaf) -or $manifest.GamePid -ne $game.Id -or
    $manifest.ProcessCreationFileTime -ne $creation -or $manifest.QpcFrequency -ne [Diagnostics.Stopwatch]::Frequency) {
    throw 'Capture is not recording for this exact game process.'
}
if ($manifest.Status -eq 'recording' -and !(Test-Path -LiteralPath "$session\route-end.json")) {
$signal = [Threading.EventWaitHandle]::OpenExisting("Local\StG-Dev3-Route-$($game.Id)-$creation")
try {
    $request = [ordered]@{
        GamePid = $game.Id
        ProcessCreationFileTime = $creation
        EndRequestQpc = [Diagnostics.Stopwatch]::GetTimestamp()
        QpcFrequency = [Diagnostics.Stopwatch]::Frequency
        EndRequestUtc = [DateTime]::UtcNow.ToString('o')
    }
    $request | ConvertTo-Json | Out-File -LiteralPath "$session\route-end.json" -NoClobber -Encoding utf8
    if (!$signal.Set()) { throw 'Could not signal route end.' }
} finally { $signal.Dispose() }
}
$time = [Diagnostics.Stopwatch]::StartNew()
do {
    Start-Sleep -Milliseconds 250
    $state = Get-Content -LiteralPath "$session\session-manifest.json" -Raw | ConvertFrom-Json
    if ($state.SessionId -ne $manifest.SessionId -or $state.GamePid -ne $game.Id -or
        $state.ProcessCreationFileTime -ne $creation -or $state.QpcFrequency -ne [Diagnostics.Stopwatch]::Frequency) {
        throw 'Session identity changed during finalization.'
    }
    if ($state.Status -in 'partial','failed-or-incomplete','recovered-unconfirmed-shutdown') {
        throw "Recording incomplete ($($state.Status)). $($state.Error) ETW loss: $($state.PresentMonLostEvents). See $session."
    }
    if ($state.Status -eq 'route-only') {
        . (Join-Path $PSScriptRoot 'Session-Status.ps1')
        if ((Get-StgCaptureStatus $state $false) -ne 'route-only' -or !$state.AnalysisCompletedUtc -or
            !(Test-Path -LiteralPath "$session\analysis-report.md" -PathType Leaf)) {
            throw 'The route is missing verification evidence. Open recorded results.'
        }
        "Recording saved and verified. PresentMon stopped, telemetry flushed and recovered. $session"
        return
    }
    if ($state.Status -notin 'recording','finalizing','checking-analysis') { throw "Cannot finish session in state $($state.Status)." }
} while ($time.Elapsed.TotalSeconds -lt 120)
throw "Finalization is still pending after two minutes. Check Recording Status before starting another run. $session"