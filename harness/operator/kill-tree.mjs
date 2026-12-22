// 프로세스 트리 끝내기(Windows). model-exec.mjs(Electron 앱이 설치 폴더에서 직접 불러 쓴다)와 시험 기준 구현(launch)이 함께 쓴다.
import { execFileSync } from 'node:child_process';
import { win32 } from 'node:path';

export function killTree(pid) {
  execFileSync(win32.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'taskkill.exe'), ['/T', '/F', '/PID', String(pid)], { stdio: 'ignore', timeout: 5000 });
}
