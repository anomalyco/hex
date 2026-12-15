// The ink, page compositor, and actor all use the same stage coordinates.
// Indexed models and bounded implicit surfaces share this WebGL 2 pass.
// Its canvas sits behind the buttons and the live, selectable text.
import { slab } from './blood.js'
import { vertex } from './surface.js'
import { actor } from './actor.js'
import { sculpture } from './sculpt.js'
import { tailor } from './mesh.js'
import { planet } from './planet.js'
import { lettering, metal } from './metal.js'
import { nerves } from './nerves.js'
import { ring } from './raster.js'
import { bite } from './bite.js'
import { instrument } from './instrument.js'
import { landscape } from './landscape.js'

// The site build replaces each GLSL literal with a slot in a shared
// archive. The editable page uses the original inline source directly.
let sections
async function shaders() {
  if (typeof HEX_GLSL === 'undefined') return
  const file = await fetch(HEX_GLSL)
  if (!file.ok) throw Error('Missing the lighting library')
  const stream = file.body.pipeThrough(new DecompressionStream('gzip'))
  sections = (await new Response(stream).text()).split('\0')
}

function compile(g, vertex, fragment) {
  const p = g.createProgram()
  for (const [type, code] of [[g.VERTEX_SHADER, vertex], [g.FRAGMENT_SHADER, fragment]]) {
    const s = g.createShader(type)
    g.shaderSource(s, sections ? code.replace(/@(\d+);/g, (_,slot)=>sections[slot]) : code)
    g.compileShader(s)
    g.attachShader(p, s)
    g.deleteShader(s)
  }
  g.linkProgram(p)
  if (!g.getProgramParameter(p, g.LINK_STATUS)) {
    const notes = g.getAttachedShaders(p).map(s => g.getShaderInfoLog(s)).join('')
    throw Error(notes || g.getProgramInfoLog(p))
  }
  const u = {}
  const count = g.getProgramParameter(p, g.ACTIVE_UNIFORMS)
  for (let i = 0; i < count; i++) {
    const key = g.getActiveUniform(p, i).name
    u[key] = g.getUniformLocation(p, key)
  }
  return { p, u }
}

function program(g, fragment, camera, shape = vertex) {
  const { p, u } = compile(g, shape, fragment)
  g.useProgram(p)
  if (u.tissue) g.uniform1i(u.tissue, 0)
  if (u.coasts) g.uniform1i(u.coasts, 1)
  if (u.mould) g.uniform1i(u.mould, 2)
  if (u.probe) g.uniform1i(u.probe, 3)
  if (u.crayon) g.uniform1i(u.crayon, 4)
  return box => {
    g.useProgram(p)
    const { width, height } = camera.viewport ?? g.canvas
    g.uniform2f(u.stage, width, height)
    g.uniform4f(u.box, box[0], box[1], box[2], box[3])
    g.uniform1f(u.aa, box[4])
    return u
  }
}

function image(g, unit, src, size, height = size) {
  g.activeTexture(g.TEXTURE0 + unit)
  const texture = src ? null : g.createTexture()
  if (texture) g.bindTexture(g.TEXTURE_2D, texture)
  if (size) {
    g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, size, height, 0, g.RGBA, g.UNSIGNED_BYTE, src)
  } else if (src) {
    g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, src)
  } else {
    const blank = new Uint8Array([127, 0, 127, 127])
    g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, 1, 1, 0, g.RGBA, g.UNSIGNED_BYTE, blank)
  }
  g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MAG_FILTER, g.LINEAR)
  g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MIN_FILTER, g.LINEAR_MIPMAP_LINEAR)
  g.generateMipmap(g.TEXTURE_2D)
  return texture
}

// Project the backlight rather than feeding an entire canvas back to
// the GPU. One column of the light probe describes four measurements.
function bounce(g) {
  image(g,3)
  g.texParameteri(g.TEXTURE_2D,g.TEXTURE_MIN_FILTER,g.LINEAR)
  g.texParameteri(g.TEXTURE_2D,g.TEXTURE_WRAP_S,g.CLAMP_TO_EDGE)
  let width = 0
  return pixels => {
    if (!pixels) return
    g.activeTexture(g.TEXTURE3)
    if (width!==pixels.length/4) {
      width = pixels.length/4
      g.texImage2D(g.TEXTURE_2D,0,g.RGBA,width,1,0,g.RGBA,g.UNSIGNED_BYTE,pixels)
    } else g.texSubImage2D(g.TEXTURE_2D,0,0,0,width,1,g.RGBA,g.UNSIGNED_BYTE,pixels)
  }
}

function portraits(g, {lib, allocate}, camera) {
  const portrait = program(g, actor, camera, sculpture)
  const fit = tailor(g,lib,allocate)
  const plate = allocate(Float64Array,11)
  return (a, frame, index) => {
    const e = frame.earth
    const {width,height} = camera.viewport ?? g.canvas
    const flags = lib.hex_studio_head(plate.ptr,plate.len,width,height,camera.x,camera.y,camera.d,
      a.x,a.y,a.r,a.opacity,index,a.live,a.seat,a.role,e?.x,e?.y,e?.r,a.altitude??0,
      frame.pilot===a,!!frame.satellite)
    if (flags & 1) {
      const box = plate.data, u = portrait(box)
      g.enable(g.DEPTH_TEST)
      g.depthRange(box[5],box[6])
      if (flags & 2) g.uniform4f(u.socketMap,box[7],box[8],box[9],box[10])
      g.uniform3f(u.returnLight,camera.backlight,frame.kick??0,e?.spin??0)
      g.uniform3f(u.spill,frame.type??0,frame.air??0,frame.chrome??0)
      g.uniform1f(u.modem,frame.modem??0)
      fit(u,a,frame,box[2])
      g.disable(g.DEPTH_TEST)
    }
    return flags & 4
  }
}

function planets(g, {lib, allocate}, camera) {
  const globe = program(g,planet,camera)
  const plate = allocate(Float64Array,9)
  const seats = allocate(Float64Array,28), anchors = allocate(Float32Array,28)
  anchors.data.fill(0)
  image(g,4)
  let orbit
  return (p, frame, people) => {
    const raw = seats.data, f = frame.satellite
    for (let i=0;i<7;i++) {
      const a = i<6 ? people[i] : frame.pilot
      raw[4*i] = a?.x
      raw[4*i+1] = a?.y
      raw[4*i+2] = a?.r
      raw[4*i+3] = a?.fuse
    }
    if (!lib.hex_studio_planet(plate.ptr,plate.len,anchors.ptr,anchors.len,seats.ptr,seats.len,
      g.canvas.width,g.canvas.height,camera.x,camera.y,camera.d,p.x,p.y,p.r,p.opacity,
      frame.centre,!!f?.eclipse,f?.x,f?.y,f?.r,f?.roll)) return
    const box = plate.data, u = globe(box)
    const mark = frame.orbit
    if (mark) {
      if (orbit!==mark.image) {
        image(g,4,mark.image)
        orbit = mark.image
      }
      g.uniform4f(u.paper,mark.lean,mark.pitch,mark.turn,mark.opacity)
    } else g.uniform4f(u.paper,0,0,0,0)
    g.uniform4f(u.eclipse,box[5],box[6],box[7],box[8])
    g.uniform4fv(u['joins[0]'],anchors.data)
    g.uniform4f(u.orbit,p.spin,p.pitch,p.clouds,p.opacity)
    g.uniform4f(u.material,1,1,p.live,frame.pulse)
    g.uniform4f(u.lamp,frame.nibX,frame.nibY,frame.ink,frame.t)
    g.drawArrays(g.TRIANGLE_STRIP,0,4)
  }
}

function printer(g, {lib, allocate}, camera) {
  const cast = program(g,metal,camera)
  const state = allocate(Float64Array,5), waves = allocate(Float32Array,24)
  const plate = allocate(Float64Array,8)
  state.data.fill(0)
  return (sheet, lines, frame, voice, progress) => {
    const contact = frame.surface, finger = contact?.finger, area = contact?.plate
    const {width,height} = g.canvas
    lib.hex_studio_wake(state.ptr,state.len,waves.ptr,waves.len,progress,height,!!contact,contact?.dt,
      !!finger,finger?.x,finger?.y,!!finger?.held,area?.[0],area?.[1],area?.[2],area?.[3])
    const a = frame.pilot
    for (let i=0;i<lines.length;i++) {
      const line = lines[i]
      lib.hex_studio_line(plate.ptr,plate.len,width,height,camera.d,i,line.x,line.y,line.width,
        sheet.widths[i],sheet.width,sheet.row,sheet.pad,frame.beat,a?.left??0,a?.right??0)
      const box = plate.data, u = cast(box)
      g.uniform4f(u.sheet,i,box[5],camera.backlight,box[6])
      g.uniform4f(u.lamp,frame.nibX,frame.nibY,frame.ink,frame.t)
      g.uniform4f(u.material,progress,frame.space,frame.wet,frame.pulse)
      g.uniform4fv(u['wake[0]'],waves.data)
      g.uniform4f(u.period,...sheet.period[i],box[7])
      g.uniform4f(u.ink,a?.gx??0,frame.wet,voice,a?.gy??0)
      g.drawArrays(g.TRIANGLE_STRIP,0,4)
    }
  }
}

export function renderer(canvas, studio, refresh) {
  const g = canvas.getContext('webgl2', {
    alpha: true, depth: true, stencil: false, antialias: true,
    premultipliedAlpha: true, preserveDrawingBuffer: true, powerPreference: 'low-power',
  })
  if (!g) return
  let lib, slot, valley, plate
  const camera = {}
  let head, globe, relief, shore, type, sheet, network, gold, light, teeth, silk, ready = false
  // A restored context owns a fresh set of GPU resources and scratch.
  const buffers = []
  function allocate(Type, len) {
    const buffer = slab(Type,len,lib)
    buffers.push(buffer)
    return buffer
  }
  function release() {
    for (const buffer of buffers) buffer.free()
    buffers.length = 0
  }
  function init() {
    if (!lib || g.isContextLost()) return
    try {
      const memory = { lib, allocate }
      plate = allocate(Float64Array,6)
      head = portraits(g,memory,camera)
      globe = planets(g,memory,camera)
      image(g, 0)
      image(g, 1)
      type = printer(g,memory,camera)
      teeth = program(g,bite,camera)
      network = nerves(g,compile)
      silk = instrument(g,compile,memory)
      valley = landscape(g,compile,image,camera,head,memory)
      gold = undefined
      image(g,2)
      light = bounce(g)
      if (sheet) image(g,2,sheet.pixels,sheet.width,sheet.height)
      if (relief) image(g, 0, relief.pixels, relief.size)
      if (shore) image(g, 1, shore)
      g.depthFunc(g.LEQUAL)
      g.enable(g.BLEND)
      g.blendFunc(g.ONE, g.ONE_MINUS_SRC_ALPHA)
      ready = true
      refresh()
    } catch (e) {
      release()
      console.warn('Could not initialise the 3D stage.', e)
    }
  }
  canvas.addEventListener('webglcontextlost', e => {
    e.preventDefault()
    release()
    ready = false
    refresh()
  })
  canvas.addEventListener('webglcontextrestored', init)
  Promise.all([studio, shaders()]).then(([result]) => {
    lib = result?.instance.exports
    init()
    if (!ready) return
    const worker = new Worker(new URL('./lacquer.js', import.meta.url), { type: 'module' })
    worker.onmessage = ({ data }) => {
      relief = data
      if (ready) image(g, 0, data.pixels, data.size)
      refresh()
    }
    worker.postMessage({ module: result.module, size: 768, tissue: true })
  }).catch(() => {})
  lettering(studio).then(plate => {
    if (!plate) return
    sheet = plate
    if (ready) image(g,2,sheet.pixels,sheet.width,sheet.height)
    refresh()
  }).catch(() => {})
  const coast = new Image()
  coast.onload = () => {
    shore = coast
    if (ready) image(g, 1, shore)
    refresh()
  }
  coast.src = 'coasts.png'
  return {
    get ready() { return ready },
    get embossed() { return !!sheet && ready },
    landscape(f, light) { valley.project(f,light) },
    tear(f) { valley.tear(f) },
    title(lines, frame, level, progress) { type(sheet,lines,frame,level,progress) },
    begin(view, pixels, amount = 0) {
      lib.hex_studio_view(plate.ptr,plate.len,canvas.width,canvas.height,!!view,
        view?.x,view?.y,view?.d,!!pixels,amount)
      const lens = plate.data
      camera.x = lens[0]
      camera.y = lens[1]
      camera.d = lens[2]
      camera.backlight = lens[3]
      if (view) camera.mat = view.mat
      light(pixels)
      g.viewport(0,0,canvas.width,canvas.height)
      slot = 0
      g.clear(g.COLOR_BUFFER_BIT | g.DEPTH_BUFFER_BIT)
    },
    bite([x,y,r,h,space],p,lift) {
      lib.hex_studio_teeth(plate.ptr,plate.len,canvas.width,canvas.height,x,y,r,h,space,lift)
      const box = plate.data, u = teeth(box)
      g.uniform4f(u.lamp,0,0,p.light.pulse,p.light.t)
      g.uniform4f(u.material,p.bite.press,p.bite.open,box[5],0)
      g.drawArrays(g.TRIANGLE_STRIP,0,4)
    },
    ring(p, front) {
      gold ??= program(g,ring,camera)
      const a = p.hero
      lib.hex_studio_ring(plate.ptr,plate.len,canvas.width,canvas.height,
        camera.x,camera.y,camera.d,a.x,a.y,a.r,front)
      const box = plate.data, u = gold(box)
      g.uniform4f(u.orbit,...p.orbit,box[5])
      g.uniform1f(u.modem,p.light.modem)
      g.drawArrays(g.TRIANGLE_STRIP,0,4)
    },
    planet(pose, light, people = []) { globe(pose, light, people) },
    cloth(pile,quiet,at,matte) { silk(pile,camera,quiet,at,matte) },
    threads(state, ties, quiet) { network(state,camera,ties,quiet) },
    actor(pose, light) {
      const index = slot++
      if (head(pose,light,index)) head(light.satellite,light,index)
    },
  }
}
