# StG Engine - experimental Native renderer, standalone development entry point.
# Uses a locally supplied VODKA Continued 1.1.3 package. No redistribution.
# Hustler by CoinTosser and contributors, VODKA by skuza and contributors,
# VODKA Continued and LarpCity contributors. GPL-3.0-or-later. See native/
# NOTICE.md, CREDITS.md and THIRD-PARTY-LICENSES.txt in the original package.
[CmdletBinding()]
param(
    [ValidateSet('Plan','Prepare','Play')][string]$Action = 'Plan',
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Game,
    [ValidateSet('1280x720','1664x936','1920x1080','2560x1440','3840x2160')]
    [string]$Resolution = '1920x1080'
)
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne 'Win32NT' -or
    [int](Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber -lt 26100) {
    throw 'StG Native (experimental) requires Windows 11 24H2 or later.'
}
$root = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'StG\NativeExperiment'
$bin = Join-Path (Resolve-Path -LiteralPath $Package).ProviderPath 'native'
$gamePath = (Resolve-Path -LiteralPath $Game).ProviderPath
$files = @{
    'hustler_game.dll' = '39F515041595488457DD5A8D2F8B74698C2546B4A1388F9824100AB7AA60531C'
    'hustler.exe' = 'E765764655646AFC16C5D48CF6CE328AF883089ACBC32CA7EE8186CFFB771DCE'
    'packtool.exe' = 'E803AC3C62BE057C84E5D364621247CA8C7A506DA5B51296F479B1320EF4F191'
    'shadermaker.exe' = '54C60E745D1133E480F88644251F4743F80A13AF9BE3DAAAC056FACF4B02C7E5'
    'vodka-native.exe' = '43F86BC2724B8A178808FD571B821F7C290123BCB4BF6ADC24B7FB18DB878026'
}
foreach ($name in $files.Keys) {
    $file = Get-Item -LiteralPath (Join-Path $bin $name)
    if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint -or
        (Get-FileHash -LiteralPath $file.FullName).Hash -ne $files[$name]) {
        throw "Unverified Native component: $name"
    }
}
foreach ($notice in 'CREDITS.md','NOTICE.md','THIRD-PARTY-LICENSES.txt') {
    if (!(Test-Path -LiteralPath (Join-Path $bin $notice) -PathType Leaf)) {
        throw "Keep the original Native package and its notices together: $notice"
    }
}
foreach ($folder in $root,(Split-Path $root),(Join-Path $root 'data'),(Join-Path $root 'cache')) {
    if ((Test-Path -LiteralPath $folder) -and
        ((Get-Item -LiteralPath $folder).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected redirected Native directory: $folder"
    }
}
foreach ($path in $gamePath,$bin) {
    if (($root + '\').StartsWith($path.TrimEnd('\') + '\',[StringComparison]::OrdinalIgnoreCase)) {
        throw 'Native data must be outside the game and package.'
    }
}
if ($Action -ne 'Plan') {
    if (Get-Process stg-engine,stg-launcher,vodka-continued,vodka-native,larp,ViseCaptureController -ErrorAction SilentlyContinue) {
        throw 'Close all game and launcher processes before using the Native experiment.'
    }
    if ($Action -eq 'Play' -and !(Test-Path -LiteralPath (Join-Path $root 'current') -PathType Leaf)) {
        throw 'Run Prepare in the isolated Native folder first.'
    }
}
$start = [Diagnostics.ProcessStartInfo]::new((Join-Path $bin 'vodka-native.exe'))
$start.UseShellExecute = $false
$start.WorkingDirectory = $bin
foreach ($key in @($start.EnvironmentVariables.Keys)) {
    if ($key -match '^(LARP_|STG_|DARNER_|HUSTLER_|VODKA_)') { $start.EnvironmentVariables.Remove($key) }
}
$start.EnvironmentVariables['VODKA_NATIVE_ROOT'] = $root
$start.EnvironmentVariables['LARP_DATA_DIR'] = Join-Path $root 'data'
$start.EnvironmentVariables['LARP_CONSOLE'] = 'series-s'
$start.EnvironmentVariables['LARP_NO_MODS'] = '1'
$start.Arguments = $Action.ToLowerInvariant() + ' "' + $gamePath + '" --hosted --nvidia --resolution ' + $Resolution
Write-Output 'StG Engine | Experimental Native renderer. Separate saves and cache. Mods, VISE and recording unavailable.'
$process = [Diagnostics.Process]::Start($start)
try {
    $process.WaitForExit()
    if ($process.ExitCode) { throw "Native $Action failed ($($process.ExitCode))." }
} finally { $process.Dispose() }
