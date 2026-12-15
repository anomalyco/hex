// The six singers can read the visitor's own handwriting as sheet music.
import { slab, studio } from './blood.js'
import { reduced } from './motion.js'

// Pack the nib tape once. The live player keeps these same vertices
// and notes in Blood until the manuscript leaves the page.
function manuscript(lines) {
  const size = lines.reduce((n,line)=>n+line.length,0)
  const score = slab(Float64Array,20+9*3)
  const path = slab(Float64Array,5*Math.max(1,size))
  const data = path.data
  let k = 0
  for (let i=0; i<lines.length; i++) {
    for (const p of lines[i]) {
      data[k] = p[0]; data[k+1] = p[1]
      data[k+2] = p[5] ?? NaN
      data[k+3] = i
      k += 5
    }
  }
  studio.hex_band_notation(score.ptr,score.len,path.ptr,k,lines.length)
  return { score, path, free() { path.free(); score.free() } }
}

export function notation(lines) {
  const sheet = manuscript(lines)
  try {
    const s = sheet.score.data, p = sheet.path.data
    const pen = [], notes = []
    for (let i=0; i<s[1]; i++) {
      const j = 5*i
      pen.push({ x:p[j], y:p[j+1], stamp:p[j+2], length:p[j+4], lift:!!p[j+3] })
    }
    for (let i=0; i<s[0]; i++) {
      const j = 20+3*i, index = s[j+2]
      notes.push({ ...pen[index], key:s[j], at:s[j+1], index })
    }
    return { l:s[2], r:s[3], t:s[4], b:s[5], pen, notes }
  } finally { sheet.free() }
}

export function lantern(c,x,y,r) {
  if (r<.2) return
  const bloom = c.createRadialGradient(x,y,0,x,y,r)
  bloom.addColorStop(0,'#ffffff')
  bloom.addColorStop(.16,'#edfffa')
  bloom.addColorStop(.28,'#23e8dc')
  bloom.addColorStop(.49,'#14f6df59')
  bloom.addColorStop(1,'#08c5ed00')
  c.save()
  c.globalCompositeOperation = 'lighter'
  c.fillStyle = bloom
  c.fillRect(x-r,y-r,r*2,r*2)
  c.restore()
}

export function reprise(room, sing, interrupt, imprint) {
  const control = room.querySelector('#reprise')
  const title = room.querySelector('.title'), words = title.querySelector('.final')
  const page = document.createElement('canvas')
  page.setAttribute('aria-hidden','true')
  page.className = 'manuscript'
  let lines, frame, ready, sheet

  function icon(playing) {
    control.title = playing ? 'Stop playback' : 'Play your drawing'
    control.querySelector('span').textContent = control.title
    control.setAttribute('aria-label',control.title)
    control.querySelector('use').setAttribute('href',playing ? '#i-stop' : '#i-play')
  }
  function stop() {
    if (!sheet) return
    cancelAnimationFrame(frame)
    sheet.free()
    sheet = undefined
    control.dataset.heard = ''
    page.remove()
    words.style.removeProperty('opacity')
    icon(false)
  }

  control.addEventListener('click',()=>{
    const cancel = page.isConnected
    interrupt()
    if (cancel || !lines) return
    sheet = manuscript(lines)
    const { score, path } = sheet
    if (!score.data[0]) return stop()
    icon(true)
    studio.hex_band_sheet(score.ptr,score.len,title.offsetWidth,title.offsetHeight,devicePixelRatio)
    const s = score.data
    const w = page.width = s[6], h = page.height = s[7], d = s[11]
    const print = page.cloneNode()
    imprint(print,lines,s[8],s[9],s[10])
    title.append(page)
    const c = page.getContext('2d')
    function sample(time) {
      if (document.hidden || room.dataset.phase!=='ready') return stop()
      const key = studio.hex_band_tick(score.ptr,score.len,path.ptr,path.len,time,ready,reduced.matches)
      if (key<0) return stop()
      const opening = score.data[15]
      words.style.opacity = 1-opening
      page.style.opacity = opening
      c.clearRect(0,0,w,h)
      const wire = c.createLinearGradient(0,0,w,0)
      wire.addColorStop(0,'#6fcabd00')
      wire.addColorStop(.5,'#a6e6e13f')
      wire.addColorStop(1,'#6fcabd00')
      c.fillStyle = wire
      for (let n=0;n<6;n++) c.fillRect(0,(n+1)*h/7,w,d*.78)
      c.drawImage(print,0,0)
      if (key) sing(key-1)
      const light = score.data
      if (light[18]>=0) lantern(c,light[16],light[17],light[18])
      frame = requestAnimationFrame(sample)
    }
    sample(performance.now())
  })
  return { stop, enable(ok) { ready = ok }, set(paths) {
    lines = paths
    control.hidden = !lines
    control.removeAttribute('data-heard')
  } }
}
