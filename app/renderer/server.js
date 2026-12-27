// 설정의 오퍼레이터 서버(ADR 0022). app.js 다음에 읽힌다: $·T를 쓴다. 떠 있는지 보기만 한다.
const SERVER_SAYS = { ok: '떠 있음', off: '내려가 있음. 다음 하달 때 뜹니다', hung: '답하지 않음', failed: '확인하지 못함', unreachable: '컴퓨터에 닿지 못함', refused: '막힘' };
let serverSeq = 0;

function serverLine(seen) {
  const parts = [SERVER_SAYS[seen.state] ?? '알 수 없음'];
  if (seen.handoffs?.length) parts.push(`도는 하달 ${seen.handoffs.map((h) => h.handoff).join(', ')}`);
  return parts.join(' · ') + (seen.why ? `\n${seen.why}` : '');
}
function showServer(kind, says) {
  $('sv-state').hidden = says === '';
  $('sv-state').className = `card ${kind}`;
  $('sv-state').textContent = says;
}
async function loadServer() {
  const seq = ++serverSeq;
  const remote = await T.remote.get();
  if (seq !== serverSeq) return;
  // 저장한 곳이 다른 컴퓨터일 때만 보인다
  $('sv-box').hidden = remote.name === '';
  $('sv-name').textContent = remote.name;
  $('sv-check').disabled = false;
  showServer('muted', '');
}
$('sv-check').addEventListener('click', async () => {
  const seq = ++serverSeq;
  $('sv-check').disabled = true;
  showServer('muted', '확인 중…');
  const seen = await T.server.check();
  // 확인하는 동안 다른 컴퓨터로 바꿨거나 화면을 다시 열었다
  if (seq !== serverSeq) return;
  if (!seen) { await loadServer(); return; }
  $('sv-check').disabled = false;
  showServer({ ok: 'ok', off: 'muted' }[seen.state] ?? 'bad', serverLine(seen));
});
T.onSettingsTab(loadServer);
loadServer();
