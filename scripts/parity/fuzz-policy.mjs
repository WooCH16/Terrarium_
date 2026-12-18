// 코퍼스의 입력을 변형해 새 입력을 만들고, Node의 판정을 기대값으로 적어 코퍼스 모양으로 낸다. Rust 쪽 재생으로 대조한다.
//   node scripts/parity/fuzz-policy.mjs <코퍼스 jsonl> [--n 20000] [--seed 1] --out <fuzz jsonl>
//   node scripts/parity/replay-policy.mjs <fuzz jsonl> --cmd "<Rust policy-replay>"
// 변형하는 곳은 입력의 문자열(명령·경로·본문)뿐이다. 설정은 그대로 둬서 정책이 설정 경로와 닿는 갈래를 계속 탄다.
// 의존(visibility·readFile·realpath)은 코퍼스처럼 기록한 응답이 아니라 두 구현이 똑같이 흉내 내는 "모형"을 쓴다(deps.model = true).
import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { modelDeps, nodeDecider } from './replay-policy.mjs';

function rng(seed) {
  let a = seed >>> 0;
  return () => { a = (a + 0x6D2B79F5) >>> 0; let t = a; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}

const INSERTS = ['​', '﻿', ' ', '\u0085', ' ', '　', '＃', '­', '‍', ' ', '\t', '..', '/', '\\', './', '~1', ':', '*', '"', "'", '$', '&'];
const SWAPS = [['/', '\\'], ['\\', '/'], ['c:', 'C:'], ['C:', 'c:'], ['issue', 'ISSUE'], ['--repo', '-R'], ['## 리뷰어 판정', '＃＃ 리뷰어　판정'], ['git', 'GIT'], ['.env', '.ENV'], ['node', 'NODE'], ['--', '—'], ['.drafts', '.Drafts']];

function mutateString(s, r) {
  let out = s;
  const k = 1 + Math.floor(r() * 3);
  for (let i = 0; i < k; i++) {
    const m = Math.floor(r() * 4);
    if (m === 0 && out.length > 0) { const p = Math.floor(r() * (out.length + 1)); out = out.slice(0, p) + INSERTS[Math.floor(r() * INSERTS.length)] + out.slice(p); }
    else if (m === 1) { const [a, b] = SWAPS[Math.floor(r() * SWAPS.length)]; out = out.split(a).join(b); }
    else if (m === 2 && out.length > 1) { const p = Math.floor(r() * out.length); out = out.slice(0, p) + out.slice(p + 1 + Math.floor(r() * 3)); }
    else if (m === 3) { out = out.replace(/[a-z]/g, (c) => (r() < 0.15 ? c.toUpperCase() : c)); }
  }
  return out;
}

function mutateValue(v, r, depth = 0) {
  if (typeof v === 'string') return r() < 0.7 ? mutateString(v, r) : v;
  if (Array.isArray(v)) return v.map((x) => mutateValue(x, r, depth + 1));
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, depth < 4 ? mutateValue(x, r, depth + 1) : x]));
  return v;
}

const argv = process.argv.slice(2);
const val = (n, d) => { const i = argv.indexOf(n); return i < 0 ? d : argv[i + 1]; };
const corpus = argv.find((a) => !a.startsWith('--') && a !== val('--n') && a !== val('--seed') && a !== val('--out'));
const n = Number(val('--n', 20000));
const seed = Number(val('--seed', 1));
const out = val('--out', null);
if (!corpus || !out) { process.stderr.write('쓰임: node scripts/parity/fuzz-policy.mjs <코퍼스 jsonl> [--n 20000] [--seed 1] --out <fuzz jsonl>\n'); process.exit(2); }

const base = readFileSync(corpus, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const r = rng(seed);
const decide = await nodeDecider();
const rows = [];
const seen = new Set();
for (let i = 0; i < n; i++) {
  const e = base[Math.floor(r() * base.length)];
  const input = { ...e.input, tool_input: mutateValue(e.input.tool_input ?? {}, r) };
  if (typeof e.input.cwd === 'string' && r() < 0.3) input.cwd = mutateString(e.input.cwd, r);
  const entry = { input, config: e.config, deps: { model: true } };
  const key = JSON.stringify(entry);
  if (seen.has(key)) continue;
  seen.add(key);
  const got = decide(entry);
  rows.push(JSON.stringify({ id: createHash('sha256').update(key).digest('hex').slice(0, 12), ...entry, ...(got.error !== undefined ? { error: got.error } : { result: got.result }) }));
}
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`변형 ${rows.length}건(시드 ${seed}) → ${out}\n`);
void modelDeps;
