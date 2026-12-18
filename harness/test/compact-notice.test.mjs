// 컴팩션 알림 훅(소유자 결정 8-20): setup이 SessionStart(compact) 훅을 넣고, 알림에 보존 노트·기록 문서 경로와 보고 형식이 있다.
// 결정 8-78: Node 구현(noticeText)을 지우고 진입 파일을 거쳐 실행 파일(Rust)이 낸 출력을 본다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { skipNoNative } from './helpers/native-exe.mjs';

const script = fileURLToPath(new URL('../compact-notice.mjs', import.meta.url));
const notice = (...args) => execFileSync(process.execPath, [script, ...args], { encoding: 'utf8' });

test('컴팩션 알림: 압축 후 검증, 세 가지 보고, 보존 노트·기록 문서 경로', { skip: skipNoNative }, (t) => {
  const dir = mkdtempSync(`${tmpdir()}/compact-notice-`).replace(/\\/g, '/');
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(`${dir}/harness.json`, JSON.stringify({ issuesClone: 'C:/run/issues', projectName: 'memo' }));
  const out = notice('--config', `${dir}/harness.json`);
  assert.match(out, /압축 후 검증/);
  assert.match(out, /완료 \/ 일부 누락 \/ 복구 실패/);
  assert.match(out, /보존 노트: C:\/run\/issues\/records\/memo-보존\.md/);
  assert.match(out, /기록 문서: C:\/run\/issues\/records\/memo\.md/);
});

test('컴팩션 알림: 설정을 못 읽어도 실패하지 않고 경로 없이 알린다(종료 코드 0)', { skip: skipNoNative }, () => {
  const out = notice('--config', 'C:/없는/harness.json');
  assert.match(out, /컴팩션이 일어났다/);
  assert.doesNotMatch(out, /보존 노트:/);
});
