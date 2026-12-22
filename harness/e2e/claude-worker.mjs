// 기본 설정의 claude 워커(Claude Code CLI)가 실제로 일을 끝내는가. 구독 한도를 쓴다(claude 워커 1번).
// node harness/e2e/claude-worker.mjs <하네스 폴더> <저장소 밖의 시험 폴더>
import { execFileSync, spawn } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const [harness, base] = process.argv.slice(2).map((p) => p.replace(/\\/g, '/'));
const { main } = await import(pathToFileURL(`${harness}/../scripts/parity/oracle/operator/run-worker.mjs`).href);

const run = `${base}/run`;
const target = `${base}/target`;
const log = `${base}/worker.jsonl`;
for (const d of [run, target, `${base}/issues`]) rmSync(d, { recursive: true, force: true, maxRetries: 3 });
rmSync(log, { force: true });
mkdirSync(`${run}/handoffs/h1`, { recursive: true });
mkdirSync(`${run}/worktrees`, { recursive: true });
mkdirSync(`${target}/test`, { recursive: true });
const git = (...a) => execFileSync('git', ['-C', target, '-c', 'user.name=t', '-c', 'user.email=t@localhost', ...a], { encoding: 'utf8' }).trim();
writeFileSync(`${target}/package.json`, '{\n  "name": "probe",\n  "private": true,\n  "type": "module",\n  "scripts": { "test": "node --test" }\n}\n');
writeFileSync(`${target}/test/old.test.mjs`, "import { test } from 'node:test';\ntest('old', () => {});\n");
git('init', '-q', '-b', 'main'); git('add', '-A'); git('commit', '-q', '-m', 'init');
writeFileSync(`${run}/harness.json`, JSON.stringify({ harnessDir: harness, designatedRepo: 'o/r', issuesClone: `${base}/issues`, targetProject: target, worktrees: `${run}/worktrees`, runDir: run }));

const body = `## 목표
src/add.mjs에서 두 수를 더하는 add(a, b)를 내보낸다.

## 완료 기준
- test/add.test.mjs에 add의 시험이 있다.
- npm test가 통과한다.
`;

const out = [];
const argv = [];
const code = await main(['--handoff', 'h1', '--issue', '7', '--model', 'claude'], { ...process.env, HARNESS_RUN_DIR: run }, {
  fetchIssueBody: async () => body,
  write: (l) => out.push(l),
  writeErr: (l) => out.push(`err: ${l}`),
  spawn: (bin, args, opts) => {
    argv.push([bin, ...args]);
    const child = spawn(bin, args, opts);
    child.stdout?.on('data', (d) => appendFileSync(log, d));
    return child;
  },
});

const events = existsSync(log) ? readFileSync(log, 'utf8').split('\n').flatMap((l) => { try { return [JSON.parse(l)]; } catch { return []; } }) : [];
const blocks = (type, kind) => events.flatMap((e) => (e.type === type && Array.isArray(e.message?.content) ? e.message.content.filter((c) => c.type === kind) : []));
const init = events.find((e) => e.type === 'system' && e.subtype === 'init');
const wt = `${run}/worktrees/h1/issue-7`;
const guardLog = `${run}/logs/h1/guard.log`;
const guard = existsSync(guardLog) ? readFileSync(guardLog, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)) : [];
const report = JSON.stringify({
  code,
  out,
  argv,
  init: init && { model: init.model, apiKeySource: init.apiKeySource, version: init.claude_code_version, tools: init.tools?.length, skills: init.skills?.length, plugins: init.plugins?.length },
  hooksRun: events.filter((e) => e.type === 'system' && e.subtype === 'hook_started').length,
  toolsUsed: blocks('assistant', 'tool_use').map((c) => c.name),
  denied: blocks('user', 'tool_result').filter((c) => c.is_error).map((c) => JSON.stringify(c.content).slice(0, 220)),
  results: events.filter((e) => e.type === 'result').map((e) => ({ subtype: e.subtype, is_error: e.is_error, models: Object.keys(e.modelUsage ?? {}), turns: e.num_turns, ms: e.duration_ms, denials: e.permission_denials?.map((d) => d.tool_name) })),
  guard: guard.map((g) => `${g.allow ? 'allow' : 'DENY'} ${g.tool_name} ${g.summary}`.slice(0, 200)),
  committed: existsSync(wt) ? execFileSync('git', ['-C', wt, 'log', '--name-status', '--pretty=format:%an: %s', 'main..HEAD'], { encoding: 'utf8' }).trim() : null,
}, null, 1);
// 화면과 파일 둘 다에 남긴다(Windows 셸의 리디렉션은 글자 인코딩이 셸마다 다르다).
writeFileSync(`${base}/report.json`, report);
console.log(report);
