// 워커와 agy 확인 명령이 자식 프로세스에 넘기는 환경 변수 (A3, ADR 0009의 위험).
// 자식(Pi, agy 등)은 부모의 환경 변수를 통째로 받지 않는다. 이 목록의 이름만 넘기고, 그 러너의 secretEnv는 따로 더한다.
// 그래서 코디네이터·오퍼레이터 세션에 있는 TYPESAFE_API_KEY나 다른 제공사 키가 자식의 bash에 보이지 않는다.
const ENV_PASS = new Set(['PATH', 'PATHEXT', 'SYSTEMROOT', 'SYSTEMDRIVE', 'WINDIR', 'COMSPEC', 'TEMP', 'TMP', 'TMPDIR',
  'HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'HOMEDRIVE', 'HOMEPATH', 'USERNAME', 'USER', 'LOGNAME', 'SHELL',
  'LANG', 'LANGUAGE', 'TERM', 'TZ', 'PROGRAMFILES', 'PROGRAMFILES(X86)', 'PROGRAMW6432', 'COMMONPROGRAMFILES', 'PROGRAMDATA',
  'ALLUSERSPROFILE', 'PUBLIC', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE', 'PROCESSOR_IDENTIFIER', 'OS', 'COMPUTERNAME',
  'MSYSTEM', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_CACHE_HOME', 'XDG_RUNTIME_DIR', 'NODE_EXTRA_CA_CERTS', 'SSL_CERT_FILE',
  'HTTP_PROXY', 'HTTPS_PROXY', 'NO_PROXY', 'GIT_CONFIG_GLOBAL', 'GIT_CONFIG_NOSYSTEM', 'HARNESS_CLI_TRAP_LOG']);
const ENV_PASS_PREFIX = ['LC_', 'PI_', 'GIT_CONFIG_'];
// HARNESS_WORKER_PASS_ENV: 더 넘길 이름(쉼표, 끝의 *는 접두어). 시험의 가짜 러너용이다. 역할 세션은 환경 변수를 정할 수 없다(훅).
export function workerEnv(base) {
  const extra = String(base.HARNESS_WORKER_PASS_ENV ?? '').split(',').map((s) => s.trim().toUpperCase()).filter(Boolean);
  const out = {};
  for (const [k, v] of Object.entries(base)) {
    if (v === undefined) continue;
    const K = k.toUpperCase();
    if (ENV_PASS.has(K) || ENV_PASS_PREFIX.some((p) => K.startsWith(p)) || extra.some((e) => (e.endsWith('*') ? K.startsWith(e.slice(0, -1)) : K === e))) out[k] = v;
  }
  return out;
}
