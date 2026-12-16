// 가짜 gh: 호출을 기록하고 이슈 JSON을 돌려준다(네트워크 없음). 만들어진 라벨은 FAKE_GH_LOG 옆 파일에 기억해 label list로 돌려준다.
import { appendFileSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
const args = process.argv.slice(2);
appendFileSync(process.env.FAKE_GH_LOG, JSON.stringify(args.slice(0, 3).join(' ') + (args.includes('--json') ? ' --json ' + args[args.indexOf('--json') + 1] : '')) + '\n');
const labelFile = `${process.env.FAKE_GH_LOG}.labels`;
const issue = { number: 1, title: '시험 이슈', url: 'https://example.test/issues/1', state: 'OPEN', createdAt: '2026-12-15T00:00:00Z', updatedAt: '2026-12-15T00:00:00Z', author: { login: 'x' },
  body: '## 담당 팀\n- 담당 팀: dev\n\n## 의존하는 이슈\n없음\n', labels: process.env.FAKE_GH_NEW_ISSUES === '1' ? [] : [{ name: '리뷰대기' }], comments: [] };
if (args[0] === 'issue' && args[1] === 'view') { process.stdout.write(JSON.stringify(issue)); }
else if (args[0] === 'label' && args[1] === 'create') {
  const v = (f) => args[args.indexOf(f) + 1];
  const have = existsSync(labelFile) ? JSON.parse(readFileSync(labelFile, 'utf8')) : {};
  have[args[2]] = { name: args[2], color: v('--color').toLowerCase(), description: v('--description') };
  writeFileSync(labelFile, JSON.stringify(have));
} else if (args[0] === 'label' && args[1] === 'list') process.stdout.write(JSON.stringify(Object.values(existsSync(labelFile) ? JSON.parse(readFileSync(labelFile, 'utf8')) : {})));
else if (args[0] === 'issue') { /* edit: 출력 없음 */ }
else if (args[0] === 'api' && args[1] === 'graphql') {
  const q = args.find((a) => a.startsWith('query=')) ?? '';
  const data = {};
  for (const m of q.matchAll(/i(\d+):issue/g)) {
    data[`i${m[1]}`] = { number: Number(m[1]), title: issue.title, state: issue.state, body: issue.body, url: `https://example.test/issues/${m[1]}`,
      labels: { pageInfo: { hasNextPage: false }, nodes: issue.labels }, comments: { pageInfo: { hasNextPage: false }, nodes: [] } };
  }
  data.labels = { pageInfo: { hasNextPage: false }, nodes: Object.values(existsSync(labelFile) ? JSON.parse(readFileSync(labelFile, 'utf8')) : {}) };
  process.stdout.write(JSON.stringify({ data: { repository: data } }));
} else if (args[0] === 'api') process.stdout.write('[]');
else process.stdout.write('{}');
