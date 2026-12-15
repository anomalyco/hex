import { studio, slab } from './blood.js'
import { buttons, timeline, walkthrough } from './sequence.js'

// The display only supplies time and executes the commands it gets back.
// A whole missed frame, its edits and its pose come across in one call.
export function conductor(stage, display = globalThis) {
  const { cues, begin } = walkthrough()
  const state = slab(Float64Array,208)
  studio.hex_transport(state.ptr,state.len,timeline.ptr,timeline.len,0,0,0)
  const events = [
    null,stage.start,stage.finish,stage.peek,stage.apply,
    ()=>stage.pull?.('catch'),()=>stage.pull?.('strain'),()=>stage.pull?.('burst'),
    ()=>stage.pause(),(_,t)=>stage.resume(t),(_,t)=>stage.pose(t),()=>stage.done(),
  ]
  let pos = begin, running = false, frame
  function send(action, button = 0) {
    if (!state.ptr) return
    const count = studio.hex_transport(state.ptr,state.len,timeline.ptr,timeline.len,action,display.performance.now(),button)
    if (!count) return
    if (frame!=null) display.cancelAnimationFrame(frame)
    frame = undefined
    pos = state.data[0]
    running = !!state.data[1]
    for (let i=0; i<count; i++) {
      const kind = state.data[4+i*2], cue = state.data[5+i*2]
      events[kind]?.(cues[cue],pos)
      if (kind===11) state.free()
    }
    if (running) frame = display.requestAnimationFrame(tick)
  }
  function tick() { frame = undefined; send(3) }
  return {
    cues, time: () => pos,
    get paused() { return !running },
    resume: () => send(1),
    pause: () => send(2),
    press: button => send(4,buttons.indexOf(button)),
  }
}
