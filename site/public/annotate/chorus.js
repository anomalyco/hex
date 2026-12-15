import { reduced } from './motion.js'
import { slab, studio } from './blood.js'
import { sound } from './audio.js'
import { canon } from './canon.js'

// Clockwise from the headphones. The answers make a D major sixth.
const pitches = ['D2','F♯2','A2','B2','D3','F♯3']
const seats = [5,0,1,2,3,4]
const hero = ['gx','gy','open','round','smile','browL','browR','pitch','stretch']
const actor = ['x','y','r','gx','gy','stretch','roll','song','open','drop','smile','round','browL','browR','pupil']

export function chorus(art, request) {
  const state = slab(Float64Array,20+6*17)
  const pose = slab(Float64Array,hero.length+6*20)
  state.data.fill(0)
  let enabled = false, keyboard, quiet
  const keys = seats.map((seat, i) => {
    const key = document.createElement('button')
    key.dataset.singer = i
    key.hidden = true
    key.setAttribute('aria-label',`Play voice ${i+1}, ${pitches[i]}`)
    key.setAttribute('aria-keyshortcuts',i+1)
    key.addEventListener('focus', request)
    art.append(key)
    const s = { seat, key, hover:false, hold:0 }
    key.addEventListener('pointerenter', () => { s.hover = true })
    key.addEventListener('pointerleave', () => { s.hover = false })
    return s
  })

  function hush() { studio.hex_band_hush(state.ptr,state.len) }
  function sing(i, reply = false) {
    const hold = studio.hex_band_sing(state.ptr,state.len,i,performance.now(),reply,reduced.matches)
    if (hold<0) return
    sound.answer(i,state.data[0])
    if (hold && reply) {
      clearTimeout(quiet)
      quiet = setTimeout(()=>{ hush(); request() },hold)
    } else if (hold) {
      const s = keys[i]
      clearTimeout(s.hold)
      s.hold = setTimeout(()=>{ s.hold = 0; request() },hold)
    }
    request()
  }
  const score = canon(art,sing,i=>sing(i,true))

  document.addEventListener('keydown', e => {
    const digit = e.key.length===1 ? +e.key : 0
    const blocked = e.altKey || e.metaKey || e.ctrlKey || e.repeat || !!e.target.closest('input,textarea,dialog,[contenteditable]')
    const i = studio.hex_band_key(state.ptr,state.len,digit,blocked,!!art.closest('[data-phase="ready"]'))
    if (i<0) return
    const r = keys[i].key.getBoundingClientRect()
    if (r.bottom<0 || r.y>innerHeight || !r.width) return
    e.preventDefault()
    score.keypress(i,keys[i].key)
  })

  return {
    sing(i) { score.stop(); sing(i) },
    conduct:score.begin,
    stop:score.stop,
    set(page, letter) {
      score.stop()
      score.set(letter)
      score.enable(enabled)
      hush()
      const guest = document.activeElement
      keyboard = page.has('friends') && guest?.id==='guest' && guest.matches(':focus-visible')
    },
    pose(p, live, now, dt, d, offset) {
      if (keyboard && document.activeElement!==document.body) keyboard = false
      if (studio.hex_band_live(state.ptr,state.len,live)) {
        score.enable(live)
        enabled = live
        for (const s of keys) {
          s.key.hidden = !enabled
          s.hover = false
          clearTimeout(s.hold)
          s.hold = 0
        }
      }
      if (!live) return
      if (keyboard) {
        keyboard = false
        keys[0].key.focus({ preventScroll:true })
      }
      const data = pose.data, focus = document.activeElement
      for (let k=0; k<hero.length; k++) data[k] = p.hero[hero[k]]
      for (let i=0; i<keys.length; i++) {
        const s = keys[i], a = p.people[s.seat], j = hero.length+20*i
        for (let k=0; k<actor.length; k++) data[j+k] = a[actor[k]]
        data[j+15] = +(s.hover || s.key===focus)
        data[j+16] = +!!s.hold
      }
      studio.hex_band_choir(state.ptr,state.len,pose.ptr,pose.len,now,dt,reduced.matches,d,offset)
      for (let k=0; k<hero.length; k++) p.hero[hero[k]] = data[k]
      for (let i=0; i<keys.length; i++) {
        const { seat, key } = keys[i], a = p.people[seat], j = hero.length+20*i
        for (let k=0; k<actor.length; k++) a[actor[k]] = data[j+k]
        const dx = data[j+17].toFixed(2), dy = data[j+18].toFixed(2), scale = data[j+19]
        key.style.transform = `translate(${dx}px,${dy}px) scale(${scale.toFixed(3)})`
        // Keep the focus keyline two screen pixels wide through a bow.
        if (key===focus) {
          key.style.outlineWidth = 2/scale+'px'
          key.style.outlineOffset = 3/scale+'px'
        }
      }
    },
  }
}
