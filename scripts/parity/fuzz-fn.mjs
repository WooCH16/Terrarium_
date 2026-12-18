// 잎 모듈의 무작위 대조: Node 원본의 결과를 함수 코퍼스 모양으로 만들어 낸다. replay-fn.mjs --cmd로 다른 구현에 재생한다.
//   node scripts/parity/fuzz-fn.mjs <씨앗> <건수> <출력 파일>
import { writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';
import { envPassRows } from './env-pass-rows.mjs';
import { harnessModule } from './module-path.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const load = (m) => import(pathToFileURL(harnessModule(root, m)).href);
const body = await load('operator/issue-body.mjs');
const report = await load('operator/report.mjs');
const decision = await load('operator/decision.mjs');
const handoff = await load('operator/handoff.mjs');
const [seedArg = '1', countArg = '5000', out = 'fuzz-fn.jsonl'] = process.argv.slice(2);
let seed = Number(seedArg) >>> 0 || 1;
const rand = (n) => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed % n; };
const pick = (a) => a[rand(a.length)];
const PIECES = ['- 담당 팀: ', '담당 팀 :', '* 유형: ', '## 의존하는 이슈', '## 다른 절', '# ', '###### ', '####### ', '```', '~~~', '````', '> ', '   ', '    ', '\t', ' ', '　', '﻿', '\u0085', ' ', ' ', '\r', '\r\n', '\n', '\n', '\n', 'dev', 'Design', 'TESTER', 'plan', 'sec', 'dev1', 'de-', 'x', '(개발팀)', '작업', '조사', '작업중', '조사A', '조사é', '없음', '#1', '#9', '#0', '#1234567890', ', ', ',', ' (반영됨)', '(#2)', '- ', '* ', ':', '：', '한글', 'é', '1', '_', '|', '#'];
const HEADS = ['## 리뷰어 판정: 거부', '## 리뷰어 판정: 허용', '## 리뷰어 판정', '## 사용자 결정', '## 결정 이슈', '## 결과 보고서', '잡담'];
const DECI = ['\n- [사용자 결정] ', '\n- [사용자 결정]  갈림길  ', '\n- [스스로 고침] 고칠 것', '\r\n- [사용자 결정] ', ' - [사용자 결정] x', '\n- #3', '\n- #44   \n\n', '\n- #5x', 'a', 'b', ' ', '\n', '\r', ' ', '  '];
// 온전한 모양의 줄(값이 나오는 갈래를 지나가게). 절반은 여기에 앞뒤 잡음을 붙인다.
const LINES = ['- 담당 팀: dev', '담당 팀 : Design (개발팀)', '* 담당 팀: sec', '- 담당 팀: nope', '- 담당 팀: dev1', '- 유형: 작업', '유형: 조사 (메모)', '- 유형: 작업중', '## 의존하는 이슈', '## 의존하는 이슈  ', '없음', '#1, #2', '#3 #3 (반영됨)', '#9,#10', '#1 (a#2)', '#0', '## 다른 절', '```', '~~~', '> - 담당 팀: plan', ''];
const line = () => (rand(3) === 0 ? pick(PIECES) : '') + pick(LINES) + (rand(3) === 0 ? pick(PIECES) : '');
const noise = () => Array.from({ length: rand(14) }, () => pick(PIECES)).join('');
const text = () => (rand(2) === 0 ? noise() : Array.from({ length: 1 + rand(5) }, line).join(pick(['\n', '\n', '\n', '\r\n'])));
const comment = () => (rand(12) === 0 ? { body: null } : { body: pick(HEADS) + Array.from({ length: rand(5) }, () => pick(DECI)).join(''), url: pick(['u', null, '']) });

const rows = [];
const add = (module, fn, impl, args) => {
  try { rows.push(JSON.stringify({ module, fn, args: encode(args), result: encode(impl(...args)) })); } catch (e) { rows.push(JSON.stringify({ module, fn, args: encode(args), error: String(e?.message ?? e) })); }
};
const HANDOFFS = ['h1', 'H1', 'h2', 'h10', 'h01', 'h', 'h1\n', 'h\uFF11', 'h1/..', ' h1', 'h1.', '', 1, null, undefined];
const ISSUES = [7, 0, '7', '', null, undefined, '7/../x', 'a b'];
const RUNS = ['C:/run', 'C:\\run\\', 'c:/RUN//', '/c/run', 'C:/run/x/..', '', 'run', undefined];
const UNDER = ['worktrees/h1', 'worktrees/h1/', 'worktrees/h1/a.txt', 'worktrees/h10/a', 'worktrees/h1/../h2/a', 'WorkTrees/H1/A', 'logs/h1/x.log', 'logs/h1.', 'logs/h1 /x', 'worktrees/h1/issue-7/../../h1x', 'handoffs/h1', 'worktrees\\h1\\b', 'worktrees//h1//c', ''];
const WORDS = ['\uC81C\uBAA9', '  a  b ', 'a\nb', '', '0', 7, 0, null, undefined, '2', '1', ' 3 ', 'x', true, 1.5, '\uFEFFx\u0085'];
for (let i = 0; i < Number(countArg); i += 1) {
  const h = pick(HANDOFFS);
  const run = pick(RUNS);
  add('operator/handoff.mjs', 'handoffNames', handoff.handoffNames, [h, pick(ISSUES), run]);
  add('operator/handoff.mjs', 'ownsPath', handoff.ownsPath, [pick(['h1', 'H1', 'h2', 'h', 'h1\n']), pick([`${run}/${pick(UNDER)}`, `C:/run/${pick(UNDER)}`, `/c/run/${pick(UNDER)}`, pick(UNDER), undefined]), run]);
  const arg = { origin: pick([3, '3', undefined]), title: pick(WORDS), item: pick(WORDS), index: pick(WORDS), count: pick([1, 2, 0, '2', '1', ' 3 ', '', 'x', true, null, undefined]), verdictUrl: pick(['https://x', '', null, undefined]) };
  add('operator/decision.mjs', 'decisionIssueTitle', decision.decisionIssueTitle, [arg]);
  add('operator/decision.mjs', 'decisionIssueBody', decision.decisionIssueBody, [arg]);
  add('operator/decision.mjs', 'decisionLinksComment', decision.decisionLinksComment, [Array.from({ length: rand(4) }, () => pick([1, 23, '4', 0]))]);
}
for (let i = 0; i < Number(countArg); i += 1) {
  const t = text();
  for (const fn of ['plainLines', 'parseTeam', 'parseKind', 'parseDependsOn']) add('operator/issue-body.mjs', fn, body[fn], [t]);
  add('operator/issue-body.mjs', 'parseDependsOn', body.parseDependsOn, [`## 의존하는 이슈\n${text()}`]);
  add('operator/decision.mjs', 'decisionPlan', decision.decisionPlan, [Array.from({ length: rand(5) }, comment)]);
  const row = { number: pick([1, 7, 0, -1, 1.5, 9007199254740991, 9007199254740992, '7', null]), state: pick(['진행중', '막힘', '라벨 없음', '대기', 'x', '', 7, null]), url: pick(['https://x/1', '', 'a|b', 'a\nb', 'ab', 'a b', '한 글', null, 3]) };
  add('operator/report.mjs', 'formatLine', report.formatLine, [pick([row, row, row, null, 3, 'x', [], {}])]);
  add('operator/report.mjs', 'exitCode', report.exitCode, [pick([[row], [], [row, { state: '보류' }], 'x']), pick([{}, { failure: true }, { stopped: false }, { failure: 'y' }, { stopped: true }, []])]);
}
rows.push(...envPassRows(root));
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
