// 모듈 로드 훅(시험 전용): 옮긴 명령 모듈의 main을 Rust로 바꿔 끼운다. 나머지 내보내기는 원본 그대로다.
const TARGETS = (process.env.TERRARIUM_PARITY_COMMANDS ?? '').split(',').filter(Boolean);
const bridge = new URL('./rust-bridge.mjs', import.meta.url).href;

export async function load(url, context, nextLoad) {
  const r = await nextLoad(url, context);
  const path = url.replace(/\\/g, '/');
  const name = TARGETS.find((t) => path.endsWith(`/harness/operator/${t}.mjs`));
  if (!name) return r;
  let src = String(r.source);
  const head = 'export async function main(';
  if (!src.includes(head)) throw new Error(`${name}.mjs의 main 모양이 바뀌었습니다.`);
  src = src.replace(head, 'async function __nodeMain(');
  src += `\nimport { bridgeMain as __bridgeMain } from ${JSON.stringify(bridge)};\nexport async function main(argv, env = process.env, deps = {}) { return __bridgeMain(${JSON.stringify(name)}, argv, env, deps); }\n`;
  return { ...r, source: src };
}
