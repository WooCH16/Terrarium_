// 업데이트 뒤 첫 코디네이터 시작: 지난 버전의 통과 기록이면 사전 점검을 스스로 다시 돌린다.
// 한 번도 통과하지 않았으면 돌리지 않는다(처음 설정은 사람이 키를 넣고 [사전 점검]을 누른다).
import { preflightRecord, preflightState } from './prefs.mjs';

const WHERE = '오른쪽 위 톱니 → [설정 열기]의 계정 탭에서 [사전 점검]으로 확인하세요.';

// run(): [사전 점검] 단추와 같은 점검 → { ok: true, report } | { ok: false, error }
// 돌려주는 함수는 계속해도 되면 null, 아니면 터미널에 보일 이유를 준다.
export function createRecheck({ version, read, write, run, notify }) {
  let pending = null;
  async function check() {
    const r = await run();
    // 점검을 돌리지 못했으면 적지 않는다: 다음 시작에 다시 한다.
    if (!r.ok) return `업데이트 뒤 사전 점검을 하지 못했습니다: ${r.error}`;
    write(preflightRecord(r.report.ok === true, version));
    if (r.report.ok === true) return null;
    const failed = (r.report.checks ?? []).filter((c) => !c.ok && c.required !== false).map((c) => `- ${c.label}${c.fix ? ` — ${c.fix}` : ''}`);
    return ['업데이트 뒤 사전 점검에 실패했습니다.', ...failed, WHERE].join('\r\n');
  }
  return async () => {
    if (!pending && preflightState(read(), version) !== 'stale') return null;
    notify();
    pending ??= check().finally(() => { pending = null; });
    return pending;
  };
}
