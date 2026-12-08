; Ganchos do instalador NSIS (Tauri).
; O idioma escolhido na janela de idioma do instalador fica em idioma.txt, na pasta do app.
; Na primeira vez que abre depois de instalar, o app adota esse idioma (dá para trocar depois na barra superior).
; Códigos de idioma do NSIS: 1033 = English, 1046 = PortugueseBR, 2052 = SimpChinese.

!macro NSIS_HOOK_POSTINSTALL
  FileOpen $0 "$INSTDIR\idioma.txt" w
  ${If} $LANGUAGE == 1046
    FileWrite $0 "pt-BR"
  ${ElseIf} $LANGUAGE == 2052
    FileWrite $0 "zh-CN"
  ${Else}
    FileWrite $0 "en"
  ${EndIf}
  FileClose $0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$INSTDIR\idioma.txt"
!macroend
