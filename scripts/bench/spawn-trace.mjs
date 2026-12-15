// 하네스 스크립트가 부르는 외부 프로그램(git, gh, node, 모델 CLI 등)을 기록하는 추적기. 측정용이라 동작은 바꾸지 않는다.
// 쓰임: SPAWN_TRACE_FILE=<기록 파일> NODE_OPTIONS="--import file:///.../spawn-trace.mjs" node <스크립트>
//   NODE_OPTIONS는 자식 node에도 이어져 하달 전체의 호출이 한 파일에 모인다. 줄마다 JSON.
//   집계는 `node scripts/bench/spawn-trace.mjs --summary <기록 파일>`.
import cp, { } from 'node:child_process';
import { syncBuiltinESMExports } from 'node:module';
import { appendFileSync, readFileSync } from 'node:fs';
import { basename } from 'node:path';
import { fileURLToPath } from 'node:url';

const out = process.env.SPAWN_TRACE_FILE;

function record(kind, file, args, ms) {
  if (!out) return;
  try {
    appendFileSync(out, JSON.stringify({
      pid: process.pid, kind, exe: basename(String(file)).replace(/\.(exe|cmd)$/i, ''),
      arg0: Array.isArray(args) ? String(args[0] ?? '').slice(0, 40) : '', ms,
    }) + '\n');
  } catch { /* 추적 실패는 하네스 동작을 바꾸지 않는다 */ }
}

function patchSync(name) {
  const orig = cp[name];
  cp[name] = function patched(file, ...rest) {
    const args = Array.isArray(rest[0]) ? rest[0] : [];
    const t = process.hrtime.bigint();
    try { return orig.call(this, file, ...rest); } finally { record(name, file, args, Number(process.hrtime.bigint() - t) / 1e6); }
  };
}
function patchAsync(name) {
  const orig = cp[name];
  cp[name] = function patched(file, ...rest) {
    const args = Array.isArray(rest[0]) ? rest[0] : [];
    const t = process.hrtime.bigint();
    const child = orig.call(this, file, ...rest);
    child?.once?.('close', () => record(name, file, args, Number(process.hrtime.bigint() - t) / 1e6));
    return child;
  };
}

function summary(file) {
  const rows = readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
  const by = new Map();
  for (const r of rows) {
    const k = r.exe;
    const e = by.get(k) ?? { exe: k, calls: 0, totalMs: 0, maxMs: 0 };
    e.calls += 1; e.totalMs += r.ms; e.maxMs = Math.max(e.maxMs, r.ms);
    by.set(k, e);
  }
  return [...by.values()].sort((a, b) => b.calls - a.calls).map((e) => ({ ...e, totalMs: Math.round(e.totalMs), maxMs: Math.round(e.maxMs), meanMs: Math.round(e.totalMs / e.calls) }));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const i = process.argv.indexOf('--summary');
  if (i < 0 || !process.argv[i + 1]) { process.stderr.write('쓰임: node scripts/bench/spawn-trace.mjs --summary <기록 파일>\n'); process.exit(2); }
  process.stdout.write(JSON.stringify(summary(process.argv[i + 1]), null, 2) + '\n');
} else {
  for (const n of ['spawnSync', 'execFileSync', 'execSync']) patchSync(n);
  for (const n of ['spawn', 'execFile', 'exec']) patchAsync(n);
  syncBuiltinESMExports();
}
