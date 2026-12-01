// 앱 설정(prefs.json). 임시 파일에 쓴 뒤 이름을 바꾼다: 쓰다 끊겨도 있던 설정이 남는다.
import { readFileSync, writeFileSync, renameSync, mkdirSync } from 'node:fs';
import { dirname } from 'node:path';

export function readPrefs(file) { try { return JSON.parse(readFileSync(file, 'utf8')); } catch { return {}; } }

export function writePrefs(file, patch) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(`${file}.tmp`, JSON.stringify({ ...readPrefs(file), ...patch }));
  renameSync(`${file}.tmp`, file);
}
