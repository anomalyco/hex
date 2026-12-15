// One texture upload, never an allocation on an animation frame.
import { slab } from './runtime.js'

onmessage = ({ data: { module, size, height, tissue, glyphs, radius } }) => {
  const w = new WebAssembly.Instance(module).exports
  w.__wasm_call_ctors?.()
  const info = slab(Uint32Array,2,w)
  let target
  try {
    if (w.hex_studio_texture(info.ptr,info.len,size,height,!!tissue,!!glyphs)) throw Error('Invalid surface')
    const [length,kind] = info.data
    target = slab(Uint8ClampedArray,4*length,w)
    if (glyphs) target.data.set(glyphs)
    const draw = [w.hex_lacquer,w.hex_tissue,w.hex_sky,w.hex_emboss][kind]
    if (draw(target.ptr,length,size,height,radius)) throw Error('Invalid surface')
    const pixels = target.data.slice()
    postMessage({ size, height, pixels },[pixels.buffer])
  } finally {
    target?.free()
    info.free()
    close()
  }
}
