// jev-review(reportProblems·classifyEvidence)의 시험이 넘기는 "보고서 커밋에 그 파일이 있는가" 확인 함수(결정 8-79).
// 예전에는 run-reviewer.mjs(Node 기준 구현)의 fileCheckerAt을 불렀다. 같은 일을 하는 제품 코드는 Rust(run_reviewer.rs)에 있고, 여기서는 시험 도구일 뿐이다.
// 보고서 커밋에 그 파일이 있는가. 작업 폴더가 git 저장소가 아니거나 커밋이 없으면 null(검사에서 뺀다).
// byName(name): 커밋 안에 그 이름(마지막 조각)의 파일이 있는가. 파일 목록은 한 번만 읽는다. 읽지 못하면 false.
export function fileCheckerAt(git, hash) {
  if (!hash) return null;
  try { git(['cat-file', '-e', `${hash}^{commit}`]); } catch { return null; }
  const exists = (p) => { try { git(['cat-file', '-e', `${hash}:${p}`]); return true; } catch { return false; } };
  let names = null;
  exists.byName = (name) => {
    if (names === null) {
      try { names = new Set(String(git(['ls-tree', '-r', '--name-only', '-z', hash])).split('\0').filter(Boolean).map((f) => f.slice(f.lastIndexOf('/') + 1))); } catch { names = new Set(); }
    }
    return names.has(name);
  };
  return exists;
}
