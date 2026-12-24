Unicode true
!include MUI2.nsh
!include FileFunc.nsh
Var Portable
!include x64.nsh
!include WinVer.nsh
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\StGEngine"
Name "StG Engine 0.1.0-dev.13.1"
OutFile "${OUT}\StG Engine Setup.exe"
InstallDir "$PROFILE\StG"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "..\launcher\src-tauri\icons\icon.ico"
!define MUI_UNICON "${MUI_ICON}"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!define MUI_DIRECTORYPAGE_TEXT_TOP "Choose a writable StG folder beside your existing game folder. Setup adds the launcher and runtime. Game files, saves and personal mods are separate. Register the existing game in Game Library after installation."
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_HEADER_TEXT "Review installation"
!define MUI_COMPONENTSPAGE_TEXT_TOP "Choose shortcuts. Setup installs missing Microsoft Visual C++ and WebView2 components. Graphics drivers are never replaced. Check your GPU in PC Setup before Play."
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\stg-launcher.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  StrCpy $Portable 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/PORTABLE" $1
  ${IfNot} ${Errors}
    StrCpy $Portable 1
  ${EndIf}
  ClearErrors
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
  ${If} $Portable == 1
    !insertmacro apply portable
    Return
  ${EndIf}
  !insertmacro apply install
  WriteRegStr HKCU "${KEY}" "DisplayName" "StG Engine"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "0.1.0-dev.13.1"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\stg-launcher.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "Publisher" "StG Community"
  SetOutPath "$INSTDIR"
SectionEnd
Section /o "Start menu shortcut"
  ${If} $Portable == 0
    IfFileExists "$SMPROGRAMS\StG Engine.lnk" +3
    CreateShortcut "$SMPROGRAMS\StG Engine.lnk" "$INSTDIR\stg-launcher.exe"
    WriteRegDWORD HKCU "${KEY}" "CreatedMenu" 1
  ${EndIf}
SectionEnd
Section /o "Desktop shortcut"
  ${If} $Portable == 0
    IfFileExists "$DESKTOP\StG Engine.lnk" +3
    CreateShortcut "$DESKTOP\StG Engine.lnk" "$INSTDIR\stg-launcher.exe"
    WriteRegDWORD HKCU "${KEY}" "CreatedDesktop" 1
  ${EndIf}
SectionEnd
Section "Uninstall"
  !insertmacro apply remove
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ${If} $0 == $INSTDIR
    ReadRegDWORD $1 HKCU "${KEY}" "CreatedMenu"
    ${If} $1 == 1
      Delete "$SMPROGRAMS\StG Engine.lnk"
    ${EndIf}
    ReadRegDWORD $1 HKCU "${KEY}" "CreatedDesktop"
    ${If} $1 == 1
      Delete "$DESKTOP\StG Engine.lnk"
    ${EndIf}
    DeleteRegKey HKCU "${KEY}"
  ${EndIf}
SectionEnd
