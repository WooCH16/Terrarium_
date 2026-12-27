// 이슈 #21: 사전 점검 스크립트. 외부 명령은 대역(exec, launcher)으로 바꾼다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { runPreflight, formatReport, MIN_PROVIDERS } from '../../scripts/parity/oracle/preflight.mjs';
import { parseUsage } from '../../scripts/parity/oracle/operator/agy-check.mjs';
import { skipNoNative } from './helpers/native-exe.mjs';

const harnessDir = join(dirname(fileURLToPath(import.meta.url)), '..');
const CFG = {
  allowedModels: ['claude', 'gemini', 'muse'],
  runners: { claude: { cli: 'claude', command: ['claude'] }, gemini: { cli: 'agy', command: ['agy'] }, muse: { cli: 'pi', command: ['pi'] } },
};

// have: 실행되는 CLI 이름들. out: 명령별 결과 덮어쓰기('gh auth status' 등)
function deps({ have = ['git', 'gh', 'claude', 'agy', 'pi'], out = {}, env = {}, nodeVersion = '24.1.0', jev = true } = {}) {
  const calls = [];
  return {
    calls,
    env, nodeVersion, cfg: CFG,
    findJevKey: () => (jev ? { key: 'k', source: 'test' } : null),
    agyRefusal: () => null,
    agyUsage: () => 'Weekly 93%, Five Hour 95%',
    launcher: (name) => (have.includes(name) ? { bin: `/bin/${name}`, args: [] } : null),
    exec: (bin, args) => {
      const key = `${bin.split('/').pop()} ${args.join(' ')}`;
      calls.push(key);
      if (key in out) return out[key];
      if (key === 'claude --version') return { status: 0, stdout: '2.1.337 (Claude Code)\n', stderr: '' };
      return { status: 0, stdout: `${key} ok\n`, stderr: '' };
    },
  };
}
const byId = (res, id) => res.checks.find((c) => c.id === id);

test('#21: 모두 갖추면 통과하고, 모델 3곳을 센다', () => {
  const res = runPreflight({}, deps());
  assert.equal(res.ok, true, formatReport(res));
  assert.equal(res.providers, 3);
  assert.deepEqual(res.models.map((m) => [m.model, m.ok]), [['claude', true], ['gemini', true], ['muse', true]]);
  assert.equal(byId(res, 'repo'), undefined, '--repo 없으면 저장소 검사를 하지 않는다');
  assert.match(formatReport(res), /Antigravity \(pi\)|Antigravity \(agy\)/, '화면에는 gemini 대신 Antigravity로 보인다');
});

test(`#21: 쓸 수 있는 워커 모델이 ${MIN_PROVIDERS}곳 미만이면 실패하고 무엇을 설치할지 알린다(결정 9-3, 바뀜: 1곳)`, () => {
  assert.equal(MIN_PROVIDERS, 1);
  const one = runPreflight({}, deps({ have: ['git', 'gh', 'claude'] }));
  assert.equal(byId(one, 'providers').ok, true, '워커 모델 1곳이면 된다(리뷰어는 Jev)');
  assert.match(byId(one, 'providers').detail, /^1곳: claude$/);
  const res = runPreflight({}, deps({ have: ['git', 'gh', 'claude'], out: { 'claude --version': { status: 1, stdout: '', stderr: 'x' } } }));
  assert.equal(res.ok, false);
  const p = byId(res, 'providers');
  assert.equal(p.ok, false);
  assert.match(p.detail, /^0곳: 없음$/);
  assert.match(p.fix, /Antigravity\(agy\)/);
  assert.match(p.fix, /muse\(pi\)/);
  assert.match(formatReport(res), /사전 점검 실패/);
});

test('#21: 실행은 되지만 --version이 실패하는 CLI는 쓸 수 없는 것으로 센다', () => {
  const res = runPreflight({}, deps({ out: { 'agy --version': { status: 1, stdout: '', stderr: 'boom\n' }, 'pi --version': { status: 1, stdout: '', stderr: '' } } }));
  assert.equal(res.providers, 1);
  assert.equal(res.ok, true, '워커 모델 1곳(claude)이면 통과(결정 9-3 바뀜)');
  assert.equal(res.models.find((m) => m.model === 'gemini').ok, false);
  assert.equal(res.models.find((m) => m.model === 'gemini').detail, 'boom');
});

test('#21: node 버전, git, gh 설치와 로그인을 확인한다', () => {
  assert.equal(byId(runPreflight({}, deps({ nodeVersion: '20.11.0' })), 'node').ok, false);
  assert.equal(byId(runPreflight({}, deps({ have: ['gh', 'claude', 'agy'] })), 'git').ok, false);
  const noGh = runPreflight({ repo: 'owner/x' }, deps({ have: ['git', 'claude', 'agy'] }));
  assert.equal(byId(noGh, 'gh').ok, false);
  assert.equal(byId(noGh, 'gh-auth'), undefined);
  assert.equal(byId(noGh, 'repo').ok, false, 'gh가 없으면 저장소도 확인하지 못한 것으로 실패');
  const noAuth = runPreflight({}, deps({ out: { 'gh auth status': { status: 1, stdout: '', stderr: 'You are not logged into any GitHub hosts.\n' } } }));
  assert.equal(byId(noAuth, 'gh-auth').ok, false);
  assert.match(byId(noAuth, 'gh-auth').fix, /gh auth login/);
});

test('#21: --repo는 지정 저장소가 PRIVATE일 때만 통과한다', () => {
  const v = (vis) => ({ 'gh repo view owner/x --json visibility -q .visibility': { status: 0, stdout: `${vis}\n`, stderr: '' } });
  assert.equal(byId(runPreflight({ repo: 'owner/x' }, deps({ out: v('PRIVATE') })), 'repo').ok, true);
  assert.equal(byId(runPreflight({ repo: 'owner/x' }, deps({ out: v('PUBLIC') })), 'repo').ok, false);
  const missing = runPreflight({ repo: 'owner/x' }, deps({ out: { 'gh repo view owner/x --json visibility -q .visibility': { status: 1, stdout: '', stderr: 'Could not resolve\n' } } }));
  assert.equal(byId(missing, 'repo').ok, false);
  assert.equal(byId(missing, 'repo').detail, 'Could not resolve');
  // 결정 8-28: 없으면 setup --create-repo가 만들어 준다고 알리고, 공개 저장소는 만들어 주지 않는다고 따로 적는다
  const fix = byId(missing, 'repo').fix;
  assert.match(fix, /gh repo create owner\/x --private/);
  assert.match(fix, /--create-repo/);
  assert.match(fix, /저장소가 없으면/);
  assert.match(fix, /공개인 저장소는 만들어 주지 않으니/);
});

test('#21: HARNESS_CLAUDE_BIN이 .cmd이면 실패하고 .exe면 통과한다(Windows npm 셔틀 문제)', () => {
  const bad = runPreflight({}, deps({ env: { HARNESS_CLAUDE_BIN: 'C:/npm/claude.cmd' } }));
  assert.equal(byId(bad, 'claude-bin').ok, false);
  assert.match(byId(bad, 'claude-bin').fix, /claude\.exe/);
  assert.equal(byId(runPreflight({}, deps({ env: { HARNESS_CLAUDE_BIN: 'C:/npm/claude.exe' } })), 'claude-bin').ok, true);
  assert.equal(byId(runPreflight({}, deps()), 'claude-bin'), undefined);
});

test('안전장치 훅의 onFailure를 아는 Claude Code(2.1.295) 이상이어야 한다', () => {
  const at = (stdout) => runPreflight({}, deps({ out: { 'claude --version': { status: 0, stdout, stderr: '' } } }));
  for (const v of ['2.1.295', '2.1.1000', '2.2.0', '3.0.0']) assert.equal(byId(at(`${v} (Claude Code)\n`), 'claude').ok, true, v);
  for (const out of ['2.1.294 (Claude Code)\n', '2.1.30 (Claude Code)\n', '1.9.999 (Claude Code)\n', 'unknown\n']) {
    const res = at(out);
    assert.equal(byId(res, 'claude').ok, false, out);
    assert.match(byId(res, 'claude').fix, /2\.1\.295/);
    assert.equal(res.models.find((m) => m.model === 'claude').ok, false, 'claude 워커도 쓸 수 없다');
    assert.equal(res.models.find((m) => m.model === 'muse').ok, true);
  }
});

test('#21: claude CLI는 코디네이터 검사와 모델 검사에서 한 번만 실행한다', () => {
  const d = deps();
  runPreflight({}, d);
  assert.equal(d.calls.filter((c) => c === 'claude --version').length, 1);
});

test('#21: 명령줄 사용법 오류는 종료 코드 2', { skip: skipNoNative }, () => {
  for (const args of [['--bogus'], ['--repo'], ['--repo', 'not a repo'], ['--run'], ['--run', 'no-such-folder']]) {
    const r = spawnSync(process.execPath, [join(harnessDir, 'preflight.mjs'), ...args], { encoding: 'utf8' });
    assert.equal(r.status, 2, args.join(' '));
  }
});

test('#44: Jev 키가 없으면 실패하고, 있으면 출처만 보이고 값은 보이지 않는다', () => {
  const none = runPreflight({}, deps({ jev: false }));
  assert.equal(none.ok, false);
  assert.equal(byId(none, 'jev-key').ok, false);
  assert.match(byId(none, 'jev-key').fix, /TYPESAFE_API_KEY/);
  const ok = runPreflight({}, deps());
  assert.equal(byId(ok, 'jev-key').detail, '있음(test)');
  assert.ok(!JSON.stringify(ok).includes('"k"'), '키 값은 결과에 없다');
});

test('#26: Pi로 띄우는 모델은 pi auth check --model로 계정 준비까지 본다', () => {
  const cfg = { allowedModels: ['claude', 'muse'], runners: { claude: { cli: 'pi', command: ['pi'], modelId: 'anthropic/claude-x' }, muse: { cli: 'pi', command: ['pi'], modelId: 'meta/muse-x' } } };
  const d = deps({ out: { 'pi auth check --model anthropic/claude-x': { status: 1, stdout: 'not_ready\n', stderr: '' } } });
  const res = runPreflight({}, { ...d, cfg });
  assert.deepEqual(res.models.map((m) => [m.model, m.ok]), [['claude', false], ['muse', true]]);
  assert.match(res.models[0].detail, /not_ready.*pi auth login/);
  assert.equal(res.providers, 1);
});

// 문제 기록 66·67: 로그인이 있어도 그 모델을 쓸 권한이 없을 수 있다. 모델을 한 번 불러 봐야 안다.
test('Pi 모델은 짧은 요청을 한 번 보내 보고, 접근 권한이 없다는 답이면 쓸 수 없다고 한다', () => {
  const cfg = { allowedModels: ['muse'], runners: { muse: { cli: 'pi', command: ['pi'], modelId: 'meta/muse-x' } } };
  const ask = 'pi -p --model meta/muse-x --no-session --no-tools --no-extensions --no-skills --no-mcp --no-context-files --no-prompt-templates --no-themes --no-approve Reply with OK.';
  const muse = (r, more = {}) => { const d = deps({ out: { [ask]: r, ...more } }); return { m: runPreflight({}, { ...d, cfg }).models[0], calls: d.calls }; };
  const good = muse({ status: 0, stdout: 'OK\n', stderr: '' });
  assert.equal(good.m.ok, true);
  assert.match(good.m.detail, /계정 준비됨\(meta\/muse-x\), 모델 응답 확인$/);
  assert.equal(good.calls.filter((c) => c === ask).length, 1, '한 번만 부른다');
  for (const stderr of ['meta API error (404): {"code":"model_not_found","message":"x"}', 'API error (403): forbidden', 'API error (401): bad key sk-secret', '{"error":{"code":404,"status":"NOT_FOUND"}}', '{"error":{"code":400,"status":"INVALID_ARGUMENT","reason":"API_KEY_INVALID"}}']) {
    const { m } = muse({ status: 1, stdout: '', stderr });
    assert.equal(m.ok, false, stderr);
    assert.match(m.detail, /모델 접근 권한 없음\(meta\/muse-x\)/);
    assert.ok(!m.detail.includes('sk-secret'), '제공사 오류 글은 옮기지 않는다');
  }
  // 분명한 거절이 아니면 막지 않는다. 네트워크가 잠깐 나빠서 시작이 잠기면 안 된다.
  for (const r of [{ status: -1, stdout: '', stderr: '', error: 'spawnSync pi ETIMEDOUT' }, { status: 1, stdout: '', stderr: 'API error (429): rate limited' }, { status: 1, stdout: '', stderr: 'API error (503): overloaded, request 404123' }, { status: 1, stdout: '', stderr: 'getaddrinfo ENOTFOUND api.example' }]) {
    const { m } = muse(r);
    assert.equal(m.ok, true, r.stderr || r.error);
    assert.match(m.detail, /모델 응답은 확인 못 함\(meta\/muse-x\)/);
  }
  // 계정이 준비되지 않았으면 부르지 않는다
  const out = muse({ status: 0, stdout: '', stderr: '' }, { 'pi auth check --model meta/muse-x': { status: 1, stdout: 'not_ready\n', stderr: '' } });
  assert.equal(out.m.ok, false);
  assert.ok(!out.calls.includes(ask));
});

test('#26: secretEnv가 있는 모델은 비밀값이 없으면 쓸 수 없고, 있으면 확인 명령에만 넘기며 결과에 값이 없다', () => {
  const cfg = { allowedModels: ['gemini'], runners: { gemini: { cli: 'pi', command: ['pi'], modelId: 'google/g', secretEnv: ['GEMINI_API_KEY'] } } };
  const none = runPreflight({}, { ...deps(), cfg, readSecret: () => null });
  assert.equal(none.models[0].ok, false);
  assert.match(none.models[0].detail, /GEMINI_API_KEY 없음/);
  const seenEnv = [];
  const d = deps();
  const exec = d.exec;
  const res = runPreflight({}, { ...d, cfg, readSecret: () => ({ value: 'g-secret', source: 'test' }), exec: (bin, args, t, extra) => { seenEnv.push(extra); return exec(bin, args); } });
  assert.equal(res.models[0].ok, true);
  assert.ok(seenEnv.some((e) => e?.GEMINI_API_KEY === 'g-secret'));
  assert.ok(!JSON.stringify(res).includes('g-secret'));
});

test('agy 모델은 확인한 버전이고 로그인(한도를 읽을 수 있음)까지 되어야 쓸 수 있다', () => {
  const gemini = (res) => res.models.find((m) => m.model === 'gemini');
  const ok = gemini(runPreflight({ run: 'R' }, deps()));
  assert.equal(ok.ok, true);
  assert.match(ok.detail, /Weekly 93%/);
  const seen = [];
  const old = gemini(runPreflight({ run: 'R' }, { ...deps(), agyRefusal: (run) => { seen.push(run); return '확인한 기록이 없어 쓰지 않습니다. agy-verify'; }, agyUsage: () => assert.fail('확인 전에는 더 부르지 않는다') }));
  assert.deepEqual(seen, ['R']);
  assert.equal(old.ok, false);
  assert.match(old.detail, /agy-verify/);
  const out = gemini(runPreflight({ run: 'R' }, { ...deps(), agyUsage: () => null }));
  assert.equal(out.ok, false);
  assert.match(out.detail, /로그인/);
});

test('실행되는지 볼 때도 agy는 키 환경 변수를 받지 않는다', (t) => {
  const dir = mkdtempSync(`${tmpdir()}/pf-agy-`);
  const fake = `${dir}/agy.mjs`;
  writeFileSync(fake, "import { writeFileSync } from 'node:fs';\nwriteFileSync(new URL('seen.json', import.meta.url), JSON.stringify(Object.keys(process.env)));\nconsole.log('1.6.3');\n");
  process.env.PF_TEST_TOKEN = 'secret';
  t.after(() => { delete process.env.PF_TEST_TOKEN; rmSync(dir, { recursive: true, force: true }); });
  const cfg = { allowedModels: ['gemini'], runners: { gemini: { cli: 'agy', command: ['agy'] } } };
  const { exec, launcher, ...d } = deps({ env: { HARNESS_AGY_BIN: fake, HARNESS_GIT_BIN: `${dir}/none`, HARNESS_GH_BIN: `${dir}/none`, HARNESS_CLAUDE_BIN: `${dir}/none` } });
  const res = runPreflight({}, { ...d, cfg });
  assert.match(res.models[0].detail, /^1\.6\.3/);
  const seen = JSON.parse(readFileSync(`${dir}/seen.json`, 'utf8')).map((n) => n.toUpperCase());
  assert.ok(!seen.includes('PF_TEST_TOKEN'), '키가 agy에 보인다');
  assert.ok(seen.includes('PATH'));
});

test('parseUsage: Gemini 한도 줄이 있어야 로그인으로 본다(종료 코드는 보지 않는다)', () => {
  assert.equal(parseUsage('Gemini Models\tWeekly Limit Remaining\t93%\t2026-12-08T13:19:19Z\r\nGemini Models\tFive Hour Limit Remaining\t95%\tx\r\nClaude and GPT models\tWeekly Limit Remaining\t100%\tx\r\n'), 'Weekly 93%, Five Hour 95%');
  assert.equal(parseUsage('Please sign in to continue\n'), null);
  assert.equal(parseUsage(''), null);
});

test('--run을 주면 그 실행 폴더의 operator.local.json으로 켠 agy를 본다', () => {
  const run = mkdtempSync(`${tmpdir()}/pf-run-`);
  writeFileSync(`${run}/operator.local.json`, JSON.stringify({ runners: { gemini: { cli: 'agy' } } }));
  const { cfg, ...d } = deps();
  const res = runPreflight({ run }, { ...d, readSecret: () => null });
  assert.equal(res.models.find((m) => m.model === 'gemini').cli, 'agy');
  assert.equal(res.models.find((m) => m.model === 'gemini').ok, true, 'API 키 없이 쓴다');
  rmSync(run, { recursive: true, force: true });
});

test('--run의 로컬 설정이 깨졌으면 죽지 않고 실패 항목으로 알린다', () => {
  const run = mkdtempSync(`${tmpdir()}/pf-bad-`);
  writeFileSync(`${run}/operator.local.json`, '{ broken');
  const { cfg, ...d } = deps();
  const res = runPreflight({ run }, d);
  assert.equal(res.ok, false);
  assert.equal(byId(res, 'config').ok, false);
  assert.match(byId(res, 'config').detail, /로컬 설정/);
  rmSync(run, { recursive: true, force: true });
});

// 결정 8-32: 대상 저장소의 Actions 흐름은 실패가 아니라 경고다(로컬 흐름으로 돈다).
test('대상 저장소: 없으면 경고 하나, 있으면 워크플로·Actions PR 권한을 읽어 안내(점검 결과는 통과 그대로)', () => {
  const none = runPreflight({}, deps());
  assert.equal(none.ok, true);
  assert.equal(byId(none, 'target-remote').ok, false);
  assert.equal(byId(none, 'target-remote').required, false);
  assert.match(formatReport(none), /경고  대상 저장소/);
  assert.match(byId(none, 'target-remote').fix, /로컬 흐름\(run-reflect\)/);
  const perm = (o) => ({ 'gh api repos/owner/app/actions/permissions/workflow': { status: 0, stdout: JSON.stringify(o), stderr: '' } });
  const good = runPreflight({ targetRepo: 'owner/app' }, deps({ out: { 'gh repo view owner/app --json visibility -q .visibility': { status: 0, stdout: 'PUBLIC\n', stderr: '' }, ...perm({ default_workflow_permissions: 'read', can_approve_pull_request_reviews: true }) } }));
  assert.equal(good.ok, true);
  for (const id of ['target-remote', 'target-workflows', 'target-actions']) assert.equal(byId(good, id).ok, true, id);
  assert.match(byId(good, 'target-remote').detail, /링크만/);
  const d = deps({ out: { 'gh api repos/owner/app/contents/.github/workflows/harness-train.yml?ref=main --jq .path': { status: 1, stdout: '', stderr: 'Not Found' }, ...perm({ default_workflow_permissions: 'read', can_approve_pull_request_reviews: false }) } });
  const bad = runPreflight({ targetRepo: 'owner/app' }, d);
  assert.equal(bad.ok, true, '경고는 점검 실패가 아니다');
  assert.match(byId(bad, 'target-workflows').detail, /harness-train\.yml/);
  assert.equal(byId(bad, 'target-actions').ok, false);
  assert.match(byId(bad, 'target-actions').fix, /Allow GitHub Actions to create and approve pull requests/);
  assert.ok(d.calls.every((c) => !/^gh (pr|workflow|run) /.test(c)), '읽기만 한다');
});
