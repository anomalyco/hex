// Anomaly brand menu: a right-click on the product's lockup in the navigation (.anomaly-nav-home) opens a small menu of cards.
// Each card copies one of the product's brand files to the clipboard as SVG text. The last card chooses the ink: black or white.
// (A product's manifest can instead list each ink as a card of its own, with no ink card: rows with "ink" and "file", and "ink": false.)
// It also opens with the context-menu key or Shift+F10 when the lockup has focus, and with a long press (500 ms) on a touch screen.
// A left click on the lockup still goes home. The A is not touched. What belongs to the menu does not reach the page's own listeners:
// the right-click and the long press that open it, presses and clicks on its cards, and the keys it uses while it is open.
//
// Include, once in a page:  <script defer src=".../anomaly-brand-menu.js" data-manifest="brand-menu-<id>.json"></script>
// The manifest's address is read from the script's own address. The script changes nothing in the page when it loads. Nothing else is loaded with the page: the stylesheet
// (anomaly-brand-menu.css, beside this file) and the manifest are loaded at the first sign of use (pointer over the lockup, focus, touch),
// the brand files when the menu first opens. Source of truth: the logo project's nav-kit/brand-menu. Do not edit a copy.
(() => {
  if (window.AnomalyBrandMenu) return
  const script = document.currentScript, here = (script && script.src) || document.baseURI
  const manifestURL = new URL((script && script.dataset.manifest) || 'brand-menu.json', here).href
  const cssURL = new URL('anomaly-brand-menu.css', here).href
  const HOME = '.anomaly-nav-home', LONG_PRESS = 500, COPIED = 1200, COPIED_WORD = 'Copied', PAD = 8
  const COLOURS = ['--bg', '--fg', '--soft', '--line', '--hover']   // the switcher's own names: the menu takes the site's switcher's values
  const INKS = [['black', 'Black'], ['white', 'White']]
  let menu = null, data = null, rows = [], ready = null, broken = false, anchor = null, ink = 'black', filesAsked = false
  let press = 0, pressAt = null, swallowUntil = 0, copiedTimer = 0, copiedRow = null
  const texts = new Map()

  const home = t => (t && t.closest ? t.closest(HOME) : null)
  const el = (tag, cls, attrs) => { const e = document.createElement(tag); if (cls) e.className = cls; for (const k in attrs || {}) e.setAttribute(k, attrs[k]); return e }
  const isOpen = () => !!menu && (menu.matches('.is-open') || (typeof menu.showPopover === 'function' && menu.matches(':popover-open')))
  const items = () => [...menu.querySelectorAll('[role^=menuitem]')]

  // The lockup link says that it has a menu, and the browser's own long-press callout is off on that link only. This is done at the first sign of
  // use, not when the page loads: a page that a framework takes over (hydration) must find the markup that its server wrote. A site should write
  // aria-haspopup="menu" on the link in its own template, so that it is there from the start.
  const prepare = a => { if (a.style.getPropertyValue('-webkit-touch-callout') === 'none' && a.hasAttribute('aria-haspopup')) return
    if (!a.hasAttribute('aria-haspopup')) a.setAttribute('aria-haspopup', 'menu'); a.style.setProperty('-webkit-touch-callout', 'none') }
  const prepareAll = () => document.querySelectorAll(HOME).forEach(prepare)

  // The stylesheet and the manifest, once, at the first sign of use.
  const warm = () => ready || (ready = (async () => {
    const css = document.querySelector('link[href*="anomaly-brand-menu.css"]') ? null
      : new Promise(done => { const l = el('link', '', { rel: 'stylesheet', href: cssURL }); l.onload = l.onerror = done; document.head.appendChild(l) })
    const answer = await fetch(manifestURL); if (!answer.ok) throw new Error('brand menu: no manifest at ' + manifestURL)
    data = await answer.json(); await css; build()
  })().catch(e => { broken = true; console.warn(e); throw e }))

  const build = () => {
    const base = new URL(data.files || './', manifestURL)
    menu = el('div', 'anomaly-brand-menu', { id: 'anomaly-brand-menu', role: 'menu', tabindex: '-1', 'aria-label': (data.name ? data.name + ' ' : '') + 'brand files', 'data-ink': ink })
    let widest = 24   // every picture stands in a tile of one width: the widest picture and 10 px each side
    rows = data.rows.map((row, i) => {
      const b = el('button', 'abm-row', { type: 'button', role: 'menuitem', tabindex: '-1', 'data-kind': row.kind }), thumb = el('span', 'abm-thumb', { 'aria-hidden': 'true' }), label = el('span', 'abm-label'), words = el('span', 'abm-words'), done = el('span', 'abm-done')
      const high = Math.min(row.kind === 'logo' ? 20 : 14, 72 / row.ratio), wide = high * row.ratio, files = {}, imgs = {}; widest = Math.max(widest, wide)
      // A row is one of two kinds. With "black" and "white" it copies the file of the ink that the ink card has chosen. With "ink" and "file" it is
      // one ink's card of its own: its picture stands on that ink's tile whatever the ink card says (a product can list each ink as its own card).
      if (row.ink) b.dataset.ink = row.ink
      for (const name of row.ink ? [row.ink] : INKS.map(k => k[0])) { files[name] = new URL(row.ink ? row.file : row[name], base).href
        imgs[name] = el('img', 'abm-img', { alt: '', draggable: 'false', decoding: 'sync', 'data-ink': name }); imgs[name].style.width = wide.toFixed(2) + 'px'; imgs[name].style.height = high.toFixed(2) + 'px'; thumb.appendChild(imgs[name]) }
      // "says": what a screen reader says for the card, where the words on it are not the action (a card that reads "Logo · Light SVG" says "Copy the logo ...").
      if (row.says) b.setAttribute('aria-label', row.says)
      // The card's words and "Copied" stand in one cell, one of them hidden: the card has one size whichever shows (the stylesheet cross-fades them).
      words.textContent = row.label; done.textContent = COPIED_WORD; label.append(words, done); b.style.setProperty('--i', i); b.append(thumb, label); menu.appendChild(b)
      return { b, done, says: row.says || '', files, imgs, ink: row.ink || '' }
    })
    menu.style.setProperty('--abm-thumb', Math.ceil(widest + 20) + 'px')
    if (data.ink !== false) {   // the ink card; a manifest with "ink": false has none
      const inks = el('div', 'abm-inks', { role: 'group', 'aria-label': 'Ink' }); inks.style.setProperty('--i', rows.length)
      for (const [name, word] of INKS) { const b = el('button', 'abm-ink', { type: 'button', role: 'menuitemradio', tabindex: '-1', 'aria-checked': String(name === ink), 'data-ink': name })
        b.textContent = word; inks.appendChild(b) }
      menu.appendChild(inks) }
    document.body.appendChild(menu)
    if (typeof menu.showPopover === 'function') menu.setAttribute('popover', 'manual')   // the top layer: above the sticky row and everything else
  }
  // A click on a card (the window's listener below hands it over): an ink, or a copy.
  const clicked = e => { const b = e.target.closest ? e.target.closest('button') : null; if (!b) return
    if (b.classList.contains('abm-ink')) { setInk(b.dataset.ink); return }
    const row = rows.find(r => r.b === b); if (row) copy(row) }

  // The brand files: asked for when the menu first opens. The pictures are the files themselves; their text is what a card copies.
  const askFiles = () => { if (filesAsked) return Promise.resolve(); filesAsked = true
    const shown = rows.map(r => { for (const name in r.files) { r.imgs[name].src = r.files[name]; text(r.files[name]).catch(() => {}) }
      const first = r.imgs[r.ink || ink]; return first.decode ? first.decode().catch(() => {}) : null })
    return Promise.race([Promise.all(shown), new Promise(done => setTimeout(done, 250))]) }
  const text = url => { let t = texts.get(url)
    if (!t) { t = fetch(url).then(a => { if (!a.ok) throw new Error(a.status); return a.text() }).then(s => { if (!/^\s*(<\?xml[^>]*>\s*)?<svg[\s>]/.test(s)) throw new Error('not an SVG file'); return s }); t.catch(() => texts.delete(url)); texts.set(url, t) }
    return t }

  const setInk = name => { ink = name; menu.dataset.ink = name; for (const b of menu.querySelectorAll('.abm-ink')) b.setAttribute('aria-checked', String(b.dataset.ink === name)) }

  // The menu takes the look of the site's switcher: its ground, ink, line, hover and type, read when the menu opens.
  const dress = a => { const nav = a.closest('.anomaly-nav'), sw = (nav && nav.querySelector('.anomaly-switcher')) || document.querySelector('.anomaly-switcher')
    if (!sw) { menu.dataset.theme = 'auto'; return }
    const cs = getComputedStyle(sw); for (const c of COLOURS) { const v = cs.getPropertyValue(c).trim(); if (v) menu.style.setProperty(c, v) }
    if (cs.fontFamily) menu.style.fontFamily = cs.fontFamily }

  // The first card's left edge under the lockup's left edge. How far under the lockup is the stylesheet's (the menu's top margin, --abm-under: the
  // switcher's 10 px; in a narrow window, 10 px under the top bar). The menu's own padding is room for the cards' shadows.
  const place = () => { const r = anchor.getBoundingClientRect(), mark = anchor.querySelector('.anomaly-nav-lockup'), x = mark ? mark.getBoundingClientRect().left : r.left, edge = innerWidth <= 640 ? 8 : 12
    const w = menu.offsetWidth - 2 * PAD, h = menu.offsetHeight - 2 * PAD, under = parseFloat(getComputedStyle(menu).marginTop) || 0
    const left = Math.max(edge, Math.min(x, innerWidth - w - edge)), top = Math.max(edge, Math.min(r.bottom + under, innerHeight - h - edge))
    menu.style.left = (left - PAD) + 'px'; menu.style.top = (top - PAD - under) + 'px' }

  const open = async (a, byKey) => {
    if (broken) return
    try { await warm() } catch (e) { return }
    if (isOpen() && anchor === a) { if (byKey) items()[0].focus({ preventScroll: true }); return }
    close(); anchor = a; prepare(a); dress(a); await askFiles(); if (isOpen()) return
    for (const p of document.querySelectorAll('.anomaly-switcher, .anomaly-menu')) { try { if (p.matches(':popover-open')) p.hidePopover() } catch (e) { } p.classList.remove('is-open') }   // one menu at a time
    if (menu.hasAttribute('popover')) menu.showPopover(); else menu.classList.add('is-open')
    place(); a.setAttribute('aria-expanded', 'true')
    ;(byKey ? items()[0] : menu).focus({ preventScroll: true })
    addEventListener('scroll', closeNow, { passive: true, capture: true })
  }
  const close = toAnchor => { if (!isOpen()) return
    const a = anchor, inside = menu.contains(document.activeElement); restore()
    if (menu.hasAttribute('popover')) menu.hidePopover(); else menu.classList.remove('is-open')
    removeEventListener('scroll', closeNow, { capture: true }); anchor = null
    if (a) { a.setAttribute('aria-expanded', 'false'); if (toAnchor || (toAnchor !== false && inside)) a.focus({ preventScroll: true }) } }
  const closeNow = () => close(false)

  // A click on a card: the file's text goes to the clipboard, the card says "Copied" for a moment, and the menu closes.
  const copy = async row => { let ok = false
    try { const s = await text(row.files[row.ink || ink])
      try { await navigator.clipboard.writeText(s); ok = true } catch (e) { ok = oldCopy(s) } } catch (e) { }
    if (!isOpen()) return
    restore(); copiedRow = row; row.done.textContent = ok ? COPIED_WORD : 'Not copied'; row.b.dataset.state = ok ? 'copied' : 'failed'; if (row.says) row.b.setAttribute('aria-label', row.done.textContent)
    copiedTimer = setTimeout(() => close(), COPIED) }
  const restore = () => { clearTimeout(copiedTimer); if (!copiedRow) return; delete copiedRow.b.dataset.state; copiedRow.done.textContent = COPIED_WORD; if (copiedRow.says) copiedRow.b.setAttribute('aria-label', copiedRow.says); copiedRow = null }
  const oldCopy = s => { const t = el('textarea', '', { readonly: '', 'aria-hidden': 'true' }), had = document.activeElement; t.value = s; t.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1px;opacity:0'
    menu.appendChild(t); t.select(); let ok = false; try { ok = document.execCommand('copy') } catch (e) { } t.remove(); if (had && had.focus) had.focus({ preventScroll: true }); return ok }

  // Everything below listens on the window in the capture phase, so that it comes before the page's own listeners. What belongs to the menu
  // stops there and does not reach the page: the right-click and the long press that open it, every press and click on a card, and, while the
  // menu is open, the keys that the menu uses. Every other key, and every key when the menu is closed, passes untouched.
  const quiet = e => { e.stopPropagation(); e.stopImmediatePropagation() }
  const mine = e => !!menu && e.target instanceof Node && menu.contains(e.target)
  const on = (types, fn, passive) => { for (const t of types.split(' ')) addEventListener(t, fn, { capture: true, passive: !!passive }) }

  // Opening. The right-click (also the context-menu key in most browsers, and a long press in Android browsers).
  on('contextmenu', e => { if (mine(e)) { e.preventDefault(); quiet(e); return }
    const a = home(e.target)
    if (!a) { if (isOpen()) close(false); return }   // a right-click elsewhere: this menu closes, the browser's own opens
    if (broken) return
    e.preventDefault(); quiet(e); open(a, e.button === 0 && !e.clientX && !e.clientY) })

  // The keys. KEYS are the menu's while it is open (no Control, Alt or Command with them). A key that went down in the menu is the menu's until it comes up.
  const KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'Enter', ' ', 'Spacebar', 'Escape', 'Esc', 'Tab']), down = new Set()
  const menuKey = e => KEYS.has(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey
  on('keydown', e => { const a = home(e.target)
    if (a && !broken && (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey))) { e.preventDefault(); quiet(e); open(a, true); return }
    if (!isOpen() || !menuKey(e)) return
    quiet(e); down.add(e.code)
    if (e.key === 'Tab') { close(true); return }   // focus goes back to the lockup, and the browser moves on from there (the page's listeners do not hear it)
    e.preventDefault()
    if (e.key === 'Escape' || e.key === 'Esc') { close(true); return }
    const l = items(), i = l.indexOf(document.activeElement), step = { ArrowDown: 1, ArrowUp: -1, ArrowRight: 1, ArrowLeft: -1 }[e.key], go = n => l[n].focus({ preventScroll: true })
    if (e.key === 'Enter' || e.key === ' ' || e.key === 'Spacebar') { if (i >= 0 && !e.repeat) l[i].click() }
    else if (e.key === 'Home') go(0); else if (e.key === 'End') go(l.length - 1)
    else if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || (i >= 0 && l[i].classList.contains('abm-ink'))) go(i < 0 ? (step > 0 ? 0 : l.length - 1) : (i + step + l.length) % l.length) })
  on('keyup keypress', e => { if (!down.has(e.code) && !(isOpen() && menuKey(e))) return
    quiet(e); e.preventDefault(); if (e.type === 'keyup') down.delete(e.code) })

  // Presses. On a card: the menu's alone. Outside the menu: it closes. The right button on the lockup, and the lift after a long press: not the page's.
  const afterLongPress = e => (swallowUntil === Infinity || Date.now() < swallowUntil) && home(e.target)
  on('pointerdown', e => { if (mine(e)) { quiet(e); return } if (isOpen()) close(false); if (e.button === 2 && !broken && home(e.target)) quiet(e) }, true)
  on('pointerup pointercancel mousedown mouseup auxclick', e => { if (mine(e) || (e.button === 2 && !broken && home(e.target)) || afterLongPress(e)) quiet(e) }, true)
  on('pointermove mousemove dblclick', e => { if (mine(e)) quiet(e) }, true)
  on('click', e => { if (mine(e)) { quiet(e); clicked(e); return }
    if (afterLongPress(e)) { e.preventDefault(); quiet(e) }   // the click that follows the lift of the finger does not go home
    if (swallowUntil !== Infinity) swallowUntil = 0 })

  // The long press.
  const letGo = () => { clearTimeout(press); press = 0; pressAt = null }
  on('touchstart', e => { if (mine(e)) { quiet(e); return }
    const a = home(e.target); letGo(); if (!a || e.touches.length !== 1 || broken) return
    prepare(a); warm().catch(() => {}); pressAt = [e.touches[0].clientX, e.touches[0].clientY]
    press = setTimeout(() => { press = 0; swallowUntil = Infinity; open(a, false) }, LONG_PRESS) }, true)
  on('touchmove', e => { if (mine(e)) { quiet(e); return }
    if (pressAt && e.touches[0] && Math.hypot(e.touches[0].clientX - pressAt[0], e.touches[0].clientY - pressAt[1]) > 10) letGo() }, true)
  on('touchend touchcancel', e => { if (mine(e)) { quiet(e); return }
    letGo(); if (swallowUntil === Infinity) { swallowUntil = Date.now() + 700; if (home(e.target)) quiet(e) } }, true)

  // The first sign of use: the stylesheet and the manifest come then.
  const sign = e => { const a = home(e.target); if (a && !broken) { prepare(a); warm().catch(() => {}) } }
  document.addEventListener('pointerover', sign, { passive: true }); document.addEventListener('focusin', sign)

  // Closing, besides a press outside and Escape: a scroll, a resize, the window out of focus, another popover (the switcher) opening.
  on('toggle', e => { if (e.newState === 'open' && e.target !== menu) close(false) })
  addEventListener('resize', closeNow); addEventListener('blur', closeNow); addEventListener('pagehide', closeNow)

  window.AnomalyBrandMenu = { open: a => open(a || document.querySelector(HOME), true), close: () => close(), prepare: prepareAll, manifest: manifestURL }
})()
