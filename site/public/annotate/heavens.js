// One of the heads is printed into a live texture on the GPU. A single
// performance can now light the sun, the cliff faces and a few thousand
// flowers. Units on the card are radii, just like the original sculpture.
export const screen = /* glsl */`#version 300 es
precision highp float;
out vec2 uv;
void main(){
  uv = vec2(gl_VertexID&1,gl_VertexID>>1);
  gl_Position = vec4((2.*uv-1.)*vec2(1.,-1.),0.,1.);
}`

export const common = /* glsl */`
precision highp float;
uniform highp sampler2D effigy;
uniform highp sampler2D resting;
uniform vec4 drive;   // elapsed seconds, beat, accent, voice
uniform vec4 earth;   // width, height, portrait, flood of smiles
uniform vec4 bloom;   // sunrise, relief, seed, rush
uniform vec4 finger;  // visitor, one dissenter, gesture
float sq(float x) { return x*x; }
float bank(float x) { return .662-.063*earth.z+.017*sin(4.31*x); }
float river(float x, float z) {
  return x-mix(.713,.5,earth.z)*earth.x/earth.y+.119*sin(z*17.4+.223);
}
float bell(float x) { return exp(-x*x); }
float sat(float x) { return clamp(x,0.,1.); }
float fall(float a,float b,float x) { return 1.-smoothstep(a,b,x); }
float prn(float n) {
  vec3 p=fract(vec3(n)*vec3(.0797,.1067,.11369));
  p+=dot(p,p.yzx+19.19);
  return fract((p.x+p.y)*p.z);
}
mat2 rot(float a){ float s=sin(a), c=cos(a); return mat2(c,-s,s,c); }
`

export const print = common + /* glsl */`
vec4 portrait(highp sampler2D reel,vec2 q) {
  vec2 v=vec2(.5)+vec2(.372,-.372)*q;
  // Analytic walls are discontinuous at the saddles. Do not let a
  // derivative across an entire mountain sample the coarsest mip.
  vec2 dx=clamp(dFdx(v),vec2(-.081),vec2(.081));
  vec2 dy=clamp(dFdy(v),vec2(-.081),vec2(.081));
  vec4 ink=textureGrad(reel,clamp(v,.006,.994),dx,dy);
  return ink*fall(1.17,1.26,max(abs(q.x),abs(q.y)));
}
vec4 face(vec2 q) { return portrait(effigy,q); }
vec4 likeness(vec2 q,float smile) {
  vec4 blank=portrait(resting,q);
  return mix(blank,face(q),smile);
}
`

export const sky = /* glsl */`#version 300 es
` + print + /* glsl */`
in vec2 uv;
out vec4 pixel;
uniform vec4 star;    // screen centre, radius, landscape coverage
uniform vec4 press;   // count, fold, opacity, farewell
uniform highp sampler2D paper;
uniform highp sampler2D grain;

float noise(vec2 q) { return texture(grain,q*(1./128.)).r; }
float fog(vec2 uv) {
  mat2 m = mat2(1.53,1.39,-1.39,1.53);
  vec2 p=m*uv+12.2;
  vec2 q=m*p+1.81;
  return .5*noise(uv)+.277*noise(p)+.148*noise(q)+.075*noise(m*q);
}

// Pull back from this exact browser page. The first edition stays
// square to the visitor; later rows stiffen and curl away at the spine.
vec3 copies(vec2 st) {
  float cells=press.x, d=smoothstep(1.,5.7,cells);
  float t=drive.x;
  vec2 rays=st-.5;
  vec2 board=rays*(1.+d*dot(rays,rays)*1.86);
  board=rot(.14*d*sin((drive.y-130.)*.6))*board;
  vec2 lattice=board*cells+.5;
  float row=floor(lattice.y);
  lattice.x+=d*(.079*sin(t*3.1+row)+.085*row);
  vec2 cell=floor(lattice);
  float n=prn(cell.x+137.*cell.y);
  vec2 q=fract(lattice)-.5;
  float radial=length(cell);
  float rush=drive.y-131.86-radial*.312;
  float k=smoothstep(0.,1.15,rush);
  float f=sin(3.141593*k);
  vec2 p=q*(1.+d*.069);
  p=rot(.116*d*(n-.5))*p;
  p.x/=max(.037,1.-f*.776);
  vec2 corner=abs(p)-vec2(.478-.032*d);
  float edge=length(max(corner,0.))+min(0.,max(corner.x,corner.y))-.022-.032*d;
  float line=fall(.0,.003,edge);
  vec3 page=texture(paper,p+.5).rgb;
  vec4 me=face((p-.04*vec2(cos(t+3.*n),sin(1.6*t+5.*n)))*2.17);
  vec3 tint=mix(vec3(.117,.081,.213),vec3(.667,.06,.038),.27+.73*n);
  vec3 duplicate=tint*(1.24-length(p));
  duplicate+=vec3(1.,.29,.068)*bell((length(p)-.35)*14.);
  duplicate=mix(duplicate,me.rgb,me.a)+me.rgb*.27;
  page=mix(page,duplicate,k);
  page+=vec3(.61,.813,.998)*bell((p.x+p.y-.29+2.*f)*15.)*f;
  page+=vec3(.3,.646,.92)*bell(edge*282.)*d;
  return mix(vec3(.017,.025,.056),page,line)*mix(1.,.77+.23*n,d);
}

// Solar filaments share an angular coordinate. Stretch one octave
// around another, so each little loop returns to the same limb.
vec3 heavens(vec2 st,vec2 p,float haze) {
  float t=drive.x;
  float y=st.y+earth.z*.13;
  float dusk=smoothstep(-.173,.599,y);
  float r=length(p);
  vec2 ray=p/max(.0001,r);
  vec2 drift=vec2(.134*t,-.042*t);
  vec2 air=vec2(st.x*earth.x/earth.y,st.y);
  float cloud=fog(air*vec2(4.8,8.6)+drift);
  float wisp=fog(air*vec2(12.4,27.6)+1.36*cloud-drift*.3);
  vec3 night=mix(vec3(.022,.024,.114),vec3(.295,.063,.272),dusk);
  vec3 col=mix(night,vec3(.977,.248,.087),dusk*dusk*dusk);
  col+=vec3(.557,.451,.294)*bell((y-.575)*7.2);
  float light=smoothstep(.43,.76,.68*cloud+.32*wisp);
  col+=light*mix(vec3(.259,.127,.431),vec3(.656,.318,.21),dusk);
  float ridge=smoothstep(.5,.966,wisp);
  col*=1.-.314*ridge;
  float spark=noise(gl_FragCoord.xy*.47);
  col+=vec3(.953,.757,.701)*smoothstep(.947,1.,spark)*fall(.17,.431,y);

  float turbulence=noise(ray*3.64+r+drift);
  float blade=noise(ray*28.3+drift+.118*turbulence+.261*r);
  float fibre=noise(ray*71.2-.198*r-drift);
  float v=noise(ray*14.32+drift-.33*r-.26*blade);
  float column=.64*blade+.11*fibre+.25*v;
  float band=pow(.247+.753*v,4.)*haze;
  vec3 red=vec3(1.,.211,.043), honey=vec3(1.,.676,.244);
  float brightness=.918+.182*drive.z+.276*drive.w;
  float power=brightness*exp(-max(0.,r-.671)*.951);
  col+=honey*power*(.301+band*.723+sq(column)*.931);
  col+=red*power*(.482+.673*column);
  float fringe=.67*turbulence+.58*column+.18*wisp;
  float flare=max(0.,fringe-.457);
  float thread=r-1.-.324*flare;
  col+=vec3(1.,.546,.089)*bell(thread*10.)*2.66*flare;
  col+=vec3(1.,.796,.323)*exp(-abs(r-1.)*2.19)*(.33+1.87*column*column);
  // Magnetic loops lift out of the surface and curl back into it.
  float curl=sin(9.*ray.y+5.*ray.x+.334*t)+.4*sin(ray.y*23.-.54*t);
  float fire=noise(12.7*ray+vec2(.634*t+.3*curl,r*9.6));
  float arc=r-1.132-.074*curl-.121*fire;
  vec3 flame=vec3(1.,.309,.046);
  col+=flame*(.78*bell(arc*119.)+.431*bell((arc-.017)*46.))*blade;
  col+=vec3(1.,.884,.416)*(.39+.73*noise(17.*ray))*bell((arc+.062)*81.);
  col+=vec3(.411,.227,.181)*bell((r-1.31)*123.)*bloom.x;
  col+=honey*.612*bell((r-mix(1.175,1.99,bloom.x))*141.);
  col=mix(col,vec3(1.,.97,.794)+red*(cloud-.4),fall(.99,1.015,r));

  // Past the portrait's feather its alpha is exactly zero.
  if (.97*max(abs(p.x),abs(p.y))>=1.26) return col;
  vec4 head=face(p*vec2(.97,.97));
  float dawn=smoothstep(.0,.936,bloom.x);
  vec3 photo=head.rgb*vec3(1.295,1.094,.861);
  photo+=vec3(.324,.038,.003)*(.47+.853*r)*head.a;
  photo+=red*.723*pow(min(1.,r),3.)*head.a;
  float kiln=fog(16.*p+vec2(.16*t,wisp*1.74));
  float marmalade=smoothstep(.33,.891,r);
  photo+=.143*honey*light;
  photo+=marmalade*head.a*(kiln-.41)*vec3(.673,.274,.113);
  photo+=honey*sq(marmalade)*.44*bell((kiln-.689)*37.);
  col=mix(col,photo,dawn*head.a);
  return col;
}

// Three folds of rock. A sharp crest, a sunlit spur and the grooves
// across the face are all cut by the same diagonal strata.
vec3 range(vec3 col,vec2 st,int index,float dusk,float ratio) {
  float j=float(index), t=drive.x;
  float pixel=1./earth.y;
  float radius=(.043+.022*j)*mix(1.,.691,earth.z);
  float width=radius*(3.47+.77*j);
  float n=st.x*ratio/width+4.31*j-.82*j*j;
  n+=.057*j*(finger.x-.5)+.019*(j+1.)*sin(t*.46+j);
  float block=floor(n);
  float seed=prn(50.*j+block+3.29);
  float luck=prn(block-7.-j);
  float h=.687+.48*seed+.166*luck;
  float cx=.28+.424*luck;
  float dx=(fract(n)-cx)*width;
  float r=radius*h;
  float where=abs(st.x-star.x/earth.x);
  float crown=smoothstep(.038,.329,where);
  float climb=smoothstep(.022+.346*seed,.716+.254*seed,bloom.y);
  float base=.537+.065*j-.064*earth.z;
  float y=base-r*(.57+.28*climb+.426*crown)-.032*seed;
  vec2 local=vec2(dx,st.y-y)/r;
  float rock=st.x*ratio+.138*st.y;
  float normal=dx/(width*(dx<0.?cx:1.-cx));
  float saddle=max(.0,1.-abs(normal));
  float ridge=base-r*(1.783+.34*climb+.93*crown)*saddle;
  float summit=local.x-.46*(seed-.5);
  float tooth=y+r*(1.053*abs(summit)-1.73-.527*luck);
  float spur=y+r*(1.27*abs(local.x-.85+1.91*step(.5,luck))-.869);
  float cap=min(ridge,mix(ridge,min(tooth,spur),smoothstep(0.,.63,saddle)));
  // Even the tallest tooth (.026 x 2.13) can't reach this sky.
  if (st.y+pixel+.056<cap) return col;
  float grit=fog(vec2(rock*39.71,j*7.4));
  float pit=noise(earth.xy*st*.21);
  float grain=grit-.498;
  float crux=.046*grain+.006*(pit-.46);
  cap+=crux*(.56+1.57*saddle)+fall(.071,.241,where*ratio)*.052;
  float depth=st.y-cap;
  float mask=smoothstep(-pixel,pixel,depth);
  if (mask<.0001) return col;
  // Shear the beds of stone around the cheekbones. Shadow is blue
  // slate; the edge catching the sun is almost paper white.
  float side=sign(star.x-st.x*earth.x);
  float slope=.107+.376*tanh(2.76*summit)+.09*j;
  float plane=rock-slope*depth;
  float rain=noise(vec2(plane*65.4,.76*j+st.y*9.31));
  float chip=fog(vec2(plane*113.,st.y*44.)+1.91*grit);
  float vein=noise(vec2(plane*368.,st.y*124.)+.61*chip);
  float order=.26*rain+.53*chip+.144*vein+.066*pit;
  float facing=side*tanh(3.73*summit+.816*grain);
  float facet=smoothstep(.528,.68,order+.116*facing);
  float cut=bell((order-.604)*23.);
  float snow=smoothstep(-.069,.06,.03+crux+.126*grain-depth+.071*chip+.036*facing);
  float rim=exp(-depth*213.);
  vec3 air=vec3(.954,.35,.226);
  vec3 copper=mix(vec3(.75,.154,.194),vec3(1.,.637,.236),dusk);
  vec3 ice=vec3(1.,.897,.691);
  vec3 slate=mix(vec3(.182,.117,.32),vec3(.033,.019,.115),j*.5);
  vec3 cliff=slate*(.431+1.17*order+.364*rain);
  cliff+=copper*(.051+.749*facet)*(.24+.39*chip+.21*vein);
  cliff+=mix(copper,ice,snow)*(.846*rim+.192*cut+.58*snow)*(.216+.79*facet);
  if (climb>.0 && abs(local.x)<1.222) {
    float wave=.52*where+.082*seed+.047*j;
    float smile=smoothstep(wave,wave+.167,earth.w);
    vec2 q=rot(.197*(seed-.5))*local;
    q.y+=.765*(1.-climb);
    q.x+=grain*.086+(chip-.5)*.046;
    vec4 person=likeness(q,smile);
    float chisel=climb*person.a*fall(.626,1.077,length(local)+.32*(order-.5));
    float shine=.691+.32*chip+.32*facet;
    vec3 ink=person.rgb*vec3(1.124,.894,.772)*shine;
    ink+=slate*.398+copper*.16*facet+.271*cliff;
    cliff=mix(cliff,ink,chisel);
    cliff+=ice*bell((smile-.4)*3.)*.389*chisel;
  }
  float mist=smoothstep(.015,.166,st.y-y+.029);
  float sunset=(.483-.188*j)*(.806+.194*rain);
  cliff=mix(cliff,air,clamp(sunset*(.58+mist),0.,.83));
  cliff+=copper*mist*(.41+.32*chip)*bell((st.x-star.x/earth.x)*3.);
  return mix(col,cliff,mask);
}
void main(){
  vec2 st=uv;
  vec3 page=vec3(0.);
  if (press.y>.0) page=copies(st);
  if (star.w<=.001) { pixel=vec4(page,1.)*press.y; return; }
  float ratio=earth.x/earth.y;
  float dusk=1.-.76*finger.z;
  float t=drive.x;
  vec2 p=(st*earth.xy-star.xy)/(star.z*(.494+.56*bloom.x));
  float seed=noise(gl_FragCoord.xy*.071);

  // Valleys become a sea of gilt pollen, with a river of reflected sun.
  float shore=bank(st.x*ratio);
  float s=(st.y-shore);
  float rise=smoothstep(-.041,.083,s);
  // Below the near bank the water covers every ridge and the sky.
  vec3 col=vec3(0.);
  if (rise<1.) {
    col=heavens(st,p,dusk);
    for(int i=0;i<3;i++) col=range(col,st,i,dusk,ratio);
  }
  if (rise>0.) {
    float lane=river(st.x*ratio,s);
    float f=noise(vec2(71.*lane+seed,s*423.));
    float g=noise(vec2(12.*st.x-1.26*t,st.y*56.));
    float k=abs(lane+.012*(g-.5))/(.031+.636*abs(s));
    float glow=bell(k)*(.326+.71*f);
    vec3 land=mix(vec3(.601,.179,.148),vec3(.019,.026,.061),smoothstep(.0,.321,s));
    land+=vec3(.983,.372,.151)*glow;
    land+=vec3(.334,.096,.217)*sq(g);
    land+=vec3(1.,.842,.483)*glow*smoothstep(.49,.741,f+.123*glow);
    col=mix(col,land,rise);
  }
  col*=1.-.236*length(st-.5);
  col+=.041*(seed-.5);
  col*=mix(.72,1.,dusk);
  float shade=mix(fall(.091,.573,st.x),smoothstep(.393,.582,st.y),earth.z);
  col*=1.-.596*shade;
  col*=.68+.32*smoothstep(-.035,.14,st.y);
  col=mix(page,col,star.w);
  pixel=vec4(col,1.)*press.w;
}`
// A torn scanline carries the preceding part of the page with it.
// The last burst folds the actual render, including all the little
// performances, into a recursively rotating aperture.
export const faults = /* glsl */`#version 300 es
precision highp float;
in vec2 uv;
out vec4 pixel;
uniform highp sampler2D current;
uniform vec4 slip; // pressure, time, fold, progress
uniform vec2 aspect;
uniform vec2 sun;
uniform vec4 iris;
float hash(float x) {
  vec3 p=fract(vec3(x)*vec3(.078,.0147,.0713));
  p+=dot(p,p.zyx+27.749);
  return fract((p.x+p.y)*p.z);
}
vec4 colour(vec2 st) {
  st=1.-abs(mod(st,2.)-1.);
  return texture(current,vec2(st.x,1.-st.y));
}
void main(){
  // A closing iris swallows the whole valley. The pressure wave bends
  // the same pixels back out, a little ahead of the fragments.
  if (iris.z>.0) {
    float t=iris.w;
    float dark=smoothstep(-3.22,-2.01,t)*(1.-smoothstep(.766,1.754,t));
    vec2 d=(uv-iris.xy)*aspect/iris.z;
    float r=length(d);
    vec2 ray=d/max(.001,r);
    float front=(r-.413-max(t,0.)*8.6);
    float pop=smoothstep(-.054,.054,t)*exp(-max(t,0.)*3.94);
    float lens=exp(-front*front*6.)*pop;
    vec2 z=ray*iris.z/aspect;
    vec2 at=uv-z*(.282*lens+.134*exp(-r)*dark);
    vec3 print=colour(at).rgb;
    float radial=atan(ray.y,ray.x);
    float n=hash(floor(radial*71.)+13.);
    float dust=hash(floor(radial*187.));
    float corona=exp(-abs(r-.94)*2.25)*(.494+.53*n+.21*dust);
    vec3 glow=mix(vec3(.033,.486,.952),vec3(.26,1.,.918),.5+.5*ray.x);
    vec3 stage=vec3(.018,.013,.044)+print*vec3(.042,.06,.158);
    stage+=glow*corona*(.43+.24*smoothstep(-1.,-.04,t));
    stage+=vec3(.149,.04,.228)*exp(-.56*r);
    vec3 col=mix(print,stage,dark);
    col.r+=.74*lens*colour(at+z*.093).r;
    col+=glow*pop*(.48+exp(-19.*abs(front)))*(.62+.4*n);
    col+=vec3(1.,.37,.094)*smoothstep(-.07,.017,t)*exp(-r*.78-3.74*max(0.,t))*(.963+1.3*dust);
    col+=vec3(1.,.833,.429)*exp(-max(0.,t)*6.-abs(d.y)*15.)*smoothstep(-.05,.01,t);
    pixel=vec4(col,1.);
    return;
  }
  float t=slip.y;
  float fold=slip.z;
  float shake=slip.x;
  float age=floor(t*15.);
  float slice=floor(uv.y*74.);
  float jump=hash(floor(uv.y*18.-t*6.)+age*.579);
  float noise=hash(slice+age*.68);
  float flick=step(1.-shake*.37,jump);
  float offset=shake*((noise-.5)*.019+flick*(jump-.767)*.771);
  vec2 at=uv+vec2(offset,flick*(noise-.5)*.116);
  float line=smoothstep(.938,.978,noise)*shake;

  if (fold>.001) {
    vec2 p=(at-.5)*aspect;
    float r=max(.001,length(p));
    float bend=log2(r)+slip.w*13.;
    float theta=atan(p.y,p.x);
    float angle=theta+.53*bend+.24*t;
    float petals=mix(4.,9.,smoothstep(.0,1.,slip.w));
    float wedge=3.14159265/petals;
    float fan=abs(mod(angle,2.*wedge)-wedge);
    vec2 unit=vec2(cos(fan),sin(fan));
    float lens=exp2(fract(bend)-1.);
    float ring=sin(3.141593*fract(bend));
    vec2 tunnel=sun+vec2(unit.y,-unit.x+.641)*lens*vec2(1.287,1.313);
    vec2 roll=p*mix(1.,.773,fold);
    float phase=smoothstep(.12,.79,fold);
    vec2 disk=vec2(.5)+(roll+.07*sin(5.7*r-4.6*t)*p)/aspect;
    vec4 c=colour(mix(at,disk,fold));
    vec4 glass=colour(tunnel)*(.591+.58*ring);
    glass.rgb+=vec3(.986,.429,.132)*pow(1.-ring,7.)*.621;
    glass.rgb+=vec3(.135,.014,.029)*pow(abs(cos(fan*petals)),4.);
    c=mix(c,glass,phase);
    float pupil=smoothstep(.022,.14,r);
    vec2 eye=sun+p*1.73;
    pixel=mix(colour(eye),c,mix(1.,pupil,phase));
  } else pixel=colour(at);

  float rgb=shake*(.0023+.023*line+.028*flick);
  vec4 red=colour(at+vec2(rgb,0.));
  vec4 blue=colour(at-vec2(rgb,0.));
  vec4 split=vec4(red.r,pixel.g,blue.b,max(pixel.a,max(red.a,blue.a)));
  pixel=mix(pixel,split,(1.-.964*fold)*smoothstep(0.,.144,shake));
  pixel.rgb+=line*vec3(.1,.291,.324)*(.3+.61*noise);
  pixel.rgb*=1.-.083*shake*(.5+.5*sin(gl_FragCoord.y*1.68));
}`