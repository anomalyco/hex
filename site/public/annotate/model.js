// Canvas2D fallback when WebGL 2 is unavailable. Blood lays out each
// actor and each shadow; Canvas owns the lacquer texture and the paints.
import { slab, studio as w } from './blood.js'
import { expression } from './graphite.js'

const paper = '#edece6'
const dark = '#101013'
const tau = Math.PI * 2
let accessory, plan, targets, detail

function oval(c, x, y, w, h, fill, angle = 0) {
  c.beginPath()
  c.ellipse(x, y, w, h, angle, 0, tau)
  c.fillStyle = fill
  c.fill()
}
function line(c, path, color, width) {
  c.strokeStyle = color
  c.lineWidth = width
  c.stroke(path)
}
function wash(c, y, height, stops) {
  const g = c.createLinearGradient(0, y, 0, y + height)
  for (const [i, v] of stops) g.addColorStop(i, v)
  return g
}
function plate(size) {
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = size
  const c = canvas.getContext('2d')
  c.translate(size / 2, size / 2)
  c.scale(size / 272, size / 272)
  c.lineJoin = c.lineCap = 'round'
  return c
}
function shade(c, radius, stops, x=0, y=0) {
  const g = c.createRadialGradient(x,y,0,0,0,radius)
  for (const [i,v] of stops) g.addColorStop(i,v)
  return g
}

function pencilShadow() {
  const c = plate(886), work = slab(Float64Array, 9269)
  try {
    const n = w.hex_graphite_shadow(work.ptr, work.len)
    const d = work.data
    let i = 1
    for (let j = 0; j < d[0]; j++) {
      const p = new Path2D()
      p.moveTo(d[i++], d[i++])
      p.quadraticCurveTo(d[i++], d[i++], d[i++], d[i++])
      line(c, p, `rgba(245,241,232,${d[i++]})`, d[i++])
    }
    while (i < n) {
      c.fillStyle = `rgba(224,217,203,${d[i++]})`
      c.fillRect(d[i++], d[i++], d[i++], d[i++])
    }
    return c.canvas
  } finally {
    work.free()
  }
}

function highlight(c, angle, space) {
  c.save()
  c.rotate(angle)
  const gleam = new Path2D('M-62 -46 C-55 -65 -41 -79 -24 -85 M-66 -34l1.2 -4')
  c.shadowColor = '#edefff'
  c.shadowBlur = 4
  line(c, gleam, '#fbfbfff5', 4.3)
  c.shadowBlur = 0
  line(c, new Path2D('M-55 -60 Q-43 -77 -25 -82'), '#ffffff69', 1.34)
  line(c, new Path2D('M60 51 Q65 44 68 34'), '#ffd8bc70', 1.1)
  c.restore()
  if (space) {
    c.save()
    c.globalAlpha *= space
    line(c, new Path2D('M-37 -88 Q16 -117 55 -72'), '#ffbf7ac4', 1.5)
    c.restore()
  }
}

// The satellite and the worn pair share the same bevel and tint.
export function sunglasses(c, x, y, turn, amount) {
  accessory ??= slab(Float64Array, 59)
  w.hex_graphite_glasses(accessory.ptr, accessory.len, x, y, turn, amount)
  frames(c, accessory.data, 0)
}

const lenses = [[-30,1.17,1,-58],[30,-1.17,-1,58]]
let lens
function frames(c, d, i) {
  lens ??= new Path2D('M-1 -14 C-15 -14 -24 -14 -24 -9 C-23 8 -17 19 -3 19 C12 19 20 8 22 -5 Q24 -14 -1 -14Z')
  c.save()
  c.globalAlpha *= d[i++]
  c.translate(d[i++], d[i++])
  c.rotate(d[i++])
  const reflection = d[i++]
  const metal = wash(c, -19, 41, [[0, '#f7f7ed'], [.15, '#777b81'], [.25, '#23252b'], [.55, '#4f5055'], [.91, '#18191d'], [1, '#797879']])
  line(c, new Path2D('M-72 -14L-49 -4Q-22 -7 0 -4Q22 -7 49 -4L72 -14'), '#13131a', 8.3)
  line(c, new Path2D('M-72 -16L-49 -5Q-12 -9 0 -6Q12 -9 49 -5L72 -16'), metal, 4.1)
  for (const [centre, scale, flip, stud] of lenses) {
    c.save()
    c.translate(centre, 0)
    c.scale(scale, 1.12)
    c.fillStyle = wash(c, -16, 37, [[0, '#303137'], [.5, '#12121a'], [1, '#08090f']])
    c.shadowColor = '#0009'
    c.shadowBlur = 9
    c.shadowOffsetY = 6
    c.fill(lens)
    c.shadowBlur = c.shadowOffsetY = 0
    line(c, lens, '#08080a', 6.5)
    line(c, lens, metal, 4.75)
    line(c, lens, '#070708', 2.8)
    c.clip(lens)
    c.scale(flip, 1)
    c.translate(reflection, 0)
    c.fillStyle = wash(c, -13, 33, [[0, '#ffffff59'], [.92, '#fff0']])
    c.fill(new Path2D('M-31 13L-10 -17H4L-18 13ZM-10 13L11 -17H17L-4 13Z'))
    c.restore()
    oval(c, stud, -11, 1.35, 1, '#ebece5')
  }
  c.restore()
}

const sockets = ['#292831','#511214']
const bases = ['#0a080b','#450c0d']
const whites = [
  [[0,'#fffef6'],[.57,'#fff7e8'],[.88,'#ada098'],[1,'#5a3934']],
  [[0,'#fffef6'],[.57,'#ffd7b2'],[.88,'#b84b32'],[1,'#5a3934']],
]

// Read the next eye in paint order: socket, lid cutout, iris,
// reflections, shadow and the optional eyebrow.
function eye(c, x, y, d, i, art) {
  c.save()
  c.translate(x, y)
  c.scale(d[i++], d[i++])
  const socket = shade(c,23,[[0,'#010103'],[.71,'#060205'],[.83,sockets[d[i++]]],[1,'#10081500']],0,-2)
  oval(c,0,0,23,23,socket)
  oval(c,0,0,15.6,16,bases[d[i++]])
  c.save()
  c.clip()
  c.beginPath()
  c.moveTo(-17, d[i++])
  c.quadraticCurveTo(0, d[i++], 17, d[i++])
  c.lineTo(17, d[i++])
  c.quadraticCurveTo(0, d[i++], -17, d[i++])
  c.clip()
  c.fillStyle = shade(c,18,whites[d[i++]],1,5)
  c.fillRect(-17,-17,34,34)
  const dx = d[i++], dy = d[i++]
  if (d[i++]) {
    oval(c,dx,dy,10.3,8.81,shade(c,15,[[0,'#c06b30'],[.7,'#6a1d0b'],[1,'#230609']]))
    for (let j = 0; j < 72; j += 4) {
      c.beginPath()
      c.moveTo(art[j], art[j+1])
      c.lineTo(art[j+2], art[j+3])
      c.strokeStyle = '#d3402e99'
      c.lineWidth = .57
      c.stroke()
    }
  }
  oval(c,dx,dy,d[i++],d[i++],shade(c,10,[[0,'#050507'],[.67,'#181419'],[1,'#574543']],dx,dy))
  oval(c,d[i++],d[i++],2.04,1.45,'#fff',-.52)
  oval(c,d[i++],d[i++],.84,.76,paper)
  c.fillStyle = wash(c,d[i++],8,[[0,'#100710b1'],[1,'#11091300']])
  c.fillRect(-18,d[i++],36,10)
  c.restore()
  c.restore()
  const brow = d[i++]
  if (!brow) return i
  c.save()
  c.translate(x, y+d[i++])
  c.rotate(d[i++])
  const arc = new Path2D()
  arc.moveTo(-15,1)
  arc.quadraticCurveTo(-.6,d[i++],14,1)
  c.globalAlpha *= brow
  c.translate(0,4)
  line(c,arc,'#0008',10.8)
  c.translate(0,-4)
  line(c,arc,wash(c,-4,12,[[0,'#fffef9'],[.44,'#e7dbcb'],[1,'#71605b']]),8)
  line(c,arc,'#fffdf780',2)
  c.restore()
  return i
}

function smile(c, pins, pin, d, i) {
  c.save()
  c.translate(pins[pin], pins[pin+1])
  c.rotate(d[i++])
  const p = new Path2D(), count = d[i++]
  for (let j = 0; j < count; j++) p.lineTo(d[i++], d[i++])
  p.closePath()
  c.translate(0,1.81)
  line(c,p,'#ffffff29',4.7)
  c.translate(0,-1.81)
  line(c,p,'#070407',3.84)
  c.clip(p)
  c.fillStyle = '#0b0105'
  c.fillRect(-80,-40,160,120)
  if (d[i++]) {
    oval(c,0,d[i++],18,d[i++],wash(c,d[i++],20,[[0,'#ee8477'],[.24,'#a42428'],[1,'#240108']]))
    const enamel = new Path2D()
    enamel.moveTo(d[i++],-38)
    const n = d[i++]
    for (let j = 0; j < n; j++) enamel.lineTo(d[i++], d[i++])
    enamel.lineTo(d[i++],-38)
    c.fillStyle = wash(c,-8,14,[[0,'#7e5140'],[.63,'#fff7de'],[1,'#b79881']])
    c.fill(enamel)
  }
  c.restore()
  const song = d[i++]
  if (song) {
    c.save()
    c.translate(pins[pin+3], pins[pin+4])
    c.globalCompositeOperation = 'lighter'
    c.globalAlpha *= song
    const color = `rgb(${d[i++]} ${d[i++]} ${d[i++]})`
    oval(c,0,0,32,32,shade(c,32,[[0,'#fff'],[.23,color],[1,'#000']]))
    c.restore()
  }
  return i
}

function props(c, d, i, art) {
  const role = d[i++]
  if (role === 1) {
    c.translate(d[i++], d[i++])
    c.rotate(d[i++])
    for (const x of [-61,5]) {
      const path = new Path2D()
      path.roundRect(x,-23,56,46,11)
      line(c,path,'#361706',6.7)
      line(c,path,wash(c,-24,46,[[0,'#fff6cb'],[.51,'#a36221'],[1,'#f2d085']]),4)
    }
    line(c,new Path2D('M-6 -2 Q0 -8 6 -2'),'#eebe6f',3.7)
  } else if (role === 2) {
    c.rotate(.133)
    oval(c,4,-98,14,16,'#c2700e')
    const cap = new Path2D('M-79 -39 Q-69 -111 3 -106 Q66 -107 80 -39Z')
    c.fillStyle = wash(c,-105,64,[[0,'#ffbf39'],[.61,'#c37412'],[1,'#61330c']])
    c.fill(cap)
    for (let j = 72; j < art.length; j += 3) {
      const p = new Path2D()
      p.moveTo(art[j],-39)
      p.quadraticCurveTo(art[j+1],-87,art[j+2],-101)
      line(c,p,'#63330088',2.1)
    }
    line(c,new Path2D('M-72 -41 Q0 -55 74 -41'),'#df8619',14)
  } else if (role === 3) {
    if (d[i++]) {
      const band = new Path2D('M-94 -4C-94 -146 94 -146 94 -4')
      line(c,band,'#053837',10)
      line(c,band,'#68eee2',4)
    }
    const ears = d[i++]
    for (let j = 0; j < ears; j++) {
      const x = d[i++], y = d[i++], radius = d[i++], top = d[i++], angle = d[i++]
      oval(c,x,y,radius,27,wash(c,top,51,[[0,'#63f5df'],[.51,'#237b78'],[1,'#071621']]),angle)
      oval(c,d[i++],d[i++],7,21,'#0c232b',angle)
    }
  }
  if (d[i++]) frames(c, d, i)
}

function fallback(c) {
  const body = c.createRadialGradient(-1, 2, 63, 0, 0, 100)
  body.addColorStop(0, dark)
  body.addColorStop(.91, '#25252a')
  body.addColorStop(.986, '#76767e')
  body.addColorStop(1, '#26272f')
  c.save()
  c.scale(.803, 1)
  oval(c, 0, 0, 100, 100, body)
  c.restore()
}

export function floor() {
  const chalk = pencilShadow()
  accessory ??= slab(Float64Array, 59)
  return function shadow(c, solid, lift) {
    w.hex_graphite_floor(accessory.ptr, accessory.len, solid, lift, c.globalAlpha)
    const d = accessory.data
    c.save()
    c.translate(0, 119)
    c.scale(d[0], d[1])
    if (d[2] >= 0) {
      c.globalAlpha = d[2]
      c.drawImage(chalk, -136, -136, 272, 272)
    }
    if (d[3] >= 0) {
      c.globalAlpha = d[3]
      c.scale(1, .13)
      const g = c.createRadialGradient(0, 0, 4, 0, 0, 86)
      g.addColorStop(0, '#000')
      g.addColorStop(1, '#0000')
      c.fillStyle = g
      c.fillRect(-87, -87, 174, 174)
    }
    c.restore()
  }
}

export function model(studio, redraw) {
  let texture
  studio.then(result => {
    if (!result) return
    const worker = new Worker(new URL('./lacquer.js', import.meta.url), { type: 'module' })
    worker.onmessage = ({ data: { pixels, size } }) => {
      texture = document.createElement('canvas')
      texture.width = texture.height = size
      texture.getContext('2d').putImageData(new ImageData(pixels, size), 0, 0)
      redraw()
    }
    worker.postMessage({ module: result.module, size: 960 })
  }).catch(() => { /* Use the local gradient while the surface is unavailable. */ })

  plan ??= slab(Float64Array, 384)
  targets ??= slab(Float64Array, 15)
  if (!detail) {
    detail = slab(Float64Array, 117)
    w.hex_graphite_details(detail.ptr, detail.len)
  }

  function head(c, a, space, project) {
    const pose = expression(a)
    const n = w.hex_graphite_head(plan.ptr, plan.len, targets.ptr, targets.len, pose.ptr, pose.len, space)
    if (project.batch) project.batch(targets, n)
    else for (let j = 0; j < 3*n; j += 3) {
      const p = targets.data
      const [x,y] = project(p[j], p[j+1], p[j+2])
      targets.data[j] = x
      targets.data[j+1] = y
    }
    const d = plan.data, pins = targets.data, art = detail.data
    let i = 0
    c.save()
    c.lineCap = c.lineJoin = 'round'
    if (d[i++]) oval(c,4,-91,28,29,wash(c,-120,54,[[0,'#b13b5f'],[1,'#2d0916']]))
    c.save()
    c.scale(d[i++], 1)
    c.globalAlpha *= d[i++]
    if (texture) c.drawImage(texture, -100, -100, 200, 200)
    else fallback(c)
    highlight(c, d[i++], d[i++])
    c.restore()
    const wet = d[i++]
    if (wet) {
      c.save()
      c.globalAlpha *= wet
      c.scale(.89,1)
      oval(c,0,0,121,121,shade(c,121,[[0,'#ce4223'],[.36,'#921918'],[.62,'#4a0305e6'],[.78,'#760c093b'],[1,'#50000000']],-39,-47))
      line(c,new Path2D('M-67 -39Q-51 -69 -26 -77'),'#ffe1ac9c',3.18)
      oval(c,24,-63,6,10,'#ffffd34f',-.31)
      c.restore()
    }
    const eyes = d[i++]
    let pin = 0
    for (let j = 0; j < eyes; j++, pin += 3) i = eye(c, pins[pin], pins[pin+1], d, i, art)
    i = smile(c, pins, pin, d, i)
    props(c, d, i, art)
    c.restore()
  }
  return { head }
}

export function chorusKey(c, [x,y,r,h,room], {bite}, raise) {
  accessory ??= slab(Float64Array, 59)
  const n = w.hex_graphite_key(accessory.ptr, accessory.len, x, y, r, h, room, bite.press, bite.open, raise)
  const d = accessory.data
  c.save()
  c.translate(d[0], d[1])
  oval(c,0,d[2],d[3],d[4],wash(c,0,d[5],[[0,'#1a0201'],[.81,'#580615'],[1,'#ff6049']]))
  c.clip()
  oval(c,0,d[5],d[6],d[7],'#e54e60')
  c.fillStyle = wash(c,0,d[5],[[0,'#bda89c'],[.29,'#fff4d6'],[.74,'#fff0cf'],[1,'#b78b78']])
  for (let i = 11; i < n; i += 2) {
    c.beginPath()
    c.roundRect(d[i], d[i+1], d[8], d[9], d[10])
    c.fill()
  }
  c.restore()
}
