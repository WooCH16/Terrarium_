// 배포 파일에 넣는 Rust 라이브러리 고지(rust/THIRD_PARTY_LICENSES.txt)가 낡지 않았는지. 글만 읽어 cargo 없이 돈다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { LOCKS, lockHash } from '../../scripts/rust-licenses.mjs';

const repo = fileURLToPath(new URL('../../', import.meta.url));
const read = (path) => readFileSync(join(repo, path), 'utf8');

test('Rust 라이브러리 고지는 지금의 Cargo.lock으로 만든 것이고 배포 폴더에 들어간다', () => {
  const text = read('rust/THIRD_PARTY_LICENSES.txt');
  for (const lock of LOCKS) assert.ok(text.includes(`${lock} sha256 ${lockHash(join(repo, lock))}`), `${lock}이 바뀌었습니다: node scripts/rust-licenses.mjs`);
  for (const part of ['WebView2Loader.dll', 'MinGW-w64', 'Rust 표준 라이브러리']) assert.ok(text.includes(part), part);
  assert.match(read('scripts/build-shell.mjs'), /THIRD_PARTY_LICENSES\.txt/);
});
