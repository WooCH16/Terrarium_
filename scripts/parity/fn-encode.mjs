// JSON이 잃어버리는 값(undefined, NaN, Infinity)을 표시로 바꾼다. 함수·심볼·bigint·순환은 던진다(그 호출은 기록하지 않는다).
export function encode(v, seen = new Set()) {
  if (v === undefined) return { $u: 1 };
  if (typeof v === 'number') return Number.isFinite(v) ? v : { $n: String(v) };
  if (v === null || typeof v === 'string' || typeof v === 'boolean') return v;
  if (typeof v !== 'object' || seen.has(v)) throw new Error('직렬화할 수 없는 값');
  seen.add(v);
  let out;
  if (Array.isArray(v)) out = Array.from(v, (x) => encode(x, seen));
  else {
    if (Object.getPrototypeOf(v) !== Object.prototype && Object.getPrototypeOf(v) !== null) throw new Error('평범한 객체가 아니다');
    out = {};
    for (const k of Object.keys(v)) out[k] = encode(v[k], seen);
  }
  seen.delete(v);
  return out;
}
