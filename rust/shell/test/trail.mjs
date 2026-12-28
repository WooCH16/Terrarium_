// 화면 시험이 실패했을 때 누른 자리와 직전에 있었던 일을 남긴다(문제 기록 84, 88: 누른 자리를 보지 않고 까닭을 짐작했다).
// 통과하는 길에는 화면을 더 부르지 않는다: 누를 때는 시각만 적고, 묻는 것은 실패한 뒤다.

// 화면 안에서 실제로 받은 입력. 앱의 동작에 끼어들지 않게 듣기만 한다.
const LISTEN = `(() => {
  if (window.__trail) return;
  const seen = window.__trail = [];
  const name = window.__trailName = (hit, e = hit?.closest?.('button,[role=button],a,input,select,textarea,dialog') ?? hit) => !e?.tagName ? String(e?.nodeName) : e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + [...e.classList].slice(0, 3).map((c) => '.' + c).join('') + (e.getAttribute('aria-label') ? '[' + e.getAttribute('aria-label') + ']' : '') + ' "' + (e.textContent || '').trim().replace(/\\s+/g, ' ').slice(0, 30) + '"';
  for (const type of ['pointerdown', 'pointerup', 'click', 'dblclick', 'resize']) addEventListener(type, (e) => { seen.push({ at: Date.now(), type, x: Math.round(e.clientX ?? innerWidth), y: Math.round(e.clientY ?? innerHeight), on: type === 'resize' ? '창' : name(e.target) }); if (seen.length > 40) seen.shift(); }, { capture: true, passive: true });
})()`;

export async function trail(send, js) {
  await send('Page.addScriptToEvaluateOnNewDocument', { source: LISTEN });
  await js(LISTEN);
  const pressed = [];
  return {
    /** 시험이 누르기 직전에 부른다. */
    press: (x, y) => { pressed.push({ at: Date.now(), x: Math.round(x), y: Math.round(y) }); if (pressed.length > 5) pressed.shift(); },
    /** 실패한 순간의 기록. 부르는 즉시 화면에 물으므로 뒤의 동작보다 먼저 답이 정해진다. */
    async report() {
      const now = Date.now(), ago = (t) => `${((now - t) / 1000).toFixed(2)}초 전`;
      const last = pressed.at(-1);
      const page = await js(`(() => { const p = ${JSON.stringify(last ?? null)}; return { w: innerWidth, h: innerHeight, here: p && window.__trailName(document.elementFromPoint(p.x, p.y)), seen: (window.__trail || []).slice(-8), logs: (window.__terrariumDebug ? window.__terrariumDebug().logs || [] : []).slice(-3) }; })()`);
      const outside = last && (last.x < 0 || last.y < 0 || last.x >= page.w || last.y >= page.h);
      return [
        last ? `마지막으로 누른 자리 (${last.x}, ${last.y}), ${ago(last.at)}. 지금 그 자리: ${outside ? `화면 밖(화면 ${page.w}x${page.h})` : page.here}` : '누른 적 없음',
        ...page.seen.map((e) => `${ago(e.at)} ${e.type} (${e.x}, ${e.y}) ${e.on}`),
        ...(page.logs.length ? [`앱의 마지막 기록: ${page.logs.join(' / ')}`] : []),
      ];
    },
  };
}

/** check가 실패했을 때 부른다. 기록을 찍고 결과에 붙인다. 화면이 죽었으면 3초 뒤 넘어간다. */
export function explain(where, result) {
  if (!where) return Promise.resolve();
  const late = new Promise((ok) => setTimeout(ok, 3000, ['화면이 답하지 않아 기록을 남기지 못함']).unref());
  return Promise.race([where.report().catch((e) => [`기록을 남기지 못함: ${e.message}`]), late]).then((lines) => {
    result.trail = lines;
    console.log(lines.map((l) => `     ${result.name.slice(0, 24)} | ${l}`).join('\n'));
  });
}
