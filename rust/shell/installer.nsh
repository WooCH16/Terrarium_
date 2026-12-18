; Rust 판의 설치 파일에 끼워 넣는 것(scripts/build-release.mjs). 나머지는 electron-builder의 기본 설치 파일 그대로다.

!define WEBVIEW2_CLIENT "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

; 화면은 WebView2 런타임이 그린다. 없으면 옛 판을 지우기 전에 멈춘다(자동 업데이트로 멀쩡한 앱이 안 뜨는 앱이 되지 않게).
; 자리마다 따로 본다: 한 곳의 0.0.0.0(지워진 흔적)이 다른 곳의 설치를 가리지 않게.
!macro findWebView2 ROOT KEY
  ${if} $1 == ""
    ReadRegStr $0 ${ROOT} "${KEY}" "pv"
    ${if} $0 != ""
    ${andIf} $0 != "0.0.0.0"
      StrCpy $1 $0
    ${endIf}
  ${endIf}
!macroend

!macro customInit
  StrCpy $1 ""
  !insertmacro findWebView2 HKLM "SOFTWARE\WOW6432Node\${WEBVIEW2_CLIENT}"
  !insertmacro findWebView2 HKLM "SOFTWARE\${WEBVIEW2_CLIENT}"
  !insertmacro findWebView2 HKCU "Software\${WEBVIEW2_CLIENT}"
  ${if} $1 == ""
    MessageBox MB_OK|MB_ICONEXCLAMATION "Microsoft Edge WebView2 런타임이 필요합니다.$\n$\nhttps://developer.microsoft.com/microsoft-edge/webview2/ 에서 설치한 뒤 다시 실행하세요.$\n$\nThe Microsoft Edge WebView2 Runtime is required."
    SetErrorLevel 2
    Quit
  ${endIf}
!macroend

; 기본값은 설치 폴더 아래에서 도는 프로세스를 모두 끝낸다. 하달된 작업은 resources\harness\bin의 실행 파일로 돌므로
; 앱 본체만 끝낸다. 도는 실행 파일은 지울 수는 없어도 이름은 바꿀 수 있어, 옛 판은 옆으로 옮겨지고 작업은 끝까지 간다.
!macro customCheckAppRunning
  ${if} ${isUpdated}
    ; 업데이트를 시킨 앱이 스스로 닫힐 때를 준다
    Sleep 1000
  ${endIf}
  ; PowerShell을 못 쓰면 기본 설치 파일처럼 tasklist로 이름을 본다. 하네스 실행 파일은 이름이 달라 그대로 남는다.
  !insertmacro IS_POWERSHELL_AVAILABLE
  ${if} $IsPowerShellAvailable == 0
    nsExec::Exec `"$PowerShellPath" -NoProfile -NonInteractive -C "if (@(Get-CimInstance Win32_Process | ? { $$_.ExecutablePath -eq '$INSTDIR\${APP_EXECUTABLE_FILENAME}' }).Count) { exit 0 } else { exit 1 }"`
  ${else}
    nsExec::Exec `"$CmdPath" /C tasklist /FI "USERNAME eq %USERNAME%" /FI "IMAGENAME eq ${APP_EXECUTABLE_FILENAME}" /FO CSV /NH | "$SYSDIR\findstr.exe" /B /I /C:"\"${APP_EXECUTABLE_FILENAME}\""`
  ${endIf}
  Pop $0
  ${if} $0 == 0
    ${ifNot} ${isUpdated}
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(appRunning)" /SD IDOK IDOK +2
      Quit
    ${endIf}
    ${if} $IsPowerShellAvailable == 0
      nsExec::Exec `"$PowerShellPath" -NoProfile -NonInteractive -C "Get-CimInstance Win32_Process | ? { $$_.ExecutablePath -eq '$INSTDIR\${APP_EXECUTABLE_FILENAME}' } | % { Stop-Process -Id $$_.ProcessId -Force }"`
    ${else}
      nsExec::Exec `"$CmdPath" /C taskkill /F /IM "${APP_EXECUTABLE_FILENAME}" /FI "USERNAME eq %USERNAME%"`
    ${endIf}
    Pop $0
    Sleep 1000
  ${endIf}
!macroend
