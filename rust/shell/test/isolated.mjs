// 창 시험이 띄울 앱의 사본을 만든다. 앱은 harness 위 폴더의 .env에서도 API 키를 찾으므로(rust/src/port/env_file.rs),
// 저장소에서 바로 띄우면 개발자의 진짜 키를 읽어 "연결 안 됨" 항목이 실패한다. .env가 없는 사본에서 띄운다.
import { cpSync, readFileSync } from 'node:fs';
import { basename, join, relative, sep } from 'node:path';

export const PARTS = ['app/package.json', 'app/tower', 'app/renderer', 'app/test', 'app/node_modules/react', 'app/node_modules/react-dom', 'app/node_modules/@fontsource', 'app/node_modules/@xterm', 'harness', 'scripts/parity/oracle'];
const SKIP = [join('harness', 'test'), join('harness', 'e2e')];

/** root의 앱과 하네스를 to에 복사한다. env는 이 프로세스의 환경 변수에서 API 키를 뺀 것이다. */
export function isolatedApp(root, to, env = process.env) {
  const keep = (from) => !/^\.env(\.|$)/i.test(basename(from)) && !SKIP.includes(relative(root, from)) && !relative(join(root, 'harness'), from).split(sep).includes('node_modules');
  for (const part of PARTS) cpSync(join(root, part), join(to, part), { recursive: true, dereference: true, filter: part.startsWith('app/node_modules') ? undefined : keep });
  const { runners } = JSON.parse(readFileSync(join(root, 'harness', 'operator', 'operator.config.json'), 'utf8'));
  const secret = new Set(['TYPESAFE_API_KEY', ...Object.values(runners).flatMap((r) => r.secretEnv ?? [])]);
  return {
    appDir: join(to, 'app'),
    harnessDir: join(to, 'harness').replace(/\\/g, '/'),
    env: Object.fromEntries(Object.entries(env).filter(([name]) => !secret.has(name.toUpperCase()))),
  };
}
