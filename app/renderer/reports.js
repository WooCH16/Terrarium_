// 설정의 오류 기록 탭(ADR 0018). app.js 다음에 읽힌다: $·el·T를 쓴다. 바꾸면 바로 적용된다([저장]과 상관없다).
const REPORT_KINDS = { panic: '앱이 멈추거나 하던 일이 끊김', screen: '화면 오류', 'update-check': '업데이트 확인 실패', 'update-download': '업데이트 받기 실패', 'settings-write': '설정을 적지 못함', window: '화면을 띄우지 못함' };
let reportSeq = 0;

async function loadReports() {
  const seq = ++reportSeq;
  const st = await T.reports.get();
  if (seq !== reportSeq) return;
  // Electron 판에는 없다: 탭을 뺀다(설정 검색을 해도 다시 나오지 않게)
  if (!st.supported) { for (const e of document.querySelectorAll('.er-nav')) e.remove(); return; }
  $('er-send').checked = st.send;
  $('er-send').disabled = !st.canSend;
  $('er-none').hidden = st.canSend;
  $('er-sample-note').textContent = st.example ? '아직 기록이 없어 예로 만든 것입니다.' : '가장 최근 기록으로 만든 것입니다.';
  $('er-sample').textContent = JSON.stringify(st.sample, null, 2);
  $('er-count').textContent = `${st.items.length}가지`;
  $('er-clear').disabled = st.items.length === 0;
  $('er-list').replaceChildren(...(st.items.length ? st.items.map(reportRow) : [el('p', 'hint', '기록된 오류가 없습니다.')]));
}
function reportRow(r) {
  const row = el('div', 'report');
  const head = el('div', 'report-head');
  head.append(el('b', '', REPORT_KINDS[r.kind] ?? r.kind), el('span', 'muted', `${r.count}번 · ${new Date(r.last).toLocaleString('ko-KR')} · ${r.version}`));
  row.append(head, el('code', '', r.place));
  if (r.message) row.append(el('div', 'muted', r.message));
  return row;
}
$('er-send').addEventListener('change', async (e) => {
  const r = await T.reports.set(e.target.checked);
  if (!r.ok) alert(r.error);
  await loadReports();
});
$('er-clear').addEventListener('click', async () => { await T.reports.clear(); await loadReports(); });
$('er-open').addEventListener('click', () => T.reports.open());
$('er-refresh').addEventListener('click', loadReports);
document.querySelector('[data-tab=errors]').addEventListener('click', loadReports);
T.onSettingsTab(loadReports);
loadReports();
