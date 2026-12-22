# Run against a temporary one-file package. Never install prerequisites during tests.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference='Stop'
$root=[IO.Directory]::CreateDirectory((Join-Path $Out ([guid]::NewGuid().ToString()))).FullName
$app=[IO.Directory]::CreateDirectory("$root\app").FullName
$dest="$root\StG demo"
Set-Content "$app\demo.txt" 'fixture'
Set-Content "$app\Uninstall.exe" 'dummy'
Set-Content "$root\payload.txt" ((Get-FileHash "$app\demo.txt").Hash+' demo.txt') -Encoding ascii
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
Invoke-Fixture install
$lease=[IO.File]::OpenRead("$dest\.vodka-install.lock")
try {
 Invoke-Fixture install 1
 Invoke-Fixture remove 1
 if(!(Test-Path "$dest\demo.txt")){throw 'Active installation changed'}
} finally { $lease.Dispose() }
Set-Content "$dest\my-save.txt" 'keep'
Set-Content "$dest\my-mod.asi" 'keep'
Set-Content "$app\demo.txt" 'broken'
Invoke-Fixture install 1
Set-Content "$app\demo.txt" 'fixture'
$lock=[IO.File]::OpenRead("$dest\demo.txt")
try {Invoke-Fixture install 1} finally {$lock.Dispose()}
Set-Content "$dest\demo.txt" 'broken'
Invoke-Fixture install
if((Get-Content "$dest\demo.txt") -ne 'fixture'){throw 'repair'}
[IO.Directory]::CreateDirectory("$dest\.stg-repair")|Out-Null
Move-Item -LiteralPath "$dest\demo.txt" -Destination "$dest\.stg-repair\1"
Set-Content "$dest\demo.txt" 'interrupted'
Invoke-Fixture remove 1
if(!(Test-Path "$dest\.stg-repair\1")){throw 'Missing identity must not consume the journal'}
$sha=[Security.Cryptography.SHA256]::Create()
try {
    $id=[BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes("Uninstall.exe`ndemo.txt")))
    [IO.File]::WriteAllText("$dest\.stg-repair\payload-id",$id)
} finally { $sha.Dispose() }
Invoke-Fixture remove
if((Test-Path "$dest\demo.txt") -or (Test-Path "$dest\.stg-repair") -or (Get-Content "$dest\my-save.txt") -ne 'keep' -or (Get-Content "$dest\my-mod.asi") -ne 'keep'){throw 'Recovery or preservation failed'}
Invoke-Fixture install 1
"Passed setup fixture $root"
