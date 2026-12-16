import { contact } from './capture.js'
import { arrive, open } from './motion.js'
import { dismissSurface, openSurface, reclaim } from './presence.js'
import { sound } from './audio.js'
import { review } from './replay.js'
import { slab, studio } from './blood.js'

// This picker is local to the example. A match suggests a session; the
// demo pointer only gets a destination for its own performance. Edits
// drawn by the visitor require a real click on Save rule.
const suggested = 'Hex site'
const recent = ['Landing page', 'Typography', 'Illustration']
const sessions = [suggested, ...recent]
const commands = ['reset','sent','demo','close','save','remove','paste','discard','run',...sessions]
const effects = ['', 'transport', 'close', 'rule', 'paste', 'discard', 'run', 'send']
const views = ['', 'rule', 'choose', 'capture', 'paste']
const plans = ['', 'reveal', 'guided', 'search', 'focus', 'paste', 'unfold']
const keys = ['', 'Escape', 'Tab', 'Enter', 'ArrowUp', 'ArrowDown']

// One dictionary and one bounded scratch region shared by every sheet.
// A term long enough to fill the region cannot match any single label.
const encoder = new TextEncoder()
const dictionary = encoder.encode(sessions.join('\0').toLowerCase())
const search = slab(Uint8Array, dictionary.length * 2)
search.data.set(dictionary)

// Only the rest of this press survives closing the sheet. A keyboard
// click has no pointer detail; a new pointerdown starts a fresh press.
function finishPress(e) {
  if (e.type==='click') {
    if (!e.detail) return
    e.stopPropagation()
  }
  document.removeEventListener('pointerdown',finishPress,true)
  document.removeEventListener('click',finishPress,true)
}

const icon = name => `<svg aria-hidden="true"><use href="#i-${name}"/></svg>`
// The agent gets the very same image. On Paste the old print stays
// registered while the prompt opens underneath and the words arrive.
function paste(el, before) {
  const body = el.querySelector('.sheet-body')
  const top = el.getBoundingClientRect().top
  const dy = studio.hex_picker_lift(before ?? top,top)
  if (dy) {
    arrive(el,u=>({ clipPath:`inset(${dy*(1-u)}px 0 0 round var(--corner))` }),.368)
    for (const row of [el.querySelector('.sheet-head'),body]) {
      arrive(row,u=>({ transform:`translateY(${dy*(1-u)}px)` }),.368)
    }
  } else open(el)
  arrive(body.querySelector('figcaption'),(u,opacity)=>({
    opacity, transform:`translateY(${6-6*u}px)`,
  }),.236,0,97)
  arrive(el.querySelector('.sheet-foot'),(_,opacity)=>({opacity}),.21,0,139)
  sound.hit('down',0,.51,.935,-.26)
  sound.hit('up',.126,.58,1.14,.114)
}
export function picker(el, actions) {
  const labels = [undefined, suggested]
  let state = 0, trigger, endReview
  const command = (name, on) => studio.hex_picker_command(state,commands.indexOf(name),!!on)
  const control = node => command(node.dataset.action ?? node.dataset.session, actions.guided)
  const auto = () => labels[(state >>> 12) & 15]
  const sheet = () => el.open ? views.indexOf(el.dataset.sheet) : 0
  state = command('reset')
  const heading = title => `<div class="sheet-head"><h2 id="sheet-title">${title}</h2>
    <button class="ib" data-action="close" aria-label="Close" title="Close">${icon('close')}</button></div>`
  const foot = (cta, action) => `<div class="sheet-foot">
    <button class="quiet" data-action="close">Cancel</button>
    <button class="primary" data-action="${action}">${cta}</button></div>`
  const row = (type, title, subtitle) => `<div class="rule-row">
    ${icon(type === 'scope' ? 'globe' : 'chat')}
    <span>${title}<small>${subtitle}</small></span>${icon('check')}</div>`

  function content(view) {
    if (view === 'rule') {
      const active = auto()
      return `${heading(active ? 'Automatic sending' : 'Always send to this session?')}
        <div class="sheet-body">
          <h3>When I annotate</h3>
          ${row('scope', 'hex.localhost', 'This site, on any port')}
          <h3>Send to</h3>
          ${row('destination', labels[state & 15], 'This OpenCode session')}
          <p class="caption">${active ? 'Remove this rule to review each edit again.' : 'Hex will send new captures from this site straight to this session.'}</p>
        </div>${active ? foot('Remove rule', 'remove') : foot('Save rule', 'save')}`
    }
    if (view === 'choose') {
      const session = (name, label) => `<button data-session="${name}">${name}<small>${label}</small></button>`
      return `${heading('Send to OpenCode')}
        <div class="sheet-body">
          <label class="query">${icon('search')}<input type="search" autocomplete="off" placeholder="Search sessions…" aria-label="Search sessions"></label>
          <div data-group>
            <h3>Suggested</h3>${session(suggested, `Send ${icon('enter')}`)}
            <p class="caption">Hex matched <b>hex.localhost</b> to the <b>hex</b> project folder.</p>
          </div>
          <div data-group>
            <h3>Recent</h3>${recent.map((name, i) => session(name, ['1h', 'Yesterday', '2 days ago'][i])).join('')}
          </div>
          <p class="caption" data-empty hidden>No matching sessions.</p>
        </div>
        <div class="sheet-foot">
          <button data-action="paste" id="paste">${icon('chat')} Paste into an example prompt</button>
          <button class="ib" data-action="discard" title="Discard capture" aria-label="Discard capture">${icon('trash')}</button>
        </div>`
    }
    const receiving = view === 'paste'
    const stage = document.getElementById('studio')
    const paused = stage.hasAttribute('data-paused') || stage.hasAttribute('data-lesson')
    const title = paused ? 'What your agent gets' :
      `<span class="wide">What your agent gets</span><span class="short">${document.getElementById('phrase').textContent.replace('Press Send to OpenCode', 'Tap Send')}</span>`
    return `${heading(receiving ? 'Example agent prompt' : title)}
      <div class="sheet-body">
        <figure>
          <canvas role="img" aria-label="Your marked screenshots, cropped and combined"></canvas>
          <figcaption></figcaption>
        </figure>
        ${receiving ? '<p class="caption">Hex pastes the image and transcript together. Press Send in your agent to apply the edits.</p>' : ''}
      </div>
      ${receiving ? foot('Send prompt ' + icon('up'), 'run') : ''}`
  }

  function close(restore = true) {
    if (!el.open) return
    listen('removeEventListener')
    endReview?.()
    endReview = undefined
    if (el.dataset.sheet==='capture') trigger?.setAttribute('aria-expanded','false')
    const sheet = el
    dismissSurface(sheet,()=>sheet.close(),()=>{
      if (el===sheet) sheet.replaceChildren()
      else sheet.remove()
    })
    if (restore) trigger?.focus({ preventScroll: true })
  }
  function show(view, from, captures, reveal = false) {
    const plan = plans[studio.hex_picker_show(sheet(),views.indexOf(view),!!reveal,!!actions.guided,
      !reveal && matchMedia('(pointer: coarse)').matches)]
    const top = plan==='unfold' ? el.getBoundingClientRect().top : null
    close(false)
    if (!plan) return
    // A different sheet can arrive while its predecessor is leaving.
    // Keep the old canvas and text; only the active dialog owns the ids.
    if (el.hasAttribute('data-leaving') && el.dataset.sheet!==view && plan!=='unfold') {
      el.removeAttribute('id')
      el.removeAttribute('aria-labelledby')
      for (const node of el.querySelectorAll('[id]')) node.removeAttribute('id')
      const incoming = document.createElement('dialog')
      incoming.id = 'sheet'
      incoming.setAttribute('aria-labelledby','sheet-title')
      el.after(incoming)
      el = incoming
    }
    const previous = reclaim(el)
    trigger = from
    el.dataset.sheet = view
    el.toggleAttribute('data-guided',plan==='guided')
    el.innerHTML = content(view)
    listen('addEventListener')
    if (captures) {
      const cells = []
      contact(captures, el.querySelector('canvas'), cells)
      const caption = el.querySelector('figcaption')
      if (view==='capture') endReview = review(el.querySelector('figure'),captures,cells)
      else captures.forEach(({ note }, i) => {
        const p = document.createElement('p')
        p.textContent = `${captures.length > 1 ? i + 1 + '. ' : ''}${note.text}`
        caption.append(p)
      })
    }
    if (view==='capture') from.setAttribute('aria-expanded','true')
    if (plan==='reveal' || plan==='guided') {
      if (plan==='guided') for (const node of el.querySelectorAll('button,input')) node.inert = !(control(node) >>> 16)
      el.open = true
      openSurface(el,previous)
      return
    }
    el.show()
    const focus = el.querySelector(plan==='search' ? 'input, .primary' : '.primary') ?? el.querySelector('button')
    focus.focus({ preventScroll: true })
    if (plan==='paste' || plan==='unfold') paste(el,top)
    else openSurface(el,previous)
  }

  // A closed picker retains no document listeners or private WASM slab.
  function listen(method) {
    document[method]('keydown',escape,true)
    document[method]('pointerdown',press,true)
    el[method]('keydown',navigate)
    el[method]('input',filter)
    el[method]('click',select)
  }
  function keydown(e, key) {
    const rows = key < 2 ? [] : [...el.querySelectorAll(key===2
      ? 'button:not([hidden]),input' : '[data-session]:not([hidden]), #paste')]
    const target = studio.hex_picker_key(sheet(),!!actions.guided,key,e.shiftKey,e.target?.tagName==='INPUT',
      rows.indexOf(e.target),rows.length)
    if (!target) return
    if (target===-1) {
      e.stopPropagation()
      return close()
    }
    e.preventDefault()
    if (target===-2) rows[0].click()
    else if (target===-3) el.querySelector('input').focus()
    else if (target>0) rows[target-1].focus()
  }
  function escape(e) {
    if (e.key==='Escape') keydown(e,0)
  }
  function navigate(e) {
    const key = keys.indexOf(e.key)
    if (key>0) keydown(e,key)
  }
  function press(e) {
    const dismissal = studio.hex_picker_press(sheet(),!!actions.guided,
      el.contains(e.target) || trigger?.contains(e.target),
      !!e.target.closest('#transport,#sound'),!!e.target.closest('#work'),!!e.target.closest('a'))
    if (!dismissal) return
    if (dismissal===2) {
      e.stopPropagation()
      document.addEventListener('pointerdown',finishPress,true)
      document.addEventListener('click',finishPress,true)
    }
    close(false)
  }
  function filter(e) {
    const n = dictionary.length
    const { written } = encoder.encodeInto(e.target.value.trim(),search.data.subarray(n))
    const mask = studio.hex_picker_filter(search.ptr,n,search.ptr+n,written)
    for (const [i,node] of el.querySelectorAll('[data-session]').entries()) node.hidden = !(mask & (1<<i))
    for (const [i,node] of el.querySelectorAll('[data-group]').entries()) node.hidden = !(mask & (16<<i))
    el.querySelector('[data-empty]').hidden = !!mask
  }
  function select(e) {
    const selected = e.target.closest('button')
    if (!selected) return
    const next = control(selected)
    const effect = effects[next >>> 16]
    if (!effect || effect==='transport') return
    close()
    if (effect==='rule') {
      state = next
      actions.ruleChanged(auto())
    } else if (effect==='paste') actions.paste()
    else if (effect==='discard') actions.discard()
    else if (effect==='send') actions.submit(selected.dataset.session)
    else if (effect==='run') actions.submit(null)
  }
  return {
    show, close,
    get open() { return el.open },
    get inspecting() { return el.open && el.dataset.sheet==='capture' },
    get choosing() { return el.open && el.dataset.sheet==='choose' },
    set demo(on) { state = command('demo',on) },
    get auto() { return auto() },
    get suggestion() { return suggested },
    set sent(name) {
      state = command('sent',name)
      if (name) labels[state & 15] = name
    },
    reset() { close(false); state = command('reset'); labels.length = 2 },
  }
}
