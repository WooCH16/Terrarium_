// 설치 파일을 서명한 뒤 부른다: 서명하면 파일이 바뀌므로 latest.yml의 크기·SHA-512와 blockmap을 다시 만든다.
// 하지 않으면 설치된 앱이 업데이트를 받고도 해시가 달라 버린다.
//   node scripts/seal-release.mjs [--dist <폴더>]   기본 폴더: rust/shell/dist/release
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
const at = process.argv.indexOf('--dist');
const dist = resolve(at > 0 ? process.argv[at + 1] : join(repo, 'rust', 'shell', 'dist', 'release'));

export function replaceHash(yml, { size, sha512 }) {
  const swap = (text, pattern, value, count) => {
    const found = text.match(pattern)?.length ?? 0;
    if (found !== count) throw new Error(`latest.yml의 모양이 다릅니다(${pattern}: ${found}개, 예상 ${count}개)`);
    return text.replace(pattern, (_, head) => `${head}${value}`);
  };
  // sha512는 files 안과 맨 바깥에 하나씩, size는 files 안에 하나 있다
  return swap(swap(yml, /^(\s*sha512: ).+$/gm, sha512, 2), /^(\s+size: ).+$/gm, size, 1);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  const installers = readdirSync(dist).filter((n) => / Setup .+\.exe$/.test(n));
  if (installers.length !== 1) throw new Error(`설치 파일이 하나가 아닙니다: ${installers.join(', ') || '없음'} (${dist})`);
  const file = join(dist, installers[0]);
  const { buildBlockMap } = createRequire(join(repo, 'app', 'package.json'))('app-builder-lib/out/targets/blockmap/blockmap');
  const { size, sha512 } = await buildBlockMap(file, 'gzip', `${file}.blockmap`);
  const latest = join(dist, 'latest.yml');
  writeFileSync(latest, replaceHash(readFileSync(latest, 'utf8'), { size, sha512 }));
  console.log(`맞췄습니다: ${installers[0]} (${size}바이트), blockmap, latest.yml`);
}
