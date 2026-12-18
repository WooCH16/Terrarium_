// 판정 코퍼스를 구현에 다시 넣어 결과가 기록과 같은지 대조한다. 구현은 둘 중 하나다.
//   node scripts/parity/replay-policy.mjs <코퍼스 jsonl>                      Node의 scripts/parity/oracle/policy.mjs(기본)
//   node scripts/parity/replay-policy.mjs <코퍼스 jsonl> --cmd "<실행 파일> [인자]"   Rust 등 외부 구현
//   node scripts/parity/replay-policy.mjs --serve                                  외부 구현의 약속을 Node로 흉내(약속 시험용)
// 외부 구현의 약속: 표준입력으로 코퍼스 한 줄(JSON)씩 받고, 한 줄마다 표준출력에 한 줄을 낸다.
//   {"result":{"allow":true|false,"reason":"..."}}  또는  {"error":"메시지"}  (판정 중 던지면)
// 의존(visibility·readFile·realpath)은 기록된 호출 응답을 인자로 찾아 돌려준다. 기록에 없는 호출이면 오류로 간주한다.
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { createInterface } from 'node:readline';
import { pathToFileURL, fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { harnessModule } from './module-path.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');

// 차이 시험(fuzz-policy.mjs)용 모형: 두 구현(Node·Rust)이 똑같이 흉내 낸다. 기록한 응답이 없는 새 입력에도 쓸 수 있다.
export const modelDeps = {
  visibility: (repo) => (String(repo).includes('pub') ? 'PUBLIC' : 'PRIVATE'),
  readFile: (p) => { const s = String(p); if (s.includes('boom')) throw new Error(`ENOENT: ${s}`); return s.includes('leak') ? `x ghp_${'a'.repeat(36)}` : `body ${s}`; },
  realpath: (p) => String(p).replace(/link/gi, 'real'),
};

export function depsFrom(log) {
  if (log.model) return modelDeps;
  const make = (name) => {
    if (!log.present?.[name]) return undefined; // 기록할 때 시험이 넘기지 않은 의존은 넘기지 않는다
    return (...a) => {
      const key = JSON.stringify(a);
      const hit = (log[name] ?? []).find((c) => JSON.stringify(c.a) === key);
      if (!hit) throw new Error(`기록에 없는 ${name} 호출: ${key}`);
      if (hit.e !== undefined) throw new Error(hit.e);
      return hit.r;
    };
  };
  return { visibility: make('visibility'), readFile: make('readFile'), realpath: make('realpath') };
}

export async function nodeDecider() {
  const { decide } = await import(pathToFileURL(harnessModule(root, 'policy.mjs')).href);
  return (entry) => {
    try { return { result: decide(entry.input, entry.config, depsFrom(entry.deps)) }; }
    catch (e) { return { error: String(e?.message ?? e) }; }
  };
}

export function compare(entry, got) {
  const want = entry.error !== undefined ? { error: entry.error } : { result: entry.result };
  return JSON.stringify(want) === JSON.stringify(got);
}

async function main() {
  const argv = process.argv.slice(2);
  if (argv.includes('--serve')) {
    const decider = await nodeDecider();
    const rl = createInterface({ input: process.stdin });
    for await (const line of rl) if (line.trim()) process.stdout.write(JSON.stringify(decider(JSON.parse(line))) + '\n');
    return;
  }
  const file = argv.find((a) => !a.startsWith('--'));
  if (!file) { process.stderr.write('쓰임: node scripts/parity/replay-policy.mjs <코퍼스 jsonl> [--cmd "<실행 파일> [인자]"]\n'); process.exit(2); }
  const entries = readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
  let gots;
  const ci = argv.indexOf('--cmd');
  if (ci >= 0) {
    const [exe, ...rest] = argv[ci + 1].split(' ').filter(Boolean);
    const r = spawnSync(exe, rest, { input: entries.map((e) => JSON.stringify(e)).join('\n') + '\n', encoding: 'utf8', maxBuffer: 1 << 28 });
    if (r.error || r.status !== 0) { process.stderr.write(`외부 구현이 실패했다(종료 ${r.status}): ${r.error?.message ?? r.stderr.slice(0, 300)}\n`); process.exit(3); }
    gots = r.stdout.split('\n').filter(Boolean).map((l) => JSON.parse(l));
    if (gots.length !== entries.length) { process.stderr.write(`응답 수가 다르다: 코퍼스 ${entries.length}줄, 응답 ${gots.length}줄\n`); process.exit(3); }
  } else {
    const decider = await nodeDecider();
    gots = entries.map((e) => decider(e));
  }
  const bad = entries.map((e, i) => ({ e, got: gots[i] })).filter(({ e, got }) => !compare(e, got));
  process.stdout.write(`코퍼스 ${entries.length}건 중 같음 ${entries.length - bad.length}, 다름 ${bad.length}\n`);
  for (const { e, got } of bad.slice(0, 5)) process.stdout.write(`  다름 id=${e.id} 도구=${e.input?.tool_name} 기록=${JSON.stringify(e.error !== undefined ? { error: e.error } : { result: e.result }).slice(0, 160)} 구현=${JSON.stringify(got).slice(0, 160)}\n`);
  if (bad.length) process.exitCode = 1;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
