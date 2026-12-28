// 창 시험의 사본에 개발자의 API 키가 따라가지 않는가. 가짜 저장소만 쓴다.
//   node --test rust/shell/test/isolated.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { isolatedApp, PARTS } from './isolated.mjs';

test('사본에는 .env가 없고, 넘기는 환경 변수에는 API 키가 없다', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'terrarium-isolated-'));
  try {
    const from = join(tmp, 'from');
    const put = (file, text = 'x') => { mkdirSync(dirname(join(from, file)), { recursive: true }); writeFileSync(join(from, file), text); };
    for (const part of PARTS) put(/\.json$/.test(part) ? part : `${part}/keep.txt`);
    for (const file of ['.env', 'app/.env', 'harness/.env', 'harness/.env.local', 'harness/test/a.mjs']) put(file, 'OPENCODE_API_KEY=fake');
    put('harness/operator/operator.config.json', JSON.stringify({ runners: { claude: {}, opencode: { secretEnv: ['OPENCODE_API_KEY'] } } }));
    const to = join(tmp, 'to');
    const made = isolatedApp(from, to, { Path: 'p', OPENCODE_API_KEY: 'fake', Typesafe_Api_Key: 'fake' });
    assert.deepEqual(made.env, { Path: 'p' });
    assert.equal(made.harnessDir, join(to, 'harness').replace(/\\/g, '/'));
    for (const file of ['.env', 'app/.env', 'harness/.env', 'harness/.env.local', 'harness/test']) assert.ok(!existsSync(join(to, file)), file);
    for (const part of PARTS) assert.ok(existsSync(join(to, part)), part);
  } finally { rmSync(tmp, { recursive: true, force: true }); }
});
