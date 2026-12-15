import { sfx, slab } from './runtime.js'

// Labels for the sample cache and the public [render id, seconds, trim] API.
// Workers take the owner's module but have a separate heap.
const names = 'down up touch fibre lift snap lock air glass tick pop brake stamp felt rise bronze feed coin bass slide modem'.split(' ')
export const instruments = sfx && Object.fromEntries(names.map((name, id) =>
  [name, [id, sfx.hex_sound_duration(id), sfx.hex_sound_trim(id)]]))
const WIRE = 21, ROOM = 22

function reserve(w, len) {
  try { return slab(Float32Array, len, w) } catch { /* Optional layers can drop out. */ }
}

function sample(w, kind, take, rate, hz = 0) {
  const n = w.hex_sound_frames(kind,rate)
  if (!n) return
  const pcm = reserve(w,n*2)
  if (!pcm) return
  try {
    const len = w.hex_sound_sample(pcm.ptr,pcm.len,kind,take,rate,hz)
    if (len) return pcm.data.slice(0,len)
  } finally {
    pcm.free()
  }
}

export function synthesize(w, name, variant, rate) {
  const pcm = sample(w, names.indexOf(name), variant, rate)
  if (!pcm) throw Error('Invalid sound')
  return pcm
}
export const stringNote = (w, rate, hz) => sample(w, WIRE, 0, rate, hz)
export const walls = (w, rate) => w ? sample(w, ROOM, 0, rate) : undefined

export function vowel(w, samples, rate, hz) {
  if (!w?.hex_answer) return
  const tape = reserve(w, samples.length * 2)
  if (!tape) return
  try {
    tape.data.set(samples)
    if (!w.hex_answer(tape.ptr, tape.len, rate, hz)) return tape.data.slice(samples.length)
  } finally {
    tape.free()
  }
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  self.onmessage = ({ data: { module, rate } }) => {
    const w = new WebAssembly.Instance(module).exports
    w.__wasm_call_ctors?.()
    const list = slab(Float64Array, 4 * 128, w)
    const end = w.hex_sound_prime(list.ptr, list.len, rate)
    for (let i = 0; i < end; i += 4) {
      const row = list.data, id = row[i], variant = row[i+1]
      const pcm = sample(w, id, variant, row[i+2], row[i+3])
      if (!pcm) continue
      const key = id === WIRE ? { pitch: variant } : { name: names[id], variant }
      self.postMessage({ ...key, pcm }, [pcm.buffer])
    }
    list.free()
    self.close()
  }
}
