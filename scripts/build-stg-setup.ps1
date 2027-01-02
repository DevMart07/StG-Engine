param(
    [Parameter(Mandatory)][string]$Build,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Compiler,
    [Parameter(Mandatory)][ValidatePattern('^(?:[0-9a-f]{12}|phase143-combined)-[0-9]{14}$')][string]$BuildId,
    [string]$ShaderDirectory,
    [string]$VerifiedLauncher,
    [string]$VerifiedEngine,
    [ValidatePattern('^[0-9A-Fa-f]{64}$')][string]$VerifiedEngineSha256,
    [string]$ViseArchive,
    [string]$SdlDirectory,
    [string]$AchievementsArchive,
    [string]$RecorderDirectory,
    [string]$PresentMon,
    [string]$PresentMonNotice,
    [string]$PluginReleaseDirectory,
    [string]$Rpc,
    [ValidatePattern('^[0-9A-Fa-f]{64}$')][string]$RpcSha256
)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$runtime=Join-Path $Build 'x86_64-pc-windows-msvc\release'
$Out=[IO.Directory]::CreateDirectory($Out).FullName
Set-Content "$Out\StG-Source.txt" -Encoding UTF8 -Value @"
StG Engine 0.1.0-rc.6 • release candidate • engine build $BuildId
Based on VODKA 0.8.1 by AMER and upstream contributors, with changes by StG.
Includes selected VODKA 0.9.0 changes by SKUZA and contributors (e71f45ab581e2a6e4562e3dd4413ee72a29add5b), with VODKA 0.9.1 and 0.9.2 changes and replacement shaders by SKUZA and contributors (330ec3044bb28214297d22537148ecd81efd78fd).
GNU GPL version 3 or later. No warranty. See LICENSE and component notices.
Matching source and build instructions: https://github.com/DevMart07/StG-Engine/tree/v0.1.0-rc.6
No game content or graphics drivers included. See optional component notices for bundled dependencies.
Redistribution must comply with the applicable source and component licenses.
"@
$files=[ordered]@{
    'stg-engine.exe'=if ($VerifiedEngine) { $VerifiedEngine } else { "$runtime\vodka.exe" }
    'stg-launcher.exe'=if ($VerifiedLauncher) { $VerifiedLauncher } else { "$Build\launcher\release\larp-launcher.exe" }
    'stg-launcher-icon-rc5.ico'="$root\launcher\src-tauri\icons\icon.ico"
    'LICENSE'="$root\LICENSE"
    'licenses\libdeflate-COPYING.txt'="$root\third-party\libdeflate-1.27\COPYING"
    'licenses\opus-COPYING.txt'="$root\third-party\opus-1.5.2\COPYING"
    'licenses\StG-Source.txt'="$Out\StG-Source.txt"
    'licenses\Archivo-OFL.txt'="$root\crates\larp-overlay\assets\OFL.txt"
    'licenses\D3D12MA-LICENSE.txt'="$root\crates\larp-gpu\d3d12ma\LICENSE.txt"
    'licenses\D3D12MA-NOTICES.txt'="$root\crates\larp-gpu\d3d12ma\NOTICES.txt"
    'licenses\NIS-LICENSE.txt'="$root\crates\larp-gpu\src\nis\LICENSE.txt"
    'licenses\VI-Ultrawide-CREDITS.txt'="$root\crates\larp-ultrawide\CREDITS.txt"
}
if ($VerifiedEngine -or $VerifiedEngineSha256) {
    if (!$VerifiedEngine -or !$VerifiedEngineSha256 -or (Get-FileHash -LiteralPath $VerifiedEngine).Hash -ine $VerifiedEngineSha256) {
        throw 'Reusing an engine requires the exact reviewed SHA-256.'
    }
}
foreach($name in 'stg-engine.exe','stg-launcher.exe'){
    $bytes=[IO.File]::ReadAllBytes($files[$name])
    if([BitConverter]::ToUInt16($bytes,4+[BitConverter]::ToInt32($bytes,60)) -ne 0x8664 -or
       ![Text.Encoding]::ASCII.GetString($bytes).Contains("VODKA-BUILD-ID:$BuildId;")){throw "Wrong build: $name"}
}
$groups = [ordered]@{}
. "$PSScriptRoot\stg-install-components.ps1"
$shader=if($ShaderDirectory){(Get-Item -LiteralPath $ShaderDirectory).FullName}else{"$root\target\shader-replace"}
$retired=Get-Content -Raw "$root\crates\larp-gpu\src\retired_shaders.rs"
$names=[string[]]@(Get-ChildItem -LiteralPath $shader -File | ForEach-Object {
    if($_.Name -cnotmatch '^[0-9a-f]{16}\.(compute|pixel|vertex|mesh)\.(dxil|views|interface|cbvs|srvs|tsrvs|tuavs)$'){throw "Unexpected file $_"}
    if(!$retired.Contains('"'+$_.BaseName+'"')){ $_.Name }
})
$names+='nvidia-od/191ecaed66eea3b1.compute.dxil'
[Array]::Sort($names,[StringComparer]::Ordinal)
$hash=[Security.Cryptography.IncrementalHash]::CreateHash([Security.Cryptography.HashAlgorithmName]::SHA256)
foreach($name in $names){
    $path=[IO.Path]::GetFullPath("$shader\$name")
    $hash.AppendData([Text.Encoding]::UTF8.GetBytes($name+[char]0))
    $hash.AppendData(([byte[]]((Get-FileHash -LiteralPath $path).Hash -split '(..)' | Where-Object { $_ } | ForEach-Object { [Convert]::ToByte($_,16) })))
    $files['shader-replace\'+$name.Replace('/','\')]=$path
}
$pin=[BitConverter]::ToString($hash.GetHashAndReset()).Replace('-','').ToLowerInvariant()
$hash.Dispose()
if(!(Select-String -Quiet -SimpleMatch -Path "$root\launcher\src-tauri\src\pcsetup.rs" -Pattern ('const SHADER_PACK_SHA256: &str = "'+$pin+'";'))){throw "Unexpected replacement shader fingerprint $pin"}
Set-Content "$Out\stg-portable.txt" 'StG Engine' -Encoding ascii
$files['stg-portable.txt']="$Out\stg-portable.txt"
$lines=foreach($name in $files.Keys){
    $path=$files[$name]
    if($path -match '[$"]'){throw 'Unsupported build path'}
    'SetOutPath "$PLUGINSDIR\app\'+[IO.Path]::GetDirectoryName($name)+'"'
    'File "/oname='+[IO.Path]::GetFileName($name)+'" "'+$path+'"'
}
[IO.File]::WriteAllLines("$Out\files.nsh",[string[]]$lines,[Text.UTF8Encoding]::new($true))
$groups.Keys | ForEach-Object { "$($groups[$_]) $_" } | Set-Content "$Out\components.txt" -Encoding ascii
if (!(Test-Path -LiteralPath "$Out\components.txt") -or $groups.Count -eq 0) { [IO.File]::WriteAllText("$Out\components.txt", '') }
$groups.Values | Sort-Object -Unique | ForEach-Object { "!define WITH_$($_.ToUpperInvariant())" } | Set-Content "$Out\component-options.nsh" -Encoding ascii
if ($groups.Count -eq 0) { [IO.File]::WriteAllText("$Out\component-options.nsh", '') }
$files.Keys|ForEach-Object {(Get-FileHash -LiteralPath $files[$_]).Hash+' '+$_}|Set-Content "$Out\payload.txt" -Encoding ascii
$previousVise = @(
    Get-Content -LiteralPath "$PSScriptRoot\stg-setup-previous-vise.sha256"
    Get-Content -LiteralPath "$PSScriptRoot\stg-setup-vise-121.sha256"
)
[IO.File]::WriteAllLines("$Out\previous-vise.sha256", $previousVise, [Text.Encoding]::ASCII)
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:exe /platform:x64 "/resource:$Out\payload.txt,payload" "/resource:$Out\components.txt,components" "/resource:$Out\previous-vise.sha256,previous-vise" "/out:$Out\StGSetup.exe" "$PSScriptRoot\StGSetup.cs"
if($LASTEXITCODE){throw 'Setup helper failed'}
& $Compiler /V2 "/DOUT=$Out" "$PSScriptRoot\stg-setup.nsi"
if($LASTEXITCODE){throw 'Setup compilation failed'}
Get-FileHash "$Out\StG Engine Setup.exe"
