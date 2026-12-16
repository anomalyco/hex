// A local facsimile of a Hex contact sheet. Measure the page after line
// breaking, with its actual fonts. Blood composes the layers in CSS pixels.
import { noteId, pageBits, partId, slab, studio } from './blood.js'
import { reduced, transfer } from './motion.js'
import { ink } from './ink.js'

const query = s => document.querySelector(s)
const editable = ['title', 'copy', 'link', 'earth', 'face', 'guest']
const target = part => query(`[data-edit="${part}"]`)
const rect = el => el.getBoundingClientRect()
const looks = site => pageBits(site.dataset.look.split(' '))
const boxes = slab(Float64Array, editable.length*4)
const camera = slab(Float64Array, 45)
const rows = slab(Float64Array, 512)

function measure(a, i, { x, y, width, height }) {
  a[i] = x; a[i+1] = y; a[i+2] = width; a[i+3] = height
}
const bounds = (a, i=0) => new DOMRect(a[i],a[i+1],a[i+2],a[i+3])
const cell = (a, i) => ({ x:a[i], y:a[i+1], w:a[i+2], h:a[i+3] })

// Most marks fit in the shared rows. An unusually long drawing only
// borrows a larger buffer while the bounds are being computed.
function batch(len, visit) {
  const s = len <= rows.len ? rows : slab(Float64Array,len)
  try { return visit(s.data,s.ptr,len) }
  finally { if (s!==rows) s.free() }
}

export function targets() {
  const names = editable.filter(key => !target(key).hidden)
  names.forEach((key,i) => measure(boxes.data,4*i,rect(target(key))))
  studio.hex_layout_targets(boxes.ptr,4*names.length,scrollX,scrollY)
  return Object.fromEntries(names.map((key,i) => [key,bounds(boxes.data,4*i)]))
}

// A synthetic target has to stay live through a scroll or resize, just
// like an ordinary editable element under the pencil.
export function region(part, id) {
  const note = noteId(id), source = studio.hex_layout_source(partId(part),note)
  if (!source) return target(part)
  const selector = ['', '#pair', '#studio', '#work', '[data-edit="face"]'][source]
  return {
    getBoundingClientRect() {
      measure(boxes.data,0,rect(query(selector)))
      if (source===4) measure(boxes.data,4,rect(query('#work')))
      studio.hex_layout_region(boxes.ptr,boxes.len,source,note,innerWidth,innerHeight)
      return bounds(boxes.data)
    },
  }
}

export function vista(w,h) {
  studio.hex_layout_vista(boxes.ptr,boxes.len,w,h,innerWidth,innerHeight)
  const [narrow,x,y,r] = boxes.data
  return { narrow:!!narrow, x,y,r }
}

function paintText(c, el) {
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
  const range = document.createRange()
  c.textBaseline = 'alphabetic'
  while (walker.nextNode()) {
    const node = walker.currentNode, parent = node.parentElement
    const style = getComputedStyle(parent)
    if (parent.closest('[data-leaving]') || style.visibility==='hidden' || !parent.getClientRects().length || !node.data.trim()) continue
    c.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`
    if ('letterSpacing' in c) c.letterSpacing = style.letterSpacing
    if (parent.tagName === 'KBD') {
      const { x, y, width, height } = rect(parent)
      c.beginPath()
      c.roundRect(x, y, width, height, 4)
      c.fillStyle = '#343436'
      c.fill()
      c.strokeStyle = '#58575a'
      c.lineWidth = .83
      c.stroke()
    }
    c.fillStyle = style.color
    const m = c.measureText('Hg')
    const transform = parent.classList.contains('shaft') ? getComputedStyle(parent.parentElement).transform : style.transform
    const angle = transform === 'none' ? null : new DOMMatrix(transform)
    const underline = style.textDecorationLine === 'underline' && rect(parent)
    const shadow = parent.matches('.web1 .line')
    const words = [...node.data.matchAll(/\S+/g)]
    batch(4+5*words.length,(a,ptr,len) => {
      if (underline) measure(a,0,underline)
      words.forEach((match,i) => {
        range.setStart(node, match.index)
        range.setEnd(node, match.index + match[0].length)
        measure(a,4+5*i,rect(range))
        a[8+5*i] = c.measureText(match[0]).width
      })
      studio.hex_layout_type(ptr,len,m.fontBoundingBoxAscent,m.fontBoundingBoxDescent,
        parseFloat(style.fontSize),angle?.a ?? 1,angle?.b ?? 0)
      const [base,rotation,shade,line] = a
      words.forEach(([word],i) => {
        const j = 4+5*i
        c.save()
        c.translate(a[j],a[j+1])
        if (angle) c.rotate(rotation)
        if (shadow) {
          c.fillStyle = '#b000ce'
          c.fillText(word,a[j+3],shade)
          c.fillStyle = style.color
        }
        c.fillText(word,a[j+2],base)
        c.restore()
      })
      if (underline) c.fillRect(underline.x,line,underline.width,1)
    })
  }
}

function paintButton(c, el) {
  const b = rect(el), s = getComputedStyle(el)
  const r = rect(el.querySelector('svg'))
  measure(boxes.data,0,b)
  studio.hex_layout_key(boxes.ptr,boxes.len,r.width,r.height)
  const [x,y,w,h,ix,iy,iw,ih,sx,sy] = boxes.data
  if (s.borderStyle==='outset') {
    c.fillStyle = '#777'
    c.fillRect(b.x,b.y,b.width,b.height)
    c.fillStyle = '#fff'
    c.fillRect(x,y,w,h)
    c.fillStyle = s.backgroundColor
    c.fillRect(ix,iy,iw,ih)
  } else if (el.querySelector('.key-face').offsetWidth || s.backgroundColor !== 'rgba(0, 0, 0, 0)') {
    const g = c.createLinearGradient(b.x,b.top,b.x,b.bottom)
    g.addColorStop(0,'#fff')
    g.addColorStop(1,'#e3e2de')
    c.fillStyle = g
    c.beginPath()
    c.roundRect(b.x,b.y,b.width,b.height,parseFloat(s.borderRadius))
    c.fill()
  }
  c.save()
  c.translate(r.x,r.y)
  c.scale(sx,sy)
  c.strokeStyle = s.color
  c.lineWidth = 1.9
  c.lineJoin = c.lineCap = 'round'
  for (const path of query('#i-download').children) c.stroke(new Path2D(path.getAttribute('d')))
  c.restore()
}

function copyLayer(c, node) {
  const r = rect(node)
  if (r.width && node.width) c.drawImage(node,r.x,r.y,r.width,r.height)
}

function raster(i) {
  const [w,h,k,x,y] = camera.data.subarray(i)
  const image = document.createElement('canvas')
  image.width = w
  image.height = h
  const c = image.getContext('2d')
  c.setTransform(k,0,0,k,x,y)
  return { image, c, k }
}

function paper(c) {
  const [x,y] = camera.data
  const [night,warm,w,h,cx,cy,sx,sy,u,v,right,bottom,pitch] = camera.data.subarray(9)
  c.fillStyle = night ? '#05050d' : '#0c0c0d'
  c.fillRect(x,y,w,h)
  if (night) return
  c.save()
  c.translate(cx,cy)
  c.scale(sx,sy)
  const g = c.createRadialGradient(0,0,0,0,0,1)
  g.addColorStop(0,warm ? '#61371f' : '#1d1c1b')
  g.addColorStop(.53,warm ? '#241912' : '#111112')
  g.addColorStop(1,'#0c0c0d')
  c.fillStyle = g
  c.fillRect(-2,-2,4,4)
  c.restore()
  if (warm) return
  c.fillStyle = '#ffffff1c'
  for (let j=v; j<bottom; j+=pitch) for (let i=u; i<right; i+=pitch) c.fillRect(i,j,1.27,1.27)
}

// Keep one small print of the live edition, including the actor, the
// writing in orbit and the real link.
export function edition(root) {
  const site = query('#studio')
  measure(camera.data,0,rect(site))
  measure(camera.data,4,rect(root))
  studio.hex_layout_edition(camera.ptr,camera.len,looks(site))
  const { image,c } = raster(4)
  paper(c)
  for (const id of ['#field','#portrait','#bodies']) copyLayer(c,query(id))
  paintText(c,query('.top'))
  paintText(c,target('title'))
  paintText(c,target('copy'))
  paintButton(c,target('link'))
  paintText(c,target('link'))
  const r = rect(query('#bar'))
  c.fillStyle = '#27272b'
  c.beginPath()
  c.roundRect(r.x,r.y,r.width,r.height,20)
  c.fill()
  copyLayer(c,query('#wave'))
  paintText(c,query('#phrase'))
  return image
}

function tape(c) {
  const el = query('.retro-strip'), b = rect(el)
  measure(boxes.data,0,b)
  studio.hex_layout_tape(boxes.ptr,boxes.len)
  const [x,y,w,h,tx,ty,tw,th,start,step] = boxes.data
  c.save()
  c.fillStyle = '#111'
  c.fillRect(b.x,b.y,b.width,b.height)
  c.beginPath()
  c.rect(x,y,w,h)
  c.clip()
  c.fillStyle = '#ffdb00'
  for (let i=start; i<b.right; i+=step) {
    c.beginPath()
    c.moveTo(i,b.bottom)
    c.lineTo(i+16,b.top)
    c.lineTo(i+27,b.top)
    c.lineTo(i+11,b.bottom)
    c.fill()
  }
  c.fillRect(tx,ty,tw,th)
  paintText(c,el)
  c.restore()
}

function orbit() {
  const { image,c } = raster(30)
  ink.imprintActive(c,'earth',bounds(camera.data,26))
  return image
}

export function snapshot(note, points) {
  ink.paint()
  const part = note.target, site = query('#studio')
  const title = target('title'), copy = target('copy'), link = target('link')
  const subject = region(part,note.id)
  const nodes = [site,subject,title,copy,link,target('face'),query('#spelling')]
  nodes.forEach((node,i) => measure(camera.data,4*i,rect(node)))
  batch(points ? 2*points.length : 0,(a,ptr,len) => {
    if (points) points.forEach(([x,y],i) => { a[i*2] = x; a[i*2+1] = y })
    studio.hex_layout_snapshot(camera.ptr,camera.len,ptr,len,partId(part),noteId(note.id),looks(site),
      site.hasAttribute('data-metal'),!target('guest').hidden,!!points,reduced.matches,innerWidth,devicePixelRatio,scrollX,scrollY)
  })
  const frame = bounds(camera.data)
  const [retro,portrait,bodies,courier,headline,blurb,key,strip,typo,planet] = camera.data.subarray(35)
  const { image,c,k } = raster(4)
  if (retro) c.imageSmoothingEnabled = false
  paper(c)
  copyLayer(c,query('#field'))
  if (portrait) copyLayer(c,query('#portrait'))
  if (bodies) copyLayer(c,query('#bodies'))
  const travel = query('#courier')
  if (courier && travel && !travel.hidden) copyLayer(c,travel)
  if (headline) paintText(c,title)
  if (blurb) paintText(c,copy)
  if (key) { paintButton(c,link); paintText(c,link) }
  if (strip) {
    copyLayer(c,query('#dial canvas'))
    tape(c)
  }
  const capture = { image, note, frame }
  if (planet) capture.orbit = planet===2 ? orbit() : undefined
  capture.print = image.cloneNode()
  capture.print.getContext('2d').drawImage(image,0,0)
  capture.track = ink.trail(part,frame,k)
  if (typo) capture.word = cell(camera.data,22)
  ink.imprintActive(c,part,frame)
  return capture
}

// Keep replay cells in the exact pixel coordinates of the drawn images.
export function contact(captures, out = document.createElement('canvas'), cells) {
  return batch(3+11*captures.length,(a,ptr,len) => {
    captures.forEach(({ image },i) => { a[3+11*i] = image.width; a[4+11*i] = image.height })
    studio.hex_layout_contact(ptr,len)
    const [width,height,single] = a
    out.width = width
    out.height = height
    const c = out.getContext('2d')
    if (single) {
      cells?.push(cell(a,3))
      c.drawImage(captures[0].image,0,0)
      return out
    }
    c.imageSmoothingQuality = 'high'
    c.fillStyle = '#101011'
    c.fillRect(0,0,width,height)
    c.textAlign = 'center'
    c.textBaseline = 'middle'
    c.font = '620 28px "Inter Variable", system-ui'
    captures.forEach(({ image },i) => {
      const j = 3+11*i
      const b = cell(a,j)
      c.save()
      c.beginPath()
      c.roundRect(a[j+4],a[j+5],a[j+6],a[j+7],12)
      c.fillStyle = '#151516'
      c.fill()
      c.clip()
      cells?.push(b)
      c.drawImage(image,b.x,b.y,b.w,b.h)
      c.strokeStyle = '#ffffff20'
      c.lineWidth = 2
      c.stroke()
      c.restore()
      c.beginPath()
      c.arc(a[j+8],a[j+9],23,0,Math.PI*2)
      c.fillStyle = '#eae7e3'
      c.fill()
      c.fillStyle = '#1b1a1c'
      c.fillText(String(i+1),a[j+8],a[j+10])
    })
    return out
  })
}

export function attach({ image, frame }, thumb, delay = 0, budget = Infinity) {
  const available = studio.hex_layout_attachment(delay,budget,reduced.matches)
  if (!available) return
  const node = document.createElement('canvas')
  node.width = image.width; node.height = image.height
  node.className = 'attachment'
  node.getContext('2d').drawImage(image,0,0)
  node.style.cssText = `left:${frame.x}px;top:${frame.y}px;width:${frame.width}px;height:${frame.height}px;`
  query('#studio').appendChild(node)
  return transfer(node,frame,thumb,delay,available)
}
