// 합치기의 판단 함수(무엇이 main에 들어갈 수 있는가)를 무작위 입력으로 만들어 함수 코퍼스 형식으로 낸다.
//   node scripts/parity/fuzz-merge.mjs <출력 파일> [건수]
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const merge = await import(pathToFileURL(join(root, 'scripts/parity/oracle/operator/merge-adapter.mjs')).href);
const out = process.argv[2];
const count = Number(process.argv[3] ?? 6000);

let seed = 4321;
const rand = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const pick = (a) => a[rand(a.length)];
const often = (usual, odd) => (rand(8) === 0 ? pick(odd) : usual);
const A = 'a'.repeat(40);
const B = 'b'.repeat(40);

const head = () => often('## 리뷰어 판정: 허용', ['## 리뷰어 판정: 거부', '##리뷰어 판정: 허용', '## 리뷰어 판정: 허용 ', '  ## 리뷰어 판정: 허용', '﻿## 리뷰어 판정: 허용',
  '## 리뷰​어 판정: 허용', '＃＃ 리뷰어 판정: 허용', '\n## 리뷰어 판정: 허용', '### 리뷰어  판정', '리뷰어 판정: 허용', '## 리뷰어 판정: 허용\t']);
const verdict = (sha) => [head(), often(`허용된 커밋: ${sha}`, [`허용된 커밋: ${B}`, `허용된 커밋: ${sha} `, `허용된 커밋: ${sha}x`, `허용된 커밋: ${sha}\n허용된 커밋: ${sha}`, '', `\`\`\`\n허용된 커밋: ${sha}\n\`\`\``, `<!--\n허용된 커밋: ${sha}\n-->`])].join(pick(['\n', '\r\n']));
const report = (sha) => [often('## 결과 보고서', ['## 결과', ' ## 결과 보고서', '## 결과 보고서 (재작업)']), '', often(`커밋 해시: ${sha}`, [`커밋 해시: ${sha}  `, `커밋 해시: ${sha.toUpperCase()}`, `커밋 해시: ${sha.slice(1)}`, `커밋 해시: ${sha}\n커밋 해시: ${sha}`, '', `\`\`\`\n커밋 해시: ${sha}\n\`\`\``, `> 커밋 해시: ${sha}`])].join(pick(['\n', '\r\n']));

const time = (i) => often(`2026-01-01T00:0${i % 10}:00Z`, [`2026-01-01T00:00:00Z`, `2026-01-01T00:0${(i + 3) % 10}:00.500Z`, 'x', '', null, undefined]);
function comment(i, body) {
  const created = time(i);
  const c = { id: often(i + 1, [rand(5), String(i), undefined]), author: often({ login: 'bot' }, [{ login: 'Other' }, {}, undefined]), body };
  c.url = often(`https://github.com/o/r/issues/7#issuecomment-${i + 1}`, ['https://github.com/o/r/issues/7', 'http://github.com/o/r/issues/7#issuecomment-1', `https://evil.test/o/r/issues/7#issuecomment-1`, undefined]);
  if (created !== undefined) c.createdAt = created;
  const updated = often(created, [time(i + 1), '2026-02-01T00:00:00Z', null, undefined]);
  if (updated !== undefined) c.updatedAt = updated;
  return c;
}
const depends = () => often('## 의존하는 이슈\n없음\n', ['## 의존하는 이슈\n#8\n', '## 의존하는 이슈\n#8, #9\n', '## 의존하는 이슈\n아마 #8\n', '', '## 의존하는 이슈\n#8\n## 의존하는 이슈\n#9\n', '## 목표\n기능\n']);

function issue(n) {
  const sha = pick([A, A, B]);
  const comments = [];
  const bodies = [report(sha), verdict(sha)];
  if (rand(4) === 0) bodies.push(pick([report(B), verdict(B), '그냥 댓글', head(), null, 5]));
  if (rand(6) === 0) bodies.reverse();
  if (rand(6) === 0) bodies.unshift(pick([report(B), verdict(B), '']));
  bodies.forEach((b, i) => comments.push(comment(i, b)));
  if (rand(10) === 0) comments.reverse();
  return {
    number: often(n, [0, -1, 1.5, '7', 9007199254740993, undefined]),
    labels: often([{ name: '리뷰대기' }], [['허용됨'], [{ name: '거부목록' }], ['막힘'], [{ name: '보류' }], ['반영됨'], [{ name: '미완료' }, { name: '리뷰대기' }], [], undefined, 'x']),
    body: often(depends(), [undefined, null]),
    comments: often(comments, [[], undefined]),
  };
}

const rows = [];
const add = (fn, args) => {
  let recorded;
  const sent = JSON.parse(JSON.stringify(args)); // undefined 칸을 지운 모양으로 두 구현에 똑같이 준다
  try { recorded = { module: 'operator/merge-adapter.mjs', fn, args: encode(sent), result: encode(merge[fn](...structuredClone(sent))) }; } catch (e) { recorded = { module: 'operator/merge-adapter.mjs', fn, args: encode(sent), error: String(e?.message ?? e) }; }
  rows.push(JSON.stringify(recorded));
};
for (let i = 0; i < count; i++) {
  const issues = Array.from({ length: 1 + rand(3) }, (_, k) => issue(7 + k));
  add('collectAllowed', [issues, pick([{}, {}, { reviewerLogin: 'bot' }, { reviewerLogin: 'BOT' }, { reviewerLogin: 'bad name' }])]);
  if (i % 2 === 0) add('rejectionOf', [issues[0], pick([{}, { reviewerLogin: 'bot' }])]);
  const list = Array.from({ length: rand(6) }, (_, k) => ({ issue: 1 + rand(7) + k * 7, dependsOn: Array.from({ length: rand(3) }, () => 1 + rand(30)) }));
  if (i % 3 === 0) { add('excludeDependents', [list, Array.from({ length: rand(4) }, () => 1 + rand(30))]); add('orderAllowed', [list]); }
}
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
