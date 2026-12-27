; What our installer does besides the one of Tauri: it asks whether .tanda files open with this program. Without a yes nothing changes there.
!define TANDA_KIND "Tanda.Program"

!macro TANDA_TELL_WINDOWS
  ; SHCNE_ASSOCCHANGED: the Explorer reads the icons again
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Push $0
  Push $1
  Push $2
  ReadRegStr $0 HKCU "Software\Classes\.tanda" ""
  StrCpy $1 "Open .tanda files with the Tanda IDE when you double-click them?"
  ; The part of the language that all countries share: 10 is Spanish.
  IntOp $2 $LANGUAGE & 0x3FF
  ${If} $2 = 10
    StrCpy $1 "¿Querés que los archivos .tanda se abran con Tanda IDE al hacerles doble clic?"
  ${EndIf}
  ; Who said yes before is not asked again. An installation without questions leaves it as it is.
  ${If} $0 != "${TANDA_KIND}"
    MessageBox MB_YESNO|MB_ICONQUESTION "$1" /SD IDNO IDNO tanda_no
    WriteRegStr HKCU "Software\Classes\.tanda" "" "${TANDA_KIND}"
  ${EndIf}
  WriteRegStr HKCU "Software\Classes\${TANDA_KIND}" "" "Tanda program"
  WriteRegStr HKCU "Software\Classes\${TANDA_KIND}\DefaultIcon" "" "$INSTDIR\tanda-ide.exe,0"
  WriteRegStr HKCU "Software\Classes\${TANDA_KIND}\shell\open\command" "" '"$INSTDIR\tanda-ide.exe" "%1"'
  !insertmacro TANDA_TELL_WINDOWS
  tanda_no:
  Pop $2
  Pop $1
  Pop $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; An update removes the old version first: then all of this stays.
  ${If} $UpdateMode <> 1
    ReadRegStr $0 HKCU "Software\Classes\.tanda" ""
    ${If} $0 == "${TANDA_KIND}"
      DeleteRegValue HKCU "Software\Classes\.tanda" ""
      DeleteRegKey /ifempty HKCU "Software\Classes\.tanda"
    ${EndIf}
    DeleteRegKey HKCU "Software\Classes\${TANDA_KIND}"
    !insertmacro TANDA_TELL_WINDOWS
  ${EndIf}
!macroend
