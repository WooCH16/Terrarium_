#!/usr/bin/env node
// 올릴 바로 그 설치 파일을 풀어 안을 본다. 소스와 커밋을 훑는 것으로는 컴파일러와 묶는 도구가 넣은 것을 볼 수 없다(문제 기록 104).
// 저장소 루트에서: node inspect-installer.mjs <설치 파일> [기대하는 버전]
// 찾는 이름과 경로는 이 컴퓨터에서 그때 읽는다. 여기 적어 두지 않는다. 푸는 도구는 electron-builder가 묶을 때 쓰는 것이다.
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { hostname, homedir, tmpdir, userInfo } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const MUST = ['Terrarium.exe', 'resources/app/package.json', 'resources/harness/bin/terrarium-harness.exe'];
// testhooks로 만든 실행 파일에만 남는 글(두 빌드를 비교해 골랐다). 바꾸면 시험용 빌드에서 잡히는지 다시 본다: 짧은 글은 컴파일러가 없애 버린다.
const TEST_ONLY = ['test:openSettings', 'TERRARIUM_SMOKE', 'remote-debugging-port'];
const COMMON = /^(?:admin|administrator|user|users|owner|runner|default|public|desktop|laptop)$/i;

/** 설치 파일에 있으면 안 되는 이 컴퓨터의 글: [무엇, 찾을 모양들] */
function privateWords(repo) {
  const git = spawnSync('git', ['-C', repo, 'config', 'user.email'], { encoding: 'utf8' }).stdout?.trim() ?? '';
  const words = [['홈 폴더', homedir()], ['저장소 폴더', repo], ['사용자 이름', userInfo().username], ['컴퓨터 이름', hostname()], ['git 이메일', git], ['git 이메일 앞부분', git.split('@')[0]]];
  return words.filter(([, w]) => w.length >= 5 && !COMMON.test(w)).map(([what, w]) => [what, ['utf8', 'utf16le'].map((code) => plain(Buffer.from(w, code)))]);
}

/** 바이트를 그대로 글자로 본 것(대소문자와 빗금 방향은 무시). UTF-8과 UTF-16을 한 번에 찾는다. */
const plain = (bytes) => bytes.toString('latin1').replaceAll('\\\\', '/').replaceAll('\\', '/').toLowerCase();

/** 설치 파일을 풀어 본다. 돌려주는 것: { files, problems } */
export async function inspect(setup, { version, repo = resolve('.') } = {}) {
  const { getPath7za } = await import(pathToFileURL(join(repo, 'app', 'node_modules', 'app-builder-lib', 'out', 'toolsets', '7zip.js')).href);
  const dir = mkdtempSync(join(tmpdir(), 'terrarium-inspect-'));
  try {
    execFileSync(await getPath7za(), ['x', '-y', `-o${dir}`, resolve(setup)], { stdio: ['ignore', 'ignore', 'pipe'], maxBuffer: 1 << 26 });
    const files = readdirSync(dir, { recursive: true, withFileTypes: true }).filter((e) => e.isFile()).map((e) => join(e.parentPath, e.name).slice(dir.length + 1).replaceAll('\\', '/'));
    const problems = MUST.filter((f) => !files.includes(f)).map((f) => `${f}이(가) 없음`);
    const words = privateWords(repo);
    for (const file of files) {
      const name = file.split('/').pop();
      if (/^\.env(?:\.|$)|\.log$/i.test(name)) problems.push(`${file}: 들어가면 안 되는 파일`);
      const bytes = readFileSync(join(dir, file));
      const text = plain(bytes);
      for (const [what, forms] of words) if (forms.some((w) => text.includes(w))) problems.push(`${file}에 들어 있음: ${what}`); // 글 자체는 찍지 않는다
      if (/\.exe$/i.test(name) && TEST_ONLY.some((w) => bytes.includes(w))) problems.push(`${file}: 시험용 통로가 든 빌드`);
    }
    if (version && existsSync(join(dir, MUST[1]))) {
      const inside = JSON.parse(readFileSync(join(dir, MUST[1]), 'utf8')).version;
      if (inside !== version) problems.push(`안의 버전 ${inside} != ${version}`);
    }
    return { files: files.length, searched: words.map(([what]) => what), problems };
  } finally { rmSync(dir, { recursive: true, force: true, maxRetries: 5 }); }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (!process.argv[2]) { console.error('사용법: node inspect-installer.mjs <설치 파일> [버전]'); process.exit(2); }
  const { files, searched, problems } = await inspect(process.argv[2], { version: process.argv[3] });
  for (const p of problems) console.error(`문제: ${p}`);
  console.log(`파일 ${files}개, 찾은 것: ${searched.join(', ')}. 문제 ${problems.length}개`);
  process.exit(problems.length ? 1 : 0);
}
