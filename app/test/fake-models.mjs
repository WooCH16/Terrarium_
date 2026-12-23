// 시험용 가짜 claude·pi: 로그인 상태와 모델 목록, 짧은 요청에만 답한다(모델·네트워크 없음). HARNESS_CLAUDE_BIN·HARNESS_PI_BIN으로 끼운다.
const argv = process.argv.slice(2);
if (argv[0] === 'auth') console.log('{"loggedIn":true}');
else if (argv[0] === '--list-models') console.log('provider  model  context\nmeta  muse-ember-1.0  1.0M\nmeta  muse-spark-1.3  1.0M\nmeta  muse-spark-1.3-contributor  1.0M');
else if (argv.at(-1) === 'Reply with OK.' && argv.join(' ').includes('contributor')) { console.error('Error (404): model_not_found'); process.exit(1); }
else console.log('OK');
