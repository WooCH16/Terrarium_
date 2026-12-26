// agy를 부르는 읽기 전용 확인(버전, 한도)도 워커처럼 허용 목록의 환경 변수만 넘긴다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { agyVersion, agyUsage, verifiedVersion, writeVerified } from '../../scripts/parity/oracle/operator/agy-check.mjs';

const FAKE = `
import { writeFileSync, appendFileSync } from 'node:fs';
const E = process.env;
const seen = Object.keys(E).filter((k) => /KEY|TOKEN|SECRET/i.test(k));
appendFileSync(E.FAKE_REC, JSON.stringify({ argv: process.argv.slice(2), keys: seen, hasPath: Boolean(E.PATH ?? E.Path) }) + '\\n');
if (process.argv.includes('--version')) console.log('1.5.24');
else console.log('Gemini Models Weekly Limit Remaining 93%');
`;

function box(t) {
  const root = mkdtempSync(`${tmpdir()}/agy-check-`).replace(/\\/g, '/');
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  const fake = `${root}/fake.mjs`;
  writeFileSync(fake, FAKE);
  writeFileSync(`${root}/rec.jsonl`, '');
  const env = {
    HARNESS_AGY_BIN: fake, FAKE_REC: `${root}/rec.jsonl`, HARNESS_WORKER_PASS_ENV: 'FAKE_*',
    GEMINI_API_KEY: 'g', TYPESAFE_API_KEY: 't', ANTHROPIC_API_KEY: 'a', GITHUB_TOKEN: 'h',
  };
  const seen = () => readFileSync(`${root}/rec.jsonl`, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  return { env, seen };
}

test('확인 항목이 바뀌기 전의 기록은 확인한 것으로 보지 않는다', (t) => {
  const run = mkdtempSync(`${tmpdir()}/agy-record-`).replace(/\\/g, '/');
  t.after(() => rmSync(run, { recursive: true, force: true }));
  writeFileSync(`${run}/agy-verified.json`, JSON.stringify({ version: '1.5.25', at: '2026-12-05T00:00:00Z' }));
  assert.equal(verifiedVersion(run), null);
  writeVerified(run, '1.5.25', '2026-12-07T00:00:00Z');
  assert.equal(verifiedVersion(run), '1.5.25');
});

test('버전을 읽는 agy는 키 환경 변수를 받지 않는다', (t) => {
  const s = box(t);
  assert.equal(agyVersion(s.env), '1.5.24');
  const [r] = s.seen();
  assert.deepEqual(r.keys, []);
  assert.equal(r.hasPath, true, '실행에 필요한 PATH는 넘긴다');
});

test('한도를 읽는 agy도 키 환경 변수를 받지 않는다', (t) => {
  const s = box(t);
  assert.equal(agyUsage(s.env), 'Weekly 93%');
  const [r] = s.seen();
  assert.deepEqual(r.keys, []);
  assert.equal(r.hasPath, true);
});
