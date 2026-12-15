// Blood lays out each sheet, including both edges of every mark. Canvas
// owns the paper, the printed images, the gradients and the live paths.
import { slab, studio } from './blood.js'

// Shared with the Canvas model. Order matches graphite.face.
const fields = ('x y r width taper stretch roll spacing turn pitch gx gy pupil eyes ' +
  'left right squint browL browR angleL angleR archL archR open wide round smile smirk ' +
  'flush solid opacity pencil brows live role watch shades song slant').split(' ')
let actor, point, sheet, flakes

export function expression(a) {
  actor ??= slab(Float64Array, 48)
  const d = actor.data
  for (let i = 0; i < fields.length; i++) d[i] = a[fields[i]] ?? 0
  d[39] = a.touch?.load || 0
  d[40] = +!!a.released
  for (let i = 0; i < 4; i++) d[41+i] = a.dip?.[i] ?? 0
  for (let i = 0; i < 3; i++) d[45+i] = a.rim?.[i] ?? 0
  return actor
}

// Feedback needs a single pin. The fallback sends the eyes, mouth
// and song through the same lens in one batch.
export function pins(a, x0, y0) {
  const { stretch, pitch, turn } = a
  function project(x, y, stand) {
    point ??= slab(Float64Array, 3)
    const d = point.data
    d[0] = x
    d[1] = y
    d[2] = stand
    project.batch(point, 1)
    return [d[0], d[1]]
  }
  project.batch = (points, count) => studio.hex_graphite_pins(
    points.ptr, count*3, stretch, pitch, turn, a.width, a.taper, x0, y0)
  return project
}

const pigments = new Map()
function color(id, paper) {
  if (!id) return paper
  let css = pigments.get(id)
  if (!css) {
    const rgba = id.toString(16).padStart(8, '0')
    css = '#' + (rgba.endsWith('ff') ? rgba.slice(0, 6) : rgba)
    pigments.set(id, css)
  }
  return css
}

function lines(path, d, i, end) {
  for (; i < end; i += 2) path.lineTo(d[i], d[i+1])
}

function shadow(c) {
  for (const [w, ink] of [[27,'#f9803b0d'],[13,'#13080545'],[7,'#0d05028f']]) {
    c.strokeStyle = ink
    c.lineWidth = w
    c.stroke()
  }
}

// See the sheet tags in graphite_brush.blood. Path lengths count
// vertices. All coordinates and alpha values are ready to paint.
function paint(c, d, i, end, ink, images) {
  while (i < end) {
    const op = d[i++]
    switch (op) {
      case 0: {
        const fill = color(d[i++], ink), count = d[i++]
        const p = new Path2D()
        lines(p, d, i, i+2*count)
        i += 2*count
        c.fillStyle = fill
        c.fill(p)
        break
      }
      case 1: c.save(); break
      case 2: c.restore(); break
      case 3: c.translate(d[i++], d[i++]); break
      case 4: c.scale(d[i++], d[i++]); break
      case 5: c.rotate(d[i++]); break
      case 6: c.globalAlpha = d[i++]; break
      case 7:
        c.fillStyle = color(d[i++], ink)
        c.fillRect(d[i++], d[i++], d[i++], d[i++])
        break
      case 8: {
        const fill = color(d[i++], ink)
        c.beginPath()
        c.ellipse(d[i++], d[i++], d[i++], d[i++], d[i++], 0, 2*Math.PI)
        c.fillStyle = fill
        c.fill()
        break
      }
      case 9: // Lid or lip clip
      case 10: // Wax mask
      case 11: { // Undercut
        const count = d[i++], stop = i+2*count
        if (op === 11) c.globalCompositeOperation = 'source-atop'
        c.beginPath()
        if (op === 10) c.moveTo(d[i++], d[i++])
        lines(c, d, i, stop)
        i = stop
        if (op === 11) shadow(c)
        else c.clip()
        break
      }
      case 12: c.lineCap = 'round'; break
      case 13:
        c.strokeStyle = color(d[i++])
        c.globalAlpha = d[i++]
        c.lineWidth = d[i++]
        c.beginPath()
        c.moveTo(d[i++], d[i++])
        c.quadraticCurveTo(d[i++], d[i++], d[i++], d[i++])
        c.stroke()
        break
      case 14: c.drawImage(images.pencil, -14, -4, 28, 208); break
      case 15: {
        const dark = c.createLinearGradient(0,-2,0,5)
        dark.addColorStop(0,'#0000')
        dark.addColorStop(.51,'#000c')
        dark.addColorStop(1,'#0000')
        c.globalAlpha = d[i++]
        c.fillStyle = dark
        c.fillRect(2,-2,138,7)
        break
      }
      case 16: c.drawImage(images.plate, -120, -120, 240, 240); break
      case 17: {
        const bloom = c.createRadialGradient(0,0,1,.45,1,16)
        bloom.addColorStop(0,'#ff6d4b56')
        bloom.addColorStop(1,'#ff694400')
        c.globalAlpha = d[i++]
        c.fillStyle = bloom
        c.fillRect(-16,-16,32,32)
        break
      }
      case 18: c.drawImage(images.dust, -39, -44, 78, 88); break
      case 19:
        c.beginPath()
        c.ellipse(0, 0, d[i++], d[i++], d[i++], 0, Math.PI*2)
        c.clip()
        break
      case 20: {
        const reflected = c.createRadialGradient(d[i++], d[i++], d[i++], 0, 0, d[i++])
        reflected.addColorStop(0,'#f7eed800')
        reflected.addColorStop(.58,'#64575026')
        reflected.addColorStop(.89,'#3d39367c')
        reflected.addColorStop(1,'#221c188d')
        c.fillStyle = reflected
        c.fillRect(-24,-31,48,62)
        break
      }
      default: throw Error(`Unknown graphite mark ${op}`)
    }
  }
}

// Even a white stroke has a broken edge and a little charcoal in
// the hollows. ImageData owns a copy, not a view into the WASM heap.
function paper(c) {
  const g = document.createElement('canvas')
  g.width = g.height = 192
  const a = g.getContext('2d'), bits = a.createImageData(192,192)
  const pixels = slab(Uint8Array, bits.data.length)
  try {
    studio.hex_graphite_paper(pixels.ptr, pixels.len/4)
    bits.data.set(pixels.data)
  } finally {
    pixels.free()
  }
  a.putImageData(bits,0,0)
  const pat = c.createPattern(g,'repeat')
  pat.setTransform(new DOMMatrix().scale(.295))
  return pat
}

function print(c, work, layer, ink) {
  const n = studio.hex_graphite_print(work.ptr, work.len, layer)
  // Word zero carries the seed between adjacent print layers.
  paint(c, work.data, 1, n, ink)
}

// A wax pencil, planed to a hexagon. Cut the scallops of the lacquer
// on the wood, then drag the sharp side of the lead down each facet.
function wax(work) {
  const card = document.createElement('canvas')
  card.width=168
  card.height=1248
  const c = card.getContext('2d')
  c.scale(6,6)
  c.translate(14,104)
  const cut = (d,ink) => {
    c.fillStyle=ink
    c.fill(new Path2D(d))
  }
  cut('M0 -100 Q-1 -100 -1.5 -96L-6.2 -78 -6.3 90 Q-6.2 96 0 96Q6.2 96 6.3 92L6.2 -78 1.7 -96Z','#180f10')
  cut('M0 -98.8L-5.5 -76V-66H5.3V-76Z','#f2c096')
  cut('M-.3 -97.9L1.9 -74L5.41 -76Z','#a36243')
  cut('M0 -97.6L-5.37 -76L-3.4 -77.2Z','#ffe4ba')
  cut('M-2.08 -91.11L-.65 -99.63Q0 -100.7 .73 -99.76L1.96 -91.61L.2 -91.31L-.92 -92Z','#ff644a')
  cut('M-5.73 -76Q-3.6 -82 -1.77 -76 Q.17 -81 2.65 -76 Q4.88 -80 5.67 -76.14L5.54 70L-5.46 70Z','#ee3821')
  cut('M-5.73 -76Q-3.61 -82 -1.77 -76 L-1.96 70H-5.75Z','#ff674c')
  cut('M2.65 -76Q4.66 -80 5.57 -75.64L5.56 70H2.61Z','#a62126')
  cut('M-5.6 68H5.73V84H-5.49Z','#bb8d55')
  cut('M-4.7 68H-2.3V84H-4.7ZM1.5 68H2V84H1.5Z','#ffe9b1')
  cut('M2.63 68H4.5V84H2.63Z','#604338')
  cut('M-5.47 84H5.6L5.51 93Q5.42 95 0 95Q-5.11 95 -5.46 93Z','#ed9378')
  cut('M.6 84H5.59V92Q5.41 95 0 95Z','#bc5544')
  print(c, work, 6)
  return card
}

// Print the powder under each eye once. The lids and the whites can
// now move in front of a dark socket without dragging the hatching.
function socket(work) {
  const p = document.createElement('canvas')
  p.width=p.height=352
  const c=p.getContext('2d')
  c.translate(176,176)
  c.scale(4.48,4)
  const dark=c.createRadialGradient(0,-2,12,0,1,36)
  dark.addColorStop(0,'#080608')
  dark.addColorStop(.40,'#060508c9')
  dark.addColorStop(.72,'#06050754')
  dark.addColorStop(1,'#06050800')
  c.fillStyle=dark
  c.fillRect(-40,-38,80,80)
  print(c, work, 5)
  return p
}

function board(work) {
  const plate = document.createElement('canvas')
  const density = 5.25, size = 240
  plate.width = plate.height = size*density
  const c = plate.getContext('2d')
  c.scale(density,density); c.translate(120,120)
  const plaster = paper(c)
  const shape = new Path2D()
  const n = studio.hex_graphite_silhouette(work.ptr, work.len)
  lines(shape, work.data, 0, n)
  shape.closePath()
  c.fillStyle = '#171719'
  c.fill(shape)
  c.save()
  c.clip(shape)
  const glow = c.createRadialGradient(-43,-61,2,-24,-36,119)
  glow.addColorStop(0,'#686567')
  glow.addColorStop(.21,'#424044')
  glow.addColorStop(.56,'#242327')
  glow.addColorStop(.88,'#121214')
  glow.addColorStop(1,'#1a1819')
  c.fillStyle = glow
  c.fillRect(-101,-104,202,208)
  print(c, work, 0, plaster) // Charcoal
  const pool = c.createRadialGradient(-13,-23,21,0,1,101)
  pool.addColorStop(0,'#baaead00')
  pool.addColorStop(.63,'#d5cbbb05')
  pool.addColorStop(.91,'#fbe7cf0d')
  pool.addColorStop(1,'#e2c6af2e')
  c.fillStyle = pool
  c.fillRect(-100,-101,200,202)
  print(c, work, 1, plaster) // Stump
  print(c, work, 2, plaster) // Hatching
  print(c, work, 3, plaster) // Chalk flecks
  c.restore()
  print(c, work, 4, plaster) // Contour
  return plate
}

export function mask(c, a, above) {
  sheet ??= slab(Float64Array, 16384)
  const dip = a.dip
  const n = studio.hex_graphite_mask(sheet.ptr, sheet.len, a.solid, dip[0], dip[1], dip[2], dip[3], +!!above)
  paint(c, sheet.data, 0, n)
}

export function sketch() {
  const work = slab(Float64Array, 69601)
  let images, ink
  try {
    images = { plate: board(work), dust: socket(work), pencil: wax(work) }
  } finally {
    work.free()
  }
  if (!flakes) {
    flakes = slab(Float64Array, 144*8)
    studio.hex_graphite_flakes(flakes.ptr, flakes.len)
  }
  sheet ??= slab(Float64Array, 16384)
  return (c, a, t, pressing) => {
    const pose = expression(a)
    const n = studio.hex_graphite_sketch(sheet.ptr, sheet.len, pose.ptr, pose.len, flakes.ptr, flakes.len, t, pressing)
    if (!n) return
    ink ??= paper(c)
    paint(c, sheet.data, 0, n, ink, images)
  }
}
