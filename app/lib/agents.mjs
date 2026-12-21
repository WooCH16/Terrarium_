// 설정 화면의 에이전트 목록. 감지는 하네스가 실행할 때 쓰는 것과 같은 방식(launcher)으로 하고,
// 모델은 하네스 설정(operator.config.json)에 적힌 값만 보인다.
const AGENTS = [
  { id: 'claude', cli: 'claude' },
  { id: 'agy', cli: 'agy' },
  { id: 'pi', cli: 'pi' },
];

export function agentList({ launcher, config }) {
  const runners = Object.values(config?.runners ?? {});
  return AGENTS.map(({ id, cli }) => {
    const l = launcher(cli);
    return {
      id,
      found: Boolean(l),
      // npm 셔틀을 풀면 실행 파일(node)과 진입 .js가 나온다: 사람에게는 진입 파일이 그 에이전트다.
      path: l ? l.args.at(-1) ?? l.bin : null,
      models: runners.filter((r) => r.cli === cli).map((r) => r.modelId),
    };
  });
}
