// 가짜 gh: 호출을 기록하고 이슈 JSON을 돌려준다(네트워크 없음).
import { appendFileSync } from 'node:fs';
const args = process.argv.slice(2);
appendFileSync(process.env.FAKE_GH_LOG, JSON.stringify(args.slice(0, 3).join(' ') + (args.includes('--json') ? ' --json ' + args[args.indexOf('--json') + 1] : '')) + '\n');
const issue = { number: 1, title: '시험 이슈', url: 'https://example.test/issues/1', state: 'OPEN', createdAt: '2026-12-15T00:00:00Z', updatedAt: '2026-12-15T00:00:00Z', author: { login: 'x' },
  body: '## 담당 팀\n- 담당 팀: dev\n\n## 의존하는 이슈\n없음\n', labels: [{ name: '리뷰대기' }], comments: [] };
if (args[0] === 'issue' && args[1] === 'view') { process.stdout.write(JSON.stringify(issue)); }
else if (args[0] === 'label' || args[0] === 'issue') { /* create/edit: 출력 없음 */ }
else if (args[0] === 'api') process.stdout.write('[]');
else process.stdout.write('{}');
