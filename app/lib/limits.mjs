// 관제탑의 한도 창: 연결된 계정마다 읽을 수 있는 한도만 보이고, 읽을 길이 없으면 그렇다고 적는다.
// - Claude(코디네이터): statusline의 5시간·주간 한도와 컨텍스트(구독 계정에서, 첫 답 뒤에만 옴)
// - GitHub: `gh api rate_limit`의 REST API 남은 횟수
// - Pi(anthropic, meta): `pi auth check --json`의 연결 상태. Pi는 한도를 알려 주지 않는다
// - Antigravity(gemini 워커)의 Pi용 Gemini API 키·Jev 키: 보관 여부. 두 API 모두 남은 한도를 묻는 길이 없다(Jev는 429로만 알림)
// - 실행 폴더가 agy면 Antigravity 줄은 `agy usage`의 남은 비율(모델 호출 없음). 막대는 Claude처럼 쓴 양이다.
// 값은 모두 읽기만 한 것이다. 키 값은 다루지 않는다(있음/없음만).
//
// 줄마다 한 줄 요약(위쪽 단추, 간략 탭)용 값이 붙는다: icon(아이콘 이름), chip(위쪽 한 줄에 넣을지),
// pct(대표 %: 컨텍스트를 뺀 창 중 가장 높은 값, 없으면 null), remain(그 창의 초기화까지 남은 시간),
// brief(대표 %가 없을 때 오른쪽에 보일 짧은 이유).

const hm = (sec) => { const d = new Date(sec * 1000); return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`; };
const md = (sec) => { const d = new Date(sec * 1000); return `${d.getMonth() + 1}/${d.getDate()} ${hm(sec)}`; };
const NO_LIMIT = '제공사가 남은 한도를 알려 주지 않습니다';

// 초기화까지 남은 시간: "3일 11시간", "5시간 9분", "7분". 지났거나 모르면 ''.
export function remainText(atMs, now) {
  if (!Number.isFinite(atMs)) return '';
  const left = atMs - now;
  if (left <= 0) return '';
  const d = Math.floor(left / 86400000);
  const h = Math.floor((left % 86400000) / 3600000);
  const m = Math.floor((left % 3600000) / 60000);
  if (d > 0) return h > 0 ? `${d}일 ${h}시간` : `${d}일`;
  if (h > 0) return `${h}시간 ${m}분`;
  return m > 0 ? `${m}분` : '';
}

// 막대 하나. at: 초기화 시각(밀리초) 또는 null.
const meter = (label, pct, sub, color, at, now, extra = {}) => ({ label, pct, sub, color, at, remain: remainText(at, now), ...extra });

const primary = (meters) => meters.filter((m) => m.kind !== 'context').reduce((a, m) => (!a || m.pct > a.pct ? m : a), null);
const quiet = (state) => (state === '연결됨' || state === '키 있음' ? '한도를 알려 주지 않음' : state);
function summarize(row, { icon, chip = false, brief }) {
  const p = primary(row.meters);
  return { ...row, icon, chip, pct: p ? p.pct : null, remain: p ? p.remain : '', brief: p ? '' : brief };
}

// status: coordinator-status.json 내용 | null
// gh: { limit, remaining, reset } | null(못 읽음)
// pi: { anthropic, meta } 각 { status: 'ready'|'not_ready'|'invalid', authType } | null
// keys: { TYPESAFE_API_KEY: bool, GEMINI_API_KEY: bool }
// agy: null(실행 폴더가 agy가 아님) | { rows: [{ window: 'Five Hour'|'Weekly', remaining, resetsAt }] | null(못 읽음) }
const AGY_WINDOWS = [['Five Hour', '5시간 한도', '#f07a73', hm], ['Weekly', '주간 한도', '#f4d58d', md]];
// 초기화 시각은 앞으로 올 때만 적는다(쓰지 않은 창은 1970년 값을 낸다).
function agyRow(rows, now) {
  const meters = AGY_WINDOWS.flatMap(([window, label, color, when]) => {
    const r = rows?.find((x) => x.window === window);
    if (!r) return [];
    const at = Date.parse(r.resetsAt ?? '');
    const future = at > now;
    return [meter(label, Math.max(0, Math.min(100, 100 - r.remaining)), future ? `resets ${when(at / 1000)}` : '', color, future ? at : null, now)];
  });
  const state = meters.length ? '연결됨' : '모름';
  return summarize({ name: 'Antigravity', role: 'Gemini 모델 (agy)', state, meters, note: meters.length ? '' : 'agy 한도를 읽지 못했습니다. agy를 한 번 열어 로그인하세요' }, { icon: 'gemini', chip: true, brief: quiet(state) });
}

export function buildLimits({ status = null, gh = null, pi = {}, keys = {}, agy = null, now = Date.now() } = {}) {
  const rows = [];

  const cm = [];
  if (status?.fiveHour) cm.push(meter('5시간 한도', status.fiveHour.pct, status.fiveHour.resetsAt ? `resets ${hm(status.fiveHour.resetsAt)}` : '', '#f07a73', status.fiveHour.resetsAt ? status.fiveHour.resetsAt * 1000 : null, now));
  if (status?.sevenDay) cm.push(meter('주간 한도', status.sevenDay.pct, status.sevenDay.resetsAt ? `resets ${md(status.sevenDay.resetsAt)}` : '', '#f4d58d', status.sevenDay.resetsAt ? status.sevenDay.resetsAt * 1000 : null, now));
  if (typeof status?.context === 'number') cm.push(meter('코디네이터 컨텍스트', status.context, '/compact로 줄임', '#6cb6ff', null, now, { kind: 'context' }));
  rows.push(summarize({
    name: 'Claude', role: '코디네이터·오퍼레이터', state: status ? '연결됨' : '모름', meters: cm,
    note: cm.length ? (status.fiveHour || status.sevenDay ? '' : '한도 막대는 claude.ai Pro·Max 구독 로그인에서만 옵니다') : '코디네이터가 첫 답을 하면 보입니다',
  }, { icon: 'claude', chip: true, brief: status ? '구독 한도 없음' : '첫 답 뒤 표시' }));

  if (gh && Number.isFinite(gh.limit) && gh.limit > 0) {
    const used = Math.max(0, Math.min(100, Math.round(((gh.limit - gh.remaining) / gh.limit) * 100)));
    rows.push(summarize({ name: 'GitHub', role: '이슈·PR(gh)', state: '연결됨', meters: [meter(`API ${gh.remaining}/${gh.limit} 남음`, used, gh.reset ? `resets ${hm(gh.reset)}` : '', '#a8a59c', gh.reset ? gh.reset * 1000 : null, now)], note: '' }, { icon: 'github', brief: '연결됨' }));
  } else {
    rows.push(summarize({ name: 'GitHub', role: '이슈·PR(gh)', state: '모름', meters: [], note: 'gh 로그인을 확인하지 못했습니다(설정 → 계정)' }, { icon: 'github', brief: '모름' }));
  }

  const piRow = (key, name, role) => {
    const p = pi?.[key];
    const state = p?.status === 'ready' ? '연결됨' : p?.status ? '연결 안 됨' : '모름';
    const extra = key === 'anthropic' && p?.authType === 'oauth' ? '. Claude 구독 로그인이라 같은 계정이면 위 Claude 한도를 함께 씁니다' : '';
    rows.push(summarize({ name, role, state, meters: [], note: state === '연결됨' ? `${NO_LIMIT}${extra}` : state === '모름' ? 'pi 연결 상태를 확인하지 못했습니다' : 'pi 로그인 필요(설정 → 계정)' }, { icon: 'pi', brief: quiet(state) }));
  };
  piRow('anthropic', 'Pi · Anthropic', 'claude 워커');
  piRow('meta', 'Pi · Meta', 'muse 워커');

  if (agy) rows.push(agyRow(agy.rows, now));
  else {
    const state = keys.GEMINI_API_KEY ? '키 있음' : '키 없음';
    rows.push(summarize({ name: 'Antigravity', role: 'Gemini API 키 (Pi)', state, meters: [], note: keys.GEMINI_API_KEY ? NO_LIMIT : '설정 → 계정에서 키를 넣습니다' }, { icon: 'gemini', brief: quiet(state) }));
  }
  const jev = keys.TYPESAFE_API_KEY ? '키 있음' : '키 없음';
  rows.push(summarize({ name: 'Jev(TypeSafe)', role: '리뷰어·라우팅', state: jev, meters: [], note: keys.TYPESAFE_API_KEY ? `${NO_LIMIT}(넘으면 429로 알림)` : '설정 → 계정에서 키를 넣습니다' }, { icon: 'jev', brief: quiet(jev) }));

  return rows;
}
