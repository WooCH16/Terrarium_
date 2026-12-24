// 코드 서명 준비(docs/plans/plan-code-signing.md): 서명 뒤 해시 맞추기와, 워크플로·SignPath 설정·문서가 서로 맞는지 본다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { replaceHash } from '../../scripts/seal-release.mjs';

const read = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const YML = 'version: 1.2.3\nfiles:\n  - url: A-Setup-1.2.3.exe\n    sha512: old+/==\n    size: 10\npath: A-Setup-1.2.3.exe\nsha512: old+/==\nreleaseDate: \'2026-01-01T00:00:00.000Z\'\n';

test('서명 뒤: latest.yml의 해시 둘과 크기만 바뀐다', () => {
  assert.equal(replaceHash(YML, { size: 25, sha512: 'new$1/==' }), YML.replaceAll('old+/==', () => 'new$1/==').replace('size: 10', 'size: 25'));
});

test('latest.yml의 모양이 다르면 고치지 않고 멈춘다', () => {
  assert.throws(() => replaceHash(YML.replace('    size: 10\n', ''), { size: 1, sha512: 'x' }), /모양이 다릅니다/);
  assert.throws(() => replaceHash('version: 1\n', { size: 1, sha512: 'x' }), /모양이 다릅니다/);
});

test('워크플로: 손으로만 시작하고, 쓰기 권한이 없고, 비밀값을 받는 액션은 커밋으로 고정한다', () => {
  const flow = read('.github/workflows/release-build.yml');
  assert.match(flow, /\non:\n  workflow_dispatch:\n\npermissions:\n  contents: read\n  actions: read/);
  assert.doesNotMatch(flow, /: write|gh release|pull_request|\n  push:/);
  for (const [, ref] of flow.matchAll(/uses: SignPath\/[\w-]+@(\S+)/g)) assert.match(ref, /^[0-9a-f]{40}$/);
  assert.equal(flow.match(/uses: SignPath\//g).length, 2);
  // 서명 → 설치 파일 → 서명 → 해시 맞추기 순서
  const order = ['--prepare stage', 'artifact-configuration-slug: app', '--from stage', 'artifact-configuration-slug: installer', 'seal-release.mjs'].map((s) => flow.indexOf(s));
  assert.ok(order.every((at, i) => at > (order[i - 1] ?? 0)), String(order));
});

test('SignPath 설정: 우리가 만든 실행 파일만 서명하고 제품 이름·버전을 확인한다', () => {
  const { productName } = JSON.parse(read('app/package.json'));
  const [app, installer] = [read('.signpath/app.xml'), read('.signpath/installer.xml')];
  assert.deepEqual([...app.matchAll(/include path="([^"]+)"/g)].map((m) => m[1]), ['Terrarium.exe', 'terrarium-harness.exe']);
  assert.match(installer, new RegExp(`pe-file path="${productName} Setup \\$\\{version\\}\\.exe"`));
  for (const x of [app, installer]) assert.match(x, new RegExp(`product-name="${productName}" product-version="\\$\\{version\\}"`));
});

test('정책 문서: README 두 벌이 "Code signing policy"로 잇고, SignPath가 요구하는 문구가 있다', () => {
  for (const [readme, doc] of [['README.md', 'docs/code-signing-policy.md'], ['README.ko.md', 'docs/code-signing-policy.ko.md']]) {
    assert.match(read(readme), new RegExp(`Code signing policy[^\\n]*\\n[\\s\\S]{0,400}\\(${doc.replaceAll('.', '\\.')}\\)`));
    assert.ok(read(doc).includes('Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)'));
  }
});
