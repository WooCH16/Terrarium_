// 렌더러에 여는 API는 이것뿐이다(contextIsolation). Node·파일 시스템은 열지 않는다.
// 관제탑 화면은 terminal 묶음만, 설정 창은 나머지를 쓴다.
const { contextBridge, ipcRenderer } = require('electron');

const listen = (channel, fn) => ipcRenderer.on(channel, (_e, payload) => fn(payload));

contextBridge.exposeInMainWorld('terrarium', {
  preflight: (repo) => ipcRenderer.invoke('preflight', { repo }),
  keyStatus: () => ipcRenderer.invoke('keys:status'),
  setKey: (name, value) => ipcRenderer.invoke('keys:set', { name, value }),
  openLogin: (which) => ipcRenderer.invoke('login:open', { which }),
  // Gemini 워커(실행 폴더마다): 상태 읽기, 저장, [agy 확인하기]
  gemini: (run) => ipcRenderer.invoke('gemini:get', { run }),
  setGemini: (run, cli) => ipcRenderer.invoke('gemini:set', { run, cli }),
  verifyGemini: (run) => ipcRenderer.invoke('gemini:verify', { run }),
  // 설정 화면의 에이전트 목록(설치 여부·경로·모델·코디네이터 허용 도구)
  agents: () => ipcRenderer.invoke('agents:list'),
  // 오퍼레이터 컴퓨터 목록(이름과 주소)
  computers: () => ipcRenderer.invoke('computers:get'),
  saveComputers: (computers) => ipcRenderer.invoke('computers:set', { computers }),
  remote: {
    get: () => ipcRenderer.invoke('remote:get'),
    set: (name) => ipcRenderer.invoke('remote:set', { name }),
    token: (value) => ipcRenderer.invoke('remote:token', { value }),
    check: (name) => ipcRenderer.invoke('remote:check', { name }),
    clean: (name, run) => ipcRenderer.invoke('remote:clean', { name, run }),
  },
  server: {
    get: () => ipcRenderer.invoke('server:get'),
    set: (on) => ipcRenderer.invoke('server:set', { on }),
    check: () => ipcRenderer.invoke('server:check'),
    onStatus: (fn) => listen('server:status', fn),
  },
  models: {
    get: (run) => ipcRenderer.invoke('models:get', { run }),
    set: (run, pick) => ipcRenderer.invoke('models:set', { run, pick }),
  },
  reports: {
    get: () => ipcRenderer.invoke('reports:get'),
    set: (on) => ipcRenderer.invoke('reports:set', { on }),
    clear: () => ipcRenderer.invoke('reports:clear'),
    open: () => ipcRenderer.invoke('reports:open'),
  },
  pickProject: () => ipcRenderer.invoke('project:pick'),
  install: (input) => ipcRenderer.invoke('install', input),
  listRuns: () => ipcRenderer.invoke('runs:list'),
  selectRun: (run) => ipcRenderer.invoke('runs:select', { run }),
  addRun: () => ipcRenderer.invoke('runs:add'),
  status: (run) => ipcRenderer.invoke('status', { run }),
  openUrl: (url) => ipcRenderer.invoke('open:url', { url }),
  onSettingsTab: (fn) => listen('settings:tab', fn),
  // 설정 화면(본창 안): 기억한 값 읽기, [저장], 관제탑으로 돌아가기
  getSettings: () => ipcRenderer.invoke('settings:get'),
  saveSettings: (s) => ipcRenderer.invoke('settings:save', s),
  closeSettings: () => ipcRenderer.invoke('settings:close'),
  // 관제탑(app/tower): 하네스 기록에서 나온 세션 이벤트(읽기 전용). 이벤트 모양은 docs/app-screen.md
  orchestrator: {
    onEvent: (fn) => {
      const l = (_e, ev) => fn(ev);
      ipcRenderer.on('orchestrator:event', l);
      return () => ipcRenderer.removeListener('orchestrator:event', l);
    },
  },
  // 관제탑 위쪽 칸: 코디네이터 정보, 사용량, 계정, 실행 폴더(실제로 읽은 값만)
  app: { info: () => ipcRenderer.invoke('app:info') },
  // 실행 폴더의 규칙 갱신 알림 { state: current|outdated|other|unknown, files }, [적용]
  rules: {
    status: () => ipcRenderer.invoke('rules:status'),
    apply: () => ipcRenderer.invoke('rules:apply'),
    onChanged: (fn) => listen('rules:changed', fn),
  },
  // 업데이트 알림: 상태 { state: idle|available|downloading|ready|error, version, percent }, [업데이트](받고 깔기)
  update: {
    status: () => ipcRenderer.invoke('update:status'),
    install: () => ipcRenderer.invoke('update:install'),
    onStatus: (fn) => listen('update:status', fn),
  },
  appVersion: () => ipcRenderer.invoke('app:version'),
  // 동시 워커 수(실행 폴더마다): 상태 읽기, 자동 또는 1~6 저장
  workerLimit: (run) => ipcRenderer.invoke('workers:limit', { run }),
  setWorkerLimit: (run, value) => ipcRenderer.invoke('workers:limit:set', { run, value }),
  usage: { get: () => ipcRenderer.invoke('usage:get'), limits: () => ipcRenderer.invoke('limits:get') },
  account: { get: () => ipcRenderer.invoke('account:get') },
  // 모든 프로젝트 화면: 아는 실행 폴더마다의 상태(이 판에는 없어 null)
  projects: { list: () => ipcRenderer.invoke('projects:list'), titles: (run, numbers) => ipcRenderer.invoke('projects:titles', { run, numbers }) },
  folders: {
    list: () => ipcRenderer.invoke('folders:list'),
    select: (path) => ipcRenderer.invoke('folders:select', { path }),
    pick: () => ipcRenderer.invoke('folders:pick'),
  },
  // 코디네이터 터미널(관제탑의 코디네이터 창)
  terminal: {
    // xterm 파일의 위치(앱 의존성, 설치본은 app.asar 안)
    base: ipcRenderer.sendSync('term:base'),
    start: (opts) => ipcRenderer.invoke('term:start', opts),
    input: (data) => ipcRenderer.send('term:input', data),
    resize: (cols, rows) => ipcRenderer.send('term:resize', { cols, rows }),
    onData: (fn) => listen('term:data', fn),
    onExit: (fn) => listen('term:exit', fn),
    onRetry: (fn) => listen('term:retry', fn),
    openSettings: (tab) => ipcRenderer.invoke('settings:open', { tab }),
    // /testgo: 화면 시험(가짜 세션 이벤트, 1분 뒤 원래 화면)
    testgo: () => ipcRenderer.send('testgo:start'),
    // 터미널 링크를 기본 브라우저로(http·https만, 메인 프로세스가 다시 검사)
    openLink: (url) => ipcRenderer.invoke('term:open-link', { url }),
  },
});
