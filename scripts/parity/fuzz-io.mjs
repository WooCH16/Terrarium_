// 파일·프로세스를 다루는 함수의 대조: 가짜 gh, 로컬 bare 저장소, 자리 표 파일, harness.json, 하달 폴더.
// Node 원본의 결과를 함수 코퍼스 모양으로 낸다. replay-fn.mjs --cmd로 재생한다. 프로세스를 띄우므로 건수는 작게 둔다.
//   node scripts/parity/fuzz-io.mjs <씨앗> <건수> <작업 폴더> <출력 파일>
import { writeFileSync, mkdirSync, readFileSync, readdirSync, utimesSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { encode } from './fn-encode.mjs';
import { harnessModule } from './module-path.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const load = (m) => import(pathToFileURL(harnessModule(root, m)).href);
const flow = await load('operator/github-flow.mjs');
const slots = await load('operator/worker-slots.mjs');
const { nextHandoff } = await load('operator/handoff.mjs');
const [seedArg = '1', countArg = '60', dir = 'fuzz-io', out = 'fuzz-io.jsonl'] = process.argv.slice(2);
let seed = Number(seedArg) >>> 0 || 1;
const rand = (n) => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed % n; };
const pick = (a) => a[rand(a.length)];
const work = dir.replace(/\\/g, '/');
mkdirSync(work, { recursive: true });
const rows = [];
const push = (module, fn, args, result) => rows.push(JSON.stringify({ module, fn, args: encode(args), result: encode(result) }));
const tryIt = async (f) => { try { return { value: await f() }; } catch { return { threw: true }; } };
const F = 'operator/github-flow.mjs';
const stub = join(here, 'stub-gh.mjs').replace(/\\/g, '/');

// gh: 인자 모양, 종료 코드, stderr 판정까지 원본의 makeGh를 거쳐 비교한다.
const pr = () => ({ number: rand(5) + 1, url: `u${rand(9)}`, headRefOid: pick(['a1', 'b2']), state: pick(['OPEN', 'MERGED']), baseRefName: pick(['main', 'integration/h1']), headRefName: pick(['h1/issue-7', 'h1/issue-70']) });
for (let i = 0; i < Number(countArg); i += 1) {
  const spec = {
    stdout: pick(['', '[]', 'x', '{}', JSON.stringify(Array.from({ length: rand(3) }, pr)), JSON.stringify([{ name: 'ci', bucket: pick(['pass', 'fail', 'pending']), link: 'l' }])]),
    stderr: pick(['', 'no checks reported on the branch\n', 'No Checks Reported\n', 'HTTP 404\n']),
    code: pick([0, 0, 0, 1, 2, 8]),
  };
  const log = `${work}/gh-${seedArg}-${i}.log`;
  const gh = flow.makeGh({ ...process.env, HARNESS_GH_BIN: stub, STUB_SPEC: JSON.stringify(spec), STUB_LOG: log });
  const kind = pick(['findPrGh', 'readChecksGh', 'hasWorkflowGh']);
  const call = [pick(['main', 'integration/h1']), pick(['h1/issue-7', 'h1/issue-70']), pick([null, 'a1']), pick(['all', 'open']), rand(9) + 1];
  const [base, head, sha, state, number] = call;
  const got = await tryIt(() => (kind === 'findPrGh' ? flow.findPr(gh, 'o/r', { head, base, sha: sha ?? undefined, state }) : kind === 'readChecksGh' ? flow.readChecks(gh, 'o/r', number) : flow.hasWorkflow(gh, 'o/r', flow.WORKFLOWS.train)));
  const argv = readFileSync(log, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  push(F, kind, [spec, stub, call], { ...got, argv });
}

// git ls-remote: 로컬 bare 저장소
const git = (cwd, ...args) => execFileSync('git', ['-C', cwd, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
const repo = `${work}/repo-${seedArg}`;
const bare = `${work}/bare-${seedArg}.git`;
mkdirSync(repo, { recursive: true });
git(repo, 'init', '-q', '-b', 'main');
git(repo, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', 'commit', '-q', '--allow-empty', '-m', 'c');
for (const b of ['h1/issue-7', 'h1/issue-70', 'x/main']) git(repo, 'branch', b);
execFileSync('git', ['clone', '-q', '--bare', repo, bare], { stdio: 'ignore' });
const rgit = flow.makeRemoteGit(process.env);
for (const branch of ['main', 'h1/issue-7', 'h1/issue-70', 'issue-7', 'x/main', 'nope', 'h1']) {
  push(F, 'remoteShaGit', [repo, bare, branch], await tryIt(() => flow.remoteSha(rgit, repo, bare, branch)));
}
push(F, 'remoteShaGit', [repo, `${bare}-missing`, 'main'], await tryIt(() => flow.remoteSha(rgit, repo, `${bare}-missing`, 'main')));

// harness.json
const good = { harnessDir: 'h', targetProject: 't', designatedRepo: 'o/r' };
for (const content of [null, '{', '[]', '{}', JSON.stringify(good), JSON.stringify({ ...good, designatedRepo: 'o' }), JSON.stringify({ ...good, harnessDir: 1 }), JSON.stringify({ ...good, targetProject: null }), JSON.stringify({ ...good, extra: 1 })]) {
  const run = `${work}/run-${seedArg}-${rows.length}`;
  mkdirSync(run, { recursive: true });
  if (content !== null) writeFileSync(`${run}/harness.json`, content);
  push(F, 'readRunConfig', [content], await tryIt(() => flow.readRun({ HARNESS_RUN_DIR: run }).config));
}

// 하달 폴더 점유
for (let i = 0; i < 20; i += 1) {
  const taken = ['h1', 'h2', 'h3', 'h5', 'h01', 'H4'].filter(() => rand(2));
  const run = `${work}/ho-${seedArg}-${i}`;
  for (const t of taken) mkdirSync(`${run}/handoffs/${t}`, { recursive: true });
  push('operator/handoff.mjs', 'nextHandoffIn', [taken], nextHandoff(run));
}

// 자리 받기: 산 프로세스·죽은 프로세스·깨진 표·오래된 표가 섞인 폴더에서 내 순번과 남는 표 수. 기다리는 대신 바로 멈춘다.
for (let i = 0; i < Number(countArg); i += 1) {
  const claims = Array.from({ length: rand(5) }, (_, n) => ({ at: rand(1000), n, kind: pick(['alive', 'alive', 'dead', 'broken', 'stale', 'later']) }));
  const limit = rand(4);
  const run = `${work}/slot-${seedArg}-${i}`;
  mkdirSync(`${run}/worker-slots`, { recursive: true });
  for (const c of claims) {
    const stamp = c.kind === 'later' ? '999999999999999' : String(c.at).padStart(15, '0');
    const file = `${run}/worker-slots/${stamp}-${String(c.n).padStart(8, '0')}-x.json`;
    writeFileSync(file, c.kind === 'broken' ? '{' : JSON.stringify({ pid: c.kind === 'dead' ? 999999999 : process.pid }));
    if (c.kind === 'stale') utimesSync(file, new Date(Date.now() - 13 * 3600 * 1000), new Date(Date.now() - 13 * 3600 * 1000));
  }
  const slot = await slots.acquireSlot({ run, limit: () => limit, isStopped: () => true });
  const rank = slot ? slot.running : null;
  const before = readdirSync(`${run}/worker-slots`).length;
  slot?.release();
  push('operator/worker-slots.mjs', 'acquireSlotIn', [claims, limit], { rank, held: before, left: readdirSync(`${run}/worker-slots`).length });
}
writeFileSync(out, rows.join('\n') + '\n');
process.stdout.write(`${rows.length}건\n`);
