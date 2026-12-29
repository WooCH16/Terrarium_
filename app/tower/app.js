'use strict';
const WIN_W = 720, WIN_H = 460; // 코디네이터 창 기본 크기(터미널이 들어간다)
const nameOf = (p) => String(p || '').split(/[\\/]/).filter(Boolean).pop() || p;
// 한도 줄의 아이콘 이름(lib/limits.mjs의 icon)을 템플릿의 켜짐 표시로 바꾼다. 아이콘 그림은 index.html에 있다.
const iconFlags = (n) => ({ isClaude: n === 'claude', isGemini: n === 'gemini', isGithub: n === 'github', isPi: n === 'pi', isJev: n === 'jev' });
/**
 * 관제탑 화면 로직. 마크업은 index.html(<script type="text/x-template" id="screen">)에 있고 runtime.js가 그린다.
 * 세션 창은 메인 프로세스가 하네스 기록(guard.log, advice-log.jsonl, handoffs/)을 읽어 보내는 이벤트로만 생긴다
 * (rust/src/app/flow.rs, 이벤트 모양은 docs/app-screen.md). 하달하지 않은 팀의 오퍼레이터나 하달에 없는 워커는 그리지 않는다.
 * 코디네이터 창 몸통은 진짜 Claude Code 터미널이다(terminal.js). 지시는 그 터미널에 직접 친다.
 */
class Component extends DCLogic {
  constructor(props) {
    super(props);
    this.canvas = null;
    this.mouse = { x: -9999, y: -9999, tx: -9999, ty: -9999, on: 0, ton: 0 };
    this.setCanvas = (el) => {
      if (el === this.canvas) return;
      this.detach();
      this.canvas = el;
      if (el) this.attach();
    };
    this.state = { dx: 0, dy: 0, w: WIN_W, h: WIN_H, dragging: false, panning: false, camTick: 0 };
    this.cam = { x: 0, y: 0, z: 1 };
    this.pan = null;
    this.camTarget = null;
    this.termEl = null;
    this.termState = 'idle';
    // 코디네이터 창 몸통에 진짜 터미널을 붙인다(한 번만).
    this.setTermHost = (el) => {
      if (!el || this.termEl) return;
      this.termEl = el;
      window.TerrariumTerminal.attach(el, { onState: (st) => { this.termState = st; this.refresh(); if (st === 'running') this.readCo(); } })
        .catch((e) => { el.textContent = '터미널을 띄우지 못했습니다: ' + e.message; });
    };
    this.timers = [];
    this.task = '';
    this.logs = [];
    this.coordSt = 'READY';
    this.jevUntil = { adv: 0, ops: 0 };
    this.links = { adv: 0, ops: 0, work: 0 };
    // Sessions are created from orchestrator events (see onEvent); nothing is hard-coded.
    this.defs = [];
    this.ns = {};
    this.runId = null;
    this.backend = window.terrarium;
    this.appVersion = '';
    if (this.backend.appVersion) Promise.resolve(this.backend.appVersion()).then((v) => { this.appVersion = v ? 'v' + v : ''; this.refresh(); }).catch(() => {});
    this.co = { user: '', sub: '', product: '', version: '', model: '', claude: true };
    this.usage = { available: false, meters: [], note: '' };
    this.account = { name: '', email: '', repo: '', run: '', preflight: '' };
    this.refresh = () => this.setState({ tick: (this.state.tick || 0) + 1 });
    // 코디네이터의 도구와 모델. 터미널이 다시 뜨면(모델을 바꾸면) 바로 다시 읽는다
    this.readCo = () => this.backend.app.info().then((v) => { this.co = v; this.refresh(); });
    this.log = (t, c) => { this.logs = this.logs.concat([{ t, c: c || '#a8a59c' }]).slice(-6); };
    // 워커 모델은 하네스가 정한다(Jev 라우팅). 화면은 보여 주기만 한다.
    this.models = [
      { k: 'claude', name: 'Claude', bg: '#c4623f' },
      { k: 'gemini', name: 'Antigravity', bg: '#1d63d8' },
      { k: 'muse', name: 'Muse', bg: '#a8346f' },
      { k: 'opencode', name: 'OpenCode', bg: '#3d7a55' },
      { k: 'codex', name: 'Codex', bg: '#3b3fd8' }
    ];
    this.modelKey = (d) => d.model || 'claude';
    this.modelInfo = (key) => this.models.find((m) => m.k === key) || { k: key, name: key, bg: '#4a4844' };
    // 워커 목록의 아이콘. 그림은 index.html에 있다
    this.modelFlags = (key) => {
      const md = this.modelInfo(key);
      return { model: md.name, bg: md.bg, isCodex: md.k === 'codex', isGemini: md.k === 'gemini', isMuse: md.k === 'muse', isClaude: md.k === 'claude', isOpencode: md.k === 'opencode' };
    };
    this.opPanel = {};
    this.lastTap = null;
    this.nodeTap = {};
    this.tap = (id, e) => {
      const now = Date.now();
      const lt = this.lastTap;
      if (lt && lt.id === id && now - lt.t < 380 && Math.abs(e.clientX - lt.x) < 6 && Math.abs(e.clientY - lt.y) < 6) {
        this.lastTap = null;
        if ((this.defs.find((d) => d.id === id) || {}).role === 'op') { this.opPanel[id] = !this.opPanel[id]; this.refresh(); }
        return;
      }
      this.lastTap = { id, t: now, x: e.clientX, y: e.clientY };
    };
    this.off = {};
    this.sz = {};
    this.nodeGrab = {};
    this.nodeRs = {};
    this.initNode = (d) => {
      if (this.nodeGrab[d.id]) return;
      this.off[d.id] = { x: 0, y: 0 };
      const rsBegin = (mode) => (e) => {
        if (e.button !== undefined && e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        try { e.currentTarget.setPointerCapture(e.pointerId); } catch (_) {}
        const p = this.layout(this.state).pos[d.id];
        const o = this.off[d.id];
        this.drag = { mode: 'nres', dir: mode, id: d.id, sx: e.clientX, sy: e.clientY, ox0: o.x, oy0: o.y, w0: p.w, h0: p.h };
        this.setState({ nodeDrag: d.id });
      };
      this.nodeRs[d.id] = {};
      ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'].forEach((m) => { this.nodeRs[d.id][m] = rsBegin(m); });
      this.nodeTap[d.id] = (e) => { if (e.button === undefined || e.button === 0) this.tap(d.id, e); };
      this.nodeGrab[d.id] = (e) => {
        if (e.button !== undefined && e.button !== 0) return;
        this.tap(d.id, e);
        e.preventDefault();
        e.stopPropagation();
        try { e.currentTarget.setPointerCapture(e.pointerId); } catch (_) {}
        const o = this.off[d.id];
        this.drag = { mode: 'node', id: d.id, sx: e.clientX, sy: e.clientY, ox0: o.x, oy0: o.y };
        this.setState({ dragging: false, nodeDrag: d.id });
      };
    };
    this.drag = null;
    const begin = (mode) => (e) => {
      if (e.button !== undefined && e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      try { e.currentTarget.setPointerCapture(e.pointerId); } catch (_) {}
      const s = this.state;
      this.drag = { mode, sx: e.clientX, sy: e.clientY, dx0: s.dx, dy0: s.dy, w0: s.w, h0: s.h };
      this.setState({ dragging: mode === 'move' });
    };
    this.grabBar = begin('move');
    this.state.lpX = 12; this.state.lpY = 12; this.state.lpW = 184;
    const panelBegin = (mode) => (e) => {
      if (e.button !== undefined && e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      try { e.currentTarget.setPointerCapture(e.pointerId); } catch (_) {}
      const s = this.state;
      this.drag = { mode, sx: e.clientX, sy: e.clientY, x0: s.lpX, y0: s.lpY, w0: s.lpW };
      this.setState({ panelDrag: mode === 'panel' });
    };
    this.panelGrab = panelBegin('panel');
    this.state.rpR = 12; this.state.rpY = 12; this.state.rpW = 172;
    const rpBegin = (mode) => (e) => {
      if (e.button !== undefined && e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      try { e.currentTarget.setPointerCapture(e.pointerId); } catch (_) {}
      const s = this.state;
      this.drag = { mode, sx: e.clientX, sy: e.clientY, r0: s.rpR, y0: s.rpY, w0: s.rpW };
      this.setState({ rpDrag: mode === 'rp' });
    };
    this.rpGrab = rpBegin('rp');
    this.rpRs = rpBegin('rpw');
    this.panelRs = panelBegin('panelw');
    // 왼쪽 위(실행 폴더) 칸과 오른쪽 위(live·시각·사용량·톱니) 칸은 각 모서리에 붙어 있고, 끌거나 창 크기·해상도가
    // 바뀌어도 늘 화면 안에 남는다. 들어온 값을 화면 크기에 맞춰 잘라 돌려준다(없는 키는 지금 값).
    this.fitPanels = (p = {}) => {
      const s = this.state;
      const root = document.getElementById('root');
      const r = root ? root.getBoundingClientRect() : { width: window.innerWidth, height: window.innerHeight };
      const W = Math.max(240, r.width), H = Math.max(160, r.height);
      const cl = (v, lo, hi) => Math.max(lo, Math.min(Math.max(lo, hi), v));
      const lpW = cl(p.lpW ?? s.lpW, 120, Math.min(900, W - 16));
      const rpW = cl(p.rpW ?? s.rpW, 120, Math.min(900, W - 16));
      return {
        lpW, rpW,
        lpX: cl(p.lpX ?? s.lpX, 0, W - lpW - 8),
        lpY: cl(p.lpY ?? s.lpY, 0, H - 56),
        rpR: cl(p.rpR ?? s.rpR, 0, W - rpW - 8),
        rpY: cl(p.rpY ?? s.rpY, 0, H - 56)
      };
    };
    this.onWinResize = () => {
      const f = this.fitPanels();
      const s = this.state;
      if (Object.keys(f).some((k) => f[k] !== s[k])) this.setState(f);
    };
    // 실행 폴더(하네스가 설치된 폴더). 탭은 열어 둔 실행 폴더들이고, 고른 탭의 폴더에서 코디네이터가 돈다.
    // 탭 목록은 이 컴퓨터에만 기억한다(없어도 지금 실행 폴더 하나로 시작한다).
    this.state.folder = '';
    this.state.ws = [];
    this.state.activeWs = 0;
    this.state.pop = null;
    this.state.folderNote = '';
    this.wsSeq = 0;
    this.folderList = [];
    const store = { get: (k) => { try { return localStorage.getItem(k); } catch (_) { return null; } }, set: (k, v) => { try { localStorage.setItem(k, v); } catch (_) {} } };
    this.saveTabs = () => store.set('terrarium.tabs', JSON.stringify(this.state.ws.map((w) => w.path)));
    this.tabFor = (path) => {
      const ws = this.state.ws;
      const have = ws.find((w) => w.path === path);
      if (have) return { ws, id: have.id };
      this.wsSeq += 1;
      return { ws: ws.concat([{ id: this.wsSeq, name: nameOf(path), path }]), id: this.wsSeq };
    };
    // 실행 폴더로 바꾼다: 메인 프로세스가 코디네이터를 닫고 그 폴더에서 다시 띄운다.
    // then: 바꾼 뒤에만 부른다(거절하거나 실패하면 부르지 않음)
    this.pickFolder = (f, then) => {
      if (!f || !f.path) return;
      const go = () => {
        const t = this.tabFor(f.path);
        this.setState({ folder: f.path, ws: t.ws, activeWs: t.id, pop: null, folderNote: '' }, this.saveTabs);
        if (then) then();
      };
      if (f.path === this.state.folder) { go(); return; }
      this.backend.folders.select(f.path).then((r) => { if (r && r.ok) go(); else if (!(r && r.cancelled)) this.setState({ folderNote: '이 폴더로 바꾸지 못했습니다.' }); });
    };
    this.browseFolder = () => {
      this.backend.folders.pick().then((r) => {
        if (!r) return;
        if (r.install) { this.setState({ pop: null, folderNote: '' }); return; } // 설치 탭으로 넘어갔다
        if (!r.ok || !r.folder) return;
        if (!this.folderList.some((x) => x.path === r.folder.path)) this.folderList = this.folderList.concat([r.folder]);
        const t = this.tabFor(r.folder.path);
        this.setState({ folder: r.folder.path, ws: t.ws, activeWs: t.id, pop: null, folderNote: '' }, this.saveTabs);
      });
    };
    // 다른 화면(설정의 설치 등)이 실행 폴더를 바꾸면 폴더 칸과 목록을 다시 읽는다. 열려 있는 탭은 그대로 둔다.
    this.readFolders = () => this.backend.folders.list().then((r) => {
      if (!r) return;
      this.folderList = r.folders || [];
      if (!r.current || r.current === this.state.folder) { this.refresh(); return; }
      const t = this.tabFor(r.current);
      this.setState({ folder: r.current, ws: t.ws, activeWs: t.id, folderNote: '' }, this.saveTabs);
    });
    // 새 프로젝트 창: 실행 폴더 하나를 만들고 그 폴더로 바꾼다(설정의 "실행 폴더 설치"와 같은 통로, 묻는 창도 같다).
    this.state.np = null;
    this.npModels = [];
    const setNp = (patch) => { if (this.state.np) this.setState({ np: Object.assign({}, this.state.np, patch) }); };
    const nameFrom = (path) => String(nameOf(path) || '').replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^[^A-Za-z0-9]+/, '').replace(/-+$/, '').slice(0, 64);
    this.openNew = () => {
      this.setState({ pop: null, np: { project: '', name: '', named: false, repo: '', coordinator: '', operator: '', list: '', more: false, busy: false, error: '', output: '' } });
      // 모델 목록은 실행 폴더마다 읽는다. 새 폴더는 아직 없으니 지금 폴더의 것을 보인다(없으면 기본값만)
      if (this.state.folder) Promise.resolve(this.backend.models.get(this.state.folder)).then((r) => { this.npModels = ((r && r.companies || []).find((c) => c.id === 'claude') || {}).models || []; this.refresh(); }).catch(() => {});
    };
    this.addWs = this.openNew;
    this.closeNew = () => { if (this.state.np && !this.state.np.busy) this.setState({ np: null }); };
    this.npDialog = (el) => {
      if (!el) return;
      el.addEventListener('cancel', (e) => { e.preventDefault(); this.closeNew(); });
      el.showModal();
      el.querySelector('.row button').focus();
    };
    this.npPick = () => Promise.resolve(this.backend.pickProject()).then((p) => { const n = this.state.np; if (p && n) setNp(n.named ? { project: p } : { project: p, name: nameFrom(p) }); });
    this.npClear = () => setNp(this.state.np.named ? { project: '' } : { project: '', name: '' });
    this.npName = (e) => setNp({ name: e.target.value, named: e.target.value !== '' });
    this.npRepo = (e) => setNp({ repo: e.target.value });
    this.npMore = () => setNp({ more: !this.state.np.more, list: '' });
    this.npList = (role) => () => setNp({ list: this.state.np.list === role ? '' : role });
    this.npModel = (role, id) => () => setNp({ [role]: id, list: '' });
    this.npReady = () => { const n = this.state.np; return Boolean(n && !n.busy && n.name.trim()); };
    this.npKey = (e) => { if (e.key === 'Enter' && e.ctrlKey) { e.preventDefault(); this.create(); } };
    this.create = async () => {
      if (!this.npReady()) return;
      const n = this.state.np;
      setNp({ busy: true, list: '', error: '', output: '' });
      try {
        const r = await this.backend.install({ repo: n.repo.trim(), runName: n.name.trim(), project: n.project || undefined });
        if (!r.ok) { setNp({ busy: false, error: r.error || '만들지 못했습니다.', output: r.output || '' }); return; }
        // 저장소를 비웠으면 setup.mjs가 정한 이름을 알려 준다(출력의 "…만들었다: 이름", "있는 저장소를 씁니다: 이름")
        const made = n.repo.trim() ? null : /저장소를 .*?: ([\w.-]+\/[\w.-]+)/.exec(r.output || '');
        let note = [r.prepared, made ? '이슈와 기록은 비공개 저장소 ' + made[1] + '에 둡니다.' : ''].filter(Boolean).join(' ');
        if (n.coordinator || n.operator) {
          const m = await this.backend.models.set(r.run, { coordinator: n.coordinator || null, operator: n.operator || null, workers: null });
          if (!(m && m.ok)) note = (note ? note + ' ' : '') + '프로젝트는 만들었지만 고른 모델을 저장하지 못했습니다. 설정에서 다시 고르세요.' + (m && m.error ? ' ' + m.error : '');
        }
        const l = await this.backend.folders.list();
        if (l) this.folderList = l.folders || [];
        this.setState({ np: null });
        this.pickFolder({ path: r.run }, () => { if (note) this.setState({ pop: 'folder', folderNote: note }); });
      } catch (e) { setNp({ busy: false, error: '만들지 못했습니다: ' + e.message }); }
    };
    this.selectWs = (id) => { const w = this.state.ws.find((x) => x.id === id); if (w) this.pickFolder(w); };
    this.closeWs = (id) => {
      const ws = this.state.ws;
      if (ws.length <= 1) return;
      const rest = ws.filter((w) => w.id !== id);
      // 지금 탭은 다른 폴더로 바꾼 뒤에 뺀다(바꾸기를 거절하면 남는다)
      if (this.state.activeWs === id) { this.pickFolder(rest[0], () => this.setState({ ws: this.state.ws.filter((w) => w.id !== id) }, this.saveTabs)); return; }
      this.setState({ ws: rest }, this.saveTabs);
    };
    // 모든 프로젝트 화면(projects.js)은 이 화면 위에 겹쳐 뜬다. 이 화면과 터미널은 그대로 산다.
    this.openProjects = () => {
      const be = this.backend;
      this.setState({ pop: null });
      window.TerrariumProjects.open({
        list: () => be.projects.list(),
        titles: (path, numbers) => be.projects.titles(path, numbers).then((r) => { if (!r.ok) throw new Error(r.error); return r.titles; }),
        openRun: (path) => this.pickFolder({ path }, () => window.TerrariumProjects.close()),
        newProject: this.openNew,
        navWidth: () => document.querySelector('nav[aria-label="Workspace"] > button').offsetWidth,
        openSettings: () => this.openSettings(),
        usage: () => (this.limitRows || []).filter((r) => r.chip && r.pct !== null).map((r) => r.name + ' ' + r.pct + '%'),
        closed: () => { const t = window.__terrariumTerm; if (t) t.focus(); }
      });
    };
    const togglePop = (k) => () => this.setState({ pop: this.state.pop === k ? null : k });
    this.toggleFolder = togglePop('folder');
    this.toggleSettings = togglePop('settings');
    this.closePop = () => this.setState({ pop: null });
    // 한도 창: 열 때마다 계정별 한도를 새로 읽는다(메인이 gh·pi 결과는 잠깐 기억).
    // 위쪽 한 줄 요약도 이 값을 쓰므로 30초마다 읽어 둔다(pull).
    this.limitRows = null;
    this.readLimits = () => { if (this.backend.usage.limits) return this.backend.usage.limits().then((r) => { this.limitRows = r || []; this.refresh(); }); return Promise.resolve(); };
    this.toggleLimits = () => {
      const open = this.state.pop !== 'limits';
      this.setState({ pop: open ? 'limits' : null });
      if (open) this.readLimits();
    };
    this.refreshLimits = () => this.readLimits();
    // 한도 창 탭(간략·상세)과, 간략 탭에서 펼친 계정 줄
    this.setLimTab = (tab) => () => this.setState({ limTab: tab });
    this.toggleLimRow = (name) => () => this.setState({ limOpen: Object.assign({}, this.state.limOpen, { [name]: !(this.state.limOpen || {})[name] }) });
    this.updInstall = () => { if (this.backend.update) this.backend.update.install(); };
    // 실행 폴더의 규칙이 옛 버전이면 알린다. [적용]을 누를 때만 갱신한다.
    this.checkRules = () => this.backend.rules.status().then((r) => { if (r) this.setState({ rules: r }); });
    this.rulesApply = () => {
      if (this.state.rulesBusy) return Promise.resolve();
      this.setState({ rulesBusy: true, rulesNote: '' });
      return this.backend.rules.apply().then((r) => {
        if (r && r.ok) this.setState({ rulesBusy: false, rules: Object.assign({}, this.state.rules, { state: 'current' }), rulesNote: '규칙을 갱신했습니다.' + (r.backup ? ' 바꾸기 전 파일: ' + r.backup : '') });
        else this.setState({ rulesBusy: false, rulesNote: r && r.cancelled ? '' : (r && r.error) || '규칙을 갱신하지 못했습니다.' });
      });
    };
    this.rulesClose = () => { const r = this.state.rules || {}; this.setState({ rulesNote: '', rulesHidden: r.run }); };
    this.updLater = () => { const u = this.state.upd || {}; this.setState({ updHidden: u.state + (u.version ? ' ' + u.version : '') }); };
    // 설정 화면(계정 키·사전 점검, 실행 폴더 설치, 진행 기록)은 본창 위에 겹쳐 뜬다.
    const settings = (tab) => () => { this.setState({ pop: null }); this.backend.terminal.openSettings(tab); };
    this.openSettings = settings('accounts');
    this.rs = { n: begin('n'), s: begin('s'), e: begin('e'), w: begin('w'), ne: begin('ne'), nw: begin('nw'), se: begin('se'), sw: begin('sw') };
    this.dragMove = (e) => {
      const d = this.drag; if (!d) return;
      if (e.buttons === 0) { this.dragEnd(e); return; }
      this.onMove && this.onMove(e);
      if (d.mode === 'panel') {
        this.setState(this.fitPanels({ lpX: d.x0 + e.clientX - d.sx, lpY: d.y0 + e.clientY - d.sy }));
        return;
      }
      if (d.mode === 'rp') {
        this.setState(this.fitPanels({ rpR: d.r0 - (e.clientX - d.sx), rpY: d.y0 + e.clientY - d.sy }));
        return;
      }
      if (d.mode === 'rpw') {
        this.setState(this.fitPanels({ rpW: d.w0 - (e.clientX - d.sx) }));
        return;
      }
      if (d.mode === 'panelw') {
        this.setState(this.fitPanels({ lpW: d.w0 + e.clientX - d.sx }));
        return;
      }
      const z = this.cam.z || 1;
      const mx = (e.clientX - d.sx) / z, my = (e.clientY - d.sy) / z;
      if (d.mode === 'node') { this.off[d.id] = { x: d.ox0 + mx, y: d.oy0 + my }; this.refresh(); return; }
      if (d.mode === 'nres') {
        const cl = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
        let w = d.w0, h = d.h0, ox = d.ox0, oy = d.oy0;
        if (d.dir.indexOf('e') >= 0) { w = cl(d.w0 + mx, 180, 1200); ox = d.ox0 + (w - d.w0) / 2; }
        if (d.dir.indexOf('w') >= 0) { w = cl(d.w0 - mx, 180, 1200); ox = d.ox0 - (w - d.w0) / 2; }
        if (d.dir.indexOf('s') >= 0) { h = cl(d.h0 + my, 110, 900); oy = d.oy0 + (h - d.h0) / 2; }
        if (d.dir.indexOf('n') >= 0) { h = cl(d.h0 - my, 110, 900); oy = d.oy0 - (h - d.h0) / 2; }
        this.sz[d.id] = { w, h };
        this.off[d.id] = { x: ox, y: oy };
        this.refresh();
        return;
      }
      if (d.mode === 'move') { this.setState({ dx: d.dx0 + mx, dy: d.dy0 + my }); return; }
      const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
      let { w0: w, h0: h, dx0: dx, dy0: dy } = d;
      if (d.mode.indexOf('e') >= 0) { w = clamp(d.w0 + mx, 360, 1600); dx = d.dx0 + (w - d.w0) / 2; }
      if (d.mode.indexOf('w') >= 0) { w = clamp(d.w0 - mx, 360, 1600); dx = d.dx0 - (w - d.w0) / 2; }
      if (d.mode.indexOf('s') >= 0) { h = clamp(d.h0 + my, 280, 1200); dy = d.dy0 + (h - d.h0) / 2; }
      if (d.mode.indexOf('n') >= 0) { h = clamp(d.h0 - my, 280, 1200); dy = d.dy0 - (h - d.h0) / 2; }
      this.setState({ w, h, dx, dy });
    };
    this.dragEnd = (e) => {
      if (!this.drag) return;
      try { if (e && e.currentTarget && e.currentTarget.releasePointerCapture) e.currentTarget.releasePointerCapture(e.pointerId); } catch (_) {}
      this.drag = null;
      this.setState({ dragging: false, nodeDrag: null, panelDrag: false, rpDrag: false });
    };
  }
  /** Register a session (invisible until spawned). */
  addDef(info) {
    if (!info || !info.id || this.defs.some((d) => d.id === info.id)) return false;
    const roleMap = { advisor: 'adv', operator: 'op', worker: 'wk' };
    let role = roleMap[info.role] || 'op';
    const parent = info.parentId ? this.defs.find((d) => d.id === info.parentId) : null;
    if (role === 'wk' && !(parent && parent.role === 'op')) role = 'op'; // workers need an operator parent
    const d = {
      id: info.id, role, label: info.label || info.id, op: role === 'wk' ? parent.id : null,
      parent: role === 'wk' ? parent.label : (info.handoff ? 'Coordinator · ' + info.handoff : 'Coordinator'),
      model: info.model || null, task: info.task || ''
    };
    this.defs.push(d);
    this.ns[d.id] = { on: false, st: '', out: '' };
    this.initNode(d);
    return true;
  }
  /** 일이 끝난 세션을 뺀다(session.removed). 흐리게 사라진 뒤 자리를 다시 잡는다. 그 아래 워커도 같이 뺀다. */
  removeDef(id) {
    const ids = this.defs.filter((d) => d.id === id || d.op === id).map((d) => d.id);
    if (!ids.length) return;
    ids.forEach((k) => { if (this.ns[k]) this.ns[k].on = false; this.opPanel[k] = false; });
    this.timers.push(setTimeout(() => {
      this.defs = this.defs.filter((d) => !ids.includes(d.id));
      ids.forEach((k) => { delete this.ns[k]; delete this.off[k]; delete this.sz[k]; delete this.nodeGrab[k]; delete this.nodeRs[k]; delete this.nodeTap[k]; });
      const has = (r) => (this.defs.some((d) => d.role === r) ? 1 : 0);
      this.links = { adv: has('adv'), ops: has('op'), work: has('wk') };
      this.fitTree();
      this.refresh();
    }, 400));
  }
  /** Reduce one orchestrator event (types: src/shared/contract.js) into UI state. */
  onEvent(ev) {
    if (!ev || !ev.type) return;
    const tones = { user: '#e8e6e1', info: '#a8a59c', advisor: '#a78bfa', operator: '#6cb6ff', worker: '#5fd0b5', success: '#5fd0b5', error: '#f07a73' };
    if (ev.type === 'run.started') {
      this.timers.forEach(clearTimeout);
      this.timers = [];
      this.runId = ev.runId;
      this.preview = /^testgo-/.test(ev.runId || ''); // 화면 미리보기(rust/src/app/ui.rs) 동안 설명 띠를 켠다
      this.task = ev.text || '';
      this.defs = [];
      this.ns = {};
      this.off = {};
      this.sz = {};
      this.nodeGrab = {};
      this.nodeRs = {};
      this.nodeTap = {};
      this.opPanel = {};
      this.links = { adv: 0, ops: 0, work: 0 };
      this.jevUntil = { adv: 0, ops: 0 };
      this.logs = [];
    } else if (ev.runId && this.runId && ev.runId !== this.runId) {
      return; // stale event from an earlier run
    } else if (ev.type === 'run.plan') {
      (ev.sessions || []).forEach((info) => this.addDef(info));
      this.fitTree();
    } else if (ev.type === 'coordinator.status') {
      this.coordSt = ev.status;
    } else if (ev.type === 'coordinator.log') {
      this.log(ev.text, tones[ev.tone] || tones.info);
      // 새 지시는 화면을 비우지 않는다(세션은 그대로). 코디네이터의 지금 할 일만 바꾼다.
      if (ev.tone === 'user' && /^❯ /.test(ev.text || '')) this.task = ev.text.slice(2);
    } else if (ev.type === 'session.spawned') {
      const added = this.addDef(ev.session);
      const d = this.defs.find((x) => x.id === (ev.session || {}).id);
      if (!d) return;
      if (ev.session.model) d.model = ev.session.model;
      if (ev.session.task) d.task = ev.session.task;
      this.ns[d.id] = { on: true, st: 'SPAWNING', out: '' };
      this.links[{ adv: 'adv', op: 'ops', wk: 'work' }[d.role]] = 1;
      if (added) this.fitTree(); // not announced in run.plan: make room for it
    } else if (ev.type === 'session.status') {
      const d = this.defs.find((x) => x.id === ev.id);
      if (!d) return;
      this.ns[d.id] = { on: true, st: ev.status, out: '' };
    } else if (ev.type === 'session.removed') {
      this.removeDef(ev.id);
    } else if (ev.type === 'jev.active') {
      // Jev 판정 동안 불빛을 켠다. ms가 있으면 그만큼, 없으면 꺼짐 이벤트가 올 때까지(최대 2분). 꺼질 때는 2.5초 여운.
      const k = ev.side === 'adv' ? 'adv' : 'ops';
      const now = Date.now();
      this.jevUntil[k] = ev.on ? now + (ev.ms || 120000) : Math.min(this.jevUntil[k], now + 2500);
      const wait = this.jevUntil[k] - now + 50;
      if (wait > 0) this.timers.push(setTimeout(() => this.refresh(), wait));
    } else if (ev.type === 'session.output') {
      const n = this.ns[ev.id];
      if (n) n.out = ev.text || '';
    } else if (ev.type === 'run.finished') {
      if (ev.ok === false && ev.error && ev.error !== 'stopped') {
        this.coordSt = 'ERROR';
        this.log('✗ ' + ev.error, tones.error);
      }
    }
    this.refresh();
  }
  layout(s) {
    const dx = s.dx, dy = s.dy, w = s.w, h = s.h;
    const R = dx + w / 2, B = dy + h / 2;
    const AW = 300, AH = 190, OW = 300, OH = 190, WW = 190, WH = 150;
    const f = (v) => Math.round(v);
    const off = this.off || {};
    const o = (id) => off[id] || { x: 0, y: 0 };
    const szs = this.sz || {};
    const W = (id, dw) => (szs[id] ? szs[id].w : dw);
    const H = (id, dh) => (szs[id] ? szs[id].h : dh);
    const defs = this.defs || [];
    const advs = defs.filter((d) => d.role === 'adv');
    const ops = defs.filter((d) => d.role === 'op');
    const wks = defs.filter((d) => d.role === 'wk');
    // Slots are centred on the coordinator: advisors stack on the right, operators sit in a row
    // below, each operator's workers sit in rows under it.
    // 어드바이저는 세로 셋, 넷째부터 옆에 새 줄. 오퍼레이터 줄은 어드바이저 세 칸의 맨 아래(dy+335)보다 충분히 아래.
    const PER_COL = 3, COL = AW + 40, advClear = dy + 360;
    const ax = R + 380, oy = Math.max(B + 205, dy + 435) + OH / 2, wy = oy + OH / 2 + 145;
    const centred = (i, n, gap) => (i - (n - 1) / 2) * gap;
    const pos = {};
    const opX = {};
    const slot = {}; // 어드바이저의 줄과 높이(연결선이 쓴다)
    advs.forEach((d, i) => {
      const k = d.id, col = Math.floor(i / PER_COL);
      const y = centred(i % PER_COL, Math.min(PER_COL, advs.length - col * PER_COL), 240);
      slot[k] = { col, y };
      pos[k] = { x: ax + col * COL + o(k).x, y: dy + y + o(k).y, w: W(k, AW), h: H(k, AH) };
    });
    ops.forEach((d, i) => { const k = d.id; opX[k] = dx + centred(i, ops.length, 640); pos[k] = { x: opX[k] + o(k).x, y: oy + o(k).y, w: W(k, OW), h: H(k, OH) }; });
    // 워커는 한 줄에 셋, 넷째부터 아랫줄. 아랫줄 연결선은 윗줄 창 사이(가운데에서 ±102.5)로 내려간다.
    const PER_ROW = 3, ROW = WH + 50, STEP = 205;
    const lower = new Set(); // 둘째 줄부터의 워커
    ops.forEach((op) => {
      const mine = wks.filter((d) => d.op === op.id);
      const po = o(op.id);
      mine.forEach((d, i) => {
        const k = d.id, row = Math.floor(i / PER_ROW);
        if (row) lower.add(k);
        const x = centred(i % PER_ROW, Math.min(PER_ROW, mine.length - row * PER_ROW), STEP);
        pos[k] = { x: opX[op.id] + po.x + x + o(k).x, y: wy + po.y + row * ROW + o(k).y, w: W(k, WW), h: H(k, WH) };
      });
    });
    const elbow = (x1, y1, x2, y2) => { const my = (y1 + y2) / 2; return 'M' + f(x1) + ' ' + f(y1) + ' V' + f(my) + ' H' + f(x2) + ' V' + f(y2) + ' '; };
    const jA = { x: R + 80, y: dy }, jO = { x: dx, y: B + 62 };
    const tAdv = 'M' + f(jA.x) + ' ' + f(jA.y) + ' H' + f(R) + ' ';
    const tOps = 'M' + f(jO.x) + ' ' + f(jO.y) + ' V' + f(B) + ' ';
    let pAdv = 'M' + f(R) + ' ' + f(dy) + ' H' + f(jA.x) + ' ';
    const curve = (x1, y1, x2, y2) => { const mx = (x1 + x2) / 2; return ' C' + f(mx) + ' ' + f(y1) + ' ' + f(mx) + ' ' + f(y2) + ' ' + f(x2) + ' ' + f(y2); };
    advs.forEach((d) => {
      const p = pos[d.id], ex = p.x - p.w / 2, { col, y } = slot[d.id];
      pAdv += 'M' + f(jA.x) + ' ' + f(jA.y);
      if (!col) pAdv += curve(jA.x, jA.y, ex, p.y) + ' ';
      else { // 옆 줄: 앞줄 창 사이의 빈 높이로 지나간다
        const gapY = dy + (y > 0 ? 120 : -120), left = ax - AW / 2, right = ax + (col - 1) * COL + AW / 2;
        pAdv += curve(jA.x, jA.y, left, gapY) + ' H' + f(right) + curve(right, gapY, ex, p.y) + ' ';
      }
    });
    let pOps = 'M' + f(dx) + ' ' + f(B) + ' V' + f(jO.y) + ' ';
    ops.forEach((d) => {
      const p = pos[d.id], top = p.y - p.h / 2, mid = (jO.y + top) / 2;
      const bus = top > advClear ? Math.max(mid, advClear) : mid; // 가로선은 어드바이저 아래로
      pOps += 'M' + f(jO.x) + ' ' + f(jO.y) + ' V' + f(bus) + ' H' + f(p.x) + ' V' + f(top) + ' ';
    });
    let pWork = '';
    wks.forEach((d) => {
      const pp = pos[d.op], p = pos[d.id];
      const top = p.y - p.h / 2;
      if (!lower.has(d.id)) pWork += elbow(pp.x, pp.y + pp.h / 2, p.x, top);
      else {
        const from = pp.y + pp.h / 2, gapX = pp.x + (p.x < pp.x ? -STEP / 2 : STEP / 2);
        pWork += 'M' + f(pp.x) + ' ' + f(from) + ' V' + f(from + 35) + ' H' + f(gapX) + ' V' + f(top - 25) + ' H' + f(p.x) + ' V' + f(top) + ' ';
      }
    });
    const all = Object.keys(pos).map((k) => pos[k]);
    const minX = Math.min(dx - w / 2, ...all.map((p) => p.x - p.w / 2));
    const maxX = Math.max(R, ...all.map((p) => p.x + p.w / 2));
    const minY = Math.min(dy - h / 2, ...all.map((p) => p.y - p.h / 2)) - 34;
    const maxY = Math.max(B, ...all.map((p) => p.y + p.h / 2));
    const lab = (d) => ({ x: pos[d.id].x - pos[d.id].w / 2, y: pos[d.id].y - pos[d.id].h / 2 - 26 });
    const labels = [{ t: 'COORDINATOR', x: dx - w / 2, y: dy - h / 2 - 26, c: '#d97757', k: 'co' }];
    if (advs.length) labels.push(Object.assign({ t: 'ADVISORS', c: '#a78bfa', k: 'adv' }, lab(advs[0])));
    if (ops.length) labels.push(Object.assign({ t: 'OPERATORS', c: '#6cb6ff', k: 'ops' }, lab(ops[0])));
    if (wks.length) labels.push(Object.assign({ t: 'WORKERS', c: '#5fd0b5', k: 'work' }, lab(wks[0])));
    return { pAdv, pOps, pWork, tAdv, tOps, jA, jO, pos, labels, box: { minX, maxX, minY, maxY } };
  }
  fitTree() {
    if (!this.w || !this.h) return;
    const b = this.layout(this.state).box;
    const bw = b.maxX - b.minX, bh = b.maxY - b.minY;
    const z = Math.max(0.4, Math.min(1, Math.min((this.w - 80) / bw, (this.h - 120) / bh)));
    const cx = (b.minX + b.maxX) / 2, cy = (b.minY + b.maxY) / 2;
    this.camTarget = { x: -cx * z, y: -cy * z, z };
  }
  opt() {
    const p = this.props;
    return { color: p.rippleColor ?? '#ffffff', pulse: p.pulseRadius ?? 150, trail: p.trailSize ?? 34 };
  }
  rgb(hex) {
    const h = String(hex).replace('#', '');
    const f = h.length === 3 ? h.split('').map((c) => c + c).join('') : h;
    const n = parseInt(f.slice(0, 6), 16) || 0xffffff;
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  attach() {
    const c = this.canvas;
    this.ctx = c.getContext('2d');
    this.resize = () => {
      const dpr = window.devicePixelRatio || 1;
      const r = c.getBoundingClientRect();
      this.w = r.width; this.h = r.height;
      c.width = Math.max(1, Math.round(r.width * dpr));
      c.height = Math.max(1, Math.round(r.height * dpr));
      this.ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };
    this.onMove = (e) => {
      const r = c.getBoundingClientRect();
      this.mouse.tx = e.clientX - r.left;
      this.mouse.ty = e.clientY - r.top;
      if (this.mouse.on === 0) { this.mouse.x = this.mouse.tx; this.mouse.y = this.mouse.ty; }
      this.mouse.ton = 1;
      if (e.type === 'pointermove') {
        const now = performance.now();
        const x = this.mouse.tx, y = this.mouse.ty;
        const lp = this.lastPt;
        this.vel = this.vel || { x: 0, y: 0 };
        if (lp) {
          const dt = Math.max(8, now - lp.t);
          const vx = (x - lp.x) / dt, vy = (y - lp.y) / dt;
          this.vel.x += (vx - this.vel.x) * 0.35;
          this.vel.y += (vy - this.vel.y) * 0.35;
        }
        if (!lp || Math.hypot(x - lp.x, y - lp.y) > 3) {
          this.trail = (this.trail || []).concat([{ x, y, t: now, vx: this.vel.x, vy: this.vel.y }]).slice(-90);
          this.lastPt = { x, y, t: now };
        }
      }
    };
    this.onLeave = () => { this.mouse.ton = 0; };
    this.host = c.parentElement || c;
    this.host.addEventListener('pointermove', this.onMove);
    this.host.addEventListener('pointerdown', this.onMove);
    this.host.addEventListener('pointerleave', this.onLeave);
    const bump = () => this.setState({ camTick: (this.state.camTick || 0) + 1 });
    const pulseAt = (clientX, clientY) => {
      const r = c.getBoundingClientRect();
      this.waves = (this.waves || []).concat([{ kind: 'pulse', x: clientX - r.left, y: clientY - r.top, t0: performance.now(), life: 1900, rot: Math.random() * 6.28 }]).slice(-70);
    };
    // Background: any button drags the whole view. A left press that does not move is a click (ripple).
    this.onBgDown = (e) => {
      if (e.button !== 0 && e.button !== 1 && e.button !== 2) return;
      e.preventDefault();
      if (this.state.pop) this.setState({ pop: null });
      this.camTarget = null;
      this.pan = { sx: e.clientX, sy: e.clientY, x0: this.cam.x, y0: this.cam.y, left: e.button === 0, moved: e.button !== 0 };
      try { c.setPointerCapture(e.pointerId); } catch (_) {}
      if (this.pan.moved) this.setState({ panning: true });
    };
    this.onBgMove = (e) => {
      const p = this.pan; if (!p) return;
      if (e.buttons === 0) { this.onBgUp(e); return; }
      if (!p.moved) {
        if (Math.hypot(e.clientX - p.sx, e.clientY - p.sy) < 4) return;
        p.moved = true;
        this.setState({ panning: true });
      }
      this.cam.x = p.x0 + (e.clientX - p.sx);
      this.cam.y = p.y0 + (e.clientY - p.sy);
      bump();
    };
    this.onBgUp = (e) => {
      const p = this.pan;
      if (!p) return;
      this.pan = null;
      try { if (e && e.pointerId !== undefined && c.hasPointerCapture && c.hasPointerCapture(e.pointerId)) c.releasePointerCapture(e.pointerId); } catch (_) {}
      if (p.left && !p.moved && e && e.type === 'pointerup') pulseAt(p.sx, p.sy);
      this.setState({ panning: false });
    };
    this.onWheel = (e) => {
      e.preventDefault();
      this.camTarget = null;
      const r = c.getBoundingClientRect();
      const px = e.clientX - r.left - r.width / 2;
      const py = e.clientY - r.top - r.height / 2;
      const z0 = this.cam.z;
      const unit = e.deltaMode === 1 ? 16 : 1;
      const z1 = Math.max(0.4, Math.min(4, z0 * Math.exp(-e.deltaY * unit * 0.0015)));
      const wx = (px - this.cam.x) / z0, wy = (py - this.cam.y) / z0;
      this.cam.x = px - wx * z1;
      this.cam.y = py - wy * z1;
      this.cam.z = z1;
      bump();
    };
    this.onDbl = () => { this.camTarget = null; this.cam = { x: 0, y: 0, z: 1 }; bump(); };
    c.addEventListener('pointerdown', this.onBgDown);
    c.addEventListener('pointermove', this.onBgMove);
    c.addEventListener('pointerup', this.onBgUp);
    c.addEventListener('pointercancel', this.onBgUp);
    c.addEventListener('lostpointercapture', this.onBgUp);
    this.onWinUp = (e) => { if (this.pan) this.onBgUp(e); if (this.drag) this.dragEnd(e); };
    window.addEventListener('pointerup', this.onWinUp);
    window.addEventListener('blur', this.onWinUp);
    c.addEventListener('wheel', this.onWheel, { passive: false });
    c.addEventListener('dblclick', this.onDbl);
    this.onCtx = (ev) => ev.preventDefault();
    c.addEventListener('contextmenu', this.onCtx);
    this.ro = new ResizeObserver(this.resize);
    this.ro.observe(c);
    this.resize();
    const loop = () => { this.draw(); this.raf = requestAnimationFrame(loop); };
    this.raf = requestAnimationFrame(loop);
  }
  detach() {
    if (!this.canvas) return;
    cancelAnimationFrame(this.raf);
    if (this.ro) this.ro.disconnect();
    const host = this.host || this.canvas;
    host.removeEventListener('pointermove', this.onMove);
    host.removeEventListener('pointerdown', this.onMove);
    host.removeEventListener('pointerleave', this.onLeave);
    const c = this.canvas;
    c.removeEventListener('pointerdown', this.onBgDown);
    c.removeEventListener('pointermove', this.onBgMove);
    c.removeEventListener('pointerup', this.onBgUp);
    c.removeEventListener('pointercancel', this.onBgUp);
    c.removeEventListener('lostpointercapture', this.onBgUp);
    window.removeEventListener('pointerup', this.onWinUp);
    window.removeEventListener('blur', this.onWinUp);
    c.removeEventListener('wheel', this.onWheel);
    c.removeEventListener('dblclick', this.onDbl);
    c.removeEventListener('contextmenu', this.onCtx);
  }
  componentDidMount() {
    this.clockTimer = setInterval(() => this.setState({ now: Date.now() }), 5000);
    window.addEventListener('resize', this.onWinResize);
    this.onWinResize();
    const be = this.backend;
    this.unsubscribe = be.orchestrator.onEvent((ev) => this.onEvent(ev));
    // 읽기 전용 상태(스모크 시험과 개발자 도구용).
    window.__terrariumDebug = () => ({
      coordSt: this.coordSt,
      sessions: this.defs.map((d) => ({ id: d.id, role: d.role, parent: d.op, label: d.label, model: d.model, on: !!(this.ns[d.id] || {}).on, st: (this.ns[d.id] || {}).st })),
      logs: this.logs.map((l) => l.t),
      cam: Object.assign({}, this.cam),
      win: { dx: this.state.dx, dy: this.state.dy, w: this.state.w, h: this.state.h },
      pop: this.state.pop, ws: this.state.ws.length, folder: this.state.folder,
      opPanels: Object.keys(this.opPanel).filter((k) => this.opPanel[k]),
      dragging: !!this.drag, panning: !!this.pan, term: this.termState,
      jev: { adv: Date.now() < this.jevUntil.adv, ops: Date.now() < this.jevUntil.ops }
    });
    // 사용량·계정·코디네이터 정보는 메인 프로세스가 실제로 읽은 것만 준다. 30초마다 다시 읽는다.
    const pull = () => {
      this.readCo();
      be.usage.get().then((v) => { this.usage = v; this.refresh(); });
      be.account.get().then((v) => { this.account = v; this.refresh(); });
      this.readLimits();
    };
    pull();
    this.pullTimer = setInterval(pull, 30000);
    // 사용량은 코디네이터가 답할 때마다 statusline 파일이 바뀐다. 작은 파일 하나라 3초마다 읽어 곧바로 보인다(30초면 첫 답 뒤에도 한참 "모름").
    this.usageTimer = setInterval(() => be.usage.get().then((v) => { if (JSON.stringify(v) !== JSON.stringify(this.usage)) { this.usage = v; this.refresh(); } }), 3000);
    // 업데이트 알림(설치판에서만 옴). [나중에]는 이 버전 알림만 숨긴다.
    if (be.update) {
      const onUpd = (u) => { if (u) this.setState({ upd: u }); };
      be.update.status().then(onUpd);
      be.update.onStatus(onUpd);
    }
    if (be.rules) {
      this.checkRules();
      be.rules.onChanged(() => { this.setState({ rules: null, rulesNote: '' }); this.checkRules(); this.readFolders(); });
    }
    be.folders.list().then((r) => {
      if (!r) return;
      this.folderList = r.folders || [];
      let saved = [];
      try { saved = JSON.parse(localStorage.getItem('terrarium.tabs') || '[]'); } catch (_) { saved = []; }
      const known = new Set(this.folderList.map((f) => f.path));
      const paths = saved.filter((p) => known.has(p));
      if (r.current && !paths.includes(r.current)) paths.unshift(r.current);
      const ws = paths.map((p) => { this.wsSeq += 1; return { id: this.wsSeq, name: String(p).split(/[\\/]/).filter(Boolean).pop() || p, path: p }; });
      const active = ws.find((w) => w.path === r.current);
      this.setState({ ws, activeWs: active ? active.id : 0, folder: r.current || '', folderNote: r.current ? '' : '실행 폴더가 없습니다. [새 프로젝트 만들기]로 만들거나 [다른 폴더 열기…]로 고르세요.' });
    });
  }
  componentWillUnmount() { window.removeEventListener('resize', this.onWinResize); if (this.unsubscribe) this.unsubscribe(); clearInterval(this.clockTimer); clearInterval(this.pullTimer); clearInterval(this.usageTimer); this.timers.forEach(clearTimeout); this.timers = []; this.detach(); this.canvas = null; }
  draw() {
    const ctx = this.ctx; if (!ctx) return;
    const o = this.opt();
    const m = this.mouse;
    m.x += (m.tx - m.x) * 0.18;
    m.y += (m.ty - m.y) * 0.18;
    m.on += (m.ton - m.on) * 0.08;
    const ct = this.camTarget;
    if (ct) {
      const cm = this.cam;
      cm.x += (ct.x - cm.x) * 0.1; cm.y += (ct.y - cm.y) * 0.1; cm.z += (ct.z - cm.z) * 0.1;
      if (Math.abs(ct.x - cm.x) < 0.5 && Math.abs(ct.y - cm.y) < 0.5 && Math.abs(ct.z - cm.z) < 0.002) {
        cm.x = ct.x; cm.y = ct.y; cm.z = ct.z; this.camTarget = null;
      }
      this.refresh();
    }
    // 그릴 것(파동, 마우스 자국, 움직임 고리)이 없으면 캔버스를 한 번 비운 뒤로는 매 프레임 다시 그리지 않는다.
    // 고리는 속도가 0.036을 넘어야, 자국은 점이 둘 이상이어야 보이므로 이 조건 밖에서는 그려지는 것이 없다.
    const v0 = this.vel;
    if (!(this.waves && this.waves.length) && !(this.trail && this.trail.length > 1) && !(v0 && Math.hypot(v0.x, v0.y) > 0.02)) {
      if (this.drawn) { ctx.clearRect(0, 0, this.w, this.h); this.drawn = false; }
      return;
    }
    this.drawn = true;
    ctx.clearRect(0, 0, this.w, this.h);
    const now = performance.now();
    const [r, g, b] = this.rgb(o.color);
    const col = (al) => 'rgba(' + r + ',' + g + ',' + b + ',' + Math.max(0, Math.min(1, al)).toFixed(3) + ')';
    const TAU = Math.PI * 2;
    const ring = (cx, cy, rad, a0, span, wob, ph) => {
      const n = Math.max(24, Math.round(rad * 0.6));
      ctx.beginPath();
      for (let k = 0; k <= n; k++) {
        const th = a0 + span * (k / n);
        const rr = rad * (1 + wob * Math.sin(5 * th + ph) + wob * 0.6 * Math.sin(3 * th - ph * 1.3));
        const x = cx + Math.cos(th) * rr, y = cy + Math.sin(th) * rr;
        if (k === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
      }
      ctx.stroke();
    };
    this.waves = (this.waves || []).filter((wv) => now - wv.t0 < wv.life);
    const vel = this.vel || { x: 0, y: 0 };
    vel.x *= 0.93; vel.y *= 0.93;
    const WL = 1100;
    this.trail = (this.trail || []).filter((q) => now - q.t < WL);
    const tr = this.trail;
    if (tr.length > 1) {
      const side = (sd, scale, amp) => {
        let prev = null;
        for (let i = tr.length - 1; i >= 0; i--) {
          const q = tr[i], age = now - q.t;
          const sp = Math.hypot(q.vx, q.vy);
          if (sp < 0.02) { prev = null; continue; }
          const nx = -q.vy / sp, ny = q.vx / sp;
          const spread = (12 + age * 0.075 * Math.min(1.6, sp)) * scale;
          const wob = Math.sin(age * 0.014 + sd * 1.7 + i * 0.35) * 2.2 * (age / WL);
          const back = age * 0.012;
          const pt = { x: q.x + nx * sd * (spread + wob) - (q.vx / sp) * back, y: q.y + ny * sd * (spread + wob) - (q.vy / sp) * back, a: Math.pow(1 - age / WL, 1.6) * Math.min(1, sp / 0.7) * amp };
          if (prev) {
            ctx.lineWidth = 1.2 * (0.4 + pt.a);
            ctx.strokeStyle = col(Math.min(prev.a, pt.a));
            ctx.beginPath(); ctx.moveTo(prev.x, prev.y); ctx.lineTo(pt.x, pt.y); ctx.stroke();
          }
          prev = pt;
        }
      };
      side(-1, 1, 0.6); side(1, 1, 0.6);
      side(-1, 0.55, 0.28); side(1, 0.55, 0.28);
    }
    const spd = Math.hypot(vel.x, vel.y);
    const fv = Math.min(1, spd / 0.9);
    if (fv > 0.04 && m.on > 0.1) {
      const ang = Math.atan2(vel.y, vel.x);
      for (let k = 0; k < 3; k++) {
        const rad = 11 + k * 6 + fv * 8;
        const span = Math.PI * (0.42 - k * 0.05);
        ctx.lineWidth = 1.6 - k * 0.4;
        ctx.strokeStyle = col(fv * (0.8 - k * 0.24));
        const cx = m.tx - Math.cos(ang) * (4 + k * 7), cy = m.ty - Math.sin(ang) * (4 + k * 7);
        ring(cx, cy, rad, ang - span, span * 2, 0.035 * fv, now / 140 + k);
      }
    }
    for (const wv of this.waves) {
      const p = (now - wv.t0) / wv.life;
      const ph = (now - wv.t0) / 180;
      if (wv.kind === 'trail') {
        const e = 1 - Math.pow(1 - p, 2);
        ctx.lineWidth = 1;
        ctx.strokeStyle = col(0.5 * (1 - p) * wv.k);
        ring(wv.x, wv.y, 3 + e * o.trail * wv.k, 0, TAU, 0.04, ph);
      } else {
        const R = o.pulse, rings = 5;
        if (p < 0.22) {
          const sp = p / 0.22;
          ctx.fillStyle = col(0.35 * (1 - sp));
          ctx.beginPath(); ctx.arc(wv.x, wv.y, 4 + sp * 14, 0, TAU); ctx.fill();
        }
        for (let i = 0; i < rings; i++) {
          const lp = (p - i * 0.09) / 0.72;
          if (lp <= 0 || lp >= 1) continue;
          const e = 1 - Math.pow(1 - lp, 2.4);
          const rad = 5 + e * R * (1 - i * 0.11);
          const fade = Math.pow(1 - lp, 1.3) * (0.9 - i * 0.14);
          const wob = (0.045 - i * 0.006) * (1 - lp * 0.7);
          const phs = ph * 0.6 + wv.rot + i * 0.9;
          ctx.lineWidth = Math.max(0.6, (8 - i) * (1 - lp) * 0.9);
          ctx.strokeStyle = col(fade * 0.1);
          ring(wv.x, wv.y, Math.max(2, rad - 5 - i), 0, TAU, wob, phs);
          ctx.lineWidth = Math.max(0.5, (2.4 - i * 0.3) * (1 - lp * 0.8));
          ctx.strokeStyle = col(fade);
          ring(wv.x, wv.y, rad, 0, TAU, wob, phs);
        }
      }
    }
  }
  renderVals() {
    const s = this.state;
    const geo = this.layout(s);
    const roleColor = { adv: '#a78bfa', op: '#6cb6ff', wk: '#5fd0b5' };
    const roleBorder = { adv: 'rgba(167,139,250,0.5)', op: 'rgba(108,182,255,0.5)', wk: 'rgba(95,208,181,0.5)' };
    const stColor = { SPAWNING: '#8a877f', REVIEWING: '#f4d58d', WORKING: '#f4d58d', DONE: '#5fd0b5', ERROR: '#f07a73' };
    const act = { SPAWNING: '세션 시작 중…', REVIEWING: '계획 검토 중…', WORKING: '작업 중…', DONE: '✓ 완료 · 상위 세션에 보고', ERROR: '✗ 오류' };
    const task = this.task;
    const nodes = this.defs.map((d) => {
      const n = this.ns[d.id] || {};
      const p = geo.pos[d.id];
      const msg = d.task || task;
      const activity = n.out || act[n.st] || '';
      return {
        label: d.label, parent: d.role === 'wk' ? d.parent + ' · ' + this.modelInfo(this.modelKey(d)).name : d.parent, msg, activity,
        tap: this.nodeTap[d.id],
        x: Math.round(p.x), y: Math.round(p.y), w: p.w, h: p.h,
        op: n.on ? 1 : 0, sc: n.on ? 1 : 0.92, pe: n.on ? 'auto' : 'none',
        cur: s.nodeDrag === d.id ? 'grabbing' : 'grab', z: s.nodeDrag === d.id ? 5 : 1,
        grab: this.nodeGrab[d.id], rs: this.nodeRs[d.id], move: this.dragMove, end: this.dragEnd,
        color: roleColor[d.role], border: roleBorder[d.role],
        status: n.st || 'IDLE', stColor: stColor[n.st] || '#8a877f'
      };
    });
    const pillOf = (st) => ({
      WORKING: ['running', '#f0835f', 'rgba(217,119,87,0.16)'],
      REVIEWING: ['running', '#f0835f', 'rgba(217,119,87,0.16)'],
      SPAWNING: ['starting', '#f4d58d', 'rgba(244,213,141,0.12)'],
      DONE: ['done', '#5fd0b5', 'rgba(95,208,181,0.14)']
    }[st] || ['idle', '#8a877f', 'rgba(138,135,127,0.14)']);
    const opPanels = this.defs.filter((d) => d.role === 'op' && this.opPanel[d.id] && (this.ns[d.id] || {}).on).map((opDef) => {
      const id = opDef.id;
      const pp = geo.pos[id];
      const ws = this.defs.filter((d) => d.role === 'wk' && d.op === id && (this.ns[d.id] || {}).on);
      let running = 0;
      const rows = ws.map((d) => {
        const st = (this.ns[d.id] || {}).st || '';
        const pl = st === 'ERROR' ? ['error', '#f07a73', 'rgba(240,122,115,0.14)'] : pillOf(st);
        if (pl[0] === 'running') running++;
        return Object.assign(this.modelFlags(this.modelKey(d)), {
          sub: d.label + ' · ' + (d.task || ''),
          status: pl[0], pillC: pl[1], pillBg: pl[2]
        });
      });
      return {
        title: opDef.label.toUpperCase(),
        count: running + '/' + ws.length + ' running',
        x: Math.round(pp.x), y: Math.round(pp.y + pp.h / 2 + 10), w: Math.max(300, Math.round(pp.w)),
        rows,
        note: ws.length ? '모델은 하네스 라우팅(Jev)이 이슈마다 정합니다.' : '이 하달은 워커를 부르지 않았습니다.',
        close: () => { this.opPanel[id] = false; this.refresh(); }
      };
    });
    const groupLabels = geo.labels.map((l) => ({
      t: l.t, x: Math.round(l.x), y: Math.round(l.y), c: l.c,
      op: l.k === 'co' ? (task ? 1 : 0) : (this.links[l.k] ? 1 : 0)
    }));
    const jevNow = Date.now();
    const jev = (role, j, rgb, hex, rot) => {
      const on = jevNow < (this.jevUntil || {})[role];
      const shown = this.links[role] || on ? 1 : 0; // 세션이 사라진 뒤의 판정(리뷰어)도 보인다
      return {
        x: Math.round(j.x), y: Math.round(j.y), rot,
        op: shown ? (on ? 1 : 0.5) : 0, sc: on ? 1.12 : 1,
        bc: on ? hex : '#3a3935', c: on ? hex : '#6b6964',
        glow: on ? '0 0 0 4px rgba(' + rgb + ',0.16), 0 0 22px rgba(' + rgb + ',0.6)' : 'none',
        trunk: on ? 1 : 0, label: on ? 'active' : 'idle'
      };
    };
    const jevA = jev('adv', geo.jA, '167,139,250', '#a78bfa', 180);
    const jevO = jev('ops', geo.jO, '108,182,255', '#6cb6ff', -90);
    const coordColor = this.termState !== 'running' ? '#6b6964' : ({ READY: '#8a877f', THINKING: '#f4d58d', DELEGATING: '#f4d58d', DONE: '#5fd0b5', ERROR: '#f07a73' }[this.coordSt] || '#8a877f');
    const coordBusy = this.coordSt === 'THINKING' || this.coordSt === 'DELEGATING';
    const live = (coordBusy ? 1 : 0) + this.defs.filter((d) => { const n = this.ns[d.id]; return n && n.on && (n.st === 'SPAWNING' || n.st === 'REVIEWING' || n.st === 'WORKING'); }).length;
    const clock = new Date(s.now || Date.now()).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }).toLowerCase().replace(' ', '');
    return {
      liveCount: live, liveDot: live > 0 ? '#5fd0b5' : '#6b6964', clock, jevA, jevO, opPanels,
      wsTabs: (s.ws || []).map((w) => {
        const on = w.id === s.activeWs;
        return {
          name: w.name, pressed: on ? 'true' : 'false',
          bg: on ? 'rgba(217,119,87,0.14)' : 'transparent', bc: on ? 'rgba(217,119,87,0.55)' : '#2e2d2a',
          c: on ? '#f3ebe6' : '#a8a59c', xc: on ? '#f07a73' : '#6b6964',
          select: () => this.selectWs(w.id), close: () => this.closeWs(w.id)
        };
      }),
      wsCount: (s.ws || []).length,
      addWs: this.addWs,
      openProjects: this.openProjects,
      folder: s.folder ? ((this.folderList.find((f) => f.path === s.folder) || { name: String(s.folder).split(/[\\/]/).filter(Boolean).pop() || s.folder }).name) : '실행 폴더 없음',
      folderPath: s.folder || '실행 폴더 없음',
      folderNote: s.folderNote || '실행 폴더 = 하네스가 설치된 폴더(harness.json). 일반 프로젝트를 고르면 설치할지 묻습니다.',
      folders: this.folderList.map((f) => ({
        name: f.name, path: f.path, current: f.path === s.folder,
        bg: f.path === s.folder ? 'rgba(217,119,87,0.12)' : 'transparent',
        pick: () => this.pickFolder(f)
      })),
      browseFolder: this.browseFolder, openNew: this.openNew,
      np: (() => {
        const n = s.np;
        if (!n) return { show: false };
        const ready = this.npReady();
        const label = (id) => (this.npModels.find((m) => m.id === id) || { label: id }).label || id;
        const role = (key, title, fallback) => ({
          title, value: n[key] ? label(n[key]) : fallback, open: n.list === key, toggle: this.npList(key), expanded: n.list === key ? 'true' : 'false',
          options: [{ id: '', label: fallback }].concat(this.npModels).map((m) => ({
            label: m.label || m.id, pick: this.npModel(key, m.id), on: m.id === n[key], bg: m.id === n[key] ? 'rgba(217,119,87,0.12)' : 'transparent'
          }))
        });
        return {
          show: true, name: n.name, repo: n.repo, busy: n.busy,
          project: n.project ? nameOf(n.project) : '폴더 고르기', projectPath: n.project || '비우면 시험용 메모 프로그램으로 만듭니다', hasProject: Boolean(n.project),
          projectColor: n.project ? '#e8e6e1' : '#a8a59c',
          main: [role('coordinator', '코디네이터', '기본값 (Claude Code가 정한 모델)')],
          extra: n.more ? [role('operator', '오퍼레이터', '기본값 (작업은 최신 Sonnet)')] : [],
          more: n.more, moreExpanded: n.more ? 'true' : 'false', moreDeg: n.more ? 180 : 0,
          error: n.error, output: n.output, hasOutput: Boolean(n.output),
          notReady: !ready, createBg: ready ? '#d97757' : '#3a3935', createColor: ready ? '#1a0f0a' : '#8a877f', createText: n.busy ? '만드는 중…' : '생성'
        };
      })(),
      npDialog: this.npDialog, npKey: this.npKey, npPick: this.npPick, npClear: this.npClear, npName: this.npName, npRepo: this.npRepo, npMore: this.npMore, npClose: this.closeNew, npCreate: this.create,
      co: this.co, account: this.account, appVersion: this.appVersion,
      // 한 줄 요약(위쪽 단추, 설정 팝업): 아이콘 + 대표 %. 대표 %를 못 읽은 계정은 "–%" 대신 "–".
      limitsTop: (() => {
        const rows = this.limitRows;
        if (rows === null) return { chips: [], empty: true, emptyText: '읽는 중…', title: '사용량을 읽는 중입니다' };
        const chips = rows.filter((r) => r.chip).map((r) => ({
          name: r.name, ...iconFlags(r.icon),
          text: r.pct === null ? '–' : r.pct + '%',
          color: r.pct !== null && r.pct >= 90 ? '#f07a73' : '#e8e6e1',
          title: r.name + (r.pct === null ? ' ' + r.brief : ' ' + r.pct + '%' + (r.remain ? ' · 초기화까지 ' + r.remain : ''))
        }));
        return { chips, empty: chips.length === 0, emptyText: '읽을 수 있는 한도 없음', title: chips.map((c) => c.title).join(' / ') || '사용량' };
      })(),
      usageNote: this.usage.note || '',
      openSettings: this.openSettings,
      upd: (() => {
        const u = s.upd || { state: 'idle' };
        const v = u.version ? '(' + u.version + ')' : '';
        const show = (u.state === 'available' || u.state === 'downloading' || u.state === 'ready' || u.state === 'error') && s.updHidden !== u.state + (u.version ? ' ' + u.version : '');
        const text = u.state === 'available' ? '새 버전' + v + '이 있습니다. [업데이트]를 누르면 받아서 설치하고 다시 켭니다.'
          : u.state === 'ready' ? '새 버전' + v + '을 설치하고 다시 켜는 중…'
          : u.state === 'error' ? '새 버전' + v + '을 받지 못했습니다. 다음 확인 때 다시 알립니다.'
          : '새 버전' + v + '을 받는 중… ' + (u.percent || 0) + '%. 다 받으면 자동으로 설치하고 다시 켭니다.';
        return { show, text, canApply: u.state === 'available', canLater: u.state === 'available' || u.state === 'error', dot: u.state === 'error' ? '#f07a73' : '#5fd0b5' };
      })(),
      updInstall: this.updInstall, updLater: this.updLater,
      rules: (() => {
        const r = s.rules || {};
        const outdated = r.state === 'outdated' && s.rulesHidden !== r.run;
        const text = s.rulesBusy ? '규칙을 갱신하는 중…' : s.rulesNote || (outdated ? '이 실행 폴더의 규칙이 지금 앱 버전과 다릅니다(파일 ' + (r.files || []).length + '개). 적용하면 옛 파일을 남기고 코디네이터를 다시 띄웁니다.' : '');
        const u = s.upd || {};
        const updShown = (u.state === 'available' || u.state === 'downloading' || u.state === 'ready' || u.state === 'error') && s.updHidden !== u.state + (u.version ? ' ' + u.version : '');
        return { show: Boolean(text), text, canApply: outdated && !s.rulesBusy, later: s.rulesNote ? '닫기' : '나중에', top: updShown ? '64px' : '12px' };
      })(),
      rulesApply: this.rulesApply, rulesClose: this.rulesClose,
      preview: Boolean(this.preview),
      // 미리보기 설명은 위쪽에 둔다(아래는 워커 줄을 가린다). 업데이트·규칙 알림이 있으면 그 아래.
      previewTop: (() => {
        const u = s.upd || {};
        const upd = (u.state === 'available' || u.state === 'downloading' || u.state === 'ready' || u.state === 'error') && s.updHidden !== u.state + (u.version ? ' ' + u.version : '');
        const rules = Boolean(s.rulesNote || s.rulesBusy || ((s.rules || {}).state === 'outdated' && s.rulesHidden !== (s.rules || {}).run));
        return (upd || rules ? 12 + (upd ? 52 : 0) + (rules ? 98 : 0) : 4) + 'px';
      })(),
      pop: { folder: s.pop === 'folder', settings: s.pop === 'settings', limits: s.pop === 'limits' },
      toggleLimits: this.toggleLimits,
      limitRows: (this.limitRows || []).map((r) => {
        const open = Boolean((s.limOpen || {})[r.name]);
        return {
          name: r.name, role: r.role, state: r.state, note: r.note, hasNote: Boolean(r.note),
          stateColor: r.state === '연결됨' || r.state === '키 있음' ? '#5fd0b5' : (r.state === '모름' ? '#8a877f' : '#f07a73'),
          meters: r.meters, ...iconFlags(r.icon),
          // 간략 탭의 한 줄: 대표 %가 있으면 굵게, 없으면 짧은 이유를 흐리게
          remain: r.remain ? r.remain : '',
          right: r.pct === null ? r.brief : r.pct + '%',
          rightColor: r.pct === null ? '#8a877f' : (r.pct >= 90 ? '#f07a73' : '#e8e6e1'),
          rightWeight: r.pct === null ? 400 : 700,
          rightSize: r.pct === null ? 11 : 13,
          open, openDeg: open ? 90 : 0, toggle: this.toggleLimRow(r.name)
        };
      }),
      limitsLoading: this.limitRows === null,
      limBrief: (s.limTab || 'brief') === 'brief',
      limDetail: s.limTab === 'detail',
      limBriefBg: (s.limTab || 'brief') === 'brief' ? '#3a3b46' : 'transparent',
      limDetailBg: s.limTab === 'detail' ? '#3a3b46' : 'transparent',
      limBriefColor: (s.limTab || 'brief') === 'brief' ? '#e8e6e1' : '#a8a59c',
      limDetailColor: s.limTab === 'detail' ? '#e8e6e1' : '#a8a59c',
      setLimBrief: this.setLimTab('brief'), setLimDetail: this.setLimTab('detail'), refreshLimits: this.refreshLimits,
      popL: Math.round(s.lpX + s.lpW + 8), popR: Math.round(s.rpR + s.rpW + 8),
      toggleFolder: this.toggleFolder, toggleSettings: this.toggleSettings, closePop: this.closePop,
      lpX: Math.round(s.lpX), lpY: Math.round(s.lpY), lpW: Math.round(s.lpW),
      rpR: Math.round(s.rpR), rpY: Math.round(s.rpY), rpW: Math.round(s.rpW),
      rpGrab: this.rpGrab, rpRs: this.rpRs, rpCursor: s.rpDrag ? 'grabbing' : 'grab',
      panelGrab: this.panelGrab, panelRs: this.panelRs, panelCursor: s.panelDrag ? 'grabbing' : 'grab',
      geo, nodes, groupLabels, logs: this.logs, linkOp: this.links,
      coordSt: this.termState === 'running' ? this.coordSt : (this.termState === 'ended' ? 'ENDED' : 'OFFLINE'), coordColor,
      // 터미널은 화면 배율을 되돌려 1배로 그린다(글자 선명, 마우스 선택 위치 맞음).
      setTermHost: this.setTermHost,
      termPct: (this.cam.z * 100).toFixed(3), termInv: (1 / this.cam.z).toFixed(5),
      lastLog: this.logs.length ? this.logs[this.logs.length - 1] : { t: '지시를 코디네이터 터미널에 치세요. 하달된 만큼만 아래에 Operator·Worker가 뜹니다.', c: '#8a877f' },
      setCanvas: this.setCanvas, background: this.props.background ?? '#0e0d0b',
      winDx: Math.round(s.dx), winDy: Math.round(s.dy), winW: Math.round(s.w), winH: Math.round(s.h),
      barCursor: s.dragging ? 'grabbing' : 'grab',
      bgCursor: s.panning ? 'grabbing' : 'default',
      stageTransform: 'translate(' + this.cam.x.toFixed(1) + 'px, ' + this.cam.y.toFixed(1) + 'px) scale(' + this.cam.z.toFixed(4) + ')',
      zoomPct: Math.round(this.cam.z * 100),
      grabBar: this.grabBar, rs: this.rs, dragMove: this.dragMove, dragEnd: this.dragEnd
    };
  }
}

DC.mount(Component, document.getElementById('screen'), document.getElementById('root'), {});
