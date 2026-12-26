// app/preload.cjs와 같은 window.terrarium. 통로만 ipcRenderer에서 window.ipc(wry)로 바뀐다.
// 여기는 화면과 같은 세계라 검사는 모두 Rust 쪽 처리기에서 한다(이 파일의 검사는 믿지 않는다).
(() => {
  if (window.__terrariumBridge || window.top !== window) return;
  const pending = new Map();
  const listeners = new Map();
  let seq = 0;
  const post = (message) => window.ipc.postMessage(JSON.stringify(message));
  const invoke = (channel, arg) => new Promise((resolve, reject) => { const id = ++seq; pending.set(id, { resolve, reject }); post({ id, channel, arg }); });
  const send = (channel, arg) => post({ channel, arg });
  const listen = (channel, fn) => { if (!listeners.has(channel)) listeners.set(channel, new Set()); listeners.get(channel).add(fn); };
  Object.defineProperty(window, '__terrariumBridge', {
    value: Object.freeze({
      reply(id, ok, value) { const p = pending.get(id); if (!p) return; pending.delete(id); if (ok) p.resolve(value); else p.reject(new Error(value)); },
      emit(channel, payload) { for (const fn of listeners.get(channel) ?? []) fn(payload); },
      invoke,
    }),
  });
  // 메뉴 단축키(F5 다시 읽기, Ctrl+Shift+I 개발자 도구). Ctrl+R은 터미널이 쓴다.
  addEventListener('keydown', (e) => {
    if (e.key === 'F5') { e.preventDefault(); send('menu:reload'); }
    else if (e.ctrlKey && e.shiftKey && (e.key === 'I' || e.key === 'i')) { e.preventDefault(); send('menu:devtools'); }
  }, true);

  // 화면에서 난 오류를 이 PC의 기록에 남긴다. 무엇을 남기고 가릴지는 Rust가 정한다(report.rs).
  const report = (error, at) => {
    try {
      const stack = /(http:\/\/app\.localhost\/[^\s)]*?):(\d+):(\d+)/.exec(String(error?.stack ?? ''));
      send('reports:error', { message: String(error?.message ?? error ?? '').slice(0, 500), file: at?.filename || stack?.[1] || '', line: at?.lineno || Number(stack?.[2] ?? 0), col: at?.colno || Number(stack?.[3] ?? 0) });
    } catch { /* 기록하지 못해도 화면은 그대로 돈다 */ }
  };
  // "ResizeObserver loop"은 브라우저가 다음 그리기로 미뤘다는 알림이지 오류가 아니다
  addEventListener('error', (e) => { if (e.message && !e.message.startsWith('ResizeObserver loop')) report(e.error ?? e.message, e); });
  addEventListener('unhandledrejection', (e) => report(e.reason));

  const api = {
    preflight: (repo) => invoke('preflight', { repo }),
    keyStatus: () => invoke('keys:status'),
    setKey: (name, value) => invoke('keys:set', { name, value }),
    openLogin: (which) => invoke('login:open', { which }),
    gemini: (run) => invoke('gemini:get', { run }),
    setGemini: (run, cli) => invoke('gemini:set', { run, cli }),
    verifyGemini: (run) => invoke('gemini:verify', { run }),
    // 역할마다 쓸 모델(실행 폴더마다): 회사의 연결 상태와 모델 목록, 고른 것 저장
    models: {
      get: (run) => invoke('models:get', { run }),
      set: (run, pick) => invoke('models:set', { run, pick }),
    },
    pickProject: () => invoke('project:pick'),
    agents: () => invoke('agents:list'),
    // 오퍼레이터 컴퓨터 목록(이름과 주소)
    computers: () => invoke('computers:get'),
    saveComputers: (computers) => invoke('computers:set', { computers }),
    // 오퍼레이터를 돌릴 곳(docs/plans/plan-remote-operator.md). 토큰은 넣기만 하고 읽지 못한다
    remote: {
      get: () => invoke('remote:get'),
      set: (name) => invoke('remote:set', { name }),
      token: (value) => invoke('remote:token', { value }),
      check: (name) => invoke('remote:check', { name }),
      clean: (name, run) => invoke('remote:clean', { name, run }),
    },
    // 오퍼레이터 서버를 그 컴퓨터에 계속 켜 두고 1시간마다 확인한다(docs/plans/plan-operator-server.md)
    server: {
      get: () => invoke('server:get'),
      set: (on) => invoke('server:set', { on }),
      check: () => invoke('server:check'),
      onStatus: (fn) => listen('server:status', fn),
    },
    // 앱 오류 기록(이 PC)과 개발자에게 보내기(켠 때만)
    reports: {
      get: () => invoke('reports:get'),
      set: (on) => invoke('reports:set', { on }),
      clear: () => invoke('reports:clear'),
      open: () => invoke('reports:open'),
    },
    install: (input) => invoke('install', input),
    listRuns: () => invoke('runs:list'),
    selectRun: (run) => invoke('runs:select', { run }),
    addRun: () => invoke('runs:add'),
    status: (run) => invoke('status', { run }),
    openUrl: (url) => invoke('open:url', { url }),
    onSettingsTab: (fn) => listen('settings:tab', fn),
    getSettings: () => invoke('settings:get'),
    saveSettings: (s) => invoke('settings:save', s),
    closeSettings: () => invoke('settings:close'),
    orchestrator: {
      onEvent: (fn) => {
        listen('orchestrator:event', fn);
        return () => listeners.get('orchestrator:event')?.delete(fn);
      },
    },
    app: { info: () => invoke('app:info') },
    rules: {
      status: () => invoke('rules:status'),
      apply: () => invoke('rules:apply'),
      onChanged: (fn) => listen('rules:changed', fn),
    },
    update: {
      status: () => invoke('update:status'),
      install: () => invoke('update:install'),
      onStatus: (fn) => listen('update:status', fn),
    },
    appVersion: () => invoke('app:version'),
    workerLimit: (run) => invoke('workers:limit', { run }),
    setWorkerLimit: (run, value) => invoke('workers:limit:set', { run, value }),
    usage: { get: () => invoke('usage:get'), limits: () => invoke('limits:get') },
    account: { get: () => invoke('account:get') },
    // 모든 프로젝트 화면: 아는 실행 폴더마다의 상태
    projects: { list: () => invoke('projects:list'), titles: (run, numbers) => invoke('projects:titles', { run, numbers }) },
    folders: {
      list: () => invoke('folders:list'),
      select: (path) => invoke('folders:select', { path }),
      pick: () => invoke('folders:pick'),
    },
    terminal: {
      base: __XTERM_BASE__,
      start: (opts) => invoke('term:start', opts),
      input: (data) => send('term:input', data),
      resize: (cols, rows) => send('term:resize', { cols, rows }),
      onData: (fn) => listen('term:data', fn),
      onExit: (fn) => listen('term:exit', fn),
      onRetry: (fn) => listen('term:retry', fn),
      openSettings: (tab) => invoke('settings:open', { tab }),
      testgo: () => send('testgo:start'),
      openLink: (url) => invoke('term:open-link', { url }),
    },
  };
  const freeze = (o) => { for (const v of Object.values(o)) if (v && typeof v === 'object') freeze(v); return Object.freeze(o); };
  Object.defineProperty(window, 'terrarium', { value: freeze(api), enumerable: true });
})();
