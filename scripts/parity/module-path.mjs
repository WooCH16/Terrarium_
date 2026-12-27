// 하네스 Node 모듈의 실제 위치: 기준 구현은 scripts/parity/oracle/에 있고, 진입 파일은 harness/에 있다.
import { existsSync } from 'node:fs';
import { join } from 'node:path';

export function harnessModule(root, rel) {
  const oracle = join(root, 'scripts', 'parity', 'oracle', rel);
  return existsSync(oracle) ? oracle : join(root, 'harness', rel);
}
