// The same edition, horizon and speaking portrait for browsers without
// WebGL. Reuse two tiny prints, rather than drawing hundreds of rigs.
import { slab, studio } from './blood.js'
import { flakes } from './fracture.js'

const { PI } = Math

export function scenery(canvas) {
  const c = canvas.getContext('2d')
  const pic = (size = 352) => {
    const plate = document.createElement('canvas')
    plate.width = plate.height = size
    return plate.getContext('2d')
  }
  const living = pic(), quiet = pic(), bud = pic(72), seed = pic(72)
  function stamp(ctx, a, draw) {
    ctx.setTransform(1,0,0,1,0,0)
    ctx.clearRect(0,0,352,352)
    ctx.setTransform(1.42,0,0,1.42,176,176)
    draw(ctx,{ ...a,x:0,y:0,r:100 })
  }
  const faces = [living,quiet,bud,seed]
  function person(x,y,d,index) {
    c.drawImage(faces[index].canvas,x-d,y-d,2*d,2*d)
  }
  function dawn(x,y,r,colors) {
    const g = c.createRadialGradient(x,y,0,x,y,r)
    colors.forEach((tone,j) => g.addColorStop(j/(colors.length-1),tone))
    c.fillStyle = g
    c.beginPath()
    c.arc(x,y,r,0,2*PI)
    c.fill()
  }
  const portrait = pic(154), rock = pic(154)
  const vignette = portrait.createRadialGradient(77,77,43,77,77,69)
  vignette.addColorStop(0,'#000')
  vignette.addColorStop(1,'#0000')
  function relief(ctx,source) {
    ctx.clearRect(0,0,154,154)
    ctx.drawImage(source.canvas,0,0,154,154)
    ctx.globalCompositeOperation = 'destination-in'
    ctx.fillStyle = vignette
    ctx.fillRect(0,0,154,154)
    ctx.globalCompositeOperation = 'source-over'
  }
  const petals = ['#ffc32f','#dc392e','#ac1952'].map((tone,i) => {
    const p = pic(96)
    p.translate(48,48)
    const g = p.createRadialGradient(0,0,10,0,0,46)
    for (const [u,v] of [[0,'#471126'],[.48,tone],[1,'#ffe188']]) g.addColorStop(u,v)
    p.fillStyle = g
    p.strokeStyle = '#83112473'
    for (let j=0;j<8+i;j++) {
      p.rotate(2*PI/(8+i))
      p.beginPath()
      p.ellipse(0,-23,13,23,0,0,PI*2)
      p.fill()
      p.stroke()
    }
    return p.canvas
  })
  const frame = slab(Float64Array,107), cards = slab(Float64Array,81*9)
  const ripples = slab(Float64Array,128*6), plants = slab(Float64Array,1+620*12)
  const shades = ['#7c3656','#452043','#1e1434']
  const backs = ['#682322','#9b261a','#471723']
  let terrain

  // Cache the local silhouettes and banks as Canvas paths. The temporary
  // coordinate stream can go away as soon as the paths have been built.
  function layout(w,h,narrow) {
    const count = studio.hex_set_ridges(0,0,0,0,0,0,0,0,w,h,narrow)
    const peaks = slab(Float64Array,count*9)
    const shapes = slab(Float64Array,2*153*2+count*(163*2+42*6))
    const banks = [], cliffs = [], edges = []
    try {
      studio.hex_set_ridges(peaks.ptr,peaks.len,shapes.ptr,shapes.len,
        ripples.ptr,ripples.len,plants.ptr,plants.len,w,h,narrow)
      const s = shapes.data
      let k = 0
      for (const x of [0,w]) {
        const bank = new Path2D()
        bank.moveTo(x,ripples.data[1])
        for (let i=0;i<153;i++,k+=2) bank.lineTo(s[k],s[k+1])
        bank.lineTo(x,h)
        banks.push(bank)
      }
      for (let j=0;j<count;j++) {
        const cliff = new Path2D(), edge = new Path2D()
        cliff.moveTo(-3.9,9)
        for (let i=0;i<163;i++,k+=2) cliff.lineTo(s[k],s[k+1])
        cliff.lineTo(3.9,9)
        for (let i=0;i<42;i++,k+=6) {
          edge.moveTo(s[k],s[k+1])
          edge.lineTo(s[k+2],s[k+3])
          edge.lineTo(s[k+4],s[k+5])
        }
        cliffs.push(cliff)
        edges.push(edge)
      }
      return { w,h,narrow,peaks,banks,cliffs,edges }
    } finally {
      shapes.free()
    }
  }

  function valley(f,w,h,p) {
    const { peaks, banks, cliffs, edges } = terrain
    const a = peaks.data, shore = p[9]
    if (f.rock) { relief(portrait,living); relief(rock,quiet) }
    for (let i=0;i<cliffs.length;i++) {
      const k = i*9
      c.save()
      c.translate(a[k+6],a[k+3])
      c.scale(a[k+7],a[k+4])
      c.clip(cliffs[i])
      const shade = c.createLinearGradient(-1,-.67,1.8,-1.43)
      shade.addColorStop(0,shades[a[k]])
      shade.addColorStop(.67,'#592040')
      shade.addColorStop(.681,'#f18857')
      shade.addColorStop(1,'#662948')
      c.fillStyle = shade
      c.fillRect(-4,-3,8,12)
      if (f.rock) {
        const print = a[k+8] ? portrait : rock
        const d = p[10]
        c.drawImage(print.canvas,-d,-d,2*d,2*d)
      }
      c.fillStyle = '#ffc17242'
      c.fill(edges[i])
      const veil = c.createLinearGradient(0,-.9,0,1.85)
      veil.addColorStop(0,'#fb6c2c16')
      veil.addColorStop(.66,'#a04e5037')
      veil.addColorStop(1,'#f86722ce')
      c.fillStyle = veil
      c.fillRect(-4,-3,8,12)
      c.restore()
    }
    const water = c.createLinearGradient(0,shore,0,h)
    water.addColorStop(0,'#ff7837')
    water.addColorStop(.43,'#b8203b')
    water.addColorStop(1,'#220b27')
    c.fillStyle = water
    c.fillRect(0,shore,w,h-shore)
    c.fillStyle = '#ffdb7ca3'
    const s = ripples.data
    for (let i=0;i<s.length;i+=6) c.fillRect(s[i],s[i+1],s[i+2],s[i+3])
    const grass = c.createLinearGradient(0,shore,0,h)
    grass.addColorStop(0,'#bc4242')
    grass.addColorStop(.4,'#5d1631')
    grass.addColorStop(1,'#15172b')
    for (const bank of banks) {
      c.fillStyle = grass
      c.fill(bank)
    }
    const b = plants.data
    for (let i=1;i<p[11];i+=12) {
      const y = b[i+2], d = b[i+6], px = b[i+7]
      c.strokeStyle = '#383627'
      c.lineWidth = b[i+9]
      c.beginPath()
      c.moveTo(b[i+1],b[i+8])
      c.lineTo(px,y)
      c.stroke()
      c.drawImage(petals[b[i+5]],px-d,y-d,d*2,d*2)
      person(px,y,b[i+10],b[i+11])
    }
  }

  function tile(card,w,h,p) {
    c.globalAlpha = p[1]
    c.fillStyle = '#0c081e'
    c.fillRect(0,0,w,h)
    const a = cards.data
    for (let i=0;i<p[0];i+=9) {
      if (!a[i+4]) c.drawImage(card,a[i],a[i+1],a[i+2],a[i+3])
      else {
        c.fillStyle = backs[a[i+4]-1]
        c.fillRect(a[i],a[i+1],a[i+2],a[i+3])
        person(a[i+5],a[i+6],a[i+7],a[i+8])
      }
    }
  }

  return (f,draw) => {
    if (!f.face) return
    const { width:w,height:h } = canvas
    const {x,y,narrow} = f
    if (!w || !h) return
    c.save()
    stamp(living,f.face,draw)
    if (f.rock) stamp(quiet,{...f.face,gx:0,gy:-.3,open:.051,smile:0},draw)
    // Tiny faces in the last rows can share a prefiltered print.
    if (f.grid || f.field) {
      bud.clearRect(0,0,72,72)
      bud.drawImage(living.canvas,0,0,72,72)
      seed.clearRect(0,0,72,72)
      seed.drawImage(quiet.canvas,0,0,72,72)
    }
    if (f.day && (!terrain || terrain.w!==w || terrain.h!==h || terrain.narrow!==narrow)) {
      terrain?.peaks.free()
      terrain = layout(w,h,narrow)
    }
    const peaks = terrain?.peaks
    studio.hex_set_scene(frame.ptr,frame.len,cards.ptr,cards.len,peaks?.ptr,peaks?.len,
      ripples.ptr,ripples.len,plants.ptr,plants.len,w,h,narrow,f.b,f.cells,f.grid,!!f.card,
      f.day,f.end,f.r,f.sun,f.flow,f.eye[0],f.rock,f.joy,f.field,f.focus,f.shell?.r,f.shell?.age)
    const p = frame.data
    if (p[0]) tile(f.card,w,h,p)
    if (f.day) {
      c.globalAlpha = p[2]
      const sky = c.createLinearGradient(0,0,0,h)
      for (const [a,color] of [[0,'#150e29'],[.24,'#80203e'],[.5,'#ff9f3e'],[.7,'#4d1325'],[1,'#0b0815']]) sky.addColorStop(a,color)
      c.fillStyle = sky
      c.fillRect(0,0,w,h)
      dawn(x,y,p[3],['#fff9d2','#ffc232','#fb490500'])
      c.save()
      c.translate(x,y)
      c.fillStyle = '#ffde755e'
      c.rotate(p[4])
      for (let j=0;j<83;j++) {
        c.rotate(p[22])
        c.beginPath()
        c.moveTo(p[18],p[19])
        c.lineTo(0,p[24+j])
        c.lineTo(p[20],p[21])
        c.fill()
      }
      c.restore()
      dawn(x,y,p[5],['#ffffee','#fff389'])
      c.save()
      c.globalAlpha = p[17]
      person(x,y,p[6],p[7])
      c.globalCompositeOperation = 'screen'
      dawn(x,y,p[8],['#5b121e','#e73306aa','#ffcc48'])
      c.restore()
      valley(f,w,h,p)
      if (f.focus) {
        c.globalAlpha = p[12]
        c.fillStyle = '#150919'
        c.fillRect(0,0,w,h)
      }
      const fog = narrow ? c.createLinearGradient(0,.36*h,0,.59*h) : c.createLinearGradient(w*.61,0,0,0)
      fog.addColorStop(0,'#10071600')
      fog.addColorStop(1,'#13071ba8')
      c.fillStyle = fog
      c.globalAlpha = p[2]
      c.fillRect(0,0,w,h)
      if (f.shell) {
        const { x,y } = f.shell
        c.globalAlpha = p[13]
        c.fillStyle = '#080820d7'
        c.fillRect(0,0,w,h)
        dawn(x,y,p[14],['#65f7f3','#28609a','#26023a00'])
        if (f.cracked) {
          c.globalAlpha = p[15]
          dawn(x,y,p[16],['#fff4ed','#ff8c20','#ff1b1b00'])
          stamp(living,f.shell.pose,draw)
          c.globalAlpha = 1
          flakes(c,living.canvas,f.shell)
        }
      }
    }
    c.restore()
  }
}
