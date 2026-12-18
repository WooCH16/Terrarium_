// 세션 프로세스를 감독자(job-run, rust/src/bin/job_run.rs) 안에서 띄우는 연결. 알려진 한계 8번용이다:
// 감독자를 켜면 오퍼레이터 세션이 끝나거나 하네스가 죽을 때 그 세션이 남긴 분리된 워커까지 운영체제 Job 개체로 한꺼번에 끝낸다.
// 호환을 위해 기본은 꺼져 있다. 환경 변수 HARNESS_JOB_BIN이 이미 있는 실행 파일을 가리킬 때만 켠다(없는 파일이면 그대로 직접 띄운다).
import { existsSync } from 'node:fs';

// 훅 명령과 같은 기준: 셸에서 풀리는 문자가 든 경로는 쓰지 않는다.
const UNSAFE = /["`$%]|[\p{Cc}\p{Zl}\p{Zp}]/u;

export function jobBinFromEnv(env = process.env) {
  const bin = env.HARNESS_JOB_BIN;
  return typeof bin === 'string' && bin !== '' && !UNSAFE.test(bin) && existsSync(bin) ? bin : null;
}

// { bin, args }를 받아 감독자로 감싼 { bin, args }를 돌려준다. 꺼져 있으면 그대로.
export function wrapWithJob(bin, args, { env = process.env, parentPid = process.pid } = {}) {
  const job = jobBinFromEnv(env);
  return job ? { bin: job, args: ['--parent', String(parentPid), '--', bin, ...args] } : { bin, args };
}
