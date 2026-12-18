// docs/checks/node-removal-inventory.md의 파일 표가 저장소의 harness 아래 JavaScript 파일(시험·시험 자료 제외)과 정확히 같은지 본다(결정 8-77).
// 파일을 더하거나 지우면 그 표(분류와 이유)를 같이 고쳐야 통과한다. 진입 파일이 실행 파일 없이 Node로 도는 길을 몰래 되살리는 일을 막는 그물이기도 하다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const doc = readFileSync(join(repo, 'docs', 'checks', 'node-removal-inventory.md'), 'utf8').replace(/\r\n/g, '\n');
const CLASSES = new Set(['진입', '진입+기준', '기준', '연결', '시험 도구', 'Pi']);

function tableRows() {
  const start = doc.indexOf('<!-- inventory:start -->');
  const end = doc.indexOf('<!-- inventory:end -->');
  assert.ok(start >= 0 && end > start, '표 표지(inventory:start/end)가 없다');
  return doc.slice(start, end).split('\n').filter((l) => /^\| `harness\//.test(l)).map((l) => {
    const [, file, cls, why] = l.split('|').map((c) => c.trim());
    return { file: file.replace(/`/g, ''), cls, why };
  });
}

const tracked = () => execFileSync('git', ['ls-files', 'harness'], { cwd: repo, encoding: 'utf8' }).split('\n')
  .filter((f) => /\.(mjs|js|cjs)$/.test(f) && !f.startsWith('harness/test/') && !f.startsWith('harness/fixtures/'));

test('인벤토리 표는 harness 아래 시험 밖 JavaScript 파일과 정확히 같다', () => {
  const have = tableRows().map((r) => r.file).sort();
  const want = tracked().sort();
  assert.deepEqual(have.filter((f) => !want.includes(f)), [], '표에는 있는데 저장소에 없는 파일');
  assert.deepEqual(want.filter((f) => !have.includes(f)), [], '저장소에는 있는데 표에 없는 파일(docs/checks/node-removal-inventory.md에 분류와 이유를 적는다)');
  assert.equal(new Set(have).size, have.length, '표에 같은 파일이 두 번 있다');
});

test('인벤토리 표의 분류는 정해진 여섯 가지이고 이유가 비어 있지 않다', () => {
  for (const r of tableRows()) {
    assert.ok(CLASSES.has(r.cls), `${r.file}: 알 수 없는 분류 "${r.cls}"`);
    assert.ok(r.why.length >= 10, `${r.file}: 이유가 없다`);
  }
});

test('진입 분류 파일에는 Node 실행 본문이 없다: 실행 파일만 부른다(runNative·runNativeGuard 말고 실행 로직이 없어야 한다)', () => {
  for (const r of tableRows().filter((x) => x.cls === '진입')) {
    const src = readFileSync(join(repo, r.file), 'utf8');
    const code = src.split(/\r?\n/).filter((l) => l.trim() && !l.trim().startsWith('//'));
    assert.ok(code.length <= 12, `${r.file}: 진입 파일이 ${code.length}줄이다(얇아야 한다)`);
    assert.match(src, /runNative(Guard)?\(/, `${r.file}: 실행 파일을 부르지 않는다`);
  }
});
