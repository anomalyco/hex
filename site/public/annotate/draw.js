import { ink } from './ink.js'
import { pick } from './edits.js'
import { targets } from './capture.js'
import { sound } from './audio.js'
import { partId, partKey, slab, studio } from './blood.js'

export function drawing(work, actions) {
  const hand = slab(Float64Array, 12)
  hand.data.fill(0)
  const { ptr, len } = hand
  const UP = 0, CANCEL = 1, SHIFT = 2, ABORT = 3
  const PLAYING = 2, WRITING = 4, CANCELLED = 8
  const LIFT_SHIFT = 1, INSTRUMENT = 2, BEGIN = 4, CAPTURE = 5
  let stroke, gesture, part

  function press(e, hover) {
    const accept = studio.hex_gesture_press(ptr,len,hover,e.isPrimary,hover ? e.buttons : e.button,
      actions.blocked,e.shiftKey,e.pointerType==='mouse')
    if (!accept) return
    if (accept===2) finish(SHIFT)
    part = e.target.closest('[data-edit]')?.dataset.edit
    const key = e.target.closest('[data-singer]')
    const route = studio.hex_gesture_origin(ptr,len,e.pointerId,e.clientX,e.clientY,e.timeStamp,e.pressure,
      hover,e.shiftKey,e.pointerType==='pen',!!part,!!e.target.closest('button,a'),!!key)
    const wire = (route & 1) && actions.strum(e)
    gesture = route & 2 ? actions.conduct(+key.dataset.singer,e) : wire
    if (route && studio.hex_gesture_bind(ptr,len,!!wire,!!gesture,0)) work.setPointerCapture(e.pointerId)
  }
  function add(e) {
    ink.strokeAdd(stroke,e.clientX,e.clientY,e.pressure,e.pointerType,e.timeStamp)
  }
  function play(e) { gesture.move(e) }

  function move(e) {
    const mode = studio.hex_gesture_move(ptr,len,e.pointerId,e.shiftKey,e.clientX,e.clientY,e.pressure,e.timeStamp)
    if (!mode) return
    if (mode===LIFT_SHIFT) return finish(SHIFT)
    if (mode===BEGIN || mode===CAPTURE) {
      if (mode===CAPTURE && work.hasPointerCapture(e.pointerId)===false) work.setPointerCapture(e.pointerId)
      actions.prepare()
      const [,x,y,at,pressure] = hand.data
      stroke = ink.strokeBegin(x,y,pressure,e.pointerType,at)
      studio.hex_gesture_bind(ptr,len,0,0,1)
      actions.draw(stroke,part)
      sound.hit('touch',0,.9,1,sound.panAt(x))
    }
    const send = mode===INSTRUMENT ? play : add
    const samples = e.getCoalescedEvents?.()
    if (samples?.length) for (const sample of samples) send(sample)
    else send(e)
    if (send===add) sound.rub(stroke,e.clientX)
  }

  function finish(reason, e) {
    const end = studio.hex_gesture_end(ptr,len,reason,e?.pointerId)
    if (!end) return
    const id = hand.data[0], cancel = !!(end & CANCELLED)
    if (end & PLAYING) {
      gesture.end(cancel)
      gesture = undefined
    }
    if (end & WRITING) {
      const s = stroke
      stroke = undefined
      sound.lift(s.fx - scrollX)
      ink.strokeEnd(s,cancel)
      if (cancel) actions.cancel(s)
      else actions.release(s,pick(s.pts,targets()))
    }
    if (work.hasPointerCapture(id)) work.releasePointerCapture(id)
  }
  const cancel = () => finish(ABORT)
  work.addEventListener('dragstart', e => e.preventDefault())
  work.addEventListener('pointerdown', e => press(e,false))
  work.addEventListener('pointermove', e => press(e,true))
  addEventListener('pointermove', move)
  addEventListener('pointerup', e => {
    const tail = studio.hex_gesture_tail(ptr,len,e.pointerId)
    if (tail & PLAYING) play(e)
    if (tail & WRITING) add(e)
    finish(UP,e)
  })
  addEventListener('pointercancel', e => finish(CANCEL,e))
  addEventListener('keyup', e => { if (e.key==='Shift') finish(SHIFT) })
  addEventListener('blur', cancel)
  work.addEventListener('click', e => {
    const singer = e.target.closest('[data-singer]')
    const part = e.target.closest('[data-edit]')?.dataset.edit
    const hit = studio.hex_gesture_click(ptr,len,e.detail,!!e.target.closest('a'),actions.blocked,
      !!e.target.closest('#dial'),!!singer,partId(part))
    if (hit===-1) e.preventDefault()
    else if (hit===-2) actions.dial()
    else if (hit===-3) actions.sing(+singer.dataset.singer)
    else if (hit) actions.tap(partKey(hit),e)
  })
  return { get held() { return !!studio.hex_gesture_held(ptr,len) }, cancel }
}
