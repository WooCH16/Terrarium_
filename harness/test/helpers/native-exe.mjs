// 하네스 실행 파일(harness/bin/terrarium-harness.exe, Rust)이 있어야 도는 시험을 표시한다(결정 8-77).
// 진입 파일(node <하네스>/…mjs)은 실행 파일이 없으면 Node로 돌지 않고 닫히므로, 진입 파일을 자식 프로세스로 띄우는 시험은 실행 파일이 있어야 한다.
// 실행 파일은 윈도우에서만 만들 수 있어 ubuntu CI에서는 이 시험들이 건너뛴다. 윈도우 CI의 harness 갈래가 실행 파일을 만든 뒤 전부 돌린다.
//   test('이름', { skip: skipNoNative }, () => { … })      시험 하나만 표시할 때. node scripts/build-native.mjs로 만들면 로컬에서도 돈다
//   import { nativeTest as test } from './helpers/native-exe.mjs'   파일의 모든 시험이 실행 파일을 필요로 할 때(node:test의 test 대신)
import { test as nodeTest } from 'node:test';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

export const nativeExe = fileURLToPath(new URL('../../bin/terrarium-harness.exe', import.meta.url));
export const hasNative = existsSync(nativeExe);
// TERRARIUM_REQUIRE_EXE=1(윈도우 CI)이면 없어도 건너뛰지 않는다: 조용히 빠지는 대신 시험이 실패한다
export const skipNoNative = hasNative || process.env.TERRARIUM_REQUIRE_EXE === '1' ? false : '하네스 실행 파일(harness/bin) 없음: 윈도우 CI의 harness 갈래나 node scripts/build-native.mjs 뒤에 돈다';

// test(name, fn) · test(name, options, fn) 어느 모양이든 받아 실행 파일이 없으면 건너뛴다. 시험이 자기 skip을 주면 그것을 따른다.
export function nativeTest(name, a, b) {
  const [options, fn] = typeof a === 'function' ? [{}, a] : [a ?? {}, b];
  return nodeTest(name, { ...options, skip: options.skip ?? skipNoNative }, fn);
}
// 파일이 test.after(…)처럼 node:test의 test에 붙은 함수도 쓰므로 그대로 이어 준다
for (const k of ['after', 'before', 'afterEach', 'beforeEach', 'only', 'skip', 'todo', 'describe', 'it']) if (k in nodeTest) nativeTest[k] = nodeTest[k];
