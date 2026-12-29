function Get-StgCaptureStatus($Capture, [bool]$EarlyExit) {
    if ($EarlyExit -or $Capture.InvalidRouteMarker -or $Capture.PresentMonExitCode -ne 0 -or $Capture.RecoveryExitCode -ne 0 -or
        !$Capture.PresentMonDataVerified -or $null -eq $Capture.PresentMonLostEvents -or $Capture.PresentMonLostEvents -ne 0 -or !$Capture.StagingRecoveryVerified -or
        !$Capture.CpuStopConfirmed -or !$Capture.WrittenTelemetryFlushed -or
        !$Capture.WrittenTelemetrySequenceVerified -or !$Capture.StagedSamples -or
        $Capture.LiveWrittenRows -ne $Capture.StagedSamples -or
        $Capture.StagedSamples -ne $Capture.RecoveredSamples) { return 'partial' }
    if (!$Capture.ViseFlushConfirmed) { return 'recovered-unconfirmed-shutdown' }
    if ($Capture.WriterLastSample -ne $Capture.LiveWrittenRows -or $Capture.WriterDroppedSamples -ne 0 -or $Capture.WriterDroppedEvents -ne 0) { return 'partial' }
    if ($Capture.WriterStopReason -eq 'route end' -and $Capture.RouteEndRequestQpc) { return 'route-only' }
    if ($Capture.WriterStopReason -ne 'host shutdown' -or $Capture.RouteEndRequestQpc) { return 'partial' }
    return 'captured'
}
