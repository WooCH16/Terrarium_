// 시험용 가짜 agy: --version, login --status, usage만 답한다(모델·네트워크 없음). HARNESS_AGY_BIN으로 끼운다.
const argv = process.argv.slice(2);
if (argv.includes('--version')) console.log(process.env.FAKE_AGY_VERSION ?? '1.5.24');
else if (argv[0] === 'login') console.log('Signed in as fake@example.com (Google OAuth).');
else if (argv[0] === 'usage') console.log('Gemini Models\tWeekly Limit Remaining\t94%\t2026-12-08T13:19:19Z\nGemini Models\tFive Hour Limit Remaining\t100%\t2026-12-05T10:01:35Z\nClaude and GPT models\tWeekly Limit Remaining\t100%\t1970-01-01T00:00:00Z');
else process.exit(1);
