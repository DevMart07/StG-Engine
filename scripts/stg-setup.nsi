Unicode true
!include MUI2.nsh
!include FileFunc.nsh
Var Portable
Var Selected
Var CoreOnly
Var ExistingInstall
Var StgUpdate
!include Sections.nsh
!include "${OUT}\component-options.nsh"
InstType "Recommended"
InstType "Custom"
!include x64.nsh
!include WinVer.nsh
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\StGEngine"
Name "StG Engine 0.1.0-rc.7"
VIProductVersion "0.1.0.7"
VIAddVersionKey /LANG=1033 "ProductName" "StG Engine"
VIAddVersionKey /LANG=1033 "ProductVersion" "0.1.0-rc.7"
VIAddVersionKey /LANG=1033 "FileDescription" "StG Engine Setup"
VIAddVersionKey /LANG=1033 "FileVersion" "0.1.0-rc.7"
VIAddVersionKey /LANG=1033 "LegalCopyright" "StG and upstream contributors. GPL-3.0-or-later."
OutFile "${OUT}\StG Engine Setup.exe"
InstallDir "$PROFILE\StG"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
!define MUI_ICON "..\launcher\src-tauri\icons\icon.ico"
!define MUI_UNICON "${MUI_ICON}"
!define MUI_ABORTWARNING
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "..\branding\StG-Setup-Header.bmp"
!define MUI_WELCOMEPAGE_TEXT "Install StG Engine and choose the components you want.$\r$\n$\r$\nRecommended setup downloads DLSS directly from NVIDIA for supported RTX GPUs. Review the NVIDIA RTX SDK license before installing that component.$\r$\n$\r$\nhttps://github.com/NVIDIA/DLSS$\r$\nSee LICENSE.txt in the NVIDIA repository."
!insertmacro MUI_PAGE_WELCOME
!define MUI_DIRECTORYPAGE_TEXT_TOP "Choose a writable StG folder beside your existing game folder. Setup adds the launcher and runtime. Game files, saves and personal mods are separate. Register the existing game in Game Library after installation."
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_HEADER_TEXT "Review installation"
!define MUI_COMPONENTSPAGE_TEXT_TOP "Choose Recommended or Custom. Recording stays off until enabled. DLSS downloads from NVIDIA on supported RTX PCs. You can retry in System > Runtimes."
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\stg-launcher.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  StrCpy $Portable 0
  StrCpy $StgUpdate 0
  StrCpy $CoreOnly 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/STGUPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $StgUpdate 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/COREONLY" $1
  ${IfNot} ${Errors}
    StrCpy $CoreOnly 1
  ${EndIf}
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
  ${If} $StgUpdate == 1
    Sleep 1000
  ${EndIf}
  nsExec::ExecToStack '"$PLUGINSDIR\StGSetup.exe" "${mode}" "$INSTDIR" "$Selected"'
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
  Call ReadSelectedComponents
  ${If} $Portable == 1
    !insertmacro apply portable
    Return
  ${EndIf}
  StrCpy $ExistingInstall 0
  ${If} ${FileExists} "$INSTDIR\.stg-owner"
    StrCpy $ExistingInstall 1
  ${EndIf}
  !insertmacro apply install
  ; Only after a successful transaction. Portable installs never touch the desktop.
  ${If} $ExistingInstall == 1
    nsExec::ExecToLog '"$INSTDIR\stg-launcher.exe" --retire-quick-play'
    Pop $0
    ${If} $0 != 0
      DetailPrint "Could not check the old Quick Play links. Existing launcher shortcuts are preserved."
    ${EndIf}
  ${EndIf}
  ; Refresh only a default Desktop link created for this same installation.
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ReadRegDWORD $1 HKCU "${KEY}" "CreatedDesktop"
  ${If} $0 == $INSTDIR
  ${AndIf} $1 == 1
    nsExec::ExecToLog '"$INSTDIR\stg-launcher.exe" --refresh-desktop-icon "StG Engine.lnk"'
    Pop $0
    ${If} $0 != 0
      DetailPrint "Could not refresh the existing Desktop shortcut. It was kept."
    ${EndIf}
  ${EndIf}
  WriteRegStr HKCU "${KEY}" "DisplayName" "StG Engine"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "0.1.0-rc.7"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\stg-launcher.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "Publisher" "StG Community"
  SetOutPath "$INSTDIR"
SectionEnd
Section "NVIDIA DLSS (download for supported RTX GPUs)" SEC_DLSS
  SectionIn 1
  ${If} $CoreOnly == 1
    Return
  ${EndIf}
  retryDlss:
  DetailPrint "Checking RTX support and the installed NVIDIA DLSS runtime..."
  nsExec::ExecToLog '"$INSTDIR\stg-launcher.exe" --setup-dlss'
  Pop $0
  ${If} $0 == 0
    DetailPrint "NVIDIA DLSS installed and verified."
  ${ElseIf} $0 == 3
    DetailPrint "DLSS skipped. No supported RTX adapter detected."
  ${Else}
    DetailPrint "DLSS could not be verified. Retry in System > Runtimes."
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "StG is installed. NVIDIA DLSS could not be verified. Check your connection and retry, or use System > Runtimes in the launcher." /SD IDCANCEL IDRETRY retryDlss
    SetErrorLevel 2
  ${EndIf}
SectionEnd
!ifdef WITH_VISE
Section "VISE and ViceHook compatibility" SEC_VISE
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_RPC
Section "StG Discord Rich Presence" SEC_RPC
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_RECORDING
Section "StG Performance Recording (off until enabled)" SEC_RECORDING
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_MNK
Section "VISE keyboard and mouse support" SEC_MNK
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_VFS
Section "VISE virtual file system support" SEC_VFS
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_LUAU
Section "VISE Luau script runtime" SEC_LUAU
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_KEROSENE
Section "Kerosene" SEC_KEROSENE
  SectionIn 1
SectionEnd
!endif

!ifdef WITH_SDL
Section "SDL3 window and controller runtime" SEC_SDL
  SectionIn 1
SectionEnd
!endif
!ifdef WITH_ACHIEVEMENTS
Section "SumoNoir Achievements" SEC_ACHIEVEMENTS
  SectionIn 1
SectionEnd
!endif

Function .onSelChange
!ifdef WITH_VISE
  ${IfNot} ${SectionIsSelected} ${SEC_VISE}
!ifdef WITH_RPC
    !insertmacro UnselectSection ${SEC_RPC}
!endif
!ifdef WITH_RECORDING
    !insertmacro UnselectSection ${SEC_RECORDING}
!endif
!ifdef WITH_MNK
    !insertmacro UnselectSection ${SEC_MNK}
!endif
!ifdef WITH_VFS
    !insertmacro UnselectSection ${SEC_VFS}
!endif
!ifdef WITH_LUAU
    !insertmacro UnselectSection ${SEC_LUAU}
!endif
!ifdef WITH_KEROSENE
    !insertmacro UnselectSection ${SEC_KEROSENE}
!endif
  ${EndIf}
!endif
FunctionEnd

Function ReadSelectedComponents
  StrCpy $Selected ""
  ${If} $CoreOnly == 1
    StrCpy $Selected "-"
    Return
  ${EndIf}
!ifdef WITH_VISE
  ${If} ${SectionIsSelected} ${SEC_VISE}
    StrCpy $Selected "$Selectedvise,"
  ${EndIf}
!endif
!ifdef WITH_RPC
  ${If} ${SectionIsSelected} ${SEC_RPC}
    StrCpy $Selected "$Selectedrpc,"
  ${EndIf}
!endif
!ifdef WITH_RECORDING
  ${If} ${SectionIsSelected} ${SEC_RECORDING}
    StrCpy $Selected "$Selectedrecording,"
  ${EndIf}
!endif
!ifdef WITH_MNK
  ${If} ${SectionIsSelected} ${SEC_MNK}
    StrCpy $Selected "$Selectedmnk,"
  ${EndIf}
!endif
!ifdef WITH_VFS
  ${If} ${SectionIsSelected} ${SEC_VFS}
    StrCpy $Selected "$Selectedvfs,"
  ${EndIf}
!endif
!ifdef WITH_LUAU
  ${If} ${SectionIsSelected} ${SEC_LUAU}
    StrCpy $Selected "$Selectedluau,"
  ${EndIf}
!endif
!ifdef WITH_KEROSENE
  ${If} ${SectionIsSelected} ${SEC_KEROSENE}
    StrCpy $Selected "$Selectedkerosene,"
  ${EndIf}
!endif
!ifdef WITH_SDL
  ${If} ${SectionIsSelected} ${SEC_SDL}
    StrCpy $Selected "$Selectedsdl,"
  ${EndIf}
!endif
!ifdef WITH_ACHIEVEMENTS
  ${If} ${SectionIsSelected} ${SEC_ACHIEVEMENTS}
    StrCpy $Selected "$Selectedachievements,"
  ${EndIf}
!endif
  ${If} $Selected == ""
    StrCpy $Selected "-"
  ${EndIf}
FunctionEnd

Section -Restart
  ${If} $StgUpdate == 1
    SetOutPath "$INSTDIR"
    Exec '"$INSTDIR\stg-launcher.exe"'
  ${EndIf}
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
  ${AndIfNot} ${FileExists} "$DESKTOP\StG Engine.lnk"
    SetOutPath "$INSTDIR"
    ClearErrors
    CreateShortcut "$DESKTOP\StG Engine.lnk" "$INSTDIR\stg-launcher.exe" "" "$INSTDIR\stg-launcher-icon-rc5.ico" 0
    IfErrors +2
    WriteRegDWORD HKCU "${KEY}" "CreatedDesktop" 1
  ${EndIf}
SectionEnd
Section "Uninstall"
  StrCpy $Selected "-"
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
