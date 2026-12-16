// NODE_OPTIONS="--no-warnings --import file:///.../fn-record-register.mjs" PARITY_RECORD_DIR=<폴더> 로 불러 쓴다.
// 프로세스가 끝날 때 그 프로세스가 부른 대상 함수의 기록을 <폴더>/fn-<pid>.jsonl로 쓴다. 인자에 함수·심볼이 있으면 그 호출은 건너뛴다.
import { register } from 'node:module';
import { appendFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { encode } from './fn-encode.mjs';

register('./fn-record-hooks.mjs', import.meta.url);
const rows = [];
globalThis.__FN_REC__ = (module, fn, impl, args) => {
  let a;
  try { a = encode(args); } catch { return impl(...args); }
  let result;
  try { result = impl(...args); } catch (e) { rows.push(JSON.stringify({ module, fn, args: a, error: String(e?.message ?? e) })); throw e; }
  try { rows.push(JSON.stringify({ module, fn, args: a, result: encode(result) })); } catch { /* 직렬화 못 하는 결과는 건너뛴다 */ }
  return result;
};
process.on('exit', () => {
  const dir = process.env.PARITY_RECORD_DIR;
  if (!dir || rows.length === 0) return;
  try { mkdirSync(dir, { recursive: true }); appendFileSync(join(dir, `fn-${process.pid}.jsonl`), rows.join('\n') + '\n'); } catch { /* 기록 실패는 시험 결과를 바꾸지 않는다 */ }
});
