// Blood holds the cue sheet, voices and tempo map. The browser binds the
// returned slots to the actual clips and DOM callback names.
import { studio, slab, noteId, noteKey } from './blood.js'
import { lines, notes } from './voice.js'

export const downbeat = studio.hex_tempo
export const beatAt = studio.hex_beat
export const timeline = slab(Float64Array,768)
const lengths = slab(Float64Array,notes.length+1)
for (const note of notes) lengths.data[noteId(note.id)] = note.duration
if (studio.hex_timeline(timeline.ptr,timeline.len,lengths.ptr,lengths.len)) throw Error('Missing voice cuts')
lengths.free()
const a = timeline.data, [begin,lead,cut,end] = a, [clutch,burst,dismissal] = a.subarray(7,10), count = a[14]
export const music = { begin:lead, cut, end }
export { clutch, burst, dismissal }
export const buttons = [undefined,'send','choose','save']

const nibs = slab(Float64Array,16)
export function nib(note) {
  nibs.data.set(note.words,2)
  studio.hex_nib(nibs.ptr,2,nibs.ptr+16,note.words.length,noteId(note.id),note.duration)
  return { delay:nibs.data[0], length:nibs.data[1] }
}

let speech = slab(Float64Array,8)
export function phrases(list, at = 0) {
  const n = 2*list.length
  if (n>speech.len) {
    speech.free()
    speech = slab(Float64Array,n)
  }
  const data = speech.data
  list.forEach((note,i)=>data[2*i] = note.duration)
  studio.hex_phrases(speech.ptr,n,at)
  return list.map((note,i)=>({ note, start:data[2*i], end:data[2*i+1] }))
}

export function walkthrough() {
  // Each run needs its own mark handles, but reads the same immutable times.
  const cues = Array.from({ length:count },(_,i)=>{
    const k = 16 + 8*i
    const [first,second,start,stop,hit,peek,button,send] = timeline.data.subarray(k,k+8)
    const notes = [lines[noteKey(first)]]
    if (second) notes.push(lines[noteKey(second)])
    return {
      index:i, id:notes.at(-1).id, notes, turns:phrases(notes,start), start, end:stop,
      hit:hit<begin?null:hit, peek:peek<begin?undefined:peek, button:buttons[button], send:!!send,
    }
  })
  return { cues, begin, end }
}
