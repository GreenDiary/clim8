!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "2.0.0"
!endif

Name "Clim8 ${VERSION}"
OutFile "..\dist\Clim8-Setup-v${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\Clim8"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "..\assets\clim8.ico"
!define MUI_UNICON "..\assets\clim8.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\Clim8.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Clim8"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Create Desktop shortcut"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut

Var Dialog
Var ApiKeyInput
Var ApiKeyValue

!insertmacro MUI_PAGE_WELCOME
Page custom ApiKeyPageCreate ApiKeyPageLeave
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function ApiKeyPageCreate
  !insertmacro MUI_HEADER_TEXT "Google Weather API Key" "Optional: paste your Google Weather API key now (saved to your user environment)."
  nsDialogs::Create 1018
  Pop $Dialog
  ${If} $Dialog == error
    Abort
  ${EndIf}

  ${NSD_CreateLabel} 0 8u 100% 24u "Clim8 uses the Google Weather API. Paste your API key below to save it as CLIM8_GOOGLE_WEATHER_API_KEY for your Windows account (leave blank to keep an existing key or configure later)."
  Pop $0

  ${NSD_CreateLabel} 0 42u 100% 12u "CLIM8_GOOGLE_WEATHER_API_KEY:"
  Pop $0

  ReadRegStr $ApiKeyValue HKCU "Environment" "CLIM8_GOOGLE_WEATHER_API_KEY"
  ${NSD_CreateText} 0 56u 100% 14u "$ApiKeyValue"
  Pop $ApiKeyInput

  nsDialogs::Show
FunctionEnd

Function ApiKeyPageLeave
  ${NSD_GetText} $ApiKeyInput $ApiKeyValue
  ${If} $ApiKeyValue != ""
    WriteRegExpandStr HKCU "Environment" "CLIM8_GOOGLE_WEATHER_API_KEY" "$ApiKeyValue"
    SendMessage ${HWND_BROADCAST} ${WM_WININICHANGE} 0 "STR:Environment" /TIMEOUT=5000
  ${EndIf}
FunctionEnd

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\Clim8.lnk" "$INSTDIR\Clim8.exe" "" "$INSTDIR\Clim8.exe" 0
FunctionEnd

Section "Install"
  ; Close any running instance so upgrades overwrite cleanly
  nsExec::ExecToLog 'taskkill /IM Clim8.exe /F'
  SetOutPath "$INSTDIR"
  File "..\dist\Clim8.exe"

  CreateDirectory "$SMPROGRAMS\Clim8"
  CreateShortcut "$SMPROGRAMS\Clim8\Clim8.lnk" "$INSTDIR\Clim8.exe" "" "$INSTDIR\Clim8.exe" 0
  CreateShortcut "$SMPROGRAMS\Clim8\Uninstall Clim8.lnk" "$INSTDIR\Uninstall.exe"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "DisplayName" "Clim8"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "Publisher" "GreenDiary"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "DisplayIcon" "$INSTDIR\Clim8.exe"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8" "NoRepair" 1
SectionEnd

Section "Uninstall"
  ; Stop running instance if present
  nsExec::ExecToLog 'taskkill /IM Clim8.exe /F'

  ; Remove startup registration
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Clim8"

  ; Remove installed files & shortcuts
  Delete "$INSTDIR\Clim8.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Clim8\Clim8.lnk"
  Delete "$SMPROGRAMS\Clim8\Uninstall Clim8.lnk"
  RMDir "$SMPROGRAMS\Clim8"
  Delete "$DESKTOP\Clim8.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Clim8"

  ${IfNot} ${Silent}
    MessageBox MB_YESNO|MB_ICONQUESTION "Remove your saved Clim8 settings and cached weather icons?" IDNO skip_settings
      RMDir /r "$LOCALAPPDATA\Clim8"
    skip_settings:
  ${EndIf}
SectionEnd
