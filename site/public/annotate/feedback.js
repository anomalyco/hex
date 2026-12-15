// A private note for the singer, playable by the choir.
import { pageBits, slab, studio } from './blood.js'
import { reduced } from './motion.js'
import { ink } from './ink.js'
import { pins } from './graphite.js'

const glyphs = [
  'M27 12Q22 34 11 88',
  'M79 7Q67 35 56 90',
  'M3 58Q58 38 82 39',
  'M153 17Q105 16 100 39L89 70Q83 86 101 81Q121 77 138 78',
  'M83 57Q105 44 132 45',
  'M176 9Q161 49 152 68Q145 86 164 81Q176 78 194 81',
  'M227 19Q226 20 204 89',
  'M208 25C246-4 289 5 264 33Q250 50 216 53',
]

// Ask SVG to measure and sample each curve. The nib, rests and
// pressure are resolved once, before the first animation frame.
function help(h, title, start) {
  const box = title.getBoundingClientRect()
  const paths = glyphs.map((d,i)=>{
    const p = document.createElementNS('http://www.w3.org/2000/svg','path')
    p.setAttribute('d',d)
    h.data[i] = p.getTotalLength()
    return p
  })
  const size = studio.hex_band_help(h.ptr,h.len,box.left,box.top,box.width,box.height,
    scrollX,scrollY,start,performance.now(),reduced.matches)
  if (!size) return
  const pen = slab(Float64Array,size*8)
  const end = studio.hex_band_nibs(h.ptr,h.len,pen.ptr,pen.len)
  const data = pen.data
  for (let i=0; i<end; i+=8) {
    const q = paths[data[i]].getPointAtLength(data[i+1])
    data[i+1] = q.x; data[i+2] = q.y
  }
  studio.hex_band_impress(h.ptr,h.len,pen.ptr,pen.len)
  return pen
}

// Ink retains the callback to repaint at a different pixel ratio.
// Keep a separate tape per stroke and refresh views after heap growth.
function impressions(stroke) {
  const rows = []
  const tape = slab(Float64Array,stroke.stamps.length*5)
  const data = tape.data
  for (let i=0; i<stroke.stamps.length; i++) {
    data[5*i] = stroke.stamps[i][0]
    data[5*i+1] = stroke.stamps[i][1]
  }
  const warp = {
    tape, visible:0,
    map(i) {
      if (i>=warp.visible) return
      const out = tape.data
      if (rows[i]?.buffer!==out.buffer) rows[i] = out.subarray(5*i+2,5*i+5)
      return rows[i]
    },
  }
  return warp
}

const shape = ['open','round','drop','stretch','left','right','pitch','song']

export function feedback(root, request) {
  const stash = new WeakMap()
  const notes = new Map()
  const h = slab(Float64Array,20), face = slab(Float64Array,14)
  let page, frame, pen
  function stop() {
    cancelAnimationFrame(frame)
    for (const [s,warp] of notes) {
      ink.erase(s)
      warp?.tape.free()
    }
    notes.clear()
    pen?.free()
    pen = undefined
  }
  function inherit(prev,next,changes,writing) {
    stop()
    page = next
    const action = studio.hex_band_letter(pageBits(next),!!changes,!!writing?.length)
    if (action&3) {
      const paper = action&2 ? writing : stash.get(prev)
      if (paper) stash.set(next,paper)
    }
    const letter = stash.get(next)
    root.toggleAttribute('data-kept',!!letter)
    if (action&4) return letter
  }
  function ask() {
    if (!page || notes.size) return
    const start = performance.now()
    pen = help(h,root.querySelector('.title'),start)
    if (!pen) return
    let stroke
    function draw(now) {
      if (document.hidden) return stop()
      const action = studio.hex_band_write(h.ptr,h.len,pen.ptr,pen.len,now)
      const from = h.data[16], end = h.data[17]
      for (let i=from; i<end; i++) {
        const p = pen.data, j = i*8
        const x = p[j+1]-scrollX, y = p[j+2]-scrollY, phase = p[j+7]
        if (!phase) {
          stroke = ink.strokeBegin(x,y,p[j+5],'pen',p[j+6],true)
          notes.set(stroke,null)
        } else {
          ink.strokeAdd(stroke,x,y,p[j+5],'pen',p[j+6])
          if (phase===2) ink.strokeEnd(stroke,false)
        }
      }
      if (action&1) {
        stash.set(page,Array.from(notes.keys(),s=>s.stamps))
        root.setAttribute('data-kept','')
      }
      if (action&2) return stop()
      if (action&4) request()
      frame = requestAnimationFrame(draw)
    }
    draw(start)
  }

  function pose(a, layout, lift) {
    if (!notes.size) return
    const data = face.data
    for (let i=0; i<shape.length; i++) data[i] = a[shape[i]]
    data.set(a.rim,8)
    const action = studio.hex_band_gulp(h.ptr,h.len,face.ptr,face.len,reduced.matches)
    if (!action) return
    if (action<0) {
      for (const s of notes.keys()) ink.fade(s)
      return
    }
    for (let i=0; i<shape.length; i++) a[shape[i]] = data[i]
    for (let i=0; i<3; i++) a.rim[i] = data[8+i]
    const lip = data[11]
    const [x,y] = pins(a,0,0)(a.slant,lip,0)
    studio.hex_band_mouth(face.ptr,face.len,x,y,a.roll,a.r,a.x,a.y,layout.x,layout.y,layout.d,lift)
    let i = 0
    for (const [s,stored] of notes) {
      if (s.live || s.fade) continue
      const warp = stored ?? impressions(s)
      if (!stored) notes.set(s,warp)
      warp.visible = studio.hex_band_swallow(h.ptr,h.len,face.ptr,face.len,warp.tape.ptr,warp.tape.len,i++)
      if (warp.visible<0) ink.erase(s)
      else ink.move(s,warp.map)
    }
    ink.paint()
  }
  return { ask, stop, pose, inherit }
}
