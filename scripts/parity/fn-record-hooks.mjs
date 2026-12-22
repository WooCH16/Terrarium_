// 모듈 로드 훅: 대상 모듈의 내보낸 함수를 감싸 (인자, 결과 또는 오류)를 기록하게 한다. 소스 파일은 건드리지 않는다.
export const TARGETS = {
  'operator/issue-body.mjs': ['plainLines', 'parseTeam', 'parseKind', 'parseDependsOn'],
  'operator/report.mjs': ['formatLine', 'formatReport', 'exitCode'],
  'operator/decision.mjs': ['decisionPlan', 'decisionIssueTitle', 'decisionIssueBody', 'decisionLinksComment'],
  'operator/handoff.mjs': ['handoffNames', 'ownsPath'],
  // worker-env.mjs는 넣지 않는다: 시험이 실제 환경 변수(비밀값 포함)를 인자로 넘겨 기록에 남는다. 코퍼스 만들기가 가짜 환경으로 따로 싣는다.
};

export async function load(url, context, nextLoad) {
  const r = await nextLoad(url, context);
  const path = url.replace(/\\/g, '/');
  const mod = Object.keys(TARGETS).find((m) => (path.endsWith(`/scripts/parity/oracle/${m}`) || path.endsWith(`/harness/${m}`)));
  if (!mod) return r;
  let src = String(r.source);
  let wraps = '';
  for (const fn of TARGETS[mod]) {
    const asFunction = new RegExp(`^export function ${fn}\\(`, 'm');
    const asConst = new RegExp(`^export const ${fn} = `, 'm');
    if (asFunction.test(src)) {
      src = src.replace(asFunction, `function __${fn}(`);
      wraps += `\nexport function ${fn}(...a) { return globalThis.__FN_REC__ ? globalThis.__FN_REC__(${JSON.stringify(mod)}, ${JSON.stringify(fn)}, __${fn}, a) : __${fn}(...a); }`;
    } else if (asConst.test(src)) {
      src = src.replace(asConst, `const __${fn} = `);
      wraps += `\nexport const ${fn} = (...a) => (globalThis.__FN_REC__ ? globalThis.__FN_REC__(${JSON.stringify(mod)}, ${JSON.stringify(fn)}, __${fn}, a) : __${fn}(...a));`;
    } else {
      // 모양이 바뀌면 조용히 기록이 비는 것을 막으려고 크게 실패한다.
      throw new Error(`${mod}에서 내보낸 ${fn}을 찾지 못했다. 기록 훅을 고쳐야 한다.`);
    }
  }
  return { ...r, source: src + wraps + '\n', shortCircuit: true };
}
