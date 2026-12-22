// Rust 실행 파일을 만들어 harness/bin/에 둔다. cargo가 PATH에 있어야 한다(GNU 도구 모음은 MinGW의 dlltool도).
//   node scripts/build-native.mjs          만들어 복사
//   node scripts/build-native.mjs --remove harness/bin의 실행 파일을 지운다. 진입 파일은 실행 파일이 없으면 Node로 돌지 않고 닫힌다(결정 8-77)
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
const target = join(repo, 'harness/bin/terrarium-harness.exe');

if (process.argv.includes('--remove')) {
  rmSync(target, { force: true });
  console.log('harness/bin의 실행 파일을 지웠습니다. 하네스 명령은 종료 코드 127로, 안전장치 훅은 거부로 닫힙니다(다시 만들기: node scripts/build-native.mjs).');
} else {
  execFileSync('cargo', ['build', '--release', '--bin', 'terrarium-harness'], { cwd: join(repo, 'rust'), stdio: 'inherit' });
  mkdirSync(dirname(target), { recursive: true });
  copyFileSync(join(repo, 'rust/target/release/terrarium-harness.exe'), target);
  console.log(`만들었습니다: ${target}`);
}
