// The page compiles each Blood library once and sends the module to the
// workers. Every worker instantiates it with an independent heap.
const worker = typeof WorkerGlobalScope!=='undefined' && self instanceof WorkerGlobalScope
const packed = typeof HEX_PACKED!=='undefined'

async function wasm(file) {
  const url = new URL(file,import.meta.url)
  if (url.protocol==='file:' && typeof Bun!=='undefined')
    return WebAssembly.instantiate(await Bun.file(url).arrayBuffer(),{})
  const response = await fetch(url)
  if (!response.ok) throw Error(`${file} unavailable (${response.status})`)
  const source = packed ? new Response(response.body.pipeThrough(new DecompressionStream('gzip')), {
    headers:{ 'Content-Type':'application/wasm' },
  }) : response
  if (WebAssembly.instantiateStreaming && source.headers.get('content-type')==='application/wasm')
    return WebAssembly.instantiateStreaming(source,{})
  return WebAssembly.instantiate(await source.arrayBuffer(),{})
}

export const [visual,audio] = worker ? [] : await Promise.all([
  wasm(packed ? 'studio.wasm.pack?v=5' : 'studio.wasm?v=5'),
  wasm(packed ? 'annotate-sfx.wasm.pack?v=8' : 'annotate-sfx.wasm?v=8'),
]).catch(e => { globalThis.document?.documentElement.setAttribute('data-static', ''); throw e })
export const studio = visual?.instance.exports
export const sfx = audio?.instance.exports
studio?.__wasm_call_ctors?.()
sfx?.__wasm_call_ctors?.()

// Blood slices lower to (byte address, element count). Other allocations can
// grow the heap; a view from before the growth no longer points at the slab.
export function slab(Type, len, lib = studio) {
  const bytes = len * Type.BYTES_PER_ELEMENT
  let ptr = lib.blood_alloc(bytes,16) >>> 0
  if (!ptr) throw Error('Out of stage memory')
  let view
  return {
    get ptr() { return ptr }, len,
    get data() {
      if (!ptr) throw Error('Released stage buffer')
      if (view?.buffer!==lib.memory.buffer) view = new Type(lib.memory.buffer,ptr,len)
      return view
    },
    free() {
      if (ptr) lib.blood_free(ptr,bytes)
      ptr = 0
      view = undefined
    },
  }
}
