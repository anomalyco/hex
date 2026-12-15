// Software understudy. The atlas, relief and two Canvas prints live
// for the life of the stage. Only upload pixels when a meridian changes.
import { slab, studio as lib } from './blood.js'

function plate(w,h=w) {
  const img=document.createElement('canvas')
  img.width=w
  img.height=h
  return img.getContext('2d')
}

function skin(relief) {
  const c=plate(512), frame=c.createImageData(512,512)
  const out=slab(Uint8Array,frame.data.length)
  try {
    lib.hex_set_skin(out.ptr,out.len,relief.ptr,relief.len)
    frame.data.set(out.data)
    c.putImageData(frame,0,0)
  } finally { out.free() }
  return c.canvas
}

export function worlds(studio, request) {
  const map=new Image(), view=slab(Float64Array,5)
  view.data.fill(0)
  const n=448*448
  const places=slab(Uint32Array,n), lighting=slab(Float32Array,2*n)
  const disk=slab(Uint8Array,4*n)
  let planet, frame, coast, relief, gel
  map.onload=()=>{
    planet=plate(1024,512)
    planet.drawImage(map,0,0,1024,512)
    coast=slab(Uint8Array,1024*512*4)
    coast.data.set(planet.getImageData(0,0,1024,512).data)
    planet.canvas.width=planet.canvas.height=448
    frame=planet.createImageData(448,448)
    disk.data.fill(0)
    lib.hex_set_globe(disk.ptr,disk.len,places.ptr,places.len,lighting.ptr,lighting.len)
    request()
  }
  map.src='coasts.png'
  studio.then(result=>{
    if (!result) return
    const worker=new Worker(new URL('./lacquer.js',import.meta.url),{type:'module'})
    worker.onmessage=({data:{pixels}})=>{
      relief=slab(Uint8Array,pixels.length)
      relief.data.set(pixels)
      gel=skin(relief)
      request()
    }
    worker.postMessage({module:result.module,size:512,tissue:true})
  }).catch(()=>{})
  return (c,p)=>{
    const a=p.earth
    const draw=lib.hex_set_world(view.ptr,view.len,disk.ptr,disk.len,places.ptr,places.len,
      lighting.ptr,lighting.len,coast?.ptr,coast?.len,relief?.ptr,relief?.len,a.r,a.opacity,a.live,a.spin)
    if (!draw) return
    if (draw===2) {
      frame.data.set(disk.data)
      planet.putImageData(frame,0,0)
    }
    const [scale,blue,red]=view.data
    c.save()
    c.translate(a.x,a.y)
    c.scale(scale,scale)
    if (blue) {
      c.globalAlpha=blue
      c.shadowColor='#245df7'
      c.shadowBlur=15
      const g=c.createRadialGradient(-46,-41,0,0,0,102)
      g.addColorStop(0,'#fff')
      g.addColorStop(.61,'#2551a4')
      g.addColorStop(.97,'#040518')
      g.addColorStop(1,'#9dbdff')
      c.fillStyle=g
      c.beginPath()
      c.arc(0,0,100,0,Math.PI*2)
      c.fill()
      c.shadowBlur=0
      if (planet) c.drawImage(planet.canvas,-100,-100,200,200)
    }
    if (red) {
      c.globalAlpha=red
      if (gel) c.drawImage(gel,-120,-120,240,240)
      else {
        c.fillStyle='#6d0b0c'
        c.beginPath()
        c.arc(0,0,98,0,Math.PI*2)
        c.fill()
      }
    }
    c.restore()
  }
}
