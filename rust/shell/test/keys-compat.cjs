// keys-compat.mjs가 Electron으로 돌린다. 인자: <임시 앱 데이터 폴더> write|read
// write: safeStorage로 가짜 값을 암호화해 keys.json에 적는다. read: keys.json을 풀어 표준 출력에 JSON으로 낸다.
const { app, safeStorage } = require('electron');
const { readFileSync, writeFileSync, existsSync } = require('node:fs');
const [dir, mode] = process.argv.slice(-2);
app.setPath('userData', dir);
app.whenReady().then(() => {
  const file = `${dir}/keys.json`;
  const data = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {};
  if (mode === 'write') {
    data.TYPESAFE_API_KEY = safeStorage.encryptString('dummy-from-electron').toString('base64');
    writeFileSync(file, JSON.stringify(data));
  } else {
    const out = {};
    for (const [k, v] of Object.entries(data)) {
      try { out[k] = safeStorage.decryptString(Buffer.from(v, 'base64')); } catch (e) { out[k] = `복호화 실패: ${e.message}`; }
    }
    process.stdout.write(`KEYS ${JSON.stringify(out)}\n`);
  }
  app.quit();
});
