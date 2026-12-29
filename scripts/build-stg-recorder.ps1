# Only private StG sources, never user sessions.
param([Parameter(Mandatory)][string]$StG, [string]$Work)
$ErrorActionPreference='Stop'
$source="$StG\diagnostics-dev3"
if (!$Work) { $Work="$StG\build\portable-recorder-stg-names" }
$overrides=Join-Path $PSScriptRoot 'stg-recorder'
$out="$work\package\diagnostics"
$cmake=((Select-String '^CMAKE_COMMAND:INTERNAL=' "$source\native\build-stg\CMakeCache.txt").Line -split '=',2)[1]
foreach($d in $out,"$work\src","$work\validation"){[IO.Directory]::CreateDirectory($d)|Out-Null}
Copy-Item "$PSScriptRoot\stg-recorder.h" "$work\src"
foreach($name in 'CMakeLists.txt','project_path.h.in','diagnostics.cpp','diagnostics_core.h','telemetry_spool.h','capture_controller.cpp','telemetry_recovery.cpp','cpu_memory_detail.cpp','cpu_memory_detail.h','diagnostics_tests.cpp','worker_lifecycle_tests.cpp'){
 $file=Join-Path $overrides $name
 if (!(Test-Path -LiteralPath $file)) { $file="$source\native\$name" }
 $s=[IO.File]::ReadAllText($file)
 if($name -eq 'diagnostics.cpp'){
 $s=$s.Replace('#include "project_path.h"', "#define STG_ASI 1`n#include `"stg-recorder.h`"")
 $s=$s -replace '(?m)^constexpr wchar_t (disable_path|disable_gpu_path|output_dir)\[\] = VISE_PERF_ROOT L"/(disable.flag|disable-gpu.flag|telemetry)";',''
 $s=$s.Replace('VISE_PERF_ROOT L"/Start-SessionCapture.ps1"','std::wstring(VISE_PERF_ROOT) + L"/Start-SessionCapture.ps1"')
 }elseif($name -eq 'capture_controller.cpp'){
 $s=$s.Replace('#include "project_path.h"','#include "stg-recorder.h"').Replace('L"C:/GTAVI/StG/releases/StG-Engine-0.1.0-dev.3/stg-engine.exe"','portable_dir()+L"/../stg-engine.exe"').Replace('L"C:/GTAVI/StG/releases/StG-Engine-0.1.0-dev.3/vodka.exe"','portable_dir()+L"/../vodka.exe"')
 }
 [IO.File]::WriteAllText("$work\src\$name",$s)
}
& $cmake -S "$work\src" -B "$work\bin" -G 'Visual Studio 18 2026' -A x64 -DVISE_DIAGNOSTICS_TESTS=ON
if($LASTEXITCODE){throw 'Recorder configuration failed'}
& $cmake --build "$work\bin" --config Release --parallel 1 -- /nr:false
if($LASTEXITCODE){throw 'Recorder build failed'}
& "$work\bin\Release\diagnostics_tests.exe"
if($LASTEXITCODE){throw 'Recorder tests failed'}
foreach($n in 'ViseCaptureController.exe','Vise_Performance_Diagnostics.asi'){
 $file="$work\bin\Release\$n"
 if([Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($file)) -match 'C:[\\/]GTAVI'){throw "Fixed location in $n"}
 Copy-Item -LiteralPath $file -Destination $out
}
foreach($n in 'Start-SessionCapture.ps1','Finish-Route.ps1','Session-Status.ps1','Analyze-Session.ps1','Analyze-FinalDiagnostics.ps1','SessionAnalysis.cs','Mark-Route.ps1'){
 $file=if($n -eq 'Mark-Route.ps1'){"$StG\tools\Mark-Dev3.ps1"}else{"$source\$n"}
 if (Test-Path -LiteralPath "$overrides\$n") { $file="$overrides\$n" }
 $s=[IO.File]::ReadAllText($file).Replace('native\build-stg\Release\','').Replace('releases\StG-Engine-0.1.0-dev.3\','').Replace('diagnostics-dev3','diagnostics').Replace('dev.3','StG')
 if($s -match 'C:[\\/]GTAVI'){throw "Fixed path in $n"}
 [IO.File]::WriteAllText("$out\$n",$s,[Text.UTF8Encoding]::new($true))
 if($n.EndsWith('.ps1')){$errors=$null;[void][Management.Automation.Language.Parser]::ParseFile("$out\$n",[ref]$null,[ref]$errors);if($errors){throw $errors}}
}
Get-ChildItem $out -File|Get-FileHash|ForEach-Object {"$($_.Hash) $([IO.Path]::GetFileName($_.Path))"}
