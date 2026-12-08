// 앱 설정(prefs.json). 임시 파일에 쓴 뒤 이름을 바꾼다: 쓰다 끊겨도 있던 설정이 남는다.
import { readFileSync, writeFileSync, renameSync, mkdirSync } from 'node:fs';
import { dirname } from 'node:path';

export function readPrefs(file) { try { return JSON.parse(readFileSync(file, 'utf8')); } catch { return {}; } }

export function writePrefs(file, patch) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(`${file}.tmp`, JSON.stringify({ ...readPrefs(file), ...patch }));
  renameSync(`${file}.tmp`, file);
}

// 사전 점검 통과는 통과한 앱 버전에서만 통한다: 업데이트가 조건(예: Claude Code 최소 버전)을 올릴 수 있다.
export const preflightRecord = (ok, appVersion) => ({ preflightOk: ok === true, preflightAt: new Date().toISOString(), preflightApp: appVersion });

// 'passed' | 'stale'(다른 버전에서 통과, 버전을 적지 않은 옛 기록 포함) | 'needed'
export function preflightState(prefs, appVersion) {
  if (prefs.preflightOk !== true) return 'needed';
  return prefs.preflightApp === appVersion ? 'passed' : 'stale';
}
