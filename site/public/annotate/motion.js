// Compositor keyframes and user motion preference. All paths are sampled
// by the same Blood curves used inside the stage and the brush.
import { studio, slab } from './blood.js'

export const reduced = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)')

export function animate(node, frames, duration, delay = 0) {
  if (!reduced.matches) return node.animate(frames,{ duration, delay, fill:'backwards' })
}

const frames = slab(Float64Array,180)
export function arrive(node, pose, seconds = .38, bounce = 0, delay = 0) {
  if (reduced.matches) return node.animate([{ opacity:.6 }, { opacity:1 }],140)
  studio.hex_arrival(frames.ptr,frames.len,seconds,bounce)
  const data = frames.data
  const keys = Array.from({ length:32 },(_,i)=>{
    const k = i*5
    return pose(data[k],data[k+1],data[k+2],data[k+3],data[k+4])
  })
  return animate(node,keys,seconds*1000,delay)
}
export function open(node) {
  return arrive(node,(_,opacity,y,s)=>({ opacity,transform:`translateY(${y}px) scale(${s})` }),.26)
}
export function flight(frame, to, available = Infinity) {
  const duration = studio.hex_flight(frames.ptr,frames.len,frame.left,frame.top,frame.width,frame.height,
    to.left,to.top,to.width,to.height,available)
  const data = frames.data
  const path = Array.from({ length:45 },(_,i)=>{
    const k = i*4
    return { transform:`translate3d(${data[k]}px,${data[k+1]}px,0) scale(${data[k+2]})`, opacity:data[k+3] }
  })
  return { path,duration }
}
export function transfer(node, frame, thumb, delay = 0, available = Infinity) {
  const { path,duration } = flight(frame,thumb.getBoundingClientRect(),available)
  const slide = animate(node,path,duration,delay)
  slide.onfinish = slide.oncancel = () => node.remove()
  arrive(thumb,(_u,_a,_y,_s,k)=>({ transform:`scale(${k})` }),.24,.13,duration+delay-105)
  return duration+delay
}

const tape = slab(Float64Array,26)

export function fade(node, from, to, transform) {
  studio.hex_presence(tape.ptr,tape.len,from,to,!!reduced.matches,node.matches('#phrase,.prev-line,[data-edit="copy"] > span'))
  const [duration,delay,...opacity] = tape.data
  const keys = { opacity }
  if (!reduced.matches && transform && transform!=='none') keys.transform = [transform,'none']
  return node.animate(keys,{ duration,delay,fill:to ? 'backwards' : 'both' })
}

// Save expands Pause from the right. The visible button and the actual
// hit area stay together. Counter the horizontal scale on the corners
// as well as the glyph and label so the outer curve stays circular.
const reveal = slab(Float64Array,128)
export function expand(node, width) {
  if (reduced.matches || node.offsetWidth-width<2) return
  const parent = node.getBoundingClientRect()
  const icon = node.querySelector('svg'), label = node.querySelector('span')
  const center = child=>{
    const b = child.getBoundingClientRect()
    return b.left+b.width/2-parent.right
  }
  const span = studio.hex_expand(reveal.ptr,reveal.len,width,parent.width,center(icon),center(label))
  if (!span) return
  const a = reveal.data
  const frames = map=>Array.from({length:32},(_,i)=>map(i*4))
  node.animate(frames(i=>({
    transform:`scaleX(${a[i]})`, transformOrigin:'right center',
    borderRadius:`calc(var(--control-radius) / ${a[i]}) / var(--control-radius)`,
  })),span)
  for (const [item,offset] of [[icon,1],[label,2]]) {
    item.animate(frames(i=>({
      transform:`translateX(${a[i+offset]}px) scaleX(${1/a[i]})`, transformOrigin:'center',
      opacity:item===icon ? 1 : a[i+3],
    })),span)
  }
}
