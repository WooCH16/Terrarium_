// NODE_OPTIONS="--import file:///.../record-register.mjs" PARITY_RECORD_DIR=<폴더> 로 불러 쓴다.
// 프로세스가 끝날 때 그 프로세스가 부른 policy.decide의 기록을 <폴더>/<pid>.jsonl로 쓴다(프로세스마다 파일 하나라 섞이지 않는다).
import { register } from 'node:module';
import { appendFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';

register('./record-hooks.mjs', import.meta.url);
globalThis.__PARITY_POLICY__ = [];
process.on('exit', () => {
  const dir = process.env.PARITY_RECORD_DIR;
  const rows = globalThis.__PARITY_POLICY__;
  if (!dir || !rows || rows.length === 0) return;
  try { mkdirSync(dir, { recursive: true }); appendFileSync(join(dir, `${process.pid}.jsonl`), rows.join('\n') + '\n'); } catch { /* 기록 실패는 시험 결과를 바꾸지 않는다 */ }
});
