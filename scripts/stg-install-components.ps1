# Sourced by build-stg-setup.ps1. Optional groups use data-only assembly resources.
function Add-SetupComponentFile([string]$Group, [string]$Destination, [string]$Source) {
    $sourceItem = Get-Item -LiteralPath $Source
    if ($sourceItem.PSIsContainer -or ($sourceItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular setup input for $Destination"
    }
    $files[$Destination] = $sourceItem.FullName
    $groups[$Destination] = $Group
}

if ($ViseArchive) {
    $viseSha = '22A939CAAE53E8982E54E299B98D354DC501DD2632234C28A84C3F2228F204E8'
    if ((Get-FileHash -LiteralPath $ViseArchive).Hash -ne $viseSha) {
        throw 'VISE must be the reviewed official 0.9.7 Windows runner package.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $bundle = [IO.Compression.ZipFile]::OpenRead((Get-Item -LiteralPath $ViseArchive).FullName)
    $memberGroups = [ordered]@{
        'vise_core.dll' = 'vise'
        'xinput1_4.dll' = 'vise'
        'ViceHook.dll' = 'vise'
        'vise-bundle.json' = 'vise'
        'licenses/VISE.txt' = 'vise'
        'licenses/vicehook.txt' = 'vise'
        'plugins/vise-mnk.asi' = 'mnk'
        'plugins/vise-vfs.asi' = 'vfs'
    }
    try {
        foreach ($member in $memberGroups.Keys) {
            $entry = $bundle.GetEntry("VISE-Runner-Bundle-0.9.7-windows-x64/$member")
            if (!$entry -or $entry.Length -le 0 -or $entry.Length -gt 32MB) { throw "Invalid VISE member $member" }
            $name = $member.Replace('/', '\')
            $stage = Join-Path $Out "component-sources\$name"
            [IO.Directory]::CreateDirectory((Split-Path -LiteralPath $stage)) | Out-Null
            $inputStream = $entry.Open()
            try {
                $outputStream = [IO.File]::Create($stage)
                try { $inputStream.CopyTo($outputStream) } finally { $outputStream.Dispose() }
            } finally { $inputStream.Dispose() }
            Add-SetupComponentFile $memberGroups[$member] $name $stage
        }
    } finally { $bundle.Dispose() }
}

if ($PresentMon -or $PresentMonNotice) {
    if (!$PresentMon -or !$PresentMonNotice -or !$ViseArchive) {
        throw 'Performance Recording requires the reviewed VISE package, PresentMon executable and its license notice.'
    }
    $presentMonSha = '9BEC3083069F58F911E6A512F4806DB51A27BD096103087BC1D05EF54C80A191'
    if ((Get-FileHash -LiteralPath $PresentMon).Hash -ne $presentMonSha) {
        throw 'Expected the reviewed standalone PresentMon 2.5.1 x64 executable.'
    }
    Add-SetupComponentFile recording 'diagnostics\tools\PresentMon-2.5.1-x64.exe' $PresentMon
    $noticeSha = '4C949341B1893C8C6AD82F7FB4EEDF622CD1FD9C22A9AF8F19B2DAC19D1947B6'
    if ((Get-FileHash -LiteralPath $PresentMonNotice).Hash -ne $noticeSha) {
        throw 'Expected the original PresentMon v2.5.1 license text.'
    }
    Add-SetupComponentFile recording 'licenses\PresentMon.txt' $PresentMonNotice
    $recorder = Join-Path ([IO.Path]::GetDirectoryName($Build)) 'portable-recorder-stg-names\package\diagnostics'
    $recorderFiles = 'Start-SessionCapture.ps1','Finish-Route.ps1','Session-Status.ps1','Analyze-Session.ps1',
        'Analyze-FinalDiagnostics.ps1','SessionAnalysis.cs','Mark-Route.ps1','ViseCaptureController.exe','Vise_Performance_Diagnostics.asi'
    foreach ($name in $recorderFiles) {
        Add-SetupComponentFile recording "diagnostics\$name" (Join-Path $recorder $name)
    }
}

if ($Rpc -or $RpcSha256) {
    if (!$ViseArchive -or !$Rpc -or !$RpcSha256 -or (Get-FileHash -LiteralPath $Rpc).Hash -ine $RpcSha256) {
        throw 'StG Discord Rich Presence requires VISE and an explicitly pinned StG ASI.'
    }
    Add-SetupComponentFile rpc 'plugins\Vise_RPC_V2.asi' $Rpc
}
