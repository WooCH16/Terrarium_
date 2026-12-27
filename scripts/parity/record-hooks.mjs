// 모듈 로드 훅: scripts/parity/oracle/policy.mjs의 decide를 감싸 호출마다 (입력, 설정, 의존 응답, 결과)를 기록하게 한다.
// 하네스 소스 파일은 건드리지 않는다. 읽어 들이는 글만 메모리에서 바꾼다(기록 중에만, --import로 등록했을 때만).
const TARGET = /\/scripts\/parity\/oracle\/policy\.mjs$/;
const SIGNATURE = 'export function decide(input, config, deps)';

const WRAP = `
export function decide(input, config, deps) {
  const rec = globalThis.__PARITY_POLICY__;
  if (!rec) return __decide(input, config, deps);
  // present: 시험이 그 의존을 실제로 넘겼는가(안 넘겼으면 정책이 다른 길로 가므로, 다시 넣을 때도 넘기지 않아야 한다)
  const log = { present: { visibility: typeof deps?.visibility === 'function', readFile: typeof deps?.readFile === 'function', realpath: typeof deps?.realpath === 'function' }, visibility: [], readFile: [], realpath: [] };
  const wrap = (name) => (typeof deps?.[name] === 'function') ? (...a) => {
    try { const r = deps[name](...a); log[name].push({ a, r }); return r; }
    catch (e) { log[name].push({ a, e: String(e?.message ?? e) }); throw e; }
  } : deps?.[name];
  const d2 = deps ? { ...deps, visibility: wrap('visibility'), readFile: wrap('readFile'), realpath: wrap('realpath') } : deps;
  let result; let error; let thrown = false; let err;
  try { result = __decide(input, config, d2); } catch (e) { thrown = true; err = e; error = String(e?.message ?? e); }
  rec.push(JSON.stringify({ input, config, deps: log, result, error }));
  if (thrown) throw err;
  return result;
}
`;

export async function load(url, context, nextLoad) {
  const r = await nextLoad(url, context);
  if (!TARGET.test(url.replace(/\\/g, '/'))) return r;
  const src = String(r.source);
  // 시그니처가 바뀌면 조용히 기록이 비는 것을 막으려고 크게 실패한다.
  if (!src.includes(SIGNATURE)) throw new Error(`policy.mjs에서 "${SIGNATURE}"를 찾지 못했다. 기록 훅을 고쳐야 한다.`);
  return { ...r, source: src.replace(SIGNATURE, 'function __decide(input, config, deps)') + WRAP, shortCircuit: true };
}
