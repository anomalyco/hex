import { studio, slab } from './blood.js'

// Across one direction of the cloth are the 49 Blood splines. The other
// direction winds between them as the cloth turns. Preserve both the
// tangent and the transverse slope: a lit edge can be on the far side of
// the roll. Each eighth filament is thick enough to pluck.
const vertex = /* glsl */`#version 300 es
precision highp float;
uniform highp sampler2D threads;
uniform vec2 stage;
uniform vec4 loom;       // centre, radius, brightness
uniform vec4 source;     // level meter centre, age, physical pixel scale
uniform vec4 type, copyBox, consoleBox;
uniform float clockTime;
uniform highp int hair;
out vec4 light;
out vec4 field;
out vec4 thread;
uniform vec4 mat;
out vec2 paper;
out vec3 facing;

float clearOf(vec2 p, vec4 box) {
  vec2 gap = abs(p-box.xy)-box.zw;
  return smoothstep(-.045,.091,max(gap.x,gap.y)/loom.z);
}
vec4 fibre(int x,int y) {
  return texelFetch(threads,ivec2(x,y),0);
}
void main(){
  ivec2 last = textureSize(threads,0)-1;
  int s = gl_VertexID&1;
  int j = gl_VertexID/2;
  int i = gl_InstanceID+(hair==0 ? s : 0);
  float x = 2.*float(j)/float(last.x)-1.;
  float v = float(i)/float(last.y);
  vec4 line = fibre(j,i);
  vec2 a = fibre(max(0,j-1),i).rg;
  vec2 b = fibre(min(last.x,j+1),i).rg;
  vec2 d = fibre(j,min(last.y,i+1)).rg-fibre(j,max(0,i-1)).rg;
  vec3 tangent = normalize(vec3(4./float(last.x),b-a));
  vec3 n = normalize(cross(tangent,vec3(0.,d.x+1.e-7,d.y)));
  vec2 normal = vec2(-tangent.y,tangent.x);
  normal /= length(normal);
  float mainWire = float((i&7)==0);
  float hot = float(i==24);
  float near = smoothstep(-.176,.151,line.y);
  float phase = 13.*abs(x)-clockTime*2.63+v*7.4;
  float shimmer = .5+.5*sin(phase);
  float radius = max(.42,loom.z*(.00048+.00021*near+.00062*mainWire+.00042*hot));
  float side = float(s*2-1);
  float across = (1.16+radius*(1.67+1.68*mainWire))*side;
  vec2 pt = vec2(x,line.x)*loom.z;
  float age = source.z-.061*v-.163*abs(x);
  if (age<.891) {
    // Lift all seven strings out of the level meter. Sweep in under
    // the words before fanning out behind the head, bass first.
    float outwards = smoothstep(.204,.888,age);
    vec2 stem = mix(source.xy,loom.xy,vec2(smoothstep(-.06,.42,age),smoothstep(.181,.677,age)));
    stem.y -= 13.*source.w*sin(3.14159*smoothstep(0.,.48,age));
    pt = stem+pt*mix(.039,1.,outwards);
  } else pt += loom.xy;
  float reach = 1.-smoothstep(.66,.986,abs(x));
  float margin = clearOf(pt,type)*clearOf(pt,copyBox)*clearOf(pt,consoleBox);
  float cover = loom.w*reach*mix(.044,1.,margin)*smoothstep(-.09,.23,age);
  if (hair==1) pt += normal*across;
  gl_Position = vec4((2.*pt/stage-1.)*vec2(1.,-1.),0.,1.);
  paper = (pt-mat.xy)*mat.zw;
  facing = n;
  field = vec4(x,v,near,cover);
  thread = vec4(across,radius,mainWire,hot);
  light = vec4(line.zw,shimmer,abs(tangent.y));
}`

const fragment = /* glsl */`#version 300 es
precision highp float;
uniform float clockTime;
uniform highp int hair;
in vec4 light;
in vec4 field;
in vec4 thread;
uniform highp sampler2D portrait;
in vec2 paper;
in vec3 facing;
out vec4 frag;

float bell(float x){return exp(-x*x);}
float sq(float x){return x*x;}
void main(){
  // A visitor can ask for the voice before the drawing becomes solid.
  // Its actual alpha follows the pencil, tilt and wet edge of the reveal.
  float cover = field.w;
  if (all(greaterThan(paper,vec2(0.))) && all(lessThan(paper,vec2(1.)))) {
    cover *= 1.-texture(portrait,paper).a;
    if (cover<.0001) discard;
  }
  float x = field.x, v = field.y, near = field.z;
  float air = light.y, speech = light.x;
  vec3 n = facing*inversesqrt(max(.00001,dot(facing,facing)));
  float edge = 1.-abs(n.z);
  float cold = smoothstep(.716,.994,v);
  float core = bell((v-.51)*5.54);
  vec3 red = vec3(1.,.063,.037);
  vec3 flame = vec3(1.,.327,.044);
  vec3 gold = vec3(1.,.641,.211);
  vec3 pearl = vec3(1.,.877,.724);
  vec3 violet = vec3(.348,.276,1.);
  vec3 sky = vec3(.276,.868,1.);
  vec3 base = mix(red,flame,smoothstep(.19,.61,v));
  base = mix(base,mix(violet,sky,.69*near),cold);
  base = mix(base,gold,core);
  float roll = sin(16.1*x-7.4*v+clockTime*1.72);
  float flare = sq(sq(light.z))*near;
  float tide = abs(x)-.33-.54*fract(clockTime*.539-v*.174);
  float beat = bell(tide/.048)*sin(3.14159*fract(clockTime*.539-v*.174));
  vec3 sheen = vec3(0.);
  if (hair==0) {
    // Grazing transmission, a hot caustic and a cooler edge. These
    // overlap additively where the fabric doubles back on itself.
    vec3 r = reflect(vec3(0.,0.,1.),n);
    float card = bell((r.y-.48*r.x-.26)/.175);
    float iris = .5+.5*sin(n.y*5.+roll*.78+5.1*v+2.*x);
    float streak = bell((r.x+.58*r.y+.4)/.077);
    float intensity = .43+.537*near+.17*light.z+.19*speech;
    sheen = base*(.088+.173*iris+.138*edge)*intensity;
    sheen += mix(flame,violet,cold)*(.251*card+.067*streak)*intensity;
    sheen += mix(pearl,sky,cold)*(.32*sq(edge)+.234*streak*sq(iris))*(.51+.6*near);
    sheen *= .8+.13*roll+.29*core+.238*air;
  } else {
    float r = thread.y, wire = thread.z;
    float arc = thread.x;
    float a = max(0.,abs(arc)-r+.51);
    float filament = (1.-smoothstep(0.,1.1,a))*min(1.,r*1.66);
    float haze = bell(arc/(1.25+1.99*r));
    float glint = bell((arc+.324*r)/(.58+.35*r));
    float show = .152+.38*wire+.16*core+.079*thread.w;
    float strength = (.398+.748*near)*(.738+.24*speech+.38*air+.56*flare+.24*beat);
    sheen = base*(filament+.27*haze)*strength*show;
    sheen += mix(pearl,sky,cold)*glint*(.087+.27*wire+.176*core+.24*edge)*strength;
    sheen += vec3(.995,.964,.887)*wire*(.63*beat+.31*flare)*haze*(.36+.64*air);
  }
  sheen *= cover;
  frag = vec4(sheen,max(sheen.r,max(sheen.g,sheen.b)));
}`

export function instrument(g, compile, {lib=studio, allocate=slab} = {}) {
  const loom = allocate(Float64Array,3,lib)
  const {p,u} = compile(g,vertex,fragment)
  const silk = g.createTexture()
  let columns, rows, mask
  return (cloth,view,quiet,at,portrait) => {
    if (!lib.hex_studio_loom(loom.ptr,loom.len,view.d,cloth.columns,cloth.rows)) return
    const pass = loom.data
    g.useProgram(p)
    g.activeTexture(g.TEXTURE5)
    g.bindTexture(g.TEXTURE_2D,silk)
    if (columns!==cloth.columns || rows!==cloth.rows) {
      columns = cloth.columns
      rows = cloth.rows
      g.texParameteri(g.TEXTURE_2D,g.TEXTURE_MIN_FILTER,g.NEAREST)
      g.texParameteri(g.TEXTURE_2D,g.TEXTURE_MAG_FILTER,g.NEAREST)
      g.texImage2D(g.TEXTURE_2D,0,g.RGBA32F,columns,rows,0,g.RGBA,g.FLOAT,null)
    }
    g.texSubImage2D(g.TEXTURE_2D,0,0,0,columns,rows,g.RGBA,g.FLOAT,cloth.grid)
    g.uniform1i(u.threads,5)
    if (portrait) {
      g.activeTexture(g.TEXTURE6)
      if (!mask) {
        mask = g.createTexture()
        g.bindTexture(g.TEXTURE_2D,mask)
        g.texParameteri(g.TEXTURE_2D,g.TEXTURE_MIN_FILTER,g.LINEAR)
      }
      g.texImage2D(g.TEXTURE_2D,0,g.RGBA,g.RGBA,g.UNSIGNED_BYTE,portrait)
      g.uniform4fv(u.mat,view.mat)
      g.uniform1i(u.portrait,6)
    } else g.uniform4f(u.mat,0,0,0,0)
    g.uniform2f(u.stage,g.canvas.width,g.canvas.height)
    g.uniform4f(u.loom,view.x,view.y,pass[0],cloth.amount)
    g.uniform4fv(u.source,at)
    g.uniform1f(u.clockTime,cloth.t)
    g.uniform4fv(u.type,quiet[2])
    g.uniform4fv(u.copyBox,quiet[0])
    g.uniform4fv(u.consoleBox,quiet[3])
    g.blendFuncSeparate(g.ONE,g.ONE,g.ONE,g.ONE_MINUS_SRC_ALPHA)
    g.uniform1i(u.hair,0)
    g.drawArraysInstanced(g.TRIANGLE_STRIP,0,pass[1],pass[2])
    g.uniform1i(u.hair,1)
    g.drawArraysInstanced(g.TRIANGLE_STRIP,0,pass[1],rows)
    g.blendFunc(g.ONE,g.ONE_MINUS_SRC_ALPHA)
  }
}
