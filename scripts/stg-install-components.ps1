# Sourced by build-stg-setup.ps1. Optional groups use data-only assembly resources.
function Add-SetupComponentFile([string]$Group, [string]$Destination, [string]$Source) {
    $sourceItem = Get-Item -LiteralPath $Source
    if ($sourceItem.PSIsContainer -or ($sourceItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular setup input for $Destination"
    }
    $files[$Destination] = $sourceItem.FullName
    $groups[$Destination] = $Group
}

function Add-ViseSetupMember($Entry,[string]$Group,[string]$Destination) {
    if (!$Entry -or $Entry.Length -le 0 -or $Entry.Length -gt 32MB) { throw "Invalid VISE member $Destination" }
    if ($files.Contains($Destination)) { throw "Duplicate setup destination $Destination" }
    $stage = Join-Path $Out "component-sources\$Destination"
    [IO.Directory]::CreateDirectory((Split-Path -LiteralPath $stage)) | Out-Null
    $memberStream = $Entry.Open()
    try {
        $output = [IO.File]::Create($stage)
        try { $memberStream.CopyTo($output) } finally { $output.Dispose() }
    } finally { $memberStream.Dispose() }
    Add-SetupComponentFile $Group $Destination $stage
}

if ($ViseArchive) {
    $viseSha = '41347F3544E188437C1A8F82CA8F8CFAA033301BB4F0F22086AE75AD530D2468'
    if ((Get-FileHash -LiteralPath $ViseArchive).Hash -ne $viseSha) {
        throw 'VISE must be the reviewed official 0.9.10 Windows runner package.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $stem = 'VISE-Runner-Bundle-0.9.10-windows-x64'
    $bundle = [IO.Compression.ZipFile]::OpenRead((Get-Item -LiteralPath $ViseArchive).FullName)
    $memberGroups = [ordered]@{
        'vise_core.dll' = 'vise'
        'xinput1_4.dll' = 'vise'
        'ViceHook.dll' = 'vise'
        'vise-bundle.json' = 'vise'
        'profiles/1.0.2.1.json' = 'vise'
        'profiles/natives.1.0.2.1.json' = 'vise'
        'licenses/VISE.txt' = 'vise'
        'licenses/vicehook.txt' = 'vise'
        'plugins/vise-mnk.asi' = 'mnk'
        'plugins/vise-vfs.asi' = 'vfs'
        'plugins/vise-luau.asi' = 'luau'
        'licenses/Luau.txt' = 'luau'
    }
    try {
        $owned = [ordered]@{}
        foreach ($member in $memberGroups.Keys) {
            $name = $member.Replace('/', '\')
            Add-ViseSetupMember ($bundle.GetEntry("$stem/$member")) $memberGroups[$member] $name
            if ($member -notlike 'licenses/*') {
                $owned[$member] = (Get-FileHash -LiteralPath $files[$name]).Hash
            }
        }
        $receiptPath = Join-Path $Out 'vise-ownership.json'
        # Match the published dev.14.1 receipt byte for byte for this package.
        $receipt = [ordered]@{ files = $owned; version = '0.9.10'; schema = 1 }
        [IO.File]::WriteAllText($receiptPath, ($receipt | ConvertTo-Json -Depth 4))
        Add-SetupComponentFile vise '.stg-vise-managed.json' $receiptPath

        # The publisher installs this optional Kerosene build under plugins
        # and uses VISE's root compatibility library instead of a second hook.
        $optional = $bundle.GetEntry("$stem/optional/kerosene.zip")
        if (!$optional -or $optional.Length -le 0 -or $optional.Length -gt 16MB) {
            throw 'The verified VISE package is missing its bundled Kerosene.'
        }
        $payload = [IO.MemoryStream]::new()
        $memberStream = $optional.Open()
        try {
            $memberStream.CopyTo($payload)
            $payload.Position = 0
            $kerosene = [IO.Compression.ZipArchive]::new($payload)
            try {
                foreach ($entry in $kerosene.Entries) {
                    $name = $entry.FullName
                    if ($name -eq 'licenses/Kerosene-LICENSE.txt') {
                        Add-ViseSetupMember $entry kerosene 'plugins\Kerosene\licenses\Kerosene-LICENSE.txt'
                    } elseif ($name -eq 'mods/Kerosene.asi') {
                        Add-ViseSetupMember $entry kerosene 'plugins\Kerosene.asi'
                    } elseif ($name -match '^mods/Kerosene/([A-Za-z0-9_./ -]+\.(ini|txt|png|json|md|ttf|otf|wav|webp|jpg|dds|cfg|xml))$') {
                        $relative = $Matches[1]
                        if ($relative -match '(^|/)(\.{1,2}|\.data|updater)(/|$)|//|[. ]/') {
                            throw "Unsafe Kerosene path $name"
                        }
                        Add-ViseSetupMember $entry kerosene ('plugins\Kerosene\' + $relative.Replace('/', '\'))
                    } elseif ($entry.Length -gt 0) {
                        throw "Unreviewed member in the pinned Kerosene archive: $name"
                    }
                }
            } finally { $kerosene.Dispose() }
        } finally { $memberStream.Dispose(); $payload.Dispose() }
        if (!$files.Contains('plugins\Kerosene.asi')) { throw 'Expected Kerosene ASI in the verified VISE package' }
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
    $recorder = if ($RecorderDirectory) { (Resolve-Path -LiteralPath $RecorderDirectory).ProviderPath } else {
        Join-Path ([IO.Path]::GetDirectoryName($Build)) 'portable-recorder-stg-names\package\diagnostics'
    }
    $recorderFiles = 'Start-SessionCapture.ps1','Finish-Route.ps1','Session-Status.ps1','Analyze-Session.ps1',
        'Analyze-FinalDiagnostics.ps1','SessionAnalysis.cs','Mark-Route.ps1','ViseCaptureController.exe','Vise_Performance_Diagnostics.asi'
    foreach ($name in $recorderFiles) {
        Add-SetupComponentFile recording "diagnostics\$name" (Join-Path $recorder $name)
    }
    Add-SetupComponentFile recording 'plugins\Vise_Performance_Diagnostics.asi.stg-off' (Join-Path $recorder 'Vise_Performance_Diagnostics.asi')
}

if ($Rpc -or $RpcSha256) {
    if (!$ViseArchive -or !$Rpc -or !$RpcSha256 -or (Get-FileHash -LiteralPath $Rpc).Hash -ine $RpcSha256) {
        throw 'StG Discord Rich Presence requires VISE and an explicitly pinned StG ASI.'
    }
    Add-SetupComponentFile rpc 'plugins\Vise_RPC_V2.asi' $Rpc
}
