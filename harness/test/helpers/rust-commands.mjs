// 명령 시험 도우미: 옮긴 명령의 main을 Rust 시험 실행 파일(cmd-replay)로 부른다(결정 8-79).
// 예전에는 Node 기준 구현의 main을 불러 모듈 로드 훅(scripts/parity/rust-main-hooks.mjs)이 Rust로 바꿔 끼웠다.
// 기준 구현을 지운 시험은 이 도우미로 곧바로 부른다. 인자·환경·주입한 가짜 함수는 예전 main과 같은 모양이다.
// 실행 파일: TERRARIUM_PARITY_EXE(scripts/parity/command-tests.mjs가 정한다) 또는 rust/target/release/cmd-replay.exe.
// 없으면 시험을 건너뛴다(ubuntu harness-unit). command-tests.mjs는 실행 파일 없이는 돌지 않고(종료 코드 2) 명령마다 호출이 한 번 이상이어야 통과하므로,
// 건너뛰어서 초록이 되는 일은 그쪽(CI의 rust (commands-1)·(commands-2))에서 막힌다.
import { existsSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { bridgeMain } from '../../../scripts/parity/rust-bridge.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const fallback = join(repo, 'rust', 'target', 'release', process.platform === 'win32' ? 'cmd-replay.exe' : 'cmd-replay');
const exe = process.env.TERRARIUM_PARITY_EXE || (existsSync(fallback) ? fallback : '');
if (exe) process.env.TERRARIUM_PARITY_EXE = exe;

// 실행 파일이 없을 때의 건너뜀 사유(있으면 false). test(name, { skip: skipNoRustCmd }, fn)
// TERRARIUM_REQUIRE_EXE=1(윈도우 CI)이면 없어도 건너뛰지 않고 실패한다
export const skipNoRustCmd = exe || process.env.TERRARIUM_REQUIRE_EXE === '1' ? false : 'cmd-replay 실행 파일이 없어 건너뜀';

// 명령 이름 → (argv, env, deps) => 종료 코드. 이름은 scripts/parity/command-tests.mjs의 PORTED 키와 같다.
export const rustMain = (command) => (argv, env = process.env, deps = {}) => bridgeMain(command, argv, env, deps);
