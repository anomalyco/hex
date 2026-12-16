import { slab } from './blood.js'

// One indexed surface per material. The two buffers describe a pattern,
// not a baked model: the vertex program fits it to each new expression.
const parts = [
  'SHELL', 'BALL', 'UPPER', 'LOWER', 'BROW', 'THROAT', 'TOOTH', 'TONGUE',
  'GLASS', 'KNIT', 'CUFF', 'POM', 'BAND', 'EAR', 'KNOT',
]
export const labels = parts.map((key,i) => `const int ${key}=${i};`).join('\n')

function pattern(g, lib, small) {
  const plan = slab(Int32Array,16+9*24,lib)
  const vao = g.createVertexArray()
  let points, indices, ranges
  try {
    if (lib.hex_studio_mesh(plan.ptr,plan.len,small)) throw Error('Invalid character plan')
    points = slab(Float32Array,plan.data[0],lib)
    indices = slab(Uint16Array,plan.data[1],lib)
    ranges = plan.data.slice(2,16)
    const a = plan.data
    for (let j=16; j<a.length; j+=9) {
      if (lib.hex_chart(points.ptr+a[j],a[j+1],indices.ptr+a[j+2],a[j+3],a[j+4],a[j+5],a[j+6],a[j+7],a[j+8])) {
        throw Error('Invalid character chart')
      }
    }
    g.bindVertexArray(vao)
    g.bindBuffer(g.ARRAY_BUFFER,g.createBuffer())
    g.bufferData(g.ARRAY_BUFFER,points.data,g.STATIC_DRAW)
    g.enableVertexAttribArray(0)
    g.vertexAttribPointer(0,4,g.FLOAT,false,16,0)
    g.bindBuffer(g.ELEMENT_ARRAY_BUFFER,g.createBuffer())
    g.bufferData(g.ELEMENT_ARRAY_BUFFER,indices.data,g.STATIC_DRAW)
  } finally {
    indices?.free()
    points?.free()
    plan.free()
    g.bindVertexArray(null)
  }
  return mask => {
    g.bindVertexArray(vao)
    for (let j=0; j<7; j++) if (mask & 1<<j) {
      g.drawElements(g.TRIANGLES,ranges[2*j],g.UNSIGNED_SHORT,ranges[2*j+1])
    }
    g.bindVertexArray(null)
  }
}

export function tailor(g, lib, allocate = slab) {
  const full = pattern(g,lib,0), small = pattern(g,lib,1)
  const matrix = allocate(Float32Array,9,lib)
  return (u, a, frame, radius) => {
    const mask = lib.hex_studio_fit(radius,a.role,a.live,a.open,a.watch,!!a.released,a.shades,a.solid)
    lib.hex_basis(matrix.ptr,matrix.len,a.turn,a.pitch,a.roll)
    g.uniformMatrix3fv(u.basis,false,matrix.data)
    g.uniform4f(u.skull,a.width,a.taper,a.stretch,a.spacing)
    g.uniform4f(u.look,a.gx,a.gy,a.pupil,a.eyes)
    g.uniform4f(u.lids,a.left,a.right,a.squint,a.squint)
    g.uniform4f(u.brow,a.browL,a.browR,a.angleL,a.angleR)
    g.uniform4f(u.arch,a.archL,a.archR,a.heavy,a.brows)
    g.uniform4f(u.mouth,a.open,a.wide,a.round,a.smile)
    g.uniform4f(u.jaw,a.slant??0,a.press??0,a.smirk,a.drop)
    g.uniform4f(u.props,a.shades,a.glint,a.role,a.slip??0)
    if (mask & 256) g.uniform4fv(u.dip,a.dip)
    g.uniform4f(u.rim,a.rim[0],a.rim[1],a.rim[2],a.key)
    g.uniform4f(u.lamp,frame.nibX,frame.nibY,frame.ink,frame.t)
    g.uniform4f(u.seat,a.depth??0,a.seat??0,a.resist??0,a.song??0)
    const point = a.touch
    if (point) {
      if (mask & 256) g.uniform2f(u.drag,point.dx,point.dy)
      g.uniform4f(u.touch,point.x,point.y,point.load,point.radius)
    } else g.uniform4f(u.touch,0,0,0,1)
    g.uniform4f(u.action,a.seed,a.watch,a.fuse,a.opacity)
    g.uniform4f(u.material,a.solid,frame.space,a.live,frame.pulse)
    const draw = mask & 128 ? small : full
    draw(mask)
  }
}
