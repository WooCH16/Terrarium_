// 하달 준비의 gh 호출 수(문제 기록 38): gh 한 번이 약 400ms라서 호출 수가 곧 하달 준비 시간이다.
// 같은 일을 더 적은 호출로 하되 결과(상태·보고서 수·URL·의존·팀)는 그대로여야 한다.
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { makeGhDeps, defaultExec, main } from '../../scripts/parity/oracle/operator/run-operator.mjs';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { STATES } from '../../scripts/parity/oracle/operator/report.mjs';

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
    if (args[0] === 'api' && args[1] === 'graphql') {
      if (state.graphqlFails) throw new Error('gh: graphql 실패');
      const q = args.find((a) => a.startsWith('query='));
      const data = {};
      for (const m of q.matchAll(/i(\d+):issue/g)) {
        const n = Number(m[1]);
        data[`i${n}`] = state.missing?.includes(n) ? null : {
          number: n, title: 't', state: 'OPEN', body, url: 'https://x/issues/7',
          labels: { pageInfo: { hasNextPage: false }, nodes: state.labels.map((name) => ({ name })) },
          comments: { pageInfo: { hasNextPage: state.moreComments?.includes(n) ?? false }, nodes: state.comments.map((c, i) => ({ databaseId: i + 1, author: state.ghostComment === i ? null : state.botComment === i ? { login: 'triage', __typename: 'Bot' } : { login: 'u', __typename: 'User' }, body: c.body, url: c.url, createdAt: `2026-01-0${i + 1}T00:00:00Z`, updatedAt: `2026-01-0${i + 1}T00:00:00Z` })) },
        };
      }
      if (state.repoLabels) data.labels = { pageInfo: { hasNextPage: state.moreLabels ?? false }, nodes: state.repoLabels };
      return JSON.stringify({ data: { repository: data } });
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
test('run-operator 하달 전체: 라벨이 이미 있을 때 이슈 둘도, 이슈 하나도 gh 호출이 2번 이하', () => {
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
  assert.ok(steady('7,8') <= 2);
  assert.ok(steady('7') <= 2);
});
// ---------- 이슈 여러 개를 GraphQL 한 번으로 미리 읽기 ----------
const reads = async (gh, n) => ({
  team: await gh.fetchTeam(n), dep: await gh.fetchDependsOn(n), issue: await gh.fetchIssue(n),
  reports: await gh.countReports(n), reviewed: await gh.countReviewed(n),
});

test('prefetch: 이슈 둘을 gh api graphql 한 번으로 읽고, 이후 모든 읽기(fetchIssueData 포함)는 gh를 더 부르지 않는다', async () => {
  const s = stub({ labels: ['리뷰대기'], comments: [{ body: `${REPORT}\n1`, url: 'u1' }, { body: '## 리뷰어 판정\n통과', url: 'u2' }] });
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7, 8]);
  for (const n of [7, 8]) { await reads(gh, n); await gh.fetchIssueData(n); }
  assert.equal(s.seen.length, 1, JSON.stringify(s.seen.map((a) => a.slice(0, 2))));
  assert.deepEqual(s.seen[0].slice(0, 3), ['api', 'graphql', '-f']);
  assert.ok(s.seen[0].includes('owner=o') && s.seen[0].includes('name=r'), '저장소 이름은 쿼리에 붙이지 않고 변수로 넘긴다');
});

test('prefetch: 읽은 값이 이슈를 하나씩 읽을 때와 같다(상태·보고서 수·URL·의존·팀·fetchIssueData)', async () => {
  const comments = [{ body: `${REPORT}\n1`, url: 'u1' }, { body: '## 리뷰어 판정\n통과', url: 'u2' }, { body: `${REPORT}\n2`, url: 'u3' }];
  const fast = stub({ labels: ['리뷰대기'], comments });
  const ghFast = makeGhDeps('o/r', fast.exec);
  await ghFast.prefetch([7]);
  // 하나씩 읽는 쪽: 같은 이슈를 view/REST 모양으로 돌려주는 스텁
  const slowStub = stub({ labels: ['리뷰대기'], comments });
  slowStub.state.rest = comments.map((c, i) => ({ id: i + 1, user: { login: 'u' }, body: c.body, html_url: c.url, created_at: `2026-01-0${i + 1}T00:00:00Z`, updated_at: `2026-01-0${i + 1}T00:00:00Z` }));
  const slowExec = (bin, args) => {
    if (args[0] === 'issue' && args[1] === 'view') return JSON.stringify({ number: 7, title: 't', state: 'OPEN', url: 'https://x/issues/7', body: slowStub.state.body ?? '## 담당 팀\n- 담당 팀: dev\n\n## 의존하는 이슈\n#3, #4\n', labels: [{ name: '리뷰대기' }], comments });
    return slowStub.exec(bin, args);
  };
  const ghSlow = makeGhDeps('o/r', slowExec);
  assert.deepEqual(await reads(ghFast, 7), await reads(ghSlow, 7));
  assert.deepEqual(await ghFast.fetchIssueData(7), await ghSlow.fetchIssueData(7));
});

test('prefetch: graphql가 실패하거나 못 읽은 이슈는 예전처럼 하나씩 읽는다(조용히 실패하지 않고 결과는 같다)', async () => {
  const failing = stub({ labels: ['진행중'] });
  failing.state.graphqlFails = true;
  const gh = makeGhDeps('o/r', failing.exec);
  await gh.prefetch([7]);
  assert.equal((await gh.fetchIssue(7)).state, '진행중');
  assert.ok(failing.seen.some((a) => a[0] === 'issue' && a[1] === 'view'));
  const partial = stub({ labels: ['진행중'] });
  partial.state.missing = [8];
  const g2 = makeGhDeps('o/r', partial.exec);
  await g2.prefetch([7, 8]);
  await g2.fetchIssue(7);
  const before = partial.seen.length;
  await g2.fetchIssue(8);
  assert.ok(partial.seen.length > before, '못 읽은 8은 하나씩 읽는다');
});

test('prefetch: 댓글이 100개를 넘는(다음 쪽이 있는) 이슈는 미리 읽은 값을 쓰지 않고 REST 전체 읽기로 간다', async () => {
  const s = stub({ labels: ['진행중'] });
  s.state.moreComments = [7];
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  await gh.fetchIssueData(7);
  assert.ok(s.seen.some((a) => a[0] === 'api' && String(a[1]).includes('/comments')), 'REST --paginate로 전체 댓글을 읽는다');
});

test('prefetch: refresh() 뒤에는 미리 읽은 값이 없고, 다시 prefetch하면 한 번으로 새로 읽는다', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  s.state.labels = ['리뷰대기'];
  assert.equal((await gh.fetchIssue(7)).state, '진행중');
  gh.refresh();
  await gh.prefetch([7]);
  assert.equal((await gh.fetchIssue(7)).state, '리뷰대기');
  assert.equal(s.seen.length, 2);
});

test('prefetch: 이미 읽어 둔 이슈는 다시 읽지 않고, 읽을 이슈가 없으면 gh를 부르지 않는다', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  await gh.prefetch([7]);
  await gh.prefetch([]);
  assert.equal(s.seen.length, 1);
});
test('prefetch: 삭제된 사용자의 댓글(GraphQL author가 null)은 REST처럼 작성자를 ghost로 읽는다(실제 저장소에서 확인된 차이)', async () => {
  const s = stub({ labels: ['진행중'], comments: [{ body: 'a', url: 'u1' }, { body: 'b', url: 'u2' }] });
  s.state.ghostComment = 1;
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  const data = await gh.fetchIssueData(7);
  assert.deepEqual(data.comments.map((c) => c.author.login), ['u', 'ghost']);
});

test('prefetch: GraphQL 쿼리가 라벨의 id·name·description·color를 읽는다(issue view의 라벨 모양과 같게)', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  const query = s.seen[0].find((a) => a.startsWith('query='));
  assert.match(query, /labels\(first:100\)\{pageInfo\{hasNextPage\} nodes\{id name description color\}\}/);
});
// ---------- 라벨 목록도 같은 GraphQL로 ----------
// 처음 만들어지는 라벨의 색·설명(gh label list 모양)을 모은다.
async function knownLabels() {
  const first = stub();
  await makeGhDeps('o/r', first.exec).ensureLabels();
  return first.seen.filter((a) => a[1] === 'create').map((a) => ({ name: a[2], color: a[a.indexOf('--color') + 1].toLowerCase(), description: a[a.indexOf('--description') + 1] }));
}

test('prefetch가 라벨 목록도 같이 읽으면 ensureLabels는 gh를 더 부르지 않는다(이슈와 라벨이 gh 한 번)', async () => {
  const s = stub({ labels: ['리뷰대기'] });
  s.state.repoLabels = await knownLabels();
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  await gh.ensureLabels();
  assert.equal(s.seen.length, 1, JSON.stringify(s.seen.map((a) => a.slice(0, 2))));
  assert.match(s.seen[0].find((a) => a.startsWith('query=')), /labels\(first:100\)\{pageInfo\{hasNextPage\} nodes\{name color description\}\}/);
});

test('prefetch로 읽은 라벨 목록에서 없거나 다른 라벨만 만든다(label list는 부르지 않는다)', async () => {
  const s = stub({ labels: ['리뷰대기'] });
  const all = await knownLabels();
  s.state.repoLabels = all.filter((l) => l.name !== '막힘').map((l) => (l.name === '진행중' ? { ...l, color: 'ffffff' } : l));
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  await gh.ensureLabels();
  assert.deepEqual(s.seen.filter((a) => a[1] === 'create').map((a) => a[2]).sort(), ['막힘', '진행중']);
  assert.ok(!s.seen.some((a) => a[0] === 'label' && a[1] === 'list'));
});

test('라벨이 100개를 넘거나(다음 쪽 있음) 목록이 없으면 ensureLabels는 예전처럼 gh label list로 읽는다', async () => {
  const more = stub({ labels: ['리뷰대기'] });
  more.state.repoLabels = [];
  more.state.moreLabels = true;
  const g1 = makeGhDeps('o/r', more.exec);
  await g1.prefetch([7]);
  await g1.ensureLabels();
  assert.ok(more.seen.some((a) => a[0] === 'label' && a[1] === 'list'));
  const none = stub({ labels: ['리뷰대기'] });
  const g2 = makeGhDeps('o/r', none.exec);
  await g2.prefetch([7]);
  await g2.ensureLabels();
  assert.ok(none.seen.some((a) => a[0] === 'label' && a[1] === 'list'));
});

test('미리 읽은 라벨 목록은 한 번만 쓴다(ensureLabels를 다시 부르면 새로 읽는다)', async () => {
  const s = stub({ labels: ['리뷰대기'] });
  s.state.repoLabels = await knownLabels();
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  await gh.ensureLabels();
  await gh.ensureLabels();
  assert.equal(s.seen.filter((a) => a[0] === 'label' && a[1] === 'list').length, 1);
});
// ---------- 검토에서 찾은 틈(2026-12-16) ----------
test('prefetch: 봇 댓글의 작성자는 REST처럼 "이름[bot]"으로 읽는다(오퍼레이터 지침의 작성자 표시가 사람과 섞이지 않게)', async () => {
  const s = stub({ labels: ['진행중'], comments: [{ body: 'a', url: 'u1' }, { body: 'b', url: 'u2' }] });
  s.state.botComment = 1;
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  assert.deepEqual((await gh.fetchIssueData(7)).comments.map((c) => c.author.login), ['u', 'triage[bot]']);
  assert.match(s.seen[0].find((a) => a.startsWith('query=')), /author\{login __typename\}/);
});

test('prefetch: 저장소 이름은 -f(문자 그대로)로 넘긴다. -F는 "@"로 시작하면 파일을 읽고 숫자 이름을 정수로 바꾼다', async () => {
  const s = stub({ labels: ['진행중'] });
  await makeGhDeps('o/123', s.exec).prefetch([7]);
  const args = s.seen[0];
  assert.ok(!args.includes('-F'), JSON.stringify(args.filter((a) => a !== args.find((x) => x.startsWith('query=')))));
  assert.equal(args[args.indexOf('owner=o') - 1], '-f');
  assert.equal(args[args.indexOf('name=123') - 1], '-f');
});

test('prefetch: 저장소 모양이 owner/name이 아니면 graphql을 부르지 않는다', async () => {
  for (const repo of ['@secret/x', 'o/r/extra', 'o', 'o/r x']) {
    const s = stub();
    await makeGhDeps(repo, s.exec).prefetch([7]);
    assert.equal(s.seen.length, 0, repo);
  }
});

test('prefetch: 실제 gh처럼 일부가 오류면 종료 코드가 실패여도 읽힌 이슈는 쓰고, 못 읽은 이슈만 하나씩 읽는다', async () => {
  const s = stub({ labels: ['진행중'] });
  s.state.missing = [8];
  const exitsOne = (bin, args) => {
    const out = s.exec(bin, args);
    if (args[1] === 'graphql') throw Object.assign(new Error('gh: Could not resolve to an Issue'), { stdout: out });
    return out;
  };
  const gh = makeGhDeps('o/r', exitsOne);
  await gh.prefetch([7, 8]);
  await gh.fetchIssue(7);
  assert.equal(s.seen.length, 1, '7은 다시 읽지 않는다');
  await gh.fetchIssue(8);
  assert.equal(s.seen.length, 2);
});

test('defaultExec: 1MB를 넘는 gh 출력도 받는다(이슈를 한 번에 읽으면 응답이 커진다)', () => {
  const dir = mkdtempSync(join(tmpdir(), 'gh-big-'));
  try {
    const big = join(dir, 'gh.mjs');
    writeFileSync(big, "process.stdout.write('x'.repeat(1500000));");
    assert.equal(defaultExec({ HARNESS_GH_BIN: big })('gh', ['api']).length, 1500000);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('run-operator 하달 전체: 상태 라벨이 없는 처음 하달의 gh 호출 예산(이슈 둘 6번, 하나 4번)', () => {
  const census = fileURLToPath(new URL('../../scripts/bench/gh-census.mjs', import.meta.url));
  const calls = (issues) => {
    const r = spawnSync(process.execPath, [census, '--issues', issues, '--new-issues', '--json'], { encoding: 'utf8', timeout: 120000 });
    assert.equal(r.status, 0, r.stderr);
    const steady = r.stdout.trim().split('\n').map((l) => JSON.parse(l))[1];
    assert.ok((steady.ghByKind['issue edit'] ?? 0) >= 1, '처음 하달은 진행중을 붙인다');
    return steady.ghCalls;
  };
  assert.ok(calls('7,8') <= 6);
  assert.ok(calls('7') <= 4);
});
// ---------- 선읽기 실패 이유를 남긴다 ----------
// graphql 호출만 주어진 방식으로 실패시키는 exec.
const failGraphql = (s, error) => (bin, args) => {
  const out = s.exec(bin, args);
  if (args[1] === 'graphql') throw Object.assign(new Error(`Command failed: gh ${args.join(' ')}`), typeof error === 'function' ? error(out) : error);
  return out;
};

test('prefetchFailures: 성공하면 빈 목록이다', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', s.exec);
  await gh.prefetch([7]);
  assert.deepEqual(gh.prefetchFailures(), []);
});

test('prefetchFailures: gh가 실패하면 stderr 첫 줄과 못 읽은 이슈 번호를 남긴다(명령 전문은 남기지 않는다)', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', failGraphql(s, { stderr: 'gh: HTTP 502: Bad Gateway\n두 번째 줄', stdout: '' }));
  await gh.prefetch([7, 8]);
  assert.deepEqual(gh.prefetchFailures(), [{ when: 'prep', reason: 'gh 실패: gh: HTTP 502: Bad Gateway', issues: [7, 8] }]);
});

test('prefetchFailures: stderr가 없으면 오류 코드를 남긴다(출력 상한 초과 ENOBUFS 등)', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', failGraphql(s, { code: 'ENOBUFS', stderr: '', stdout: 'x'.repeat(10) }));
  await gh.prefetch([7]);
  const [f] = gh.prefetchFailures();
  assert.equal(f.reason, 'gh 실패: ENOBUFS');
  assert.ok(!f.reason.includes('query='));
});

test('prefetchFailures: 일부만 못 읽으면 그 이슈만, 다음 쪽이 있으면 100개 초과로 남긴다', async () => {
  const s = stub({ labels: ['진행중'] });
  s.state.missing = [8];
  s.state.moreComments = [9];
  const gh = makeGhDeps('o/r', failGraphql(s, (out) => ({ stderr: 'gh: Could not resolve to an Issue', stdout: out })));
  await gh.prefetch([7, 8, 9]);
  assert.deepEqual(gh.prefetchFailures(), [
    { when: 'prep', reason: 'gh 실패: gh: Could not resolve to an Issue', issues: [8] },
    { when: 'prep', reason: '라벨·댓글이 100개를 넘음', issues: [9] },
  ]);
});

test('prefetchFailures: 세션 뒤(refresh 뒤)의 실패는 after-session으로 더해지고 앞의 것이 남는다', async () => {
  const s = stub({ labels: ['진행중'] });
  const gh = makeGhDeps('o/r', failGraphql(s, { stderr: 'gh: timeout', stdout: '' }));
  await gh.prefetch([7]);
  gh.refresh();
  await gh.prefetch([7]);
  assert.deepEqual(gh.prefetchFailures().map((f) => f.when), ['prep', 'after-session']);
});

test('prefetchFailures: 토큰 모양은 가리고 긴 이유는 300자에서 자른다. owner/name이 아닌 저장소 값은 옮기지 않는다', async () => {
  const s = stub();
  const gh = makeGhDeps('o/r', failGraphql(s, { stderr: `gh: bad ghp_${'a'.repeat(36)} ${'z'.repeat(400)}`, stdout: '' }));
  await gh.prefetch([7]);
  const [f] = gh.prefetchFailures();
  assert.ok(!f.reason.includes('ghp_aaaa'), f.reason);
  assert.ok(f.reason.length <= 320);
  const bad = makeGhDeps('@secret/x', stub().exec);
  await bad.prefetch([7]);
  assert.deepEqual(bad.prefetchFailures(), [{ when: 'prep', reason: 'designatedRepo가 owner/name 모양이 아님', issues: [7] }]);
});

// run-operator main: 하달 기록(dispatch.json)에 남는다.
async function handoffWith(exec) {
  const run = mkdtempSync(join(tmpdir(), 'gh-rec-')).replace(/\\/g, '/');
  try {
    const memo = `${run}/memo`;
    mkdirSync(memo, { recursive: true });
    const git = (...a) => spawnSync('git', ['-C', memo, ...a]);
    git('init', '-q', '-b', 'main'); git('config', 'user.name', 't'); git('config', 'user.email', 't@t');
    writeFileSync(`${memo}/a.txt`, 'a'); git('add', '-A'); git('commit', '-q', '-m', 'init');
    const harnessDir = fileURLToPath(new URL('..', import.meta.url)).replace(/\\/g, '/').replace(/\/$/, '');
    writeFileSync(`${run}/harness.json`, JSON.stringify({ designatedRepo: 'o/r', issuesClone: `${run}/issues`, targetProject: memo, worktrees: `${run}/worktrees`, harnessDir, runDir: run }));
    const lines = [];
    const code = await main(['--issues', '7'], { HARNESS_RUN_DIR: run }, { ...makeGhDeps('o/r', exec), write: (l) => lines.push(l), launchSession: async () => ({ code: 0, timedOut: false }), removeHandoffWorktrees: () => {}, cleanupHandoff: () => {} });
    return { code, lines, record: JSON.parse(readFileSync(`${run}/handoffs/h1/dispatch.json`, 'utf8')) };
  } finally { rmSync(run, { recursive: true, force: true }); }
}

test('run-operator: 선읽기가 실패하면 하달 기록에 prefetchFailed가 남고 결과와 보고 줄은 그대로다', async () => {
  const one = () => stub({ labels: ['리뷰대기'], body: '## 담당 팀\n- 담당 팀: dev\n' });
  const ok = await handoffWith(one().exec);
  assert.equal(ok.code, 0, ok.lines.join(' / '));
  assert.equal('prefetchFailed' in ok.record, false, '성공하면 필드를 넣지 않는다');
  const bad = await handoffWith(failGraphql(one(), { stderr: 'gh: HTTP 502', stdout: '' }));
  assert.equal(bad.code, ok.code);
  assert.deepEqual(bad.lines, ok.lines);
  assert.deepEqual(bad.record.prefetchFailed, [
    { when: 'prep', reason: 'gh 실패: gh: HTTP 502', issues: [7] },
    { when: 'after-session', reason: 'gh 실패: gh: HTTP 502', issues: [7] },
  ]);
  assert.equal(bad.record.sessionOk, true);
});