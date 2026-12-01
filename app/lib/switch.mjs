// 실행 폴더를 바꾸면 코디네이터 터미널이 끝난다. 도는 세션이 있으면 창을 닫을 때처럼 먼저 묻는다.
// ask(opts) → { response } (dialog.showMessageBox 모양). false면 바꾸지 않는다.
// then: [확인]을 누르면 무엇을 하는지(없으면 폴더 바꾸기)
export async function maySwitch({ changed, busy, ask, then = '지금 실행 폴더의 코디네이터 터미널을 닫고 폴더를 바꿉니다' }) {
  if (!changed || !busy) return true;
  const r = await ask({
    type: 'warning', buttons: ['확인', '돌아가기'], defaultId: 1, cancelId: 1, noLink: true, title: 'Terrarium',
    message: '진행중인 세션이 있습니다.',
    detail: `돌고 있는 세션 ${busy}개(코디네이터·어드바이저·오퍼레이터·워커).\n\n확인을 누르면 ${then}. 코디네이터의 지금 차례(판정·반영·보고)는 끊깁니다. 이미 하달된 오퍼레이터·워커는 따로 돌며 끝까지 갑니다.`,
  });
  return r.response === 0;
}
