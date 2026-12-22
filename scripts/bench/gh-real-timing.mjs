// 하달 한 번에서 gh에 쓰는 시간을 실제 gh로 잰다(공개 저장소 읽기 전용, 모델·쓰기 없음).
//   node scripts/bench/gh-real-timing.mjs <owner/repo> <이슈번호,이슈번호> [반복 횟수]
// 사용자의 gh 로그인으로 읽으므로 대상 저장소와 이슈는 기본값 없이 직접 적는다. 다시 하달의 순서만 잰다(처음 하달의 진행중 붙이기는 들지 않는다).
// run-operator가 하는 gh 순서(준비: 이슈+라벨 읽기 → 라벨 보장 / 마무리: 새로 읽기 → 상태·보고서 읽기)를 makeGhDeps로 그대로 돌린다.
// 쓰기(label create 등)는 가로채 보내지 않는다. "라벨이 이미 있는 평소 상태"를 만들려고 실제 응답의 라벨 목록에 이 하네스의 라벨을 끼워 넣는다.
import { join, dirname } from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const [repo, issuesArg, roundsArg = '3'] = process.argv.slice(2);
if (!repo || !issuesArg) { process.stderr.write('쓰임: node scripts/bench/gh-real-timing.mjs <owner/repo> <이슈번호,…> [반복 횟수]\n'); process.exit(2); }
const issues = issuesArg.split(',').map(Number);
const { makeGhDeps, defaultExec } = await import(pathToFileURL(join(here, '..', '..', 'scripts/parity/oracle/operator/run-operator.mjs')).href);

// 1) 이 하네스가 만들려는 라벨(이름·색·설명)을 가짜 exec로 모은다.
const wanted = [];
await makeGhDeps(repo, (bin, args) => { if (args[1] === 'create') wanted.push({ name: args[2], color: args[args.indexOf('--color') + 1].toLowerCase(), description: args[args.indexOf('--description') + 1] }); return args[1] === 'list' ? '[]' : ''; }).ensureLabels();

// 2) 실제 gh로 같은 순서를 돌린다. 쓰기는 보내지 않고, graphql 응답의 라벨 목록에 wanted를 더한다.
const real = defaultExec({});
const rounds = [];
for (let r = 0; r < Number(roundsArg); r++) {
  let calls = 0; let ms = 0; const blocked = [];
  const exec = (bin, args) => {
    if (bin !== 'gh') throw new Error('gh만 부른다');
    if ((args[0] === 'label' && args[1] === 'create') || (args[0] === 'issue' && args[1] !== 'view')) { blocked.push(args.slice(0, 2).join(' ')); return ''; }
    const t = process.hrtime.bigint();
    let out = real(bin, args);
    ms += Number(process.hrtime.bigint() - t) / 1e6; calls++;
    if (args[0] === 'api' && args[1] === 'graphql') { const j = JSON.parse(out); if (j?.data?.repository?.labels?.nodes) { j.data.repository.labels.nodes.push(...wanted); out = JSON.stringify(j); } }
    return out;
  };
  const gh = makeGhDeps(repo, exec);
  const wall = process.hrtime.bigint();
  await gh.prefetch(issues);                               // 준비
  for (const n of issues) { await gh.fetchTeam(n); await gh.fetchDependsOn(n); await gh.fetchIssue(n); await gh.countReports(n); await gh.countReviewed(n); await gh.fetchIssueData(n); }
  await gh.ensureLabels();
  gh.refresh(); await gh.prefetch(issues);                 // 세션이 끝난 뒤
  for (const n of issues) { await gh.countReports(n); await gh.fetchIssue(n); }
  rounds.push({ ghCalls: calls, ghMs: Math.round(ms), wallMs: Math.round(Number(process.hrtime.bigint() - wall) / 1e6), blockedWrites: blocked.length });
}
const med = (k) => rounds.map((x) => x[k]).sort((a, b) => a - b)[Math.floor(rounds.length / 2)];
console.log(JSON.stringify({ repo, issues, rounds, median: { ghCalls: med('ghCalls'), ghMs: med('ghMs'), wallMs: med('wallMs') } }));
