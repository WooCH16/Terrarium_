// 결정 8-49: 코디네이터가 부르는 머지 큐. 사용자가 병합할 PR을 분명히 승인한 뒤에만 부른다(run-train과 같다: 승인은 훅이 아니라 코디네이터 규칙이 지킨다).
// 사용법: node run-merge-queue.mjs --base <중간 브랜치> --prs <번호[,번호...]>  (적은 순서대로 한 번에 하나씩)
// 대상 저장소는 harness.json의 targetRepo만 쓴다. main·master·기본 브랜치·하네스 브랜치(integration/, h<N>/, train/)로는 병합하지 않는다.
// 포크에서 온 PR과 검사가 하나도 없는 PR은 병합하지 않는다. 원격 브랜치는 지우지 않는다. 대상 프로젝트의 작업 폴더는 건드리지 않는다.
// 출력: JSON 한 줄. 종료 코드: 0 모두 병합, 1 뺀 PR 있음, 2 설정·인자 오류, 4 대상 원격 없음, 8 분리 실행 진행 중.
import { spawnSync } from 'node:child_process';
import { pathToFileURL, fileURLToPath } from 'node:url';
import { QUEUE_BASE, QUEUE_PRS } from '../policy.mjs';
import { readRun, targetOf, ONE_LINE, FlowError } from './github-flow.mjs';
import { mergeQueue } from './merge-queue.mjs';

const USAGE = '사용법: --base <중간 브랜치> --prs <번호[,번호...]> (둘 다 한 번씩, 다른 인자는 받지 않습니다)';

export async function main(argv, env = process.env, deps = {}) {
  const write = deps.write ?? ((l) => console.log(l));
  const writeErr = deps.writeErr ?? ((l) => console.error(l));
  const fail = (reason) => { writeErr(`오류: ${ONE_LINE(reason)}`); return 2; };
  try {
    const args = {};
    if (argv.length !== 4) return fail(USAGE);
    for (let i = 0; i < argv.length; i += 2) {
      if (!['--base', '--prs'].includes(argv[i]) || argv[i] in args) return fail(USAGE);
      args[argv[i]] = argv[i + 1];
    }
    const base = args['--base'] ?? '';
    if (!QUEUE_PRS.test(args['--prs'] ?? '')) return fail(USAGE);
    if (!QUEUE_BASE.test(base)) return fail(`--base로 쓸 수 없는 브랜치입니다(main·master·하네스 브랜치 제외): ${base}`);
    const prs = [...new Set(args['--prs'].split(',').map(Number))];

    const { config } = readRun(env);
    const target = targetOf(config);
    if (!target) { write(JSON.stringify({ ci: 'none', reason: '대상 원격이 없어 병합할 PR이 없습니다.' })); return 4; }
    // HARNESS_GH_BIN은 시험용 가짜 gh(github-flow.mjs의 makeGh와 같은 규칙).
    const run = deps.run ?? ((cmd, a) => {
      const custom = cmd === 'gh' ? env.HARNESS_GH_BIN : undefined;
      const script = custom && /\.(mjs|js)$/i.test(custom);
      return spawnSync(custom ? (script ? process.execPath : custom) : cmd, script ? [custom, ...a] : a, { encoding: 'utf8', timeout: 60000, windowsHide: true, env });
    });
    const def = run('gh', ['repo', 'view', target.repo, '--json', 'defaultBranchRef', '--jq', '.defaultBranchRef.name']);
    const defaultBranch = String(def.stdout ?? '').trim();
    if (def.status !== 0 || !defaultBranch) return fail('대상 저장소의 기본 브랜치를 읽지 못해 시작하지 않았습니다.');
    if (base === defaultBranch) return fail(`${base}는 대상 저장소의 기본 브랜치라 병합하지 않습니다. main에 넣는 길은 머지 트레인입니다.`);

    const result = await mergeQueue({ base, repo: target.repo, prs, required: [] }, {
      run,
      sleep: deps.sleep ?? ((ms) => new Promise((done) => setTimeout(done, ms))),
      now: deps.now ?? (() => Date.now()),
      log: () => {},
    });
    write(JSON.stringify({ repo: target.repo, base, merged: result.merged, dropped: result.dropped.map((d) => ({ number: d.number, reason: ONE_LINE(d.reason).slice(0, 200) })) }));
    return result.ok ? 0 : 1;
  } catch (e) {
    if (e instanceof FlowError) return fail(e.message);
    return fail(`예기치 못한 오류: ${ONE_LINE(e?.message ?? '').slice(0, 160)}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  // PR마다 검사를 기다려 10분을 넘을 수 있다: 하달처럼 분리 실행하고 9분 뒤 종료 코드 8과 대기 번호를 낸다.
  const { cliEntry } = await import('./background.mjs');
  process.exitCode = await cliEntry({ main, entry: fileURLToPath(import.meta.url), record: 'last-wait-queue' });
}
