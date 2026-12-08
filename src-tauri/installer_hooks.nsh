!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog 'taskkill /F /IM adb.exe /T'
  nsExec::ExecToLog 'taskkill /F /IM snipvr-iq.exe /T'
  Sleep 500
!macroend
