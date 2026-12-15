import { slab, studio } from './blood.js'

// The screenshot's red thread escapes from Earth. Each strand is a
// tapered bicubic strip; the fragment sees a cylindrical cross-section,
// with a pulse travelling from the character to the actual DOM landmark.
const vertex = /* glsl */`#version 300 es
precision highp float;
layout(location=0) in vec4 ends;
layout(location=1) in vec4 controls;
layout(location=2) in vec4 stem;
layout(location=3) in vec4 pressure;
uniform vec2 stage;
uniform vec4 tick;
uniform vec4 label;
uniform vec4 nav;
uniform vec4 wordmark;
uniform vec4 consoleBox;
uniform bool eyes;
uniform vec4 stageLight;
uniform vec4 hear;
uniform float cycle;
out vec4 silk;
out vec4 signal;
out vec2 heading;

float space(vec2 p, vec4 ink) {
  vec2 d = abs(p-ink.xy)-ink.zw;
  float mask = smoothstep(-6.,56.,max(d.x,d.y));
  return .091+.909*mask;
}

void main() {
  float side = (gl_VertexID & 1)==0 ? -1. : 1.;
  float x = float(gl_VertexID >> 1)/72.;
  float grow = stem.z;
  vec2 a=ends.xy, b=controls.xy, c=controls.zw, d=ends.zw;
  // Slots are compacted as the first forks appear. The follicle's
  // seed, not the changing instance number, owns each eye.
  float order = fract(stem.w*15.37);
  float mature = 0.;
  if (eyes) {
    float row = float(gl_VertexID/6);
    float span=max(1.,length(d-a));
    float mm=(63.+42.*order+row*(28.+16.*row)+16.*sin(29.*order+row))*stageLight.z;
    x = min(1.,mm/max(1.,grow*span));
    mature = smoothstep(.0,.164,grow-mm/span);
  }
  float u = grow*x, v = 1.-u;
  vec2 t = v*v*(b-a) + 2.*u*v*(c-b) + u*u*(d-c);
  vec2 dir = normalize(t+vec2(.001));
  vec2 y = vec2(-dir.y,dir.x);
  vec2 p = a*v*v*v+3.*v*u*(b*v+c*u)+d*u*u*u;
  float now = tick.x, pulse = tick.z;
  float seed = stem.w;
  float ripple = sin(18.*u-1.25*now+7.*seed)+.54*sin(30.*u+1.63*now+seed);
  float reach = sin(3.14159265*u);
  p += y * ripple * pressure.z * (reach+.26*(1.-grow));
  // Same parameterisation as the blood supply. Every new socket
  // grows *on* a live branch. A pulse has to get there before it opens.
  if (eyes) {
    float orbit = length(p-stageLight.xy)/stageLight.z;
    float next = .077+max(0.,orbit-108.)*.00228+.135*order;
    float wake = smoothstep(next-.12,next+.082,stageLight.w);
    float cold = 1.-.59*smoothstep(125.,418.,orbit);
    float gaze = min(space(p,label),space(p,nav));
    gaze *= min(space(p,wordmark),space(p,consoleBox));
    gaze *= smoothstep(109.,131.,orbit)*cold;
    float alive = mature*smoothstep(.094,.906,gaze)*smoothstep(.01,.74,wake);
    float large = smoothstep(1.41,2.15,stem.x/stageLight.z);
    float r = (2.71+2.26*large+4.72*order*order)*cold*stageLight.z;
    float ring = .5+.5*cos(1.79*tick.y-orbit*.031);
    float lid = .23+.77*wake;
    float open = lid*(1.-.913*exp(-pow(abs(cycle-.341-.17*order)*29.,2.)));
    r *= (.42+.58*wake)*(.944+.136*ring+.096*hear.z);
    int j = gl_VertexID%6;
    int i = j<3 ? j : (j==5 ? 3 : 5-j);
    vec2 uv = vec2(i & 1,i >> 1)*2.-1.;
    vec2 local = 1.63*uv;
    vec2 to = hear.xy-p;
    vec2 eye = mix(-dir,to/max(34.,length(to)),hear.w);
    vec2 glint = vec2(dot(dir,eye),dot(y,eye));
    vec2 screen = p+r*(dir*local.x+y*local.y);
    silk = vec4(local,open,.88/max(.5,r));
    signal = vec4(alive,large,ring,order);
    heading = glint;
    gl_Position = vec4((screen/stage-.5)*vec2(2.,-2.),0.,1.);
    return;
  }
  float life = fract(tick.y*.15915494-.94*u+.161*seed);
  float swell = exp(-pow(abs(life-.29)*9.,2.));
  float tube = mix(stem.x,stem.y,pow(u,.614));
  float fluting = .093*sin(31.*u+seed*17.)+.154*sin(12.*u-7.*seed)+.04*sin(73.*u+16.*seed);
  float catchLight = smoothstep(.921,1.,u);
  tube *= (1.+fluting+.357*swell+.077*pulse+.31*catchLight);
  tube *= mix(pow(1.-x,.62),1.,smoothstep(.81,1.,grow));
  tube = max(.168,tube);
  // Two pixels outside the core are reserved for the wet hair-light.
  float edge = (tube*1.64+1.8)/tube;
  p += y*(side*edge*tube);
  silk = vec4(side*edge, u, tube, swell);
  float shade = min(space(p,label),space(p,nav));
  shade *= min(space(p,wordmark),space(p,consoleBox));
  signal = vec4(pressure.x*shade, pressure.y, pressure.w, seed);
  heading = y;
  gl_Position = vec4((p/stage-.5)*vec2(2.,-2.),0.,1.);
}`

const fragment = /* glsl */`#version 300 es
precision highp float;
in vec4 silk;
in vec4 signal;
in vec2 heading;
uniform highp sampler2D tissue;
uniform vec4 tick;
out vec4 pixel;
uniform bool eyes;
float sq(float x){return x*x;}
// A tiny cornea, not a drawn pupil. Keep the wet lower lid and
// pinpoint of the key light even when it is only six pixels across.
vec4 cornea() {
  vec2 p = silk.xy;
  float open = silk.z, px = silk.w;
  float r = length(p);
  float z = sqrt(max(.001,1.-r*r));
  float a = (1.-.69*p.x*p.x-.27*sq(sq(p.x)));
  float turn = p.x*(signal.w-.5)*.166;
  float cut = abs(p.y+turn+.01)-open*.872*a;
  float mask = 1.-smoothstep(-px,px,cut);
  vec2 uv = p-heading*.269;
  float d = length(uv);
  // These eyes range from three to twenty pixels. Keep the limbus and
  // the tear line; let the fine muscle dissolve before it can shimmer.
  float seed = signal.w, focus = 1.-smoothstep(.084,.336,px);
  float pupil = .167+.131*(1.-signal.z)+.034*(seed-.5);
  float theta = atan(uv.y,uv.x);
  float fibre = .5+.5*sin(theta*13.+17.*d+.68*cos(theta*7.+seed));
  float honey = .633-.33*cos(13.*d-1.3)+.213*(fibre-.5)*focus;
  vec3 copper = mix(vec3(.619,.112,.038),vec3(.982,.511,.097),seed);
  vec3 iris = mix(vec3(.032,.008,.016),copper,honey);
  iris += vec3(.283,.179,.091)*exp(-sq((d-pupil-.051)/.075));
  iris *= 1.-.91*smoothstep(.369,.549,d);
  iris = mix(vec3(.009,.005,.011),iris,smoothstep(pupil-.43*px,pupil+.43*px,d));
  vec3 white = mix(vec3(.48,.014,.016),vec3(.982,.841,.711),z);
  float branch = sin(7.*theta+23.*d+seed*21.+sin(13.*d+theta));
  white.gb *= 1.-.33*focus*exp(-sq(branch/.216))*smoothstep(.623,.935,d);
  vec3 ball = mix(iris,white,smoothstep(.491-.42*px,.539+.44*px,d));
  ball *= .368+.734*z;
  ball *= 1.-.702*exp(-sq((cut+.018)/.178));
  vec2 key = uv+vec2(.203,.147);
  float glint = exp(-sq(length(key*vec2(.79,1.29))/(.106+.324*px)));
  ball += 1.61*vec3(1.,.946,.843)*glint;
  ball += vec3(.311,.527,.758)*exp(-sq((d-.417)/(.032+.27*px)))*smoothstep(.17,.46,uv.y);
  ball += vec3(.339,.368,.679)*exp(-sq((key.y+.181+.267*key.x)/.142))*(1.-smoothstep(.18,.531,d));
  float red = .092+.39*exp(-sq((r-.959)/.226));
  vec3 lid = vec3(red,.005,.008)*(.683-.239*p.x);
  lid += vec3(.267,.163,.177)*exp(-sq((r-.927)/(.046+.19*px)))*smoothstep(.47,.83,p.x);
  vec3 c = mix(lid,ball,mask);
  c += vec3(.597,.194,.138)*exp(-sq((cut-.078)/(.036+.28*px)))*smoothstep(.123,.472,p.y);
  float edge = 1.-smoothstep(.98,1.477,r);
  float alpha = edge*signal.x;
  c *= (.48+.46*signal.y+.13*signal.z);
  c += vec3(.255,.014,.013)*exp(-r*r*.9)*signal.z;
  return vec4(c*alpha,alpha);
}

void main() {
  if (eyes) {
    if (signal.x < .016) discard;
    pixel = cornea();
    return;
  }
  // Pigment follows the length of a fibre. The film around it catches
  // two long cards and a moving caustic just beneath the surface.
  float x=silk.x, u=silk.y, w=silk.z, beat=silk.w;
  float a=abs(x);
  float px=1./max(.8,w);
  float mask=(1.-smoothstep(1.-.677*px,1.+.677*px,a))*min(1.,1.7*w);
  float key=dot(heading,vec2(-.572,-.821));
  float side=dot(heading,vec2(-.9,.435));
  float z=sqrt(max(0.,1.-x*x));
  float time=tick.x;
  float seed=signal.w;
  float theta=asin(clamp(x,-1.,1.));
  float twist=theta+.163*sin(u*12.+seed*41.-time*.69)+u*1.31;
  float thin=smoothstep(2.,8.,w);
  float wire=twist*14.+.54*sin(29.*u+twist*6.+seed);
  float strand=sin(wire)*thin;
  float pearl=cos(2.82*wire+.71*strand)*smoothstep(9.,17.,w);
  float wall=exp(-sq((a-.817)*11.));
  // Refract a second fibre through this one. The connective tissue
  // shader and the roots share the Blood height and normal atlas.
  vec2 coord=vec2(.092*theta+.157*seed,u*1.37+.923*seed);
  vec4 grain=texture(tissue,coord+vec2(0.,-.014*time));
  vec4 vein=texture(tissue,1.9*coord+.126*grain.ba);
  float curl=thin*(.086*(grain.b-.5)+.051*(vein.a-.5));
  float under=theta+.536*sin(11.*u+seed*21.)+.134*(grain.r-.5);
  float capillary=exp(-sq(under*(14.+6.*grain.g)))*thin;
  float floss=exp(-sq((cos(wire*.47+1.98*grain.r)-.841)*12.))*thin;
  float ridge=.023*strand+.018*pearl+.047*sin(u*39.+twist*3.1)+curl;
  float crown=theta+ridge;
  float sky=max(0.,.67*z+.743*x*key);
  float sheet=exp(-sq((crown-.56*key)*5.4));
  float dew=exp(-sq((crown-.572*key+.066)*18.));
  float foil=exp(-sq((crown+.792*side+.164)*13.));
  float edge=exp(-sq((a-.925)*31.))*thin;
  float marrow=exp(-sq((x+.291*sin(u*9.-time*.38+seed*8.))*3.1));
  float red=signal.y;
  float fire=beat*signal.z*(.612+.388*tick.z);
  vec3 root=mix(vec3(.069,.009,.054),vec3(.23,.012,.033),red);
  vec3 resin=mix(vec3(.497,.014,.064),vec3(.97,.137,.024),red);
  vec3 hot=mix(vec3(1.,.116,.033),vec3(1.,.614,.217),marrow);
  vec3 gel=mix(root,resin,(.14+.639*sky+.161*strand+.051*pearl)*z);
  gel*=.53+.28*z+.157*cos(wire*.47)*thin+.263*grain.r;
  gel+=vec3(.474,.089,.116)*thin*(.236*floss+.077*grain.g);
  gel+=vec3(.097,.052,.21)*capillary*(.36+.416*sky);
  gel*=1.-.371*capillary;
  gel+=resin*wall*(.25+.31*fire);
  gel+=vec3(.263,.043,.089)*marrow*z;
  gel+=hot*fire*(.29+.658*marrow+.29*wall);
  gel+=vec3(.987,.584,.461)*sheet*(.107+.416*sky*sky);
  gel+=vec3(1.,.91,.744)*dew*thin*(.131+.63*sky+.027*pearl)*(.337+1.267*vein.r);
  gel+=vec3(1.,.851,.649)*thin*sheet*pow(max(0.,grain.g),4.)*.57;
  gel+=vec3(.337,.511,.971)*(foil*(.136+.29*side*side)+edge*.61);
  float glow=exp(-2.88*sq(a-1.))*smoothstep(.953,1.16,a)*(.081+.36*fire);
  float shadow=exp(-3.3*sq(a-.79))*(.26-.14*x*key);
  float alpha=mask+(1.-mask)*(shadow+glow);
  pixel=vec4(gel*mask+resin*glow,alpha)*signal.x;
}`

const stride = 16, capacity = 160
// A render consumes this scratch synchronously. Keep it across WebGL
// context restores; a new program doesn't need another heap allocation.
let buffers, paper
function network(canvas, draw, software=false) {
  const { points, uniforms, heads, targets } = buffers ??= {
    points:slab(Float32Array,capacity*stride), uniforms:slab(Float64Array,14),
    heads:slab(Float64Array,capacity*3), targets:slab(Float64Array,capacity*5),
  }
  const ink = software ? (paper ??= slab(Float64Array,capacity*18)) : null
  return (state, camera, ties, quiet) => {
    const { people, earth, light, mine, graft, voice } = state
    const { pointer, beat, t, pulse, hush, after } = light
    const { x, y, d } = camera
    const src = heads.data, dst = targets.data
    for (let i=0;i<people.length;i++) {
      const a = people[i]
      src[i*3] = a.x
      src[i*3+1] = a.y
      src[i*3+2] = a.cord
    }
    for (let i=0;i<ties.length;i++) dst.set(ties[i],i*5)
    const count = studio.hex_set_network(points.ptr,points.len,uniforms.ptr,uniforms.len,
      ink?.ptr,ink?.len,heads.ptr,people.length*3,targets.ptr,ties.length*5,
      canvas.width,canvas.height,x,y,d,earth.x,earth.y,earth.r,graft,mine,voice,
      t,beat,pulse,hush,after,pointer?.x,pointer?.y)
    if (count) draw((ink ?? points).data,count,uniforms.data,quiet)
  }
}

export function nerves(g, compile) {
  const { p, u } = compile(g,vertex,fragment)
  const vao = g.createVertexArray(), vbo = g.createBuffer()
  g.bindVertexArray(vao)
  g.bindBuffer(g.ARRAY_BUFFER,vbo)
  g.bufferData(g.ARRAY_BUFFER,capacity*stride*4,g.DYNAMIC_DRAW)
  for (let i=0; i<4; i++) {
    g.enableVertexAttribArray(i)
    g.vertexAttribPointer(i,4,g.FLOAT,false,stride*4,i*16)
    g.vertexAttribDivisor(i,1)
  }
  g.bindVertexArray(null)
  return network(g.canvas,(points,count,v,quiet)=>{
    g.useProgram(p)
    g.bindVertexArray(vao)
    g.bindBuffer(g.ARRAY_BUFFER,vbo)
    g.bufferSubData(g.ARRAY_BUFFER,0,points,0,count*stride)
    g.uniform2f(u.stage,g.canvas.width,g.canvas.height)
    if (quiet) {
      g.uniform4fv(u.label,quiet[0])
      g.uniform4fv(u.nav,quiet[1])
      g.uniform4fv(u.wordmark,quiet[2])
      g.uniform4fv(u.consoleBox,quiet[3])
    }
    g.uniform4f(u.tick,v[0],v[1],v[2],v[3])
    g.uniform1i(u.eyes,0)
    g.drawArraysInstanced(g.TRIANGLE_STRIP,0,146,count)
    if (v[13]) {
      g.uniform4f(u.stageLight,v[4],v[5],v[6],v[7])
      g.uniform4f(u.hear,v[8],v[9],v[10],v[11])
      g.uniform1f(u.cycle,v[12])
      g.uniform1i(u.eyes,1)
      g.drawArraysInstanced(g.TRIANGLES,0,30,v[13])
    }
    g.bindVertexArray(null)
  })
}

export function threads(c) {
  return network(c.canvas,(p,count,v,quiet)=>{
    c.save()
    c.lineCap='round'
    for (let i=0;i<count*18;i+=18) {
      c.globalAlpha=p[i+10]
      c.beginPath()
      c.moveTo(p[i],p[i+1])
      c.bezierCurveTo(p[i+2],p[i+3],p[i+4],p[i+5],p[i+6],p[i+7])
      c.lineWidth=p[i+8]
      c.strokeStyle=p[i+11]?'#72131a':'#450b23'
      c.stroke()
      c.lineWidth=p[i+9]
      c.strokeStyle='#ff8867a6'
      c.stroke()
      if (!p[i+14]) continue
      c.globalAlpha=v[7]
      c.beginPath()
      c.arc(p[i+12],p[i+13],p[i+14],0,2*Math.PI)
      c.fillStyle='#ffd2a1'
      c.fill()
      c.beginPath()
      c.arc(p[i+15],p[i+16],p[i+17],0,2*Math.PI)
      c.fillStyle='#370000'
      c.fill()
    }
    // Leave a little light under the controls without a rectangular cut.
    c.globalAlpha=1
    c.globalCompositeOperation='destination-out'
    for (const [x,y,w,h] of quiet) {
      if (!w || !h) continue
      c.save()
      c.translate(x,y)
      c.scale(w,h)
      const shade=c.createRadialGradient(0,0,.87,0,0,1.574)
      shade.addColorStop(0,'#000e')
      shade.addColorStop(1,'#0000')
      c.fillStyle=shade
      c.fillRect(-2,-2,4,4)
      c.restore()
    }
    c.restore()
  },true)
}
