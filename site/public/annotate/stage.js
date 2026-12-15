// The DOM supplies real ink and control extents. One Blood stage owns the
// camera, clock, gaze, springs and display list for both rendering paths.
import { reduced } from './motion.js'
import { visual, studio as w, slab, pageBits, noteId, partId } from './blood.js'
import { mask, pins, sketch } from './graphite.js'
import { threads } from './nerves.js'
import { model, floor, sunglasses, chorusKey } from './model.js'
import { sky } from './ambient.js'
import { scope } from './resonance.js'
import { flinch, rig, globeSpin } from './poses.js'
import { renderer } from './renderer.js'
import { worlds } from './globe.js'
import { refuge, orbitInk, paperRing } from './witness.js'
import { chorus } from './chorus.js'
import { feedback } from './feedback.js'
import { aperture, homepage } from './raster.js'
import { kingdom, stillFrame } from './recast.js'
import { scenery } from './scenery.js'

export function stage(root, portrait, field, { nib, cursor }) {
  const studio = Promise.resolve(visual)
  const state = slab(Float64Array,49), view = slab(Float64Array,80)
  const boxes = slab(Float64Array,52), shot = slab(Float64Array,33)
  const pass = slab(Float64Array,24), list = slab(Uint32Array,32)
  const plate = slab(Float64Array,10), grip = slab(Float64Array,6)
  if (w.hex_studio_open(state.ptr,state.len,view.ptr,view.len)) throw Error('Invalid stage')
  const loops = orbitInk(), replies = feedback(root,request), recast = kingdom(root,cursor)
  const c = portrait.getContext('2d'), sample = rig(), react = flinch(), spin = globeSpin()
  const globe = document.getElementById('earth')
  const button = document.getElementById('dl')
  const send = document.getElementById('send')
  const wave = document.getElementById('wave'), meter = scope(wave)
  const mascot = document.getElementById('mascot')
  const cuff = { x:0, y:0 }
  const eye = { x:state.data[2], y:state.data[3] }
  const bodies = document.getElementById('bodies')
  const shadow = floor(), pencil = sketch()
  const props = sky(field,studio,request)
  let obsolete, flatEarth, network, paintedWorld, figure, courier
  let page = new Set(), level = 0, line = {}, layout, time = null
  let printing, raf, onscreen = true
  const visitor = refuge(root,request), ensemble = chorus(root.querySelector('#art'),request)
  const gl = renderer(bodies,studio,request)
  const words = [...root.querySelectorAll('.title .final .line')]
  const nodes = [portrait, root, wave, ...words, button, root.querySelector('#bar'),
    root.querySelector('#sound'), root.querySelector('.mark'), root.querySelector('[data-edit="copy"]'),
    root.querySelector('.top'), root.querySelector('.title'), root.querySelector('#tools')]

  function measure(node, i) {
    const rect = node.getBoundingClientRect(), a = boxes.data
    a[4*i] = rect.left
    a[4*i+1] = rect.top
    a[4*i+2] = rect.width
    a[4*i+3] = rect.height
  }
  function readLines(lines) {
    const a = view.data
    for (let i=0; i<lines.length; i++) {
      const j = 20+3*i
      lines[i].x = a[j]
      lines[i].y = a[j+1]
      lines[i].width = a[j+2]
    }
  }
  function size(reflow) {
    nodes.forEach(measure)
    if (!w.hex_studio_size(state.ptr,state.len,view.ptr,view.len,boxes.ptr,boxes.len,
      devicePixelRatio,scrollY,reflow===true)) return
    const a = view.data
    const [x,y,h,d,k,width,height,pw,ph] = a
    if (field.width!==width || field.height!==height) {
      field.width = bodies.width = width
      field.height = bodies.height = height
    }
    if (portrait.width!==pw || portrait.height!==ph) {
      portrait.width = pw
      portrait.height = ph
    }
    // Layout objects outlive this call and possible growth of the heap.
    const fields = (i,n) => Array.from(a.subarray(i,i+n))
    const lines = words.map(()=>({}))
    readLines(lines)
    layout = {
      x,y,h,d,k,width,height,lines,
      ties:Array.from({length:a[56]},(_,i)=>fields(26+5*i,5)),
      quiet:Array.from({length:4},(_,i)=>fields(57+4*i,4)),
      dental:fields(73,6),
      camera:{ x:a[9],y:a[10],d:a[11],mat:fields(12,4) },
      room:a[16] ? aperture(root,x,a[17],d) : null,
    }
    visitor.measure()
    request()
  }

  function flat(ctx, a, light, guest = false) {
    const flags = w.hex_studio_flat(state.ptr,state.len,view.ptr,view.len,plate.ptr,plate.len,
      guest,a.x,a.y,a.r,a.stretch,a.turn,a.pitch,a.live,a.opacity,a.solid)
    const p = plate.data
    if (guest) {
      if (!courier) {
        courier = document.createElement('canvas')
        courier.id = 'courier'
        courier.width = courier.height = 256
        courier.setAttribute('aria-hidden','true')
        courier.style.cssText = 'position:absolute;pointer-events:none;translate:-50% -50%;'
        root.append(courier)
      }
      courier.hidden = !(flags & 8)
      if (courier.hidden) return
      Object.assign(courier.style,{width:`${p[4]}px`,height:`${p[4]}px`,left:`${p[5]}px`,top:`${p[6]}px`})
      ctx = courier.getContext('2d')
      ctx.setTransform(1,0,0,1,0,0)
      ctx.clearRect(0,0,256,256)
      ctx.setTransform(p[7],0,0,p[7],p[8],p[9])
    }
    if (!(flags & 1)) return
    const face = flags & 4 ? { ...a,turn:p[2],pitch:p[3] } : a
    const squeeze = p[1]
    ctx.save()
    ctx.translate(a.x,a.y)
    ctx.scale(p[0],p[0])
    if (flags & 2) mask(ctx,a,true)
    ctx.rotate(a.roll)
    ctx.scale(squeeze,a.stretch)
    ctx.globalAlpha = a.opacity
    figure.head(ctx,face,light.space,pins(face,0,0))
    ctx.restore()
  }

  function request() {
    if (!raf && onscreen && !document.hidden) raf = requestAnimationFrame(frame)
  }

  function frame(now) {
    raf = 0
    if (!layout || !onscreen || document.hidden) return
    const tick = w.hex_studio_tick(state.ptr,state.len,now,time,!!reduced.matches,root.dataset.phase==='review')
    if (!tick) return request()
    const pen = tick & 4 ? nib?.() : null
    const r = tick & 2 ? send.getBoundingClientRect() : null
    w.hex_studio_direct(state.ptr,state.len,view.ptr,view.len,shot.ptr,shot.len,scrollY,
      !!pen?.held,pen?.x,pen?.y,!!r,r?.x,r?.y,r?.width,r?.height)
    if (root.hasAttribute('data-metal') !== !!gl?.embossed) {
      root.toggleAttribute('data-metal',!!gl?.embossed)
      size()
    }
    const [dt,x,y,age,elapsed,pressing,studying] = shot.data
    const p = sample(dt,page,x,y,level,age,elapsed,time,line,!!pressing,!!studying)
    const h = p.hero, light = p.light
    const a = shot.data
    a[0] = h.browL
    a[1] = h.browR
    a[2] = h.roll
    a[3] = h.left
    a[4] = h.right
    a[5] = h.y
    a[6] = h.open
    a[7] = h.pitch
    w.hex_studio_pose(state.ptr,state.len,view.ptr,view.len,shot.ptr,shot.len,scrollY,innerWidth,
      !!pen,!!pen?.held,pen?.x??0,pen?.y??0,pen?.force??0,eye.left!=null,eye.left??0,eye.top??0,
      p.sound,p.space,light.beat,p.chrome,!!light.hush,p.friends)
    h.browL = a[0]
    h.browR = a[1]
    h.roll = a[2]
    h.left = a[3]
    h.right = a[4]
    h.y = a[5]
    h.open = a[6]
    h.pitch = a[7]
    const t = state.data[0], lift = a[8], offset = a[10]
    const camera = { ...layout.camera, y:a[9] }
    if (a[14]) light.finger = { x:a[15],y:a[16],pan:a[17],force:a[18],kind:a[19] }
    const nibPoint = a[11] ? { x:a[12],y:a[13],force:pen.force } : null
    const live = !!a[27], playing = !!a[28], listening = !!a[29]
    react(h,dt,nibPoint)
    const input = shot.data
    if (input[20]) {
      const mouse = input[21] ? { x:input[22],y:input[23],held:pen?.held } : null
      spin(p,dt,mouse)
      const wet = shot.data
      if (wet[24]) light.surface = {
        dt, plate:layout.quiet[2], finger:mouse && { x:wet[25],y:wet[26],held:mouse.held },
      }
    }
    loops.pose(p,dt,t,eye)
    visitor.pose(p,dt,layout,lift,playing,listening)
    ensemble.pose(p,live,now,dt,layout.d,offset)
    const world = recast(p,layout,camera,page,time,eye)
    replies.pose(p.hero,layout,lift)
    const ready = !!gl?.ready, guest = !!visitor.visible
    w.hex_studio_ground(state.ptr,state.len,view.ptr,view.len,pass.ptr,pass.len,
      ready,guest,!!world?.survivor,!!world?.cracked,world?.shell?.age,
      world?.grid??0,world?.day??0,world?.end??0,p.space,p.chrome)
    const back = pass.data
    if (back[0] && courier) courier.hidden = true
    if (!back[1] && root.hasAttribute('data-cooling')) root.removeAttribute('data-cooling')
    c.setTransform(1,0,0,1,0,0)
    c.clearRect(0,0,portrait.width,portrait.height)
    c.setTransform(back[2],0,0,back[2],back[3],back[4])
    c.lineJoin = c.lineCap = 'round'
    c.globalAlpha = back[5]
    const drawPencil = back[7], mirror = back[8], carrier = back[9], paintSky = back[10], born = back[11]
    if (back[6]) shadow(c,p.solid,p.jump)
    c.globalAlpha = 1
    if (drawPencil) pencil(c,p.hero,t,p.ink)
    if (shot.data[30]) light.pointer = { x:shot.data[31],y:shot.data[32] }
    let cloth
    if (mirror) {
      obsolete ??= homepage(field,root.querySelector('#dial'),request)
      obsolete.paint(p,carrier,layout.camera,now,layout.room)
    }
    if (paintSky) cloth = props.paint(p,t,camera,gl?.ready,born)
    if (!wave.hidden) meter(line.note,line.ms,dt,cloth?.vowel)

    let fronts = 0
    for (let i=0;i<p.people.length;i++) if (p.people[i].front) fronts |= 1<<i
    const f = light.satellite, kid = p.people[5]
    const n = w.hex_studio_scene(state.ptr,state.len,view.ptr,view.len,pass.ptr,pass.len,list.ptr,list.len,
      ready,!!gl?.embossed,!!printing,!!cloth,!!world,p.people.indexOf(world?.survivor),fronts,guest,
      kid.r,p.solid,p.hero.solid,p.hero.touch?.load,p.sound,p.space,light.beat,
      !!f,f?.altitude,f?.r,f?.turn,f?.pitch,p.bite.press,p.bite.open)
    // Reacquire views across callbacks: a new model can grow the heap.
    for (let i=1;i<=n;i++) {
      const draw = pass.data
      switch (list.data[i]) {
        case 1: gl.begin(camera,cloth?.trace,draw[12]); break
        case 2: gl.cloth(cloth,layout.quiet,[draw[13],draw[14],born,layout.k],!!draw[15] && portrait); break
        case 3: gl.ring(p,false); break
        case 4: gl.ring(p,true); break
        case 5: obsolete.reflection(bodies,camera,p.hero); break
        case 6: gl.threads(p,layout.ties,layout.quiet); break
        case 7: gl.planet(p.earth,light,p.people); break
        case 8: gl.actor(p.people[list.data[++i]],light); break
        case 9: gl.actor(p.hero,light); break
        case 10:
          measure(root,1)
          words.forEach((node,i)=>measure(node,3+i))
          w.hex_studio_baselines(view.ptr,view.len,boxes.ptr,boxes.len,bodies.width)
          readLines(layout.lines)
          break
        case 11: gl.title(layout.lines,light,p.voice,p.chrome); break
        case 12: gl.landscape(world,light); break
        case 13: figure ??= model(studio,request); break
        case 14: obsolete.software(camera,p,(ctx,a)=>flat(ctx,a,light)); break
        case 15:
          network ??= threads(field.getContext('2d'))
          network(p,camera,layout.ties,layout.quiet)
          flatEarth ??= worlds(studio,request)
          flatEarth(c,p)
          break
        case 16: paperRing(c,p); break
        case 17: flat(c,p.people[list.data[++i]],light); break
        case 18: flat(c,p.hero,light); break
        case 19: flat(null,kid,light,true); break
        case 20:
          c.save()
          if (draw[16]) {
            c.beginPath()
            c.rect(-300,-300,600,600)
            c.arc(p.earth.x,p.earth.y,p.earth.r,0,2*Math.PI)
            c.clip('evenodd')
          }
          c.translate(f.x,f.y)
          c.scale(draw[17],draw[17])
          c.rotate(f.roll)
          sunglasses(c,draw[18],draw[19],0,1)
          c.restore()
          break
        case 21:
          paintedWorld ??= scenery(field)
          paintedWorld(world,(ctx,a)=>flat(ctx,a,light))
          break
        case 22: flat(null,world.survivor,light,true); break
        case 23:
          button.style.setProperty('--lift',`${draw[22]}px`)
          button.style.setProperty('--heat',draw[20])
          break
        case 24: gl.bite(layout.dental,p,draw[21]); break
        case 25: chorusKey(field.getContext('2d'),layout.dental,p,draw[21]); break
        case 26:
          if (button.style.getPropertyValue('--lift')) {
            button.style.removeProperty('--heat')
            button.style.removeProperty('--lift')
          }
          break
        case 27: gl.tear(world); break
        case 28: gl.actor(world.survivor,light); break
      }
    }
    const earth = p.earth
    w.hex_studio_finish(state.ptr,state.len,view.ptr,view.len,shot.ptr,shot.len,scrollY,world?.day??0,
      p.hero.x,p.hero.y,p.hero.r,earth.x,earth.y,earth.r,kid.x,kid.y,kid.r)
    const hits = shot.data
    cuff.x = hits[7]
    cuff.y = hits[8]
    locate(mascot,hits[0],hits[1],hits[2])
    if (globe.hidden===!!hits[6]) globe.hidden = !hits[6]
    if (!globe.hidden) locate(globe,hits[3],hits[4],hits[5])
    if (!root.hasAttribute('data-painted')) root.setAttribute('data-painted','')
    if (hits[9]) request()
  }

  function locate(node, x, y, scale) {
    const css = `translate(${x}px,${y}px) scale(${scale})`
    if (node.style.transform !== css) node.style.transform = css
  }
  addEventListener('pointermove', event => {
    if (onscreen && w.hex_studio_pointer(state.ptr,state.len,view.ptr,view.len,
      event.clientX,event.clientY,scrollY,!!reduced.matches)) {
      eye.x = state.data[2]
      eye.y = state.data[3]
      eye.left = event.clientX
      eye.top = event.clientY
    }
  },{ passive:true })
  const resize = new ResizeObserver(size)
  for (const node of [root,portrait,send,wave,...['#page','#bar','[data-edit="copy"]'].map(s=>root.querySelector(s))]) resize.observe(node)
  new IntersectionObserver(([entry]) => {
    onscreen = entry.isIntersecting
    if (onscreen) request()
  }).observe(root)
  reduced.addEventListener('change',request)
  document.addEventListener('visibilitychange',request)
  size()

  function point(e, radius = 0, base = 0) {
    if (!w.hex_studio_strum(state.ptr,state.len,view.ptr,view.len,grip.ptr,grip.len,
      radius,base,e.clientX,e.clientY,e.pointerType==='touch',scrollY,innerWidth)) return
    const a = grip.data
    return { x:a[2],y:a[3],slop:a[4],force:e.pressure,kind:2,pan:a[5] }
  }
  function watch(mark, node) {
    const r = node.getBoundingClientRect()
    w.hex_studio_watch(state.ptr,state.len,view.ptr,view.len,mark,r.left,r.top,r.width,r.height,scrollY)
  }
  return {
    cuff,
    strum(event) {
      const first = point(event)
      if (!first) return
      const [radius,base] = grip.data
      const hand = props.grab(first)
      if (hand) return { move:e=>hand.move(point(e,radius,base)),end:hand.end }
    },
    help:replies.ask, sing:ensemble.sing, conduct:ensemble.conduct,
    dial() { obsolete?.pickup() },
    hangup() { obsolete?.hangup(); ensemble.stop(); replies.stop() },
    print(animation) {
      printing = animation
      if (!animation) return
      function landed() {
        if (printing !== animation) return
        printing = undefined
        size()
      }
      animation.onfinish = animation.oncancel = landed
    },
    flush() {
      if (!state.data[1]) return
      if (raf) cancelAnimationFrame(raf)
      frame(performance.now())
    },
    look(v = 0, tip, note, ms, subject) {
      level = v
      line = { note, ms }
      w.hex_studio_look(state.ptr,state.len,view.ptr,view.len,!!tip,tip?.x,tip?.y,!!subject,
        subject?.x,subject?.y,scrollY,noteId(note?.id),ms,partId(note?.target),!!note)
    },
    play(value) {
      const quiet = !!reduced.matches
      if (w.hex_studio_play(state.ptr,state.len,value!=null,value,quiet,
        quiet ? stillFrame(time)??0 : 0,quiet ? stillFrame(value)??0 : 0)) request()
      time = value
    },
    pause(value) {
      w.hex_studio_pause(state.ptr,state.len,!!value,performance.now())
      request()
    },
    set(next, react, changed, plate, writing) {
      const edits = changed ? pageBits(changed.map(n=>n.id)) : 0
      const cues = w.hex_studio_set(state.ptr,state.len,pageBits(next),edits,!!react,!!gl?.embossed,!!reduced.matches)
      root.toggleAttribute('data-cooling',!!(cues & 4))
      obsolete?.hangup()
      ensemble.set(next,replies.inherit(page,next,changed,writing))
      page = next
      visitor.set(page,changed)
      loops.set(page,plate,state.data[0])
      size(true)
      if (layout && (cues & 1)) watch(1,document.getElementById('pair'))
      if (layout && (cues & 2)) watch(2,button)
    },
  }
}
