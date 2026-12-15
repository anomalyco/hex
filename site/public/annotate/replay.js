import { reduced } from './motion.js'
import { nib } from './sequence.js'
import { sound } from './audio.js'
import { slab, studio } from './blood.js'

const AUDIO_ONLY = 1, CLEAN = 2, FINISHED = 4

// Reveal the original print under the recorded pencil. Blood advances the
// range of the path; Canvas keeps the already-developed part between frames.
function develop({ image, print, track }, width) {
  const paper = image.cloneNode()
  const c = paper.getContext('2d')
  c.drawImage(print,0,0)
  c.strokeStyle = c.createPattern(image,'no-repeat')
  c.lineCap = c.lineJoin = 'round'
  c.lineWidth = width
  return (plate, from, to) => {
    if (plate===FINISHED) return image
    if (plate===CLEAN) return print
    c.beginPath()
    if (from) c.moveTo(track[from-1][1],track[from-1][2])
    for (let i=from; i<to; i++) {
      const [,x,y,lift] = track[i]
      if (lift) c.moveTo(x,y)
      c.lineTo(x,y)
    }
    c.stroke()
    return paper
  }
}

// The picker and transcript have separate canvases but share one speaker.
let current
export function stopReplay() {
  if (!current) return false
  current()
  return true
}

export function review(figure, captures, cells, list, listen) {
  const page = figure.querySelector('canvas')
  const view = slab(Float64Array,8+4*cells.length)
  cells.forEach(({x,y,w,h},i)=>view.data.set([x,y,w,h],8+4*i))
  if (!studio.hex_gesture_sheet(view.ptr,view.len,page.width,page.height,!!list)) {
    view.free()
    return () => {}
  }
  const [W,H,x,y,w,h] = view.data
  const c = page.getContext('2d')
  const sheet = page.cloneNode()
  const print = sheet.getContext('2d')
  if (list) {
    sheet.width = W
    sheet.height = H
    print.fillStyle = '#101011'
    print.fillRect(0,0,W,H)
  }
  print.drawImage(page,x,y,w,h)
  if (list) {
    page.width = W
    page.height = H
    c.drawImage(sheet,0,0)
  }

  const film = slab(Float64Array,25), frame = slab(Float64Array,13)
  const media = slab(Float64Array,Math.max(1,...captures.map(t=>t.note.words.length + 3*t.track.length)))
  let animation
  function select(row) {
    const prior = studio.hex_gesture_stop(view.ptr,view.len,row)
    if (!prior) return true
    const button = rows[Math.abs(prior)-1]
    cancelAnimationFrame(animation)
    sound.silence()
    button.setAttribute('aria-pressed','false')
    button.querySelector('use').setAttribute('href','#i-play')
    for (const word of button.querySelectorAll('.next')) word.classList.remove('next')
    c.drawImage(sheet,0,0)
    button.classList.remove('linked')
    current = undefined
    return prior>0
  }
  const stop = () => select(0)

  function paint(row) {
    if (row<0) return
    rows.forEach((b,i)=>b.classList.toggle('linked',i+1===row))
    c.drawImage(sheet,0,0)
    if (!row || rows.length<2) return
    const k = 4+4*row, cell = view.data
    c.save()
    c.strokeStyle = '#9dbbff'
    c.lineWidth = 3
    c.beginPath()
    c.roundRect(cell[k]-3,cell[k+1]-3,cell[k+2]+6,cell[k+3]+6,8)
    c.stroke()
    c.restore()
  }
  function highlight(row, source = 0) {
    if (view.ptr) paint(studio.hex_gesture_highlight(view.ptr,view.len,source,row))
  }

  function play(row, tokens) {
    if (!view.ptr || !select(row) || listen?.()===false) return
    stopReplay()
    const take = captures[row-1], { note, track, word, image } = take
    const n = note.words.length, path = media.ptr + 8*n, count = track.length*3
    const data = media.data
    data.set(note.words)
    for (let i=0; i<track.length; i++) {
      const k = n+i*3
      data[k] = track[i][0]
      data[k+1] = track[i][1]
      data[k+2] = track[i][2]
    }
    const { delay, length } = nib(note)
    const rect = page.getBoundingClientRect()
    const linked = studio.hex_gesture_play(view.ptr,view.len,film.ptr,film.len,row,path,count,
      image.width,image.height,take.frame.width,word?.x,word?.y,word?.w,word?.h,
      delay,length,note.duration,rect.x,rect.width,reduced.matches)
    if (linked<0) return
    current = stop
    paint(linked)
    const button = rows[row-1]
    button.setAttribute('aria-pressed','true')
    button.querySelector('use').setAttribute('href','#i-stop')
    const reveal = develop(take,film.data[0])
    const start = performance.now()
    sound.speak(note)
    function tick(now) {
      const plate = studio.hex_gesture_tick(film.ptr,film.len,frame.ptr,frame.len,media.ptr,n,path,count,
        start,now,reduced.matches)
      if (!plate) return stop()
      const spoken = frame.data[0], seconds = frame.data[1]
      for (let j=0; j<tokens.length; j++) tokens[j].classList.toggle('next',j>=spoken)
      if (seconds) sound.mark(seconds,film.data[1])
      if (plate!==AUDIO_ONLY) {
        // Lift the plate out of its well so the moving type never doubles.
        // Frame: words, pen sound, matte, clip rect, translation, scale,
        // original image opacity and the range of newly exposed points.
        const f = frame.data, well = film.data
        c.drawImage(sheet,0,0)
        c.fillStyle = '#151516'
        c.fillRect(well[21],well[22],well[23],well[24])
        c.fillStyle = `rgba(16,16,17,${f[2]})`
        c.fillRect(0,0,W,H)
        c.save()
        c.beginPath()
        c.rect(f[3],f[4],f[5],f[6])
        c.clip()
        c.translate(f[7],f[8])
        c.scale(f[9],f[9])
        c.drawImage(reveal(plate,f[11],f[12]),0,0)
        if (f[10]>=0) {
          c.globalAlpha = f[10]
          c.drawImage(image,0,0)
        }
        c.restore()
      }
      animation = requestAnimationFrame(tick)
    }
    tick(start)
  }

  const rows = captures.map(({note},i)=>{
    const button = document.createElement('button')
    const row = i+1
    button.type = 'button'
    button.className = 'take'
    button.setAttribute('aria-pressed','false')
    button.setAttribute('aria-label',`Replay mark ${row}: ${note.text}`)
    button.innerHTML = `<b>${row}</b><span></span><svg aria-hidden="true"><use href="#i-play"/></svg>`
    const line = button.querySelector('span')
    const tokens = note.text.split(' ').map((word,j)=>{
      const span = document.createElement('span')
      span.textContent = word
      if (j) line.append(' ')
      return line.appendChild(span)
    })
    button.addEventListener('click',e=>{
      e.stopPropagation()
      play(row,tokens)
    })
    button.onpointerenter = button.onfocus = () => highlight(row)
    button.onpointerleave = button.onblur = () => highlight(0)
    if (list) list.appendChild(document.createElement('li')).append(button)
    else figure.querySelector('figcaption').append(button)
    return button
  })

  function at(e) {
    const r = page.getBoundingClientRect()
    return studio.hex_gesture_hit(view.ptr,view.len,r.left,r.top,r.width,r.height,e.clientX,e.clientY)
  }
  page.onclick = e => rows[at(e)-1]?.click()
  page.onpointermove = e => highlight(at(e),1)
  page.onpointerleave = () => highlight(0,2)

  function leave(e) {
    if (!figure.contains(e.target)) stop()
  }
  document.addEventListener('pointerdown',leave,true)
  document.addEventListener('visibilitychange',stop)
  return () => {
    if (!view.ptr) return
    page.onclick = page.onpointermove = page.onpointerleave = null
    document.removeEventListener('pointerdown',leave,true)
    document.removeEventListener('visibilitychange',stop)
    stop()
    view.free()
    film.free()
    frame.free()
    media.free()
  }
}
