$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Session-Status.ps1"
$build = "$PSScriptRoot\native\build-stg\Release"
foreach ($mode in 'normal','exit-without-callback','route') {
    $worker = Start-Process -FilePath "$build\worker_lifecycle_tests.exe" -ArgumentList $mode -WindowStyle Hidden -PassThru
    try {
        $creation = $worker.StartTime.ToUniversalTime().ToFileTimeUtc()
        if ($mode -eq 'route') {
            Start-Sleep -Milliseconds 1800
            $signal = [Threading.EventWaitHandle]::OpenExisting("Local\StG-Dev3-Route-$($worker.Id)-$creation")
            try { if (!$signal.Set()) { throw 'Signal failed.' } } finally { $signal.Dispose() }
        }
        if ($mode -ne 'route' -and (!$worker.WaitForExit(15000) -or $worker.ExitCode -ne 0)) { throw 'Worker test did not exit cleanly.' }
        $dir = @(Get-ChildItem "$PSScriptRoot\validation" -Directory -Filter "spool-test-worker-$($worker.Id)-*" |
            Where-Object { $_.Name -match '-(\d+)$' -and [long]$Matches[1] -ge $creation })
        if ($dir.Count -ne 1) { throw 'Worker test folder missing or ambiguous.' }
        $path = $dir[0].FullName
        if ($mode -eq 'route') {
            $timer = [Diagnostics.Stopwatch]::StartNew()
            do {
                Start-Sleep -Milliseconds 100
                $footer = Get-Content "$path\vise.diagnostics.log" -Tail 1
            } while ($footer -notmatch '^Writer stopped reason=route end ' -and $timer.Elapsed.TotalSeconds -lt 2)
            if ($worker.HasExited -or $footer -notmatch '^Writer stopped reason=route end ') { throw 'No live writer stop' }
        }
        $result = & "$build\ViseCaptureController.exe" --recover $path $worker.Id ([Diagnostics.Stopwatch]::Frequency)
        $code = $LASTEXITCODE
        if ($mode -eq 'route' -and ($worker.HasExited -or !$worker.WaitForExit(10000) -or $worker.ExitCode -ne 0)) { throw 'Expected recovery before host exit' }
        $last = Get-Content "$path\vise.diagnostics.log" -Tail 1
        $live = @(Import-Csv "$path\vise-telemetry.csv")
        $final = @(Import-Csv "$path\vise-telemetry-final.csv")
        $interrupted = $mode -eq 'exit-without-callback'
        if ($interrupted) {
            if ($code -ne 6 -or $result -notcontains 'CpuStopped=0' -or $last -match 'Writer stopped') { throw 'Interruption not detected.' }
        } else {
            $reason = if ($mode -eq 'route') { 'route end' } else { 'host shutdown' }
            if ($code -ne 0 -or $result -notcontains 'CpuStopped=1' -or $result -notcontains 'Damaged=0' -or
                $live.Count -ne $final.Count -or !$live.Count -or
                $last -notmatch "^Writer stopped reason=$reason writes=\d+ last_sample=$($live.Count) .*dropped_samples=0 .*flush_error=0 spool_error=0 ") {
                throw "Footer or recovery failed for $mode. $last"
            }
        }
        $capture = [ordered]@{
            RecoveryExitCode = $code; StagingRecoveryVerified = ($code -eq 0); CpuStopConfirmed = !$interrupted
            WrittenTelemetryFlushed = $true; ViseFlushConfirmed = !$interrupted; WrittenTelemetrySequenceVerified = $true
            WriterDroppedEvents = 0; WriterDroppedSamples = 0; PresentMonExitCode = 0; PresentMonDataVerified = $true
            PresentMonLostEvents = 0; WriterStopReason = $reason
            StagedSamples = $final.Count; RecoveredSamples = $final.Count; LiveWrittenRows = $live.Count
            WriterLastSample = $live.Count; RouteEndRequestQpc = ($mode -eq 'route')
        }
        $expected = if ($interrupted) { 'partial' } elseif ($mode -eq 'route') { 'route-only' } else { 'captured' }
        if ((Get-StgCaptureStatus $capture $false) -ne $expected) { throw "Status mismatch for $mode." }
        if ((Get-StgCaptureStatus $capture $true) -ne 'partial') { throw 'Early exit not detected.' }
        $capture.PresentMonDataVerified = $false
        if ((Get-StgCaptureStatus $capture $false) -ne 'partial') { throw 'Missing frame data not detected.' }
        $capture.PresentMonDataVerified = $true
        $capture.PresentMonLostEvents = 1
        if ((Get-StgCaptureStatus $capture $false) -ne 'partial') { throw 'ETW loss not detected.' }
        $capture.PresentMonLostEvents = $null
        if ((Get-StgCaptureStatus $capture $false) -ne 'partial') { throw 'Unknown ETW loss accepted.' }
        $capture.PresentMonLostEvents = 0
        $capture.WriterDroppedEvents = 1
        if ((Get-StgCaptureStatus $capture $false) -ne 'partial') { throw 'Writer event loss accepted.' }
        $capture.WriterDroppedEvents = 0
        $capture.LiveWrittenRows++
        if ((Get-StgCaptureStatus $capture $false) -ne 'partial') { throw 'Count mismatch not detected.' }
        "$mode recovery=$code live=$($live.Count) recovered=$($final.Count) classifier=$expected fixture=$path"
    } finally { $worker.Dispose() }
}
