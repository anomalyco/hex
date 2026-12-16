// The 1997 mirror uses the same head, on a deliberately tiny backing
// store, with an ordered screen and the 216 browser-safe colours.
import { reduced } from './motion.js'
import { sound } from './audio.js'
import { slab, studio } from './blood.js'
import { surface } from './surface.js'

export const webSafe = /* glsl */`
uniform float modem;
vec3 indexed(vec3 color) {
  ivec2 p = ivec2(gl_FragCoord.xy);
  // GIF interlace order: 0,8,16...; 4,12,20...; then evens and odds.
  int y = p.y & 7;
  float gate = (y & 1)!=0 ? .647 : (y & 2)!=0 ? .375 : y==4 ? .218 : .028;
  if (modem<gate+.146*sat(.5+.43*q.y)) discard;
  const float b[16] = float[16](0.,8.,2.,10.,12.,4.,14.,6.,3.,11.,1.,9.,15.,7.,13.,5.);
  float threshold = (b[(p.y&3)*4+(p.x&3)]+.5)/16.;
  return floor(clamp(color,0.,1.)*5.+threshold)*.2;
}
`

// Two hexagonal gold rails in perspective. On the way past each
// corner you catch a glint from the joint, then its mirrored underside.
export const ring = surface + webSafe + /* glsl */`
uniform vec4 orbit;
void main() {
  vec2 p = rot(-orbit.y)*(q-vec2(0.,.256*(1.-orbit.z)));
  float best = 8., side = 0., lane = 0., bead = 0., phase = 0.;
  vec2 delta = vec2(0.);
  for (int i=0; i<6; i++) {
    float t = orbit.x+float(i)*pi/3.;
    vec2 a = vec2(cos(t),sin(t))*vec2(1.,orbit.z);
    vec2 b = rot(pi/3.)*vec2(a.x,a.y/orbit.z)*vec2(1.,orbit.z);
    vec2 d = b-a;
    for (int j=0; j<2; j++) {
      float scale = j==0 ? 1.634 : 1.314;
      float f = sat(dot(p/scale-a,d)/dot2(d));
      vec2 knot = mix(a,b,f);
      if (knot.y*orbit.w<0.) continue;
      vec2 h = p-knot*scale;
      float k = length(h)/(j==0 ? .058 : .035);
      if (k<best) {
        best=k;
        delta=h;
        lane=float(j);
        side=knot.y;
        bead=bell(27.*min(f,1.-f));
        phase=t+f*.8;
      }
    }
  }
  if (best>1.41) discard;
  float z = sqrt(sat(1.-sq(best)));
  vec3 n = normalize(vec3(delta/(lane==0. ? .058 : .035),z));
  float key = sat(dot(n,vec3(-.35,-.63,.685)));
  float fire = pow(sat(dot(n,vec3(-.12,-.439,.893))),7.);
  float flick = .5+.5*cos(17.*phase+4.*modem);
  vec3 col = mix(vec3(.467,.132,.0),vec3(1.,.835,.071),key);
  col *= .84+.27*flick;
  col += vec3(.32,.391,.044)*bell((n.y-.667)*4.);
  col += vec3(.97,.872,.625)*(fire+.73*bead);
  col *= 1.-.35*step(side,0.);
  float alpha = fall(.831,1.321,best);
  pixel=vec4(indexed(col)*alpha,alpha);
}`

const colors = ['#ffccff','#0099ff','#ffffcc','#6666ff','#ccffff']
function checker(w,h,x,y,d,dx,dy) {
  const tile = document.createElement('canvas')
  tile.width = w
  tile.height = h
  const c = tile.getContext('2d')
  const print = c.createImageData(w,h)
  const capacity = 1+(w*h>>>8)
  const stars = slab(Float64Array,capacity*7)
  const ink = slab(Uint8Array,print.data.length), dots = slab(Float64Array,1+capacity*4)
  try {
    const count = studio.hex_set_checker(ink.ptr,ink.len,dots.ptr,dots.len,stars.ptr,stars.len,w,h,x,y,d,dx,dy)
    print.data.set(ink.data)
    c.putImageData(print,0,0)
    const p = dots.data
    for (let i=1;i<p[0];i+=4) {
      c.fillStyle = colors[p[i+2]]
      c.globalAlpha = p[i+3]
      c.fillRect(p[i],p[i+1],1,1)
    }
    return { tile, stars, count, w,h,x,y,d,dx,dy }
  } finally {
    ink.free()
    dots.free()
  }
}

function exchange(dial) {
  const c = dial.firstElementChild.getContext('2d')
  function box(fill,x,y,w,h) {
    c.fillStyle = fill
    c.fillRect(x,y,w,h)
  }
  let last, hook, active
  return f => {
    const busy = f[16], count = f[14], lift = f[15]
    if (last === count && hook === lift && active === busy) return
    last = count
    hook = lift
    active = busy
    box('#444',0,0,124,51)
    box('#fff',0,0,123,50)
    box('#858585',2,2,121,48)
    box('#ccc',2,2,119,46)
    box('#fff',6,5,111,20)
    box('#555',6,5,110,19)
    box('#021005',7,6,108,17)
    for (let j=0; j<10; j++) {
      const x = 9+j*11-(j>0?1:0)
      box('#152915',x-1,7,9,15)
      const d = f[18+j]
      for (let row=0; row<5; row++) for (let col=0; col<3; col++) {
        const on = d & 1 << (14-row*3-col)
        box(on ? '#7fff2b':'#223e24',x+2*col,8+3*row,2,2)
      }
    }
    // A red rotary handset. The hook bounces free during a call.
    box('#570000',10,40,15,3)
    box('#900',11,35,13,6)
    box('#f33',12,34,11,6)
    box('#ffe',15,36,5,4)
    box('#700',17,37,2,2)
    box('#600',9,30-lift,17,3)
    box('#ff1818',10,29-lift,15,3)
    box('#ff8773',11,29-lift,11,1)
    for (const x of [9,21]) {
      box('#700',x,31-lift,5,3)
      box('#ff2020',x,31-lift,4,2)
    }
    c.font = 'bold 14px "Times New Roman",serif'
    c.fillStyle = busy ? '#6e117e' : '#0000d9'
    const label = busy ? 'Calling…' : 'Call everyone'
    if (dial.getAttribute('aria-label')!==label) dial.setAttribute('aria-label',label)
    c.fillText(label,30,41)
    c.fillRect(30,42,c.measureText(label).width,1)
  }
}

let bounds
export function aperture(root,x,y,d) {
  const rect = s => root.querySelector(s)?.getBoundingClientRect()
  const intro = rect('.intro'), nav = rect('.top'), page = root.getBoundingClientRect()
  bounds ??= slab(Float64Array,4)
  studio.hex_set_aperture(bounds.ptr,bounds.len,x,y,d,page.left,page.right,
    intro.top,intro.right,nav.top,nav.height,rect('.retro-strip')?.top,rect('.download-row')?.right)
  const [dx,dy,resting,full] = bounds.data
  return { dx,dy,resting,full }
}

export function homepage(canvas,dial,request) {
  const c = canvas.getContext('2d')
  const display = exchange(dial)
  const frame = slab(Float64Array,31), heads = slab(Float64Array,6*13)
  const rails = slab(Float64Array,2*6*5), score = slab(Float64Array,22)
  frame.data.fill(0)
  let plate
  function hangup() {
    studio.hex_set_hook(frame.ptr,frame.len,score.ptr,score.len,0,0,0)
  }
  function pickup() {
    sound.silence()
    sound.unlock()
    sound.hit('modem',0,.96,1,-.41,.4,0)
    studio.hex_set_hook(frame.ptr,frame.len,score.ptr,score.len,1,performance.now(),reduced.matches)
    for (let i=0;i<18;i+=3) {
      const a = score.data
      sound.answer(a[i],a[i+1],a[i+2])
    }
    const a = score.data
    sound.hit('lock',a[18],a[19],a[20],a[21])
    request()
  }
  function paint(p,t,{x,y,d},now,{dx,dy,resting,full}) {
    const { width:w, height:h } = canvas
    if (!plate || plate.w!==w || plate.h!==h || plate.x!==x || plate.y!==y ||
        plate.d!==d || plate.dx!==dx || plate.dy!==dy) {
      plate?.stars.free()
      plate = checker(w,h,x,y,d,dx,dy)
    }
    const { hero:a, people } = p
    const f = frame.data, v = heads.data
    f[3] = a.browR
    f[4] = a.smile
    f[5] = a.open
    f[6] = a.turn
    f[7] = a.gx
    f[8] = a.gy
    for (let i=0;i<people.length;i++) {
      const b = people[i], k = i*13
      v[k+9] = b.open
      v[k+10] = b.round
      v[k+11] = b.browL
    }
    studio.hex_set_retro(frame.ptr,frame.len,heads.ptr,people.length*13,rails.ptr,rails.len,
      plate.stars.ptr,plate.count*7,t,now,reduced.matches,p.friends,dx,dy,resting,full)
    a.x = f[0]; a.y = f[1]; a.r = f[2]
    a.browR = f[3]; a.smile = f[4]; a.open = f[5]
    a.turn = f[6]; a.gx = f[7]; a.gy = f[8]
    const orbit = p.orbit ??= []
    orbit[0] = f[9]; orbit[1] = f[10]; orbit[2] = f[11]
    p.light.modem = f[12]
    for (let i=0;i<people.length;i++) {
      const b = people[i], k = i*13
      b.x = v[k]; b.y = v[k+1]; b.r = v[k+2]; b.opacity = v[k+3]
      b.gx = v[k+4]; b.gy = v[k+5]; b.roll = v[k+6]; b.front = !!v[k+7]
      b.song = v[k+8]; b.open = v[k+9]; b.round = v[k+10]; b.browL = v[k+11]
    }
    display(f)
    if (f[17]) request()
    c.globalAlpha = 1
    c.drawImage(plate.tile,0,0)
    const s = plate.stars.data
    for (let i=0;i<plate.count*7;i+=7) {
      const x = s[i], y = s[i+1], r = s[i+4]
      c.fillStyle = colors[s[i+2]]
      c.globalAlpha = s[i+5]
      c.fillRect(x-r,y,2*r+1,1)
      c.fillRect(x,y-r,1,2*r+1)
      c.fillStyle = '#fff'
      c.globalAlpha = s[i+6]
      c.fillRect(x,y,1,1)
    }
    c.globalAlpha = 1
  }
  function reflection(bodies,{y,d},a) {
    c.save()
    c.globalAlpha = .137
    c.globalCompositeOperation = 'lighter'
    c.translate(0,1.247*(y+frame.data[28]*d))
    c.scale(1,-.247)
    c.drawImage(bodies,0,0)
    c.restore()
  }
  function software({x,y,d},p,draw) {
    const rail = front => {
      const lines = rails.data
      for (let row=0;row<2;row++) {
        const r = row ? .804 : 1
        c.beginPath()
        for (let i=row*30;i<row*30+30;i+=5) {
          if (!!lines[i]!==front) continue
          c.moveTo(lines[i+1],lines[i+2])
          c.lineTo(lines[i+3],lines[i+4])
        }
        c.strokeStyle = '#995200'
        c.lineWidth = r*10
        c.stroke()
        c.strokeStyle = '#ffea61'
        c.lineWidth = r*5
        c.stroke()
      }
      for (let i=0;i<p.people.length;i++) {
        const b = p.people[i]
        if (b.front===front && heads.data[i*13+12]) draw(c,b)
      }
    }
    c.save()
    c.translate(x,y)
    c.scale(d,d)
    rail(false)
    draw(c,p.hero)
    rail(true)
    c.restore()
  }
  return { pickup, paint, software, reflection, hangup }
}
