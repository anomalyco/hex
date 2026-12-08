// Hex chaos: a sociopathic PM annotates *your* tab with Hex Annotate. Every wave arrives the way Hex
// edits arrive: ⌥⇧S, a wet-ink loop on the real element, a spoken instruction, the 1.5 s Undo ring,
// "Sent to hex-site", and then the DOM mutates. Esc or "Undo all" always restores the calm page.
(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const S = window.HexSfx, B = document.body, V = $('#film'), HANDOFF = 67.7, GAP = 4200;
  const fine = matchMedia('(pointer: fine)').matches, reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const h = (html) => { const t = document.createElement('template'); t.innerHTML = html.trim(); return t.content.firstElementChild; };
  const svgEl = (tag, attrs = {}) => { const e = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const k in attrs) e.setAttribute(k, attrs[k]); return e; };
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v)), rand = (a, b) => a + Math.random() * (b - a);
  const mmss = (s) => { s = Math.max(0, Math.floor(s)); return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0'); };
  const TITLE = document.title;
  const LINES = {
    w1: 'Highest-intent moment. Make Download bigger.', w2: 'Add financing. Zero dollars, but flexible.', w3: 'Make No thanks a little harder to catch.',
    w4: "They're scrolling past Download. Nudge them back.", w5: 'Add social proof. Make it feel crowded.', w6: 'Put the cursor in a focus zone.',
    w7: 'Add a little gravity toward Download.', w7broke: 'Huh. They broke the box. Fine. Add gravity.', w8: "They're leaving. Remind them they matter.",
    w9: 'Make calm a premium tier.', w10: "Ask them to prove they're leaving.", w11: 'More Download buttons. Just in case.', w12: 'Route the exit through prior auth.',
    undo: 'Oh. They undid it. Bold.', exit: 'Okay. Enough. Ship the calm one.', scrollok: 'Okay, read the specs. Fine.',
  };
  const CLIPS = {};
  fetch('chaos-audio/clips.json?v=3').then((r) => r.json()).then((a) => a.forEach((c) => (CLIPS[c.id] = c))).catch(() => {});

  // ---------- session-scoped timers and one shared frame loop ----------
  const T = new Set(), I = new Set();
  const later = (ms, fn) => { const id = setTimeout(() => { T.delete(id); fn(); }, ms); T.add(id); return id; };
  const every = (ms, fn) => { const id = setInterval(fn, ms); I.add(id); return id; };
  const wait = (ms) => new Promise((r) => later(ms, r));
  const clearAll = () => { T.forEach(clearTimeout); T.clear(); I.forEach(clearInterval); I.clear(); };
  const frames = new Set(); let raf = 0;
  const frame = (now) => { frames.forEach((f) => { try { f(now); } catch (e) { frames.delete(f); console.error('[hex chaos] frame', e); } }); raf = frames.size ? requestAnimationFrame(frame) : 0; };
  const onFrame = (f) => { frames.add(f); if (!raf) raf = requestAnimationFrame(frame); return () => frames.delete(f); };

  const P = { x: innerWidth / 2, y: innerHeight / 2, has: false };
  addEventListener('pointermove', (e) => { P.x = e.clientX; P.y = e.clientY; P.has = true; }, { passive: true });

  const state = { on: false, session: 0, t0: 0, applied: new Set(), done: new Set(), queue: [], hold: new Set(), busy: false, current: 0, last: 0, tok: null, timer: 0, speaking: false, brokeJail: false, autoScroll: 0, handedOff: false, finale: false, listenT0: 0 };
  let stats = {};
  const resetStats = () => (stats = { chased: 0, shattered: 0, slams: 0, undone: 0, nudges: 0, financed: 0, carts: 0 });

  // ---------- build the chaos DOM once ----------
  const ink = $('#ink');
  ink.innerHTML = '<defs><filter id="hxInkShadow" x="-15%" y="-15%" width="130%" height="130%"><feDropShadow dx="0" dy="1.2" stdDeviation="1.6" flood-color="#dc2626" flood-opacity="0.22"/></filter></defs>';
  const ui = {};
  ui.hud = h(`<div class="hx-hud">
    <div class="hx-keys" aria-hidden="true"><kbd>⌥</kbd><kbd>⇧</kbd><kbd>S</kbd></div>
    <div class="hx-cap" aria-live="polite"></div>
    <div class="hx-capsule hx-glass" data-phase="listen">
      <span class="hx-wave" data-show="listen">${'<i></i>'.repeat(9)}</span>
      <span class="hx-ring" data-show="send"><svg viewBox="0 0 20 20"><circle class="trk" cx="10" cy="10" r="8"/><circle class="arc" cx="10" cy="10" r="8"/></svg></span>
      <span class="hx-undone-ic" data-show="undone" aria-hidden="true">↩</span><span class="hx-check" data-show="sent"><svg viewBox="0 0 12 12"><path d="M2.5 6.2 5 8.5l4.5-5" fill="none" stroke="#fff" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/></svg></span>
      <span data-show="listen">Listening</span><span class="hx-t" data-show="listen">0:00</span>
      <span data-show="send">Sending to <b>hex-site</b></span><span class="hx-rule" data-show="send">Rule</span>
      <button class="hx-undo" data-show="send" aria-label="Undo this edit">Undo</button>
      <span class="sentmsg" data-show="sent"></span>
      <span data-show="undone"><b>Undone</b> <span class="dim">· wave blocked</span></span>
    </div></div>`);
  ui.tip = h('<div class="hx-tip" aria-hidden="true">Click <b>Undo</b> to intercept</div>');
  ui.keys = $('.hx-keys', ui.hud); ui.cap = $('.hx-cap', ui.hud); ui.capsule = $('.hx-capsule', ui.hud); ui.t = $('.hx-t', ui.hud);
  ui.bars = [...ui.hud.querySelectorAll('.hx-wave i')]; ui.arc = $('.arc', ui.hud);
  for (const el of ui.capsule.querySelectorAll('[data-show]')) el.hidden = !el.dataset.show.split(' ').includes('listen');
  const SND_ON = '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M4 9h3.5L12 5v14l-4.5-4H4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18 6a8.5 8.5 0 0 1 0 12" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>';
  const SND_OFF = '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M4 9h3.5L12 5v14l-4.5-4H4z"/><path d="m16 9.5 5 5m0-5-5 5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>';
  ui.esc = h(`<div class="hx-esc hx-glass" role="region" aria-label="Chaos controls"><span class="dot"></span><span class="lbl"></span><span class="pa">Prior auth req.</span><button class="snd"></button><button class="enough">Okay, enough.</button><button class="out">Undo all <kbd>esc</kbd></button></div>`);
  ui.note = h('<div class="hx-note hx-glass" role="status"></div>');
  ui.toasts = h('<div class="hx-toasts" aria-live="polite"></div>');
  ui.plus = h(`<div class="hx-plus" role="region" aria-label="Solace Plus">
    <header><span class="k">SOLACE PLUS</span><small>Quiet Wing for your browser</small><button class="more" aria-expanded="false" aria-label="Show Solace Plus options">3 upgrades <svg viewBox="0 0 12 12" aria-hidden="true"><path d="m3 4.5 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg></button></header>
    <div class="row"><button class="hx-sw" role="switch" aria-checked="false" data-k="chimes" data-p="30" data-u="night" aria-label="Mute chimes"></button>Mute chimes<span>+$30/night</span></div>
    <div class="row"><button class="hx-sw" role="switch" aria-checked="false" data-k="banner" data-p="45" data-u="day" aria-label="Hide urgency banner"></button>Hide urgency banner<span>+$45/day</span></div>
    <div class="row"><button class="hx-sw" role="switch" aria-checked="false" data-k="glow" data-p="19" data-u="night" aria-label="Dim button glow"></button>Dim button glow<span>+$19/night</span></div>
    <div class="ft"><span>Your plan</span><span><b>$0.00</b> + <b class="tot">$0</b>/night</span></div></div>`);
  ui.cookieLink = h('<button class="hx-cookie-link">Cookie preferences</button>');
  const COOKIES = [['Necessary cookies', 'Always on', 1], ['Emotionally necessary cookies', 'Helps you feel seen'], ['Eye-tracking readiness', 'Webcam not required (yet)'], ['Pre-approved QuickSlice vibes', '4 × $0.00 energy'], ['Scroll-velocity profiling', 'How fast you flee'], ['Cursor resale partners', '1,204 partners'], ['Mood-adjacent advertising', 'Ads near your feelings'], ['Legitimate interest in your interests', 'Very legitimate']];
  ui.cookie = h(`<div class="hx-cookie hx-glass" role="dialog" aria-label="Cookie preferences">
    <header><div><h4>Your privacy matters to us</h4><p>So we've pre-selected it for you.</p></div><button class="hx-x" aria-label="Close">×</button></header>
    <ul>${COOKIES.map(([t, s, lock]) => `<li><div>${t}<small>${s}</small></div><button class="hx-sw" role="switch" aria-checked="true" aria-label="${t}" ${lock ? 'disabled' : ''}></button></li>`).join('')}</ul>
    <div class="acts"><button class="rej">Reject all</button><button class="save">Save my choices</button><button class="acc">Accept all</button></div>
    <p class="faxnote"></p></div>`);
  ui.qs = h(`<aside class="hx-drawer hx-qs hx-glass" role="dialog" aria-label="QuickSlice financing">
    <header><span class="logo"><svg viewBox="0 0 16 16"><path d="M8 2a6 6 0 1 0 6 6H8z" fill="#fff"/><path d="M9.6 1.2a6 6 0 0 1 5.2 5.2H9.6z" fill="rgba(255,255,255,.65)"/></svg></span><b>QuickSlice</b><small>for Hex</small><button class="hx-x" aria-label="Close">×</button></header>
    <div class="amt"><b>$0.00</b><span>Hex · free forever</span></div>
    <div class="plans">
      <label class="plan on"><input type="radio" name="hxplan" value="4" checked><div><b>4 × $0.00</b><small>Every 2 weeks · 0% APR</small></div><em>Recommended</em></label>
      <label class="plan"><input type="radio" name="hxplan" value="12"><div><b>12 × $0.00</b><small>Monthly · 319% APR</small></div><em class="hot">Popular</em></label>
      <label class="plan warn"><input type="radio" name="hxplan" value="full"><div><b>Pay $0.00 in full</b><small>⚠ Not recommended</small></div></label>
    </div>
    <div class="sched"></div>
    <label class="check"><input type="checkbox" checked>Soft credit pull <span>(just for the thrill)</span></label>
    <dl><dt>Total interest</dt><dd>$0.00</dd><dt>APR</dt><dd>319%</dd><dt>Late fee</dt><dd>Your dignity</dd></dl>
    <button class="go">Confirm $0.00 plan</button>
    <button class="nah" data-dodge>No thanks, I'll pay $0.00 later</button>
    <p class="legal">QuickSlice is fictional. Hex is free. Nobody owes anything, ever.</p></aside>`);
  ui.still = h(`<div class="hx-scrim"><div class="hx-still" role="dialog" aria-modal="true" aria-labelledby="hxStillH">
    <div class="brand">Stillday</div>
    <div class="emb"><svg viewBox="0 0 36 36" fill="none" stroke="#9cc8a2" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M18 31V17"/><path d="M18 19.5c0-5.6-3.9-9.2-9.7-9.2 0 5.6 3.9 9.2 9.7 9.2z" fill="rgba(156,200,162,.16)"/><path d="M18 16.5c0-5.2 3.5-8.6 9.2-8.6 0 5.2-3.5 8.6-9.2 8.6z" fill="rgba(156,200,162,.16)"/><path d="M12.5 31h11"/></svg></div>
    <h3 id="hxStillH">Don't give up on yourself.</h3><p>100% of this page is waiting for you.</p>
    <button class="keep">Keep caring about shipping — $0/mo</button><br><button class="no">No thanks, I enjoy explaining bugs in English</button>
    <div class="meta">4,812 people chose to stay today</div></div></div>`);
  const CELLS = [['24-line Slack essay', '━━━━━━━━━━\n━━━━━━━━\n━━━━━━━━━'], ['“wait, which button?”', '↳ 14 replies'], ['3 Zoom calls', '10:00 10:30 11:00'], ['Loom link nobody opened', '▶ 0 views'], ['480p cropped screenshot', '▢ 312 × 88'], ['Repro steps: idk', '1. ??\n2. ??'], ['“works on my machine”', '$ exit 0'], ['Jira ticket, 14 watchers', 'HEX-4012'], ['“see attached”', '⌀ 0 files']];
  ui.cap10 = h(`<div class="hx-scrim"><div class="hx-cap10" role="dialog" aria-modal="true" aria-label="Verification">
    <div class="top"><i><svg viewBox="0 0 12 12"><path d="M2.5 6.2 5 8.5l4.5-5" fill="none" stroke="#fff" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/></svg></i>I am not leaving<small>hexCAPTCHA · Privacy · Terms</small></div>
    <div class="ask"><small>Select all squares with</small><b>a good reason to keep typing bug reports</b><small>If there are none, click Verify anyway.</small></div>
    <div class="grid9">${CELLS.map(([t, g]) => `<button class="cell"><span class="g">${g}</span><span>${t}</span></button>`).join('')}</div>
    <div class="bot"><span class="res">0 selected</span><button class="verify">Verify</button></div></div></div>`);
  ui.zone = h(`<div class="hx-zone"><div class="glass"><svg class="cracks"></svg></div><div class="lbl"><svg viewBox="0 0 24 24"><path d="M7 10V8a5 5 0 0 1 10 0v2h1a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zm2 0h6V8a3 3 0 0 0-6 0z"/></svg>Focus Zone</div><div class="cnt"></div><div class="sub">Stay focused. Walls are load-bearing.</div></div>`);
  ui.arrow = h('<svg class="hx-arrow" viewBox="0 0 20 29" aria-hidden="true"><path d="M2 2v21.2l5-4.8 3.3 7.8 3.6-1.5-3.3-7.7h7z" fill="#000" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/></svg>');
  ui.auth = h('<div class="hx-auth" role="status"><div><span class="sd">SUNDIAL MUTUAL</span><span>Exit request #88412</span><span>avg review 0.04 s</span><span class="st">Status: Reviewing…</span><button>Appeal</button></div></div>');
  ui.receipt = h('<div class="hx-receipt" aria-live="polite"></div>');
  ui.well = h('<div class="hx-well" aria-hidden="true"><i></i><i></i><i></i></div>');
  ui.dir = h(`<details class="hx-dir"><summary>Director · jump to any wave</summary><div class="btns"></div></details>`);
  B.append(ui.well, ui.hud, ui.tip, ui.esc, ui.note, ui.toasts, ui.plus, ui.cookieLink, ui.cookie, ui.qs, ui.still, ui.cap10, ui.zone, ui.arrow);
  ($('.notice') || $('nav.top')).after(ui.auth);
  ($('#kid') || $('.under')).after(ui.receipt); $('#kid')?.remove();
  // The wave picker is for testing (?director=1); #wave-N and #chaos still jump straight in without it.
  const DIRECTOR = new URLSearchParams(location.search).has('director');
  if (DIRECTOR) ($('#files') || $('main')).after(ui.dir);

  // ---------- small helpers ----------
  let noteT = 0;
  function note(html, ms = 2600) { ui.note.innerHTML = html; ui.note.classList.add('on'); clearTimeout(noteT); noteT = setTimeout(() => ui.note.classList.remove('on'), ms); }
  const rectOf = (t) => { if (!t) return null; if (t instanceof Element) { const r = t.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; } return t; };
  const union = (...els) => { const rs = els.filter(Boolean).map((e) => e.getBoundingClientRect()).filter((r) => r.width); if (!rs.length) return null; const x = Math.min(...rs.map((r) => r.left)), y = Math.min(...rs.map((r) => r.top)); return { x, y, w: Math.max(...rs.map((r) => r.right)) - x, h: Math.max(...rs.map((r) => r.bottom)) - y }; };
  const visible = (el) => { if (!el) return false; const r = el.getBoundingClientRect(); return r.width > 0 && r.top > 64 && r.bottom < innerHeight - 90; };
  async function bring(el, block = 'center') { if (!el || visible(el)) return; state.autoScroll = performance.now(); el.scrollIntoView({ block, behavior: reduce ? 'auto' : 'smooth' }); await wait(reduce ? 60 : 700); state.autoScroll = performance.now(); }
  async function toTop() { if (scrollY < 30) return; state.autoScroll = performance.now(); scrollTo({ top: 0, behavior: reduce ? 'auto' : 'smooth' }); await wait(reduce ? 60 : 750); state.autoScroll = performance.now(); }
  const narrow = () => innerWidth < 768;
  const span = (w, y, hh) => { w = Math.min(w, innerWidth - 72); return { x: innerWidth / 2 - w / 2, y, w, h: hh }; }; // a centered band that always fits the viewport
  const navBottom = () => ($('nav.top')?.getBoundingClientRect().bottom || 60);
  const pointerRect = () => ({ x: (P.has ? P.x : innerWidth / 2) - 7, y: (P.has ? P.y : innerHeight / 2) - 5, w: 24, h: 32 });
  const sentMsg = (files) => `Sent to <b>hex-site</b> <span class="dim">· ${files}</span>`;
  const hold = (k) => state.hold.add(k);
  const release = (k) => { if (state.hold.delete(k)) pump(); };

  // ---------- ink: tapered wet-ink loops drawn by a moving nib ----------
  function loopPts(cx, cy, rx, ry, seed) {
    let s = seed; const r = () => ((s = (s * 9301 + 49297) % 233280) / 233280);
    const a0 = -2.3 + r() * 0.5, n = 80, w1 = r() * 6, w2 = r() * 6, tilt = (r() - 0.5) * 0.09, pts = [];
    for (let i = 0; i <= n; i++) {
      const u = i / n, a = a0 + u * Math.PI * 2.17, k = 1 + 0.03 * Math.sin(3 * a + w1) + 0.02 * Math.sin(5 * a + w2) + u * 0.075;
      const x = Math.cos(a) * rx * k, y = Math.sin(a) * ry * k;
      pts.push([cx + x * Math.cos(tilt) - y * Math.sin(tilt), cy + x * Math.sin(tilt) + y * Math.cos(tilt)]);
    }
    return pts;
  }
  // Film-matched pressure taper (scene.js drawStroke): thin entry, swelling through tight turns, a tip that thins as the pen moves on.
  function pressure(P) {
    const n = P.length, k = new Float64Array(n), out = [];
    for (let i = 1; i < n - 1; i++) {
      const ax = P[i][0] - P[i - 1][0], ay = P[i][1] - P[i - 1][1], bx = P[i + 1][0] - P[i][0], by = P[i + 1][1] - P[i][1];
      k[i] = Math.abs(Math.atan2(ax * by - ay * bx, ax * bx + ay * by)) / Math.max(1e-3, (Math.hypot(ax, ay) + Math.hypot(bx, by)) / 2);
    }
    k[0] = k[1]; k[n - 1] = k[n - 2]; let mx = 0;
    for (let i = 0; i < n; i++) { let a = 0, c = 0; for (let q = Math.max(0, i - 6); q <= Math.min(n - 1, i + 6); q++) { a += k[q]; c++; } out.push(a / c); mx = Math.max(mx, a / c); }
    return out.map((v) => v / (mx || 1));
  }
  function band(pts, acc, press, end, done, base, seed) {
    const L = acc[acc.length - 1], list = [];
    let i = 0; for (; i < pts.length && acc[i] <= end; i++) list.push([pts[i][0], pts[i][1], acc[i], press[i]]);
    if (i > 0 && i < pts.length) { const a = pts[i - 1], b = pts[i], f = (end - acc[i - 1]) / Math.max(1e-6, acc[i] - acc[i - 1]); list.push([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, end, press[i - 1]]); }
    const wAt = (dd, k) => base * (0.3 + 0.7 * Math.sqrt(clamp(dd / 30, 0, 1))) * (0.32 + 0.68 * Math.sqrt(done ? clamp((L - dd) / 46, 0, 1) : clamp((end - dd) / 10 + 0.55, 0, 1))) * (0.8 + 0.38 * k) * (1 + 0.09 * Math.sin(dd * 0.05 + seed));
    const e = list[list.length - 1] || [pts[0][0], pts[0][1], 0, 0.5], tip = { x: e[0], y: e[1], w: wAt(e[2], e[3]) };
    if (list.length < 2) return { d: '', tip };
    const Lf = [], Rt = [];
    for (let q = 0; q < list.length; q++) {
      const p = list[q], q0 = list[Math.max(0, q - 1)], q1 = list[Math.min(list.length - 1, q + 1)];
      let tx = q1[0] - q0[0], ty = q1[1] - q0[1]; const tl = Math.hypot(tx, ty) || 1; tx /= tl; ty /= tl;
      const w = wAt(p[2], p[3]) / 2;
      Lf.push([p[0] - ty * w, p[1] + tx * w]); Rt.push([p[0] + ty * w, p[1] - tx * w]);
    }
    const f = (q) => q[0].toFixed(1) + ' ' + q[1].toFixed(1), r = (tip.w / 2).toFixed(2);
    // body plus a round cap at the tip, so the stroke always ends in a crisp dot
    return { d: 'M' + Lf.map(f).join('L') + 'L' + Rt.reverse().map(f).join('L') + 'Z' + `M${(tip.x - tip.w / 2).toFixed(1)} ${tip.y.toFixed(1)}a${r} ${r} 0 1 0 ${tip.w.toFixed(2)} 0a${r} ${r} 0 1 0 -${tip.w.toFixed(2)} 0Z`, tip };
  }
  function sizeInk() { const d = document.documentElement; ink.setAttribute('width', d.scrollWidth); ink.setAttribute('height', d.scrollHeight); }
  function drawLoop(r, num, delay) {
    return new Promise((res) => {
      const cx = r.x + scrollX + r.w / 2, cy = r.y + scrollY + r.h / 2;
      const rx = r.w / 2 + clamp(r.w * 0.07, 12, 26), ry = r.h / 2 + clamp(r.h * 0.22, 9, 20);
      const seed = 11 + num * 37 + Math.floor(Math.random() * 60), pts = loopPts(cx, cy, rx, ry, seed), n = pts.length - 1;
      const acc = [0]; for (let i = 1; i <= n; i++) acc.push(acc[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
      const L = acc[n], press = pressure(pts), base = clamp(Math.min(rx, ry) * 0.05 + 3.9, 4.2, 5.6);
      const g = svgEl('g', { class: 'hx-loop', filter: 'url(#hxInkShadow)' });
      const shade = svgEl('path', { fill: 'rgba(220,38,38,.18)', transform: 'translate(0.45 1.35)' }), core = svgEl('path', { fill: '#c8213d' });
      const gloss = svgEl('polyline', { class: 'hx-gloss', fill: 'none', stroke: 'rgba(255,214,220,.34)', 'stroke-width': 0.9, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
      const nib = svgEl('circle', { class: 'hx-nib', r: 1.1, fill: 'rgba(255,226,230,.9)', opacity: 0 }); // the wet glint riding on the stylus dot
      g.append(shade, core, gloss, nib); ink.append(g);
      const dur = (reduce ? 0.35 : 1) * clamp(480 + (rx + ry) * 0.9, 560, 880);
      later(delay, () => {
        S.nib(); nib.setAttribute('opacity', 1);
        const t0 = performance.now();
        const off = onFrame((now) => {
          if (!g.isConnected) return off();
          const p = clamp((now - t0) / dur, 0, 1), e = p < 0.5 ? 2 * p * p : 1 - Math.pow(-2 * p + 2, 2) / 2;
          const { d, tip } = band(pts, acc, press, e * L, p >= 1, base, seed); core.setAttribute('d', d); shade.setAttribute('d', d);
          const m = e * n, a = Math.floor(n * 0.07), b = Math.floor(m * 0.93);
          if (b > a + 1) gloss.setAttribute('points', pts.slice(a, b).map((q) => (q[0] - 0.5).toFixed(1) + ',' + (q[1] - 0.6).toFixed(1)).join(' '));
          nib.setAttribute('cx', (tip.x - tip.w * 0.16).toFixed(1)); nib.setAttribute('cy', (tip.y - tip.w * 0.18).toFixed(1));
          if (p < 1) return;
          off(); nib.style.transition = 'opacity .25s'; nib.setAttribute('opacity', 0);
          gloss.style.transition = 'opacity .9s ease .2s'; gloss.style.opacity = '0.35'; // the sheen dries after the pen lifts
          let ang = -0.78; const docW = document.documentElement.clientWidth + scrollX;
          if (cx + Math.cos(ang) * rx + 26 > docW) ang = Math.PI + 0.78;
          const bx = cx + Math.cos(ang) * rx * 1.06 + Math.sign(Math.cos(ang)) * 7, by = cy + Math.sin(ang) * ry * 1.06 - 5, R0 = 12;
          const badge = svgEl('g', { class: 'hx-badge' }), X = bx.toFixed(1), Y = by.toFixed(1);
          badge.innerHTML = `<circle class="sh" cx="${(bx + 0.4).toFixed(1)}" cy="${(by + 1.2).toFixed(1)}" r="${R0}"/><circle class="fl" cx="${X}" cy="${Y}" r="${R0}"/><circle class="rim" cx="${X}" cy="${Y}" r="${R0 - 0.7}"/><text x="${X}" y="${(by + 4.8).toFixed(1)}" text-anchor="middle">${num}</text>`;
          g.append(badge);
          badge.animate([{ transform: 'scale(.2)', opacity: 0 }, { transform: 'scale(1.2)', opacity: 1, offset: 0.5 }, { transform: 'scale(.94)', offset: 0.78 }, { transform: 'scale(1)', opacity: 1 }], { duration: 480, easing: 'cubic-bezier(.2,.8,.3,1)', fill: 'both' });
          res();
        });
      });
    });
  }
  function inkClear(now) { $$('.hx-loop', ink).forEach((g) => { if (now) return g.remove(); g.classList.add('gone'); setTimeout(() => g.remove(), 520); }); }

  // ---------- HUD ----------
  function phase(p, html) {
    const c = ui.capsule, w0 = c.offsetWidth;
    c.dataset.phase = p;
    $$('[data-show]', c).forEach((el) => (el.hidden = !el.dataset.show.split(' ').includes(p)));
    if (html) $('.sentmsg', c).innerHTML = html;
    if (!ui.hud.classList.contains('up') || !w0) return (c.style.width = '');
    c.style.width = 'auto'; const w1 = c.offsetWidth; c.style.width = w0 + 'px'; void c.offsetWidth; c.style.width = w1 + 'px';
  }
  const hudUp = () => { phase('listen'); ui.capsule.style.width = ''; ui.hud.classList.add('up'); state.listenT0 = performance.now(); };
  const hudDown = () => { ui.hud.classList.remove('up'); ui.cap.classList.remove('on'); };
  function keycaps() {
    ui.keys.classList.add('on');
    $$('kbd', ui.keys).forEach((k, i) => later(60 + i * 75, () => { k.classList.add('down'); S.key(); later(85, () => k.classList.remove('down')); }));
    later(1000, () => ui.keys.classList.remove('on'));
  }
  const SHAPE = [0.32, 0.55, 0.8, 1, 0.88, 1, 0.78, 0.52, 0.3];
  function hudTick(now) {
    if (!ui.hud.classList.contains('up') || ui.capsule.dataset.phase !== 'listen') return;
    const lv = S.level(), base = state.speaking ? Math.max(lv * 1.3, 0.34) : 0.06;
    ui.bars.forEach((b, i) => { const j = 0.5 + 0.5 * Math.sin(now / (70 + i * 19) + i * 1.9); b.style.height = (3 + 15 * clamp(base * SHAPE[i] * (0.55 + j * 0.9), 0, 1)).toFixed(1) + 'px'; });
    ui.t.textContent = mmss((now - state.listenT0) / 1000);
  }
  async function speak(id, sess, { caption = true } = {}) {
    const text = CLIPS[id]?.text || LINES[id] || '', words = text.split(' ');
    if (caption) { ui.cap.innerHTML = '<q>' + words.map((w) => `<span>${w}</span>`).join(' ') + '</q>'; ui.cap.classList.add('on'); }
    state.speaking = true;
    const dur = await S.voice(id, CLIPS[id]?.dur || words.length * 0.4);
    if (sess !== state.session) return;
    if (caption) { // light each word on a length-weighted schedule so the caption tracks the voice
      const spans = $$('span', ui.cap), wts = words.map((w) => w.length + 2), tot = wts.reduce((a, b) => a + b, 0); let acc = 0;
      spans.forEach((s, i) => { later((acc / tot) * dur * 1000 * 0.94, () => s.classList.add('lit')); acc += wts[i]; });
    }
    await wait(dur * 1000 + 80);
    state.speaking = false;
  }
  function speakLoose(id) { if (state.busy) return void S.voice(id); speak(id, state.session).then(() => later(900, () => { if (!state.busy) ui.cap.classList.remove('on'); })); }
  function ring(ms, tok, sess) {
    return new Promise((res) => {
      const C = 2 * Math.PI * 8; ui.arc.style.strokeDasharray = C; ui.arc.style.strokeDashoffset = C;
      const t0 = performance.now(); let ticks = 0; S.quartz();
      const off = onFrame((now) => {
        if (!alive(sess, tok)) { off(); return res(false); }
        if (tok.undo) { off(); return res(true); }
        const p = clamp((now - t0) / ms, 0, 1); ui.arc.style.strokeDashoffset = C * (1 - p);
        const k = Math.floor(p * 3); if (k > ticks && k < 3) { ticks = k; S.quartz(); }
        if (p >= 1) { off(); res(false); }
      });
    });
  }
  const alive = (sess, tok) => state.on && sess === state.session && (!tok || tok === state.tok);
  $('.hx-undo', ui.hud).onclick = () => { if (state.tok) state.tok.undo = true; };
  // First-ever send ring: shimmer the Undo button and point at it once, so viewers discover they can intercept.
  let undoHinted = false;
  function undoHint(tok, sess) {
    if (!alive(sess, tok) || tok.undo || ui.capsule.dataset.phase !== 'send') return;
    const u = $('.hx-undo', ui.hud), r = u.getBoundingClientRect(), cr = ui.capsule.getBoundingClientRect();
    ui.cap.classList.remove('on'); ui.capsule.classList.add('hinting'); u.classList.add('hint');
    ui.tip.style.left = clamp(r.left + r.width / 2, 90, innerWidth - 90) + 'px'; ui.tip.style.bottom = innerHeight - cr.top + 12 + 'px';
    ui.tip.classList.add('on'); S.pulse();
  }
  function undoHintOff() { ui.tip.classList.remove('on'); ui.capsule.classList.remove('hinting'); $('.hx-undo', ui.hud).classList.remove('hint'); }

  // ---------- the wave runner ----------
  async function runWave(n) {
    const W = WAVES[n]; if (!W || !state.on) return;
    if (state.busy) cancelCurrent();
    if (n === 6 && !fine) { state.done.add(6); return pump(); }
    clearTimeout(state.timer);
    const sess = state.session, tok = (state.tok = { undo: false });
    state.busy = true; state.current = n; state.last = n; updateEsc();
    if (W.prep) await W.prep(); if (!alive(sess, tok)) return;
    sizeInk(); hudUp(); keycaps();
    await wait(reduce ? 120 : 430); if (!alive(sess, tok)) return;
    const rects = W.targets().map(rectOf).filter((r) => r && r.w > 0 && r.h > 0);
    const voice = typeof W.voice === 'function' ? W.voice() : W.voice;
    await Promise.all([Promise.all(rects.map((r, i) => drawLoop(r, i + 1, i * 320))), speak(voice, sess)]);
    if (!alive(sess, tok)) return;
    phase('send');
    if (n === 1 && !undoHinted) { undoHinted = true; later(reduce ? 0 : 440, () => undoHint(tok, sess)); }
    const undone = await ring(1500, tok, sess);
    undoHintOff();
    if (!alive(sess, tok)) return;
    if (undone) {
      phase('undone'); inkClear(); S.unwind(); stats.undone++; state.done.add(n); updateEsc();
      ui.capsule.classList.remove('flash'); void ui.capsule.offsetWidth; ui.capsule.classList.add('flash');
      const u = $('.lbl .u', ui.esc); u?.animate([{ transform: 'scale(1.6)' }, { transform: 'scale(1)' }], { duration: 380, easing: 'cubic-bezier(.2,1.4,.4,1)' });
      await speak('undo', sess); if (!alive(sess, tok)) return;
      await wait(500); hudDown(); return finish(sess, tok);
    }
    phase('sent', W.sent || sentMsg('edited 1 file')); S.sent(); later(220, () => inkClear());
    state.applied.add(n); state.done.add(n); updateEsc();
    try { W.apply(); } catch (e) { console.error('[hex chaos] wave', n, e); }
    await wait(1500); if (!alive(sess, tok)) return;
    hudDown(); finish(sess, tok);
  }
  function finish(sess, tok) { if (!alive(sess, tok)) return; state.busy = false; state.current = 0; state.tok = null; updateEsc(); pump(); }
  function cancelCurrent() { undoHintOff(); state.tok = null; state.busy = false; state.current = 0; inkClear(true); hudDown(); S.stopVoice(); state.speaking = false; }
  function nextWave() { for (let k = 1; k <= 12; k++) { const n = ((state.last + k - 1) % 12) + 1; if (!state.done.has(n)) return n; } return 0; }
  function pump() {
    if (!state.on || state.busy) return;
    clearTimeout(state.timer);
    while (state.queue.length) { const n = state.queue.shift(); if (!state.done.has(n)) { state.timer = later(450, () => runWave(n)); return; } }
    if (state.hold.size) return;
    if (!nextWave()) return void later(1800, finale);
    state.timer = later(GAP, () => { if (state.busy || state.hold.size) return; const m = nextWave(); m ? runWave(m) : finale(); });
  }
  function request(n, { force = false } = {}) {
    if (!state.on || (state.done.has(n) && !force) || state.current === n || state.queue.includes(n)) return;
    if (state.hold.size && !force) return;
    if (force) state.done.delete(n);
    state.queue.unshift(n);
    if (!state.busy) pump();
  }
  function updateEsc() {
    $('.lbl', ui.esc).innerHTML = (state.finale ? 'All <b>12</b> landed' : state.current ? `Wave <b>${state.current}</b> of 12` : `Survived <b>${state.applied.size}</b> of 12`) + (stats.undone ? ` <span class="u" title="Waves undone">↩ ${stats.undone}</span>` : '');
    $('.snd', ui.esc).innerHTML = S.muted ? SND_OFF : SND_ON; $('.snd', ui.esc).setAttribute('aria-label', S.muted ? 'Sound off' : 'Sound on');
  }
  function finale() {
    if (!state.on || state.finale || nextWave()) return;
    state.finale = true; B.classList.add('hx-finale'); updateEsc();
    note('That\'s all twelve. <b>Okay, enough</b> is bottom-right.', 4200);
  }
  $('.snd', ui.esc).onclick = () => { S.setMuted(!S.muted); updateEsc(); };
  $('.out', ui.esc).onclick = () => calm();
  $('.enough', ui.esc).onclick = () => calm();

  // ---------- the dock: Esc pill + Solace Plus card move as one, and lift clear of the player bar and Download CTA ----------
  const dock = { lift: 0, var: 0, hud: 26, tuck: false };
  function dockTick() {
    const plusOn = B.classList.contains('hx-w9'), er = ui.esc.getBoundingClientRect();
    let target = 0, tuck = false, nat;
    if (innerWidth >= 1024) { // desktop: the dock never sits on page controls. Natural boxes come from the CSS anchors (right 20, bottom 20 / 72).
      const W = innerWidth, H = innerHeight, ew = ui.esc.offsetWidth, pw = ui.plus.offsetWidth, ph = ui.plus.offsetHeight;
      const escBox = { l: W - 20 - ew, r: W - 20, t: H - 60, b: H - 20 }, full = plusOn ? { l: Math.min(escBox.l, W - 20 - pw), r: W - 20, t: H - 72 - ph, b: H - 20 } : escBox;
      const prot = [$('#player .bar'), $('.cta'), $('#dl')].map((e) => e?.getBoundingClientRect()).filter((r) => r && r.width && r.bottom > 0 && r.top < H);
      const solve = (n) => {
        const hits = (L) => prot.some((p) => p.right > n.l - 10 && p.left < n.r + 10 && p.bottom > n.t - L - 10 && p.top < n.b - L + 10);
        if (!hits(0)) return 0;
        return prot.map((p) => n.b - p.top + 12).filter((L) => L > 0).sort((a, b) => a - b).find((L) => !hits(L) && n.t - L > navBottom() + 8) ?? null;
      };
      target = solve(full);
      if (target === null && plusOn) { target = solve(escBox); tuck = target !== null; } // no room for the card: tuck Solace Plus off the edge, keep the slim pill
      if (target === null) target = 0;
      nat = tuck || !plusOn ? escBox : full;
    } else {
      const rs = [er]; if (plusOn) rs.push(ui.plus.getBoundingClientRect());
      nat = { l: Math.min(...rs.map((r) => r.left)), r: Math.max(...rs.map((r) => r.right)), t: Math.min(...rs.map((r) => r.top)), b: Math.max(...rs.map((r) => r.bottom)) };
    }
    if (tuck !== dock.tuck) { dock.tuck = tuck; ui.plus.classList.toggle('tucked', tuck); }
    dock.lift += (target - dock.lift) * 0.2; if (Math.abs(target - dock.lift) < 0.4) dock.lift = target;
    const tr = dock.lift ? `0 ${(-dock.lift).toFixed(1)}px` : ''; ui.esc.style.translate = tr; ui.plus.style.translate = tr;
    const v = Math.round(innerHeight - (er.top + dock.lift) + 8); // sheets on small screens sit just above the Esc pill
    if (v !== dock.var && v > 0 && v < innerHeight / 2) { dock.var = v; document.documentElement.style.setProperty('--hx-dock', v + 'px'); }
    // the HUD rides above the dock whenever they would share columns (phones, tablets)
    const hw = Math.max(ui.capsule.offsetWidth, ui.cap.classList.contains('on') ? ui.cap.offsetWidth : 0, 240) / 2;
    const hb = innerWidth / 2 + hw > nat.l - 8 && innerWidth / 2 - hw < nat.r + 8 ? Math.round(innerHeight - (nat.t - dock.lift) + 10) : 26;
    if (hb !== dock.hud) { dock.hud = hb; ui.hud.style.bottom = hb + 'px'; }
  }

  // ================= the twelve waves =================
  // 1 · the classic optimization
  const bannerHTML = (c, viewing) => c === '0.5'
    ? `<i></i>Only <span class="cnt">0.5</span> copies left · the other half is in someone's cart<span class="view">${viewing}</span>`
    : `<i></i>Only <span class="cnt">${c}</span> free ${c === '1' ? 'copy' : 'copies'} of Hex left in your region<span class="view">${viewing}</span>`;
  function scarcity() {
    const seq = ['3', '2', '1', '0.5'], ban = $('.banner div'); let k = 0;
    ban.innerHTML = bannerHTML('3', '');
    every(3400, () => {
      if (k >= seq.length - 1) return;
      k++; ban.innerHTML = bannerHTML(seq[k], $('.view', ban)?.textContent || ''); $('.cnt', ban).classList.add('roll'); S.print();
    });
  }
  function apply1() {
    B.classList.add('hx-w1'); S.swell(); scarcity();
    later(560, () => { const r = $('#dl').getBoundingClientRect(), over = r.bottom - (innerHeight - 104); if (over > 0) { state.autoScroll = performance.now() + 400; scrollBy({ top: over, behavior: reduce ? 'auto' : 'smooth' }); } });
    document.title = '(3) Free binary reserved for you · Hex';
    if (V && V.paused && !V.ended && V.currentTime > 1) V.play().catch(() => {});
  }

  // 2 · QuickSlice
  const fmtDate = (d) => d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
  function renderSched(plan) {
    const now = Date.now(), n = plan === 'full' ? 1 : plan === '12' ? 12 : 4, step = plan === '12' ? 30 : 14, el = $('.sched', ui.qs);
    el.style.setProperty('--n', n); el.classList.toggle('many', n > 4);
    el.innerHTML = Array.from({ length: n }, (_, i) => `<div class="seg"><i></i><span>${i ? fmtDate(new Date(now + i * step * 864e5)) : 'Today'}</span><b>$0.00</b></div>`).join('');
  }
  // Only one heavyweight dialog at a time: opening one dismisses whichever is up.
  function solo(el) { [[ui.qs, closeQS], [ui.cookie, closeCookie], [ui.still, closeStill], [ui.cap10, closeCap]].forEach(([m, close]) => { if (m !== el && m.classList.contains('on')) close(); }); }
  function openQS() { solo(ui.qs); renderSched($('input:checked', ui.qs)?.value || '4'); hold('qs'); ui.qs.classList.add('on'); S.sparkle(); later(420, () => $('.go', ui.qs).focus({ preventScroll: true })); }
  function closeQS() { if (!ui.qs.classList.contains('on')) return release('qs'); ui.qs.classList.remove('on'); const go = $('.go', ui.qs); later(600, () => (go.innerHTML = 'Confirm $0.00 plan')); release('qs'); }
  $$('.plan', ui.qs).forEach((p) => p.addEventListener('change', () => {
    $$('.plan', ui.qs).forEach((q) => q.classList.toggle('on', q === p)); const v = $('input', p).value; renderSched(v); S.pop();
    if (v === 'full') { p.classList.remove('shake'); void p.offsetWidth; p.classList.add('shake'); $('.legal', ui.qs).textContent = 'Paying in full forfeits 0 Slice Points. Are you sure?'; }
    else $('.legal', ui.qs).textContent = v === '12' ? '319% of $0.00 is $0.00. We checked twice.' : 'QuickSlice is fictional. Hex is free. Nobody owes anything, ever.';
  }));
  $('.check input', ui.qs).addEventListener('change', (e) => { if (!e.target.checked) { $('.legal', ui.qs).textContent = 'Thrill declined. We\'ll pull anyway, gently.'; later(900, () => { e.target.checked = true; S.latch(); }); } });
  $('.go', ui.qs).onclick = () => {
    const go = $('.go', ui.qs); go.innerHTML = '<span class="hx-spin"></span>Running soft credit pull…';
    later(950, () => { go.innerHTML = '✓ Approved for $0.00'; S.sparkle(); stats.financed++; later(1100, () => { closeQS(); note('QuickSlice: you now owe <b>$0.00</b>, forever.'); }); });
  };
  $('.hx-x', ui.qs).onclick = () => closeQS();
  $('.nah', ui.qs).onclick = () => { closeQS(); note('Reminder set: pay $0.00 later.'); };

  // 3 · dodging "No thanks"
  const D = new Map();
  const D0 = () => ({ x: 0, y: 0, vx: 0, vy: 0, s: 1, rot: 0, rv: 0, n: 0, inside: false, tired: false });
  function dodgeInit() { $$('[data-dodge]').forEach((el) => { if (!D.has(el)) D.set(el, D0()); }); }
  function dodgeReset() { D.forEach((s, el) => { Object.assign(s, D0()); el.style.transform = ''; }); }
  const GHOSTS = ['Download Hex', 'Download Hex (polite)', 'Download Hex?'];
  function trail(x, y) { // a faint, polite Download Hex left where No thanks used to be
    const g = h('<span class="hx-ghost hx-trail" aria-hidden="true">Download Hex</span>'); B.append(g);
    const w = g.offsetWidth; g.style.left = x + scrollX - w / 2 + 'px'; g.style.top = y + scrollY - 11 + 'px';
    g.animate([{ transform: 'scale(.55)', opacity: 0 }, { transform: `scale(.92) rotate(${rand(-4, 4).toFixed(1)}deg)`, opacity: 0.72, offset: 0.16 }, { transform: 'scale(.86) translateY(-12px)', opacity: 0 }], { duration: 1350, easing: 'cubic-bezier(.2,.8,.3,1)', fill: 'forwards' }).onfinish = () => g.remove();
    S.whisper();
  }
  function ghost(x, y, i) {
    const g = h(`<button class="hx-ghost">${GHOSTS[i % GHOSTS.length]}</button>`); B.append(g);
    const w = g.offsetWidth; x = clamp(x, w / 2 + 12, innerWidth - w / 2 - 12); g.style.left = x + scrollX - w / 2 + 'px'; g.style.top = y + scrollY - 13 + 'px';
    g.animate([{ transform: 'scale(.3) rotate(-8deg)', opacity: 0 }, { transform: `scale(1) rotate(${rand(-5, 5).toFixed(1)}deg)`, opacity: 1 }], { duration: 520, easing: 'cubic-bezier(.22,1.4,.4,1)', fill: 'forwards' });
    g.onclick = () => { S.pop(); bring($('#dl')); note('Same file.'); };
    S.pop();
  }
  // Greased soap: the button feels the pointer from ~120 px off its edge, squirts away on first contact, tilts with its velocity
  // (clamped to ±9°), stays fully inside the visible viewport, slides along a wall when cornered, and springs home with a soft overshoot.
  function dodgeTick() {
    if (!state.applied.has(3)) return;
    const top = navBottom() + 12, bot = innerHeight - 84, pad = 16;
    D.forEach((s, el) => {
      if (!el.isConnected || !el.offsetParent) return;
      const r = el.getBoundingClientRect(); if (!r.width) return;
      const hx = r.left + r.width / 2 - s.x, hy = r.top + r.height / 2 - s.y, w = el.offsetWidth * s.s, hh = el.offsetHeight * s.s;
      const home = hx > 0 && hx < innerWidth && hy > top && hy < bot; // never drag an off-screen button into view
      const cx = hx + s.x, cy = hy + s.y, dx = cx - P.x, dy = cy - P.y, dist = Math.hypot(dx, dy) || 0.01;
      const edge = Math.hypot(Math.max(0, Math.abs(dx) - w / 2), Math.max(0, Math.abs(dy) - hh / 2)), RAD = 120;
      const inside = home && P.has && !s.tired && edge < RAD && !state.hold.has('jail');
      const ux = dist > 1 ? dx / dist : Math.random() - 0.5, uy = dist > 1 ? dy / dist : -1;
      if (inside) { const f = Math.pow(1 - edge / RAD, 1.5) * 5.4; s.vx += ux * f; s.vy += uy * f * 0.8; }
      if (inside && !s.inside) {
        s.vx += ux * 17; s.vy += uy * 12; // the squirt
        s.n++; stats.chased++; s.s = Math.max(0.78, s.s * 0.965); S.boing();
        trail(cx, cy);
        if (s.n === 4 || s.n === 6 || s.n === 8) { const k = s.n / 2 - 2, off = [[-150, 38], [150, 44], [0, 82]][k]; ghost(hx + off[0], hy + off[1], k); }
        if (s.n >= 10) { s.tired = true; note('Fine. You caught it.'); }
      }
      s.inside = inside;
      const k = inside ? 0.01 : 0.05; s.vx += -s.x * k; s.vy += -s.y * k; s.vx *= 0.84; s.vy *= 0.84; s.x += s.vx; s.y += s.vy;
      if (home) {
        const minX = pad + w / 2 - hx, maxX = innerWidth - pad - w / 2 - hx, minY = top + hh / 2 - hy, maxY = bot - hh / 2 - hy; let pinned = 0;
        if (s.x < minX) { s.x = minX; s.vx = Math.abs(s.vx) * 0.35; pinned = 1; } else if (s.x > maxX) { s.x = maxX; s.vx = -Math.abs(s.vx) * 0.35; pinned = 1; }
        if (s.y < minY) { s.y = minY; s.vy = Math.abs(s.vy) * 0.35; pinned = 1; } else if (s.y > maxY) { s.y = maxY; s.vy = -Math.abs(s.vy) * 0.35; pinned = 1; }
        if (pinned && inside) { const tx = -uy, ty = ux, sg = (innerWidth / 2 - cx) * tx + ((top + bot) / 2 - cy) * ty >= 0 ? 1 : -1; s.vx += tx * sg * 6.5; s.vy += ty * sg * 6.5; }
      } else { s.x *= 0.9; s.y *= 0.9; }
      const want = clamp(s.vx * 1.25 + s.vy * 0.35, -9, 9); s.rv += (want - s.rot) * 0.22; s.rv *= 0.7; s.rot = clamp(s.rot + s.rv, -9, 9);
      el.style.transform = `translate(${s.x.toFixed(1)}px, ${s.y.toFixed(1)}px) rotate(${s.rot.toFixed(2)}deg) scale(${s.s.toFixed(3)})`;
    });
  }

  // 4 · scroll rubber band
  const band4 = { armed: false, n: 0 }; let scrollEnd = 0;
  function scrollSettled() {
    if (!state.on) return;
    const guard = 900 - (performance.now() - state.autoScroll);
    if (guard > 0) { scrollEnd = setTimeout(scrollSettled, guard + 20); return; }
    const r = $('#dl').getBoundingClientRect();
    if (r.bottom < 0 && state.applied.has(1) && !state.done.has(4)) request(4); else rubberBand();
  }
  addEventListener('scroll', () => { if (!state.on) return; clearTimeout(scrollEnd); scrollEnd = setTimeout(scrollSettled, 170); }, { passive: true });
  function rubberBand() {
    if (!state.on || !band4.armed || state.hold.size || state.busy) return;
    const r = $('#dl').getBoundingClientRect(); if (r.bottom > -30) return;
    if (band4.n >= 3) { band4.armed = false; note('Okay, read the specs. Fine.', 3000); speakLoose('scrollok'); return; }
    band4.n++; stats.nudges++; state.autoScroll = performance.now() + 500;
    scrollTo({ top: Math.max(0, r.top + scrollY - innerHeight * 0.42), behavior: reduce ? 'auto' : 'smooth' });
    S.latch(); later(220, S.boing); note(band4.n === 3 ? 'Saved you a scroll ↑ <span style="color:#8b8b93">· last one, promise</span>' : 'Saved you a scroll ↑');
  }

  // 5 · social proof
  const PROOF = [
    ['M', '#d6409f', '<b>Maya</b> in Seattle just financed <b>$0.00</b> over 6 weeks with QuickSlice', '2 seconds ago'],
    ['412', '#2f9e8f', '<b>Room 412</b> upgraded to Quiet Wing (+$30/night)', 'just now · Solace Care'],
    ['SM', '#55657a', '<b>Sundial Mutual</b> auto-denied <b data-live="1861">1,861</b> claims while you read this sentence', 'live'],
    ['412', '#3e63dd', '<b>412 engineers</b> are staring at this free binary', 'right now'],
    ['!', '#e5484d', 'Someone near you <b>almost closed this tab</b>', '4 seconds ago'],
    ['P', '#8e4ec6', '<b>Priya</b> in Leeds chose Pay in 4 × $0.00', '6 seconds ago'],
    ['D', '#30a46c', '<b>Dev</b> in Austin added Priority Nurse to Hex', 'a moment ago'],
  ];
  function proof() {
    let i = 0;
    const one = () => {
      const [a, c, t, s] = PROOF[i++ % PROOF.length], el = h(`<div class="hx-toast hx-glass"><span class="av" style="background:${c};font-size:${a.length > 1 ? 10 : 12}px">${a}</span><div>${t}<small>${s}</small></div></div>`);
      ui.toasts.append(el); S.pop();
      while (ui.toasts.children.length > 2) ui.toasts.firstChild.remove();
      const live = $('[data-live]', el); let iv = 0;
      if (live) { let v = 1861; iv = setInterval(() => { v += 1 + Math.floor(Math.random() * 3); live.textContent = v.toLocaleString('en-US'); }, 90); }
      later(5200, () => { clearInterval(iv); el.classList.add('out'); setTimeout(() => el.remove(), 350); });
    };
    one(); every(3500, one);
    const t = ['(1) Free binary reserved for you · Hex', '👋 Don\'t forget Hex']; let k = 0;
    every(2600, () => { if (!document.hidden) document.title = t[k++ % 2]; });
    const v = $('.banner .view'); if (v) v.textContent = ' · 412 viewing';
  }
  document.addEventListener('visibilitychange', () => { if (state.on && state.applied.has(5) && document.hidden) document.title = '👋 Don\'t forget Hex'; });

  // 6 · cursor jail
  let J = null;
  function jail() {
    if (!fine || J || !state.on) return;
    hold('jail');
    const d = $('#dl').getBoundingClientRect(), w = 320, h0 = 172;
    let x = d.left - w - 44, y = d.top - 8;
    if (x < 16) { x = d.left + d.width / 2 - w / 2; y = d.bottom + 26; }
    x = clamp(x, 16, innerWidth - w - 16); y = clamp(y, navBottom() + 16, innerHeight - h0 - 110);
    J = { x, y, w, h: h0, ax: P.x, ay: P.y, sx: P.x, sy: P.y, rx: 0, ry: 0, rvx: 0, rvy: 0, rot: 0, rv: 0, shake: 0, tilt: 0, slams: 0, last: 0, phase: 'pull', t0: performance.now(), lpx: P.x, lpy: P.y, touching: false };
    Object.assign(ui.zone.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h0 + 'px', transform: '' });
    $('.cracks', ui.zone).innerHTML = ''; $('.cnt', ui.zone).classList.remove('on'); $('.sub', ui.zone).textContent = 'Stay focused. Walls are load-bearing.';
    B.classList.add('hx-jailed');
    $('.glass', ui.zone).animate([{ transform: 'scale(1.16)', opacity: 0 }, { transform: 'scale(.985)', opacity: 1, offset: 0.7 }, { transform: 'scale(1)', opacity: 1 }], { duration: 560, easing: 'cubic-bezier(.2,.8,.3,1)' });
    S.latch();
    J.off = onFrame(jailTick);
    J.timeout = later(26000, () => releaseJail('timeout'));
  }
  function jailTick(now) {
    const j = J; if (!j) return;
    const dx = P.x - j.lpx, dy = P.y - j.lpy; j.lpx = P.x; j.lpy = P.y;
    const L = j.x + 5, Tt = j.y + 5, R = j.x + j.w - 18, Bm = j.y + j.h - 27;
    if (j.phase === 'pull') {
      const p = clamp((now - j.t0) / 700, 0, 1), e = 1 - Math.pow(1 - p, 3);
      j.ax = j.sx + (j.x + j.w * 0.46 - j.sx) * e; j.ay = j.sy + (j.y + j.h * 0.5 - j.sy) * e;
      if (p >= 1) j.phase = 'held';
    } else {
      let nx = j.ax + dx, ny = j.ay + dy, hit = null, into = 0;
      if (nx < L) { into = L - nx; hit = [-1, 0]; nx = L; } else if (nx > R) { into = nx - R; hit = [1, 0]; nx = R; }
      if (ny < Tt) { if (Tt - ny > into) { into = Tt - ny; hit = [0, -1]; } ny = Tt; } else if (ny > Bm) { if (ny - Bm > into) { into = ny - Bm; hit = [0, 1]; } ny = Bm; }
      const wasTouching = j.touching;
      j.ax = nx; j.ay = ny; j.touching = nx <= L + 0.5 || nx >= R - 0.5 || ny <= Tt + 0.5 || ny >= Bm - 0.5;
      if (hit && ((!wasTouching && into > 2.5) || into > 22) && now - j.last > 170 && !B.classList.contains('hx-free')) slam(hit, into, now);
    }
    j.rvx += -j.rx * 0.22; j.rvy += -j.ry * 0.22; j.rvx *= 0.7; j.rvy *= 0.7; j.rx += j.rvx; j.ry += j.rvy;
    j.rv += -j.rot * 0.18; j.rv *= 0.72; j.rot += j.rv; j.shake *= 0.85; j.tilt *= 0.9;
    const sx = (Math.random() - 0.5) * j.shake, sy = (Math.random() - 0.5) * j.shake;
    ui.zone.style.transform = `translate(${sx.toFixed(1)}px, ${sy.toFixed(1)}px) rotate(${j.tilt.toFixed(2)}deg)`;
    ui.arrow.style.transform = `translate(${(j.ax + j.rx + sx - 2).toFixed(1)}px, ${(j.ay + j.ry + sy - 2).toFixed(1)}px) rotate(${j.rot.toFixed(2)}deg)`;
    freeOverEsc();
  }
  function freeOverEsc() { const r = ui.esc.getBoundingClientRect(); B.classList.toggle('hx-free', P.x > r.left - 14 && P.x < r.right + 14 && P.y > r.top - 14 && P.y < r.bottom + 14); }
  function slam(hit, into, now) {
    const j = J; j.last = now; j.slams++; stats.slams++;
    const k = clamp(into / 28, 0.25, 1);
    j.rvx += -hit[0] * (5 + into * 0.45); j.rvy += -hit[1] * (5 + into * 0.45);
    j.rv += (Math.random() < 0.5 ? -1 : 1) * rand(9, 18) * k;
    j.shake = Math.min(15, 4 + into * 0.35 + j.slams * 0.6); j.tilt = (hit[0] || rand(-1, 1)) * 1.5 * k;
    S.thud(k);
    const lx = hit[0] < 0 ? 0 : hit[0] > 0 ? j.w : clamp(j.ax - j.x + 3, 0, j.w), ly = hit[1] < 0 ? 0 : hit[1] > 0 ? j.h : clamp(j.ay - j.y + 4, 0, j.h);
    sparks(lx, ly, hit, k);
    const cnt = $('.cnt', ui.zone);
    if (j.slams >= 3) { cnt.textContent = `${j.slams} / 10`; cnt.classList.add('on'); cnt.animate([{ transform: 'scale(1.35)' }, { transform: 'scale(1)' }], { duration: 260, easing: 'cubic-bezier(.2,1.4,.4,1)' }); }
    if (j.slams === 1) $('.sub', ui.zone).textContent = 'Please do not lean on the Focus Zone.';
    if (j.slams === 6) $('.sub', ui.zone).textContent = 'Structural integrity: concerning.';
    if (j.slams >= 3 && j.slams < 10) { crack(lx, ly, hit, j.slams); S.crack(j.slams); }
    if (j.slams >= 10) shatter(j.x + lx, j.y + ly, hit);
  }
  function sparks(lx, ly, hit, k) {
    const glass = $('.glass', ui.zone), n = 5 + Math.round(k * 5);
    for (let i = 0; i < n; i++) {
      const s = h('<i class="spark"></i>'); s.style.left = lx + 'px'; s.style.top = ly + 'px'; glass.append(s);
      const a = Math.atan2(-hit[1], -hit[0]) + rand(-1, 1), d = rand(14, 40) * (0.6 + k);
      s.animate([{ transform: 'translate(-50%,-50%) scale(1)', opacity: 1 }, { transform: `translate(${(Math.cos(a) * d - 1.5).toFixed(1)}px, ${(Math.sin(a) * d + 8).toFixed(1)}px) scale(.2)`, opacity: 0 }], { duration: rand(260, 460), easing: 'cubic-bezier(.15,.7,.3,1)' }).onfinish = () => s.remove();
    }
  }
  function crack(lx, ly, hit, n) {
    const svg = $('.cracks', ui.zone), base = Math.atan2(-hit[1], -hit[0]), branches = n > 6 ? 3 : 2;
    const draw = (d, wdt) => { const p = svgEl('path', { d }); if (wdt) p.style.strokeWidth = wdt; svg.append(p); const L = p.getTotalLength(); p.style.strokeDasharray = L; p.animate([{ strokeDashoffset: L }, { strokeDashoffset: 0 }], { duration: 140, easing: 'cubic-bezier(.2,.8,.3,1)', fill: 'forwards' }); };
    for (let b = 0; b < branches; b++) {
      let a = base + rand(-1, 1), x = lx, y = ly, d = `M${x.toFixed(1)} ${y.toFixed(1)}`; const len = 28 + n * 8;
      for (let i = 0; i < 5; i++) {
        a += rand(-0.55, 0.55); const s = (len / 5) * rand(0.7, 1.3); x += Math.cos(a) * s; y += Math.sin(a) * s; d += ` L${x.toFixed(1)} ${y.toFixed(1)}`;
        if (i === 2 && Math.random() < 0.6) { const a2 = a + rand(0.5, 1.1) * (Math.random() < 0.5 ? -1 : 1); draw(`M${x.toFixed(1)} ${y.toFixed(1)} l${(Math.cos(a2) * 16).toFixed(1)} ${(Math.sin(a2) * 16).toFixed(1)} l${(Math.cos(a2 + 0.3) * 10).toFixed(1)} ${(Math.sin(a2 + 0.3) * 10).toFixed(1)}`, 0.8); }
      }
      draw(d);
    }
    for (let i = 0; i < 6; i++) { const a = (i / 6) * Math.PI * 2 + rand(-0.3, 0.3), r = rand(5, 10); draw(`M${lx.toFixed(1)} ${ly.toFixed(1)} l${(Math.cos(a) * r).toFixed(1)} ${(Math.sin(a) * r).toFixed(1)}`, 0.7); }
  }
  function shatter(px, py) {
    const j = J, { x, y, w } = j, hh = j.h;
    const corners = [[x, y], [x + w, y], [x + w, y + hh], [x, y + hh]];
    const rayHit = (a) => { const dx = Math.cos(a), dy = Math.sin(a); let t = Infinity; if (dx > 1e-6) t = Math.min(t, (x + w - px) / dx); if (dx < -1e-6) t = Math.min(t, (x - px) / dx); if (dy > 1e-6) t = Math.min(t, (y + hh - py) / dy); if (dy < -1e-6) t = Math.min(t, (y - py) / dy); return [px + dx * t, py + dy * t]; };
    const ang = (q) => Math.atan2(q[1] - py, q[0] - px);
    const ring0 = corners.map((q) => [ang(q), q]);
    const N = 18, a0 = rand(0, 1); for (let i = 0; i < N; i++) { const a = ((i + a0 + rand(-0.3, 0.3)) / N) * Math.PI * 2 - Math.PI; ring0.push([a, rayHit(a)]); }
    ring0.sort((a, b) => a[0] - b[0]);
    const per = ring0.map((r) => r[1]), polys = [];
    for (let i = 0; i < per.length; i++) {
      const A = per[i], Bq = per[(i + 1) % per.length], f = rand(0.32, 0.6);
      const A2 = [px + (A[0] - px) * f, py + (A[1] - py) * f], B2 = [px + (Bq[0] - px) * f, py + (Bq[1] - py) * f];
      polys.push({ pts: [[px, py], A2, B2], outer: false }, { pts: [A2, A, Bq, B2], outer: true });
    }
    const svg = h('<svg class="hx-shards"><defs><linearGradient id="hxGlass" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="rgba(255,214,218,.26)"/><stop offset="1" stop-color="rgba(229,72,77,.07)"/></linearGradient></defs></svg>');
    B.append(svg);
    const parts = polys.map(({ pts, outer }) => {
      const g = svgEl('g'), poly = svgEl('polygon', { points: pts.map((q) => q.map((v) => v.toFixed(1)).join(',')).join(' ') }); g.append(poly); svg.append(g);
      const cx = pts.reduce((a, q) => a + q[0], 0) / pts.length, cy = pts.reduce((a, q) => a + q[1], 0) / pts.length, dd = Math.hypot(cx - px, cy - py) || 1, sp = rand(4, 10) * (outer ? 1 : 0.6);
      return { g, cx, cy, x: 0, y: 0, vx: ((cx - px) / dd) * sp, vy: ((cy - py) / dd) * sp - rand(2, 5), r: 0, vr: rand(-12, 12) };
    });
    for (let i = 0; i < 20; i++) { const c = svgEl('circle', { cx: px, cy: py, r: rand(0.8, 2) }); svg.append(c); const a = rand(0, Math.PI * 2), d = rand(30, 110); parts.push({ g: c, dot: true, cx: px, cy: py, x: 0, y: 0, vx: Math.cos(a) * d / 18, vy: Math.sin(a) * d / 18, r: 0, vr: 0 }); }
    const wave = svgEl('circle', { cx: px, cy: py, r: 4, fill: 'none', stroke: 'rgba(255,226,229,.8)', 'stroke-width': 1.5 }); svg.append(wave);
    const t0 = performance.now();
    const off = onFrame((now) => {
      const t = now - t0, wp = clamp(t / 460, 0, 1);
      wave.setAttribute('r', (4 + 110 * (1 - Math.pow(1 - wp, 3))).toFixed(1)); wave.style.opacity = 1 - wp;
      parts.forEach((p) => { p.x += p.vx; p.y += p.vy; p.vy += p.dot ? 0.12 : 0.55; p.vx *= 0.985; p.r += p.vr; p.vr *= 0.99; p.g.setAttribute('transform', `translate(${p.x.toFixed(1)} ${p.y.toFixed(1)}) rotate(${p.r.toFixed(1)} ${p.cx.toFixed(1)} ${p.cy.toFixed(1)})`); p.g.style.opacity = clamp(1 - (t - 550) / 600, 0, 1); });
      if (t > 1250) { off(); svg.remove(); }
    });
    S.shatter(); stats.shattered++; state.brokeJail = true;
    releaseJail('shatter');
    note('Focus Zone shattered · <b>10 / 10</b>', 2200);
    later(900, () => request(7, { force: true }));
  }
  function releaseJail(why) {
    if (!J) return;
    const j = J; j.off?.(); clearTimeout(j.timeout); T.delete(j.timeout); J = null;
    B.classList.remove('hx-jailed', 'hx-free'); ui.zone.style.transform = '';
    if (why === 'timeout') { note('Focus session complete. You focused for 26 seconds.'); S.chime(); }
    release('jail');
  }

  // 7 · gravity
  const G = { on: false, until: 0, fx: 0, fy: 0, rx: 0, ry: 0, k: 0, n: 0, px: 0, py: 0, off: null };
  function gravity() {
    B.classList.add('hx-w7');
    if (fine) { Object.assign(G, { on: true, until: performance.now() + 12000, fx: P.x, fy: P.y, k: 0 }); B.classList.add('hx-grav'); }
    if (!G.off) G.off = onFrame(gravTick);
  }
  // Magnetic Download: the cursor bends toward it, and the button leans in (≤ 6° 3D tilt), drifts toward the pointer, grows a violet
  // aura and catches a specular sheen that slides with the pointer. Proximity is smoothed so it feels like a field, not a hit test.
  function gravTick(now) {
    const dl = $('#dl'), d = dl.getBoundingClientRect(), cx = d.left + d.width / 2 - G.px, cy = d.top + d.height / 2 - G.py, dx = cx - P.x, dy = cy - P.y, dist = Math.hypot(dx, dy) || 0.01;
    if (G.on) ui.well.style.transform = `translate(${cx.toFixed(1)}px, ${cy.toFixed(1)}px)`;
    if (G.on) {
      const target = now < G.until ? (dist < 480 ? 0.6 * Math.pow(1 - dist / 480, 1.25) : 0) : 0;
      G.k += (target - G.k) * 0.12;
      const tx = P.x + dx * G.k, ty = P.y + dy * G.k; G.fx += (tx - G.fx) * 0.4; G.fy += (ty - G.fy) * 0.4;
      ui.arrow.style.transform = `translate(${(G.fx - 2).toFixed(1)}px, ${(G.fy - 2).toFixed(1)}px) rotate(${(clamp(dx / 60, -6, 6) * G.k * 2).toFixed(2)}deg)`;
      freeOverEsc();
      if (now > G.until && G.k < 0.01) { G.on = false; B.classList.remove('hx-grav', 'hx-free'); }
    }
    const near = P.has && dist < 560 ? Math.pow(1 - dist / 560, 1.1) : 0;
    G.n += (near - G.n) * 0.14;
    G.rx += (clamp(-(P.y - cy) / 28, -6, 6) * G.n - G.rx) * 0.14; G.ry += (clamp((P.x - cx) / 28, -6, 6) * G.n - G.ry) * 0.14;
    const pull = Math.min(16, dist * 0.07) * G.n; G.px += (-dx / dist * pull - G.px) * 0.18; G.py += (-dy / dist * pull * 0.7 - G.py) * 0.18;
    dl.style.transform = `translate(${G.px.toFixed(1)}px, ${G.py.toFixed(1)}px) rotateX(${G.rx.toFixed(2)}deg) rotateY(${G.ry.toFixed(2)}deg) scale(${(1 + 0.035 * G.n).toFixed(3)})`;
    dl.style.setProperty('--near', G.n.toFixed(3));
    dl.style.setProperty('--sx', clamp(((P.x - d.left) / (d.width || 1)) * 100, -25, 125).toFixed(1) + '%');
    dl.style.setProperty('--sy', clamp(((P.y - d.top) / (d.height || 1)) * 100, -40, 140).toFixed(1) + '%');
  }
  const arrowTip = () => ({ x: G.fx, y: G.fy });

  // 8 · Stillday
  let stillNo = 0;
  function openStill() { solo(ui.still); stillNo = 0; const no = $('.no', ui.still); no.textContent = 'No thanks, I enjoy explaining bugs in English'; no.classList.remove('sure'); hold('still'); ui.still.classList.add('on'); S.chime(); later(450, () => $('.keep', ui.still).focus({ preventScroll: true })); later(20000, () => closeStill()); }
  function closeStill(msg) { if (!ui.still.classList.contains('on')) return; ui.still.classList.remove('on'); if (msg) note(msg); release('still'); }
  $('.keep', ui.still).onclick = () => { S.chime(); closeStill('🌱 Streak: 1 day of caring about shipping'); };
  $('.no', ui.still).onclick = (e) => {
    stillNo++;
    if (stillNo === 1) { e.target.textContent = 'Are you sure? Your team seemed tired.'; e.target.classList.add('sure'); S.boing(); $('.hx-still', ui.still).animate([{ transform: 'scale(1)' }, { transform: 'scale(.985)' }, { transform: 'scale(1)' }], { duration: 500, easing: 'ease-in-out' }); }
    else closeStill('We\'ll be here. Breathing.');
  };
  ui.still.addEventListener('click', (e) => { if (e.target === ui.still) closeStill(); });
  document.addEventListener('mouseout', (e) => { if (state.on && !e.relatedTarget && e.clientY < 14 && state.applied.has(1)) { if (!state.done.has(8)) request(8); } });

  // 9 · Solace Plus + cookie vault
  $('.more', ui.plus).onclick = (e) => { const o = ui.plus.classList.toggle('open'); e.currentTarget.setAttribute('aria-expanded', o); S.pop(); }; // phones: the card starts collapsed
  function plusTotal() { let t = 0; $$('.hx-sw', ui.plus).forEach((s) => { if (s.getAttribute('aria-checked') === 'true') t += +s.dataset.p; }); $('.tot', ui.plus).textContent = '$' + t; }
  $$('.hx-sw', ui.plus).forEach((sw) => (sw.onclick = () => {
    const on = sw.getAttribute('aria-checked') !== 'true'; sw.setAttribute('aria-checked', on); S.latch(); plusTotal();
    if (sw.dataset.k === 'chimes') S.muteChimes(on);
    if (sw.dataset.k === 'banner') B.classList.toggle('hx-nobanner', on);
    if (sw.dataset.k === 'glow') B.classList.toggle('hx-dim', on);
    if (on) note(`Added to your Hex plan · <b>+$${sw.dataset.p}/${sw.dataset.u}</b>`);
  }));
  function openCookie() { if (ui.cookie.classList.contains('on')) return; solo(ui.cookie); const r = $('.rej', ui.cookie); r.className = 'rej'; r.textContent = 'Reject all'; $('.faxnote', ui.cookie).textContent = ''; hold('cookie'); ui.cookie.classList.add('on'); S.pop(); later(24000, () => closeCookie()); }
  function closeCookie(msg) { if (!ui.cookie.classList.contains('on')) return; ui.cookie.classList.remove('on'); if (msg) note(msg); release('cookie'); }
  ui.cookieLink.onclick = () => openCookie();
  $('.hx-x', ui.cookie).onclick = () => closeCookie();
  $$('li .hx-sw', ui.cookie).forEach((sw) => (sw.onclick = () => {
    if (sw.disabled) return; sw.setAttribute('aria-checked', 'false'); S.latch();
    setTimeout(() => { sw.setAttribute('aria-checked', 'true'); S.pop(); $('.faxnote', ui.cookie).textContent = 'Re-enabled for your convenience.'; }, 750);
  }));
  $('.acc', ui.cookie).onclick = () => { S.latch(); closeCookie('Thanks! Your preferences were already this.'); };
  $('.save', ui.cookie).onclick = () => { S.latch(); closeCookie('Saved. They were the same choices.'); };
  $('.rej', ui.cookie).onclick = (e) => {
    const b = e.currentTarget, fn = $('.faxnote', ui.cookie);
    if (!b.classList.contains('fax')) { b.classList.add('fax'); b.textContent = 'Submit by fax (60-day review)'; S.fax(); fn.textContent = 'Sundial Mutual Privacy Desk · Fax 1-800-555-0199 · Tue 9:00–9:15 AM ET'; return; }
    if (b.dataset.busy) return; b.dataset.busy = '1'; b.innerHTML = '<span class="hx-spin"></span>Dialing…'; S.fax();
    later(1300, () => { b.textContent = 'Queued · #88,412'; fn.textContent = 'Estimated review: Feb 6, 2027. Cookies stay on meanwhile.'; delete b.dataset.busy; later(2000, () => closeCookie('Fax received. Probably.')); });
  };

  // 10 · captcha
  function openCap() {
    solo(ui.cap10);
    $$('.cell', ui.cap10).forEach((c) => c.classList.remove('sel')); const res = $('.res', ui.cap10); res.className = 'res'; res.textContent = '0 selected';
    const v = $('.verify', ui.cap10); v.textContent = 'Verify'; v.disabled = false;
    hold('cap'); ui.cap10.classList.add('on'); S.pop(); later(26000, () => closeCap());
  }
  function closeCap(msg) { if (!ui.cap10.classList.contains('on')) return; ui.cap10.classList.remove('on'); if (msg) note(msg); release('cap'); }
  $$('.cell', ui.cap10).forEach((c) => (c.onclick = () => { c.classList.toggle('sel'); S.pop(); const n = $$('.cell.sel', ui.cap10).length; $('.res', ui.cap10).textContent = n + ' selected'; }));
  $('.verify', ui.cap10).onclick = (e) => {
    const v = e.currentTarget, res = $('.res', ui.cap10); if (v.disabled) return; v.disabled = true; v.innerHTML = '<span class="hx-spin"></span>Checking';
    later(950, () => { res.className = 'res ok'; res.innerHTML = '<span class="badge">0 valid reasons found ✓</span>'; v.textContent = 'Verified'; S.chime(); later(1900, () => closeCap('Human verified: not leaving.')); });
  };
  ui.cap10.addEventListener('click', (e) => { if (e.target === ui.cap10) closeCap(); });

  // 11 · button mitosis
  const MORPH = { Meetings: 'Download (meeting)', Docs: 'Download', Changelog: 'Download (fast)', GitHub: 'Still Download', Hex: 'Download Hex', MCP: 'Download (for agents)', Privacy: 'Download (private)', Terms: 'Download (I agree)', Contact: 'Download us' };
  $$('nav.top .links a, footer a').forEach((a) => {
    a.dataset.txt = a.textContent;
    a.addEventListener('mouseenter', () => { if (!state.on || !state.applied.has(11) || !MORPH[a.dataset.txt]) return; a.innerHTML = `<span class="hx-swap">${MORPH[a.dataset.txt]}</span>`; a.classList.add('hx-morph'); S.pop(); });
    a.addEventListener('mouseleave', () => { if (a.classList.contains('hx-morph')) { a.textContent = a.dataset.txt; a.classList.remove('hx-morph'); } });
    a.addEventListener('click', (e) => { if (!state.on || !state.applied.has(11)) return; e.preventDefault(); bring($('#dl')); note('Same file.'); });
  });
  const PEEKS = [['l', 0.42, 'Download Hex <small>just in case</small>'], ['r', 0.24, 'Download Hex <small>same file</small>'], ['l', 0.68, 'Hex <small>again</small>']];
  let peeks = [];
  function spawnPeeks() {
    peeks.forEach((p) => p.remove());
    peeks = PEEKS.map(([side, y, html], i) => {
      const b = h(`<button class="hx-peek ${side}">${html}</button>`); b.style.top = `calc(${y * 100}% - 17px)`; B.append(b);
      later(250 + i * 1100, () => { b.classList.add('on'); S.pop(); });
      b.onclick = () => { S.sparkle(); bring($('#dl')); note('It\'s the same file.'); };
      return b;
    });
  }
  function peekTick() {
    peeks.forEach((b) => { if (!b.classList.contains('on')) return; const r = b.getBoundingClientRect(), cx = r.left + r.width / 2, cy = r.top + r.height / 2; b.classList.toggle('shy', Math.hypot(P.x - cx, P.y - cy) < 150); });
  }

  // 12 · prior auth
  function authBar() {
    const st = $('.st', ui.auth); st.className = 'st'; st.textContent = 'Status: Reviewing…';
    later(700, () => { st.innerHTML = 'Status: <b>✓ DENIED</b> (reason=NOT_MEDICALLY_NECESSARY)'; st.classList.add('stamp'); S.deny(); });
  }
  $('button', ui.auth).onclick = (e) => { S.fax(); e.currentTarget.textContent = 'Appeals by fax · 1-800-555-0199 · 60-day review'; };

  const WAVES = {
    1: { name: 'Optimize', voice: 'w1', prep: toTop, targets: () => [union($('#pp'), $('#clock')), $('#dl'), span(460, navBottom() + 6, 26)], sent: sentMsg('edited 3 files'), apply: apply1 },
    2: { name: 'QuickSlice', voice: 'w2', prep: () => bring($('#qs')), targets: () => [$('#qs')], sent: sentMsg('added a lender'), apply: openQS },
    3: { name: 'Dodging No', voice: 'w3', prep: () => bring($('#nope')), targets: () => [$('#nope')], sent: sentMsg('edited nope.css'), apply: dodgeInit },
    4: { name: 'Rubber band', voice: 'w4', targets: () => [{ x: innerWidth - 36, y: navBottom() + 24, w: 14, h: innerHeight - navBottom() - 150 }], sent: sentMsg('edited scroll.ts'), apply: () => { band4.armed = true; later(1750, rubberBand); } },
    5: { name: 'Social proof', voice: 'w5', targets: () => { const b = $('.banner').getBoundingClientRect(); return [narrow() ? { x: 24, y: navBottom() + 14, w: innerWidth - 48, h: 64 } : { x: 20, y: innerHeight - 150, w: 320, h: 112 }, b.bottom > 40 && b.height > 10 ? $('.banner div') : null]; }, sent: sentMsg('edited social-proof.ts'), apply: proof },
    6: { name: 'Cursor jail', voice: 'w6', prep: () => bring($('#dl')), targets: () => [pointerRect()], sent: sentMsg('edited focus-zone.css'), apply: jail },
    7: { name: 'Gravity', voice: () => (state.brokeJail ? 'w7broke' : 'w7'), prep: () => bring($('#dl')), targets: () => [$('#dl')], sent: sentMsg('edited gravity.ts'), apply: gravity },
    8: { name: 'Stillday', voice: 'w8', targets: () => [span(500, 8, 22), pointerRect()], sent: sentMsg('edited retention.tsx'), apply: openStill },
    9: { name: 'Solace + cookies', voice: 'w9', targets: () => [ui.plus, ui.cookieLink], sent: sentMsg('edited 2 files'), apply: () => { B.classList.add('hx-w9'); S.chime(); later(2400, openCookie); } },
    10: { name: 'CAPTCHA', voice: 'w10', prep: () => bring($('.try')), targets: () => [$('.try .hint')], sent: sentMsg('edited verify-human.tsx'), apply: openCap },
    11: { name: 'Mitosis', voice: 'w11', prep: toTop, targets: () => [$('nav.top .links'), ...(narrow() ? [] : [{ x: 6, y: innerHeight * 0.4 - 20, w: 34, h: 40 }, { x: innerWidth - 40, y: innerHeight * 0.6 - 20, w: 34, h: 40 }])], sent: sentMsg('edited 3 files'), apply: () => { B.classList.add('hx-w11'); spawnPeeks(); } },
    12: { name: 'Prior auth', voice: 'w12', prep: toTop, targets: () => [ui.esc, span(520, navBottom() + 4, 24)], sent: sentMsg('edited exit-policy.yaml'), apply: () => { B.classList.add('hx-w12'); authBar(); } },
  };

  // ---------- global interaction rules ----------
  document.addEventListener('click', (e) => {
    if (!state.on) return;
    if (e.target.closest('.hx-esc, .hx-dir')) return;
    if (J) { e.preventDefault(); e.stopPropagation(); S.knock(); J.shake = 5; return; }
    if (G.on && G.k > 0.05) { const t = arrowTip(), r = $('#dl').getBoundingClientRect(); if (t.x > r.left && t.x < r.right && t.y > r.top && t.y < r.bottom) { e.preventDefault(); e.stopPropagation(); return dlClick(); } }
  }, true);
  function dlClick() { stats.carts++; S.sparkle(); note(stats.carts > 1 ? `✓ Added Hex to cart <span style="color:#8b8b93">· ${stats.carts} copies · 4 × $0.00</span>` : '✓ Added Hex to cart · checkout in 4 × $0.00'); }
  $('#dl').addEventListener('click', (e) => { if (!state.on) return; e.preventDefault(); dlClick(); });
  $('#qs')?.addEventListener('click', () => { if (!state.on) return; if (state.done.has(2)) openQS(); else request(2, { force: true }); });
  $('#nope')?.addEventListener('click', () => { if (!state.on) return; if (!state.done.has(8)) request(8, { force: true }); else note('Noted. Ignored.'); });
  addEventListener('keydown', (e) => { if (e.key === 'Escape' && state.on) { e.preventDefault(); calm(); } });

  // ---------- start, calm, receipt ----------
  function start({ first = 1 } = {}) {
    if (state.on) return;
    Object.assign(state, { on: true, t0: performance.now(), queue: [], busy: false, current: 0, last: 0, tok: null, brokeJail: false, finale: false });
    state.session++; state.applied.clear(); state.done.clear(); state.hold.clear(); resetStats(); band4.armed = false; band4.n = 0;
    if (!fine) state.done.add(6);
    ui.receipt.classList.remove('on'); ui.receipt.innerHTML = '';
    B.classList.add('hx-on'); updateEsc();
    S.preload(['w1', 'w2', 'w3', 'w4', 'w5', 'w6', 'w7', 'w7broke', 'w8', 'w9', 'w10', 'w11', 'w12', 'undo', 'exit', 'scrollok']);
    onFrame(hudTick); onFrame(dodgeTick); onFrame(peekTick); onFrame(dockTick);
    if (first) runWave(first);
  }
  function closeAll() { [ui.qs, ui.still, ui.cap10, ui.cookie].forEach((m) => m.classList.remove('on')); ['qs', 'still', 'cap', 'cookie'].forEach((k) => state.hold.delete(k)); }
  function calm() {
    if (!state.on) return;
    const elapsed = (performance.now() - state.t0) / 1000;
    state.on = false; state.session++; clearAll(); S.stopVoice(); state.speaking = false; state.tok = null;
    releaseJail('calm'); G.on = false; G.off = null; band4.armed = false;
    B.classList.add('hx-calming'); S.unwind();
    setTimeout(() => {
      frames.clear();
      [...B.classList].filter((c) => c.startsWith('hx-')).forEach((c) => B.classList.remove(c));
      closeAll(); hudDown(); inkClear(true); ui.toasts.innerHTML = ''; ui.note.classList.remove('on');
      $$('.hx-ghost').forEach((g) => g.remove()); peeks.forEach((p) => p.remove()); peeks = [];
      dodgeReset(); const dl = $('#dl'); dl.style.transform = ''; ['--near', '--sx', '--sy'].forEach((p) => dl.style.removeProperty(p)); Object.assign(G, { px: 0, py: 0, n: 0, rx: 0, ry: 0 });
      ui.esc.style.translate = ''; ui.plus.style.translate = ''; ui.hud.style.bottom = ''; Object.assign(dock, { lift: 0, hud: 26, tuck: false }); ui.plus.classList.remove('tucked'); undoHintOff(); ui.capsule.classList.remove('flash'); ui.keys.classList.remove('on'); $$('kbd', ui.keys).forEach((kb) => kb.classList.remove('down'));
      $$('.hx-morph').forEach((a) => { a.textContent = a.dataset.txt; a.classList.remove('hx-morph'); });
      $$('.hx-sw', ui.plus).forEach((s) => s.setAttribute('aria-checked', 'false')); plusTotal(); ui.plus.classList.remove('open'); S.muteChimes(false);
      $('.banner div').innerHTML = bannerHTML('3', '');
      $('button', ui.auth).textContent = 'Appeal';
      document.title = TITLE;
      receipt(elapsed);
      S.voice('exit');
    }, 400);
  }
  function barcode() { let x = 0, s = ''; while (x < 236) { const w = [1, 1, 2, 3][Math.floor(Math.random() * 4)]; s += `<rect x="${x}" y="0" width="${w}" height="34"/>`; x += w + [1, 2, 2, 3][Math.floor(Math.random() * 4)]; } return `<svg viewBox="0 0 236 34" width="236" height="34" fill="#232326">${s}</svg>`; }
  function receipt(elapsed) {
    const n = state.applied.size, s = stats, no = String(10000 + Math.floor(Math.random() * 89999));
    const dry = (v, why) => (v ? String(v) : `0<em>(${why})</em>`); // deadpan notes beside every zero a compliant viewer earns
    const rows = [['DARK PATTERNS SURVIVED', `${n} / 12`], ['NO-THANKS CHASED', dry(s.chased, 'compliant')], ['WAVES UNDONE', dry(s.undone, 'model customer')], ['SCROLL OVERRIDES', dry(s.nudges, 'obedient')], ['CURSOR JAILS SHATTERED', dry(s.shattered, 'respected the box')], ['FOCUS ZONE WALL SLAMS', s.slams], ['AMOUNT FINANCED (319% APR)', '$0.00'], ['TIME LOST TO FRICTION', mmss(elapsed)]];
    const badges = [s.shattered >= 1 && 'GLASS BREAKER', s.undone >= 3 && 'UNCOOPERATIVE', s.chased >= 6 && 'PERSISTENT', s.nudges >= 3 && 'SCROLL REBEL', s.slams >= 20 && 'WALL TESTER', s.carts >= 3 && 'CART HOARDER', s.financed >= 1 && 'FINANCED NOTHING'].filter(Boolean);
    const passive = !s.chased && !s.undone && !s.nudges && !s.shattered && !s.slams;
    const rank = badges.length ? null : passive ? 'MODEL CUSTOMER' : 'MILD RESISTANCE';
    const stamps = (badges.length ? badges : [rank]).map((b, i) => `<span class="stamp${rank ? ' meek' : ''}" style="--r:${[-4, 3, -2, 5, -3, 2, -5][i % 7]}deg;animation-delay:${(0.6 + rows.length * 0.09 + i * 0.16).toFixed(2)}s">${b}</span>`).join('');
    ui.receipt.innerHTML = `<div class="paper"><div class="hd"><span>HEX · ANOMA.LY/HEX</span><span>NO. ${no}</span></div><div class="ttl">FRICTION RECEIPT</div>${rows.map(([k, v], i) => `<div class="row" style="animation-delay:${(0.4 + i * 0.09).toFixed(2)}s"><span>${k}</span><b>${v}</b></div>`).join('')}<div class="row tot" style="animation-delay:${(0.45 + rows.length * 0.09).toFixed(2)}s"><span>TOTAL DUE</span><b>$0.00</b></div><div class="stamps">${stamps}</div><p class="quote">Relax. Hex Annotate ships whatever you circle. Please use it responsibly.</p><div class="bars">${barcode()}</div></div>
      <div class="acts"><a class="real" href="${$('#dl').getAttribute('href')}">Download Hex (for real)</a><button class="rp">Replay chaos</button><button class="cp">Copy score</button></div>`;
    ui.receipt.classList.add('on');
    rows.concat([0]).forEach((_, i) => setTimeout(() => S.print(), 400 + i * 90));
    $('.rp', ui.receipt).onclick = live;
    const score = [
      `🧾 FRICTION RECEIPT · anoma.ly/hex · No. ${no}`,
      `Survived ${n}/12 dark patterns · ${mmss(elapsed)} lost to friction`,
      `No-thanks chased: ${s.chased} · Waves undone: ${s.undone} · Cursor jails shattered: ${s.shattered}`,
      badges.length ? `Badges: ${badges.join(' · ')}` : passive ? 'Rank: MODEL CUSTOMER (resisted nothing, scrolled where told)' : 'Rank: MILD RESISTANCE (noted, ignored)',
      'Total due: $0.00, financed at 319% APR. Hex ships whatever you circle.',
    ].join('\n');
    $('.cp', ui.receipt).onclick = (e) => {
      const b = e.currentTarget;
      (navigator.clipboard?.writeText(score) || Promise.reject()).then(() => { b.textContent = 'Copied ✓'; S.pop(); }, () => (b.textContent = 'Copy failed'));
      setTimeout(() => (b.textContent = 'Copy score'), 1800);
    };
    setTimeout(() => { const r = ui.receipt.getBoundingClientRect(), dy = r.bottom > innerHeight - 24 ? Math.min(r.top - 84, r.bottom - innerHeight + 40) : r.top < 70 ? r.top - 84 : 0; if (dy) scrollBy({ top: dy, behavior: reduce ? 'auto' : 'smooth' }); }, 520); // after the banners finish collapsing
  }
  function live() { scrollTo({ top: 0 }); state.handedOff = true; if (V) { V.currentTime = HANDOFF; V.play().catch(() => {}); } setTimeout(() => start(), 150); }
  function director(n) {
    if (!state.on) start({ first: 0 });
    closeAll(); if (J) releaseJail('director');
    if (n > 1 && !state.applied.has(1)) { apply1(); state.applied.add(1); state.done.add(1); }
    if (n === 4 || n === 3) dodgeInit();
    state.queue = []; state.done.delete(n); runWave(n);
  }

  // ---------- wiring to the page ----------
  if (V) {
    V.addEventListener('timeupdate', () => {
      if (!state.on && !state.handedOff && $('#handoff')?.checked && V.currentTime >= HANDOFF && V.currentTime < HANDOFF + 2) { state.handedOff = true; start(); }
      if (V.currentTime < HANDOFF - 1) state.handedOff = false;
    });
    V.addEventListener('pause', () => { if (B.classList.contains('hx-w1') && !V.ended) V.play().catch(() => {}); });
  }
  $('#try')?.addEventListener('click', live);
  $('.btns', ui.dir).innerHTML = Object.entries(WAVES).map(([n, w]) => `<button data-n="${n}"><span>${n}</span>${w.name}</button>`).join('') + '<button data-n="calm"><span>esc</span>Calm + receipt</button>';
  $('.btns', ui.dir).onclick = (e) => { const b = e.target.closest('button'); if (!b) return; if (b.dataset.n === 'calm') { if (!state.on) start({ first: 0 }); calm(); } else director(+b.dataset.n); };
  resetStats(); updateEsc();
  const hash = location.hash.match(/^#(?:chaos|wave-?(\d+))$/);
  if (hash) setTimeout(() => (hash[1] ? director(+hash[1]) : start()), 300);
  window.HexChaos = { start, calm, director, score: () => $('.cp', ui.receipt) && ui.receipt.textContent, state: () => ({ on: state.on, applied: [...state.applied], done: [...state.done], hold: [...state.hold], busy: state.busy, current: state.current, stats: { ...stats } }), _jailSlam: (n = 1, side = 'r') => { for (let i = 0; i < n; i++) if (J) { J.phase = 'held'; J.last = 0; slam(side === 'r' ? [1, 0] : side === 'l' ? [-1, 0] : side === 't' ? [0, -1] : [0, 1], 26, performance.now() + i); } } };
})();