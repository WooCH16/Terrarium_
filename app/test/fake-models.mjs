// 시험용 가짜 claude·pi: 로그인 상태와 모델 목록, 짧은 요청에만 답한다(모델·네트워크 없음). HARNESS_CLAUDE_BIN·HARNESS_PI_BIN으로 끼운다.
import { existsSync } from 'node:fs';
const argv = process.argv.slice(2);
// FAKE_SIGNED_OUT이 가리키는 파일이 있는 동안에는 로그인하지 않은 것으로 답한다
if (argv[0] === 'auth') console.log(existsSync(process.env.FAKE_SIGNED_OUT ?? '') ? '{"loggedIn":false}' : '{"loggedIn":true,"email":"fake@example.com"}');
// 키가 없는 회사의 모델은 숨긴다(Pi와 같게)
else if (argv[0] === '--list-models') console.log(`provider  model  context\nmeta  muse-ember-1.0  1.0M\nmeta  muse-spark-1.3  1.0M\nmeta  muse-spark-1.3-contributor  1.0M${process.env.OPENCODE_API_KEY ? '\nopencode-go  deepseek-v4.1-flash  1M\nopencode-go  glm-5.3  1M\nopencode-go  kimi-k3  1.0M\nopencode-go  kimi-k3.1-pro  1.0M' : ''}`);
else if (argv.at(-1) === 'Reply with OK.' && argv.join(' ').includes('contributor')) { console.error('Error (404): model_not_found'); process.exit(1); }
else console.log('OK');
