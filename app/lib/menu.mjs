// 메뉴줄은 숨기지만 단축키는 살아 있다. 다시 읽기의 기본 단축키 Ctrl+R은 터미널(Claude Code)이 쓰므로 F5로 바꾼다.
export function menuTemplate(openSettings) {
  return [
    { label: '설정', submenu: [
      { label: '계정', click: () => openSettings('accounts') },
      { label: '실행 폴더 설치', click: () => openSettings('install') },
      { label: '진행 기록', click: () => openSettings('progress') },
      { type: 'separator' },
      { role: 'quit', label: '끝내기' },
    ] },
    { label: '보기', submenu: [{ role: 'reload', label: '다시 읽기', accelerator: 'F5' }, { role: 'toggleDevTools', label: '개발자 도구' }] },
  ];
}
