// 시험 전용: 모듈의 main을 Rust 시험 실행 파일(cmd-replay)로 바꿔 부른다. 주입한 가짜 함수는 요청이 오면 여기서 실행한다.
import { spawn } from 'node:child_process';
import { appendFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// fetch가 돌려주는 Response는 JSON으로 옮길 수 없어 필요한 것만 옮긴다.
async function invoke(deps, name, args) {
  const dot = name.indexOf('.');
  const value = dot < 0 ? await deps[name](...args) : await deps[name.slice(0, dot)][name.slice(dot + 1)](...args);
  if (value instanceof Set) return [...value];
  if (name !== 'fetch') return value;
  const retryAfter = typeof value.headers?.get === 'function' ? value.headers.get('retry-after') : 'NaN';
  let text = '';
  try { text = await value.text(); } catch { /* 원본처럼 빈 본문 */ }
  return { status: value.status, retryAfter, text };
}

export async function bridgeMain(command, argv, env = process.env, deps = {}) {
  const exe = process.env.TERRARIUM_PARITY_EXE;
  const functions = [];
  const values = {};
  for (const [k, v] of Object.entries(deps)) {
    if (typeof v === 'function') { functions.push(k); continue; }
    if (v === undefined) continue;
    values[k] = v;
    // 객체가 든 가짜(어댑터)의 함수는 이름.함수로 알린다
    if (v !== null && typeof v === 'object') for (const [n, f] of Object.entries(v)) if (typeof f === 'function') functions.push(`${k}.${n}`);
  }
  if (process.env.TERRARIUM_PARITY_COUNT) appendFileSync(process.env.TERRARIUM_PARITY_COUNT, `${command}\n`);
  const child = spawn(exe, [], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
  let stderr = '';
  child.stderr.on('data', (c) => { stderr += c; });
  const send = (m) => child.stdin.write(`${JSON.stringify(m)}\n`);
  const harnessDir = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'harness').replace(/\\/g, '/');
  send({ harnessDir, command, argv: argv.map(String), env: Object.fromEntries(Object.entries(env).filter(([, v]) => v !== undefined)), functions, values, pid: process.pid, ppid: process.ppid });
  try {
    for await (const line of createInterface({ input: child.stdout })) {
      const m = JSON.parse(line);
      if (m.call !== undefined) {
        try { send({ ret: (await invoke(deps, m.call, m.args)) ?? null }); } catch (e) { send({ err: String(e?.message ?? e), name: e?.constructor?.name ?? 'Error' }); }
      } else if (m.out !== undefined) console.log(m.out);
      else if (m.eout !== undefined) console.error(m.eout);
      else if (m.done !== undefined) return m.done;
      else throw new Error(m.throw ?? m.fatal);
    }
    throw new Error(`cmd-replay가 결과 없이 끝났습니다: ${stderr.slice(0, 500)}`);
  } finally {
    child.stdin.end();
  }
}
