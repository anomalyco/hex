// The last voice out finds somewhere to hide on the finished page.
// His earpiece peeks out from behind the full stop after “Speak”.
import { noteId, pageBits, slab, studio } from './blood.js'
import { reduced } from './motion.js'
import { ink } from './ink.js'
import { lantern } from './signature.js'
import { head } from './grin.js'

// One plate of wax pencil, revealed along the arc and then unwritten.
function distress(button) {
  const plate = document.createElement('canvas')
  plate.width = plate.height = 224
  const display = plate.cloneNode()
  display.setAttribute('aria-hidden','true')
  button.append(display)
  const c = display.getContext('2d')
  const nib = slab(Float64Array,514*5)
  const length = studio.hex_closing_distress(nib.ptr,nib.len)
  const marks = Array.from({length},(_,i)=>nib.data.slice(5*i,5*i+5))
  nib.free()
  ink.autograph(plate,[marks],0,0,1)
  let last, size
  return s => {
    const u = s[11], width = s[12]
    if (u===last && width===size) return
    last = u
    size = width
    if (display.hidden!==!u) display.hidden = !u
    if (!u) return
    const w = `${width}px`
    if (display.style.width!==w) display.style.width = w
    c.clearRect(0,0,224,224)
    c.save()
    c.beginPath()
    c.moveTo(112,112)
    c.arc(112,112,165,s[13],s[14],true)
    c.clip()
    c.drawImage(plate,0,0)
    c.restore()
    lantern(c,s[15],s[16],s[17])
  }
}

// The revision object is the key. Undo can bring back that exact
// performer, even when two editions have identical visible treatments.
export function refuge(root, request) {
  const spot = root.querySelector('.final .full-stop')
  const work = root.querySelector('#work')
  const button = root.querySelector('#guest')
  const survivors = new WeakSet()
  const state = slab(Float64Array,29), notes = slab(Uint32Array,45)
  const child = head(), host = head()
  state.data.fill(0)
  let mark, edition, near = false

  function approach(yes) { near = yes; request() }
  button.addEventListener('pointerenter', () => approach(true))
  button.addEventListener('pointerleave', () => approach(false))
  button.addEventListener('focus', request)
  button.addEventListener('blur', request)

  return {
    set(page, changed) {
      const ids = notes.data
      ids.fill(0)
      if (changed) for (const note of changed) ids[noteId(note.id)] = 1
      if (studio.hex_closing_revision(state.ptr,state.len,notes.ptr,notes.len,pageBits(page),
          !!changed,survivors.has(edition),survivors.has(page),reduced.matches)) survivors.add(page)
      edition = page
      if (state.data[1]) mark ??= distress(button)
      else button.hidden = true
      near = false
    },
    get visible() { return !!state.data[0] },
    measure() {
      if (!state.data[0]) return
      const s = spot.getBoundingClientRect(), parent = work.getBoundingClientRect()
      studio.hex_closing_measure(state.ptr,state.len,s.x,s.y,s.height,parent.x,parent.y,scrollY)
      const v = state.data
      button.style.width = button.style.height = `${v[7]}px`
      button.style.left = `${v[8]}px`
      button.style.top = `${v[9]}px`
    },
    pose(p, dt, layout, offset, playing, listening) {
      if (!state.data[0] || !state.data[2]) return
      child.load(p.people[5])
      host.load(p.hero)
      studio.hex_closing_witness(state.ptr,state.len,child.ptr,child.len,host.ptr,host.len,
        dt,layout.x,layout.y,layout.d,offset,p.light.after,playing,listening,near,
        button===document.activeElement,root.hasAttribute('data-kept'),reduced.matches)
      child.apply(p.people[5])
      const s = state.data
      if (!s[1]) return
      host.apply(p.hero)
      const hidden = !!s[10]
      if (button.hidden!==hidden) button.hidden = hidden
      mark(s)
    },
  }
}

export function orbitInk() {
  const saved = new WeakMap()
  const state = slab(Float64Array,8)
  state.data.fill(0)
  let image, born
  return {
    set(page, mark, t) {
      if (mark) saved.set(page,mark)
      image = saved.get(page)
      born = t
    },
    pose(p, dt, t, eye) {
      if (!image) return
      if (!studio.hex_closing_orbit(state.ptr,state.len,dt,t,born,eye.x,eye.y,reduced.matches)) {
        image = undefined
        return
      }
      const s = state.data
      p.light.orbit = { image, lean:s[4], pitch:s[5], turn:s[6], opacity:s[7] }
    },
  }
}

const paper = slab(Float64Array,5)
export function paperRing(c,p) {
  const mark = p.light.orbit
  if (!mark) return
  const { x,y,r } = p.earth
  studio.hex_closing_paper(paper.ptr,paper.len,r,mark.pitch)
  const [outer,eclipse,scale,edge,size] = paper.data
  c.save()
  c.translate(x,y)
  c.rotate(mark.lean)
  c.beginPath()
  c.arc(0,0,outer,0,2*Math.PI)
  if (eclipse) c.arc(0,0,r,Math.PI,2*Math.PI)
  c.clip('evenodd')
  c.scale(1,scale)
  c.rotate(mark.turn)
  c.globalAlpha = mark.opacity
  c.drawImage(mark.image,edge,edge,size,size)
  c.restore()
}
