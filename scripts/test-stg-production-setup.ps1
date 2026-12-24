param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$FixtureRoot,
    [string]$Previous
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
Run-Setup $app $core -CoreOnly
Verify-Payload $core -CoreOnly
if (Test-Path -LiteralPath (Join-Path $fresh 'plugins\Vise_Performance_Diagnostics.asi')) { throw 'Recording was activated during setup' }
[IO.File]::WriteAllText((Join-Path $core 'stg-launcher.exe'),'needs repair')
Run-Setup $app $core -CoreOnly
Verify-Payload $core -CoreOnly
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
