// 렌더러: window.terrarium(preload)만 쓴다. 바깥에서 온 글은 textContent로만 넣는다(innerHTML 없음).
const T = window.terrarium;
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e; };
let currentRun = '';
// [저장]을 눌러야 적용되는 값: 실행 폴더 선택, API 키, 지정 저장소, Gemini 워커. 그 전에는 화면에만 있다.
let savedRun = '';
let savedRepo = '';
const keyInputs = new Map();
let savedGemini = 'pi'; // 고른 실행 폴더에 저장돼 있는 Gemini 워커
let savedComputers = '[]';
let savedRemote = ''; // 오퍼레이터를 돌릴 컴퓨터 이름. 비었으면 이 PC
const geminiChoice = () => document.querySelector('[name=gm-cli]:checked').value;
const geminiPick = (cli) => { document.querySelector(`[name=gm-cli][value=${cli}]`).checked = true; };
function isDirty() {
  return currentRun !== savedRun || $('pf-repo').value.trim() !== savedRepo || geminiChoice() !== savedGemini || JSON.stringify(computerRows()) !== savedComputers || $('rm-where').value !== savedRemote || $('rm-token').value !== '' || modelsDirty() || [...keyInputs.values()].some((i) => i.value !== '');
}
function markDirty() { $('dirty').hidden = !isDirty(); }

// ---- 탭 ---- (관제탑 메뉴 [설정]이 어느 탭으로 열지 정한다)
function showTab(tab) {
  const b = document.querySelector(`[data-tab="${tab}"]`);
  if (!b) return;
  for (const x of document.querySelectorAll('[data-tab]')) x.setAttribute('aria-selected', String(x === b));
  for (const s of document.querySelectorAll('.tab')) s.classList.toggle('active', s.id === `tab-${tab}`);
  $('crumb').textContent = b.textContent.trim();
  $('crumb').closest('.body').querySelector('main').scrollTop = 0;
  if (tab === 'progress') refreshProgress();
  if (tab === 'agents') loadAgents();
  if (tab === 'accounts') loadAccounts();
}
for (const b of document.querySelectorAll('[data-tab]')) b.addEventListener('click', () => showTab(b.dataset.tab));

// ---- 설정 검색 ---- 왼쪽 메뉴를 그 화면에 있는 글로 좁힌다. Enter는 첫 번째 것을 연다.
const navTabs = () => [...document.querySelectorAll('[data-tab]')];
function searchNav() {
  const q = $('nav-search').value.trim().toLowerCase();
  for (const b of navTabs()) b.hidden = q !== '' && !`${b.textContent} ${$(`tab-${b.dataset.tab}`).textContent}`.toLowerCase().includes(q);
  for (const g of document.querySelectorAll('.nav-group')) g.hidden = q !== '';
}
$('nav-search').addEventListener('input', searchNav);
$('nav-search').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') { const first = navTabs().find((b) => !b.hidden); if (first) showTab(first.dataset.tab); }
  // Esc는 먼저 검색어를 지운다(화면을 닫는 Esc와 겹치지 않게).
  if (e.key === 'Escape' && e.target.value !== '') { e.stopPropagation(); e.target.value = ''; searchNav(); }
});

// ---- 에이전트 ---- 이 컴퓨터에서 찾은 것만 감지됨으로 센다.
let agentSeq = 0;
async function loadAgents() {
  const seq = ++agentSeq;
  const r = await T.agents();
  if (seq !== agentSeq) return;
  for (const a of r.agents) {
    const box = $(`ag-${a.id}`);
    const state = box.querySelector('.state');
    state.textContent = a.found ? '감지됨' : '없음';
    state.className = `state ${a.found ? 'ok' : 'bad'}`;
    box.querySelector('.path').textContent = a.path ?? '이 컴퓨터에서 찾지 못했습니다';
    const models = box.querySelector('.models');
    if (models) models.textContent = a.models.join(', ') || '—';
  }
  $('ag-count').textContent = `${r.agents.filter((a) => a.found).length}개 감지됨`;
  $('ag-tools').replaceChildren(...r.tools.map((t) => el('code', '', t)));
  drawUsed();
}
$('ag-refresh').addEventListener('click', loadAgents);
// 관제탑에서 [설정]을 다시 누를 때마다 저장하지 않은 입력을 버리고 지금 값을 다시 읽는다.
T.onSettingsTab(async (msg) => {
  const { tab, project } = typeof msg === 'string' ? { tab: msg } : msg;
  await resetAll();
  showTab(tab);
  if (project) prefillInstall(project);
});

// 일반 프로젝트 폴더를 골랐을 때(설정의 열기… 또는 관제탑 오른쪽 패널의 폴더…): 설치 탭에 대상 프로젝트와 실행 폴더 이름을 채운다.
let pickedProject = ''; // 고르기만 하고 아직 설치하지 않은 폴더. 사전 점검이 이 폴더의 저장소를 찾는다
let filledName = ''; // 마지막으로 채워 준 이름. 직접 친 이름은 바꾸지 않는다
function prefillInstall(project) {
  $('in-project').value = pickedProject = project;
  const base = project.split('/').filter(Boolean).pop() ?? '';
  const name = base.replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^[^A-Za-z0-9]+/, '').slice(0, 60);
  if ([filledName, ''].includes($('in-name').value)) $('in-name').value = filledName = name ? `${name}-run` : '';
  const out = $('in-result');
  out.className = 'card muted';
  out.textContent = `대상 프로젝트로 ${project}를 채웠습니다. 지정 저장소와 실행 폴더 이름을 확인하고 [설치]를 누르세요.`;
  ($('in-repo').value ? $('in-run') : $('in-repo')).focus();
}

// ---- 실행 폴더 ----
async function loadRuns(select) {
  const { runs, current } = await T.listRuns();
  const s = $('run-select');
  s.replaceChildren(el('option', '', '(없음)'));
  s.firstChild.value = '';
  for (const r of runs) { const o = el('option', '', r.split('/').pop()); o.value = r; s.append(o); }
  if (select || savedRun !== (current ?? '')) pickedProject = '';
  savedRun = current ?? '';
  currentRun = select ?? savedRun;
  s.value = currentRun;
  markDirty();
  loadGemini();
  loadWorkerLimit();
  loadModels();
}
$('mo-reset').addEventListener('click', () => changeModels(() => { modelPick.workers = null; }));
// 실행 폴더를 바꾸면 코디네이터 터미널이 그 폴더로 다시 뜬다. 그래서 고르기만 하고 [저장] 때 적용한다.
$('run-select').addEventListener('change', (e) => { currentRun = e.target.value; pickedProject = ''; markDirty(); loadGemini(); loadWorkerLimit(); loadModels(); refreshProgress(); });
$('run-add').addEventListener('click', async () => { const r = await T.addRun(); if (r.ok) { await loadRuns(r.run); refreshProgress(); } else if (r.install) { showTab('install'); prefillInstall(r.install); } else if (r.error) alert(r.error); });

// ---- 동시 워커 수 (실행 폴더마다): 고르면 바로 저장한다. 기본은 자동 ----
let wlSeq = 0;
async function loadWorkerLimit() {
  const seq = ++wlSeq;
  const run = currentRun;
  $('wl-scope').textContent = run ? `— 실행 폴더 "${run.split('/').pop()}"에만 적용` : '— 실행 폴더를 고르세요';
  $('wl-select').disabled = true;
  if (!run) { $('wl-state').textContent = '—'; return; }
  const st = await T.workerLimit(run);
  if (seq !== wlSeq) return;
  if (st.error) { $('wl-state').textContent = st.error; return; }
  $('wl-select').value = String(st.setting);
  $('wl-select').disabled = false;
  $('wl-state').textContent = st.text;
}
$('wl-select').addEventListener('change', async (e) => {
  const run = currentRun;
  e.target.disabled = true;
  const r = await T.setWorkerLimit(run, e.target.value);
  if (run === currentRun) await loadWorkerLimit(); // 저장하지 못했으면 저장돼 있는 값으로 되돌린다
  if (!r.ok && run === currentRun) $('wl-state').textContent = r.error;
});

// ---- Gemini 워커 (실행 폴더마다) ----
let geminiSeq = 0;
function geminiText(st) {
  if (st.error) return st.error;
  if (!st.installed) return `agy를 찾지 못했습니다. Antigravity CLI를 설치한 뒤 계정 탭에서 로그인하세요.${st.cli === 'agy' ? ' (지금은 켜짐: 다른 모델이 대신합니다)' : ''}`;
  const text = {
    off: st.verified === st.version ? `꺼짐 · 확인은 됨 (${st.version})` : '꺼짐',
    unverified: '켜짐 · 확인 필요',
    verified: `켜짐 · 확인됨 (${st.version})`,
    changed: `켜짐 · 버전이 바뀜 (${st.verified} → ${st.version}), 다시 확인하세요`,
  }[st.state];
  return `상태: ${text}${st.busy ? ' · 하달이 도는 중에는 확인할 수 없습니다' : ''}`;
}
// keep: 확인 뒤 다시 읽을 때처럼 고른 값을 그대로 둔다.
async function loadGemini({ keep = false } = {}) {
  const seq = ++geminiSeq;
  const run = currentRun;
  $('gm-scope').textContent = run ? `— 실행 폴더 "${run.split('/').pop()}"에만 적용` : '— 실행 폴더를 고르세요';
  if (!keep) { savedGemini = 'pi'; geminiPick('pi'); $('gm-result').hidden = true; $('gm-state').textContent = run ? '읽는 중…' : '—'; $('gm-box').disabled = true; markDirty(); }
  if (!run) return;
  const st = await T.gemini(run);
  if (seq !== geminiSeq) return;
  if (!keep && !st.error) { savedGemini = st.cli; geminiPick(st.cli); }
  $('gm-state').textContent = geminiText(st);
  // 설치가 안 돼 있어도 켜 둔 것은 Pi로 되돌릴 수 있어야 한다.
  $('gm-box').disabled = Boolean(st.error) || (!st.installed && st.cli !== 'agy');
  document.querySelector('[name=gm-cli][value=agy]').disabled = !st.installed;
  $('gm-verify').disabled = !st.installed || st.busy;
  markDirty();
}
for (const r of document.querySelectorAll('[name=gm-cli]')) r.addEventListener('change', markDirty);
$('gm-verify').addEventListener('click', async () => {
  const run = currentRun;
  const out = $('gm-result');
  $('gm-verify').disabled = true;
  out.hidden = false;
  out.className = 'card muted';
  out.textContent = '확인 중… agy를 두 번 부릅니다(1분쯤). 이 창을 닫아도 계속 돕니다.';
  const r = await T.verifyGemini(run);
  if (run !== currentRun) return;
  out.className = r.ok ? 'card ok' : 'card bad';
  out.textContent = r.output;
  await loadGemini({ keep: true });
});

// ---- 계정 ----
// 점검이 어느 저장소를 봤는지. 틀렸으면 여기서 알아볼 수 있어야 한다.
function recognizedCard(r) {
  const project = r.from === 'project';
  const card = el('div', 'recognized');
  const line = (label, value, cls) => { const d = el('div'); d.append(el('span', 'muted', `${label}: `), el('span', cls ?? '', value)); card.append(d); };
  if (r.name) line(project ? '프로젝트 폴더(아직 설치 안 함)' : '실행 폴더', r.name);
  line('이슈·기록 저장소', r.repo ?? (project ? '설치할 때 정합니다. 비우면 비공개로 새로 만듭니다' : '없음'), r.repo ? 'ok' : 'muted');
  line('프로젝트 저장소', r.target ?? (r.name ? 'GitHub에 연결 안 됨' : '실행 폴더를 고르면 찾습니다'), r.target ? 'ok' : 'muted');
  if (r.ignored) line('쓰지 않음', `입력란의 ${r.ignored}. 이 실행 폴더에는 다른 저장소가 적혀 있습니다`, 'warn');
  return card;
}
$('pf-run').addEventListener('click', async () => {
  const box = $('pf-result');
  box.className = 'card muted';
  box.textContent = '점검 중… (모델 계정 확인에 1분쯤 걸릴 수 있습니다)';
  const r = await T.preflight({ run: currentRun || undefined, project: pickedProject || undefined, repo: $('pf-repo').value.trim() || undefined });
  box.replaceChildren();
  box.className = 'card';
  if (!r.ok) { box.append(el('div', 'bad', r.error)); return; }
  const rep = r.report;
  const list = el('ul', 'checks');
  for (const c of rep.checks ?? []) {
    const li = el('li', c.ok ? 'ok' : c.required === false ? 'warn' : 'bad');
    li.append(el('span', 'mark', c.ok ? '통과' : c.required === false ? '경고' : '실패'), el('span', '', ` ${c.label}`));
    if (c.detail) li.append(el('span', 'muted', ` — ${c.detail}`));
    if (!c.ok && c.fix) li.append(el('div', 'fix', c.fix));
    list.append(li);
  }
  // agy는 확인한 버전·로그인에 따라 못 쓸 수 있어 모델 줄을 따로 보인다.
  for (const m of (rep.models ?? []).filter((x) => x.cli === 'agy')) {
    const li = el('li', m.ok ? 'ok' : 'bad');
    li.append(el('span', 'mark', m.ok ? '통과' : '실패'), el('span', '', ` ${m.model === 'gemini' ? 'Antigravity' : m.model} (agy)`), el('span', 'muted', ` — ${m.detail}`));
    list.append(li);
  }
  box.append(el('div', rep.ok ? 'ok' : 'bad', rep.ok ? '사전 점검 통과' : '사전 점검 실패: 아래 실패 항목을 고치세요'), ...(rep.recognized ? [recognizedCard(rep.recognized)] : []), list);
});
// 로그인 상태: 로그인 창이 닫히면 그 줄을 다시 읽는다. 앱을 다시 켜거나 새로 고치지 않아도 된다.
const ACCOUNTS = { claude: 'Claude Code', gh: 'GitHub', agy: 'Antigravity', 'pi-meta': 'Meta', pi: 'Pi' };
const accountState = {}; // 마지막으로 읽은 것. 읽는 중이면 null
const accountSeq = {};
const loginOpen = new Set();
function drawAccount(id) {
  const row = document.querySelector(`[data-account="${id}"]`);
  const a = accountState[id];
  const open = loginOpen.has(id);
  const pi = id === 'pi';
  const label = row.querySelector('.state');
  label.className = `state ${open || !a ? '' : a.ok ? 'ok' : 'bad'}`;
  label.textContent = open ? (pi ? '설치 창이 열려 있습니다' : '로그인 창이 열려 있습니다')
    : !a ? '확인 중…'
      : pi ? (a.ok ? '설치됨' : '설치 안 됨')
        : a.ok ? `연결됨${a.name ? ` · ${a.name}` : ''}`
          : !a.installed ? (id === 'pi-meta' ? '로그인 안 됨 · Pi부터 설치합니다' : '프로그램이 설치되지 않음')
            : a.why ?? '로그인 안 됨';
  for (const b of document.querySelectorAll(`[data-login="${id}"]`)) b.disabled = open;
  const button = row.querySelector('button');
  button.hidden = pi && Boolean(a?.ok);
  if (!pi) button.textContent = a?.ok ? '다시 로그인' : '로그인';
}
async function loadAccounts(ids = Object.keys(ACCOUNTS)) {
  const mine = Object.fromEntries(ids.map((id) => [id, accountSeq[id] = (accountSeq[id] ?? 0) + 1]));
  for (const id of ids) { accountState[id] = null; drawAccount(id); }
  const r = await T.accounts(ids).catch(() => ({}));
  for (const id of ids) {
    if (mine[id] !== accountSeq[id]) continue; // 그 사이 다시 읽었다
    accountState[id] = r[id] ?? { installed: true, ok: false, why: '확인하지 못함' };
    drawAccount(id);
  }
}
async function openLogin(id) {
  if (loginOpen.has(id)) return;
  loginOpen.add(id);
  drawAccount(id);
  const r = await T.openLogin(id).catch((e) => ({ error: e.message }));
  loginOpen.delete(id);
  if (r.error) alert(r.error);
  await loadAccounts(id === 'pi-meta' ? ['pi-meta', 'pi'] : [id]);
  if (id === 'pi') loadAccounts(['pi-meta']);
  if (document.querySelector('#tab-agents.active')) loadAgents();
  if (!modelsDirty()) loadModels(); // 모델 탭의 연결 상태. 저장하지 않은 고르기가 있으면 두고 나중에 읽는다
}
for (const b of document.querySelectorAll('[data-login]')) b.addEventListener('click', () => openLogin(b.dataset.login));
$('ac-refresh').addEventListener('click', () => loadAccounts());
// 로그인을 브라우저나 다른 창에서 마치고 돌아온 때
window.addEventListener('focus', () => { if (document.querySelector('#tab-accounts.active') && Object.values(accountState).every(Boolean)) loadAccounts(); });

// 새로 고침 단추를 누르면 화살표가 한 바퀴 돈다.
for (const b of document.querySelectorAll('button.refresh')) {
  b.addEventListener('click', () => {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    b.querySelector('.ico').animate([{ transform: 'rotate(0deg)' }, { transform: 'rotate(360deg)' }], { duration: 700, easing: 'ease-in-out' });
  });
}

async function loadKeys() {
  const s = await T.keyStatus();
  const box = $('keys');
  box.replaceChildren();
  if (!s.encryption) box.append(el('div', 'bad', '이 컴퓨터에서 암호화 저장소를 쓸 수 없어 키를 보관할 수 없습니다.'));
  keyInputs.clear();
  for (const name of s.names) {
    const row = el('div', 'row key');
    const input = el('input');
    input.type = 'password';
    input.placeholder = s.has[name] ? '저장됨 — 바꾸려면 새 값을 넣고 [저장]' : '없음 — 값을 넣고 [저장]';
    input.autocomplete = 'off';
    input.addEventListener('input', markDirty);
    const msg = el('span', s.has[name] ? 'ok' : 'muted', s.has[name] ? '있음' : '없음');
    if (name === 'GEMINI_API_KEY') msg.append(el('span', 'muted', ' · agy를 켠 폴더에서는 안 씀'));
    // 회사 로고가 있는 키만 로고를 붙인다. 없는 것은 자리를 비워 줄을 맞춘다.
    const mark = el(name === 'GEMINI_API_KEY' ? 'img' : 'span', 'logo');
    if (name === 'GEMINI_API_KEY') { mark.src = 'icons/gemini.svg'; mark.alt = ''; }
    row.append(mark, el('label', '', `${s.labels[name]} (${name})`), input, msg);
    box.append(row);
    keyInputs.set(name, input);
  }
  markDirty();
}

async function loadSettings() {
  const st = await T.getSettings();
  savedRepo = st.designatedRepo ?? '';
  $('pf-repo').value = savedRepo;
  if (!$('in-repo').value) $('in-repo').value = savedRepo;
  markDirty();
}
$('pf-repo').addEventListener('input', markDirty);

async function resetAll() { await Promise.all([loadRuns(), loadKeys(), loadSettings(), loadComputers()]); }

// ---- 오퍼레이터 컴퓨터 ---- [저장]을 눌러야 적힌다.
const PC_FIELDS = [['name', '이름'], ['host', '주소 (호스트 이름 또는 IP)'], ['user', '사용자 (선택)'], ['port', '포트 (선택)']];
// 화면의 줄. 아무것도 안 적은 줄은 없는 것으로 친다.
function computerRows() {
  return [...document.querySelectorAll('.computer')]
    .map((row) => Object.fromEntries(PC_FIELDS.map(([key]) => [key, row.querySelector(`[data-pc=${key}]`).value.trim()])))
    .filter((c) => Object.values(c).some((v) => v !== ''));
}
function addComputer(c = {}) {
  const row = el('div', 'computer');
  for (const [key, label] of PC_FIELDS) {
    const input = el('input');
    input.dataset.pc = key;
    input.placeholder = label;
    input.setAttribute('aria-label', label);
    input.spellcheck = false;
    input.autocomplete = 'off';
    input.value = c[key] ?? '';
    input.addEventListener('input', markDirty);
    row.append(input);
  }
  const remove = el('button', 'ghost', '✕');
  remove.title = '이 컴퓨터 빼기';
  remove.setAttribute('aria-label', '이 컴퓨터 빼기');
  remove.addEventListener('click', () => { row.remove(); markDirty(); });
  row.append(remove);
  $('pc-list').append(row);
  return row;
}
$('pc-add').addEventListener('click', () => { addComputer().querySelector('input').focus(); markDirty(); });
async function loadComputers() {
  const { computers } = await T.computers();
  $('pc-list').replaceChildren();
  for (const c of computers) addComputer(c);
  savedComputers = JSON.stringify(computerRows());
  await loadRemote();
}

// ---- 오퍼레이터를 돌릴 곳 ---- 저장된 컴퓨터만 고를 수 있다. [저장]을 눌러야 바뀐다.
async function loadRemote() {
  const st = await T.remote.get();
  $('rm-panel').hidden = !st.supported;
  const option = (value, text) => { const o = el('option', '', text); o.value = value; return o; };
  $('rm-where').replaceChildren(option('', '이 PC'), ...JSON.parse(savedComputers).map((c) => option(c.name, `${c.name} (${c.host})`)));
  $('rm-where').value = st.name;
  savedRemote = $('rm-where').value;
  $('rm-token').value = '';
  $('rm-token').placeholder = st.hasToken ? '저장됨 — 바꾸려면 새 값을 넣고 [저장]' : '없음 — 값을 넣고 [저장]';
  remoteButtons();
}
function remoteButtons() { for (const id of ['rm-check', 'rm-clean']) $(id).disabled = $('rm-where').value === ''; markDirty(); }
$('rm-where').addEventListener('change', remoteButtons);
$('rm-token').addEventListener('input', markDirty);
function remoteSays(cls, text) { const out = $('rm-result'); out.hidden = false; out.className = `card ${cls}`; out.textContent = text; }
$('rm-check').addEventListener('click', async () => {
  $('rm-check').disabled = true;
  remoteSays('muted', '연결 중… 처음이면 프로그램을 올리느라 1분쯤 걸릴 수 있습니다.');
  const r = await T.remote.check($('rm-where').value);
  if (r.error) remoteSays('bad', r.error);
  else {
    const tools = ['git', 'node', 'gh', 'claude', 'pi'].map((n) => `${r.tools[n] ? '있음' : '없음'}  ${n}  ${r.tools[n] ?? ''}`);
    remoteSays(r.ok ? 'ok' : 'bad', [r.ok ? '연결됨. 하달에 필요한 프로그램이 모두 있습니다.' : `연결됨. 그 컴퓨터에 ${r.missing.join(', ')} 설치가 필요합니다.`, ...tools].join('\n'));
  }
  remoteButtons();
});
$('rm-clean').addEventListener('click', async () => {
  if (!currentRun || !(await ask('원격 사본을 지울까요?', `${$('rm-where').value}에 있는 실행 폴더 "${currentRun.split('/').pop()}"의 프로젝트 사본과 기록을 지웁니다. 이 PC의 것은 그대로입니다.`, '지우기'))) return;
  const r = await T.remote.clean($('rm-where').value, currentRun);
  remoteSays(r.ok ? 'ok' : 'bad', r.ok ? '원격 사본을 지웠습니다.' : r.error);
});

// ---- 저장·돌아가기 ----
// 묻는 창: resolve(true)면 [예] 쪽 단추를 누른 것이다.
function ask(message, detail, yes) {
  const d = $('confirm');
  $('confirm-msg').textContent = message;
  $('confirm-detail').textContent = detail ?? '';
  $('confirm-yes').textContent = yes;
  return new Promise((resolve) => {
    const done = (v) => { d.close(); $('confirm-yes').onclick = null; $('confirm-no').onclick = null; d.oncancel = null; resolve(v); };
    $('confirm-yes').onclick = () => done(true);
    $('confirm-no').onclick = () => done(false);
    d.oncancel = (e) => { e.preventDefault(); done(false); };
    d.showModal();
    $('confirm-no').focus();
  });
}
function changesText() {
  const out = [];
  if (currentRun !== savedRun) out.push(`실행 폴더: ${currentRun ? currentRun.split('/').pop() : '(없음)'} (코디네이터 터미널이 이 폴더로 다시 뜹니다)`);
  if ($('pf-repo').value.trim() !== savedRepo) out.push(`지정 저장소: ${$('pf-repo').value.trim() || '(비움)'}`);
  for (const [name, i] of keyInputs) if (i.value !== '') out.push(`API 키: ${name}`);
  if (geminiChoice() !== savedGemini) out.push(`Antigravity 워커(${currentRun.split('/').pop()}): ${geminiChoice() === 'agy' ? 'agy 구독 한도' : 'Pi + Gemini API 키'}`);
  if (JSON.stringify(computerRows()) !== savedComputers) out.push(`오퍼레이터 컴퓨터: ${computerRows().length}대`);
  if ($('rm-token').value !== '') out.push('원격 오퍼레이터용 Claude 토큰');
  if ($('rm-where').value !== savedRemote) out.push(`오퍼레이터를 돌릴 곳: ${$('rm-where').value || '이 PC'}`);
  out.push(...modelChanges());
  return out.length ? out.join('\n') : '바뀐 값이 없습니다.';
}
async function save() {
  if (!(await ask('저장을 하시겠습니까?', changesText(), '저장하기'))) return;
  const errors = [];
  for (const [name, i] of keyInputs) {
    if (i.value === '') continue;
    const r = await T.setKey(name, i.value);
    // 이 키들은 Pi가 쓴다. Pi가 없으면 설치 창을 띄운다(기다리지 않는다)
    if (r.ok) { i.value = ''; if (name !== 'TYPESAFE_API_KEY') T.accounts(['pi']).then((a) => { if (a.pi && !a.pi.installed) openLogin('pi'); }, () => {}); } else errors.push(`${name}: ${r.error}`);
  }
  const repo = $('pf-repo').value.trim();
  if (repo !== savedRepo) { const r = await T.saveSettings({ designatedRepo: repo }); if (r.ok) savedRepo = repo; else errors.push(r.error); }
  if (JSON.stringify(computerRows()) !== savedComputers) { const rows = computerRows(); const r = await T.saveComputers(rows); if (r.ok) savedComputers = JSON.stringify(rows); else errors.push(r.error); }
  if ($('rm-token').value !== '') { const r = await T.remote.token($('rm-token').value); if (r.ok) $('rm-token').value = ''; else errors.push(r.error); }
  const where = $('rm-where').value;
  if (where !== savedRemote) { const r = await T.remote.set(where); if (r.ok) savedRemote = where; else errors.push(r.error); }
  // Gemini 워커는 고른 실행 폴더의 값이다: 폴더 바꾸기를 취소하면 쓰지 않는다.
  const gemini = currentRun && geminiChoice() !== savedGemini ? { run: currentRun, cli: geminiChoice() } : null;
  let switchedBack = false;
  if (currentRun !== savedRun) { const r = await T.selectRun(currentRun); if (r.ok) savedRun = currentRun; else if (r.cancelled) { currentRun = savedRun; $('run-select').value = savedRun; switchedBack = true; loadGemini(); loadModels(); } else errors.push('실행 폴더를 고르지 못했습니다.'); }
  // 고른 이름은 지금 부르는 길의 것이라, 길(Pi·agy)을 바꾸기 전에 적는다.
  if (!switchedBack && modelsDirty()) {
    const label = $('save').textContent;
    $('save').disabled = true;
    $('save').textContent = '모델 확인 중…';
    const failed = await saveModels();
    $('save').disabled = false;
    $('save').textContent = label;
    if (failed) errors.push(failed);
  }
  if (gemini && !switchedBack) { const r = await T.setGemini(gemini.run, gemini.cli); if (r.ok) savedGemini = gemini.cli; else errors.push(r.error); }
  if (errors.length) { await loadKeys(); markDirty(); alert(`저장하지 못한 것이 있습니다.\n${errors.join('\n')}`); return; }
  await T.closeSettings();
}
async function back() {
  if (isDirty() && !(await ask('저장하지 않고 돌아갈까요?', changesText(), '돌아가기'))) return;
  await T.closeSettings();
}
$('save').addEventListener('click', save);
$('back').addEventListener('click', back);
$('close').addEventListener('click', back);
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !$('confirm').open) back(); });

// ---- 설치 ----
$('in-pick').addEventListener('click', async () => { const p = await T.pickProject(); if (p) $('in-project').value = pickedProject = p; });
$('in-project').addEventListener('input', (e) => { pickedProject = e.target.value.trim(); });
$('in-run').addEventListener('click', async () => {
  const out = $('in-result');
  out.className = 'card muted';
  out.textContent = '설치 중…';
  $('in-run').disabled = true;
  try {
    const r = await T.install({ repo: $('in-repo').value.trim(), runName: $('in-name').value.trim(), project: $('in-project').value.trim() || undefined });
    out.className = r.ok ? 'card ok' : 'card bad';
    out.textContent = r.ok ? `설치했습니다: ${r.run}\n${r.prepared ? `\n${r.prepared}\n` : ''}\n${r.output ?? ''}` : `${r.error}${r.output ? `\n\n${r.output}` : ''}`;
    if (r.ok) { pickedProject = ''; await T.selectRun(r.run); await loadRuns(r.run); }
  } finally { $('in-run').disabled = false; }
});

// ---- 진행 ----
const LABEL_CLASS = { 진행중: 'info', 리뷰대기: 'info', 허용됨: 'ok', 반영됨: 'ok', 미완료: 'warn', 보류: 'warn', 대기: 'warn', 막힘: 'bad', 거부목록: 'bad', 취소: 'muted', 결정대기: 'warn', 결정필요: 'warn' };
let progressSeq = 0;
async function refreshProgress() {
  const seq = ++progressSeq;
  if (!currentRun) {
    $('pg-time').textContent = '';
    for (const id of ['pg-issues', 'pg-handoffs', 'pg-advice', 'pg-guard']) { $(id).className = 'muted'; $(id).textContent = '실행 폴더를 고르세요.'; }
    return;
  }
  $('pg-time').textContent = '읽는 중…';
  const r = await T.status(currentRun);
  if (seq !== progressSeq) return; // 그 사이 폴더를 바꿨거나 다시 읽었다
  $('pg-time').textContent = new Date().toLocaleTimeString('ko-KR');
  if (!r.ok) { $('pg-issues').textContent = r.error; return; }
  const s = r.status;
  const issues = $('pg-issues');
  issues.replaceChildren();
  issues.className = '';
  if (s.issuesError) issues.append(el('div', 'bad', `이슈를 읽지 못했습니다: ${s.issuesError}`));
  if (s.issues.length === 0 && !s.issuesError) issues.append(el('div', 'muted', '이슈가 없습니다.'));
  for (const i of s.issues) {
    const row = el('div', `issue ${i.open ? '' : 'closed'}`);
    const a = el('a', '', `#${i.number} ${i.title}`);
    a.href = '#';
    a.addEventListener('click', (e) => { e.preventDefault(); T.openUrl(i.url); });
    row.append(el('span', `badge ${LABEL_CLASS[i.label] ?? 'muted'}`, i.label), a, el('span', 'muted', i.open ? '' : ' (닫힘)'));
    issues.append(row);
  }
  const h = $('pg-handoffs');
  h.replaceChildren();
  h.className = '';
  if (s.handoffs.length === 0) h.append(el('div', 'muted', '하달이 없습니다.'));
  for (const x of s.handoffs) h.append(el('div', 'line', `${x.name}  ${x.mode ?? ''}  이슈 ${x.issues.map((n) => `#${n}`).join(', ') || '—'}  ${x.stopped ? '중단됨' : x.running ? '실행 중' : x.orphaned ? '끊김(정리 필요)' : '끝남'}`));
  const a = $('pg-advice');
  a.replaceChildren();
  a.className = '';
  if (s.advice.length === 0) a.append(el('div', 'muted', '조언 판정이 없습니다.'));
  for (const x of s.advice) a.append(el('div', `line ${x.verdict === '허용' ? 'ok' : 'bad'}`, `${x.verdict}  ${x.adviceId}  ${x.sha}  시도 ${x.attempt}`));
  const g = $('pg-guard');
  g.replaceChildren();
  g.className = '';
  g.append(el('div', 'muted', `최근 판정 ${s.guard.total}건 중 거부 ${s.guard.denied.length}건`));
  for (const x of s.guard.denied) g.append(el('div', 'line bad', `${x.who} / ${x.tool}: ${x.reason}`));
}
$('pg-refresh').addEventListener('click', refreshProgress);
setInterval(() => { if (document.querySelector('#tab-progress.active')) refreshProgress(); }, 60000);

const startQuery = new URLSearchParams(location.search);
resetAll().then(() => { if (startQuery.get('project')) prefillInstall(startQuery.get('project')); });
showTab(startQuery.get('tab') || 'accounts');
