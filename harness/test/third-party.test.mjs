// 외부 스킬(harness/third-party/skills): 원본 그대로인지(해시), 원본 LICENSE가 옆에 있는지, 고지 파일에 올라 있는지, setup이 LICENSE까지 설치하는지 확인한다.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { skipNoNative } from './helpers/native-exe.mjs';

const harnessDir = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = join(harnessDir, 'third-party/skills');
const notices = readFileSync(join(harnessDir, '..', 'THIRD_PARTY_NOTICES.md'), 'utf8');
const lf = (p) => readFileSync(p, 'utf8').replace(/\r\n/g, '\n');
const sha = (s) => createHash('sha256').update(s).digest('hex');
const names = readdirSync(dir).filter((n) => statSync(join(dir, n)).isDirectory()).sort();
const files = (n) => readdirSync(join(dir, n), { recursive: true }).map((p) => p.replaceAll('\\', '/')).filter((p) => statSync(join(dir, n, p)).isFile()).sort();

test('외부 스킬: 정해 둔 목록이고 카파시는 없다', () => {
  assert.deepEqual(names, ['ponytail', 'systematic-debugging', 'task-observer', 'test-driven-development', 'verification-before-completion']);
});

test('외부 스킬: 스킬마다 SKILL.md와 원본 LICENSE가 있고, 고지 파일에 이름·라이선스가 올라 있다', () => {
  for (const n of names) {
    assert.ok(existsSync(join(dir, n, 'SKILL.md')), `${n}: SKILL.md`);
    assert.ok(existsSync(join(dir, n, 'LICENSE')), `${n}: LICENSE`);
    const lic = lf(join(dir, n, 'LICENSE'));
    const kind = n === 'task-observer' ? 'CC-BY-4.0' : 'MIT';
    assert.match(lic, n === 'task-observer' ? /Attribution 4\.0 International/ : /^MIT License/, `${n}: LICENSE 종류`);
    const row = notices.split('\n').find((l) => l.startsWith(`| \`${n}\` |`));
    assert.ok(row, `${n}: THIRD_PARTY_NOTICES.md에 줄이 없다`);
    assert.ok(row.includes(` ${kind} `), `${n}: 고지 파일의 라이선스`);
    assert.match(row, /github\.com\/.+commit `[0-9a-f]{40}`/, `${n}: 원본 주소와 커밋`);
    assert.ok(row.trimEnd().endsWith('| No |'), `${n}: 수정하지 않았다고 적혀 있다`);
  }
});

test('외부 스킬: 원본에서 한 글자도 바뀌지 않았다(hashes.json은 줄바꿈을 LF로 맞춘 SHA-256)', () => {
  const want = JSON.parse(readFileSync(join(harnessDir, 'third-party/hashes.json'), 'utf8'));
  const got = {};
  for (const n of names) for (const f of files(n)) got[`${n}/${f}`] = sha(lf(join(dir, n, f)));
  assert.deepEqual(got, want, '원본을 고쳤으면 새 원본에서 다시 받아 hashes.json과 THIRD_PARTY_NOTICES.md를 함께 바꾼다');
});

test('외부 스킬: setup이 LICENSE를 포함한 모든 파일을 원본 그대로 코디네이터 프로젝트 스킬로 설치한다', { skip: skipNoNative }, () => {
  const run = join(mkdtempSync(join(tmpdir(), 'third-party-')), 'run');
  const r = spawnSync(process.execPath, [join(harnessDir, 'setup.mjs'), '--run', run, '--repo', 'owner/harness-issues', '--no-clone'], { encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  for (const n of names) for (const f of files(n)) {
    const out = join(run, '.claude/skills', n, f);
    assert.ok(existsSync(out), `${n}/${f}`);
    assert.equal(lf(out), lf(join(dir, n, f)), `${n}/${f}: 설치본이 원본과 같다`);
  }
});