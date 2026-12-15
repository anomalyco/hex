import { reduced } from './motion.js'
import { slab, studio } from './blood.js'

// A normal macOS pointer cursor whose tip sits directly on the ink coordinate (0, 0).
export function arrow(stage) {
  const el = document.createElement('div')
  el.className = 'hx-pointer'
  el.setAttribute('aria-hidden', 'true')
  el.innerHTML = '<svg class="ptr" viewBox="0 0 24 24" width="22" height="22">'
    + '<path d="M1.5 1.5 L1.5 17.8 L5.6 14.0 L8.5 20.6 L11.1 19.5 L8.2 12.9 L13.8 12.9 Z" fill="#0b0b0d" stroke="#ffffff" stroke-width="1.45" stroke-linejoin="round" stroke-linecap="round"/>'
    + '</svg>'
  stage.append(el)
  let visible = false
  return {
    place(x, y, { scale = 1, pressure = 0, lean = 0 } = {}) {
      el.style.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0) rotate(${lean.toFixed(2)}deg) scale(${scale})`
      el.style.setProperty('--l', 1 - pressure)
    },
    show(on, opacity = 1) {
      if (on) el.style.opacity = opacity
      if (on === visible) return
      visible = on
      el.classList.toggle('on', on)
      if (!on) el.style.opacity = 0
    },
  }
}

function place(hand, pose) {
  hand.place(pose[0], pose[1], { scale:pose[2], pressure:pose[3], lean:pose[4] })
}

// The pen and the real buttons take turns with one arrow. Keep both the
// on-screen pose and the actual ink on the performance clock.
export function pointer(stage, loops, strokes) {
  const hand = arrow(stage)
  const wrist = slab(Float64Array,22)
  wrist.data.fill(0)
  let pens = slab(Float64Array,15*8)
  let target, contact, playing = false

  function aim(node) {
    if (target===node) return false
    target?.style.removeProperty('scale')
    target = node
    return true
  }
  function sample(now = performance.now(), button, left, away) {
    const hidden = reduced.matches || strokes.at(-1)?.live
    const changed = aim(hidden ? null : button)
    let i = 0
    if (!hidden && !target) for (const L of loops) {
      if (!L.pen || L.fade != null || !L.tip) continue
      if (i + 15 > pens.len) {
        const next = slab(Float64Array,pens.len*2)
        next.data.set(pens.data)
        pens.free()
        pens = next
      }
      const rows = pens.data
      rows[i++] = L.tip.x
      rows[i++] = L.tip.y
      rows[i++] = L.contact
      rows[i++] = L.lean
      rows[i++] = L.borrow ? 0 : L.clock()-L.t0
      rows[i++] = L.dur
      rows[i++] = L.s
      rows[i++] = L.t0
      rows[i++] = !!L.hold
      rows[i++] = !!L.borrow
      rows[i++] = L.borrow?.x
      rows[i++] = L.borrow?.y
      rows[i++] = L.acting?.grip
      rows[i++] = L.acting?.shake
      rows[i++] = !!L.acting?.returning
    }
    const box = target?.getBoundingClientRect()
    const mode = playing ? target ? 2 : away ? 3 : 1 : 0
    const action = studio.hex_ink_cursor(wrist.ptr,wrist.len,pens.ptr,i,innerWidth,innerHeight,
      !!hidden,mode,now,left,changed,box?.x,box?.y,box?.width,box?.height)
    const p = wrist.data
    if (action) place(hand,p)
    hand.show(!!action,p[5])
    if (action===3 && p[3]) target.style.scale = p[6]
    contact = action===2 ? { x:p[0], y:p[1], force:p[6] } : undefined
    if (action===3) return { x:p[0], y:p[1] }
  }
  return {
    sample,
    get playing() { return playing },
    get contact() { return contact },
    select(x,y,pressure,alpha) {
      studio.hex_ink_select(wrist.ptr,wrist.len,x,y,pressure,alpha)
      place(hand,wrist.data)
      hand.show(true,alpha)
    },
    begin(play, stroke, event) {
      const b = play.getBoundingClientRect()
      const x = stroke ? stroke.fx-scrollX : event?.detail ? event.clientX : b.x+b.width/2
      const y = stroke ? stroke.fy-scrollY : event?.detail ? event.clientY : b.y+b.height/2
      studio.hex_ink_depart(wrist.ptr,wrist.len,x,y)
      playing = true
    },
    end() {
      aim(null)
      playing = false
      contact = undefined
      hand.show(false)
    },
  }
}
