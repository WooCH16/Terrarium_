#!/usr/bin/env node
// 묶음 브랜치를 올려 PR을 만들고, 필수 검사가 통과한 때만 중간 브랜치에 병합 커밋으로 넣고 정리한다.
// 커밋까지 끝낸 bundle/* 브랜치에서:
//   node .claude/skills/ci-batch-flow/pr-merge.mjs --title "<제목>" --body-file <파일> [--base WooCH16/beta] [--require check,harness-unit] [--wait-seconds 900]
// main으로는 병합하지 않는다(사용자가 시킬 때 따로 한다).
import { spawnSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

const defaults = {
  run: (cmd, args) => spawnSync(cmd, args, { encoding: 'utf8', windowsHide: true }),
  sleep: (ms) => new Promise((done) => setTimeout(done, ms)),
  now: () => Date.now(),
  log: (line) => console.log(line),
};

export async function prMerge({ base = 'WooCH16/beta', title, bodyFile, required = ['check', 'harness-unit'], waitSeconds = 900 }, deps = defaults) {
  const { run, sleep, now, log } = deps;
  const stop = (reason) => ({ ok: false, reason });
  class Failed extends Error {}
  const must = (cmd, ...args) => {
    const r = run(cmd, args);
    if (r.status !== 0) throw new Failed(`${cmd} ${args.join(' ')} 실패: ${(r.stderr || r.stdout || '').trim().slice(-400)}`);
    return r.stdout.trim();
  };

  try {
    if (!title || !bodyFile) return stop('--title과 --body-file이 필요합니다');
    if (!(waitSeconds >= 0)) return stop('--wait-seconds는 0 이상의 숫자(초)여야 합니다');
    if (base === 'main' || base === 'master') return stop(`${base} 병합은 이 스크립트가 하지 않습니다`);
    const branch = must('git', 'rev-parse', '--abbrev-ref', 'HEAD');
    if (!branch.startsWith('bundle/')) return stop(`bundle/* 브랜치에서만 돕니다 (지금 ${branch})`);
    if (must('git', 'status', '--porcelain')) return stop('커밋하지 않은 변경이 있습니다');
    must('git', 'fetch', 'origin', base);
    if (must('git', 'rev-list', '--count', `HEAD..origin/${base}`) !== '0') return stop(`${base}보다 뒤처졌습니다. origin/${base}를 먼저 합치세요`);
    const sha = must('git', 'rev-parse', 'HEAD');
    must('git', 'push', '-u', 'origin', branch);

    const open = JSON.parse(must('gh', 'pr', 'list', '--head', branch, '--state', 'open', '--json', 'number,baseRefName') || '[]');
    if (open.length && open[0].baseRefName !== base) return stop(`이미 열린 PR #${open[0].number}의 대상이 ${open[0].baseRefName}입니다`);
    const number = open.length ? open[0].number
      : Number(must('gh', 'pr', 'create', '--base', base, '--head', branch, '--title', title, '--body-file', bodyFile).split('/').pop());
    log(`PR #${number} 검사를 기다립니다`);

    const until = now() + waitSeconds * 1000;
    for (;;) {
      await sleep(10000); // push 직후에는 검사가 아직 등록되지 않는다
      // 도는 중이거나 실패면 종료 코드가 0이 아니므로 출력으로 가른다
      const text = run('gh', ['pr', 'checks', String(number), '--json', 'name,bucket']).stdout;
      const checks = text.trim() ? JSON.parse(text) : [];
      const bad = checks.filter((c) => c.bucket === 'fail' || c.bucket === 'cancel');
      if (bad.length) return stop(`검사 실패: ${bad.map((c) => c.name).join(', ')} (PR #${number}, 브랜치는 남김)`);
      const seen = required.every((name) => checks.some((c) => c.name === name));
      if (seen && checks.every((c) => c.bucket !== 'pending')) break;
      if (now() >= until) return stop(`검사를 ${waitSeconds}초 기다렸지만 끝나지 않았습니다. 시간 초과 (PR #${number})`);
    }

    must('gh', 'pr', 'merge', String(number), '--merge', '--match-head-commit', sha);
    must('git', 'switch', base);
    must('git', 'pull', '--ff-only');
    must('git', 'branch', '-d', branch);
    must('git', 'push', 'origin', '--delete', branch);
    log(`PR #${number}를 ${base}에 병합하고 ${branch}를 지웠습니다`);
    return { ok: true, number };
  } catch (error) {
    if (error instanceof Failed) return stop(error.message);
    throw error;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2);
  const value = (flag) => { const i = args.indexOf(flag); return i >= 0 ? args[i + 1] : undefined; };
  const result = await prMerge({
    base: value('--base'),
    title: value('--title'),
    bodyFile: value('--body-file'),
    required: value('--require')?.split(','),
    waitSeconds: value('--wait-seconds') ? Number(value('--wait-seconds')) : undefined,
  });
  if (!result.ok) { console.error(`pr-merge: ${result.reason}`); process.exit(1); }
}
