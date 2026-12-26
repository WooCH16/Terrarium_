// 오퍼레이터 서버(docs/plans/plan-operator-server.md).
// 가짜 ssh로 뜬 서버는 이 PC에 진짜로 떠 있는 프로세스다. 시험이 끝나면 helpers/remote.mjs가 끝낸다.
import { nativeTest as test } from './helpers/native-exe.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { alive, files, json, remoteRun, serverPid, setup, TOKENS, until, waitToken } from './helpers/remote.mjs';

const kill = (pid) => spawnSync('taskkill', ['/F', '/PID', String(pid)]);
const agentOf = (s) => `${s.home}/.terrarium-remote/${readdirSync(`${s.home}/.terrarium-remote`).find((f) => f.startsWith('agent-'))}`;
const powershell = (script) => execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8' });

test('확인은 서버를 띄우지 않고, 하달이 붙으면 뜨고, 죽었으면 다시 뜨고, 끄면 없어진다', () => {
  const s = setup();
  assert.deepEqual([s.look().state, serverPid(s.home)], ['off', null]);
  const first = s.on();
  assert.deepEqual([first.ok, first.state, first.handoffs], [true, 'started', []]);
  const pid = serverPid(s.home);
  assert.equal(first.pid, pid);
  const second = s.look();
  assert.deepEqual([second.state, second.pid, second.startedAt], ['ok', pid, first.startedAt]);
  kill(pid);
  assert.equal(s.look().state, 'off');
  const third = s.on();
  assert.deepEqual([third.state, third.pid === pid], ['started', false]);
  assert.deepEqual(s.off(), { ok: true, error: null });
  assert.equal(alive(third.pid), false);
  assert.ok(!existsSync(`${s.home}/.terrarium-remote/server.json`));
  assert.deepEqual(s.off(), { ok: true, error: null }); // 없는 서버를 꺼도 된다
  writeFileSync(s.down, '');
  assert.match(JSON.stringify(s.look()), /"state":"unreachable".*닿지 못했습니다/);
});

test('첫 하달에 뜨고, 도는 동안에는 연결이 끊겨도 남고, 다 끝나고 일이 없으면 스스로 내려간다', async () => {
  const s = setup();
  const quick = { TERRARIUM_SERVER_IDLE_MS: '1500' };
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { ...quick, HARNESS_BG_WAIT_MS: '1000' });
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  const pid = serverPid(s.home);
  assert.ok(pid, '첫 하달이 서버를 띄운다');
  writeFileSync(s.down, ''); // 이 PC가 꺼진 것처럼
  await new Promise((r) => setTimeout(r, 5000));
  assert.equal(serverPid(s.home), pid, '하달이 도는 동안에는 붙은 연결이 없어도 내려가지 않는다');
  rmSync(s.down);
  rmSync(s.hold);
  const done = s.call(['wait-operator', '--wait', waitToken(first)], quick);
  assert.equal(done.status, 0, done.stdout + done.stderr);
  await until('서버가 내려감', () => !alive(pid), 15000);
  assert.ok(!existsSync(`${s.home}/.terrarium-remote/server.json`));
  assert.equal(s.look().state, 'off');
  // 다음 하달은 다시 띄운다
  assert.equal(s.call(['run-operator', '--issues', '8']).status, 0);
  assert.ok(serverPid(s.home));
});

test('그 컴퓨터에 아직 프로그램이 없을 때 여럿이 한꺼번에 붙어도 모두 붙고, 서버는 하나만 뜬다', async () => {
  const s = setup();
  const seen = (await Promise.all([1, 2, 3, 4].map(() => s.start(['server-on', `${s.root}/remote.json`])))).map((r) => JSON.parse(r.stdout));
  assert.deepEqual(new Set(seen.map((r) => r.pid)), new Set([serverPid(s.home)]), JSON.stringify(seen));
  // 올리던 임시 파일이 남지 않는다
  assert.deepEqual(readdirSync(`${s.home}/.terrarium-remote`).filter((f) => !/^(agent-[0-9a-f]{12}\.exe|server\.json)$/.test(f)), []);
});

test('그 컴퓨터의 프로그램이 망가져 있으면 다시 올려 쓴다', () => {
  const s = setup();
  s.on();
  s.off();
  const agent = agentOf(s);
  writeFileSync(agent, '올리다 만 파일');
  assert.equal(s.on().state, 'started');
  assert.equal(agentOf(s), agent);
  assert.ok(!readdirSync(`${s.home}/.terrarium-remote`).some((f) => f.endsWith('.tmp')));
});

test('서버로 하달: 결과는 서버 없이 할 때와 같고, 끝난 바로 뒤에는 서버가 남으며(이어지는 하달이 쓴다), 토큰은 서버에 남지 않는다', () => {
  const s = setup();
  writeFileSync(`${s.run}/worker-limit.json`, JSON.stringify({ maxWorkers: 4 }));
  const r = s.call(['run-operator', '--issues', '7']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.equal(r.stdout.trim(), '#7 | 진행중 | https://x/issues/7');
  assert.doesNotMatch(r.stderr, /서버/);
  assert.match(s.git('log', '-1', '--format=%s', 'h1/issue-7'), /이슈 7/);
  assert.equal(json(s.seen).env.CLAUDE_CODE_OAUTH_TOKEN, 'claude');
  assert.equal(json(`${remoteRun(s)}/worker-limit.json`).maxWorkers, 4); // 문제 76
  const pid = serverPid(s.home);
  assert.ok(pid);
  const secret = (text) => Object.values(TOKENS).some((t) => text.includes(t));
  for (const f of files(s.home)) assert.ok(!secret(readFileSync(f, 'latin1')), `토큰이 파일에 남음: ${f}`);
  assert.ok(!secret(powershell(`(Get-CimInstance Win32_Process -Filter 'ProcessId=${pid}').CommandLine`)));
  // 서버의 메모리(환경 변수도 여기 있다)를 모두 읽어 토큰을 찾는다. 자기 실행 파일의 글자는 찾아야 한다(제대로 읽었는지)
  const found = powershell(`
$c = Add-Type -PassThru -Name M -Namespace T -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("kernel32")] static extern System.IntPtr OpenProcess(int a, bool b, int c);
[System.Runtime.InteropServices.DllImport("kernel32")] static extern System.IntPtr VirtualQueryEx(System.IntPtr p, System.IntPtr a, long[] i, System.IntPtr n);
[System.Runtime.InteropServices.DllImport("kernel32")] static extern bool ReadProcessMemory(System.IntPtr p, System.IntPtr a, byte[] b, System.IntPtr n, out System.IntPtr r);
public static string Find(int pid, string[] words) {
  var p = OpenProcess(0x410, false, pid); var i = new long[6]; long at = 0; var hit = new System.Collections.Generic.SortedSet<string>();
  while (VirtualQueryEx(p, new System.IntPtr(at), i, new System.IntPtr(48)) != System.IntPtr.Zero) {
    long size = i[3]; int state = (int)i[4], protect = (int)(i[4] >> 32);
    if (state == 0x1000 && (protect & 0x101) == 0 && size < 0x10000000) {
      var b = new byte[size]; System.IntPtr got;
      if (ReadProcessMemory(p, new System.IntPtr(at), b, new System.IntPtr(size), out got)) {
        foreach (var e in new[] { System.Text.Encoding.GetEncoding(28591), System.Text.Encoding.Unicode }) {
          var t = e.GetString(b); foreach (var w in words) if (t.IndexOf(w, System.StringComparison.Ordinal) >= 0) hit.Add(w);
        }
      }
    }
    at = i[0] + size;
  }
  return string.Join(",", hit);
}
'@
$c::Find(${pid}, @('operator-server', '${Object.values(TOKENS).join("', '")}'))`).trim();
  assert.equal(found, 'operator-server');
});

test('도는 중에 서버가 죽어도 하달은 끝까지 가고 결과를 받는다', async () => {
  const s = setup();
  writeFileSync(s.hold, '');
  const first = s.call(['run-operator', '--issues', '7'], { HARNESS_BG_WAIT_MS: '1000' });
  await until('도는 기록', () => existsSync(`${s.run}/handoffs/h1/workers.jsonl`));
  assert.deepEqual(s.look().handoffs.map((h) => h.handoff), ['h1']);
  kill(serverPid(s.home));
  const again = s.on();
  assert.deepEqual([again.state, again.handoffs.map((h) => h.handoff)], ['started', ['h1']]); // 새 서버가 이어서 본다
  rmSync(s.hold);
  const done = s.call(['wait-operator', '--wait', waitToken(first)]);
  assert.equal(done.status, 0, done.stdout + done.stderr);
  assert.match(s.git('log', '-1', '--format=%s', 'h1/issue-7'), /이슈 7/);
  assert.equal(json(`${s.run}/handoffs/no-report.json`)['7'], 1, '두 번 돌지 않았다');
});

// 프로세스를 멈춰 세운다(듣는 자리는 남아 연결은 되는데 답이 없다)
const suspend = (pid) => powershell(`(Add-Type -PassThru -Name S -Namespace T -MemberDefinition '[System.Runtime.InteropServices.DllImport("ntdll")] public static extern int NtSuspendProcess(System.IntPtr h);')::NtSuspendProcess((Get-Process -Id ${pid}).Handle)`);

test('답하지 않는 서버: 확인은 멈춤으로 알리고 그대로 두며, 하달은 갈아 끼우고 간다', async () => {
  const s = setup();
  const { pid } = s.on();
  suspend(pid);
  assert.deepEqual([s.look().state, alive(pid)], ['hung', true]);
  const r = await s.start(['run-operator', '--issues', '7']);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.doesNotMatch(r.stderr, /서버/);
  assert.deepEqual([alive(pid), s.look().state], [false, 'ok']);
});

test('멈춘 서버에 하달 셋이 함께 붙어도 하나만 갈아 끼우고, 새로 뜬 서버를 서로 끝내지 않는다', async () => {
  const s = setup();
  const { pid } = s.on();
  suspend(pid);
  const pids = new Set([pid]);
  const watch = setInterval(() => { try { pids.add(json(`${s.home}/.terrarium-remote/server.json`).pid); } catch { /* 바꾸는 중 */ } }, 5);
  const all = await Promise.all([7, 8, 9].map((n) => s.start(['run-operator', '--issues', String(n)])));
  clearInterval(watch);
  for (const r of all) {
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.doesNotMatch(r.stdout + r.stderr, /알 수 없습니다|서버/);
  }
  assert.equal(pids.size, 2, '처음 것과 갈아 끼운 것, 둘만 떴다');
});

test('멈춘 서버를 끝낼 수 없으면 서버 없이 하달하고 그 까닭을 적는다', async () => {
  const s = setup();
  const { pid } = s.on();
  suspend(pid);
  const record = `${s.home}/.terrarium-remote/server.json`;
  const kept = readFileSync(record, 'utf8');
  writeFileSync(record, JSON.stringify({ ...JSON.parse(kept), pid: process.pid })); // 다른 프로그램의 번호: 끝내면 안 된다
  const r = await s.start(['run-operator', '--issues', '7']);
  writeFileSync(record, kept);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stderr, /오퍼레이터 서버를 쓰지 못해 서버 없이 하달합니다: 멈춘 서버를 끝내지 못했습니다/);
});

test('다른 버전의 서버가 뜨면 옛 서버는 일이 없을 때 물러난다', async () => {
  const s = setup();
  const { pid } = s.on();
  const agent = agentOf(s);
  const other = `${agent.slice(0, agent.lastIndexOf('/'))}/agent-000000000000.exe`;
  copyFileSync(agent, other);
  spawnSync(other, ['remote-agent', 'server'], { input: '', cwd: s.home, env: s.env });
  await until('옛 서버가 물러남', () => !alive(pid));
  assert.ok(serverPid(s.home));
});
