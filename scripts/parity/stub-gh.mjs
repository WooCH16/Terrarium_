// 대조용 가짜 gh: STUB_SPEC의 stdout·stderr·종료 코드를 내고 받은 인자를 STUB_LOG에 적는다.
import { appendFileSync } from 'node:fs';

const spec = JSON.parse(process.env.STUB_SPEC ?? '{}');
if (process.env.STUB_LOG) appendFileSync(process.env.STUB_LOG, `${JSON.stringify(process.argv.slice(2))}\n`);
process.stdout.write(spec.stdout ?? '');
process.stderr.write(spec.stderr ?? '');
process.exitCode = spec.code ?? 0;
