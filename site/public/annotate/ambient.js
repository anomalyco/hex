// The back plane is a print from Blood. A very small number of stars
// above it need to move. The speaker's waveform lives in this plane too.
import { slab, studio as lib } from './blood.js'
import { harp } from './harp.js'
import { sound } from './audio.js'

const rows = 49, columns = 193
function light() {
  const c = document.createElement('canvas')
  c.width = c.height = 96
  const g = c.getContext('2d')
  const halo = g.createRadialGradient(48,48,0,48,48,48)
  halo.addColorStop(0,'#fff')
  halo.addColorStop(.035,'#fffcf0')
  halo.addColorStop(.09,'#ebedffd6')
  halo.addColorStop(.21,'#babdff5e')
  halo.addColorStop(.44,'#9cbaff1c')
  halo.addColorStop(1,'#75aaff00')
  g.fillStyle = halo
  g.fillRect(0,0,96,96)
  g.translate(48,48)
  for (let i = 0; i < 2; i++) {
    g.scale(i ? 1 : .89,1)
    const flare = g.createLinearGradient(-47,0,47,0)
    flare.addColorStop(0,'#c8defe00')
    flare.addColorStop(.5,'#fcfefffb')
    flare.addColorStop(1,'#c8defe00')
    g.fillStyle = flare
    g.beginPath()
    g.moveTo(-46,0); g.lineTo(0,-1.7); g.lineTo(46,0); g.lineTo(0,1.7)
    g.fill()
    g.rotate(Math.PI/2)
  }
  return c
}

const inks = [
  ['#e03c53','#ff3427','#ed2c3d'],
  ['#ff4a21','#ff6552','#ff6b36'],
  ['#ff942e','#ffd675','#ff9245'],
  ['#ffdec3','#fff9ed','#ffdec5'],
  ['#be735d','#f2a992','#e47946'],
  ['#7b50c4','#bea3fc','#686efb'],
]

function filament(c,glow,strings,frame,stars,geometry) {
  const path = slab(Float32Array,rows*columns)
  const grid = slab(Float32Array,4*rows*columns)
  const trace = slab(Uint8Array,4*columns)
  const dust = slab(Float64Array,5*216)
  const history = slab(Float64Array,100+columns)
  history.data.fill(0)
  const field = { ptr:strings.field.byteOffset, len:strings.field.length }, heat = { ptr:strings.heat.byteOffset, len:strings.heat.length }
  const cloth = {
    get trace() { return trace.data },
    get grid() { return grid.data },
    columns, rows, amount:0, t:0, vowel:undefined,
  }

  return (p,t,cx,cy,hardware,ready) => {
    const { finger, beat } = p.light
    if (ready) lib.hex_ribbon(path.ptr,path.len,columns,t,frame.data[8],p.x)
    strings.step(t)
    lib.hex_set_fold(path.ptr,path.len,grid.ptr,grid.len,history.ptr,history.len,
      geometry.ptr,geometry.len,field.ptr,field.len,heat.ptr,heat.len,frame.ptr,frame.len,t,p.air,ready)
    // Strike can pin the projected fibre. Both the GL vertices and the
    // 1D caustic probe must see the deflection, even on the first frame.
    strings.strike(path.data,finger,p.hero,t,beat)
    lib.hex_set_reflect(grid.ptr,grid.len,trace.ptr,trace.len,dust.ptr,dust.len,
      path.ptr,path.len,history.ptr,history.len,heat.ptr,heat.len,stars.ptr,stars.len,frame.ptr,frame.len,t)
    cloth.vowel = strings.hum(p.hero,t,beat)
    const f = frame.data, x = geometry.data, y = path.data
    cloth.amount = f[0]
    cloth.t = t

    c.save()
    c.translate(cx,cy)
    c.scale(f[2],f[2])
    const soft = c.createRadialGradient(0,0,.214,0,0,.752)
    soft.addColorStop(0,'#ff562e9d')
    soft.addColorStop(.5,'#ff431936')
    soft.addColorStop(1,'#ff431900')
    c.globalCompositeOperation = 'lighter'
    c.globalAlpha = f[3]
    c.fillStyle = soft
    c.fillRect(-.76,-.76,1.52,1.52)
    const strands = inks.map(colors => {
      const color = c.createLinearGradient(-1,0,1,0)
      color.addColorStop(0,colors[0]+'00')
      color.addColorStop(.166,colors[0])
      color.addColorStop(.535,colors[1])
      color.addColorStop(.873,colors[2])
      color.addColorStop(1,colors[2]+'00')
      return color
    })
    for (let i=10;i<f[9];i+=5) {
      const start = f[i]
      c.beginPath()
      for (let j=0;j<columns;j++) c.lineTo(x[j],y[start+j])
      c.strokeStyle = strands[f[i+1]]
      if (!hardware) {
        c.globalAlpha = f[i+3]
        c.lineWidth = f[i+4]
        c.stroke()
      }
      if (f[i+2]) {
        c.globalAlpha = f[4]
        c.lineWidth = .0124
        c.stroke()
        c.globalAlpha = f[5]
        c.lineWidth = .04
        c.stroke()
        c.globalAlpha = f[6]
        c.lineWidth = .092
        c.stroke()
      }
    }
    strings.light(c,glow,t,f[1],y)
    const motes = dust.data
    c.fillStyle = '#ffd9ae'
    for (let i=0;i<motes.length;i+=5) {
      c.globalAlpha = motes[i+3]
      if (motes[i+4]) c.drawImage(glow,motes[i],motes[i+1],motes[i+2],motes[i+2])
      else c.fillRect(motes[i],motes[i+1],motes[i+2],motes[i+2])
    }
    c.restore()
    return cloth
  }
}

export function sky(canvas, studio, refresh) {
  const c = canvas.getContext('2d'), glow = light()
  const stars = slab(Float64Array,378*4), sky = slab(Float64Array,5+378*5)
  const frame = slab(Float64Array,10+5*rows), geometry = slab(Float64Array,columns+4*rows)
  lib.hex_set_dust(stars.ptr,stars.len,geometry.ptr,geometry.len)
  let ready = false, visible = false, plate
  studio.then(result => {
    if (!result) return
    ready = true
    const w = new Worker(new URL('./lacquer.js', import.meta.url), { type: 'module' })
    w.onmessage = ({ data: { pixels, size, height } }) => {
      plate = document.createElement('canvas')
      plate.width = size
      plate.height = height
      plate.getContext('2d').putImageData(new ImageData(pixels, size, height), 0, 0)
      refresh()
    }
    w.postMessage({ module: result.module, size: 1728, height: 1152 })
  }).catch(() => {})

  const strings = harp(rows,columns,sound)
  const project = filament(c,glow,strings,frame,stars,geometry)
  function cosmos() {
    const s = sky.data
    if (plate) {
      c.globalAlpha = s[0]
      c.drawImage(plate,s[1],s[2],s[3],s[4])
    }
    c.globalCompositeOperation = 'lighter'
    for (let i=5;i<s.length;i+=5) {
      c.globalAlpha = s[i+3]
      if (s[i+4]===2) c.drawImage(glow,s[i],s[i+1],s[i+2],s[i+2])
      else {
        c.fillStyle = s[i+4] ? '#fabf96':'#e7efff'
        c.fillRect(s[i],s[i+1],s[i+2],s[i+2])
      }
    }
    c.globalCompositeOperation = 'source-over'
  }
  function paint(p,t,{x,y,d},hardware,born) {
    const { width, height } = canvas
    const flags = lib.hex_set_air(frame.ptr,frame.len,sky.ptr,sky.len,stars.ptr,stars.len,
      geometry.ptr,geometry.len,t,x,y,d,width,height,plate?.width,plate?.height,
      p.space,p.sound,p.mine,p.x,p.y,p.voice,p.light.pulse,hardware,born)
    if (flags&1) strings.clear()
    if (visible || flags&2) c.clearRect(0,0,width,height)
    visible = !!(flags&2)
    if (!visible) return
    if (flags&4) cosmos()
    c.globalAlpha = 1
    if (flags&8) return project(p,t,x,y,hardware,ready)
  }
  return { paint, grab:strings.grab }
}
