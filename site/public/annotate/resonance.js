import { slab, studio } from './blood.js'
import { reduced } from './motion.js'
import { alphabet, lines } from './voice.js'

// Keep the two tracks of the current take packed between frames.
function track(letters) {
  let saved, bytes
  return text => {
    text ||= ''
    if (text!==saved) {
      saved = text
      if (!bytes || text.length>bytes.len) {
        bytes?.free()
        bytes = slab(Uint8Array,Math.max(128,text.length))
      }
      const data = bytes.data
      for (let i=0; i<text.length; i++) data[i] = letters.indexOf(text[i])
    }
    return bytes.ptr
  }
}
const air = track(alphabet), level = track('0123456789abcdef')

export function airAt(note, ms) {
  return studio.hex_band_air(air(note?.air),note?.air?.length ?? 0,note?.duration ?? 0,ms)
}

export function scope(canvas) {
  const c = canvas.getContext('2d')
  const face = slab(Float64Array,17+11*3)
  face.data.fill(0)
  return (note, ms = 0, dt = 1, vowel) => {
    if (!note && vowel!=null) { note = lines.no; ms = vowel }
    if (!studio.hex_band_scope(face.ptr,face.len,level(note?.envelope),note?.envelope?.length ?? 0,
      air(note?.air),note?.air?.length ?? 0,note?.duration ?? 0,ms,dt,reduced.matches,
      canvas.width,canvas.height)) return
    const bars = face.data
    c.clearRect(0,0,canvas.width,canvas.height)
    c.lineCap = 'round'
    c.lineWidth = bars[14]
    c.strokeStyle = `rgb(255 ${bars[15]} ${bars[16]})`
    c.beginPath()
    for (let i=17; i<bars.length; i+=3) {
      c.moveTo(bars[i],bars[i+1])
      c.lineTo(bars[i],bars[i+2])
    }
    c.stroke()
  }
}
