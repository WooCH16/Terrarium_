'use strict';
/**
 * 모든 프로젝트 화면. 관제탑(코디네이터 화면) 위에 겹쳐 뜨고, 관제탑과 터미널은 그 아래에서 그대로 산다.
 * 실행 폴더마다 카드 하나를 두고, 고르면 그 폴더의 하달·워커·이슈를 펼친다. 카드를 눌러 보는 것만으로는 실행 폴더가 바뀌지 않는다.
 * 자료는 host.list()가 주는 것만 그린다(rust/src/app/projects.rs). 모양과 상태의 뜻은 docs/app-screen.md에 있다.
 */
(function () {
  const C = { blue: '#6cb6ff', green: '#5fd0b5', yellow: '#f4d58d', red: '#ff8f86', dim: '#a8a59c', soft: '#c9c6bd', coral: '#d97757', off: '#6b6964' };
  const STATE = { ask: ['답 필요', C.yellow], stop: ['정지됨', C.red], run: ['일하는 중', C.green], wait: ['대기 중', C.dim] };
  const ISSUE = { done: ['끝남', C.green], doing: ['하는 중', C.yellow], next: ['기다림', C.dim], ask: ['답 필요', C.yellow], stuck: ['끝내지 못함', C.red], hold: ['멈춤', C.red], none: ['기록 없음', C.dim] };
  const HANDOFF = { run: ['일하는 중', C.dim], done: ['끝남', C.green], ask: ['답을 기다림', C.yellow], stop: ['멈춤', C.red] };
  const TROUBLE = { stopped: '사용자가 멈춘 하달입니다.', died: '하달이 끝을 적지 못하고 도중에 꺼졌습니다.', unreceived: '다른 컴퓨터에 맡긴 결과를 아직 받지 못했습니다. 코디네이터에게 이어 받으라고 하세요.', failed: '오퍼레이터 세션이 실패로 끝났습니다.', worker: '워커가 끝내지 못한 이슈가 있습니다.' };
  const MODEL = { claude: 'Claude', gemini: 'Antigravity', muse: 'Muse', opencode: 'OpenCode' };
  const RANK = ['ask', 'stop', 'run', 'wait'];
  const EVERY_MS = 3000;
  const TITLES_MS = 60000;
  const ICON = {
    folder: 'M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z', down: 'M6 9l6 6 6-6', plus: 'M12 5v14M5 12h14', back: 'M15 6l-6 6 6 6',
    star: 'M12 3v18M3 12h18M5.6 5.6l12.8 12.8M18.4 5.6L5.6 18.4', grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
    enter: 'M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5',
    gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1L7 17M17 7l2.1-2.1'
  };
  const calm = window.matchMedia('(prefers-reduced-motion: reduce)');

  // ---- 상태 ----
  let host = null, root = null, world, wires, fx, ctx;
  let shown = false, list = [], live = false, error = '', loaded = false;
  let pick = null, menu = false, moved = false; // moved: 사용자가 화면을 옮겨서 저절로 맞추지 않는다
  let timer = null, raf = 0, before = 0, reading = false;
  const off = {}, sz = {}, titles = new Map();
  const current = () => list.find((p) => p.path === pick) || null;
  const view = () => pick || 'all';

  // ---- 글 ----
  const esc = (t) => String(t == null ? '' : t).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');
  const svg = (d, s = 14, w = 2) => `<svg width="${s}" height="${s}" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round"><path d="${d}"/></svg>`;
  const badge = ([t, c]) => `<span class="st" style="color:${c}"><i class="dot"></i>${t}</span>`;
  const act = (name, value) => `data-act="${name}"${value === undefined ? '' : ` data-v="${esc(value)}"`}`;
  const button = (text, name, value, { main, icon = '' } = {}) => `<button type="button" class="b${main ? ' main' : ''}" ${act(name, value)}>${icon}${esc(text)}</button>`;
  const of = (p, state) => p.issues.filter((i) => i.state === state);
  const numbers = (issues) => issues.slice(0, 3).map((i) => '#' + i.number).join(', ') + (issues.length > 3 ? ` 외 ${issues.length - 3}개` : '');
  const object = (text) => text + (/[013678]$/.test(text) ? '을' : '를'); // 번호를 우리말로 읽은 받침(일·삼·육·칠·팔·영)
  const color = (p) => (p.state === 'wait' ? C.off : STATE[p.state][1]);
  const edge = (p) => (p.state === 'wait' ? '#3a3935' : STATE[p.state][1] + '88');
  const teamOf = (h) => (h.team ? h.team + ' ' : '') + '오퍼레이터';
  function progress(p) {
    const done = of(p, 'done').length;
    const bar = p.issues.map((i) => `<i style="${i.state === 'next' || i.state === 'none' ? '' : 'background:' + ISSUE[i.state][1]}"></i>`).join('') || '<i></i>';
    return `<span class="prog" role="img" aria-label="이슈 ${p.issues.length}개 중 ${done}개 끝남">${bar}<b>${done}/${p.issues.length}</b></span>`;
  }
  /** 카드의 한 줄: 지금 무슨 일이 있는가 */
  function headline(p) {
    if (p.state === 'ask') return `이슈 ${numbers(of(p, 'ask'))}에 답이 필요합니다`;
    if (p.state === 'stop') { const h = p.handoffs.find((x) => x.state === 'stop'); return h.trouble === 'worker' ? `이슈 ${object(numbers(of(p, 'stuck')))} 끝내지 못했습니다` : TROUBLE[h.trouble].split('.')[0]; }
    if (p.state === 'run') return of(p, 'doing').length ? `이슈 ${numbers(of(p, 'doing'))} 하는 중` : '오퍼레이터가 일하는 중';
    return p.handoffs.length ? '마지막 하달이 끝났습니다' : '하달한 일이 없습니다';
  }
  function since(iso) {
    const min = Math.floor((Date.now() - Date.parse(iso)) / 60000);
    if (!(min >= 0)) return '';
    return min < 1 ? '방금 시작' : min < 60 ? min + '분째' : Math.floor(min / 60) + '시간 ' + (min % 60) + '분째';
  }

  // ---- 창 안 ----
  function picker(p) {
    const rows = list.map((q) => `<button type="button" role="option" aria-selected="${q === p}" ${act('pick', q.path)}><span class="cut">${esc(q.name)}</span>${badge(STATE[q.state])}</button>`).join('');
    return `<div class="picker"><button type="button" class="b" id="pj-picker" ${act('menu')} aria-haspopup="listbox" aria-expanded="${menu}"><span class="dim">${svg(ICON.folder, 16)}</span><span class="cut">${p ? esc(p.name) : '프로젝트 고르기'}</span><span class="dim end">${svg(ICON.down, 14, 2.4)}</span></button>${p ? button('모두 보기', 'all', undefined, { icon: svg(ICON.grid, 15) }) : ''}</div>`
      + (menu ? `<div class="menu" role="listbox" aria-label="프로젝트 고르기">${rows}</div>` : '');
  }
  function overview() {
    const need = list.filter((p) => p.state === 'ask' || p.state === 'stop');
    const title = error ? '프로젝트를 읽지 못했습니다' : !loaded ? '프로젝트를 읽는 중입니다' : !list.length ? '프로젝트가 없습니다' : need.length ? `프로젝트 ${need.length}개를 봐 주세요` : '볼 것이 없습니다';
    const rows = need.map((p) => `<div class="need" style="border-color:${edge(p)}"><span><small style="color:${STATE[p.state][1]}">${esc(p.name)}</small>${esc(headline(p))}</span>${button('자세히 보기', 'pick', p.path, { main: true })}</div>`).join('');
    const empty = error ? `<p>${esc(error)}</p>` : !loaded ? '' : list.length ? '<p>답이 필요하거나 멈춘 프로젝트가 생기면 여기에 먼저 보입니다.</p>' : `<p>새 프로젝트를 만들면 여기에 카드로 보입니다.</p><span>${button('새 프로젝트', 'new', undefined, { main: true, icon: svg(ICON.plus, 15) })}</span>`;
    return `<section class="shell" aria-label="내가 볼 것" style="border-color:#4a4844"><header class="top" data-grab><h2>${title}</h2></header><div class="rows">${rows || empty}</div></section>${list.length ? picker(null) : ''}`;
  }
  function summary(p) {
    const other = list.find((q) => q.current);
    const lines = p.handoffs.filter((h) => h.state === 'stop' && h.trouble).map((h) => `<p><b style="color:${C.red}">${esc(h.name)}</b> ${TROUBLE[h.trouble]}</p>`);
    if (p.state === 'ask') lines.unshift('<p>코디네이터가 정하거나 물어봐야 이어서 할 수 있습니다. 코디네이터 화면에서 답해 주세요.</p>');
    const note = p.current ? (live ? '코디네이터가 켜져 있습니다.' : '지금 고른 프로젝트입니다.')
      : live && other ? `열면 지금 켜진 ${esc(other.name)}의 코디네이터는 닫힙니다. 이미 하달된 일은 끝까지 돕니다.` : '열면 이 프로젝트의 코디네이터가 켜집니다.';
    return `<section class="shell" aria-label="${esc(p.name)}" style="border-color:rgba(217,119,87,.7)"><header class="top" data-grab><span class="who" title="${esc(p.path)}">${p.current && live ? `<span class="coral">${svg(ICON.star, 14, 2.4)}</span>` : ''}<span class="cut">${esc(p.name)}</span></span>${badge(STATE[p.state])}</header><div class="rows"><h2>${esc(headline(p))}</h2>${lines.join('')}</div><footer><span>${note}</span>${button('코디네이터 화면 열기', 'tower', p.path, { main: true, icon: svg(ICON.enter, 15) })}</footer></section>${picker(p)}`;
  }
  function card(p) {
    const teams = p.handoffs.filter((h) => h.state !== 'done').slice(0, 2).map((h) => {
      const w = h.workers.find((x) => x.state !== 'done' && x.state !== 'doing') || h.workers.find((x) => x.state === 'doing');
      return `<span class="cut team"><b style="color:${h.state === 'run' ? C.blue : HANDOFF[h.state][1]}">${esc(h.team || h.name)}</b>&ensp;${w ? `#${w.issue} ${ISSUE[w.state][0]}` : HANDOFF[h.state][0]}</span>`;
    }).join('');
    return `<button type="button" class="shell" ${act('pick', p.path)} title="${esc(p.path)}" aria-label="${esc(p.name)} 고르기, ${STATE[p.state][0]}" style="border-color:${edge(p)}"><span class="top"><span class="who">${p.current && live ? `<span class="coral">${svg(ICON.star, 14, 2.4)}</span>` : ''}<span class="cut">${esc(p.name)}</span></span>${badge(STATE[p.state])}</span><span class="in"><span class="cut strong">${esc(headline(p))}</span>${teams}<span class="foot">${progress(p)}</span></span></button>`;
  }
  function mini(p, me, small) {
    const st = badge(STATE[p.state]);
    return `<button type="button" class="shell mini${me ? ' me' : ''}" ${me ? 'aria-current="true" ' + act('all') : act('pick', p.path)} title="${esc(p.path)}" aria-label="${esc(p.name)} ${me ? '접기' : '고르기'}, ${STATE[p.state][0]}"${me ? '' : ` style="border-color:${edge(p)}"`}>${small ? st : ''}<span class="pair"><b class="cut">${esc(p.name)}</b>${small ? '' : st}</span>${small ? '' : `<span class="cut team">${esc(headline(p))}</span>`}<span class="foot">${progress(p)}</span></button>`;
  }
  const operator = (h, doing = h.workers.filter((w) => w.state === 'doing').length) => `<div class="shell op" data-grab><span class="who"><i class="dot" style="background:${C.blue}"></i>${esc(teamOf(h))}</span><span class="pair"><span class="cut" style="color:${HANDOFF[h.state][1]}">${doing && h.state === 'run' ? `워커 ${doing}명 일하는 중` : HANDOFF[h.state][0]}</span><span class="dim">${esc(h.name)}${h.state === 'run' && since(h.startedAt) ? ' · ' + since(h.startedAt) : ''}</span></span></div>`;
  function worker(p, w) {
    const bad = w.state === 'stuck' || w.state === 'hold' || w.state === 'ask';
    return `<div class="shell" data-grab style="border:${bad ? 2 : 1}px solid ${bad ? ISSUE[w.state][1] : C.green + '77'};border-radius:10px"><span class="top small">워커 #${w.issue}${badge(ISSUE[w.state])}</span><span class="in mid"><span class="cut">${esc(titleOf(p, w.issue) || '이슈 #' + w.issue)}</span><span class="dim">${esc(MODEL[w.model] || w.model || '모델 모름')}</span></span></div>`;
  }
  const titleOf = (p, n) => { const t = titles.get(p.path); return t && t.names ? t.names.get(n) : ''; };
  function info(p) {
    const t = titles.get(p.path);
    const rows = p.issues.map((i) => `<div class="issue"><span class="cut">#${i.number} ${esc(titleOf(p, i.number) || '')}</span><b style="color:${ISSUE[i.state][1]}">${ISSUE[i.state][0]}</b></div>`).join('');
    return `<section class="shell" aria-label="${esc(p.name)}의 이슈" style="border-color:${C.coral}77"><header class="top" data-grab><span class="cut">이슈 ${p.issues.length}개 중 ${of(p, 'done').length}개 끝남</span></header><div class="bar">${progress(p)}</div><div class="issues">${rows}${t && t.error ? '<p class="dim">이슈 제목을 GitHub에서 읽지 못했습니다.</p>' : ''}</div></section>`;
  }

  // ---- 자리와 선 ----
  // via: 이 창이 따라다니는 윗창들. 윗창을 옮기면 조금 늦게 따라온다
  function layout() {
    const p = current(), L = new Map(), links = [], v = view(), n = list.length;
    const o = (k) => (off[v] && off[v][k]) || { x: 0, y: 0 };
    const put = (k, kind, x, y, w, h, html, via = []) => {
      const s = sz[v] && sz[v][k];
      let X = x + o(k).x, Y = y + o(k).y;
      for (const u of via) { X += o(u).x; Y += o(u).y; }
      L.set(k, { x: X, y: Y, w: s ? s.w : w, h: s ? s.h : h, html, kind, from: via[via.length - 1] });
    };
    const link = (a, b, c, opt = {}) => links.push(Object.assign({ a, b, c }, opt));
    if (!p) {
      put('main', 'all', 360, 52, 720, 264, overview());
      const cols = n > 8 ? 5 : n > 6 ? 4 : 3, gap = 32, w = (1360 - gap * (cols - 1)) / cols;
      list.forEach((q, i) => {
        const inRow = Math.min(cols, n - Math.floor(i / cols) * cols), first = 720 - (inRow * w + (inRow - 1) * gap) / 2; // 덜 찬 줄은 가운데로
        put('p:' + q.path, 'card', first + (i % cols) * (w + gap), 440 + Math.floor(i / cols) * 224, w, 170, card(q), ['main']);
        link('main', 'p:' + q.path, color(q), { flow: q.state === 'run' });
      });
      return { L, links };
    }
    const me = 'p:' + p.path, per = Math.min(8, n), mw = (1376 - 16 * (per - 1)) / per, down = (Math.ceil(n / per) - 1) * 116;
    put('main', 'one', 360, 52, 720, 244, summary(p));
    list.forEach((q, i) => {
      put('p:' + q.path, 'mini', 32 + (i % per) * (mw + 16), 402 + Math.floor(i / per) * 116, mw, 100, mini(q, q === p, per > 6), ['main']);
      link('main', 'p:' + q.path, q === p ? C.coral : color(q), { on: q === p, flow: q.state === 'run' && q !== p });
    });
    // 하달마다 워커를 한 줄에 셋까지 둔다
    const W = 292, G = 18, PER = 3, top = 588 + down;
    const width = (h) => { const c = Math.max(1, Math.min(PER, h.workers.length)); return c * W + (c - 1) * G; };
    const total = p.handoffs.reduce((a, h) => a + width(h), 0) + Math.max(0, p.handoffs.length - 1) * G * 2, side = p.issues.length ? 368 : 0;
    const wide = total > 980, left = wide ? 720 - (total + 60 + side) / 2 : 32 + (980 - total) / 2;
    if (!p.handoffs.length) {
      put('idle', 'note', 410, top, 620, 130, '<section class="shell idle" data-grab><h2>하달한 일이 없습니다</h2><p>코디네이터 화면에서 시킬 일을 적으면 진행이 여기에 보입니다.</p></section>', ['main', me]);
      link(me, 'idle', C.off);
    }
    let x = left;
    for (const h of p.handoffs) {
      const span = width(h), ok = 'op:' + p.path + ':' + h.name;
      put(ok, 'op', x + (span - W) / 2, top, W, 66, operator(h), ['main', me]);
      link(me, ok, C.blue, { flow: h.state === 'run' });
      h.workers.forEach((w, i) => {
        const row = Math.floor(i / PER), inRow = Math.min(PER, h.workers.length - row * PER), wk = ok + ':' + w.issue;
        put(wk, 'wk', x + (span - (inRow * W + (inRow - 1) * G)) / 2 + (i % PER) * (W + G), top + 132 + row * 134, W, 112, worker(p, w), ['main', me, ok]);
        link(ok, wk, w.state === 'doing' || w.state === 'done' ? C.green : ISSUE[w.state][1], { flow: w.state === 'doing' });
      });
      x += span + G * 2;
    }
    if (side) { put('info', 'info', wide ? x - G * 2 + 60 : 1040, 562 + down, side, 310, info(p), ['main', me]); link(me, 'info', C.coral); }
    return { L, links };
  }

  // ---- 창 요소: 이름이 같으면 이어 쓰고, 새 자리로 스프링처럼 움직인다 ----
  const wins = new Map(), lines = new Map(), cam = { x: 0, y: 0, z: 1 };
  let camTo = null, links = [], awake = true, grab = null, slid = false, barHtml = '', front = 0;
  const EDGES = ['n', 's', 'w', 'e', 'nw', 'ne', 'sw', 'se'].map((d) => `<div class="rs ${d}" data-rs="${d}"></div>`).join('');
  const $ = (s) => root.querySelector(s);
  function rewrite(box, html) {
    const a = document.activeElement, had = box.contains(a) ? [a.id, a.dataset.act, a.dataset.v] : null;
    const scroll = [...box.querySelectorAll('.rows,.issues,.menu')].map((e) => e.scrollTop);
    box.innerHTML = html;
    box.querySelectorAll('.rows,.issues,.menu').forEach((e, i) => { e.scrollTop = scroll[i] || 0; });
    if (!had) return;
    const all = [...box.querySelectorAll('button')];
    const next = all.find((b) => had[0] && b.id === had[0]) || all.find((b) => b.dataset.act === had[1] && b.dataset.v === had[2]) || root;
    next.focus({ preventScroll: true });
  }
  function sync(focus) {
    const now = layout();
    links = now.links; awake = true;
    for (const [k, t] of now.L) {
      let w = wins.get(k);
      if (w && w.gone) { clearTimeout(w.gone); w.gone = 0; w.el.classList.remove('out'); }
      if (!w) {
        const el = document.createElement('div');
        el.className = 'win'; el.dataset.k = k; el.innerHTML = '<div class="box"></div>' + EDGES;
        world.append(el);
        const f = t.from && wins.get(t.from) && wins.get(t.from).c;
        const c = f ? { x: f.x + f.w / 2 - t.w * 0.45, y: Math.min(t.y, f.y + f.h * 0.5), w: t.w * 0.9, h: t.h * 0.9 } : { x: t.x, y: t.y + 24, w: t.w, h: t.h };
        w = { el, box: el.firstChild, c, v: { x: 0, y: 0, w: 0, h: 0 }, html: '', gone: 0 };
        wins.set(k, w);
      }
      requestAnimationFrame(() => w.el.classList.add('in'));
      w.t = t;
      w.el.style.zIndex = k === 'main' && menu ? front + 1 : w.z || '';
      if (w.html !== t.html) {
        rewrite(w.box, t.html);
        if (w.kind && w.kind !== t.kind) { w.box.classList.remove('swap'); void w.box.offsetWidth; w.box.classList.add('swap'); }
        w.html = t.html; w.kind = t.kind;
      }
    }
    for (const [k, w] of wins) if (!now.L.has(k) && !w.gone) {
      w.el.classList.remove('in'); w.el.classList.add('out');
      w.gone = setTimeout(() => { w.el.remove(); wins.delete(k); }, 300);
    }
    const need = new Set(links.map((l) => l.a + '>' + l.b));
    for (const [k, g] of lines) if (!need.has(k)) { g.remove(); lines.delete(k); }
    for (const l of links) {
      const k = l.a + '>' + l.b;
      let g = lines.get(k);
      if (!g) { g = document.createElementNS('http://www.w3.org/2000/svg', 'g'); g.innerHTML = '<path/><path class="pj-flow"/>'; lines.set(k, g); wires.append(g); }
      g.children[0].style.cssText = `stroke:${l.c};stroke-width:${l.on ? 3.5 : 2};opacity:${l.on ? 1 : 0.55}`;
      g.children[1].style.cssText = `stroke:${l.c};stroke-width:2;opacity:${l.flow ? 1 : 0}`;
      if (l.on && wires.lastChild !== g) wires.append(g);
    }
    bars();
    if (focus) { const el = $(focus); if (el) el.focus({ preventScroll: true }); }
  }
  function bars() {
    const busy = list.reduce((a, p) => a + p.handoffs.filter((h) => h.state === 'run').reduce((b, h) => b + 1 + h.workers.filter((w) => w.state === 'doing').length, 0), 0);
    const usage = host.usage().map((u) => `<span>${esc(u)}</span>`).join('');
    const l = `<button type="button" class="nav" ${act('close')}><span class="coral">${svg(ICON.back, 13, 2.4)}</span>코디네이터 화면</button><h1>모든 프로젝트</h1>`;
    const r = `<button type="button" class="pill" ${act('tidy')} title="옮긴 창을 제자리로">창 정렬</button><button type="button" class="pill" ${act('new')}>${svg(ICON.plus, 13)}새 프로젝트</button><span class="pill" title="지금 도는 오퍼레이터와 워커"><i class="dot" style="background:${busy ? C.green : C.off}"></i>${busy} live</span>${usage ? `<span class="pill">${usage}</span>` : ''}<button type="button" class="icon" aria-label="설정" ${act('settings')}>${svg(ICON.gear, 17)}</button>`;
    if (l + r === barHtml) return;
    barHtml = l + r;
    rewrite($('.left'), l);
    rewrite($('.right'), r);
  }
  /** 창을 기본 배율(70%)로 가운데에 둔다. 그래도 다 들어오지 않으면 들어올 때까지 줄인다 */
  function fit(now) {
    moved = false;
    const all = [...layout().L.values()], W = root.clientWidth, H = root.clientHeight;
    const x0 = Math.min(...all.map((t) => t.x)), x1 = Math.max(...all.map((t) => t.x + t.w)), y0 = Math.min(...all.map((t) => t.y)) - 52, y1 = Math.max(...all.map((t) => t.y + t.h));
    const z = Math.max(0.3, Math.min(0.7, (W - 64) / (x1 - x0), (H - 84) / (y1 - y0)));
    camTo = { x: -((x0 + x1) / 2) * z, y: -((y0 + y1) / 2) * z + 10, z };
    if (now || calm.matches) { Object.assign(cam, camTo); camTo = null; }
    awake = true;
  }

  // ---- 움직임 ----
  const DIM = ['x', 'y', 'w', 'h'];
  function step(dt) {
    let moving = false;
    for (const [k, w] of wins) {
      const held = grab && grab.moved && grab.k === k;
      for (const d of DIM) {
        if (held || calm.matches) { w.v[d] = 0; w.c[d] = w.t[d]; continue; }
        for (let i = 0; i < 2; i++) { const h = dt / 2; w.v[d] += (-190 * (w.c[d] - w.t[d]) - 24 * w.v[d]) * h; w.c[d] += w.v[d] * h; }
        if (Math.abs(w.c[d] - w.t[d]) < 0.05 && Math.abs(w.v[d]) < 0.5) { w.c[d] = w.t[d]; w.v[d] = 0; } else moving = true;
      }
      w.el.style.transform = `translate(${w.c.x}px,${w.c.y}px)`;
      w.el.style.width = w.c.w + 'px';
      w.el.style.height = w.c.h + 'px';
    }
    // 선: 윗창 아래 한가운데에서 다발로 내려와 갈라진다. 창보다 아래 층이라 창 뒤에서는 보이지 않는다
    const from = new Map();
    for (const l of links) { if (!from.has(l.a)) from.set(l.a, []); from.get(l.a).push(l); }
    for (const [a, ls] of from) {
      const s = wins.get(a).c, sx = s.x + s.w / 2, sy = s.y + s.h - 4;
      const to = ls.map((l) => { const e = wins.get(l.b).c, ex = e.x + e.w / 2, ey = e.y + 4; return { l, ex, ey, slope: (ex - sx) / Math.max(40, ey - sy) }; }).sort((p, q) => p.slope - q.slope);
      to.forEach(({ l, ex, ey }, i) => {
        const x = sx + (i - (to.length - 1) / 2) * 3, dy = ey - sy, t = Math.max(0, Math.min(46, dy * 0.34)), r = Math.max(30, dy - t), y = sy + t;
        const d = `M${x.toFixed(1)} ${sy.toFixed(1)}V${y.toFixed(1)}C${x.toFixed(1)} ${(y + r * 0.62).toFixed(1)} ${(ex + (x - ex) * 0.42).toFixed(1)} ${(ey - r * 0.3).toFixed(1)} ${ex.toFixed(1)} ${ey.toFixed(1)}`;
        for (const path of lines.get(l.a + '>' + l.b).children) path.setAttribute('d', d);
      });
    }
    if (camTo) {
      const q = 1 - Math.exp(-dt * 7);
      for (const d of ['x', 'y', 'z']) cam[d] += (camTo[d] - cam[d]) * q;
      if (Math.abs(camTo.x - cam.x) < 0.4 && Math.abs(camTo.y - cam.y) < 0.4 && Math.abs(camTo.z - cam.z) < 0.001) { Object.assign(cam, camTo); camTo = null; }
      moving = true;
    }
    world.style.transform = `translate(${cam.x}px,${cam.y}px) scale(${cam.z})`;
    $('.zoom').textContent = Math.round(cam.z * 100) + '%';
    return moving || Boolean(grab);
  }

  // ---- 마우스 물결과 파동(관제탑 app.js의 draw와 같은 모양) ----
  const m = { x: 0, y: 0, on: 0, ton: 0 }, vel = { x: 0, y: 0 };
  let trail = [], waves = [], last = null, drawn = false;
  const ink = (a) => `rgba(255,255,255,${Math.max(0, Math.min(1, a)).toFixed(3)})`;
  function size() {
    const d = window.devicePixelRatio || 1;
    fx.width = Math.max(1, Math.round(root.clientWidth * d));
    fx.height = Math.max(1, Math.round(root.clientHeight * d));
    ctx.setTransform(d, 0, 0, d, 0, 0);
  }
  function track(e) {
    m.x = e.clientX; m.y = e.clientY - root.offsetTop; m.ton = 1;
    const now = performance.now();
    if (last) { const dt = Math.max(8, now - last.t); vel.x += ((m.x - last.x) / dt - vel.x) * 0.35; vel.y += ((m.y - last.y) / dt - vel.y) * 0.35; }
    if (!last || Math.hypot(m.x - last.x, m.y - last.y) > 3) { trail = trail.concat([{ x: m.x, y: m.y, t: now, vx: vel.x, vy: vel.y }]).slice(-90); last = { x: m.x, y: m.y, t: now }; }
  }
  function ring(cx, cy, rad, a0, span, wob, ph) {
    const n = Math.max(24, Math.round(rad * 0.6));
    ctx.beginPath();
    for (let k = 0; k <= n; k++) {
      const th = a0 + span * k / n, r = rad * (1 + wob * Math.sin(5 * th + ph) + wob * 0.6 * Math.sin(3 * th - ph * 1.3));
      ctx[k ? 'lineTo' : 'moveTo'](cx + Math.cos(th) * r, cy + Math.sin(th) * r);
    }
    ctx.stroke();
  }
  function effects() {
    const now = performance.now(), TAU = Math.PI * 2, WL = 1100, W = root.clientWidth, H = root.clientHeight;
    m.on += (m.ton - m.on) * 0.08;
    waves = waves.filter((w) => now - w.t0 < 1900);
    trail = trail.filter((q) => now - q.t < WL);
    if (calm.matches || (!waves.length && trail.length < 2 && Math.hypot(vel.x, vel.y) < 0.02)) { if (drawn) { ctx.clearRect(0, 0, W, H); drawn = false; } return; }
    drawn = true;
    ctx.clearRect(0, 0, W, H);
    vel.x *= 0.93; vel.y *= 0.93;
    if (trail.length > 1) for (const [sd, scale, amp] of [[-1, 1, 0.6], [1, 1, 0.6], [-1, 0.55, 0.28], [1, 0.55, 0.28]]) {
      let prev = null;
      for (let i = trail.length - 1; i >= 0; i--) {
        const q = trail[i], age = now - q.t, sp = Math.hypot(q.vx, q.vy);
        if (sp < 0.02) { prev = null; continue; }
        const nx = -q.vy / sp, ny = q.vx / sp, spread = (12 + age * 0.075 * Math.min(1.6, sp)) * scale, wob = Math.sin(age * 0.014 + sd * 1.7 + i * 0.35) * 2.2 * (age / WL), back = age * 0.012;
        const pt = { x: q.x + nx * sd * (spread + wob) - q.vx / sp * back, y: q.y + ny * sd * (spread + wob) - q.vy / sp * back, a: Math.pow(1 - age / WL, 1.6) * Math.min(1, sp / 0.7) * amp };
        if (prev) { ctx.lineWidth = 1.2 * (0.4 + pt.a); ctx.strokeStyle = ink(Math.min(prev.a, pt.a)); ctx.beginPath(); ctx.moveTo(prev.x, prev.y); ctx.lineTo(pt.x, pt.y); ctx.stroke(); }
        prev = pt;
      }
    }
    const fv = Math.min(1, Math.hypot(vel.x, vel.y) / 0.9);
    if (fv > 0.04 && m.on > 0.1) {
      const a = Math.atan2(vel.y, vel.x);
      for (let k = 0; k < 3; k++) {
        const span = Math.PI * (0.42 - k * 0.05);
        ctx.lineWidth = 1.6 - k * 0.4; ctx.strokeStyle = ink(fv * (0.8 - k * 0.24));
        ring(m.x - Math.cos(a) * (4 + k * 7), m.y - Math.sin(a) * (4 + k * 7), 11 + k * 6 + fv * 8, a - span, span * 2, 0.035 * fv, now / 140 + k);
      }
    }
    for (const w of waves) {
      const p = (now - w.t0) / 1900, ph = (now - w.t0) / 180;
      if (p < 0.22) { const s = p / 0.22; ctx.fillStyle = ink(0.35 * (1 - s)); ctx.beginPath(); ctx.arc(w.x, w.y, 4 + s * 14, 0, TAU); ctx.fill(); }
      for (let i = 0; i < 5; i++) {
        const lp = (p - i * 0.09) / 0.72;
        if (lp <= 0 || lp >= 1) continue;
        const rad = 5 + (1 - Math.pow(1 - lp, 2.4)) * 150 * (1 - i * 0.11), fade = Math.pow(1 - lp, 1.3) * (0.9 - i * 0.14), wob = (0.045 - i * 0.006) * (1 - lp * 0.7), f = ph * 0.6 + w.rot + i * 0.9;
        ctx.lineWidth = Math.max(0.6, (8 - i) * (1 - lp) * 0.9); ctx.strokeStyle = ink(fade * 0.1); ring(w.x, w.y, Math.max(2, rad - 5 - i), 0, TAU, wob, f);
        ctx.lineWidth = Math.max(0.5, (2.4 - i * 0.3) * (1 - lp * 0.8)); ctx.strokeStyle = ink(fade); ring(w.x, w.y, rad, 0, TAU, wob, f);
      }
    }
  }
  function loop(now) {
    raf = requestAnimationFrame(loop);
    const dt = Math.min(0.033, Math.max(0.001, (now - before) / 1000));
    before = now;
    if (awake) awake = step(dt);
    effects();
  }

  // ---- 자료 ----
  async function read() {
    if (reading) return;
    reading = true;
    try {
      const r = await host.list();
      const next = (r.projects || []).slice().sort((a, b) => RANK.indexOf(a.state) - RANK.indexOf(b.state) || a.name.localeCompare(b.name));
      if (!shown || grab) return; // 끄는 동안 창을 바꾸지 않는다. 다음 차례에 다시 읽는다
      const before = [...layout().L.keys()].sort().join('\n');
      list = next; live = Boolean(r.live); error = ''; loaded = true;
      if (pick && !current()) pick = null;
      if (pick) readTitles(pick);
      sync();
      if (!moved && [...layout().L.keys()].sort().join('\n') !== before) fit();
    } catch (e) {
      if (shown && !grab) { error = String((e && e.message) || e); sync(); }
    } finally { reading = false; }
  }
  /** 이슈 제목은 GitHub에서 읽으므로 고른 프로젝트만, 모르는 번호가 있을 때, 1분에 한 번까지 */
  async function readTitles(path) {
    const had = titles.get(path), p = list.find((x) => x.path === path);
    const wanted = p ? p.issues.map((i) => i.number).filter((n) => !(had && had.names && had.names.has(n))) : [];
    if (!wanted.length || (had && Date.now() - had.at < TITLES_MS)) return;
    titles.set(path, { at: Date.now(), names: had && had.names, error: false });
    try {
      const r = await host.titles(path, wanted);
      titles.set(path, { at: Date.now(), names: new Map([...((had && had.names) || []), ...r.map((i) => [i.number, i.title])]), error: false });
    } catch { titles.set(path, { at: Date.now(), names: had && had.names, error: true }); }
    if (shown && pick === path && !grab) sync();
  }

  // ---- 할 수 있는 일 ----
  const go = (focus) => { sync(focus); fit(); };
  const ACT = {
    menu() { menu = !menu; sync('#pj-picker'); },
    all() { pick = null; go('#pj-picker'); },
    pick(path) { pick = path; readTitles(path); go('#pj-picker'); },
    tidy() { delete off[view()]; delete sz[view()]; for (const w of wins.values()) w.z = 0; go(); },
    tower(path) { host.openRun(path); },
    new() { host.newProject(); },
    settings() { host.openSettings(); },
    close() { close(); }
  };
  function onClick(e) {
    if (slid) { slid = false; e.preventDefault(); e.stopPropagation(); return; } // 끌고 난 뒤의 누르기는 고르기로 세지 않는다
    const b = e.target.closest('[data-act]');
    if (!b) { if (menu) { menu = false; sync(); } return; }
    if (b.dataset.act !== 'menu') menu = false;
    ACT[b.dataset.act](b.dataset.v);
  }
  function onKey(e) {
    if (!shown || e.key !== 'Escape' || document.querySelector('dialog[open]')) return;
    e.preventDefault();
    if (menu) { menu = false; sync('#pj-picker'); } else if (pick) ACT.all(); else close();
  }

  // ---- 끌기: 창 옮기기, 가장자리로 크기 바꾸기, 배경 옮기기 ----
  function onDown(e) {
    track(e);
    slid = false;
    if (e.target.closest('.ui')) return;
    const w = e.target.closest('.win'), rs = e.target.dataset.rs;
    if (!w) {
      if (e.button === 0 && menu) { menu = false; sync(); }
      camTo = null;
      grab = { pan: true, id: e.pointerId, sx: e.clientX, sy: e.clientY, x: cam.x, y: cam.y, left: e.button === 0 };
      return;
    }
    if (e.button || (!rs && (e.target.closest('.b,.menu') || !(e.target.closest('[data-grab]') || e.target.closest('button.shell'))))) return;
    const k = w.dataset.k, v = view(), mine = off[v] || (off[v] = {}), o = mine[k] || (mine[k] = { x: 0, y: 0 }), t = wins.get(k).t;
    grab = { k, rs, id: e.pointerId, sx: e.clientX, sy: e.clientY, o, x: o.x, y: o.y, w: t.w, h: t.h, v, vx: 0, vy: 0, px: e.clientX, py: e.clientY, pt: performance.now() };
  }
  function onMove(e) {
    track(e);
    const g = grab;
    if (!g || g.id !== e.pointerId) return;
    if (!e.buttons) { onUp(e); return; }
    const dx = e.clientX - g.sx, dy = e.clientY - g.sy;
    if (!g.moved) {
      if (Math.hypot(dx, dy) < 4) return;
      g.moved = true; moved = true;
      try { root.setPointerCapture(e.pointerId); } catch { /* 없어도 된다 */ }
      if (g.pan) root.classList.add('pan'); else { const w = wins.get(g.k); w.el.classList.add('drag'); w.z = ++front; } // 만진 창이 앞으로 온다. 키운 창의 모서리가 옆 창에 가리지 않게
    }
    awake = true;
    if (g.pan) { cam.x = g.x + dx; cam.y = g.y + dy; return; }
    const now = performance.now(), dt = Math.max(8, now - g.pt);
    g.vx += ((e.clientX - g.px) / dt - g.vx) * 0.4; g.vy += ((e.clientY - g.py) / dt - g.vy) * 0.4;
    g.px = e.clientX; g.py = e.clientY; g.pt = now;
    const x = dx / cam.z, y = dy / cam.z;
    if (!g.rs) { g.o.x = g.x + x; g.o.y = g.y + y; } else {
      const has = (c) => g.rs.includes(c);
      const w = Math.max(150, g.w + (has('e') ? x : has('w') ? -x : 0)), h = Math.max(62, g.h + (has('s') ? y : has('n') ? -y : 0));
      (sz[g.v] || (sz[g.v] = {}))[g.k] = { w, h };
      if (has('w')) g.o.x = g.x + g.w - w;
      if (has('n')) g.o.y = g.y + g.h - h;
    }
    sync();
  }
  function onUp(e) {
    const g = grab;
    if (!g) return;
    grab = null; awake = true;
    root.classList.remove('pan');
    if (g.pan) { if (!g.moved && g.left && e.type === 'pointerup') waves.push({ x: g.sx, y: g.sy - root.offsetTop, t0: performance.now(), rot: Math.random() * 6.28 }); return; }
    const w = wins.get(g.k);
    if (w) w.el.classList.remove('drag');
    if (!g.moved) return;
    slid = true;
    setTimeout(() => { slid = false; }, 60);
    // 놓으면 가던 쪽으로 살짝 미끄러진다
    if (w && !g.rs && !calm.matches && performance.now() - g.pt < 60) {
      g.o.x += g.vx * 70 / cam.z; g.o.y += g.vy * 70 / cam.z;
      w.v.x = g.vx * 1000 / cam.z; w.v.y = g.vy * 1000 / cam.z;
      sync();
    }
  }
  function onWheel(e) {
    for (let n = e.target; n && n !== root; n = n.parentElement) if (n.scrollHeight > n.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(n).overflowY)) return;
    e.preventDefault();
    camTo = null; moved = true; awake = true;
    const px = e.clientX - root.clientWidth / 2, py = e.clientY - root.offsetTop - root.clientHeight / 2;
    const z = Math.max(0.3, Math.min(4, cam.z * Math.exp(-e.deltaY * (e.deltaMode === 1 ? 16 : 1) * 0.0015)));
    cam.x = px - (px - cam.x) / cam.z * z; cam.y = py - (py - cam.y) / cam.z * z; cam.z = z;
  }

  function build() {
    root = document.createElement('div');
    root.id = 'projects';
    root.tabIndex = -1;
    root.setAttribute('role', 'region');
    root.setAttribute('aria-label', '모든 프로젝트');
    root.hidden = true;
    root.innerHTML = '<canvas class="fx" aria-hidden="true"></canvas><div class="world"><svg class="wires" aria-hidden="true"></svg></div><div class="ui left"></div><div class="ui right"></div><div class="ui zoom" aria-hidden="true"></div>';
    document.body.append(root);
    world = $('.world'); wires = $('.wires'); fx = $('.fx'); ctx = fx.getContext('2d');
    root.addEventListener('click', onClick, true);
    document.addEventListener('keydown', onKey); // 새 프로젝트 창이 닫히면 초점이 이 화면 밖에 남는다
    root.addEventListener('pointerdown', onDown);
    root.addEventListener('pointermove', onMove);
    root.addEventListener('pointerup', onUp);
    root.addEventListener('pointercancel', onUp);
    root.addEventListener('pointerleave', () => { m.ton = 0; });
    window.addEventListener('blur', () => onUp({ type: 'blur' }));
    root.addEventListener('dragstart', (e) => e.preventDefault()); // 고른 글자를 끌면 브라우저가 끌기를 가로챈다
    root.addEventListener('contextmenu', (e) => e.preventDefault());
    root.addEventListener('wheel', onWheel, { passive: false });
    root.addEventListener('dblclick', (e) => { if (!e.target.closest('.win,.ui')) fit(); });
    new ResizeObserver(() => { if (shown) { size(); if (!moved) fit(true); } }).observe(root);
  }
  function open(h) {
    host = h;
    if (!root) build();
    if (shown) return;
    shown = true; root.hidden = false; menu = false; barHtml = '';
    if (h.navWidth) root.style.setProperty('--nav-w', h.navWidth() + 'px');
    document.getElementById('root').inert = true; // 떠 있는 동안 글쇠가 아래 터미널로 가지 않게
    size(); sync(); fit(true); root.focus({ preventScroll: true });
    before = performance.now(); raf = requestAnimationFrame(loop);
    read();
    timer = setInterval(read, EVERY_MS);
  }
  function close() {
    if (!shown) return;
    shown = false; root.hidden = true; menu = false; grab = null;
    clearInterval(timer); cancelAnimationFrame(raf);
    document.getElementById('root').inert = false;
    host.closed();
  }

  window.TerrariumProjects = {
    open, close, refresh: () => { if (shown) return read(); return Promise.resolve(); },
    // 읽기 전용 상태(시험과 개발자 도구용)
    debug: () => ({ shown, pick, list, live, error, moving: awake, drawn, cam: Object.assign({}, cam), wins: [...wins].filter(([, w]) => !w.gone).map(([k, w]) => ({ k, kind: w.kind, x: w.c.x, y: w.c.y, w: w.c.w, h: w.c.h })) })
  };
})();
