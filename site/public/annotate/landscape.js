// Print the speaking actor once per frame, including his expression,
// then light the valley from that texture. No readback to the CPU.
import { studio, slab } from './blood.js'
import { screen, sky, faults } from './heavens.js'
import { sprout, petal } from './meadow.js'
import { fracture } from './fracture.js'

export function landscape(g, compile, image, camera, head, {lib=studio, allocate=slab} = {}) {
  const horizon = compile(g,screen,sky)
  const field = compile(g,sprout,petal)
  const glitch = compile(g,screen,faults)
  const scatter = fracture(g,compile)
  const texture = g.TEXTURE_2D
  const still = slab(Float64Array,15,lib)
  const pass = allocate(Float64Array,7,lib)
  lib.hex_studio_still(still.ptr,still.len)
  const [size,centre,radius,turn,pitch,gx,gy,left,right,open,smile,round,wide,drop,pupil] = still.data
  still.free()
  const lens = { width:size, height:size }
  const resting = { turn,pitch,gx,gy,left,right,open,smile,round,wide,drop,pupil,touch:null }
  const film = g.createFramebuffer()
  const depth = g.createRenderbuffer()
  const calm = image(g,11,null,lens.width)
  const live = image(g,7,null,lens.width)
  g.bindFramebuffer(g.FRAMEBUFFER,film)
  g.bindRenderbuffer(g.RENDERBUFFER,depth)
  g.renderbufferStorage(g.RENDERBUFFER,g.DEPTH_COMPONENT16,lens.width,lens.height)
  g.framebufferRenderbuffer(g.FRAMEBUFFER,g.DEPTH_ATTACHMENT,g.RENDERBUFFER,depth)
  g.bindFramebuffer(g.FRAMEBUFFER,null)
  image(g,8)
  image(g,9)
  const grain = slab(Uint8Array,128*128*4,lib)
  try {
    lib.hex_studio_grain(grain.ptr,grain.len)
    image(g,9,grain.data,128)
  } finally {
    grain.free()
  }
  g.texParameteri(texture,g.TEXTURE_MIN_FILTER,g.LINEAR)
  image(g,10)
  g.texParameteri(texture,g.TEXTURE_MIN_FILTER,g.LINEAR)
  for (const { p, u } of [horizon,field]) {
    g.useProgram(p)
    g.uniform1i(u.effigy,7)
    g.uniform1i(u.resting,11)
  }
  g.useProgram(horizon.p)
  g.uniform1i(horizon.u.paper,8)
  g.uniform1i(horizon.u.grain,9)
  g.useProgram(glitch.p)
  g.uniform1i(glitch.u.current,10)

  let frame, width, height, waiting = true
  function likeness(a, light, w, h) {
    g.bindFramebuffer(g.FRAMEBUFFER,film)
    g.viewport(0,0,lens.width,lens.height)
    const { x, y, d } = camera
    Object.assign(camera,{ viewport:lens, x:centre, y:centre, d:radius })
    const actor = { ...a, x:0,y:0,r:1 }
    if (waiting) {
      // Give the crowd its own held expression. The sun smiles first;
      // the slope, then the front row, take up his cue.
      g.framebufferTexture2D(g.FRAMEBUFFER,g.COLOR_ATTACHMENT0,texture,calm,0)
      g.clear(g.COLOR_BUFFER_BIT|g.DEPTH_BUFFER_BIT)
      head({ ...actor, ...resting },light,0)
      g.activeTexture(g.TEXTURE11)
      g.generateMipmap(texture)
      g.framebufferTexture2D(g.FRAMEBUFFER,g.COLOR_ATTACHMENT0,texture,live,0)
      waiting = false
    }
    g.clear(g.COLOR_BUFFER_BIT|g.DEPTH_BUFFER_BIT)
    head(actor,light,0)
    Object.assign(camera,{ viewport:null, x, y, d })
    g.bindFramebuffer(g.FRAMEBUFFER,null)
    g.viewport(0,0,w,h)
    g.activeTexture(g.TEXTURE7)
    g.generateMipmap(texture)
  }

  function project(f, light) {
    const { width:w,height:h } = g.canvas
    if (f.card && f.card!==frame) {
      frame = f.card
      image(g,8,frame)
    }
    if (!f.card && frame) {
      frame = null
      image(g,8,new Uint8Array(4),1)
    }
    const flags = lib.hex_studio_valley(pass.ptr,pass.len,w,h,f.grid,f.day,f.field,!!f.cracked)
    if (!flags) return

    function scene({p,u}) {
      g.useProgram(p)
      g.uniform4f(u.drive,f.flow,f.b,f.beat,f.voice)
      g.uniform4f(u.earth,w,h,+f.narrow,f.joy)
      g.uniform4f(u.bloom,f.sun,f.rock,f.field,f.rush)
      g.uniform4f(u.finger,...f.eye,f.focus,f.touch)
      return u
    }
    likeness(f.face,light,w,h)
    const u = scene(horizon)
    g.uniform4f(u.star,f.x,f.y,f.r,f.day)
    g.uniform4f(u.press,f.cells,f.grid,0,f.end)
    g.drawArrays(g.TRIANGLE_STRIP,0,4)
    if (flags & 2) {
      const u = scene(field)
      const [rows,columns,instances] = pass.data
      g.uniform1f(u.fade,f.end)
      g.uniform1i(u.rows,rows)
      g.uniform1i(u.columns,columns)
      g.drawArraysInstanced(g.TRIANGLES,0,42,instances)
    }
    // All the inhabitants have taken their print. The lens can now
    // carry a second, independent actor without another framebuffer.
    if (flags & 4) likeness(f.shell.pose,light,w,h)
  }

  // The page is the source. Fold only the pixels just drawn; the
  // transport and the live pen stay clear above this pass.
  function tear(f) {
    const {width:w,height:h} = g.canvas, s = f.shell
    const flags = lib.hex_studio_fault(pass.ptr,pass.len,w,h,f.x,f.y,f.fault,f.rush,
      !!s,s?.x,s?.y,s?.r,s?.age,!!f.cracked)
    if (!flags) return
    const a = pass.data
    g.activeTexture(g.TEXTURE10)
    if (width!==w || height!==h) {
      g.texImage2D(texture,0,g.RGBA,w,h,0,g.RGBA,g.UNSIGNED_BYTE,null)
      width = w
      height = h
    }
    g.copyTexSubImage2D(texture,0,0,0,0,0,w,h)
    const {p,u} = glitch
    g.useProgram(p)
    g.uniform4f(u.slip,f.fault,f.flow,f.rush,f.speed)
    g.uniform2f(u.aspect,a[0],1)
    g.uniform2f(u.sun,a[1],a[2])
    g.uniform4f(u.iris,a[3],a[4],a[5],a[6])
    g.disable(g.BLEND)
    g.drawArrays(g.TRIANGLE_STRIP,0,4)
    g.enable(g.BLEND)
    if (flags & 2) scatter(s)
  }
  return { project, tear }
}
