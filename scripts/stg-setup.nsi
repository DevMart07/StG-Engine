Unicode true
!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\StGEngine"
Name "StG Engine 0.1.0-dev.8A"
OutFile "${OUT}\StG Engine Setup.exe"
InstallDir "$LOCALAPPDATA\StG Engine"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "..\launcher\src-tauri\icons\icon.ico"
!define MUI_UNICON "${MUI_ICON}"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_HEADER_TEXT "Review installation"
!define MUI_COMPONENTSPAGE_TEXT_TOP "Choose shortcuts. Setup installs missing Microsoft Visual C++ and WebView2 components. Graphics drivers are never replaced. Check your GPU in PC Setup before Play."
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\vodka-launcher.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "StG needs 64-bit Windows 10 or later."
    Abort
  ${EndIf}
FunctionEnd

!macro apply mode
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "${OUT}\StGSetup.exe"
  DetailPrint "Checking files and dependencies..."
  nsExec::ExecToStack '"$PLUGINSDIR\StGSetup.exe" "${mode}" "$INSTDIR"'
  Pop $0
  Pop $1
  DetailPrint "$1"
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "Setup stopped ($0). $1 Close StG, check your connection and retry." /SD IDOK
    SetErrorLevel 1
    Abort
  ${EndIf}
!macroend

Section "StG Engine (required)"
  SectionIn RO
  InitPluginsDir
  !include "${OUT}\files.nsh"
  WriteUninstaller "$PLUGINSDIR\app\Uninstall.exe"
  !insertmacro apply install
  WriteRegStr HKCU "${KEY}" "DisplayName" "StG Engine"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "0.1.0-dev.8A"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\vodka-launcher.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "Publisher" "StG Community"
  SetOutPath "$INSTDIR"
SectionEnd
Section "Start menu shortcut"
  CreateShortcut "$SMPROGRAMS\StG Engine.lnk" "$INSTDIR\vodka-launcher.exe"
SectionEnd
Section /o "Desktop shortcut"
  CreateShortcut "$DESKTOP\StG Engine.lnk" "$INSTDIR\vodka-launcher.exe"
SectionEnd
Section "Uninstall"
  !insertmacro apply remove
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ${If} $0 == $INSTDIR
    Delete "$SMPROGRAMS\StG Engine.lnk"
    Delete "$DESKTOP\StG Engine.lnk"
    DeleteRegKey HKCU "${KEY}"
  ${EndIf}
SectionEnd
