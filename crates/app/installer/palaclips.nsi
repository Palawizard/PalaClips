; Adapted from https://github.com/tauri-apps/tauri/tree/dev/crates/tauri-bundler/src/bundle/windows/nsis
; Copyright 2019-2024 Tauri Programme within The Commons Conservancy
; SPDX-License-Identifier: Apache-2.0
; SPDX-License-Identifier: MIT

Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID "lzma"
RequestExecutionLevel user
; A file left out would make a broken installation look finished.
AllowSkipFiles off

!define ROOT "${__FILEDIR__}\..\..\.."
!define TEXTS "${__FILEDIR__}\texts"
!define LICENSES "${__FILEDIR__}\licenses"
!define LIBRARIES "${ROOT}\third_party\ffmpeg\bin"

!define PRODUCTNAME "PalaClips"
!define MANUFACTURER "palawi"
!define BUNDLEID "com.palawi.palaclips"
!define MAINBINARYNAME "palaclips"
!define PREVIOUSBINARYNAME "palaclips-app"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVEDKEY "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
!define AUTOSTARTARGUMENT "--autostart"
!define PINNEDFOLDER "$APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
!include "Win\RestartManager.nsh"
!include "macros.nsh"

!addplugindir "${PLUGINS}"

!macro EachFile action
  !insertmacro ${action} "${BINARY}" "${MAINBINARYNAME}.exe"
  !insertmacro ${action} "${LIBRARIES}\avcodec-62.dll" "avcodec-62.dll"
  !insertmacro ${action} "${LIBRARIES}\avdevice-62.dll" "avdevice-62.dll"
  !insertmacro ${action} "${LIBRARIES}\avfilter-11.dll" "avfilter-11.dll"
  !insertmacro ${action} "${LIBRARIES}\avformat-62.dll" "avformat-62.dll"
  !insertmacro ${action} "${LIBRARIES}\avutil-60.dll" "avutil-60.dll"
  !insertmacro ${action} "${LIBRARIES}\swresample-6.dll" "swresample-6.dll"
  !insertmacro ${action} "${LIBRARIES}\swscale-9.dll" "swscale-9.dll"
  !insertmacro ${action} "${LICENSES}\THIRD-PARTY.txt" "licenses\THIRD-PARTY.txt"
  !insertmacro ${action} "${LICENSES}\Barlow-OFL.txt" "licenses\Barlow-OFL.txt"
  !insertmacro ${action} "${LICENSES}\Lucide-ISC.txt" "licenses\Lucide-ISC.txt"
  !insertmacro ${action} "${LICENSES}\FFmpeg-LGPL-3.0.txt" "licenses\FFmpeg-LGPL-3.0.txt"
  !insertmacro ${action} "${LICENSES}\GPL-3.0.txt" "licenses\GPL-3.0.txt"
  !insertmacro ${action} "${ROOT}\LICENSE" "licenses\PalaClips-MIT.txt"
!macroend

!macro InstallFile source name
  File /a "/oname=${name}" "${source}"
!macroend

!macro DeleteFile source name
  Delete "$INSTDIR\${name}"
!macroend

Var PassiveMode
Var UpdateMode
Var NoShortcutMode
Var AppWasClosed
Var StartedWithWindows

Name "${PRODUCTNAME}"
BrandingText "${PRODUCTNAME} ${VERSION}"
OutFile "${OUTFILE}"

; Replaced in .onInit: only its last part counts, for the folder picker to add the name of the app.
; https://nsis.sourceforge.io/Reference/InstallDir
!define PLACEHOLDER_INSTALL_DIR "placeholder\${PRODUCTNAME}"
InstallDir "${PLACEHOLDER_INSTALL_DIR}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"
VIAddVersionKey "LegalCopyright" ""
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ICON "${__FILEDIR__}\..\icons\icon.ico"
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "${MANUPRODUCTKEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "Installer Language"

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_LICENSE "${LICENSES}\LICENSE-INSTALLER.txt"

Var UninstallsFirst
Page custom PageReinstall PageLeaveReinstall
Function PageReinstall
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}

  ReadRegStr $R0 HKCU "${UNINSTKEY}" "UninstallString"
  ${IfThen} $R0 == "" ${|} Abort ${|}

  StrCpy $R4 "$(older)"
  ReadRegStr $R0 HKCU "${UNINSTKEY}" "DisplayVersion"
  ${IfThen} $R0 == "" ${|} StrCpy $R4 "$(unknown)" ${|}

  nsis_tauri_utils::SemverCompare "${VERSION}" $R0
  Pop $R0
  ${If} $R0 = 0
    StrCpy $R1 "$(alreadyInstalledLong)"
    StrCpy $R2 "$(addOrReinstall)"
    StrCpy $R3 "$(uninstallApp)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(chooseMaintenanceOption)"
  ${ElseIf} $R0 = 1
    StrCpy $R1 "$(olderOrUnknownVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    StrCpy $R3 "$(dontUninstall)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(choowHowToInstall)"
  ${Else}
    StrCpy $R1 "$(newerVersionInstalled)"
    StrCpy $R2 "$(uninstallBeforeInstalling)"
    StrCpy $R3 "$(dontUninstall)"
    !insertmacro MUI_HEADER_TEXT "$(alreadyInstalled)" "$(choowHowToInstall)"
  ${EndIf}

  nsDialogs::Create 1018
  Pop $R4

  ${NSD_CreateLabel} 0 0 100% 24u $R1
  Pop $R1
  ${NSD_CreateRadioButton} 30u 50u -30u 8u $R2
  Pop $R2
  ${NSD_CreateRadioButton} 30u 70u -30u 8u $R3
  Pop $R3

  ${If} $UninstallsFirst == "no"
    SendMessage $R3 ${BM_SETCHECK} ${BST_CHECKED} 0
  ${Else}
    SendMessage $R2 ${BM_SETCHECK} ${BST_CHECKED} 0
  ${EndIf}

  ${NSD_SetFocus} $R2
  nsDialogs::Show
FunctionEnd

; Started as administrator, the versions built with Tauri wrote their entry for the whole machine.
; It names the program that this installer removes, so the entry of the user takes over once.
Function ReadStartWithWindows
  ReadRegStr $0 HKCU "${RUNKEY}" "${PRODUCTNAME}"
  ${If} $0 == ""
  ${AndIf} ${FileExists} "$INSTDIR\${PREVIOUSBINARYNAME}.exe"
    ReadRegStr $0 HKLM "${RUNKEY}" "${PRODUCTNAME}"
    !insertmacro IsRefusedByTaskManager
    Pop $1
    ${IfThen} $1 = 1 ${|} StrCpy $0 "" ${|}
  ${EndIf}
  ${IfThen} $0 != "" ${|} StrCpy $StartedWithWindows 1 ${|}
FunctionEnd

Function PageLeaveReinstall
  ${NSD_GetState} $R2 $R1
  StrCpy $UninstallsFirst "yes"

  ; The first choice keeps the app when the version is the same, and removes it otherwise.
  ${If} $R0 = 0
  ${AndIf} $R1 = ${BST_CHECKED}
    Return
  ${EndIf}
  ${If} $R1 <> ${BST_CHECKED}
    StrCpy $UninstallsFirst "no"
    ${IfThen} $R0 <> 0 ${|} Return ${|}
  ${EndIf}

  ; The uninstaller removes the entry that starts the app with Windows.
  ${If} $R0 <> 0
    Call ReadStartWithWindows
  ${EndIf}

  HideWindow
  ClearErrors
  ReadRegStr $4 HKCU "${MANUPRODUCTKEY}" ""
  ReadRegStr $R1 HKCU "${UNINSTKEY}" "UninstallString"
  ExecWait '$R1 _?=$4' $0
  ${IfThen} ${Errors} ${|} StrCpy $0 2 ${|}
  BringToFront

  ${IfThen} $0 = 1 ${|} Abort ${|}
  ${If} $0 <> 0
  ${OrIf} ${FileExists} "$4\${MAINBINARYNAME}.exe"
  ${OrIf} ${FileExists} "$4\${PREVIOUSBINARYNAME}.exe"
    MessageBox MB_ICONEXCLAMATION "$(unableToUninstall)"
    Abort
  ${EndIf}

  ; Run in place, the uninstaller cannot delete itself: https://nsis.sourceforge.io/Docs/Chapter3.html
  ${If} $4 != ""
    Delete "$4\uninstall.exe"
    RMDir "$4"
  ${EndIf}
FunctionEnd

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY

!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_NOAUTOCLOSE
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(createDesktop)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunMainBinary
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_FINISH

Var DeleteAppDataCheckbox
Var DeleteAppDataCheckboxState
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ConfirmShow
Function un.ConfirmShow
  FindWindow $1 "#32770" "" $HWNDPARENT
  System::Call "user32::GetDpiForWindow(p r1) i .r2"
  StrCpy $3 "${__NSD_CheckBox_EXSTYLE}"
  IntOp $4 0 * $2
  IntOp $5 100 * $2
  IntOp $6 400 * $2
  IntOp $7 25 * $2
  IntOp $4 $4 / 96
  IntOp $5 $5 / 96
  IntOp $6 $6 / 96
  IntOp $7 $7 / 96
  System::Call 'user32::CreateWindowEx(i r3, w "${__NSD_CheckBox_CLASS}", w "$(deleteAppData)", i ${__NSD_CheckBox_STYLE}, i r4, i r5, i r6, i r7, p r1, i0, i0, i0) i .s'
  Pop $DeleteAppDataCheckbox
  SendMessage $HWNDPARENT ${WM_GETFONT} 0 0 $1
  SendMessage $DeleteAppDataCheckbox ${WM_SETFONT} $1 1
FunctionEnd
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE un.ConfirmLeave
Function un.ConfirmLeave
  SendMessage $DeleteAppDataCheckbox ${BM_GETCHECK} 0 0 $DeleteAppDataCheckboxState
FunctionEnd
!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; The first language is the one of a Windows in any other language.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "SimpChinese"
!include "${TEXTS}\French.nsh"
!include "${TEXTS}\English.nsh"
!include "${TEXTS}\Spanish.nsh"
!include "${TEXTS}\SimpChinese.nsh"

Function .onInit
  !insertmacro ShowEnglishToTraditionalChinese

  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/NS" $NoShortcutMode
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}

  !insertmacro SetContext

  ${If} $INSTDIR == "${PLACEHOLDER_INSTALL_DIR}"
    StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"
    ReadRegStr $4 HKCU "${MANUPRODUCTKEY}" ""
    ${IfThen} $4 != "" ${|} StrCpy $INSTDIR $4 ${|}
  ${EndIf}
FunctionEnd

Section Install SECTION_INSTALL
  SetOutPath $INSTDIR

  !insertmacro CheckIfAppIsRunning

  CreateDirectory "$INSTDIR\licenses"
  !insertmacro EachFile InstallFile
  Call ReadStartWithWindows
  Delete "$INSTDIR\${PREVIOUSBINARYNAME}.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${MANUPRODUCTKEY}" "" $INSTDIR

  ; Read by the installers built with Tauri, which delete this file when they come back over this one.
  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" "1"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" "1"
  SectionGetSize ${SECTION_INSTALL} $0
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"

  ${If} $StartedWithWindows = 1
    WriteRegStr HKCU "${RUNKEY}" "${PRODUCTNAME}" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" ${AUTOSTARTARGUMENT}"
  ${EndIf}

  Call MovePinnedShortcuts
  Call CreateStartMenuShortcut
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Call CreateDesktopShortcut
  ${Else}
    Call MoveDesktopShortcut
  ${EndIf}

  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

!macro OpenApp program arguments
  nsis_tauri_utils::RunAsUser "$INSTDIR\${program}.exe" "${arguments}"
  Pop $0
  ${If} $0 <> 0
    MessageBox MB_ICONEXCLAMATION "$(unableToOpen)" /SD IDOK
  ${EndIf}
!macroend

; Pushes 1 when the installer was asked to open the app again, with its arguments in $R0.
Function ReadReopening
  ${GetOptions} $CMDLINE "/R" $R0
  ${If} ${Errors}
    Push 0
  ${Else}
    ${GetOptions} $CMDLINE "/ARGS" $R0
    Push 1
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Call ReadReopening
    Pop $0
    ${If} $0 = 1
      !insertmacro OpenApp "${MAINBINARYNAME}" "$R0"
    ${EndIf}
  ${EndIf}
FunctionEnd

; Closed for an installation that failed, the app would otherwise stay closed.
Function .onInstFailed
  StrCpy $R0 ""
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Call ReadReopening
    Pop $0
    ${IfThen} $0 <> 1 ${|} Return ${|}
  ${ElseIf} $AppWasClosed <> 1
    Return
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\${PREVIOUSBINARYNAME}.exe"
    !insertmacro OpenApp "${PREVIOUSBINARYNAME}" "$R0"
  ${ElseIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro OpenApp "${MAINBINARYNAME}" "$R0"
  ${EndIf}
FunctionEnd

Function RunMainBinary
  !insertmacro OpenApp "${MAINBINARYNAME}" ""
FunctionEnd

Function un.onInit
  !insertmacro SetContext
  !insertmacro MUI_UNGETLANGUAGE

  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}

  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

!macro DeleteShortcut shortcut
  !insertmacro IsShortcutTarget "${shortcut}" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 1
    !insertmacro UnpinShortcut "${shortcut}"
    Delete "${shortcut}"
  ${EndIf}
!macroend

Section Uninstall
  !insertmacro CheckIfAppIsRunning

  ; Without its uninstaller and its key, an app that stays could no longer be removed.
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\${PREVIOUSBINARYNAME}.exe"
  ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
  ${OrIf} ${FileExists} "$INSTDIR\${PREVIOUSBINARYNAME}.exe"
    Abort "$(failedToDeleteApp)"
  ${EndIf}

  !insertmacro EachFile DeleteFile
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"

  ${If} $UpdateMode <> 1
    !insertmacro DeleteAppUserModelId
    !insertmacro DeleteShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    !insertmacro DeleteShortcut "$DESKTOP\${PRODUCTNAME}.lnk"
    DeleteRegValue HKCU "${RUNKEY}" "${PRODUCTNAME}"
  ${EndIf}

  DeleteRegKey HKCU "${UNINSTKEY}"

  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
    RMDir /r "$APPDATA\${BUNDLEID}"
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}

  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

!macro MoveShortcut shortcut
  !insertmacro IsShortcutTarget "${shortcut}" "$INSTDIR\${PREVIOUSBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 1
    !insertmacro SetShortcutTarget "${shortcut}" "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $0 1
  ${EndIf}
!macroend

Function MovePinnedShortcuts
  FindFirst $4 $5 "${PINNEDFOLDER}\*.lnk"
  ${DoUntil} $5 == ""
    !insertmacro MoveShortcut "${PINNEDFOLDER}\$5"
    FindNext $4 $5
  ${Loop}
  FindClose $4
FunctionEnd

Function MoveDesktopShortcut
  !insertmacro MoveShortcut "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd

!macro CreateShortcutUnlessUpdating shortcut
  !insertmacro MoveShortcut "${shortcut}"
  ${If} $0 <> 1
  ${AndIf} $UpdateMode <> 1
  ${AndIf} $NoShortcutMode <> 1
    CreateShortcut "${shortcut}" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "${shortcut}"
  ${EndIf}
!macroend

Function CreateStartMenuShortcut
  !insertmacro CreateShortcutUnlessUpdating "$SMPROGRAMS\${PRODUCTNAME}.lnk"
FunctionEnd

Function CreateDesktopShortcut
  !insertmacro CreateShortcutUnlessUpdating "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd
