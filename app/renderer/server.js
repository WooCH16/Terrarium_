// 설정의 오퍼레이터 서버(docs/plans/plan-operator-server.md). app.js 다음에 읽힌다: $·el·T·ask를 쓴다. 바꾸면 바로 적용된다([저장]과 상관없다).
const SERVER_SAYS = { ok: '켜짐', started: '켜짐(방금 띄움)', hung: '답하지 않음', failed: '띄우지 못함', unreachable: '컴퓨터에 닿지 못함', refused: '막힘' };
let serverSeq = 0;

const clock = (ms) => new Date(ms).toLocaleTimeString('ko-KR', { hour: '2-digit', minute: '2-digit' });
function serverLine(st) {
  if (!st.on) return '꺼짐. 하달할 때마다 프로그램이 잠깐 떴다 끝납니다.';
  if (st.at === null) return '확인 중…';
  const seen = st.seen;
  const parts = [SERVER_SAYS[seen.state] ?? '알 수 없음', `마지막 확인 ${clock(st.at)}`];
  if (seen.handoffs) parts.push(seen.handoffs.length ? `도는 하달 ${seen.handoffs.map((h) => h.handoff).join(', ')}` : '도는 하달 없음');
  if (st.checking) parts.push('확인 중…');
  else if (st.stopped) parts.push('다시 확인하지 않음. [지금 확인]을 누르세요');
  else if (seen.state !== 'ok' && seen.state !== 'started') parts.push(`${clock(st.next)}에 다시 확인`);
  return parts.join(' · ') + (seen.why ? `\n${seen.why}` : '');
}
function showServer(st) {
  const bad = st.on && st.at !== null && !['ok', 'started'].includes(st.seen.state);
  $('sv-on').checked = st.on;
  $('sv-check').disabled = !st.on || st.checking;
  $('sv-state').className = `card ${bad ? 'bad' : st.on && st.at !== null ? 'ok' : 'muted'}`;
  $('sv-state').textContent = serverLine(st);
}
async function loadServer() {
  const seq = ++serverSeq;
  const remote = await T.remote.get();
  if (!remote.supported || seq !== serverSeq) return; // Electron 판에는 없다(원격 칸이 통째로 숨는다)
  // 저장한 곳이 다른 컴퓨터일 때만 보인다
  $('sv-box').hidden = remote.name === '';
  $('sv-name').textContent = remote.name;
  const st = await T.server.get();
  if (seq === serverSeq) showServer(st);
}
$('sv-on').addEventListener('change', async (e) => {
  const on = e.target.checked;
  $('sv-on').disabled = true;
  if (!on) { $('sv-state').className = 'card muted'; $('sv-state').textContent = '끄는 중… 도는 하달은 끝까지 돕니다.'; }
  const r = await T.server.set(on);
  $('sv-on').disabled = false;
  if (!r.ok) alert(r.error);
  await loadServer();
  if (r.warning) $('sv-state').textContent += `\n${r.warning}`;
});
$('sv-check').addEventListener('click', async () => showServer(await T.server.check()));
T.server.onStatus(showServer);
T.onSettingsTab(loadServer);
loadServer();
