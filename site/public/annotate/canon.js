// The dissenter's pencil is yours. Trace from one singer to another.
// On the lift, make the speaker sing it back.
import { slab, studio } from './blood.js'
import { ink } from './ink.js'
import { reduced } from './motion.js'
import { lantern, reprise } from './signature.js'

function bead(c,d,point,radius) {
  lantern(c,(point[0]-scrollX)*d,(point[1]-scrollY)*d,radius*d)
}

export function canon(art, sing, answer) {
  const room = art.closest('#studio')
  const hidden = reprise(room,sing,stop,ink.autograph)
  const tune = slab(Float64Array,20+9*3)
  let current, keyboard, timer, path
  function stop() {
    hidden.stop()
    clearTimeout(timer)
    keyboard = undefined
    if (!current) return
    if (current.live) ink.strokeEnd(current,true)
    path?.free()
    path = undefined
    const light = current.light
    const at = current.fade ||= performance.now()
    current.cue = light && ((c,t,d)=>bead(c,d,light.dot,studio.hex_band_tail(t-at,light.r)))
    current = undefined
  }
  addEventListener('blur',stop)
  document.addEventListener('visibilitychange',stop)
  document.addEventListener('keydown',e=>{ if (e.key==='Escape') stop() })

  function play(s, wait, typed) {
    const now = performance.now()
    path = slab(Float64Array,s.pts.length*5)
    const tape = path.data
    for (let i=0; i<s.pts.length; i++) {
      tape[5*i] = s.pts[i][0]
      tape[5*i+1] = s.pts[i][1]
    }
    if (!studio.hex_band_canon(tune.ptr,tune.len,path.ptr,path.len,now,wait,typed)) {
      path.free()
      path = undefined
      s.fade = now
      return
    }
    s.cue = (c,time,d) => {
      if (s.fade || room.dataset.phase!=='ready' || document.hidden) return stop()
      const key = studio.hex_band_tick(tune.ptr,tune.len,path.ptr,path.len,time,1,reduced.matches)
      if (key<0) return stop()
      if (key) answer(key-1)
      const out = tune.data
      if (out[18]<0) return
      const light = s.light ??= { dot:[0,0], r:0 }
      light.dot[0] = out[16]; light.dot[1] = out[17]; light.r = out[18]
      bead(c,d,light.dot,light.r)
    }
  }

  function begin(key, origin, typed = false) {
    stop()
    let s
    sing(key)
    return {
      move(e, explicit) {
        const { clientX:x, clientY:y } = e
        if (!s) {
          if (!studio.hex_band_drawing(x-origin.clientX,y-origin.clientY,explicit!=null)) return
          // A number key may have taken the pencil while a fingertip
          // was resting on a singer. Retire its line on the first drag.
          if (explicit==null && (current || keyboard)) stop()
          s = current = ink.strokeBegin(origin.clientX,origin.clientY,origin.pressure,origin.pointerType,origin.timeStamp,true)
          studio.hex_band_record(tune.ptr,tune.len,key,origin.timeStamp,0,2)
        }
        if (s!==current) return
        ink.strokeAdd(s,x,y,e.pressure,e.pointerType,e.timeStamp)
        const k = explicit ?? Number(document.elementFromPoint(x,y)?.closest('[data-singer]')?.dataset.singer)
        if (studio.hex_band_record(tune.ptr,tune.len,k,e.timeStamp,s.pts.length-1,explicit!=null)) sing(k)
      },
      end(cancel, wait) {
        if (!s || s!==current) return
        if (cancel) return stop()
        play(s,wait,typed)
        ink.strokeEnd(s,false)
      },
    }
  }

  // Anchor a key to its face on the frame it was played.
  function keypress(key, button) {
    const r = button.getBoundingClientRect()
    const point = { clientX:r.x+r.width/2, clientY:r.y+r.height/2, pointerType:'mouse', timeStamp:performance.now() }
    if (!keyboard) keyboard = begin(key,point,true)
    else keyboard.move(point,key)
    clearTimeout(timer)
    timer = setTimeout(()=>{
      keyboard?.end(false)
      keyboard = undefined
    },studio.hex_band_key_wait())
  }
  return { begin, stop, keypress, set:hidden.set, enable:hidden.enable }
}
