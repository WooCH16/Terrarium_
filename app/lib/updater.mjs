// 앱 업데이트 알림: GitHub 릴리스에 새 버전이 올라오면 관제탑에 알리기만 한다. 받기와 설치는 사용자가 [업데이트]를 눌러야 시작한다.
// [업데이트] 한 번이면 받고, 다 받으면 자동으로 깔고 다시 켠다. 누르지 않으면 아무것도 받지도 깔지도 않는다.
// electron-updater를 끼워 받아 시험에서는 가짜를 쓴다. 설치판(app.isPackaged)에서만 켠다.

export const UPDATE_EVERY_MS = 60 * 60 * 1000;
export const UPDATE_FIRST_MS = 10 * 1000;

// updater: electron-updater의 autoUpdater 모양(on, checkForUpdates, downloadUpdate, quitAndInstall)
// send(status): 관제탑에 상태를 알림 { state: idle|available|downloading|ready|error, version?, percent?, message? }
// beforeInstall(): 깔고 다시 켜기 직전에 부른다(창 닫기 확인을 건너뛰게 하는 데 쓴다)
export class UpdateNotifier {
  constructor(updater, { send = () => {}, log = () => {}, beforeInstall = () => {} } = {}) {
    this.updater = updater;
    this.send = send;
    this.log = log;
    this.beforeInstall = beforeInstall;
    this.status = { state: 'idle' };
    this.timers = [];
    this.wantInstall = false;
    updater.autoDownload = false;
    updater.autoInstallOnAppQuit = false;
    updater.on('update-available', (info) => {
      // 사용자가 이미 [업데이트]를 눌러 받는 중이면 상태를 덮지 않는다.
      if (this.status.state === 'downloading' || this.status.state === 'ready') return;
      this.set({ state: 'available', version: info?.version });
    });
    updater.on('download-progress', (p) => {
      if (this.status.state !== 'downloading') return;
      const percent = Math.floor(p?.percent ?? 0);
      if (percent !== this.status.percent) this.set({ ...this.status, percent });
    });
    updater.on('update-downloaded', (info) => {
      this.set({ state: 'ready', version: info?.version ?? this.status.version });
      if (this.wantInstall) this.install();
    });
    updater.on('error', (e) => {
      this.log(`업데이트 확인 실패: ${e?.message ?? e}`);
      // 확인만 실패하면 조용히 둔다(다음 확인 때 다시). 받는 중 실패만 알린다.
      if (this.status.state === 'downloading') this.fail(e);
    });
  }

  set(status) { this.status = status; this.send(status); }

  fail(e) {
    this.wantInstall = false;
    this.set({ state: 'error', version: this.status.version, message: String(e?.message ?? e).slice(0, 200) });
  }

  check() {
    if (this.status.state === 'ready' || this.status.state === 'downloading') return Promise.resolve(null);
    return Promise.resolve().then(() => this.updater.checkForUpdates()).catch((e) => { this.log(`업데이트 확인 실패: ${e?.message ?? e}`); return null; });
  }

  start({ firstMs = UPDATE_FIRST_MS, everyMs = UPDATE_EVERY_MS, setTimer = setTimeout, setEvery = setInterval } = {}) {
    this.timers.push(setTimer(() => this.check(), firstMs));
    this.timers.push(setEvery(() => this.check(), everyMs));
  }

  // [업데이트]: 찾아 둔 새 버전을 받고, 다 받으면 자동으로 깔고 다시 켠다. 찾아 둔 것이 없으면 아무것도 하지 않는다.
  apply() {
    if (this.status.state === 'ready') return this.install();
    if (this.status.state !== 'available') return false;
    this.wantInstall = true;
    this.set({ state: 'downloading', version: this.status.version, percent: 0 });
    Promise.resolve().then(() => this.updater.downloadUpdate()).catch((e) => {
      this.log(`업데이트 받기 실패: ${e?.message ?? e}`);
      if (this.status.state === 'downloading') this.fail(e);
    });
    return true;
  }

  // 받아 둔 업데이트를 지금 깐다: 조용히 깔고 다시 켠다.
  install() {
    if (this.status.state !== 'ready') return false;
    this.beforeInstall();
    this.updater.quitAndInstall(true, true);
    return true;
  }
}
