// 설정의 코디네이터·오퍼레이터·워커 탭(docs/plans/plan-multi-model.md). 고른 실행 폴더에만 적용되고 [저장] 때 적는다.
// app.js보다 먼저 읽힌다: 여기서는 이름만 만들고, app.js의 $·el·T·markDirty는 불릴 때 쓴다.
const MODEL_ROLES = ['coordinator', 'operator', 'worker'];
const MODEL_ICONS = { claude: 'claude', gemini: 'antigravity', muse: 'meta' }; // 없는 회사는 글자로
const MODEL_DEFAULT = { coordinator: '기본값 (Claude Code가 정한 모델)', operator: '기본값 (작업은 최신 Sonnet, 조사는 Claude Code가 정한 모델)' };
let modelSeq = 0;
let modelState = null; // 마지막으로 읽은 것
let modelPick = null; // { coordinator, operator, workers }. workers는 { 회사: [모든 일] 또는 [쉬운 일, 어려운 일] }, null이면 기본값
let modelSaved = 'null';
const modelOpen = new Set(); // 펼친 줄
let modelQuery = ''; // OpenCode 검색창에 친 것. 다시 그려도 남는다

const modelsDirty = () => JSON.stringify(modelPick) !== modelSaved;
/** 화면의 모양을 파일의 모양으로 */
function modelsToSave() {
  const slots = (ids) => (ids.length === 1 ? { 모두: ids[0] } : { 쉬움: ids[0], 어려움: ids[1] });
  const { coordinator, operator, workers } = modelPick;
  return { coordinator, operator, workers: workers && Object.fromEntries(Object.entries(workers).filter(([, ids]) => ids.length).map(([c, ids]) => [c, slots(ids)])) };
}
const slotsToIds = (s) => (s.모두 ? [s.모두] : [s.쉬움, s.어려움]);
const workersRead = () => Object.fromEntries(Object.entries(modelState.workers).map(([c, s]) => [c, slotsToIds(s)]));
/** 고르기 전에는 연결된 회사의 기본 모델만 켜진 것으로 보인다. 고른 뒤에는 연결 전이어도 고른 그대로다. */
const workersNow = () => modelPick.workers ?? Object.fromEntries(Object.entries(workersRead()).filter(([id]) => !companyOf(id)?.why));
const companyOf = (id) => modelState.companies.find((c) => c.id === id);
const modelLabel = (company, id) => companyOf(company)?.models.find((m) => m.id === id)?.label ?? id;

async function loadModels() {
  const seq = ++modelSeq;
  const run = currentRun;
  modelState = null;
  modelPick = null;
  modelQuery = '';
  modelSaved = 'null';
  drawModels(run ? '모델 목록을 읽는 중…' : '실행 폴더를 고르세요.');
  markDirty();
  const st = await T.models.get(run);
  if (seq !== modelSeq) return;
  if (!run) return;
  if (st.error) { drawModels(st.error, true); return; }
  modelState = st;
  modelPick = { coordinator: st.coordinator ?? null, operator: st.operator ?? null, workers: null };
  if (st.chosen) modelPick.workers = workersRead();
  modelSaved = JSON.stringify(modelPick);
  drawModels();
  drawUsed();
  markDirty();
}
/** 에이전트 탭의 "워커 모델": 이 실행 폴더에서 실제로 쓰는 것. 읽기 전에는 하네스 기본값이 보인다. */
function drawUsed() {
  if (!modelState) return;
  const viaPi = (c) => c !== 'claude' && !(c === 'gemini' && companyOf(c).route.startsWith('agy'));
  for (const [id, mine] of [['claude', (c) => c === 'claude'], ['pi', viaPi]]) {
    const used = Object.entries(modelState.workers).filter(([c]) => mine(c)).flatMap(([, s]) => slotsToIds(s));
    const box = $(`ag-${id}`);
    box.querySelector('.models').textContent = [...new Set(used)].join(', ') || '없음';
    box.querySelector('.models-from').textContent = '(이 실행 폴더에서 쓰는 것. 워커 탭에서 바꿈)';
  }
}

/** note가 있으면 목록 대신 그 글만 보인다. broken이면 파일을 지우고 기본값으로 돌리는 단추를 둔다. */
function drawModels(note, broken = false) {
  for (const role of MODEL_ROLES) {
    const tab = $(`tab-${role}`);
    tab.querySelector('.mo-scope').textContent = currentRun ? `실행 폴더 "${currentRun.split('/').pop()}"에만 적용` : '';
    const list = tab.querySelector('.mo-list');
    if (note) {
      const row = el('div', `mo-note ${broken ? 'bad' : 'muted'}`, note);
      if (broken) row.append(modelReset('모델 선택을 모두 기본값으로 되돌리기', { coordinator: null, operator: null, workers: null }));
      list.replaceChildren(row);
      continue;
    }
    const focused = list.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    list.replaceChildren(...modelState.companies.map((c) => companyRow(role, c)));
    if (focused) list.querySelector(`[data-key="${CSS.escape(focused)}"]`)?.focus();
    tab.querySelector('.mo-busy').hidden = !modelState.busy;
  }
  $('mo-reset').hidden = Boolean(note) || !modelPick.workers;
}
/** 고장 난 파일은 화면에 고를 것이 없으므로 묻고 바로 지운다. */
function modelReset(text, pick) {
  const b = el('button', 'small', text);
  b.addEventListener('click', async () => {
    if (!(await ask('모델 선택을 기본값으로 되돌릴까요?', '이 실행 폴더의 models.local.json을 지웁니다.', '되돌리기'))) return;
    const r = await T.models.set(currentRun, pick);
    if (r.ok) await loadModels(); else alert(r.error);
  });
  return b;
}
function changeModels(change) {
  change();
  drawModels();
  markDirty();
}

function companyRow(role, c) {
  const closed = role !== 'worker' && !c.upper.includes(role);
  const first = role !== 'worker' && !closed ? c.upperWhy : null; // 윗 역할만의 조건
  const why = closed ? '아직 이 역할로는 쓸 수 없습니다' : first ?? c.why;
  const mark = el('span', 'agent-mark', MODEL_ICONS[c.id] ? undefined : c.name.replace(/[^A-Z]/g, ''));
  if (MODEL_ICONS[c.id]) { const img = el('img', 'logo'); img.src = `icons/${MODEL_ICONS[c.id]}.svg`; img.alt = ''; mark.append(img); }
  const name = el('span', 'agent-name');
  name.append(el('b', '', c.name));
  if (role === 'worker' && c.route) name.append(el('span', 'muted mo-route', c.route));
  const connect = () => {
    const tab = first ? 'agents' : c.tab;
    const go = el('button', 'small', tab === 'agents' ? '에이전트에서 보기' : '계정에서 연결');
    go.addEventListener('click', () => showTab(tab));
    return go;
  };
  // 윗 역할은 대신할 회사가 없으므로 연결한 뒤에만 고른다
  if (why && (closed || role !== 'worker' || !c.models.length)) {
    const row = el('div', 'agent mo-off');
    row.dataset.company = c.id;
    row.append(mark, name, el('span', 'muted', why), el('span', 'state', '비활성화'));
    if (!closed) row.append(connect());
    return row;
  }
  const box = el('details', `agent ${why ? 'mo-wait' : ''}`);
  box.dataset.company = c.id;
  const key = `${role}/${c.id}`;
  box.open = modelOpen.has(key);
  box.addEventListener('toggle', () => { if (box.open) modelOpen.add(key); else modelOpen.delete(key); });
  const picked = role === 'worker' ? null : modelPick[role];
  const mine = companyOfModel(picked) === c.id;
  const used = role === 'worker' ? (workersNow()[c.id] ?? []).length : Number(mine);
  const summary = el('summary');
  const state = why ? el('span', 'state', `비활성화 · ${why}${used ? ` · ${used}개 골라 둠` : ''}`) : el('span', `state ${used ? 'ok' : ''}`, role === 'worker' ? (used ? `연결됨 · ${used}개 사용 중` : '연결됨 · 사용 안 함') : !mine ? '연결됨 · 사용 안 함' : `연결됨 · ${picked ? modelLabel(c.id, picked) : '기본값'}`);
  summary.append(mark, name, state);
  const body = el('div', 'agent-body mo-models');
  if (why) {
    const note = el('div', 'mo-note', '미리 골라 두면 연결한 뒤의 하달부터 씁니다. 그전에는 체크해 둔 다른 회사가 대신합니다.');
    note.append(connect());
    body.append(note);
  }
  body.append(...(role === 'worker' ? workerModels(c) : roleModels(role, c)));
  box.append(summary, body);
  return box;
}
function modelLine(key, label, checked, { disabled = false, note = '' } = {}, onChange) {
  const line = el('label', 'mo-model');
  const input = el('input');
  input.type = 'checkbox';
  input.checked = checked;
  input.disabled = disabled;
  input.dataset.key = key;
  input.addEventListener('change', () => changeModels(() => onChange(input.checked)));
  line.append(input, el('span', '', label));
  if (note) line.append(el('span', 'pill', note));
  return line;
}
/** 이 모델의 회사. 고르지 않았으면(기본값) Claude다. */
const companyOfModel = (id) => (id?.startsWith('gemini-') ? 'gemini' : null) ?? ({ meta: 'muse', 'opencode-go': 'opencode', google: 'gemini' })[id?.includes('/') ? id.split('/')[0] : ''] ?? 'claude';
/** 코디네이터를 띄우는 도구. 같은 도구의 모델끼리는 대화가 이어진다. */
const toolOfModel = (id) => ({ claude: 'claude', gemini: 'agy' })[companyOfModel(id)] ?? 'pi';
/** 코디네이터·오퍼레이터: 하나만. 다른 것을 체크하면 앞의 것이 풀리고, 풀면 기본값이다. */
function roleModels(role, c) {
  const now = modelPick[role];
  const models = now && companyOfModel(now) === c.id && !c.models.some((m) => m.id === now) ? [...c.models, { id: now, label: now }] : c.models;
  const lines = models.map((m) => modelLine(`${role}/${m.id}`, m.label, now === m.id, {}, (on) => { modelPick[role] = on ? m.id : null; }));
  if (c.id === 'claude') lines.unshift(modelLine(`${role}/default`, MODEL_DEFAULT[role], !now, { disabled: !now }, () => { modelPick[role] = null; }));
  if (c.id === 'opencode') lines.unshift(modelSearch(c, lines.slice(), role));
  return lines;
}
/** 워커: 회사마다 둘까지. 하나면 모든 일, 둘이면 쉬운 일과 어려운 일. */
function workerModels(c) {
  const ids = workersNow()[c.id] ?? [];
  const set = (next) => { modelPick.workers = { ...workersNow(), [c.id]: next }; };
  const note = (id) => (!ids.includes(id) ? '' : ids.length === 1 ? '모든 일' : ids[0] === ids[1] ? '모든 일' : id === ids[0] ? '쉬운 일' : '어려운 일');
  const lines = c.models.map((m) => modelLine(`worker/${m.id}`, m.label, ids.includes(m.id), { disabled: ids.length === 2 && !ids.includes(m.id), note: note(m.id) },
    (on) => set(on ? [...ids, m.id] : ids.filter((x) => x !== m.id))));
  if (c.id === 'opencode') lines.unshift(modelSearch(c, lines.slice()));
  if (ids.length === 2) {
    const swap = el('button', 'small', '쉬운 일 ↔ 어려운 일 바꾸기');
    swap.dataset.key = `worker/${c.id}/swap`;
    swap.addEventListener('click', () => changeModels(() => set([ids[1], ids[0]])));
    lines.push(swap);
  }
  return lines;
}

/** 목록이 긴 회사의 검색창. 띄어 쓴 낱말이 모두 든 모델만 남기고, 체크한 것은 늘 보인다. 고른 것은 바꾸지 않는다. */
function modelSearch(c, lines, role = 'worker') {
  const row = el('div', 'mo-search');
  const input = el('input');
  input.type = 'search';
  input.placeholder = '모델 이름으로 찾기 (예: kimi)';
  input.setAttribute('aria-label', `${c.name} 모델 찾기`);
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.value = modelQuery;
  input.dataset.key = `${role}/${c.id}/search`;
  const count = el('span', 'muted');
  count.setAttribute('role', 'status');
  const filter = () => {
    const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    let found = 0;
    for (const line of lines) {
      const hit = words.every((w) => line.textContent.toLowerCase().includes(w));
      if (hit) found += 1;
      line.hidden = !hit && !line.querySelector('input').checked;
    }
    count.textContent = !words.length ? `모두 ${lines.length}개` : found ? `${found}개 찾음` : '맞는 모델이 없습니다';
  };
  input.addEventListener('input', () => { modelQuery = input.value; filter(); });
  filter();
  row.append(input, count);
  return row;
}

/** [저장] 창에 보일 줄 */
function modelChanges() {
  if (!modelsDirty()) return [];
  const before = JSON.parse(modelSaved);
  const out = [];
  if (modelPick.coordinator !== before.coordinator) out.push(`코디네이터 모델: ${modelPick.coordinator ? modelLabel(companyOfModel(modelPick.coordinator), modelPick.coordinator) : '기본값'} (코디네이터 터미널이 다시 뜹니다. ${toolOfModel(modelPick.coordinator) === toolOfModel(before.coordinator) ? '대화는 이어집니다' : '도구가 달라 지금 대화는 이어지지 않고, 그 도구의 지난 대화가 있으면 그것을 엽니다'})`);
  if (modelPick.operator !== before.operator) out.push(`오퍼레이터 모델: ${modelPick.operator ? modelLabel(companyOfModel(modelPick.operator), modelPick.operator) : '기본값'} (다음 하달부터${companyOfModel(modelPick.operator) === 'claude' ? '' : '. 조사는 Claude로 합니다'})`);
  if (JSON.stringify(modelPick.workers) !== JSON.stringify(before.workers)) {
    if (!modelPick.workers) out.push('워커 모델: 기본값 (다음 하달부터)');
    else {
      const on = modelState.companies.filter((c) => modelPick.workers[c.id]?.length);
      const off = modelState.companies.filter((c) => !on.includes(c));
      out.push(`워커 모델: ${on.map((c) => `${c.name}(${[...new Set(modelPick.workers[c.id])].map((id) => modelLabel(c.id, id)).join(', ')})`).join(', ') || '없음'} (다음 하달부터)`);
      const wait = on.filter((c) => c.why);
      if (wait.length === on.length) out.push('주의: 고른 회사가 모두 아직 연결되지 않아, 연결하기 전에는 하달이 돌지 않습니다.');
      else if (wait.length) out.push(`아직 연결 안 됨: ${wait.map((c) => c.name).join(', ')} (연결하기 전에는 다른 회사가 대신합니다)`);
      if (off.length) out.push(`워커로 쓰지 않음: ${off.map((c) => c.name).join(', ')}`);
      if (on.length === 1 && on[0].id === 'muse') out.push('주의: Meta만 켜면 "공개 가능: 예"가 없는 이슈를 맡을 워커가 없습니다.');
    }
  }
  return out;
}
/** 저장하지 못했으면 이유, 했으면 null */
async function saveModels() {
  if (!modelsDirty()) return null;
  const r = await T.models.set(currentRun, modelsToSave());
  if (!r.ok) return r.error;
  modelSaved = JSON.stringify(modelPick);
  return null;
}
