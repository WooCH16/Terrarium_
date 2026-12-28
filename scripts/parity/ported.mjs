// 명령 시험(command-tests.mjs)이 Rust main으로 돌리는 시험 파일의 목록. CI의 윈도우 하네스 시험은 이 파일들을 뺀다(scripts/test.mjs --skip-ported).
// 옮긴 명령 → 그 명령의 main을 부르는 시험 파일
export const PORTED = {
  'wait-operator': ['background.test.mjs'],
  'stop-operator': ['operator-research-stop.test.mjs', 'roles-base.test.mjs'],
  'ask-advisor': ['advisor-escalation.test.mjs'],
  'result-draft': ['result-draft-facts.test.mjs', 'run8-fixes.test.mjs'],
  'route-issue': ['route-issue.test.mjs'],
  'run-operator': ['operator-launch.test.mjs', 'operator-gh-calls.test.mjs', 'operator-research-stop.test.mjs', 'operator-rework.test.mjs', 'owner-decision.test.mjs', 'roles-base.test.mjs', 'run8-fixes.test.mjs', 'scenario.test.mjs', 'github-flow.test.mjs'],
  'run-research': ['operator-research-stop.test.mjs', 'roles-base.test.mjs'],
  'run-reviewer': ['run-reviewer.test.mjs', 'operator-rework.test.mjs', 'policy.test.mjs'],
  'merge-adapter-enqueue': ['operator-merge.test.mjs', 'operator-rework.test.mjs', 'operator-launch.test.mjs'],
  'merge-adapter-land': ['operator-merge.test.mjs'],
  'run-reflect': ['operator-merge.test.mjs', 'operator-rework.test.mjs', 'roles-base.test.mjs'],
  'push-branch': ['github-flow.test.mjs'],
  'run-train': ['github-flow.test.mjs'],
  'local-adapter': ['operator-merge.test.mjs'],
  'run-worker': ['run-worker.test.mjs', 'operator-worker.test.mjs', 'operator-launch.test.mjs', 'operator-policy.test.mjs', 'roles-base.test.mjs', 'run8-fixes.test.mjs', 'skills.test.mjs'],
};
export const PORTED_TESTS = [...new Set(Object.values(PORTED).flat())];
