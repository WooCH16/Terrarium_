// 대조 도구(scripts/parity)가 조용히 틀린 결과를 내지 않는지 본다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { classify } from '../../scripts/parity/test-map.mjs';

const parity = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'scripts', 'parity');

test('freeze-golden: --only 뒤에 이름이 없으면 아무것도 다시 쓰지 않고 멈춘다', () => {
  // 시간 제한은 옛 동작(모두 다시 만들기)이 파일을 쓰기 전에 끊으려는 것이다
  const r = spawnSync(process.execPath, [join(parity, 'freeze-golden.mjs'), '--only'], { encoding: 'utf8', timeout: 2000 });
  assert.equal(r.status, 1, r.stderr);
  assert.match(r.stderr, /--only/);
});

test('기록 훅은 지금 자리의 policy.mjs를 감싸 판정을 남긴다', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'record-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const url = (...p) => pathToFileURL(join(parity, ...p)).href;
  writeFileSync(join(dir, 'call.mjs'), `import { decide } from ${JSON.stringify(url('oracle', 'policy.mjs'))};\ntry { decide({ tool_name: 'Read' }, {}, {}); } catch { /* 판정 내용은 보지 않는다 */ }\n`);
  const r = spawnSync(process.execPath, ['--import', url('record-register.mjs'), join(dir, 'call.mjs')], { encoding: 'utf8', env: { ...process.env, PARITY_RECORD_DIR: join(dir, 'out') } });
  assert.equal(r.status, 0, r.stderr);
  const [file] = readdirSync(join(dir, 'out'));
  assert.equal(JSON.parse(readFileSync(join(dir, 'out', file), 'utf8')).input.tool_name, 'Read');
});

test('시험 분류: 기준 구현 자리의 정책을 부르는 시험은 판정이다', () => {
  for (const from of ['../../scripts/parity/oracle/policy.mjs', '../../scripts/parity/oracle/operator/profiles.mjs']) assert.equal(classify('harness/test', 'x.test.mjs', `import { a } from '${from}';`), '판정', from);
  assert.equal(classify('harness/test', 'x.test.mjs', "import { a } from '../../scripts/parity/oracle/operator/jev.mjs';"), '함수');
});
