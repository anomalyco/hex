// The two real lines are the mould. Render their glyphs at a fixed em,
// then allow surface tension to round each stroke of the letter.
import { slab } from './blood.js'
import { surface } from './surface.js'

const em = 228

export async function lettering(studio) {
  const module = await studio
  if (!module) return
  const labels = [...document.querySelectorAll('.title .final .line')].map(l => l.textContent)
  const font = `580 ${em}px "Inter Variable"`
  await document.fonts.load(font, labels.join(' '))
  const plate = document.createElement('canvas')
  const c = plate.getContext('2d',{ willReadFrequently:true })
  function style() {
    c.font = font
    c.textAlign = 'left'
    c.letterSpacing = -.065*em+'px'
    c.fillStyle = '#fff'
  }
  style()
  const widths = labels.map(s => c.measureText(s).width)
  const m = c.measureText('Hg'), dot = c.measureText('.')
  const lib = module.instance.exports
  const plateSize = slab(Float64Array,13,lib)
  lib.hex_studio_mould(plateSize.ptr,plateSize.len,em,widths[0],widths[1],
    m.fontBoundingBoxAscent,m.fontBoundingBoxDescent,dot.width,
    dot.actualBoundingBoxRight,dot.actualBoundingBoxLeft,dot.actualBoundingBoxDescent,dot.actualBoundingBoxAscent)
  const [width,height,row,pad,radius,y0,y1,xL,yL,rL,xR,yR,rR] = plateSize.data
  plateSize.free()
  const period = [[xL,yL,rL],[xR,yR,rR]]
  plate.width = width
  plate.height = height
  style()
  c.fillText(labels[0],pad,y0)
  c.fillText(labels[1],pad,y1)
  const data = c.getImageData(0,0,width,height)
  // The pressure solve gets its own memory. It can take a few display
  // frames; the first stroke must be available during that time.
  return new Promise((resolve, reject) => {
    const caster = new Worker(new URL('./lacquer.js', import.meta.url), { type:'module' })
    caster.onmessage = ({data}) => resolve({ width, height, widths, row, pad, period, pixels:data.pixels })
    caster.onerror = reject
    caster.postMessage({
      module:module.module, glyphs:data.data, size:width, height, radius,
    },[data.data.buffer])
  })
}

export const metal = surface + /* glsl */`
uniform sampler2D mould;
uniform sampler2D probe;
uniform vec4 sheet; // line, width fraction, backlight, sung accent
uniform vec4 ink;   // gaze x, merge, voice, gaze y
uniform vec4 period; // full stop in mould pixels, eyelid

uniform vec4 wake[6]; // finger in window pixels, age, pressure

// A moving annular crest with a shallower trough just behind it.
// Perturb both the outline and the reflection on the curved surface.
vec2 waves() {
  vec2 flow = vec2(0.);
  for (int i=0; i<6; i++) {
    vec4 tap = wake[i];
    if (tap.w<.001) continue;
    vec2 d = (gl_FragCoord.xy-tap.xy)*vec2(1.,-1.)/abs(box.w);
    float r = length(d);
    float age = tap.z;
    float pulse = smoothstep(0.,.052,age)*fall(.079,.743,age);
    float front = (r-.074-1.86*age)*7.94;
    float rise = bell(front)-.55*bell((front+1.89)*.87);
    flow += (d/(r+.052))*rise*pulse*tap.w;
  }
  return flow;
}
float relief(vec2 p) {
  vec2 z = textureLod(mould,p,1.2).gb;
  return z.x+z.y/256.;
}
float inkAt(vec2 p,float flow) {
  float raw = texture(mould,p).r;
  float bevel = textureLod(mould,p,2.632).r;
  float dx = max(.063,.54*fwidth(bevel));
  return mix(raw,smoothstep(.477-dx,.477+dx,bevel),flow*.94);
}

vec3 room(vec3 r, vec2 p, float heat) {
  // A long, cool ceiling, a line of black flags and a warm floor
  // with the voice passing through it. Reflections travel around
  // bends, instead of crossing counters like an image on a billboard.
  float space = material.y;
  float bend = .057*sin(p.x*8.+1.44*r.x+lamp.w*.73)+.182*r.x*r.x;
  float y = .661*r.y+.537*p.y+.074*r.x+.166+bend;
  float azimuth = .5+.472*r.x;
  float top = fall(-.376,.123,y);
  vec3 floor = mix(vec3(.168,.173,.206),vec3(.104,.129,.213),space);
  vec3 sky = mix(vec3(.137,.151,.215),vec3(.649,.781,.926),top);
  sky += vec3(.637,.672,.821)*bell((y+.289)*8.8);
  sky *= 1.-.75*bell((y+.073)*12.);
  sky += vec3(.317,.426,.734)*space*bell((y+.144)*19.);
  vec3 col = mix(sky,floor,smoothstep(.127,.182,y));
  float streak = smoothstep(.039,.129,y)*fall(.178,.228,y);
  vec4 echo = texture(probe,vec2(azimuth,.5));
  float copper = (.291+.092*heat)*(1.-space)+.26*sheet.z*echo.a;
  col += ivory*streak*(.78+.489*heat);
  col += vec3(1.,.568,.296)*copper*bell((y-.313+.428*(echo.g-.5)*sheet.z)*10.);
  col += vec3(.854,.887,.969)*bell((y-.569)*8.3)*(.42+.39*azimuth);
  col *= 1.-.58*bell((y-.732)*13.);
  col += vec3(.356,.378,.439)*bell((y-.934)*9.);
  float panel = fall(.064,.19,abs(r.x+.673))*fall(.08,.618,y);
  col += panel*vec3(.653,.731,.927);
  col += vec3(.432,.462,.517)*bell((r.x-.774)*18.);
  col += ice*.226*pow(sat(1.-abs(r.z)),3.);
  return col;
}

// The stops are little ball bearings. Eventually they can see.
vec3 pupil(vec3 col,vec2 p,float wet) {
  vec2 axis = mix(vec2(.47,-.15),.374*vec2(ink.x,ink.w),wet);
  float r = length(p);
  float aperture = smoothstep(.052,.864,wet)*(1.-.917*smoothstep(.51,1.,period.w));
  float lid = (abs(p.y-.08)-aperture*.873+.432*p.x*p.x);
  float see = smoothstep(.239,.739,wet)*fall(-.115,.029,lid);
  vec3 cornea = mix(vec3(.644,.261,.164),ivory,fall(.39,1.068,r));
  float d = length(p-axis);
  cornea = mix(cornea,vec3(.508,.177,.042),fall(.423,.512,d));
  cornea = mix(cornea,vec3(.009,.002,.004),fall(.257,.374,d));
  cornea += ivory*1.01*bell(length(p-axis+vec2(.107,.183))*7.);
  return mix(col,cornea,see);
}

void main() {
  vec2 v = .5+.5*q;
  float row = sheet.x, t = lamp.w;
  float x = v.x/max(.21,sheet.y);
  float live = ink.y;
  float front = material.x*1.728-.274-x-.126*row;
  float melt = smoothstep(-.22,.19,front);
  float surge = bell((front-.06)*6.2);
  float heat = .5+.5*sin(t*1.83+10.*x+q.y*2.);
  float pressure = live*(.011+.009*material.w);
  float turn = t*1.39+row*1.732+x*12.53;
  vec2 uv = v;
  vec2 wakeSlope = waves()*melt;
  uv -= .031*wakeSlope*vec2(abs(box.w)/box.z,1.);
  uv.x += .022*q.y*melt;
  // Reserve the counterspace between the p and the next ascender,
  // even on the two sung accents and at the head of the melt.
  uv.y += (.054-.063*row)*melt;
  float inside = smoothstep(.31,.784,(1.-2.*row)*q.y);
  float flow = (.011+.006*ink.z+pressure)*(1.-.614*inside);
  uv.y += melt*flow*(sin(turn+1.217*q.y)+.413*cos(turn*1.81+.39*q.y));
  uv.x += (.16*pressure+.0016*melt)*cos(19.*x+t*1.539+2.*q.y);
  uv.y -= .021*surge*(.787+.367*heat)*(1.-.21*inside);
  if (abs(uv.y-.5)>.498 || uv.x<.001 || uv.x>.999) discard;
  vec2 texel = 1./vec2(textureSize(mould,0));
  vec2 cap = (uv*vec2(1.,.5)/texel-period.xy)/period.z;
  uv.y = (uv.y+row)*.5;
  float mask = inkAt(uv,melt);
  vec2 off = texel*vec2(1.22,4.7)*melt;
  float body = max(inkAt(uv-off,melt),inkAt(uv-off*.58,melt));
  if (mask+body < .001) discard;
  vec2 x1 = vec2(texel.x,0)*1.84, y1 = vec2(0,texel.y)*1.84;
  vec2 slope = vec2(relief(uv+x1)-relief(uv-x1),relief(uv+y1)-relief(uv-y1));
  float h = relief(uv);
  float sheen = sin(19.*x+.77*t + 1.68*q.y);
  vec2 ripple = vec2(sheen+.45*cos(31.*x-t),.68*cos(12.*x+.743*t)+q.y);
  vec2 curve = (.149+.04*ink.z+.14*surge)*ripple+.417*wakeSlope;
  vec3 n = normalize(vec3(-4.024*slope+curve,1.));
  float bead = fall(.997,1.138,length(cap));
  n = normalize(mix(n,unitNormal(cap),bead));
  vec3 reflectDir = reflect(vec3(0,0,-1),n);
  float rim = 1.-n.z;
  vec3 col = room(reflectDir,q,heat);
  col *= .82+.36*h-.072*n.y;
  col += vec3(.102,.083,.066)*smoothstep(.371,.754,n.y);
  col += vec3(.61,.71,.87)*rim*pow(sat(-n.y),3.);
  col += .45*pow(sat(dot(n,normalize(vec3(-.54,-.88,.36)))),14.);
  float sweep = bell((x+.134*q.y+row*.093+.236-material.x*1.71)*10.);
  col += vec3(1.,.914,.806)*.64*sweep;
  col += vec3(.578,.741,.926)*surge*sq(sat(-n.y));
  if (live>.003) {
    vec4 probe = texture(tissue,vec2(2.8*x,q.y*.36)+.05*vec2(t*.26,h));
    float vein = probe.g;
    float fluid = smoothstep(.57,1.14,live+.51*probe.r-.127*q.y);
    vec3 inner = mix(vec3(.279,.011,.017),vec3(.839,.118,.059),probe.r);
    inner += (.94+.38*material.w)*vec3(.746,.316,.249)*vein;
    inner += (.10+.85*sq(sat(-n.y)))*col;
    col = mix(col,inner,.715*fluid);
    col += vec3(.476,.053,.04)*live*(.11+.93*material.w);
  }
  col += vec3(.493,.416,.396)*sheet.w;
  if (live>.2 && bead>.0) col = pupil(col,cap,live);
  col = mix(vec3(.949,.945,.929),col,melt);
  vec3 side = mix(vec3(.141,.153,.191),vec3(.433,.041,.054),live);
  side *= .56+.72*bell((q.y-.21)*6.);
  side += vec3(.44,.372,.32)*relief(uv-off);
  float alpha = max(mask,body);
  pixel = vec4(mix(side,min(col,vec3(1.)),mask)*alpha,alpha);
}`
