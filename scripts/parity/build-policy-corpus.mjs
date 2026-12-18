// 기록 폴더(record-register.mjs가 쓴 <pid>.jsonl들)를 하나의 코퍼스로 모은다: 개인 경로를 가짜 경로로 바꾸고 같은 판정을 한 번만 남긴다.
//   node scripts/parity/build-policy-corpus.mjs <기록 폴더> <출력 jsonl>
// 한 줄 = { id, input, config, deps: { visibility, readFile, realpath }, result | error }
// 경로 치환은 입력·설정·의존 응답·결과(거부 사유 속의 경로 포함)에 같은 규칙으로 해서, 판정이 달라지지 않게 한다.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { homedir, tmpdir, userInfo } from 'node:os';
import { createHash } from 'node:crypto';

export function makeSanitizer({ tmp = tmpdir(), home = homedir(), user = userInfo().username } = {}) {
  const FAKE_TMP = 'C:/corpus/tmp';
  const FAKE_HOME = 'C:/Users/tester';
  const variants = (p) => {
    const fwd = p.replace(/\\/g, '/');
    const back = p.replace(/\//g, '\\');
    // 원문(역슬래시 하나)과 JSON 이스케이프(역슬래시 둘), 슬래시 모양, 대소문자 무시
    return [back.replace(/\\/g, '\\\\'), back, fwd];
  };
  const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const rules = [];
  const add = (from, to) => {
    for (const v of variants(from)) {
      const back = v.includes('\\');
      const toV = back ? to.replace(/\//g, v.includes('\\\\') ? '\\\\' : '\\') : to;
      // 정책은 경로를 소문자로 바꿔 의존을 부르기도 하므로, 원문이 전부 소문자면 가짜 경로도 소문자로 쓴다.
      rules.push([new RegExp(esc(v), 'gi'), (m) => (m === m.toLowerCase() ? toV.toLowerCase() : toV)]);
    }
  };
  add(tmp, FAKE_TMP); // 더 긴 것(임시 폴더, 홈 아래)을 먼저 바꾼다
  add(home, FAKE_HOME);
  const userRe = new RegExp(`(?<![A-Za-z0-9])${esc(user)}(?![A-Za-z0-9])`, 'gi');
  return (text) => {
    let out = text;
    for (const [re, to] of rules) out = out.replace(re, to);
    return out.replace(userRe, 'tester');
  };
}

export function buildCorpus(recordDir, sanitize = makeSanitizer()) {
  const seen = new Map();
  let raw = 0;
  for (const f of readdirSync(recordDir).filter((n) => n.endsWith('.jsonl')).sort()) {
    for (const line of readFileSync(join(recordDir, f), 'utf8').split('\n')) {
      if (!line.trim()) continue;
      raw++;
      const e = JSON.parse(sanitize(line));
      const key = JSON.stringify([e.input, e.config, e.deps]);
      const id = createHash('sha256').update(key).digest('hex').slice(0, 12);
      const prev = seen.get(id);
      const outcome = JSON.stringify([e.result, e.error]);
      if (prev && prev.outcome !== outcome) throw new Error(`같은 입력이 다른 결과를 냈다(id ${id}). 판정이 결정적이지 않다.`);
      if (!prev) seen.set(id, { outcome, entry: { id, ...e } });
    }
  }
  return { raw, entries: [...seen.values()].map((v) => v.entry).sort((a, b) => (a.id < b.id ? -1 : 1)) };
}

if (process.argv[1] && import.meta.url.endsWith(process.argv[1].replace(/\\/g, '/').split('/').pop())) {
  const [dir, out] = process.argv.slice(2);
  if (!dir || !out) { process.stderr.write('쓰임: node scripts/parity/build-policy-corpus.mjs <기록 폴더> <출력 jsonl>\n'); process.exit(2); }
  const { raw, entries } = buildCorpus(dir);
  writeFileSync(out, entries.map((e) => JSON.stringify(e)).join('\n') + '\n');
  const denied = entries.filter((e) => e.result && e.result.allow === false).length;
  process.stdout.write(`기록 ${raw}건 → 서로 다른 판정 ${entries.length}건(허용 ${entries.filter((e) => e.result?.allow).length}, 거부 ${denied}, 오류 ${entries.filter((e) => e.error !== undefined).length}) → ${out}\n`);
}
