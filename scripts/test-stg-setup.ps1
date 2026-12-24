# Run against a temporary one-file package. Never install prerequisites during tests.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference='Stop'
$root=[IO.Directory]::CreateDirectory((Join-Path $Out ([guid]::NewGuid().ToString()))).FullName
$app=[IO.Directory]::CreateDirectory("$root\app").FullName
$dest="$root\StG demo"
Set-Content "$app\demo.txt" 'fixture'
Set-Content "$app\Uninstall.exe" 'dummy'
Set-Content "$app\stg-portable.txt" 'StG Engine' -Encoding ascii
$entries=@('demo.txt','stg-portable.txt') | ForEach-Object { (Get-FileHash "$app\$_").Hash+' '+$_ }
Set-Content "$root\payload.txt" $entries -Encoding ascii
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:exe /platform:x64 "/resource:$root\payload.txt,payload" "/out:$root\StGSetup.exe" "$PSScriptRoot\StGSetup.cs"
if($LASTEXITCODE){throw 'helper'}
function Invoke-Fixture([string]$Mode,[int]$Expected=0) {
    # Windows PowerShell projects expected child stderr into the error stream.
    $ErrorActionPreference = 'Continue'
    $msg=& "$root\StGSetup.exe" $Mode $dest 2>&1
    $ErrorActionPreference = 'Stop'
    if($LASTEXITCODE -ne $Expected){throw "$Mode $msg"}
    if($Mode -eq 'check' -and "$msg" -notmatch 'True, WebView2: True'){throw "Dependencies absent, no installation permitted"}
}
Invoke-Fixture check
Invoke-Fixture portable
if (Test-Path -LiteralPath "$dest\.vodka-install.lock") { throw 'Fresh setup created a legacy lock' }
$lease=[IO.File]::OpenRead("$dest\.stg-install.lock")
try {
 Invoke-Fixture portable 1
 Invoke-Fixture remove 1
 if(!(Test-Path "$dest\demo.txt")){throw 'Active installation changed'}
} finally { $lease.Dispose() }
Set-Content "$dest\my-save.txt" 'keep'
Set-Content "$dest\my-mod.asi" 'keep'
Set-Content "$app\demo.txt" 'broken'
Invoke-Fixture portable 1
Set-Content "$app\demo.txt" 'fixture'
$lock=[IO.File]::OpenRead("$dest\demo.txt")
try {Invoke-Fixture portable 1} finally {$lock.Dispose()}
Set-Content "$dest\demo.txt" 'broken'
Invoke-Fixture portable
if((Get-Content "$dest\demo.txt") -ne 'fixture'){throw 'repair'}
[IO.Directory]::CreateDirectory("$dest\.stg-repair")|Out-Null
Move-Item -LiteralPath "$dest\demo.txt" -Destination "$dest\.stg-repair\1"
Set-Content "$dest\demo.txt" 'interrupted'
Invoke-Fixture remove 1
if(!(Test-Path "$dest\.stg-repair\1")){throw 'Missing identity must not consume the journal'}
$sha=[Security.Cryptography.SHA256]::Create()
try {
    $digest=(Get-FileHash "$app\demo.txt").Hash
    $markerDigest=(Get-FileHash "$app\stg-portable.txt").Hash
    $identity= @('StG Engine 0.1.0-dev.14.1',('Uninstall.exe'+[char]9),('demo.txt'+[char]9+$digest),('stg-portable.txt'+[char]9+$markerDigest),('vodka-portable.txt'+[char]9)) -join [char]10
    $id=[BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($identity)))
    [IO.File]::WriteAllText("$dest\.stg-repair\payload-id",$id)
} finally { $sha.Dispose() }
Invoke-Fixture remove
if((Test-Path "$dest\demo.txt") -or (Test-Path "$dest\.stg-repair") -or (Get-Content "$dest\my-save.txt") -ne 'keep' -or (Get-Content "$dest\my-mod.asi") -ne 'keep'){throw 'Recovery or preservation failed'}
Invoke-Fixture portable 1
$dest="$root\Legacy StG"
[IO.Directory]::CreateDirectory($dest) | Out-Null
[IO.File]::WriteAllText("$dest\.stg-owner",'StG Engine 0.1.0-dev.13')
Set-Content "$dest\vodka-portable.txt" 'StG Engine' -Encoding ascii
Set-Content "$dest\my-save.txt" 'keep'
$legacy=[IO.File]::Open("$dest\.vodka-install.lock",[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
try {
 Invoke-Fixture portable 1
 if (!(Test-Path -LiteralPath "$dest\vodka-portable.txt") -or (Test-Path -LiteralPath "$dest\.stg-install.lock")) {throw 'Legacy lock did not block migration'}
} finally { $legacy.Dispose() }
Invoke-Fixture portable
if ((Test-Path -LiteralPath "$dest\vodka-portable.txt") -or !(Test-Path -LiteralPath "$dest\stg-portable.txt") -or
    !(Test-Path -LiteralPath "$dest\.vodka-install.lock") -or !(Test-Path -LiteralPath "$dest\.stg-install.lock") -or
    (Get-Content "$dest\my-save.txt") -ne 'keep') {throw 'Legacy migration failed to preserve data or lease compatibility'}
Invoke-Fixture portable
"Passed setup fixtures $root"
