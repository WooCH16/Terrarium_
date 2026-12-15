// 하달 준비의 gh 호출 수(문제 기록 38): gh 한 번이 약 400ms라서 호출 수가 곧 하달 준비 시간이다.
// 같은 일을 더 적은 호출로 하되 결과(상태·보고서 수·URL·의존·팀)는 그대로여야 한다.
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { makeGhDeps } from '../operator/run-operator.mjs';
import { STATES } from '../operator/report.mjs';

const ALL_LABELS = [...STATES, '취소', '결정필요'];
const REPORT = '## 결과 보고서';

// 이슈 하나를 흉내 내는 gh 스텁: 호출을 기록하고, label list는 given 목록을 돌려준다.
function stub({ labels = [], body = '## 담당 팀\n- 담당 팀: dev\n\n## 의존하는 이슈\n#3, #4\n', comments = [], existing = null, listFails = false } = {}) {
  const seen = [];
  const state = { labels: [...labels], comments };
  const exec = (bin, args) => {
    seen.push(args);
    if (args[0] === 'label' && args[1] === 'list') {
      if (listFails) throw new Error('gh: list 실패');
      return JSON.stringify(existing ?? []);
    }
    if (args[0] === 'issue' && args[1] === 'view') {
      return JSON.stringify({ url: 'https://x/issues/7', body, labels: state.labels.map((name) => ({ name })), comments: state.comments });
    }
    if (args[0] === 'api') return JSON.stringify(state.rest ?? []);
    if (args[0] === 'issue' && args[1] === 'edit') {
      const add = args[args.indexOf('--add-label') + 1];
      state.labels = state.labels.filter((n) => !args.some((a, i) => args[i - 1] === '--remove-label' && a === n));
      state.labels.push(add);
      return '';
    }
    return '';
  };
  return { exec, seen, state };
}

// ---------- 라벨 ----------
test('ensureLabels: 이미 같은 라벨이 다 있으면 gh를 한 번(label list)만 부르고 만들지 않는다', async () => {
  // 처음(없음)에 만들어지는 라벨의 색·설명을 모아 "이미 있는 목록"을 만든다. 색·설명 값을 시험에 베끼지 않는다.
  const first = stub();
  await makeGhDeps('o/r', first.exec).ensureLabels();
  const created = first.seen.filter((a) => a[1] === 'create');
  assert.equal(created.length, ALL_LABELS.length, '없으면 모두 만든다');
  const existing = created.map((a) => ({ name: a[2], color: a[a.indexOf('--color') + 1].toLowerCase(), description: a[a.indexOf('--description') + 1] }));
  const second = stub({ existing });
  await makeGhDeps('o/r', second.exec).ensureLabels();
  assert.equal(second.seen.length, 1);
  assert.deepEqual(second.seen[0].slice(0, 3), ['label', 'list', '--repo']);
  assert.ok(second.seen[0].includes('--json'));
});

test('ensureLabels: 없는 라벨과 색·설명이 다른 라벨만 --force로 만든다', async () => {
  const first = stub();
  await makeGhDeps('o/r', first.exec).ensureLabels();
  const all = first.seen.filter((a) => a[1] === 'create').map((a) => ({ name: a[2], color: a[a.indexOf('--color') + 1].toLowerCase(), description: a[a.indexOf('--description') + 1] }));
  const existing = all.filter((l) => l.name !== '막힘' && l.name !== '취소').map((l) => (l.name === '진행중' ? { ...l, color: 'ffffff' } : l.name === '보류' ? { ...l, description: '바뀐 설명' } : l));
  const s = stub({ existing: [...existing, { name: 'bug', color: 'ee0701', description: '' }] });
  await makeGhDeps('o/r', s.exec).ensureLabels();
  const created = s.seen.filter((a) => a[1] === 'create').map((a) => a[2]).sort();
  assert.deepEqual(created, ['막힘', '보류', '진행중', '취소']);
  for (const a of s.seen.filter((x) => x[1] === 'create')) assert.ok(a.includes('--force'));
  assert.equal(s.seen.length, 5, 'list 1번 + 만들기 4번');
});

test('ensureLabels: 목록을 읽을 수 없으면(오류·배열이 아님) 예전처럼 모두 만든다', async () => {
  const failing = stub({ listFails: true });
  await makeGhDeps('o/r', failing.exec).ensureLabels();
  assert.equal(failing.seen.filter((a) => a[1] === 'create').length, ALL_LABELS.length);
  const odd = stub();
  const exec = (bin, args) => (args[0] === 'label' && args[1] === 'list' ? '{"a":1}' : odd.exec(bin, args));
  await makeGhDeps('o/r', exec).ensureLabels();
  assert.equal(odd.seen.filter((a) => a[1] === 'create').length, ALL_LABELS.length);
});

// ---------- 이슈 읽기 ----------
test('같은 이슈의 상태·보고서 수·판정 수·의존·팀을 gh issue view 한 번으로 읽는다', async () => {
  const s = stub({
    labels: ['리뷰대기'],
    comments: [{ body: `${REPORT}\n1`, url: 'u1' }, { body: '## 리뷰어 판정\n통과', url: 'u2' }, { body: `${REPORT}\n2`, url: 'u3' }],
  });
  const gh = makeGhDeps('o/r', s.exec);
  assert.equal(await gh.fetchTeam(7), 'dev');
  assert.deepEqual(await gh.fetchDependsOn(7), [3, 4]);
  assert.deepEqual(await gh.fetchIssue(7), { state: '리뷰대기', url: 'u3' });
  assert.equal(await gh.countReports(7), 2);
  assert.equal(typeof (await gh.countReviewed(7)), 'number');
  assert.equal(s.seen.length, 1, `gh를 ${s.seen.length}번 불렀다: ${JSON.stringify(s.seen)}`);
});

test('다른 이슈는 따로 읽는다', async () => {
  const s = stub();
  const gh = makeGhDeps('o/r', s.exec);
  await gh.fetchTeam(7);
  await gh.fetchTeam(8);
  await gh.fetchTeam(7);
  assert.equal(s.seen.length, 2);
});

test('refresh()를 부르면 다음 읽기가 새로 읽는다(세션이 끝난 뒤 라벨·댓글이 바뀐다)', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  assert.equal((await gh.fetchIssue(7)).state, '진행중');
  s.state.labels = ['리뷰대기'];
  assert.equal((await gh.fetchIssue(7)).state, '진행중', '새로 읽기 전에는 읽어 둔 값');
  gh.refresh();
  assert.equal((await gh.fetchIssue(7)).state, '리뷰대기');
  assert.equal(s.seen.length, 2);
});

test('setState: 라벨은 그 순간 새로 읽고(읽어 둔 값으로 빼지 않는다), 끝나면 그 이슈의 읽어 둔 값을 버린다', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  assert.equal((await gh.fetchIssue(7)).state, '진행중');
  s.state.labels = ['막힘']; // 읽어 둔 뒤 다른 곳에서 바뀜
  await gh.setState(7, '보류');
  const edit = s.seen.find((a) => a[0] === 'issue' && a[1] === 'edit');
  assert.deepEqual(edit.slice(edit.indexOf('--remove-label')), ['--remove-label', '막힘'], '읽어 둔 값(진행중)이 아니라 지금 값(막힘)을 뺀다');
  assert.equal((await gh.fetchIssue(7)).state, '보류', 'setState 뒤에는 새로 읽는다');
});

test('comment: 그 이슈의 읽어 둔 값을 버린다', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  await gh.countReports(7);
  await gh.comment(7, '본문');
  await gh.countReports(7);
  assert.equal(s.seen.filter((a) => a[0] === 'issue' && a[1] === 'view').length, 2);
});

test('fetchIssueData도 같은 읽기를 쓴다: 이슈 하나의 모든 읽기가 gh issue view 한 번 + 댓글 REST 한 번', async () => {
  const s = stub({ labels: ['리뷰대기'] });
  s.state.rest = [{ id: 2, user: { login: 'b' }, body: 'later', html_url: 'u2', created_at: '2026-01-02T00:00:00Z', updated_at: '2026-01-02T00:00:00Z' }, { id: 1, user: { login: 'a' }, body: 'first', html_url: 'u1', created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z' }];
  const gh = makeGhDeps('o/r', s.exec);
  await gh.fetchTeam(7);
  const data = await gh.fetchIssueData(7);
  await gh.fetchIssue(7);
  assert.equal(s.seen.length, 2, JSON.stringify(s.seen));
  assert.equal(data.number, 7);
  assert.deepEqual(data.comments.map((c) => c.body), ['first', 'later'], '댓글은 REST로 읽고 시간순');
  assert.deepEqual(data.labels.map((l) => l.name), ['리뷰대기']);
  assert.equal(typeof data.body, 'string');
  const fields = s.seen.find((a) => a[0] === 'issue' && a[1] === 'view')[6];
  for (const f of ['number', 'title', 'state', 'labels', 'body', 'url']) assert.ok(fields.split(',').includes(f), `${f}를 읽어야 한다`);
});
// 하달 한 번 전체(run-operator main, 가짜 gh)의 호출 수 예산. 늘어나면 하달마다 약 0.4초씩 느려진다.
test('run-operator 하달 전체: 라벨이 이미 있을 때 이슈 둘의 gh 호출이 7번 이하, 이슈 하나는 5번 이하', () => {
  const census = fileURLToPath(new URL('../../scripts/bench/gh-census.mjs', import.meta.url));
  const steady = (issues) => {
    const r = spawnSync(process.execPath, [census, '--issues', issues, '--json'], { encoding: 'utf8', timeout: 120000 });
    assert.equal(r.status, 0, r.stderr);
    const rounds = r.stdout.trim().split('\n').map((l) => JSON.parse(l));
    assert.equal(rounds.length, 2);
    assert.ok(rounds[0].ghByKind['label create'] >= 12, '처음에는 라벨을 만든다');
    assert.equal(rounds[1].ghByKind['label create'] ?? 0, 0, '평소에는 라벨을 만들지 않는다');
    return rounds[1].ghCalls;
  };
  assert.ok(steady('7,8') <= 7);
  assert.ok(steady('7') <= 5);
});