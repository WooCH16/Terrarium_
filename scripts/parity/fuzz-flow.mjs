// worker-slots·github-flow의 대조: Node 원본의 결과를 함수 코퍼스 모양으로 낸다. replay-fn.mjs --cmd로 재생한다.
// 파일 쓰기(recordSample·writeSetting)는 쓴 파일의 내용 전체를 결과로 삼아 바이트까지 비교한다.
//   node scripts/parity/fuzz-flow.mjs <씨앗> <건수> <작업 폴더> <출력 파일>
import { writeFileSync, mkdirSync, readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';
import { harnessModule } from './module-path.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const load = (m) => import(pathToFileURL(harnessModule(root, m)).href);
const slots = await load('operator/worker-slots.mjs');
const flow = await load('operator/github-flow.mjs');
const [seedArg = '1', countArg = '1000', dir = 'fuzz-flow', out = 'fuzz-flow.jsonl'] = process.argv.slice(2);
let seed = Number(seedArg) >>> 0 || 1;
const rand = (n) => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed % n; };
const pick = (a) => a[rand(a.length)];
const G = 2 ** 30;
const rows = [];
const add = (module, fn, impl, args, recorded = args) => {
  try { rows.push(JSON.stringify({ module, fn, args: encode(recorded), result: encode(impl(...args)) })); } catch (e) { rows.push(JSON.stringify({ module, fn, args: encode(recorded), error: String(e?.message ?? e) })); }
};
const W = 'operator/worker-slots.mjs';
const F = 'operator/github-flow.mjs';
const work = dir.replace(/\\/g, '/');
const sample = () => ({ memBytes: pick([0, 1, 0.3 * G, G, 1.5 * G, 7 * G, rand(8) * G / 3]), cpuPct: pick([0, 3, 10, 25.5, 59, 100, rand(80) / 3]), n: 1 + rand(6) });
const CHARS = ['a', 'b', ' ', '  ', '\t', '\n', '\r\n', ' ', ' ', '\u0085', '\u0000', '\u001b', '　', '﻿', '​', '한', '😀', '-', '/', '.', '.git', 'x'.repeat(120)];
const text = () => Array.from({ length: rand(10) }, () => pick(CHARS)).join('');
const repo = () => pick(['o/r', 'o/r.git', 'O-1/r_2.x', 'o', 'o/r/s', '', 'o /r', '한/r', text(), 3, null]);
const remote = () => pick(['https://github.com/o/r.git', 'C:/bare.git', '-x', '', ' ', 'a b', 'a\tb', 'a\u0000', text(), 1, null]);
for (let i = 0; i < Number(countArg); i += 1) {
  const stats = { count: rand(8), memBytes: pick([0.2 * G, G, 1.5 * G, 6 * G]), cpuPct: pick([0.5, 3, 10, 25, 60, 90]) };
  add(W, 'autoLimit', slots.autoLimit, [{ cores: pick([1, 2, 4, 16]), totalMem: pick([4, 8, 16, 64]) * G, freeMem: rand(64) * G / 4, running: rand(8), stats }]);

  const run = `${work}/r${seedArg}-${i}`;
  mkdirSync(run, { recursive: true });
  const before = rand(4) === 0 ? pick(['', '{', '[]', '{"samples":3}', '{"samples":[{"memBytes":"1","cpuPct":2},null,{"memBytes":5,"cpuPct":6}]}']) : JSON.stringify({ version: 1, samples: Array.from({ length: rand(24) }, () => ({ at: 'x', ...sample() })) });
  writeFileSync(`${run}/worker-resources.json`, before);
  const s = sample();
  const at = rand(2_000_000_000) * 1000 + rand(1000);
  add(W, 'learnedFile', () => slots.learned(run), [], [before]);
  add(W, 'recordSampleFile', () => { writeFileSync(`${run}/worker-resources.json`, before); slots.recordSample(run, s, new Date(at)); return readFileSync(`${run}/worker-resources.json`, 'utf8'); }, [], [before, s, at]);

  const setting = pick(['auto', 1, 3, 6, 0, 7, 2.5, '3', null]);
  const file = rand(3) === 0 ? pick(['', '{', '{"maxWorkers":"3"}', '{"maxWorkers":9}', '3', 'null']) : JSON.stringify({ maxWorkers: pick([1, 4, 6, 0, 2.5, 'auto']) });
  writeFileSync(`${run}/worker-limit.json`, file);
  add(W, 'readSettingFile', () => slots.readSetting(run), [], [file]);
  add(W, 'writeSettingFile', () => { slots.writeSetting(run, setting); return readFileSync(`${run}/worker-limit.json`, 'utf8'); }, [], [setting]);

  add(F, 'ONE_LINE', flow.ONE_LINE, [rand(8) === 0 ? 'ab '.repeat(150) + text() : text()]);
  add(F, 'targetOf', flow.targetOf, [{ targetRepo: repo(), targetRemote: remote() }]);
  const env = { HARNESS_CI_WAIT_MS: pick([undefined, '', '0', '5', ' 7 ', '-1', 'x', '1e3', '2.5']), HARNESS_CI_POLL_MS: pick([undefined, '10', 'nan']), HARNESS_TRAIN_WAIT_MS: pick([undefined, '20', 'Infinity']) };
  add(F, 'ciWait', flow.ciWait, [env]);
  add(F, 'trainWait', flow.trainWait, [env]);
  const check = () => pick([null, 3, {}, { name: text(), bucket: pick(['pass', 'FAIL', 'pending', 'cancel', 'skipping', '', null]), link: pick([text(), '', null, 5, 'u'.repeat(400)]) }]);
  const stdout = pick(['', '[]', '{', '{}', 'null', JSON.stringify(Array.from({ length: rand(4) }, check))]);
  add(F, 'readChecks', () => flow.readChecks(() => stdout, 'o/r', 1), [], [stdout]);
}
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
