// 설정의 오퍼레이터 컴퓨터 목록. 등록만 한다: 암호나 키는 받지 않는다.
// 주소와 사용자 이름은 나중에 명령줄에 들어갈 수 있어, 옵션처럼 보이는 것('-'로 시작)과 빈칸·기호는 받지 않는다.
const MAX = 32;
const HOST = /^(?:[A-Za-z0-9][A-Za-z0-9._-]{0,252}|[0-9A-Fa-f]{0,4}(?::[0-9A-Fa-f.]{0,15}){2,8})$/;
const USER = /^(?:[A-Za-z0-9_][A-Za-z0-9._\\-]{0,63})?$/;
const CONTROL = /[\u0000-\u001f\u007f]/;
const text = (v) => (typeof v === 'string' ? v.trim() : '');

// 돌려주는 값: { ok: true, computers } | { ok: false, error }
export function checkComputers(list) {
  const fail = (error) => ({ ok: false, error });
  if (!Array.isArray(list)) return fail('컴퓨터 목록 모양이 올바르지 않습니다.');
  if (list.length > MAX) return fail(`컴퓨터는 ${MAX}대까지 등록할 수 있습니다.`);
  const computers = [];
  const names = new Set();
  for (const [i, c] of list.entries()) {
    const at = `${i + 1}번째 컴퓨터: `;
    if (!c || typeof c !== 'object') return fail(`${at}모양이 올바르지 않습니다.`);
    const name = text(c.name);
    const host = text(c.host);
    const user = text(c.user);
    if (!name || name.length > 40 || CONTROL.test(name)) return fail(`${at}이름은 1~40자여야 합니다.`);
    if (names.has(name.toLowerCase())) return fail(`${at}같은 이름이 있습니다.`);
    names.add(name.toLowerCase());
    if (!HOST.test(host)) return fail(`${at}주소는 호스트 이름이나 IP여야 합니다.`);
    if (!USER.test(user)) return fail(`${at}사용자 이름 모양이 올바르지 않습니다.`);
    const given = typeof c.port === 'number' ? String(c.port) : text(c.port);
    const port = given === '' ? null : /^[0-9]{1,5}$/.test(given) ? Number(given) : 0;
    if (port !== null && (port < 1 || port > 65535)) return fail(`${at}포트는 1~65535 사이 숫자여야 합니다.`);
    computers.push({ name, host, user, port });
  }
  return { ok: true, computers };
}
