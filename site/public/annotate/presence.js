// Keep departing paint at its old coordinates as the new owner takes
// over layout and focus. A second click can claim the same element.
import { arrive, fade, open, reduced } from './motion.js'

const pending = new WeakMap()
const entries = new WeakMap()

function box(node) {
  if (!node.offsetWidth) return
  const style = getComputedStyle(node)
  if (style.visibility==='hidden') return
  return {
    display:style.display, opacity:Number(style.opacity),
    x:node.offsetLeft, y:node.offsetTop, w:node.offsetWidth, h:node.offsetHeight,
    absolute:style.position==='absolute', transform:style.transform, scale:style.scale,
    color:style.color, face:style.background, shadow:style.boxShadow,
  }
}

// Disarm the previous finish handler before the next tap can reuse a sheet.
export function reclaim(node) {
  const finish = pending.get(node)
  if (!finish) return
  const current = box(node)
  finish()
  return current
}

function enter(node, prior, unfold = false) {
  entries.get(node)?.cancel()
  const to = Number(getComputedStyle(node).opacity)
  const arrival = !prior && unfold && !reduced.matches
    ? open(node)
    : fade(node,prior?.opacity ?? 0,to,prior?.transform)
  if (node.id==='phrase') arrival.id = 'line'
  entries.set(node,arrival)
}

export function openSurface(node, prior) {
  enter(node,prior,true)
}

export function disable(node, flag) {
  if (node.disabled===flag) return
  const prior = box(node)
  node.disabled = flag
  if (prior && !pending.has(node)) enter(node,prior)
}

function retire(node, old, done) {
  entries.get(node)?.cancel()
  if (!old || old.opacity<.01) return done?.()
  const { style, inert } = node
  node.inert = true
  const park = !old.absolute && !node.offsetWidth
  node.setAttribute('data-leaving','')
  style.setProperty('--display',old.display)
  if (park) {
    node.setAttribute('data-parked','')
    style.setProperty('--slot',`${old.y}px auto auto ${old.x}px`)
    style.setProperty('--width',`${old.w}px`)
    style.setProperty('--height',`${old.h}px`)
  }
  if (node.matches('.primary,.ib')) {
    style.setProperty('--color',old.color)
    style.setProperty('--face',old.face)
    style.setProperty('--shadow',old.shadow)
  }
  if (old.scale!=='none') style.setProperty('--pressure',old.scale)
  if (old.transform!=='none') style.setProperty('--pose',old.transform)
  const exit = fade(node,old.opacity,0)
  function finish() {
    if (pending.get(node)!==finish) return
    pending.delete(node)
    exit.onfinish = exit.oncancel = null
    exit.cancel()
    node.removeAttribute('data-leaving')
    node.removeAttribute('data-parked')
    node.inert = inert
    for (const prop of ['display','slot','width','height','color','face','shadow','pose','pressure']) {
      style.removeProperty('--'+prop)
    }
    done?.()
  }
  pending.set(node,finish)
  exit.onfinish = exit.oncancel = finish
}

export function dismissSurface(node,hide,done) {
  const old = box(node)
  for (const a of node.getAnimations()) a.cancel()
  hide()
  retire(node,old,done)
}

// Also watch CSS breakpoints: on a phone the rule takes the waveform's
// space and the recorder temporarily covers the nav.
export function slots(nodes) {
  const before = nodes.map(box)
  return () => {
    nodes.forEach((node,i)=>{
      const leaving = pending.get(node)
      if (leaving && node.hidden) return
      // Measure the new layout without the exit's display override.
      // A second update that still hides this slot keeps the same exit.
      if (leaving) node.removeAttribute('data-leaving')
      const was = before[i]
      if (!node.offsetWidth || getComputedStyle(node).visibility==='hidden') {
        if (leaving) node.setAttribute('data-leaving','')
        else if (was) retire(node,was)
      } else if (!was || leaving) {
        leaving?.()
        enter(node,was,node.id==='recorder')
      }
    })
  }
}

// Capture the previous line before changing its flex neighbours. Measure
// the new transcript after layout; a single cue can change both at once.
let composing = false
export function changeLine(node, write) {
  if (composing) return write()
  const flag = document.getElementById('confirmed')
  const prior = Number(getComputedStyle(flag).opacity) > .01 ? flag : node
  const bar = node.closest('#bar')
  const b = prior.getBoundingClientRect()
  const origin = bar.getBoundingClientRect()
  const style = getComputedStyle(prior)
  const alpha = Number(style.opacity)
  const { fontSize, fontWeight, lineHeight, letterSpacing, textWrap, gap } = style
  const text = prior.textContent
  const words = [...prior.childNodes].map(w=>w.cloneNode(true))

  composing = true
  try { write() } finally { composing = false }

  const visible = !!node.offsetWidth
  if (prior===node && text===node.textContent && !!b.width===visible) {
    // A confirmation interrupted by a new command can still be covering
    // this line, even when the next prompt happens to say the same thing.
    if (visible && Number(getComputedStyle(node).opacity)>alpha+.01) enter(node,{opacity:alpha})
    if (visible && !reduced.matches) {
      const now = node.getBoundingClientRect()
      const x = b.left-now.left, y = b.top-now.top
      if (Math.abs(x)+Math.abs(y)>1) {
        const move = arrive(node,u=>({ translate:`${x*(1-u)}px ${y*(1-u)}px` }),.31)
        move.id = 'position'
      }
    }
    return
  }
  for (const animation of node.getAnimations()) if (animation.id==='position') animation.cancel()
  entries.get(node)?.cancel()
  if (text && b.width && alpha>.01) {
    const last = document.createElement('p')
    last.className = 'prev-line'
    last.setAttribute('aria-hidden','true')
    last.append(...words)
    Object.assign(last.style,{
      fontSize, fontWeight, letterSpacing, lineHeight, textWrap, gap,
      width:b.width+'px', height:b.height+'px', top:b.top-origin.top+'px', left:b.left-origin.left+'px',
    })
    if (prior===flag) last.classList.add('receipt')
    bar.prepend(last)
    const leave = fade(last,alpha,0)
    leave.onfinish = leave.oncancel = ()=>last.remove()
  }
  if (!visible) return
  // A cancelled stroke can restore the prompt even before the next paint.
  // Reverse from the displayed shade rather than dimming the same words twice.
  const returning = [...bar.querySelectorAll('.prev-line')].find(p=>p.textContent===node.textContent)
  const current = returning && box(returning)
  returning?.remove()
  enter(node,current)
}

export function setLine(node,...words) {
  changeLine(node,()=>node.replaceChildren(...words))
}

// An early Send can interrupt a print in midair. Keep its actual flight
// running under the fade. A print already landing finishes on its own.
export function settlePrint(node) {
  const slide = node.getAnimations()[0]
  if (!slide || pending.has(node)) return
  const from = Number(getComputedStyle(node).opacity)
  if (!from) return node.remove()
  const exit = fade(node,from,0)
  if (slide.effect.getComputedTiming().endTime-slide.currentTime < exit.effect.getTiming().duration) {
    exit.cancel()
    return
  }
  pending.set(node,()=>node.remove())
  exit.onfinish = exit.oncancel = () => node.remove()
}
