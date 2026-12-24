// agy 워커 하나의 가짜 홈(docs/plans/plan-agy-worker.md): 훅·묻기 서버·권한 설정을 만들고, agy에 줄 환경 변수를 돌려준다.
// 가짜 홈은 워크트리 밖에 둔다. USERPROFILE·HOME만 바꾸므로 사용자의 전역 agy 설정(훅·MCP·플러그인)은 들어오지 않고 로그인은 유지된다(T8 2차).
import { mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { harnessPath } from '../real-harness.mjs';

const fwd = (p) => String(p).replace(/\\/g, '/').replace(/\/+$/, '');
const script = (name) => fwd(harnessPath(`worker/${name}`));
const HOOK_MARGIN_S = 5 * 60; // 훅 제한 시간은 질문 대기보다 길어야 한다
const DEFAULT_WAIT_MS = 30 * 60 * 1000; // pi-ask.js의 기본 대기와 같다
export const AGY_READ_DOMAINS = ['registry.npmjs.org'];
// agy가 작업 폴더에서 읽는 설정 폴더. 그 안의 hooks.json은 실행 중에 생겨도 다음 도구 호출부터 샌드박스 밖에서 돈다(T8 4차).
// 그래서 빈 채로 미리 만들고 쓰기를 거부한다(T8 5차: 셸의 쓰기와 이름 바꾸기가 막혔다). 실행 뒤의 검사만으로는 막지 못한다.
export const AGY_DIRS = ['.agents', '.agent', '_agents', '_agent'];
const json = (file, value) => writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);

// gitCommonDir: 대상 저장소의 .git, gitDir: 워크트리의 git 폴더(.git/worktrees/<이름>), branch: 워커 브랜치(h<N>/issue-<n>).
// excludeFile: 워커 git의 core.excludesFile. 못 읽으면 .harness와 사용자가 무시하던 파일이 커밋 대상이 된다(T8 6차).
export function buildAgyHome({ home, worktree, gitCommonDir, gitDir, branch, harnessDir, answersDir, excludeFile, askEnv, node = process.execPath }) {
  const config = `${fwd(home)}/.gemini/config`;
  const state = `${fwd(home)}/ask-state`;
  // 폴더 없는 브랜치면 refs/heads 전체(main 포함)가 열린다.
  const folder = branch.split('/').slice(0, -1).join('/');
  if (!folder) throw new Error(`워커 브랜치는 폴더 아래여야 합니다: ${branch}`);
  mkdirSync(config, { recursive: true });
  for (const d of AGY_DIRS) mkdirSync(`${fwd(worktree)}/${d}`, { recursive: true });
  rmSync(state, { recursive: true, force: true }); // 앞 시도의 질문 횟수·잠금
  const ask = { ...askEnv, HARNESS_ASK_STATE: state };
  const waitMs = Number(ask.HARNESS_ASK_WAIT_MS) > 0 ? Number(ask.HARNESS_ASK_WAIT_MS) : DEFAULT_WAIT_MS;
  const hooksFile = `${config}/hooks.json`;
  const mcpFile = `${config}/mcp_config.json`;
  const settingsFile = `${fwd(home)}/settings.json`;
  const git = fwd(gitCommonDir);
  // 작업 폴더 밖에서 읽는 곳. 훅과 권한이 같은 목록을 써야 한다(한쪽만 열면 권한 자동 거부로 실행이 결과 없이 끝난다).
  const readRoots = [git, `${fwd(home)}/.gemini/antigravity-cli`, fwd(excludeFile)];
  json(hooksFile, { terrarium: { PreToolUse: [{ matcher: '*', hooks: [{ type: 'command', command: `node "${script('agy-guard.mjs')}" "${fwd(worktree)}" ${readRoots.map((r) => `"${r}"`).join(' ')}`, timeout: Math.ceil(waitMs / 1000) + HOOK_MARGIN_S }] }] } });
  json(mcpFile, { mcpServers: { terrarium: { command: node, args: [script('agy-mcp.mjs')], env: ask, timeoutSeconds: -1 } } });
  // 커밋에 필요한 곳만 연다(T8 3차): git 훅·설정·main은 열지 않는다. 브랜치는 잠금 파일(.lock) 때문에 그 하달의 폴더 단위다.
  const gitName = fwd(gitDir).split('/').pop();
  // 훅이 고장 나면(실행 오류·시간 초과·깨진 답) agy는 도구를 통과시킨다(1.5.25의 변경, docs/checks/T9).
  // 그래서 명령은 권한에 열지 않고 훅의 auto_approve로만 연다. 자동 실행하는 auto 모드도 끈다.
  // 작업 폴더의 write_file 규칙은 샌드박스의 쓰기 범위이기도 해서 둔다(빼면 승인한 명령도 못 쓴다).
  json(settingsFile, {
    enableTerminalSandbox: true,
    agentMode: '',
    toolPermission: 'request-review',
    permissions: {
      allow: [`write_file(${fwd(worktree)})`, `read_file(${fwd(worktree)})`, ...readRoots.map((r) => `read_file(${r})`),
        `write_file(${git}/objects)`, `write_file(${git}/refs/heads/${folder})`, `write_file(${git}/logs/refs/heads/${folder})`, `write_file(${git}/worktrees/${gitName})`,
        'mcp(terrarium/*)', ...AGY_READ_DOMAINS.map((d) => `read_url(${d})`)],
      deny: [home, harnessDir, answersDir, ...AGY_DIRS.map((d) => `${fwd(worktree)}/${d}`)].map((p) => `write_file(${fwd(p)})`),
    },
  });
  const env = {
    ...ask,
    USERPROFILE: home,
    HOME: home,
    NODE_USE_ENV_PROXY: '1', // 샌드박스의 네트워크는 로컬 프록시를 거친다
    PSExecutionPolicyPreference: 'Bypass', // npm.ps1이 실행 정책에 걸리지 않게
    npm_config_cache: `${fwd(worktree)}/.harness/npm-cache`, // 사용자 캐시는 샌드박스가 못 쓴다
    PSModuleAnalysisCachePath: `${fwd(worktree)}/.harness/ps-module-cache`, // 없으면 작업 폴더에 Microsoft/…/ModuleAnalysisCache가 생겼다(T8 6차)
  };
  return { env, settingsFile, guardFiles: [hooksFile, mcpFile, settingsFile] };
}
