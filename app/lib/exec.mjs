// 바깥 실행 파일을 비동기로 부른다(동기로 부르면 그동안 창이 "응답 없음"이 된다).
// 결과 { status, stdout, stderr, error?, timedOut? }. 시간 초과로 끝냈으면 timedOut과 error를 준다.
import { spawn } from 'node:child_process';

export const exec = (bin, args, opts = {}) => new Promise((done) => {
  let stdout = '';
  let stderr = '';
  let timedOut = false;
  let child;
  try { child = spawn(bin, args, { windowsHide: true, env: { ...process.env, ...(opts.env ?? {}) }, ...(opts.cwd ? { cwd: opts.cwd } : {}) }); } catch (e) { done({ status: null, stdout, stderr, error: e.message }); return; }
  const ms = opts.timeout ?? 60000;
  const timer = setTimeout(() => { timedOut = true; try { child.kill(); } catch { /* 이미 끝남 */ } }, ms);
  child.stdout.setEncoding('utf8').on('data', (d) => { stdout += d; });
  child.stderr.setEncoding('utf8').on('data', (d) => { stderr += d; });
  child.on('error', (e) => { clearTimeout(timer); done({ status: null, stdout, stderr, error: e.message }); });
  child.on('close', (code) => {
    clearTimeout(timer);
    done(timedOut ? { status: null, stdout, stderr, timedOut, error: `시간 초과(${Math.round(ms / 1000)}초)` } : { status: code, stdout, stderr });
  });
});
