// 설정 화면의 "동시 워커 수". 계산과 기록은 하네스(operator/worker-slots.mjs)가 한다: 앱은 읽고 쓰기만 한다.
// 설정은 실행 폴더의 worker-limit.json(바로 적용, 도는 워커도 다음 확인 때 따른다). operator.local.json은 도는 하달의 보호 대상이라 쓰지 않는다.
import { pathToFileURL } from 'node:url';
import os from 'node:os';

const slots = (harnessDir) => import(pathToFileURL(`${harnessDir}/operator/worker-slots.mjs`).href);

// setting: 'auto' | 1~max. auto: 지금 컴퓨터 상태와 학습한 워커 1개당 비용으로 계산한 한도(running 0 기준).
export async function workerLimitState({ run, harnessDir, sys = os }) {
  const w = await slots(harnessDir);
  const setting = w.readSetting(run);
  const stats = w.learned(run);
  const auto = w.autoLimit({ cores: sys.cpus().length, totalMem: sys.totalmem(), freeMem: sys.freemem(), running: 0, stats });
  return {
    setting, max: w.HARD_MAX, auto,
    effective: setting === 'auto' ? auto : setting,
    learned: { count: stats.count, memGb: Math.round((stats.memBytes / 2 ** 30) * 10) / 10, cpuPct: Math.round(stats.cpuPct) },
    needed: w.MIN_SAMPLES,
  };
}

export async function setWorkerLimit({ run, harnessDir, value }) {
  const w = await slots(harnessDir);
  w.writeSetting(run, value === 'auto' ? 'auto' : Number(value));
}

// 화면에 보일 한 줄. 학습이 모자라면 아직 보수적이라는 것을 알린다.
export function workerLimitText(st) {
  const learn = st.learned.count >= st.needed
    ? `워커 1개당 약 ${st.learned.memGb}GB·CPU ${st.learned.cpuPct}%로 학습(${st.learned.count}회)`
    : `아직 학습 중(${st.learned.count}/${st.needed}회): 처음에는 보수적으로 잡습니다`;
  return st.setting === 'auto'
    ? `자동: 지금은 ${st.auto}개까지. ${learn}`
    : `직접 정함: ${st.setting}개. (자동이었다면 ${st.auto}개. ${learn})`;
}
