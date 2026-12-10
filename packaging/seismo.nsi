; Seismo's installer (NSIS 3). It installs for the current user only, so it never asks for
; admin rights: files go to %LOCALAPPDATA%\Programs\Seismo and settings to HKEY_CURRENT_USER.
;
; Built by scripts/package.ps1, which passes:
;   VERSION   the version, for example 1.0.0
;   STAGE     the folder with seismo.exe, LICENSE.txt and THIRD-PARTY-NOTICES.txt
;   ICON      Seismo's .ico file, made by the app's build script
;   BITMAP    the picture for the first and last page, made by the same build script
;   OUTFILE   the setup file to write
;
; Seismo's own commands used here (see crates/seismo-app/src/commands.rs):
;   --quit           closes a running Seismo the way "Quit Seismo" does and waits for its
;                    process to end: exit 0 if none ran, 3 if one was closed, 1 if it still runs
;   --count-delays   exits with the number of startup apps Seismo delays, 255 if unknown
;   --undo-delays    starts them with Windows again, without the delay; exits with the
;                    number that could not be changed back

Unicode true
ManifestDPIAware true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "StrFunc.nsh"
${UnStrStr}

!ifndef VERSION | STAGE | ICON | BITMAP | OUTFILE
  !error "Build with scripts/package.ps1, which defines VERSION, STAGE, ICON, BITMAP and OUTFILE."
!endif

!define APP_NAME "Seismo"
!define APP_EXE "seismo.exe"
!define PUBLISHER "Chetanya Trehan"
!define REPO_URL "https://github.com/chetanyatrehan/seismo"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Seismo"
!define APP_PATHS_KEY "Software\Microsoft\Windows\CurrentVersion\App Paths\seismo.exe"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVED_KEY "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

Name "${APP_NAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Seismo"
; An update goes where the last install went.
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Seismo ${VERSION}"
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "${APP_NAME}"
VIAddVersionKey "FileDescription" "Seismo ${VERSION} setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) 2026 ${PUBLISHER}. MIT License."
VIAddVersionKey "OriginalFilename" "Seismo-${VERSION}-x64-setup.exe"

; ---------- pages ----------
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${BITMAP}"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${BITMAP}"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Install Seismo ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Seismo is a fast task manager for Windows that remembers what slowed your PC down: a live view, Rewind, a startup timeline and plain answers.$\r$\n$\r$\nIt installs just for you, so no admin rights are needed. It works offline and sends nothing anywhere.$\r$\n$\r$\nIf Seismo is running, setup closes it first; your history is kept."
!define MUI_LICENSEPAGE_TEXT_TOP "Seismo is free and open source under the MIT License."
!define MUI_LICENSEPAGE_TEXT_BOTTOM "The licenses of the open source software inside Seismo are installed with it, in THIRD-PARTY-NOTICES.txt."
!define MUI_LICENSEPAGE_BUTTON "&Next >"
!define MUI_FINISHPAGE_TITLE "Seismo is installed"
!define MUI_FINISHPAGE_TEXT "Find Seismo in the Start menu. Press Ctrl+K in Seismo to see every command."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Open Seismo now"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Add a shortcut to the desktop"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Seismo will be closed and removed from this folder. You choose next whether to keep your history and settings."

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${STAGE}\LICENSE.txt"
; An update goes where Seismo is installed, so it never leaves an old copy behind.
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipDirectoryOnUpdate
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Set when a running Seismo was closed for the update.
Var WasRunning

Function SkipDirectoryOnUpdate
  ReadRegStr $R0 HKCU "${UNINST_KEY}" "InstallLocation"
  ${If} $R0 != ""
  ${AndIf} ${FileExists} "$R0\${APP_EXE}"
    Abort
  ${EndIf}
FunctionEnd

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\Seismo.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL "" "Seismo task manager"
  ; Remembered, so the uninstaller removes only a shortcut setup made.
  WriteRegDWORD HKCU "${UNINST_KEY}" "DesktopShortcut" 1
FunctionEnd

Function .onInit
  ; One setup at a time.
  System::Call 'kernel32::CreateMutex(p 0, i 0, t "Seismo.Setup") p .r1 ?e'
  Pop $0
  ${If} $0 == 183 ; ERROR_ALREADY_EXISTS
    MessageBox MB_OK|MB_ICONINFORMATION "Seismo setup is already running." /SD IDOK
    Abort
  ${EndIf}
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Seismo needs 64-bit Windows 10 or Windows 11." /SD IDOK
    Abort
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Seismo needs Windows 10 or Windows 11." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

; Closes any running Seismo with --quit, so the history is written before the exe is
; replaced. Asks to retry if it does not close within 10 seconds. If the exe cannot be
; started at all (for example blocked by antivirus), setup stops with a message, and the
; uninstaller goes on: a copy that cannot start is not running.
!macro CloseSeismo EXE LABEL ONFAIL
  ${LABEL}:
  ClearErrors
  StrCpy $0 ""
  ExecWait '"${EXE}" --quit' $0
  ${If} ${Errors}
    !if ${ONFAIL} == abort
      MessageBox MB_OK|MB_ICONSTOP "Setup could not start seismo.exe to close a running Seismo. If your antivirus blocked it, allow it and run setup again." /SD IDOK
      Abort "Could not start seismo.exe."
    !endif
  ${ElseIf} $0 == 3
    StrCpy $WasRunning 1
  ${ElseIf} $0 != 0
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Seismo is still running. Quit it from its icon next to the clock (right-click, Quit Seismo), then click Retry." /SD IDCANCEL IDRETRY ${LABEL}
    Abort "Seismo is still running."
  ${EndIf}
!macroend

; ---------- install ----------
; The new exe, unpacked to a temporary folder, closes any running Seismo (installed or
; portable). In a function, so the directory page does not count its size twice.
Function CloseRunningSeismo
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "${STAGE}\${APP_EXE}"
  !insertmacro CloseSeismo "$PLUGINSDIR\${APP_EXE}" retry_close_install abort
FunctionEnd

Section "Install"
  Call CloseRunningSeismo

  SetOutPath "$INSTDIR"
  File "${STAGE}\${APP_EXE}"
  File "${STAGE}\LICENSE.txt"
  File "${STAGE}\THIRD-PARTY-NOTICES.txt"
  WriteUninstaller "$INSTDIR\Uninstall Seismo.exe"

  CreateShortcut "$SMPROGRAMS\Seismo.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL "" "Seismo task manager"
  ; Lets Win+R and the Run box find "seismo".
  WriteRegStr HKCU "${APP_PATHS_KEY}" "" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${APP_PATHS_KEY}" "Path" "$INSTDIR"

  ; Apps > Installed apps in Windows Settings.
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "${REPO_URL}"
  WriteRegStr HKCU "${UNINST_KEY}" "HelpLink" "${REPO_URL}/issues"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall Seismo.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall Seismo.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  ; A silent update starts Seismo again if it was running, in the notification area.
  ; (An interactive one offers "Open Seismo now" on the last page.)
  ${If} ${Silent}
  ${AndIf} $WasRunning == 1
    Exec '"$INSTDIR\${APP_EXE}" --background'
  ${EndIf}
SectionEnd

; ---------- uninstall ----------
Section "Uninstall"
  ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
    !insertmacro CloseSeismo "$INSTDIR\${APP_EXE}" retry_close_uninstall continue

    ; Startup apps Seismo delays keep working without it, but the user may want them back
    ; the way they were. The delays belong to the user, not to this copy: a portable copy's
    ; delays are listed too.
    ClearErrors
    StrCpy $0 0
    ExecWait '"$INSTDIR\${APP_EXE}" --count-delays' $0
    ${IfNot} ${Errors}
    ${AndIf} $0 > 0
    ${AndIf} $0 < 255
      MessageBox MB_YESNO|MB_ICONQUESTION "Seismo starts $0 of your startup apps a minute after you sign in.$\r$\n$\r$\nStart them with Windows again, the way they were before? If you choose No, they keep starting a minute late without Seismo (their tasks are in Task Scheduler, folder \Seismo)." /SD IDYES IDNO keep_delays
        ClearErrors
        StrCpy $1 ""
        ExecWait '"$INSTDIR\${APP_EXE}" --undo-delays' $1
        ${If} ${Errors}
        ${OrIf} $1 != 0
          MessageBox MB_OK|MB_ICONEXCLAMATION "Some of them could not be changed back. You can turn them on in Task Manager, Startup apps, and remove their tasks in Task Scheduler, folder \Seismo." /SD IDOK
        ${EndIf}
      keep_delays:
    ${EndIf}
  ${EndIf}

  ; "Start with Windows", only if it starts this copy.
  ReadRegStr $0 HKCU "${RUN_KEY}" "Seismo"
  ${UnStrStr} $1 $0 "$INSTDIR\${APP_EXE}"
  ${If} $1 != ""
    DeleteRegValue HKCU "${RUN_KEY}" "Seismo"
    DeleteRegValue HKCU "${APPROVED_KEY}" "Seismo"
  ${EndIf}

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\Uninstall Seismo.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Seismo.lnk"
  ; Only a desktop shortcut setup made, not one the user made to another copy.
  ReadRegDWORD $0 HKCU "${UNINST_KEY}" "DesktopShortcut"
  ${If} $0 == 1
    Delete "$DESKTOP\Seismo.lnk"
  ${EndIf}
  DeleteRegKey HKCU "${APP_PATHS_KEY}"
  DeleteRegKey HKCU "${UNINST_KEY}"

  MessageBox MB_YESNO|MB_ICONQUESTION "Also delete Seismo's history and settings?$\r$\n$\r$\n$LOCALAPPDATA\Seismo$\r$\n$APPDATA\Seismo" /SD IDNO IDNO keep_data
    RMDir /r "$LOCALAPPDATA\Seismo"
    RMDir /r "$APPDATA\Seismo"
  keep_data:
SectionEnd
