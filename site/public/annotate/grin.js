// Face channels shared by the sun, the mask and the escaping singer.
// A missing channel crosses as NaN. Leave the rest of the rig, including
// the actor's identity, prop and nested references, on the original object.
import { slab, studio } from './blood.js'
import { reduced } from './motion.js'
import { arrow } from './pointer.js'

const channels = ('stretch width turn pitch roll wide round drop smile open smirk slant ' +
  'left right eyes gx gy pupil browL browR song angleL angleR key ' +
  'x y r live depth watch fuse brows opacity cord solid seat glint shades flush').split(' ')
const rims = [null,[1,.54,.17],[.29,.97,.98],[.142,1,.86],[.113,.929,.876]]
export function head() {
  const packet = slab(Float64Array,channels.length+1)
  return {
    ptr:packet.ptr, len:packet.len,
    load(a) {
      const p = packet.data
      for (let i=0;i<channels.length;i++) p[i] = a[channels[i]]
      p[channels.length] = 0
    },
    apply(a) {
      const p = packet.data
      for (let i=0;i<channels.length;i++) if (!Number.isNaN(p[i])) a[channels[i]] = p[i]
      const rim = p[channels.length]
      if (rim) a.rim = rims[rim].slice()
      return a
    },
  }
}

const singer = head(), mask = slab(Float64Array,32)
// The mask and both hands use one pose, captured before the live head
// is sent on to the full stop.
export function closeup(f, layout, camera, after) {
  const a = f.survivor
  singer.load(a)
  if (!studio.hex_closing_closeup(singer.ptr,singer.len,mask.ptr,mask.len,
      layout.width,layout.height,f.narrow,camera.x,camera.y,camera.d,after,reduced.matches)) return
  const p = mask.data
  if (p[30]) {
    const pose = { ...a, rim:[.156,1,.911] }
    for (let i=0;i<24;i++) pose[channels[i]] = p[i]
    const x = p[24], y = p[25], r = p[26]
    if (p[29]) f.pull = { x,y,r,ms:p[27],pose }
    f.shell = { x,y,r,age:p[28],pose }
    f.cracked = !!p[31]
  }
  singer.apply(a)
}

export function handles(root) {
  let left, right, stencil, seam, pin
  const path = slab(Float64Array,17)
  function hand(ptr, node, p, i) {
    ptr.place(p[i+2],p[i+3]-scrollY,{ scale:1.38,lean:p[i+4],pressure:p[i+5] })
    ptr.show(true,p[i+6])
    node.style.transform = `translate(${p[i]}px,${p[i+1]}px)`
  }
  return (f,k) => {
    const frame = f?.pull
    if (!frame) {
      if (stencil && !stencil.hidden) {
        stencil.hidden = true
        left.show(false)
        right.show(false)
      }
      return
    }
    if (!stencil) {
      left = arrow(root)
      right = arrow(root)
      stencil = document.createElement('div')
      stencil.id = 'path-edit'
      stencil.setAttribute('aria-hidden','true')
      stencil.innerHTML = '<svg><path/></svg><i></i><i></i>'
      seam = stencil.querySelector('path')
      pin = stencil.querySelectorAll('i')
      root.append(stencil)
    }
    const { x,y,r,ms,pose:a } = frame
    studio.hex_closing_handles(path.ptr,path.len,x,y,r,ms,k,a.open,a.smile,a.stretch,a.wide,a.slant,a.smirk)
    const p = path.data
    stencil.hidden = false
    stencil.style.opacity = p[16]
    seam.setAttribute('d',`M${p[0]},${p[1]} Q${p[14]},${p[15]} ${p[7]},${p[8]}`)
    hand(left,pin[0],p,0)
    hand(right,pin[1],p,7)
  }
}
