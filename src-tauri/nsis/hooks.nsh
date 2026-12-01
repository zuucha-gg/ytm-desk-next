!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Checking runtime libraries (VC++ x64 & Node.js)..."
  IfFileExists "$INSTDIR\tools\ensure-runtimes.ps1" 0 +2
    nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "$INSTDIR\tools\ensure-runtimes.ps1" -InstallDir "$INSTDIR"'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\tools\node.exe"
!macroend
