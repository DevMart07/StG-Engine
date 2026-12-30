param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$FixtureRoot,
    [string]$Previous,
    [string]$PreviousRecommended
)
$ErrorActionPreference='Stop'
$root=[IO.Directory]::CreateDirectory((Join-Path $FixtureRoot ('install-'+[guid]::NewGuid().ToString('N')))).FullName
$app=Join-Path $Package 'StG Engine Setup.exe'
$payload=@(Get-Content -LiteralPath (Join-Path $Package 'payload.txt'))
$components=@{}
Get-Content -LiteralPath (Join-Path $Package 'components.txt') | ForEach-Object {
    $parts=$_ -split ' ',2
    $components[$parts[1]]=$parts[0]
}
function Run-Setup([string]$Exe,[string]$Destination,[switch]$CoreOnly,[switch]$Fails) {
    $arguments='/S /PORTABLE '+$(if($CoreOnly){'/COREONLY '})+"/D=$Destination"
    $process=Start-Process -FilePath $Exe -ArgumentList $arguments -WindowStyle Hidden -PassThru
    try {
        if (!$process.WaitForExit(90000)) { throw "Setup did not exit: $Destination" }
        if (($process.ExitCode -ne 0) -ne [bool]$Fails) { throw "Unexpected setup exit $($process.ExitCode): $Destination" }
    } finally { $process.Dispose() }
}
function Verify-Payload([string]$Destination,[switch]$CoreOnly) {
    foreach ($row in $payload) {
        $leaf=$row.Substring(65)
        $file=Join-Path $Destination $leaf
        if ($CoreOnly -and $components.ContainsKey($leaf)) {
            if (Test-Path -LiteralPath $file) { throw "Core-only install copied optional file $leaf" }
            continue
        }
        if ((Get-FileHash -LiteralPath $file).Hash -ne $row.Substring(0,64)) { throw "Payload mismatch: $leaf" }
    }
    if (Test-Path -LiteralPath (Join-Path $Destination 'vodka-portable.txt')) { throw 'Legacy marker survived setup' }
}
$game=[IO.Directory]::CreateDirectory((Join-Path $root 'Game files')).FullName
$sentinel=Join-Path $game 'untouched.txt'
[IO.File]::WriteAllText($sentinel,'game fixture')
$hash=(Get-FileHash -LiteralPath $sentinel).Hash
$fresh=Join-Path $root 'Recommended StG'
$core=Join-Path $root 'Custom core only'
Run-Setup $app $fresh
Verify-Payload $fresh
& "$PSScriptRoot\test-stg-launcher-ui.ps1" -Destination $fresh
Run-Setup $app $core -CoreOnly
Verify-Payload $core -CoreOnly
if (Test-Path -LiteralPath (Join-Path $fresh 'plugins\Vise_Performance_Diagnostics.asi')) { throw 'Recording was activated during setup' }
[IO.File]::WriteAllText((Join-Path $core 'stg-launcher.exe'),'needs repair')
Run-Setup $app $core -CoreOnly
Verify-Payload $core -CoreOnly
& "$PSScriptRoot\test-stg-launcher-ui.ps1" -Destination $core
if ($components.Values -contains 'recording') {
    foreach ($leaf in 'plugins\Vise_Performance_Diagnostics.asi.stg-off','diagnostics\tools\PresentMon-2.5.1-x64.exe') {
        if (!(Test-Path -LiteralPath (Join-Path $fresh $leaf))) {throw "Missing recording dependency $leaf"}
    }
}
if ($components.Values -contains 'kerosene') {
    if (!(Test-Path -LiteralPath (Join-Path $fresh 'plugins\Kerosene.asi')) -or
        !(Test-Path -LiteralPath (Join-Path $fresh 'ViceHook.dll')) -or
        (Test-Path -LiteralPath (Join-Path $fresh 'mods\ViceHook.dll'))) {
        throw 'Recommended installed an incomplete or duplicated Kerosene hook arrangement'
    }
}
if ($PreviousRecommended) {
    $previousFull=Join-Path $root 'Upgrade Recommended'
    Run-Setup $PreviousRecommended $previousFull
    $sentinelPath=Join-Path $previousFull 'vise.ini'
    [IO.File]::WriteAllText($sentinelPath,"[vise]"+[Environment]::NewLine+"log_level = info")
    $sentinelPin=(Get-FileHash -LiteralPath $sentinelPath).Hash
    $receipt=Join-Path $previousFull '.stg-vise-managed.json'
    $originalReceipt=[IO.File]::ReadAllBytes($receipt)
    [IO.File]::AppendAllText($receipt,[Environment]::NewLine)
    $alteredReceipt=(Get-FileHash -LiteralPath $receipt).Hash
    $priorLauncher=(Get-FileHash -LiteralPath (Join-Path $previousFull 'stg-launcher.exe')).Hash
    Run-Setup $app $previousFull -Fails
    if ((Get-FileHash -LiteralPath $receipt).Hash -ne $alteredReceipt -or
        (Get-FileHash -LiteralPath (Join-Path $previousFull 'stg-launcher.exe')).Hash -ne $priorLauncher) {
        throw 'Rejected upgrade did not retain the old launcher and receipt'
    }
    [IO.File]::WriteAllBytes($receipt,$originalReceipt)
    Run-Setup $app $previousFull
    Verify-Payload $previousFull
    & "$PSScriptRoot\test-stg-launcher-ui.ps1" -Destination $previousFull
    if ((Get-FileHash -LiteralPath $sentinelPath).Hash -ne $sentinelPin){throw 'Recommended upgrade changed VISE settings'}
}
if ($Previous) {
    $upgrade=Join-Path $root 'Upgrade StG'
    Run-Setup $Previous $upgrade
    $preferences=Join-Path $upgrade 'launcher-config.json'
    [IO.File]::WriteAllText($preferences,'{"fixture":true}')
    $original=(Get-FileHash -LiteralPath $preferences).Hash
    $lease=[IO.File]::Open((Join-Path $upgrade '.vodka-install.lock'),'OpenOrCreate','ReadWrite','None')
    try { Run-Setup $app $upgrade -CoreOnly -Fails } finally { $lease.Dispose() }
    Run-Setup $app $upgrade -CoreOnly
    if ((Get-FileHash -LiteralPath $preferences).Hash -ne $original) { throw 'Upgrade changed preferences' }
    foreach ($leaf in 'stg-portable.txt','.stg-install.lock','.vodka-install.lock') {
        if (!(Test-Path -LiteralPath (Join-Path $upgrade $leaf))) {throw "Upgrade lost $leaf"}
    }
    if (Test-Path -LiteralPath (Join-Path $upgrade 'vodka-portable.txt')) {throw 'Legacy marker survived upgrade'}
}
if ((Get-FileHash -LiteralPath $sentinel).Hash -ne $hash) { throw 'Setup modified the sibling game fixture' }
"Passed NSIS Recommended, Custom core-only, pre-existing lock and repair checks at $root"
