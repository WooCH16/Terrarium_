// electron -r 로 main.js보다 먼저 읽혀, ipcMain.handle의 결과와 화면으로 보내는 이벤트를 IPC_RECORD 파일에 한 줄씩 적는다.
const { ipcMain, app } = require('electron');
const { appendFileSync } = require('node:fs');
const out = process.env.IPC_RECORD;
if (out) {
  const rec = (o) => { try { appendFileSync(out, JSON.stringify(o) + '\n'); } catch { /* 직렬화 못 하는 값은 건너뛴다 */ } };
  const handle = ipcMain.handle.bind(ipcMain);
  ipcMain.handle = (channel, fn) => handle(channel, async (e, ...args) => { const result = await fn(e, ...args); rec({ kind: 'invoke', channel, args, result }); return result; });
  app.on('web-contents-created', (_e, wc) => {
    const send = wc.send.bind(wc);
    wc.send = (channel, ...args) => { rec({ kind: 'event', channel, args }); return send(channel, ...args); };
  });
}
