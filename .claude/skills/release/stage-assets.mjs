#!/usr/bin/env node
// 릴리스 파일 확인과 모으기. 저장소 루트에서: node stage-assets.mjs --out <빈 폴더> [--dist <빌드 폴더>]
// --dist의 기본은 rust/shell/dist/release
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, posix } from 'node:path';
import { inspect } from './inspect-installer.mjs';

const fail = (message) => { console.error(`stage-assets: ${message}`); process.exit(1); };
const outAt = process.argv.indexOf('--out');
const out = outAt > 0 ? process.argv[outAt + 1] : null;
if (!out) fail('--out <폴더>가 필요합니다');
const distAt = process.argv.indexOf('--dist');
const dist = distAt > 0 ? process.argv[distAt + 1] : join('rust', 'shell', 'dist', 'release');
if (!dist) fail('--dist <폴더>가 비었습니다');

const read = (path) => (existsSync(path) ? readFileSync(path, 'utf8').replace(/\r\n/g, '\n') : fail(`없음: ${path}`));
const { version, productName, build } = JSON.parse(read('app/package.json'));
const exe = `${productName}-Setup-${version}.exe`;
const built = join(dist, `${productName} Setup ${version}.exe`);
const latest = read(join(dist, 'latest.yml'));
const field = (name) => latest.match(new RegExp(`^${name}: (.+)$`, 'm'))?.[1].trim();

if (field('version') !== version) fail(`latest.yml 버전 ${field('version')} != app/package.json ${version} (다시 빌드)`);
if (field('path') !== exe) fail(`latest.yml 파일 이름 ${field('path')} != ${exe}`);
if (!existsSync(built)) fail(`없음: ${built}`);
if (!existsSync(`${built}.blockmap`)) fail(`없음: ${built}.blockmap`);
if (field('sha512') !== createHash('sha512').update(readFileSync(built)).digest('base64')) fail('latest.yml의 sha512가 설치 파일과 다릅니다 (다시 빌드)');
const inside = await inspect(built, { version });
if (inside.problems.length) fail(`설치 파일 안에 문제가 있습니다. 올리지 않습니다.\n- ${inside.problems.join('\n- ')}`);

// 릴리스 설명: 영어를 위에, 한국어는 접어서. 상대 링크는 main의 절대 주소로 바꾼다.
const { owner, repo } = build.publish[0];
const blob = `https://github.com/${owner}/${repo}/blob/main/`;
const note = (path) => read(path)
  .replace(/^\[(한국어|English)\]\([^)]*\)\n+/m, '')
  .replace(/\]\((?!https?:|#)([^)]+)\)/g, (_, link) => `](${blob}${posix.normalize(posix.join('docs/releases', link))})`)
  .trim();
const english = note(`docs/releases/v${version}.md`);
const korean = note(`docs/releases/v${version}.ko.md`).replace(/^# .*\n+/, '');

mkdirSync(out, { recursive: true });
copyFileSync(built, join(out, exe));
copyFileSync(`${built}.blockmap`, join(out, `${exe}.blockmap`));
copyFileSync(join(dist, 'latest.yml'), join(out, 'latest.yml'));
writeFileSync(join(out, 'notes.md'), `${english}\n\n<details>\n<summary>한국어로 보기</summary>\n\n${korean}\n\n</details>\n`);
console.log(`ok ${version}: ${exe}, ${exe}.blockmap, latest.yml, notes.md -> ${out} (설치 파일 안의 ${inside.files}개를 봄)`);
