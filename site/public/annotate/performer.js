import { ink } from './ink.js'
import { setLine } from './presence.js'
import { sound } from './audio.js'
import { region } from './capture.js'
import { levelAt } from './edits.js'
import { nib } from './sequence.js'
import { noteId, partId, slab, studio as score } from './blood.js'

const shapes = ['loop','underline','block']
const SPEAK = 1, MARK = 2, MEASURE = 4, APPROACH = 8, TIMER = 16
const DROP = 1, DROP_CURRENT = 2, CLAIM = 3, REPLACE = 4, APPEND = 5

export function performer(page, announce) {
  const $ = id => document.getElementById(id)
  const text = $('phrase'), studio = $('studio')
  const cue = slab(Float64Array,12), pen = slab(Float64Array,5)
  let tape = slab(Float64Array,32)
  function space(n) {
    if (n>tape.len) {
      tape.free()
      tape = slab(Float64Array,n)
    }
    return tape.data
  }
  function rest() { page.look() }

  function words(note, from, to) {
    const tokens = note.text.split(' ').slice(from,to).map(s=>{
      const w = document.createElement('span')
      w.className = 'next'
      w.textContent = s
      return w
    })
    setLine(text,...tokens.flatMap((w,i)=>i ? [' ',w] : [w]))
    return tokens
  }

  function mark(turns, clock, i, phase) {
    const turn = turns[i], { note } = turn
    const { delay, length } = nib(note)
    const flags = score.hex_gesture_mark(pen.ptr,pen.len,noteId(note.id),partId(note.target),
      !!(turn.stroke || turn.loop),phase,i,turns.length,innerWidth,turn.start,delay)
    if (flags & 1) studio.setAttribute('data-marking','')
    if (!(flags & 2)) return
    const [kind,pad,lead,at,scale] = pen.data
    const subject = region(note.target,note.id)
    const b = subject.getBoundingClientRect()
    turn.delay = delay-lead
    turn.length = length+lead
    turn.focus = { x:b.x+b.width*.5, y:b.y+b.height*.5+scrollY }
    turn.loop = ink.loop(subject, {
      part:note.target, kind:shapes[kind], pad, dur:turn.length, at,
      clock, hold:!!(flags & 4), seed:note.offset, surface:'dark', scale,
    })
  }

  function approach(turns, clock) {
    if (!turns[0].loop) mark(turns,clock,0,3)
  }

  function read(turns, clock, markPage) {
    // Readers can be put aside or abandoned mid-turn. Keep their little
    // cursor with the binding and lend each the same scratch for a sample.
    const state = new Float64Array(cue.len)
    state[0] = -1
    state[1] = NaN
    let tokens

    function sample(t) {
      if (!turns.length) return
      const rows = space(2*turns.length)
      for (let i=0; i<turns.length; i++) {
        rows[i*2] = turns[i].start
        rows[i*2+1] = !!turns[i].stroke | (!!turns[i].loop << 1)
      }
      cue.data.set(state)
      const op = score.hex_gesture_step(cue.ptr,cue.len,tape.ptr,2*turns.length,t,innerWidth,markPage)
      const i = cue.data[0], ms = cue.data[5]
      const turn = turns[i], { note } = turn
      if (op & MARK) mark(turns,clock,i,0)
      if (op & SPEAK) sound.speak(note,ms)

      space(note.words.length).set(note.words)
      const change = score.hex_gesture_line(cue.ptr,cue.len,tape.ptr,note.words.length,
        noteId(note.id),op & MEASURE ? text.clientWidth : 0)
      state.set(cue.data)
      if (change) {
        tokens = words(note,state[4],state[9])
        announce(text.textContent)
      }
      if (op & APPROACH) mark(turns,clock,i+1,1)

      const hand = ink.nib()
      const pose = score.hex_gesture_gaze(hand?.held,turn.loop?.drawing(),turn.marked)
      const gaze = pose===1 ? hand : pose>=2 ? turn.loop.tip() : null
      if (pose===3 && gaze) {
        turn.marked = true
        const seconds = score.hex_gesture_contact(ms,turn.delay,turn.length)
        if (seconds) sound.mark(seconds,gaze.x)
      }
      if (pose>=2 && gaze) sound.follow(gaze.x)
      page.look(levelAt(note,state[6]),gaze,note,ms,turn.focus)
      if (op & TIMER) $('time').textContent = `${state[7]}:${String(state[8]).padStart(2,'0')}`
      for (let k=0; k<state[10]; k++) tokens[k].classList.remove('next')
    }

    function edit(op, stroke, note) {
      const rows = space(4*turns.length)
      for (let i=0; i<turns.length; i++) {
        const turn = turns[i]
        rows[4*i] = turn.start
        rows[4*i+1] = turn.end
        rows[4*i+2] = partId(turn.note.target)
        rows[4*i+3] = turn.stroke===stroke
      }
      cue.data.set(state)
      const action = score.hex_gesture_edit(cue.ptr,cue.len,tape.ptr,4*turns.length,op,
        partId(note?.target),note ? clock() : 0,note?.duration)
      state.set(cue.data)
      const i = state[9], start = state[10], end = state[11]
      if (action===DROP || action===DROP_CURRENT) {
        turns.splice(i,1)
        if (action===DROP_CURRENT) sound.silence()
      } else if (action===CLAIM) {
        turns[i].loop = undefined
        turns[i].stroke = stroke
      } else if (action===REPLACE) Object.assign(turns[i],{ note, start, end })
      else if (action===APPEND) turns.push({ note, start, end, stroke })
    }
    return {
      turns, sample,
      get done() { return !!score.hex_gesture_done(clock(),turns.at(-1)?.end) },
      add(note, stroke) { edit(0,stroke,note) },
      forget(stroke) { edit(1,stroke) },
      correct(stroke, note) { edit(2,stroke,note) },
      finish() {
        sound.silence()
        if (markPage) for (let i=0; i<turns.length; i++) {
          mark(turns,clock,i,2)
          turns[i].loop?.finish()
        }
        rest()
      },
      resume(t = clock()) {
        const turn = turns[state[0]]
        if (!turn || !score.hex_gesture_resume(pen.ptr,pen.len,t,turn.start,turn.end,turn.delay??0,turn.length)) return
        const [ms,seconds] = pen.data
        sound.speak(turn.note,ms)
        if (seconds && turn.loop?.drawing()) sound.mark(seconds,turn.loop.tip().x,true)
      },
    }
  }
  return { read, rest, approach }
}
