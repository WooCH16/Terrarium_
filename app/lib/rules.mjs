// 앱을 업데이트해도 실행 폴더에 복사한 규칙(CLAUDE.md, .claude/, harness.json)은 옛것이다. 다른지 보고, 누르면 갱신한다.
// 판단과 쓰기는 setup.mjs --refresh가 한다. 다른 하네스 폴더를 쓰는 실행 폴더(터미널에서 만든 것)는 건드리지 않는다.
// exec(bin, args, opts) → { status, stdout, stderr, error? }.
import { readFileSync } from 'node:fs';

const fwd = (p) => String(p).replace(/\\/g, '/');
const setup = (harnessDir, run, flags, exec) => exec('node', [`${harnessDir}/setup.mjs`, '--run', run, '--refresh', ...flags], { timeout: 60000 });
const why = (r) => String(r.stderr || r.error || r.stdout || '').trim().slice(-300);

// { state: 'current' | 'outdated' | 'other' | 'unknown', run, files }
export async function checkRules({ run, harnessDir, exec }) {
  const none = (state) => ({ state, run, files: [] });
  let theirs;
  try { theirs = fwd(JSON.parse(readFileSync(`${run}/harness.json`, 'utf8')).harnessDir); } catch { return none('unknown'); }
  if (theirs !== fwd(harnessDir)) return none('other');
  const r = await setup(harnessDir, run, ['--check'], exec);
  if (r.status !== 0) return none('unknown');
  try {
    const files = JSON.parse(r.stdout.trim().split(/\r?\n/).at(-1)).changed;
    return { state: files.length ? 'outdated' : 'current', run, files };
  } catch { return none('unknown'); }
}

// { ok: true, files, backup } | { ok: false, error }
export async function applyRules({ run, harnessDir, exec }) {
  const now = await checkRules({ run, harnessDir, exec });
  if (now.state === 'current') return { ok: true, files: [], backup: null };
  if (now.state !== 'outdated') return { ok: false, error: '이 실행 폴더의 규칙은 앱에서 갱신하지 않습니다.' };
  const r = await setup(harnessDir, run, ['--backup', '--no-workflows'], exec);
  if (r.status !== 0) return { ok: false, error: `규칙을 갱신하지 못했습니다: ${why(r)}` };
  return { ok: true, files: now.files, backup: r.stdout.match(/^백업: (.+)$/m)?.[1].trim() ?? null };
}
