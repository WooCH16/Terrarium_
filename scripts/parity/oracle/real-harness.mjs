// 시험 기준 구현은 scripts/parity/oracle/에 있지만 읽어야 하는 설정·지침·스크립트는 실제 하네스 폴더(harness/)에 있다.
// 옮기기 전에는 모듈 옆(import.meta.url 기준)에서 읽던 것을 여기서 harness/ 기준으로 푼다.
import { fileURLToPath } from 'node:url';

export const HARNESS_URL = new URL('../../../harness/', import.meta.url); // harness/ (끝에 / 있음)
export const harnessUrl = (rel) => new URL(rel, HARNESS_URL);
export const harnessPath = (rel) => fileURLToPath(harnessUrl(rel));
