// 모듈 로드 훅(시험 전용): 옮긴 명령 모듈의 main을 Rust로 바꿔 끼운다. 나머지 내보내기는 원본 그대로다.
const TARGETS = (process.env.TERRARIUM_PARITY_COMMANDS ?? '').split(',').filter(Boolean);
const bridge = new URL('./rust-bridge.mjs', import.meta.url).href;

// createLocalSequential()의 enqueue·land를 Rust로. 오류는 원본의 클래스로 되살려 던진다.
function localAdapter(source) {
  const head = 'export function createLocalSequential() {';
  if (!source.includes(head)) throw new Error('createLocalSequential의 모양이 바뀌었습니다.');
  return `${source.replace(head, 'function __nodeLocalSequential() {')}
import { bridgeMain as __bridgeMain } from ${JSON.stringify(bridge)};
async function __adapter(command, input, ctx) {
  const lines = [];
  await __bridgeMain(command, [JSON.stringify(input ?? null)], ctx.env ?? process.env, { ...ctx, env: undefined, write: (l) => lines.push(l) });
  const r = JSON.parse(lines.at(-1));
  if (!r.error) return r.value;
  const Kind = { Integrity: IntegrityError, Stopped: StoppedError, Harness: HarnessError, Config: ConfigError, Usage: UsageError }[r.error.kind] ?? Error;
  const e = new Kind(r.error.message);
  if (r.error.code) e.code = r.error.code;
  throw e;
}
export function createLocalSequential() {
  return { kind: 'local-sequential', enqueue: (items, ctx) => __adapter('local-enqueue', items, ctx), land: (allowed, ctx) => __adapter('local-land', allowed, ctx) };
}
`;
}

export async function load(url, context, nextLoad) {
  const r = await nextLoad(url, context);
  const path = url.replace(/\\/g, '/');
  if (TARGETS.includes('local-adapter') && path.endsWith('/scripts/parity/oracle/operator/merge-adapter.mjs')) return { ...r, source: localAdapter(String(r.source)) };
  const name = TARGETS.find((t) => path.endsWith(`/scripts/parity/oracle/operator/${t}.mjs`));
  if (!name) return r;
  let src = String(r.source);
  // 진입점의 모양은 둘이다: export async function main( 과 export const main = (…) =>
  const head = ['export async function main(', 'export const main = '].find((h) => src.includes(h));
  if (!head) throw new Error(`${name}.mjs의 main 모양이 바뀌었습니다.`);
  src = src.replace(head, head.startsWith('export async') ? 'async function __nodeMain(' : 'const __nodeMain = ');
  src += `\nimport { bridgeMain as __bridgeMain } from ${JSON.stringify(bridge)};\nexport async function main(argv, env = process.env, deps = {}) { return __bridgeMain(${JSON.stringify(name)}, argv, env, deps); }\n`;
  return { ...r, source: src };
}
