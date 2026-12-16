// A broken enamel shell. Cut the actual print of his face, complete
// with his headphones and the expression the page just gave him.
import { common } from './heavens.js'
import { slab, studio } from './blood.js'

// Header followed by centre, pose and polygon for each tile. Keep the
// plate, not a detached view of the heap, when a second renderer opens.
const header = 6, stride = 32
let pieces
function shell() {
  if (!pieces) {
    const sheet = slab(Float64Array,header+128*stride)
    const count = studio.hex_closing_porcelain(sheet.ptr,sheet.len)
    pieces = { sheet,count }
  }
  return pieces
}

function upload(g) {
  const { sheet,count } = shell()
  const mesh = slab(Float32Array,sheet.data[0]*12*8)
  try {
    const vertices = studio.hex_closing_bevels(sheet.ptr,sheet.len,count,mesh.ptr,mesh.len)
    g.bufferData(g.ARRAY_BUFFER,mesh.data,g.STATIC_DRAW)
    return vertices
  } finally {
    mesh.free()
  }
}

const flying = /* glsl */`#version 300 es
` + common + /* glsl */`
layout(location=0) in vec4 corner;  // image point, side, distance to a seam
layout(location=1) in vec4 piece;   // fracture site and outward edge normal
uniform vec4 impact;                // centre, radius and seconds since the split
uniform highp int dust;
out vec3 art;
flat out vec4 enamel;

vec3 rotate(vec3 p,vec3 axis,float d) {
  float c=cos(d);
  return p*c+cross(axis,p)*sin(d)+axis*dot(axis,p)*(1.-c);
}
void main(){
  float age=max(0.,impact.w);
  vec2 hub=piece.xy;
  float id=hub.x*193.+hub.y*71.3;
  if (dust==1) id=float(gl_VertexID);
  float a=prn(id+3.43), b=prn(id+12.74), c=prn(id+147.);
  float dt=max(0.,age-.039*b);
  float blast=1.-exp(-dt*3.67);
  vec2 aim=rot(.43*(b-.5))*normalize(hub-vec2(0.,.13));
  float flight=(.78+2.56*a)*blast;
  float depth=(2.*c-1.)*.61*blast;
  float gravity=dt*dt*(2.83+c);
  float alpha=1.-smoothstep(.56+b*.44,1.31+c*.51,dt);
  vec2 at;
  if(dust==1){
    aim=vec2(cos(id*2.4),sin(id*2.4));
    at=aim*(.25+5.23*b)*(1.-exp(-age*(3.+a*5.)));
    at.y+=gravity*.52;
    gl_PointSize=max(1.,(.004+.078*a*a*a*a)*impact.z*(1.-smoothstep(.31,1.38,age)));
    enamel=vec4(b,c,age,alpha);
    art=vec3(0.);
  } else {
    vec3 axis=normalize(vec3(aim.y,-aim.x,b-.5));
    float d=(4.+13.*b)*(dt*.714+blast*.413);
    float size=1.-.69*smoothstep(.38,1.61,dt);
    vec3 tile=vec3(corner.xy-hub,corner.z*(.046+.047*c));
    vec3 spun=rotate(tile,axis,d)*size;
    at=hub+spun.xy+aim*flight;
    at.y+=gravity-.83*blast;
    depth+=spun.z*.43;
    bool wall=length(piece.zw)>.0001;
    vec3 n=wall ? vec3(normalize(piece.zw),0.) : vec3(0.,0.,1.+2.*corner.z);
    enamel=vec4(rotate(n,axis,d),alpha);
    art=vec3(corner.xy,wall ? -.1 : corner.w);
  }
  float lens=1.-depth;
  vec2 ndc=2.*(impact.xy+at*impact.z/lens)/earth.xy-1.;
  gl_Position=vec4(ndc*vec2(1.,-1.),-depth,1.)*lens;
}`

const glaze = /* glsl */`#version 300 es
` + common + /* glsl */`
in vec3 art;
flat in vec4 enamel;
uniform vec4 impact;
uniform highp int dust;
out vec4 pixel;
void main(){
  float time=impact.w;
  vec3 gold=vec3(1.,.471,.104), ice=vec3(.091,.882,.996);
  if (dust==1) {
    vec2 q=2.*gl_PointCoord-1.;
    float d=dot(q,q);
    float bright=fall(.16,.831,enamel.z);
    vec3 col=mix(gold,ice,smoothstep(.571,.693,enamel.x));
    col+=bright*.83;
    pixel=vec4(col,1.)*(fall(.49,1.,d)*(.51+.49*bright)*enamel.w);
    return;
  }
  vec4 photo=texture(effigy,.5+vec2(.372,-.372)*art.xy);
  if (photo.a<.015) discard;
  vec3 n=enamel.xyz;
  float side=abs(n.z);
  float l=max(0.,dot(n,vec3(-.432,-.681,.59)));
  float reflection=pow(max(0.,dot(n,vec3(.463,-.37,.805))),19.);
  float d=length(vec2(abs(art.x)-.51,art.y-.143));
  float run=smoothstep(0.,.19,1.+time*1.61-d*.686);
  float flash=run*(.374+.772*exp(-abs(time)*8.4));
  float hot=exp(-max(time,0.)*4.26);
  float line=art.z*(1.+.42*sin(art.x*219.+art.y*93.));
  float rim=exp(-max(.0,line)*96.);
  float crack=exp(-max(.0,line)*331.);
  vec3 front=photo.rgb*(.37+.63*side)+ice*.163*sq(1.-side);
  vec3 back=mix(vec3(.043,.011,.106),ice,l*l*.85);
  back+=.47*gold*hot;
  float grit=sin(133.*(art.y+.61*art.x));
  vec3 edge=vec3(.023,.011,.087)+gold*(.26+.57*l)*(hot+.13+.1*grit)+ice*.141;
  vec3 col=art.z<0. ? edge : n.z<0. ? back : front;
  col+=reflection*vec3(1.,.897,.72)*1.46;
  col+=flash*mix(.26,1.,hot)*(gold*(rim*.94+crack*.67)+crack*vec3(.98,.93,.711))*smoothstep(-.59,-.24,time);
  col+=ice*bell((d+time*2.3)*11.)*rim+ice*.24*sq(1.-side)*rim;
  pixel=vec4(col,1.)*photo.a*enamel.w;
}`

export function fracture(g,compile) {
  const {p,u} = compile(g,flying,glaze)
  const vao = g.createVertexArray()
  g.bindVertexArray(vao)
  g.bindBuffer(g.ARRAY_BUFFER,g.createBuffer())
  const vertices = upload(g)
  for (let i=0;i<2;i++) {
    g.enableVertexAttribArray(i)
    g.vertexAttribPointer(i,4,g.FLOAT,false,32,16*i)
  }
  g.bindVertexArray(null)
  return ({x,y,r,age}) => {
    g.useProgram(p)
    g.uniform4f(u.earth,g.canvas.width,g.canvas.height,0,0)
    g.uniform4f(u.impact,x,y,r,age)
    g.uniform1i(u.effigy,7)
    g.uniform1i(u.dust,0)
    g.bindVertexArray(vao)
    g.depthRange(0,1)
    g.clear(g.DEPTH_BUFFER_BIT)
    g.enable(g.DEPTH_TEST)
    g.drawArrays(g.TRIANGLES,0,vertices)
    g.disable(g.DEPTH_TEST)
    const dust = studio.hex_closing_dust(age)
    if (dust) {
      g.uniform1i(u.dust,1)
      g.drawArrays(g.POINTS,0,dust)
    }
    g.bindVertexArray(null)
    g.clear(g.DEPTH_BUFFER_BIT)
  }
}

function outline(c,p,k) {
  c.beginPath()
  const end = k+12+2*p[k+2]
  for (let i=k+12;i<end;i+=2) c.lineTo(p[i],p[i+1])
  c.closePath()
}

export function flakes(c, plate, {x,y,r,age}) {
  const { sheet,count } = shell()
  studio.hex_closing_flakes(sheet.ptr,sheet.len,count,x,y,r,age)
  const p = sheet.data
  if (p[1]>=0) {
    const ink = plate.getContext('2d')
    ink.save()
    ink.scale(100,100)
    ink.globalCompositeOperation = 'source-atop'
    ink.lineWidth = .013
    ink.strokeStyle = '#ffda8e'
    ink.globalAlpha = p[1]
    for (let i=0,k=header;i<count;i++,k+=stride) {
      if (!p[k+3]) continue
      outline(ink,p,k)
      ink.stroke()
    }
    ink.restore()
  }
  if (p[2]) {
    c.drawImage(plate,p[3],p[4],p[5],p[5])
    return
  }
  c.save()
  c.translate(x,y)
  c.scale(r,r)
  for (let i=0,k=header;i<count;i++,k+=stride) {
    c.save()
    c.globalAlpha = p[k+4]
    c.translate(p[k+5],p[k+6])
    c.rotate(p[k+7])
    c.scale(p[k+8],1)
    c.translate(-p[k],-p[k+1])
    outline(c,p,k)
    c.clip()
    c.drawImage(plate,p[3],p[4],p[5],p[5])
    c.restore()
  }
  c.restore()
}
