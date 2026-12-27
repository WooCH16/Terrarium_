// 머지 큐(결정 8-49): 중간 브랜치로 가는 열린 PR을 줄 세워 한 번에 하나씩 병합한다. 이 저장소 개발용이며 앱에는 넣지 않는다.
// GitHub의 머지 큐 기능은 조직 소유 저장소에서만 제공되므로(개인 계정·일부 비공개 저장소는 안 된다) 스크립트로 만든다.
//   node .claude/skills/ci-batch-flow/merge-queue.mjs [--base WooCH16/beta] [--repo <소유자/이름>] [--prs 3,5,8] [--require check,harness-unit] [--wait-seconds 900] [--max-open 5] [--delete-prefix bundle/]
// 직접 돌리면 기본값은 중간 브랜치 WooCH16/beta, 병합한 bundle/* 원격 브랜치 지우기다.
// --prs를 주면 그 순서대로, 안 주면 열린 PR(초안 제외)을 번호 순으로 줄 세운다. 병합 순서는 의존 순서로 사람이 정한다.
// PR마다: 상태 확인 → 중간 브랜치보다 뒤처졌으면 최신에 맞춤(gh pr update-branch) → 필수 검사를 기다림 → 그 커밋만 병합 커밋으로 병합 →
// --delete-prefix로 시작하는 원격 브랜치만 지움.
// 실패(검사 실패·충돌·시간 초과·병합 실패)한 PR은 줄에서 빼고 다음으로 간다. 다음 PR은 새 최신에 다시 맞춘다.
// main·master로는 병합하지 않는다(사용자가 시킬 때 따로 한다). 로컬 작업 폴더·브랜치는 건드리지 않는다. gh는 --repo를 주면 그 저장소를, 안 주면 현재 폴더의 저장소를 쓴다.
// 종료 코드: 0 줄을 다 병합함, 1 뺀 PR이 있거나 시작하지 못함, 2 인자 오류.
import { spawnSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

const defaults = {
  run: (cmd, args) => spawnSync(cmd, args, { encoding: 'utf8', windowsHide: true }),
  sleep: (ms) => new Promise((done) => setTimeout(done, ms)),
  now: () => Date.now(),
  log: (line) => console.log(line),
};

const REPO = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
const BRANCH = /^[A-Za-z0-9._\/-]+$/;

export async function mergeQueue({ base, repo, prs, required = ['check', 'harness-unit'], waitSeconds = 900, maxOpen = 5, deletePrefix = '' } = {}, deps = defaults) {
  const { run, sleep, now, log } = deps;
  const merged = [];
  const dropped = [];
  const result = () => ({ ok: dropped.length === 0, merged, dropped });
  const stop = (reason) => { dropped.push({ number: null, reason }); return result(); };
  if (!base || !BRANCH.test(base) || base.startsWith('-')) return stop('--base(중간 브랜치)가 필요합니다');
  if (/(^|\/)(main|master)$/.test(base)) return stop(`${base} 병합은 이 스크립트가 하지 않습니다`);
  if (repo !== undefined && !REPO.test(repo)) return stop('--repo는 소유자/이름 모양이어야 합니다');
  if (deletePrefix && (!/^[A-Za-z0-9._-]+\/$/.test(deletePrefix) || deletePrefix.includes('..'))) return stop('--delete-prefix는 `이름/` 모양이어야 합니다');

  if (!(waitSeconds >= 0)) return stop('--wait-seconds는 0 이상의 숫자(초)여야 합니다');

  const target = repo ? ['--repo', repo] : [];
  const gh = (...args) => run('gh', [...args, ...target]);
  const view = (n) => {
    const r = gh('pr', 'view', String(n), '--json', 'state,baseRefName,headRefName,headRefOid,isDraft,isCrossRepository,mergeable,mergeStateStatus');
    if (r.status !== 0) return null;
    try { return JSON.parse(r.stdout); } catch { return null; }
  };
  const drop = (number, reason) => { dropped.push({ number, reason }); log(`PR #${number} 줄에서 뺌: ${reason}`); };
  const deleteBranch = (name) => {
    if (!deletePrefix || !name.startsWith(deletePrefix) || !BRANCH.test(name) || name.includes('..')) return;
    if (repo) run('gh', ['api', '-X', 'DELETE', `repos/${repo}/git/refs/heads/${name}`, '--silent']);
    else run('git', ['push', 'origin', '--delete', name]); // 이미 지워졌어도 괜찮다
  };

  let queue = prs;
  if (!queue || queue.length === 0) {
    const r = gh('pr', 'list', '--base', base, '--state', 'open', '--json', 'number,isDraft', '--limit', '50');
    if (r.status !== 0) return stop(`열린 PR 목록을 읽지 못했습니다: ${(r.stderr || r.stdout || '').trim().slice(-200)}`);
    queue = JSON.parse(r.stdout || '[]').filter((p) => !p.isDraft).map((p) => p.number).sort((a, b) => a - b);
  }
  if (queue.length > maxOpen) log(`열린 PR이 ${queue.length}개입니다(한도 ${maxOpen}). 병합할 때마다 나머지가 다시 검사받으니 관련 있는 것끼리 묶어서 올리세요.`);
  log(`줄: ${queue.map((n) => `#${n}`).join(' → ') || '비어 있음'}`);

  // 중간 브랜치보다 뒤처진 커밋 수. GitHub의 mergeStateStatus는 보호 규칙이 없는 브랜치에서 BEHIND를 알려 주지 않을 수 있어 직접 비교한다.
  const behindBy = (sha) => {
    const r = run('gh', ['api', `repos/${repo ?? '{owner}/{repo}'}/compare/${base}...${sha}`, '--jq', '.behind_by']);
    const text = String(r.stdout ?? '').trim();
    return r.status === 0 && /^\d+$/.test(text) ? Number(text) : null;
  };

  const handle = async (number) => {
    let pr = view(number);
    if (!pr) { drop(number, 'PR을 읽지 못했다'); return; }
    if (pr.state !== 'OPEN') { drop(number, `열린 PR이 아니다(${pr.state})`); return; }
    if (pr.isDraft) { drop(number, '초안이다'); return; }
    if (pr.baseRefName !== base) { drop(number, `대상이 ${base}가 아니다(${pr.baseRefName})`); return; }
    if (pr.isCrossRepository) { drop(number, '다른 저장소(포크)에서 온 PR이다. 직접 확인하고 병합한다'); return; }
    for (let i = 0; pr.mergeable === 'UNKNOWN' && i < 5; i++) { await sleep(5000); pr = view(number) ?? pr; } // 병합 가능 여부는 늦게 계산된다
    if (pr.mergeable === 'CONFLICTING') { drop(number, `${base}와 충돌한다`); return; }

    const behind = behindBy(pr.headRefOid);
    if (behind === null) { drop(number, `${base}보다 뒤처졌는지 확인하지 못했다`); return; }
    if (behind > 0 || pr.mergeStateStatus === 'BEHIND') {
      const before = pr.headRefOid;
      const u = gh('pr', 'update-branch', String(number));
      if (u.status !== 0) { drop(number, `${base} 최신에 맞추지 못했다(충돌 가능): ${(u.stderr || u.stdout || '').trim().slice(-200)}`); return; }
      for (let i = 0; i < 6 && pr.headRefOid === before; i++) { await sleep(10000); pr = view(number) ?? pr; }
      if (pr.headRefOid === before) { drop(number, '맞춘 뒤에도 PR 커밋이 바뀌지 않았다'); return; }
    }
    const sha = pr.headRefOid;
    log(`PR #${number} 검사를 기다립니다`);

    const until = now() + waitSeconds * 1000;
    let verdict = null;
    let last = null; // 필수 검사 이름을 모를 때(required가 빔): 검사 목록이 두 번 같아야 늦게 등록된 검사를 놓치지 않는다
    for (;;) {
      await sleep(10000); // push·맞춤 직후에는 검사가 아직 등록되지 않는다
      const text = gh('pr', 'checks', String(number), '--json', 'name,bucket').stdout;
      const checks = text.trim() ? JSON.parse(text) : [];
      const bad = checks.filter((c) => c.bucket === 'fail' || c.bucket === 'cancel');
      if (bad.length) { verdict = `검사 실패: ${bad.map((c) => c.name).join(', ')}`; break; }
      const done = checks.length > 0 && required.every((name) => checks.some((c) => c.name === name)) && checks.every((c) => c.bucket !== 'pending');
      const names = checks.map((c) => c.name).sort().join('\n');
      if (done && (required.length > 0 || names === last)) break;
      last = done ? names : null;
      if (now() >= until) { verdict = `검사를 ${waitSeconds}초 기다렸지만 끝나지 않았다. 시간 초과`; break; }
    }
    if (verdict) { drop(number, verdict); return; }

    const m = gh('pr', 'merge', String(number), '--merge', '--match-head-commit', sha);
    if (m.status !== 0) { drop(number, `병합하지 못했다: ${(m.stderr || m.stdout || '').trim().slice(-200)}`); return; }
    merged.push(number);
    log(`PR #${number}를 ${base}에 병합했습니다`);
    deleteBranch(pr.headRefName);
  };

  // 한 PR에서 예상하지 못한 오류가 나도 앞서 병합한 목록은 남기고 다음으로 간다.
  for (const number of queue) {
    try { await handle(number); } catch (e) { if (!merged.includes(number)) drop(number, `예상하지 못한 오류: ${String(e?.message ?? e).slice(0, 200)}`); }
  }
  log(`병합 ${merged.length}개${merged.length ? `(${merged.map((n) => `#${n}`).join(', ')})` : ''}, 뺀 것 ${dropped.length}개`);
  return result();
}

// 명령줄 인자 읽기. defaultsFor는 인자를 안 준 칸의 기본값이다.
export async function cli(argv, defaultsFor = {}, deps = defaults) {
  const value = (flag) => { const i = argv.indexOf(flag); return i >= 0 ? argv[i + 1] : undefined; };
  const number = (flag) => (value(flag) === undefined ? undefined : Number(value(flag)));
  const prs = value('--prs')?.split(',').map(Number);
  if (prs && prs.some((n) => !Number.isInteger(n) || n < 1)) { console.error('merge-queue: --prs는 쉼표로 이은 PR 번호여야 합니다'); return 2; }
  const result = await mergeQueue({
    base: value('--base') ?? defaultsFor.base,
    repo: value('--repo') ?? defaultsFor.repo,
    prs,
    required: value('--require')?.split(','),
    waitSeconds: number('--wait-seconds'),
    maxOpen: number('--max-open'),
    deletePrefix: value('--delete-prefix') ?? defaultsFor.deletePrefix,
  }, deps);
  for (const d of result.dropped) console.error(`merge-queue: ${d.number === null ? '' : `#${d.number} `}${d.reason}`);
  return result.ok ? 0 : 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = await cli(process.argv.slice(2), { base: 'WooCH16/beta', deletePrefix: 'bundle/' });
}
