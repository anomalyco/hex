// Workers receive a compiled module and keep an independent heap. The
// page-side score reader is for inspection, never part of the audio pass.
import { sfx, slab } from './runtime.js'

export function score() {
  const table = slab(Float64Array,9*sfx.hex_score_notes(0,0,0),sfx)
  try {
    const count = sfx.hex_score_notes(table.ptr,table.len,0)
    if (!count) throw Error('Invalid score')
    const notes = [], a = table.data
    for (let k=0; k<count*9; k+=9) {
      notes.push({
        start:a[k], stop:a[k+1], part:a[k+2], hz:a[k+3], to:a[k+4],
        gain:a[k+5], pan:a[k+6], colour:a[k+7], seed:a[k+8],
      })
    }
    return notes
  } finally { table.free() }
}

function renderScore(w, rate = 44100, drive = 1) {
  const n = w.hex_score_frames(rate)
  if (!n) throw Error('Invalid score rate')
  const out = slab(Float32Array,n*2,w)
  try {
    if (w.hex_score_render(out.ptr,out.len,rate,drive)) throw Error('Invalid score')
    return out.data.slice()
  } finally { out.free() }
}

if (typeof WorkerGlobalScope!=='undefined' && self instanceof WorkerGlobalScope) {
  self.onmessage = ({ data:{ module } })=>{
    const w = new WebAssembly.Instance(module).exports
    w.__wasm_call_ctors?.()
    const pcm = renderScore(w)
    self.postMessage({ pcm, rate:44100 },[pcm.buffer])
    self.close()
  }
}
