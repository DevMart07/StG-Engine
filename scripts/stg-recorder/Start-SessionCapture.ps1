param(
    [Parameter(Mandatory=$true)][int]$GamePid,
    [Parameter(Mandatory=$true)][long]$ProcessCreationFileTime,
    [Parameter(Mandatory=$true)][long]$QpcFrequency,
    [Parameter(Mandatory=$true)][string]$SessionDirectory
)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
. (Join-Path $root 'Session-Status.ps1')
$logPath = Join-Path $SessionDirectory 'capture-helper.log'
$manifestPath = Join-Path $SessionDirectory 'session-manifest.json'
$pmCsv = Join-Path $SessionDirectory 'presentmon.csv'
$telemetry = Join-Path $SessionDirectory 'vise-telemetry.csv'
$diagLog = Join-Path $SessionDirectory 'vise.diagnostics.log'
$pm = $null
$stop = $null
$game = $null
$counters = @()
$manifest = [ordered]@{
    SessionId = Split-Path $SessionDirectory -Leaf
    GamePid = $GamePid
    ProcessCreationFileTime = $ProcessCreationFileTime
    QpcFrequency = $QpcFrequency
    HelperStartedUtc = [DateTime]::UtcNow.ToString('o')
    SessionDirectory = $SessionDirectory
    PresentMonCsv = $pmCsv
    ViseCsv = $telemetry
    ViseLog = $diagLog
    Status = 'starting'
    PresentMonExitCode = $null
    PresentMonDataVerified = $false
    PresentMonLostEvents = $null
    ViseFlushConfirmed = $false
    PhysicalDiskAvailable = $false
}
function Log([string]$message) {
    Add-Content -LiteralPath $logPath -Encoding UTF8 -Value (([DateTime]::UtcNow.ToString('o')) + ' ' + $message)
}
function Save-Manifest {
    $pending = "$manifestPath.$([Guid]::NewGuid().ToString('N')).pending"
    [IO.File]::WriteAllText($pending, ($manifest | ConvertTo-Json -Depth 5))
    if ([IO.File]::Exists($manifestPath)) {
        for ($attempt=0; ; $attempt++) {
            try {
                [IO.File]::Replace($pending, $manifestPath, [NullString]::Value)
                break
            } catch [IO.IOException] {
                if ($attempt -ge 5) { throw }
                Start-Sleep -Milliseconds 40
            }
        }
    } else {
        [IO.File]::Move($pending, $manifestPath)
    }
}
if (Test-Path -LiteralPath $manifestPath) { throw 'Existing session manifest. Refusing to reuse a recording.' }
if ($manifest.SessionId -notmatch "^session-$GamePid-(\d+)$" -or [long]$Matches[1] -lt $ProcessCreationFileTime -or
    [IO.Path]::GetFullPath((Split-Path $SessionDirectory -Parent)) -ne [IO.Path]::GetFullPath((Join-Path $root 'telemetry'))) {
    throw 'Unexpected recording directory.'
}
try {
    Save-Manifest
    Log 'Capture helper started.'
    $game = [Diagnostics.Process]::GetProcessById($GamePid)
    $null = $game.Handle
    if ($game.ProcessName -inotmatch '^(stg-engine|vodka)$' -or $game.StartTime.ToUniversalTime().ToFileTimeUtc() -ne $ProcessCreationFileTime) {
        throw 'Target process identity changed.'
    }
    if ($QpcFrequency -ne [Diagnostics.Stopwatch]::Frequency) { throw 'QPC frequency mismatch.' }
    $exe = Join-Path $root 'tools\PresentMon-2.5.1-x64.exe'
    $expectedHash = '9BEC3083069F58F911E6A512F4806DB51A27BD096103087BC1D05EF54C80A191'
    if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $expectedHash) {
        throw 'PresentMon executable hash differs from the verified 2.5.1 build.'
    }
    $traceName = 'VisePerf_' + [Guid]::NewGuid().ToString('N')
    $manifest.PresentMonPath = $exe
    $manifest.PresentMonSha256 = $expectedHash
    $manifest.TraceSessionName = $traceName
    # Create at the caller's integrity level. The elevated controller only waits.
    $created = $false
    $stop = [Threading.EventWaitHandle]::new($false,[Threading.EventResetMode]::ManualReset,
        "Local\StG-CaptureStop-$GamePid-$ProcessCreationFileTime-$traceName",[ref]$created)
    if (!$created) { throw 'Capture stop event already exists.' }
    $controller = Join-Path $root 'native\build-stg\Release\ViseCaptureController.exe'
    if (!(Test-Path -LiteralPath $controller)) { throw 'Capture controller is missing.' }
    $arguments = "--capture $GamePid $ProcessCreationFileTime `"$SessionDirectory`" $traceName"
    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    $launch = @{ FilePath=$controller; ArgumentList=$arguments; PassThru=$true; WindowStyle='Hidden' }
    if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        $manifest.ControllerElevated = $true
    } else {
        Log 'Requesting Windows administrator consent for PresentMon trace capture.'
        $launch.Verb = 'RunAs'
        $manifest.ControllerElevated = $true
    }
    try {
        $pm = Start-Process @launch
    } catch {
        if ($_.Exception.NativeErrorCode -eq 1223 -or $_.Exception.InnerException.NativeErrorCode -eq 1223) {
            throw 'Windows recording consent was declined. No usable capture was started.'
        }
        throw
    }
    $null = $pm.Handle
    $manifest.ControllerPid = $pm.Id
    $manifest.ControllerStartedQpc = [Diagnostics.Stopwatch]::GetTimestamp()
    $manifest.Status = 'recording'
    Save-Manifest
    Log "Capture controller started for game PID $GamePid, trace $traceName."

    # Optional system-wide physical-disk counters. These do not identify game I/O.
    try {
        foreach ($name in @('Disk Read Bytes/sec','Disk Write Bytes/sec','Avg. Disk sec/Read','Avg. Disk sec/Write')) {
            $counter = New-Object Diagnostics.PerformanceCounter('PhysicalDisk', $name, '_Total', $true)
            $null = $counter.NextValue()
            $counters += $counter
        }
        $manifest.PhysicalDiskAvailable = $true
    } catch {
        Log ('Physical disk counters unavailable: ' + $_.Exception.Message)
        foreach ($c in $counters) { $c.Dispose() }
        $counters = @()
    }
    $diskPath = Join-Path $SessionDirectory 'physical-disk.csv'
    $diskWriter = $null
    if ($counters.Count -eq 4) {
        $diskWriter = New-Object IO.StreamWriter($diskPath, $false, [Text.Encoding]::UTF8)
        $diskWriter.WriteLine('qpc,read_bytes_per_sec,write_bytes_per_sec,read_seconds_per_op,write_seconds_per_op')
    }
    $culture = [Globalization.CultureInfo]::InvariantCulture
    $earlyExit = $false
    $nextDisk = [Diagnostics.Stopwatch]::GetTimestamp()
    try {
        $routePath = Join-Path $SessionDirectory 'route-end.json'
        $routeStop = $false
        $requested = $null
        while (!$game.WaitForExit(250)) {
            if (Test-Path -LiteralPath $routePath -PathType Leaf) {
                if (!$requested) { $requested = [Diagnostics.Stopwatch]::StartNew() }
                try {
                    $route = Get-Content -LiteralPath $routePath -Raw | ConvertFrom-Json
                    if ($route.GamePid -ne $GamePid -or $route.ProcessCreationFileTime -ne $ProcessCreationFileTime -or
                        $route.QpcFrequency -ne $QpcFrequency -or $route.EndRequestQpc -lt $manifest.ControllerStartedQpc -or
                        $route.EndRequestQpc -gt [Diagnostics.Stopwatch]::GetTimestamp()) { throw 'Wrong route identity.' }
                    $footer = Get-Content -LiteralPath $diagLog -Tail 1
                    if ($footer -match '^Writer stopped reason=route end ') {
                        $routeStop = $true
                        break
                    }
                } catch {
                    if ($requested.Elapsed.TotalSeconds -ge 15) { throw }
                }
                if ($requested.Elapsed.TotalSeconds -ge 15) { throw 'Route writer did not acknowledge the stop request in 15 seconds.' }
            }
            if ($pm.HasExited -and !$earlyExit) {
                $earlyExit = $true
                throw "PresentMon exited before the game or a verified route stop, code $($pm.ExitCode). Capture is incomplete."
            }
            if ($diskWriter -and [Diagnostics.Stopwatch]::GetTimestamp() -ge $nextDisk) {
                $nextDisk = [Diagnostics.Stopwatch]::GetTimestamp() + $QpcFrequency
                try {
                    $values = @($counters | ForEach-Object { $_.NextValue().ToString('R', $culture) })
                    $diskWriter.WriteLine(([Diagnostics.Stopwatch]::GetTimestamp().ToString($culture)) + ',' + ($values -join ','))
                    $diskWriter.Flush()
                } catch {
                    Log ('Physical disk sampling stopped: ' + $_.Exception.Message)
                    $manifest.PhysicalDiskAvailable = $false
                    $diskWriter.Dispose(); $diskWriter = $null
                }
            }
        }
    } finally {
        if ($diskWriter) { $diskWriter.Dispose() }
        foreach ($c in $counters) { $c.Dispose() }
        $counters = @()
    }
    $manifest.CaptureStoppedQpc = [Diagnostics.Stopwatch]::GetTimestamp()
    if ($routeStop) {
        $manifest.Status = 'finalizing'
        Save-Manifest
        if (!$stop.Set()) { throw 'Could not stop the session controller.' }
        Log 'Writer stopped. Waiting for the route PresentMon stream to close.'
    } else {
        $manifest.GameExitedObservedQpc = $manifest.CaptureStoppedQpc
        $manifest.GameExitedObservedUtc = [DateTime]::UtcNow.ToString('o')
        Log 'Game exited. Waiting for PresentMon to finish naturally.'
    }
    if (!$pm.WaitForExit(35000)) { throw 'Capture controller did not finish in 35 seconds. Output is preserved for recovery.' }
    $manifest.PresentMonExitCode = $pm.ExitCode
    if ($pm.ExitCode -eq 7) { throw 'PresentMon did not stop in 30 seconds. The pending CSV is retained.' }
    $controllerLog = Join-Path $SessionDirectory 'controller.log'
    if (Test-Path -LiteralPath $controllerLog) {
        $pidLine = Get-Content -LiteralPath $controllerLog | Where-Object { $_ -match '^PresentMonPid=([0-9]+)$' } | Select-Object -First 1
        if ($pidLine -match '^PresentMonPid=([0-9]+)$') { $manifest.PresentMonPid = [int]$Matches[1] }
    }
    # The host may have terminated without invoking the VISE shutdown callback.
    # Never claim a flush without the writer marker.
    if (Test-Path -LiteralPath $diagLog) {
        $end = Get-Content -LiteralPath $diagLog -Tail 1
        if ($end -match '^Writer stopped reason=(.+) writes=(\d+) last_sample=(\d+) .*dropped_samples=(\d+) dropped_events=(\d+) flush_error=(\d+) spool_error=(\d+) ') {
            $manifest.WriterStopReason = $Matches[1]
            $manifest.WriterBatches = [long]$Matches[2]
            $manifest.WriterLastSample = [long]$Matches[3]
            $manifest.WriterDroppedSamples = [long]$Matches[4]
            $manifest.WriterDroppedEvents = [long]$Matches[5]
            $manifest.ViseFlushConfirmed = ($Matches[6] -eq '0' -and $Matches[7] -eq '0')
        }
    }
    $routePath = Join-Path $SessionDirectory 'route-end.json'
    if (Test-Path -LiteralPath $routePath) {
        try {
            $route = Get-Content -LiteralPath $routePath -Raw | ConvertFrom-Json
            if ($route.GamePid -ne $GamePid -or $route.ProcessCreationFileTime -ne $ProcessCreationFileTime -or
                $route.QpcFrequency -ne $QpcFrequency -or $route.EndRequestQpc -lt $manifest.ControllerStartedQpc -or
                $route.EndRequestQpc -gt $manifest.CaptureStoppedQpc) { throw 'Wrong route marker identity or QPC.' }
            $manifest.RouteEndRequestQpc = $route.EndRequestQpc
        } catch { $manifest.InvalidRouteMarker = $true; Log ('Route marker invalid: ' + $_.Exception.Message) }
    }
    # The host can terminate without calling the plugin shutdown callback. Once
    # it has exited, flush the bytes actually written and audit their sequence.
    # This cannot recover samples that were still in the host's queue.
    $manifest.WrittenTelemetryFlushed = $false
    $manifest.WrittenTelemetrySequenceVerified = $false
    try {
        foreach ($path in @($telemetry, $diagLog)) {
            $stream = [IO.File]::Open($path, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::Read)
            try { $stream.Flush($true) } finally { $stream.Dispose() }
        }
        $manifest.WrittenTelemetryFlushed = $true
        $rows = @(Import-Csv -LiteralPath $telemetry)
        $writes = @(Get-Content -LiteralPath $diagLog | Where-Object { $_ -match '^write_sequence=(\d+) last_sample=(\d+)' })
        $valid = $rows.Count -gt 0 -and $writes.Count -gt 0
        for ($i = 0; $valid -and $i -lt $rows.Count; $i++) {
            if ([long]$rows[$i].sample_sequence -ne ($i + 1)) { $valid = $false }
        }
        for ($i = 0; $valid -and $i -lt $writes.Count; $i++) {
            if ($writes[$i] -notmatch '^write_sequence=(\d+) last_sample=(\d+)' -or [long]$Matches[1] -ne ($i + 1)) { $valid = $false }
        }
        if ($valid -and $writes[-1] -match '^write_sequence=(\d+) last_sample=(\d+)') {
            $manifest.LastVerifiedSample = [long]$Matches[2]
            $valid = $manifest.LastVerifiedSample -eq $rows.Count
        }
        $manifest.LiveWrittenRows = $rows.Count
        if ($manifest.WriterBatches -and $manifest.WriterBatches -ne $writes.Count) { $valid = $false }
        $manifest.WrittenTelemetrySequenceVerified = $valid
        Log "Post-exit written telemetry flushed; sequence verified: $valid."
    } catch {
        Log ('Post-exit telemetry verification failed: ' + $_.Exception.Message)
    }
    $analysisTelemetry = $telemetry
    $manifest.StagingRecoveryVerified = $false
    $manifest.CpuStopConfirmed = $false
    $stage = Join-Path $SessionDirectory 'telemetry-staging.bin'
    if (Test-Path -LiteralPath $stage) {
        try {
            $recovery = @(& $controller --recover $SessionDirectory $GamePid $QpcFrequency)
            $recoveryExit = $LASTEXITCODE
            $recovery | Set-Content -LiteralPath (Join-Path $SessionDirectory 'telemetry-recovery.log') -Encoding UTF8
            $manifest.RecoveryExitCode = $recoveryExit
            $final = Join-Path $SessionDirectory 'vise-telemetry-final.csv'
            if (($recoveryExit -eq 0 -or $recoveryExit -eq 6) -and (Test-Path -LiteralPath $final)) {
                $analysisTelemetry = $final
                $manifest.ViseCsv = $final
                $manifest.LiveViseCsv = $telemetry
                $manifest.StagingRecoveryVerified = $recoveryExit -eq 0
                $manifest.CpuStopConfirmed = [bool]($recovery -contains 'CpuStopped=1')
                foreach ($line in $recovery) {
                    if ($line -match '^StagedSamples=(\d+)$') { $manifest.StagedSamples = [long]$Matches[1] }
                    if ($line -match '^RecoveredSamples=(\d+)$') { $manifest.RecoveredSamples = [long]$Matches[1] }
                }
            } else { Log "Telemetry recovery failed, exit $recoveryExit." }
        } catch { Log ('Telemetry recovery failed: ' + $_.Exception.Message) }
    }
    $pmErrors = Join-Path $SessionDirectory 'presentmon-stderr.log'
    if (Test-Path -LiteralPath $pmErrors) {
        $manifest.PresentMonLostEvents = [long]0
        foreach ($line in (Get-Content -LiteralPath $pmErrors)) {
            if ($line -match '(\d+) ETW events were lost') {
                $manifest.PresentMonLostEvents += [long]$Matches[1]
            }
        }
    }
    $pendingCsv = "$pmCsv.pending"
    # Keep failed output for diagnosis. A successful child exit can still
    # leave an empty stream when the trace delivers no usable target presents.
    if (Test-Path -LiteralPath $pendingCsv -PathType Leaf) {
        # A BOM-only stream is also empty. Preserve it as pending.
        if ((Get-Item -LiteralPath $pendingCsv).Length -gt 3) {
            [IO.File]::Move($pendingCsv, $pmCsv)
        }
    }
    if (!(Test-Path -LiteralPath $pmCsv -PathType Leaf) -or
        (Get-Item -LiteralPath $pmCsv).Length -eq 0) {
        throw "PresentMon produced no frame data (exit $($manifest.PresentMonExitCode), ETW events lost $($manifest.PresentMonLostEvents)). See controller.log and presentmon-stderr.log."
    }
    $manifest.Status = 'checking-analysis'
    Save-Manifest
    & (Join-Path $root 'Analyze-Session.ps1') -SessionDirectory $SessionDirectory -GamePid $GamePid -QpcFrequency $QpcFrequency -TelemetryFile $analysisTelemetry
    if (!(Test-Path -LiteralPath (Join-Path $SessionDirectory 'analysis-report.md'))) { throw 'Analysis report missing.' }
    $manifest.PresentMonDataVerified = $true
    if ($manifest.PresentMonLostEvents -gt 0) {
        Log "PresentMon reported $($manifest.PresentMonLostEvents) lost ETW events. Timing results are partial."
    }
    # Capture validation ends with the primary analysis. The detailed freeze
    # report only reads saved session data, and has its own completion state.
    $manifest.Status = Get-StgCaptureStatus $manifest $earlyExit
    $manifest.AnalysisCompletedUtc = [DateTime]::UtcNow.ToString('o')
    $manifest.FinalDiagnosticsStatus = 'pending'
    Save-Manifest
    try {
        Log ('Capture validation complete. Status: ' + $manifest.Status)
        & (Join-Path $root 'Analyze-FinalDiagnostics.ps1') -SessionDirectory $SessionDirectory -GamePid $GamePid -QpcFrequency $QpcFrequency -TelemetryFile $analysisTelemetry
        if (!(Test-Path -LiteralPath (Join-Path $SessionDirectory 'final-investigation.md') -PathType Leaf)) {
            throw 'Detailed investigation report missing.'
        }
        $manifest.FinalDiagnosticsReport = 'final-investigation.md'
        $manifest.FinalDiagnosticsStatus = 'complete'
    } catch {
        $manifest.FinalDiagnosticsError = $_.Exception.Message
        $manifest.FinalDiagnosticsStatus = 'failed'
    }
    $manifest.FinalDiagnosticsCompletedUtc = [DateTime]::UtcNow.ToString('o')
    try {
        Save-Manifest
        Log ('Detailed investigation status: ' + $manifest.FinalDiagnosticsStatus)
    } catch {
        # The primary manifest was already committed. Keep that saved result
        # if a later log or optional status write fails.
        try { Log ('Could not publish detailed investigation status: ' + $_.Exception.Message) } catch {}
    }
} catch {
    $manifest.Status = 'failed-or-incomplete'
    if ($pm -and !$pm.HasExited -and $stop) {
        try {
            [void]$stop.Set()
            [void]$pm.WaitForExit(35000)
        } catch { Log ('Controller shutdown failed: ' + $_.Exception.Message) }
    }
    $manifest.Error = $_.Exception.Message
    try { Save-Manifest; Log ('ERROR: ' + $_.Exception.Message) } catch {}
    $report = Join-Path $SessionDirectory 'analysis-report.md'
    if (!(Test-Path -LiteralPath $report)) {
        try { '# Capture incomplete', '', ('Analysis could not complete. See capture-helper.log and session-manifest.json. ' + $manifest.Error) |
            Set-Content -LiteralPath $report -Encoding UTF8 } catch {}
    }
    exit 1
} finally {
    foreach ($c in $counters) { $c.Dispose() }
    if ($pm) { $pm.Dispose() }
    if ($stop) { $stop.Dispose() }
    if ($game) { $game.Dispose() }
}
