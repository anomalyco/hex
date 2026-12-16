// The host binds clip IDs to recordings and keeps handles to the snapshots
// referenced by the score, the survivor and the archive.
import { lines } from './voice.js'
import { studio, slab, pageBits, noteId, noteKey, partId } from './blood.js'

export const clean = new Set(Array.from({ length:6 },(_,i)=>noteKey(studio.hex_look(i))))
const guest = { ...lines.friends, target:'guest' }
function choice(page, target, mode) {
  const pick = studio.hex_choice(pageBits(page),partId(target),mode)
  const id = noteKey(pick & 255)
  if (pick & 65536) return [{ id, target }]
  if (pick & 131072) return [guest]
  return pick > 255 ? [lines[id],lines[noteKey(pick>>8)]] : [lines[id]]
}
export const suggest = (page,target) => choice(page,target,0)[0]
export const tap = (page,target) => choice(page,target,1)
export const lesson = page => choice(page,null,2)

const pairs = [
  'Fix the typo. Make this a download button.',
  'Fix the typo and the download link.',
  'Change the headline and make this guy 3D.',
  'Show how Hex works. Add my voice.',
]
export function caption(notes, prompt = false) {
  const index = studio.hex_caption(notes.length,noteId(notes[0].id),noteId(notes[1]?.id),prompt)
  return pairs[index] ?? (notes.length===1 ? notes[0].text : `${notes.length} edits · ${notes.at(-1).text}`)
}

const revision = slab(Uint32Array,28)
let input = slab(Uint32Array,128)
export function revise(page, changes) {
  const n = changes.length*2
  if (page.size+n > input.len) {
    input.free()
    input = slab(Uint32Array,(page.size+n)*2)
  }
  const buf = input.data
  let i = 0
  for (const key of page) buf[i++] = noteId(key)
  for (const note of changes) {
    buf[i++] = noteId(note.id)
    buf[i++] = partId(note.target)
  }
  studio.hex_revise(revision.ptr,revision.len,input.ptr,page.size,input.ptr+page.size*4,n)
  const out = revision.data
  const result = new Set()
  for (let j=0; j<out[1]; j++) result.add(noteKey(out[j+2]))
  return result
}

const cursor = slab(Uint32Array,8)
export function history() {
  const draft = new Set(), pages = [draft]
  const state = new Uint32Array(cursor.len)
  const apply = (action,step,page) => {
    cursor.data.set(state)
    studio.hex_history(cursor.ptr,cursor.len,action,step,pages.length)
    state.set(cursor.data)
    if (state[6]) pages.splice(state[4],state[5],page)
    else if (state[5]) pages.splice(state[4],state[5])
  }
  return {
    get page() { return pages[state[0]] },
    get finished() { return !!state[1] },
    get undo() { return !!state[2] },
    get redo() { return !!state[3] },
    commit(changes) { apply(1,0,revise(pages[state[0]],changes)) },
    move(dir) { apply(2,dir) },
    finish() { apply(3,0) },
    rewind() { apply(4,0) },
    reset() { apply(5,0,draft) },
  }
}

let selection = slab(Float64Array,2048)
export function pick(points, targets) {
  const list = Object.entries(targets)
  const size = points.length*2
  const boxes = list.length*5
  if (size+boxes>selection.len) {
    selection.free()
    selection = slab(Float64Array,(size+boxes)*2)
  }
  const data = selection.data
  let k = 0
  for (const p of points) {
    data[k++] = p[0]
    data[k++] = p[1]
  }
  for (const [,box] of list) {
    data[k++] = box.left
    data[k++] = box.top
    data[k++] = box.width
    data[k++] = box.height
    data[k++] = box.bottom
  }
  const i = studio.hex_pick(selection.ptr,size,selection.ptr+size*8,boxes)
  return list[i-1]?.[0] ?? 'ground'
}

const amplitudes = new WeakMap()
export function levelAt(note, ms) {
  if (!note) return 0
  let samples = amplitudes.get(note)
  if (!samples) {
    samples = slab(Uint8Array,note.envelope.length)
    const data = samples.data
    for (let i=0; i<data.length; i++) data[i] = parseInt(note.envelope[i],16)
    amplitudes.set(note,samples)
  }
  return studio.hex_level(samples.ptr,samples.len,ms,note.duration)
}
