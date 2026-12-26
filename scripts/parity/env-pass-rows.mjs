// worker-env.mjs의 허용 목록은 내보내지 않으므로 소스의 글자 목록을 읽어 코퍼스 줄로 만든다.
// 구현의 목록이 원본과 집합으로 정확히 같아야 한다(하나라도 더 있으면 권한이 넓어진다).
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export function envPassRows(root) {
  const source = readFileSync(join(root, 'scripts/parity/oracle/operator/worker-env.mjs'), 'utf8');
  return ['ENV_PASS', 'ENV_PASS_PREFIX'].map((name) => {
    const list = source.match(new RegExp(`const ${name} = (?:new Set\\()?\\[([^\\]]*)\\]`));
    if (!list) throw new Error(`worker-env.mjs에서 ${name}을 찾지 못했습니다.`);
    const names = [...list[1].matchAll(/'([^']*)'/g)].map((m) => m[1]).sort();
    return JSON.stringify({ module: 'operator/worker-env.mjs', fn: `const:${name}`, args: [], result: names });
  });
}
