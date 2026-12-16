// 대조용 가짜 CLI(claude·워커): STUB_SPEC대로 출력하고 끝난다. STUB_LOG에 받은 인자·표준입력·cwd·환경 일부를 적는다.
import { appendFileSync } from 'node:fs';

const spec = JSON.parse(process.env.STUB_SPEC ?? '{}');
let input = '';
process.stdin.setEncoding('utf8');
process.stdin.on('data', (c) => { input += c; });
process.stdin.on('end', async () => {
  if (process.env.STUB_LOG) {
    const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => /^(HARNESS_(REQUIRE_ROLE|RUN_DIR)|GIT_(AUTHOR|COMMITTER)_|CLAUDE_CODE_MAX)/.test(k)).sort());
    appendFileSync(process.env.STUB_LOG, `${JSON.stringify({ argv: process.argv.slice(2), input, cwd: process.cwd(), env })}\n`);
  }
  for (const c of spec.chunks ?? []) { process.stdout.write(Buffer.from(c, 'base64')); await new Promise((r) => setTimeout(r, 5)); }
  process.stderr.write(spec.stderr ?? '');
  if (spec.sleepMs) await new Promise((r) => setTimeout(r, spec.sleepMs));
  process.exitCode = spec.code ?? 0;
});
