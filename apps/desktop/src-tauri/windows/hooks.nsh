; 파일 연결(사용자별 설치, HKCU). Tauri의 fileAssociations는 확장자의 기본 앱을 덮어쓰므로 쓰지 않는다.
; 모든 형식은 "연결 프로그램"과 설정 > 기본 앱에 이름만 올리고, 기본 앱이 없는 HWP·HWPX만 맡는다.

!macro DW_REGISTER EXT DESC
  WriteRegStr HKCU "Software\Classes\DoorWest.${EXT}" "" "${DESC}"
  WriteRegStr HKCU "Software\Classes\DoorWest.${EXT}\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr HKCU "Software\Classes\DoorWest.${EXT}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.${EXT}\OpenWithProgids" "DoorWest.${EXT}" ""
  WriteRegStr HKCU "Software\DoorWest\Capabilities\FileAssociations" ".${EXT}" "DoorWest.${EXT}"
!macroend

!macro DW_CLAIM_IF_FREE EXT
  ReadRegStr $0 HKCR ".${EXT}" ""
  ${If} $0 == ""
    WriteRegStr HKCU "Software\Classes\.${EXT}" "" "DoorWest.${EXT}"
  ${EndIf}
!macroend

!macro DW_UNREGISTER EXT
  ReadRegStr $0 HKCU "Software\Classes\.${EXT}" ""
  ${If} $0 == "DoorWest.${EXT}"
    DeleteRegValue HKCU "Software\Classes\.${EXT}" ""
  ${EndIf}
  DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "DoorWest.${EXT}"
  DeleteRegKey /ifempty HKCU "Software\Classes\.${EXT}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "Software\Classes\.${EXT}"
  DeleteRegKey HKCU "Software\Classes\DoorWest.${EXT}"
!macroend

!macro DW_EACH DO
  !insertmacro ${DO} "hwp"
  !insertmacro ${DO} "hwpx"
  !insertmacro ${DO} "pdf"
  !insertmacro ${DO} "docx"
  !insertmacro ${DO} "doc"
  !insertmacro ${DO} "xlsx"
  !insertmacro ${DO} "xls"
  !insertmacro ${DO} "pptx"
  !insertmacro ${DO} "ppt"
  !insertmacro ${DO} "odt"
  !insertmacro ${DO} "ods"
  !insertmacro ${DO} "odp"
!macroend

; 실행 중인 앱은 끝내지 않는다(저장하지 않은 작업이 있을 수 있다). Tauri 템플릿은 /S·/P에서 묻지 않고
; 끝내므로, 그 앞의 훅에서 먼저 확인한다. 실행 중인 exe는 쓰기로 열 수 없다. 설치 자리의 exe만 본다.
; 저장 물음이 있는 대화형에서는 닫고 다시 시도하게 하고, 조용한 설치·제거는 그만둔다.
!macro DW_REQUIRE_APP_CLOSED
  Push $0
  Push $1
  StrCpy $1 0
  dw_check_app:
  ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\${MAINBINARYNAME}.exe" a
    ${If} ${Errors}
      ; 앱이 띄운 업데이트: 앱이 막 끝나는 중이다. 15초까지 기다리고, 그래도 쥐고 있으면(연결한 다른 AI 앱) 묻는다.
      ${If} $UpdateMode = 1
      ${AndIfNot} ${Silent}
        IntOp $1 $1 + 1
        ${If} $1 <= 30
          Sleep 500
          Goto dw_check_app
        ${EndIf}
      ${ElseIf} ${Silent}
      ${OrIf} $PassiveMode = 1
        ; Abort는 /P의 창을 열어 둔 채 기다린다. 바로 끝낸다.
        SetErrorLevel 2
        Quit
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${PRODUCTNAME}이(가) 실행 중입니다.$\n$\n작업을 저장하고 창을 닫은 뒤 [다시 시도]를 누르세요. ${PRODUCTNAME}에 연결한 다른 AI 앱도 닫아야 합니다.$\n$\nSave your work and close ${PRODUCTNAME} (and AI apps connected to it), then choose Retry." IDRETRY dw_check_app
      SetErrorLevel 2
      ${If} $PassiveMode = 1
        Quit
      ${EndIf}
      Abort
    ${Else}
      FileClose $0
    ${EndIf}
  ${EndIf}
  Pop $1
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro DW_REQUIRE_APP_CLOSED
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro DW_REQUIRE_APP_CLOSED
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; 제거 프로그램은 고른 언어가 없으면 /P(갱신)에서도 언어 창을 띄우고 기다린다.
  WriteRegStr HKCU "${MANUPRODUCTKEY}" "Installer Language" $LANGUAGE
  Push $0
  !insertmacro DW_REGISTER "hwp" "HWP 문서"
  !insertmacro DW_REGISTER "hwpx" "HWPX 문서"
  !insertmacro DW_REGISTER "pdf" "PDF 문서"
  !insertmacro DW_REGISTER "docx" "Word 문서"
  !insertmacro DW_REGISTER "doc" "Word 97-2003 문서"
  !insertmacro DW_REGISTER "xlsx" "Excel 통합 문서"
  !insertmacro DW_REGISTER "xls" "Excel 97-2003 통합 문서"
  !insertmacro DW_REGISTER "pptx" "PowerPoint 프레젠테이션"
  !insertmacro DW_REGISTER "ppt" "PowerPoint 97-2003 프레젠테이션"
  !insertmacro DW_REGISTER "odt" "OpenDocument 문서"
  !insertmacro DW_REGISTER "ods" "OpenDocument 스프레드시트"
  !insertmacro DW_REGISTER "odp" "OpenDocument 프레젠테이션"
  !insertmacro DW_CLAIM_IF_FREE "hwp"
  !insertmacro DW_CLAIM_IF_FREE "hwpx"
  WriteRegStr HKCU "Software\DoorWest\Capabilities" "ApplicationName" "${PRODUCTNAME}"
  WriteRegStr HKCU "Software\DoorWest\Capabilities" "ApplicationDescription" "HWP·DOCX·XLSX·PPTX·PDF 문서를 열고 고칩니다"
  WriteRegStr HKCU "Software\RegisteredApplications" "DoorWest" "Software\DoorWest\Capabilities"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Pop $0
!macroend

; 사용자의 문서는 건드리지 않는다. 지우는 것은 위에서 적은 레지스트리와 설치 폴더 안의 것뿐이다.
!macro NSIS_HOOK_POSTUNINSTALL
  Push $0
  !insertmacro DW_EACH DW_UNREGISTER
  DeleteRegValue HKCU "Software\RegisteredApplications" "DoorWest"
  DeleteRegKey HKCU "Software\DoorWest"
  ; 함께 담은 LibreOffice가 실행 중에 만든 파일(캐시 등)까지 지운다.
  RMDir /r "$INSTDIR\LibreOffice"
  RMDir /r "$INSTDIR\LibreOffice.dwold"
  RMDir /r "$INSTDIR\licenses.dwold"
  Delete "$INSTDIR\${MAINBINARYNAME}.exe.dwold"
  Delete "$INSTDIR\dw-updating"
  RMDir "$INSTDIR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Pop $0
!macroend
