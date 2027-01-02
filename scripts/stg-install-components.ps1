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
    $viseHash = (Get-FileHash -LiteralPath $ViseArchive).Hash
    $viseVersion = switch ($viseHash) {
        'B874DC72A866B4664751E998F58DC87A9CF3FDD95AFE233F6984E1F7F20348AA' { '1.2.1' }
        '06F92C6684E45F3EB51930889DB33A2E8033FBECB0DD18BD5C2AB4086C249CDD' { '1.2.2' }
        default { throw 'Expected an approved official VISE Windows runner package.' }
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $stem = "VISE-Runner-Bundle-$viseVersion-windows-x64"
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
        $receipt = [ordered]@{ files = $owned; version = $viseVersion; schema = 1 }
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

if ($PluginReleaseDirectory) {
    if (!$ViseArchive -or $Rpc -or $RpcSha256 -or $RecorderDirectory -or $PresentMon -or $PresentMonNotice) {
        throw 'Use the two reviewed plugin archives with VISE, without mixing individual runtime files.'
    }
    $reviewed = @(
        @{ Name='STGZ-VISE-Rich-Presence-v0.4.2-windows-x64.zip'; Sha='D4D13F8143216BD8481EB3277E38E336D69F3AF6349C79BED9C4323354958CCC'; Group='rpc' },
        @{ Name='VISE-Performance-v0.3.0-windows-x64.zip'; Sha='AE7FCBEAF158FF2CDFDCBACB0DCD342E500ED6E2A6911075253B5B67EAF80C97'; Group='recording' }
    )
    foreach ($release in $reviewed) {
        $path = Join-Path $PluginReleaseDirectory $release.Name
        if ((Get-FileHash -LiteralPath $path).Hash -ne $release.Sha) { throw "Unverified plugin release: $($release.Name)" }
        $zip = [IO.Compression.ZipFile]::OpenRead($path)
        try {
            foreach ($member in $zip.Entries) {
                if ($member.FullName -notmatch '^(plugins/|diagnostics/|licenses/PresentMon\.txt$)') { continue }
                $destination = $member.FullName.Replace('/','\')
                Add-ViseSetupMember $member $release.Group $destination
            }
        } finally { $zip.Dispose() }
    }
    Add-SetupComponentFile recording 'plugins\Vise_Performance_Diagnostics.asi.stg-off' $files['diagnostics\Vise_Performance_Diagnostics.asi']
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

if ($SdlDirectory) {
    $members = [ordered]@{
        'SDL3.dll' = '66844F10251CC1C10619ED5D8E4E3224F564900EE6D69BA87D63DE782ADDAE40'
        'sdl3-license.txt' = '1C040B8271B37E5076359F8FD54240E371114112924D2DF81EF87C7D6A1DFDFD'
    }
    foreach ($member in $members.Keys) {
        $path = Join-Path $SdlDirectory $member
        if ((Get-FileHash -LiteralPath $path).Hash -ne $members[$member]) {
            throw "SDL 3.4.20 package member differs: $member"
        }
        Add-SetupComponentFile sdl $member $path
    }
}

if ($AchievementsArchive) {
    if ((Get-FileHash -LiteralPath $AchievementsArchive).Hash -ne '9B4B2C937EF1BF7C9746C147A6390E70AEE90B0F613344A60C8C79852FA7A361') {
        throw 'Expected the official SumoNoir Achievements 3.2.1 archive.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead((Get-Item -LiteralPath $AchievementsArchive).FullName)
    try {
        Add-ViseSetupMember ($archive.GetEntry('mods/Achievements.dll')) achievements 'mods\Achievements.dll'
        Add-ViseSetupMember ($archive.GetEntry('LICENSE')) achievements 'licenses\SumoNoir-Achievements-MIT.txt'
        if ((Get-FileHash -LiteralPath $files['mods\Achievements.dll']).Hash -ne '6C5E386FE6D20D7D93411F0E4E4FA3E1E5BE2BE3148BBF46F53E1A508E4DFD83') {
            throw 'The packaged SumoNoir DLL differs from its official standalone asset.'
        }
    } finally { $archive.Dispose() }
}
