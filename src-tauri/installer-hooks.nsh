; When a version is already installed, update it without asking anything: restart
; the installer in update mode, which closes the app, replaces it and opens the
; new version. $(^Name) is the product name.
!define MUI_CUSTOMFUNCTION_GUIINIT UpdateIfInstalled

Function UpdateIfInstalled
  ; Already in update mode
  ClearErrors
  ${GetParameters} $0
  ${GetOptions} $0 "/P" $1
  IfErrors 0 done

  ReadRegStr $1 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\$(^Name)" "UninstallString"
  StrCmp $1 "" done

  ClearErrors
  Exec '"$EXEPATH" /P /UPDATE /R'
  IfErrors done
  Quit

  done:
  ClearErrors
FunctionEnd
