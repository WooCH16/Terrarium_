// 시험용 설정: 모델마다 CLI가 다른 경로(대체 표, 훅이 걸린 claude CLI 워커, agy 샌드박스)를 시험하는 파일은 이 러너로 고정한다.
// claude는 옛 --output-format json 그대로 둔다: 실행기가 stream-json으로 바꾸는 것까지 함께 시험한다.
import { AGY_GEMINI_RUNNER } from '../../../scripts/parity/oracle/operator/config.mjs';

export const MIXED_RUNNERS = {
  claude: { command: ['claude', '-p', '--model', 'claude-haiku-5-5', '--output-format', 'json'], cli: 'claude', via: 'direct', modelId: 'claude-haiku-5-5' },
  gemini: structuredClone(AGY_GEMINI_RUNNER),
};
// cfg(설정 객체)의 claude·gemini 러너를 바꾼 사본을 돌려준다.
export function withMixedRunners(cfg) {
  const c = structuredClone(cfg);
  for (const [m, r] of Object.entries(MIXED_RUNNERS)) if (c.runners[m]) c.runners[m] = structuredClone(r);
  return c;
}
