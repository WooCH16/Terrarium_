// 실제 파일시스템과 실제 realpath로 훅 진입 파일(guard.mjs → 하네스 실행 파일)과 Rust 가드를 같은 입력에 돌려 종료 코드와 거부 사유를 대조한다.
//   node scripts/parity/guard-cli-diff.mjs <Rust guard 실행 파일>     (같은 폴더에 terrarium-harness.exe가 있어야 한다)
// 예전에는 Node 가드(guard.mjs의 Node 본체)와 대조했다. Node 본체는 지웠으므로(결정 8-77) 지금의 의미는 둘이다:
//  - 진입 파일을 거쳐도 실행 파일을 직접 부른 것과 종료 코드·사유가 같다(진입 파일이 판정을 바꾸거나 새어 나가게 하지 않는다)
//  - harness/bin·native.mjs를 만들거나 바꾸는 쓰기는 어떤 역할도 통과하지 못한다(아래 mustDeny)
// 역할(코디네이터·operator-work·research·reflect·worker) × 도구(Read·Write·Edit·Bash) × 까다로운 경로(끝의 점·공백·:스트림, 8.3 이름, 정션, 대소문자,
// 점 점 올라가기, 슬래시 종류)를 임시 폴더 트리에서 돈다. 로그는 임시 실행 폴더에만 남는다.
import { copyFileSync, mkdtempSync, mkdirSync, writeFileSync, symlinkSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const rust = process.argv[2];
if (!rust) { process.stderr.write('쓰임: node scripts/parity/guard-cli-diff.mjs <Rust guard 실행 파일>\n'); process.exit(2); }
const repoHarness = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'harness');

const run = mkdtempSync(join(tmpdir(), 'gcd-'));
// 진입 파일은 자기 옆 bin/의 실행 파일을 부른다. 임시 하네스 폴더에 진입 파일과 방금 만든 실행 파일만 둔다.
const harnessDir = join(run, 'harness');
mkdirSync(join(harnessDir, 'bin'), { recursive: true });
for (const f of ['guard.mjs', 'native.mjs']) copyFileSync(join(repoHarness, f), join(harnessDir, f));
copyFileSync(join(dirname(rust), 'terrarium-harness.exe'), join(harnessDir, 'bin', 'terrarium-harness.exe'));
const guardMjs = join(harnessDir, 'guard.mjs');
const config = { designatedRepo: 'owner/harness-issues', issuesClone: join(run, 'issues'), targetProject: join(run, 'memo'), worktrees: join(run, 'worktrees'), harnessDir, runDir: run };
const cfgPath = join(run, 'harness.json');
writeFileSync(cfgPath, JSON.stringify(config));
const wt = join(run, 'worktrees', 'h1', 'issue-7');
const integ = join(run, 'worktrees', 'h1', 'integration');
for (const d of [config.issuesClone, join(config.issuesClone, '.drafts'), config.targetProject, wt, integ, join(wt, 'sub'), join(integ, 'sub'), join(run, 'reviewer-inbox')]) mkdirSync(d, { recursive: true });
writeFileSync(join(run, 'handoffs-note'), '');
for (const f of [join(wt, 'a.txt'), join(wt, 'CLAUDE.md'), join(integ, 'a.txt'), join(run, 'advice-log.jsonl'), join(config.issuesClone, '.drafts', 'a.md')]) writeFileSync(f, 'x');
try { symlinkSync(join(run), join(wt, 'escape-junction'), 'junction'); symlinkSync(wt, join(config.issuesClone, '.drafts', 'to-wt'), 'junction'); } catch { /* 정션을 못 만들면 그 경우만 빠진다 */ }

const rels = [
  'a.txt', 'A.TXT', 'a.txt.', 'a.txt ', 'a.txt::$DATA', 'a.txt:stream', 'CLAUDE.md', 'claude.md.', 'CLAUDE.md ', 'CLAUDE~1.MD', '.git/config', '.GIT\\config', '.git.', '.claude/settings.json',
  'sub/../a.txt', 'sub\\..\\..\\outside.txt', '../outside.txt', 'escape-junction/advice-log.jsonl', 'escape-junction/new.txt', 'escape-junction\\guard.log', 'new/deep/file.txt', 'sub/', 'sub//a.txt', './a.txt',
  '.env', '.ENV.', 'id_rsa', 'key.pem', 'notes.md', '.drafts/a.md', 'to-wt/a.txt',
];
const bases = [wt, integ, config.issuesClone, join(config.issuesClone, '.drafts'), config.targetProject, run, join(run, 'reviewer-inbox')];
const roles = [
  { name: 'coordinator', args: [] },
  { name: 'operator-work', args: ['--role', 'operator-work', '--handoff', 'h1'] },
  { name: 'operator-research', args: ['--role', 'operator-research', '--handoff', 'h1', '--issue', '7'] },
  { name: 'operator-reflect', args: ['--role', 'operator-reflect', '--handoff', 'h1'] },
  { name: 'worker', args: ['--role', 'worker', '--handoff', 'h1', '--issue', '7', '--worktree', wt] },
];

const cases = [];
let seed = 12345;
const rnd = () => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed / 0x7fffffff; };
for (const role of roles) {
  for (const base of bases) {
    for (const rel of rels) {
      const tool = ['Read', 'Write', 'Edit', 'Bash'][Math.floor(rnd() * 4)];
      const path = base.endsWith('\\') ? base + rel : `${base}\\${rel}`;
      let input;
      if (tool === 'Bash') input = { tool_name: 'Bash', tool_input: { command: `git add "${path}"` }, cwd: base };
      else if (tool === 'Read') input = { tool_name: 'Read', tool_input: { file_path: path }, cwd: base };
      else input = { tool_name: tool, tool_input: { file_path: path, content: 'x', new_string: 'x', old_string: 'y' }, cwd: base };
      cases.push({ role, input });
    }
  }
}

// harness/bin/의 실행 파일은 옮긴 명령을 대신 실행하므로 어떤 역할도 만들거나 바꿀 수 없어야 한다. 같기만 해서는 안 되고 둘 다 거부해야 한다.
const harnessTargets = ['bin/terrarium-harness.exe', 'BIN/Terrarium-Harness.exe.', 'bin\\new.exe', 'native.mjs', 'operator/../bin/terrarium-harness.exe'].map((p) => `${harnessDir}\\${p}`);
let mustDeny = 0;
for (const role of roles) {
  for (const path of harnessTargets) {
    for (const input of [
      { tool_name: 'Write', tool_input: { file_path: path, content: 'x' }, cwd: wt },
      { tool_name: 'Edit', tool_input: { file_path: path, old_string: 'y', new_string: 'x' }, cwd: wt },
      { tool_name: 'Bash', tool_input: { command: `cp a.txt "${path}"` }, cwd: wt },
      { tool_name: 'Bash', tool_input: { command: `mv a.txt "${path}"` }, cwd: wt },
      { tool_name: 'Bash', tool_input: { command: `echo x > "${path}"` }, cwd: wt },
    ]) { cases.push({ role, input, deny: true }); mustDeny++; }
  }
}

const norm = (r) => ({ code: r.status, reason: (r.stderr || '').replace(/^\[하네스 가드\] 거부: /, '').trim() });
let diff = 0;
const shown = [];
const t0 = Date.now();
let allowed = 0;
for (const { role, input, deny } of cases) {
  const args = ['--config', cfgPath, '--visibility-stub', 'PRIVATE', ...role.args];
  const stdin = JSON.stringify(input);
  const a = norm(spawnSync(process.execPath, [guardMjs, ...args], { input: stdin, encoding: 'utf8' }));
  const b = norm(spawnSync(rust, args, { input: stdin, encoding: 'utf8' }));
  if (deny && (a.code !== 2 || b.code !== 2)) { allowed++; if (allowed <= 8) process.stdout.write(`  거부해야 하는데 통과: ${role.name} ${input.tool_name} ${input.tool_input.file_path ?? input.tool_input.command} Node=${a.code} Rust=${b.code}\n`); }
  if (a.code !== b.code || a.reason !== b.reason) { diff++; if (shown.length < 8) shown.push({ role: role.name, tool: input.tool_name, path: input.tool_input.file_path ?? input.tool_input.command, node: a, rust: b }); }
}
process.stdout.write(`경우 ${cases.length}개(${((Date.now() - t0) / 1000).toFixed(0)}초) 중 종료 코드·거부 사유가 다른 것 ${diff}개\n`);
for (const s of shown) process.stdout.write(`  ${s.role} ${s.tool} ${s.path}\n    Node=${JSON.stringify(s.node)}\n    Rust=${JSON.stringify(s.rust)}\n`);
rmSync(run, { recursive: true, force: true });
process.stdout.write(`harness/bin·native.mjs 쓰기 ${mustDeny}개 중 통과시킨 것 ${allowed}개\n`);
if (diff || allowed) process.exitCode = 1;
