; Shown on the installer's welcome page. currentUser installs do not offer an
; all-users choice, because that choice asks for administrator every time.
!define MUI_WELCOMEPAGE_TITLE "Install Paperlike"
!define MUI_WELCOMEPAGE_TEXT "Recommended for most users.$\r$\n$\r$\nPaperlike installs for your account, without an administrator prompt. Later updates install the same way.$\r$\n$\r$\nClick Next to continue."

; This file's folder, for the script shipped inside the installer and uninstaller.
!define PAPERLIKE_HOOKS "${__FILEDIR__}"

; A close-time update does not pass /R. Hide the setup window and leave Paperlike closed.
; A manual update passes /R, so .onInstSuccess starts the app and this stays out of the way.
; Quiet mode already passes /S, so the language page and the progress UI never open.
; SetSilent only works in .onInit; calling it from this section can stop the copy.
!macro NSIS_HOOK_PREINSTALL
  ${If} $UpdateMode = 1
    Push $R0
    ClearErrors
    ${GetOptions} $CMDLINE "/R" $R0
    ${If} ${Errors}
      HideWindow
    ${EndIf}
    Pop $R0
  ${EndIf}
!macroend

; Runs user-path.ps1 and tells running programs that PATH changed.
!macro PAPERLIKE_USER_PATH SWITCH
  Push $R0
  InitPluginsDir
  File "/oname=$PLUGINSDIR\user-path.ps1" "${PAPERLIKE_HOOKS}\user-path.ps1"
  nsExec::ExecToLog 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\user-path.ps1" -App "$INSTDIR" ${SWITCH}'
  Pop $R0 ; exit code
  SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
  Pop $R0
!macroend

; The command line tool is installed as $INSTDIR\cli\paperlike.exe. It cannot sit beside the
; app: $INSTDIR\paperlike.exe and Paperlike.exe are one file to Windows.
!macro NSIS_HOOK_POSTINSTALL
  !insertmacro PAPERLIKE_USER_PATH ""
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro PAPERLIKE_USER_PATH "-Uninstall"
!macroend
