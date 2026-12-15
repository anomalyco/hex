import { slab, studio } from './blood.js'

export function harp(rows, columns, sound) {
  const field = slab(Float32Array,rows*columns)
  const heat = slab(Float32Array,columns)
  const ribbon = slab(Float32Array,field.len)
  // One queue per harp; leave room for a pair of lights per wake.
  let capacity = 16
  let strings = slab(Float64Array,25+8*capacity)
  let dots = slab(Float64Array,4+8*capacity)
  strings.data.fill(0)
  field.data.fill(0)
  heat.data.fill(0)
  function clear() { studio.hex_band_clear(strings.ptr,strings.len) }
  clear()

  function play(note) {
    if (strings.data[4]===capacity) {
      capacity *= 2
      const bigger = slab(Float64Array,25+8*capacity)
      bigger.data.set(strings.data)
      strings.free()
      strings = bigger
      dots.free()
      dots = slab(Float64Array,4+8*capacity)
    }
    if (note>0) {
      const cue = strings.data
      sound.pluck(cue[0],note-1,cue[1],cue[2],0,!!cue[3])
    }
  }
  function grab(p) {
    const id = studio.hex_band_grab(strings.ptr,strings.len,ribbon.ptr,ribbon.len,columns,
      p.x,p.y,p.slop,p.pan,p.force ?? 0,p.kind ?? 0)
    if (!id) return
    sound.unlock()
    return {
      move(q) {
        play(studio.hex_band_pull(strings.ptr,strings.len,id,q.x,q.y,q.pan,q.force ?? 0,q.kind ?? 0))
      },
      end(cancel) {
        play(studio.hex_band_let_go(strings.ptr,strings.len,id,cancel))
      },
    }
  }
  function step(t) {
    studio.hex_band_step(strings.ptr,strings.len,field.ptr,field.len,heat.ptr,heat.len,t)
  }
  function strike(path, finger, pilot, t, beat) {
    if (path.length!==ribbon.len) return
    ribbon.data.set(path)
    const note = studio.hex_band_strike(strings.ptr,strings.len,ribbon.ptr,ribbon.len,
      field.ptr,field.len,columns,t,beat,pilot.x,pilot.y,pilot.r,
      finger?.x,finger?.y,finger?.pan,finger?.force ?? 0,finger?.kind ?? -1)
    if (note<0) path.set(ribbon.data)
    else play(note)
  }
  function hum(pilot,t,beat) {
    const a = dots.data
    a[0] = pilot.open; a[1] = pilot.round; a[2] = pilot.smile
    a[3] = pilot.browR; a[4] = pilot.pitch
    const ms = studio.hex_band_hum(strings.ptr,strings.len,dots.ptr,dots.len,rows,t,beat)
    if (!ms) return
    pilot.open = a[0]; pilot.round = a[1]; pilot.smile = a[2]
    pilot.browR = a[3]; pilot.pitch = a[4]
    return ms
  }
  function light(c,glow,t,amount,path) {
    if (path.length!==ribbon.len) return
    ribbon.data.set(path)
    const end = studio.hex_band_light(strings.ptr,strings.len,ribbon.ptr,ribbon.len,
      dots.ptr,dots.len,columns,t,amount)
    const d = dots.data
    for (let i=0; i<end; i+=4) {
      c.globalAlpha = d[i+3]
      c.drawImage(glow,d[i],d[i+1],d[i+2],d[i+2])
    }
  }
  return {
    get field() { return field.data },
    get heat() { return heat.data },
    step, strike, light, grab, hum, clear,
  }
}
