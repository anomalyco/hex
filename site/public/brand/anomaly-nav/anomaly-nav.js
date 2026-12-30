// A right-click on the A (or Shift+F10 on it) opens the brand menu: the Anomaly marks, copied as SVG on a click, and the brand page.
// Anomaly navigation: places the product switcher under the A (its marks on the A's centre line), keeps aria-expanded right, and moves through the list
// with the arrow keys. With the Popover API the browser opens, closes and dismisses it; without it this file does.
(() => {
  const setup = nav => {
    if (nav.dataset.anomalyNavReady) return; nav.dataset.anomalyNavReady = '1'
    const a = nav.querySelector('.anomaly-nav-a'), box = nav.querySelector('.anomaly-switcher'); if (!a || !box) return
    const native = typeof box.showPopover === 'function', links = () => [...box.querySelectorAll('a')]
    // The marks' slot is centred --anomaly-axis from the switcher's left edge: that line goes on the centre of the A, so every mark opens under it.
    const px = name => parseFloat(getComputedStyle(box).getPropertyValue(name)) || 0
    const place = () => { const r = a.getBoundingClientRect(), w = box.offsetWidth || Math.min(340, innerWidth - 2 * (px('--anomaly-edge') || 12)), edge = px('--anomaly-edge') || 12, top = r.bottom + 10
      box.style.left = Math.max(edge, Math.min(r.left + r.width / 2 - (px('--anomaly-axis') || 24), innerWidth - w - edge)) + 'px'; box.style.top = top + 'px'; box.style.maxHeight = Math.max(160, innerHeight - top - edge) + 'px' }
    const opened = on => { a.setAttribute('aria-expanded', on); if (on) { place(); (box.querySelector('[aria-current]') || links()[0])?.focus({ preventScroll: true }) } }
    if (native) { box.addEventListener('beforetoggle', e => { if (e.newState === 'open') place() }); box.addEventListener('toggle', e => opened(e.newState === 'open')) }   // placed before its first frame, and again when it has its size
    else {
      box.removeAttribute('popover'); a.removeAttribute('popovertarget')
      const set = on => { box.classList.toggle('is-open', on); opened(on) }
      a.addEventListener('click', () => set(!box.classList.contains('is-open')))
      document.addEventListener('pointerdown', e => { if (!nav.contains(e.target)) set(false) })
      box.addEventListener('keydown', e => { if (e.key === 'Escape') { set(false); a.focus() } })
    }
    box.addEventListener('keydown', e => { const l = links(), i = l.indexOf(document.activeElement), d = { ArrowDown: 1, ArrowUp: -1 }[e.key]
      if (d) { e.preventDefault(); l[(i + d + l.length) % l.length].focus() } else if (e.key === 'Home') { e.preventDefault(); l[0].focus() } else if (e.key === 'End') { e.preventDefault(); l[l.length - 1].focus() } })
    // The switcher's marks are masks from files, and the menu is closed when the page opens. An element that is never seen asks for the same files
    // in the same way now, so that they are loaded when the menu opens and its first frame has its marks.
    const files = [...new Set([...box.querySelectorAll('.anomaly-switcher-logo')].map(e => (e.style.getPropertyValue('--anomaly-logo').match(/url\((['"]?)(.*?)\1\)/) || [])[2]).filter(Boolean))]
    if (files.length) { const warm = document.createElement('span'), masks = files.map(f => `url("${f}")`).join(','); warm.className = 'anomaly-nav-warm'; warm.setAttribute('aria-hidden', 'true')
      warm.style.cssText = 'position:fixed;left:0;top:0;width:0;height:0;visibility:hidden;pointer-events:none'; warm.style.setProperty('-webkit-mask-image', masks); warm.style.setProperty('mask-image', masks); nav.appendChild(warm) }
    // The row's ground takes the page's colour: the site names it (--anomaly-ground); where it does not, the page's own background.
    if (!getComputedStyle(nav).getPropertyValue('--anomaly-ground').trim()) { const bg = [document.body, document.documentElement].map(e => getComputedStyle(e).backgroundColor).find(c => c && c !== 'transparent' && !/^rgba\(0, 0, 0, 0\)$/.test(c)); if (bg) nav.style.setProperty('--anomaly-ground', bg) }
    brand(nav, a, box)
    addEventListener('resize', () => { if (a.getAttribute('aria-expanded') === 'true') place() })
    addEventListener('scroll', () => { if (a.getAttribute('aria-expanded') === 'true') place() }, { passive: true })
  }
  const MARKS = [['anomaly-a.svg', 'The A in its tile', 1], ['anomaly-a-alone.svg', 'The A alone', 1], ['anomaly-logo.svg', 'Anomaly logo', 2.63], ['by-anomaly.svg', 'by Anomaly', 2.59]], BRAND = 'https://anoma.ly/brand'
  const brand = (nav, a, box) => {
    // Where the kit's SVG files are: the folder of the first file that the markup names (a switcher row's mark; the A, where it is a mask from a file).
    const named = [[nav.querySelector('.anomaly-nav-mark'), '--anomaly-a'], [box.querySelector('.anomaly-switcher-logo'), '--anomaly-logo']].map(([e, k]) => ((e && e.style.getPropertyValue(k)) || '').match(/url\((['"]?)(.*?)\1\)/)).find(Boolean), base = named ? named[2].replace(/[^/]*$/, '') : 'svg/'
    const menu = document.createElement('div'); menu.className = 'anomaly-menu'; menu.setAttribute('role', 'menu'); menu.setAttribute('aria-label', 'Anomaly brand'); menu.dataset.theme = box.dataset.theme || 'auto'
    menu.innerHTML = MARKS.map(([f, name, r]) => `<button type="button" role="menuitem" data-file="${f}"><span class="anomaly-menu-mark" style="--m:url(${base}${f});--r:${r}" aria-hidden="true"></span><span>${name}</span><span class="anomaly-menu-hint">Copy SVG</span></button>`).join('') + `<hr><a role="menuitem" href="${BRAND}"><span>Brand</span><span class="anomaly-menu-hint" aria-hidden="true">↗</span></a>`
    nav.appendChild(menu)
    const native = typeof menu.showPopover === 'function'; if (native) menu.setAttribute('popover', 'auto')
    const items = () => [...menu.querySelectorAll('[role=menuitem]')], isOpen = () => native ? menu.matches(':popover-open') : menu.classList.contains('is-open')
    const close = () => { if (!isOpen()) return; native ? menu.hidePopover() : menu.classList.remove('is-open') }
    const open = (x, y) => { if (typeof box.hidePopover === 'function' && box.matches(':popover-open')) box.hidePopover(); close()
      const w = 248, h = MARKS.length * 44 + 70, left = Math.max(8, Math.min(x, innerWidth - w - 8)), top = Math.max(8, Math.min(y, innerHeight - h - 8))
      menu.style.left = left + 'px'; menu.style.top = top + 'px'; menu.style.setProperty('--ox', (x - left) + 'px'); menu.style.setProperty('--oy', (y - top) + 'px')
      native ? menu.showPopover() : menu.classList.add('is-open'); items()[0].focus({ preventScroll: true }) }
    a.addEventListener('contextmenu', e => { e.preventDefault(); open(e.clientX, e.clientY) })
    a.addEventListener('keydown', e => { if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) { e.preventDefault(); const r = a.getBoundingClientRect(); open(r.left, r.bottom + 8) } })
    menu.addEventListener('keydown', e => { const l = items(), i = l.indexOf(document.activeElement), d = { ArrowDown: 1, ArrowUp: -1 }[e.key]
      if (d) { e.preventDefault(); l[(i + d + l.length) % l.length].focus() } else if (e.key === 'Escape') { close(); a.focus() } })
    menu.addEventListener('click', async e => { const b = e.target.closest('button[data-file]'); if (!b) return; const hint = b.querySelector('.anomaly-menu-hint')
      try { const text = await (await fetch(new URL(base + b.dataset.file, document.baseURI))).text()
        try { await navigator.clipboard.writeText(text) } catch (x) { const t = document.createElement('textarea'); t.value = text; t.style.cssText = 'position:fixed;opacity:0'; menu.appendChild(t); t.select(); document.execCommand('copy'); t.remove() }
        hint.textContent = 'Copied' } catch (x) { hint.textContent = 'Could not copy' }
      setTimeout(() => { hint.textContent = 'Copy SVG'; close() }, 900) })
    if (!native) { document.addEventListener('pointerdown', e => { if (!menu.contains(e.target)) close() }); addEventListener('blur', close) }
    addEventListener('scroll', close, { passive: true }); addEventListener('resize', close)
  }
  // One observer of a mark at the top of the page says whether the page has left its top (no scroll listener): the row's ground shows then. The stylesheet's
  // scroll-driven animation does the same, gradually, where the browser has one and the page lets it run.
  const scrolled = () => { const root = document.documentElement; if (root.dataset.anomalyGround || !document.body || !window.IntersectionObserver) return; root.dataset.anomalyGround = '1'
    const top = document.createElement('div'); top.setAttribute('aria-hidden', 'true'); top.style.cssText = 'position:absolute;left:0;top:0;width:1px;height:24px;visibility:hidden;pointer-events:none'; document.body.prepend(top)
    new IntersectionObserver(e => root.toggleAttribute('data-anomaly-scrolled', !e[e.length - 1].isIntersecting)).observe(top) }
  // The focus ring is for the keyboard (see the stylesheet): the root says whether the last press was the pointer's ('') or a key that moves or acts ('on').
  const keys = () => { const root = document.documentElement; if (root.dataset.anomalyKeys !== undefined) return; root.dataset.anomalyKeys = ''
    addEventListener('pointerdown', () => { root.dataset.anomalyKeys = '' }, { capture: true, passive: true })
    addEventListener('keydown', e => { if (/^(Tab|Enter| |Home|End|Arrow.*)$/.test(e.key)) root.dataset.anomalyKeys = 'on' }, { capture: true }) }
  const all = () => { keys(); scrolled(); document.querySelectorAll('[data-anomaly-nav]').forEach(setup) }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', all); else all()
  window.AnomalyNav = { setup, all }
})()
