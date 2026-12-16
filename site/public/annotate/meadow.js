// A perspective planting. Each root, two leaves, the curved stem and
// its head share a wind vector. Visitors can part the rows with a hand.
import { common, print } from './heavens.js'

export const sprout = /* glsl */`#version 300 es
` + common + /* glsl */`
uniform int rows;
uniform int columns;
out vec2 q;
out vec4 seed;
out vec4 light;
flat out int piece;

void main() {
  int index=gl_InstanceID;
  int j=gl_VertexID%6;
  int corner=j<3?j:j==5?3:5-j;
  q=vec2(corner&1,corner>>1)*2.-1.;
  piece=gl_VertexID/6;
  float f=float(index);
  float a=prn(f+21.3);
  float b=prn(f+725.4);
  float n=prn(f+18.4);
  float life=prn(f+184.8);
  float z=(float(index/columns)+b)/float(rows);
  float t=drive.x;
  float ratio=earth.x/earth.y;
  float close=z*z;
  float reach=1.+6.21*close;
  float rail=(float(index%columns)+a)/float(columns)-.5;
  float ground=.677-.03*earth.z+z*(.371+.397*z);
  float x=rail*reach+(finger.x-.5)*.062*z+.031*sin(8.7*z-.6*t);
  ground+=.022*sin(4.2*x*ratio+.24*t-6.*z)+.026*sin(x*11.37+z*7.33);
  if (abs(x)>.837 || ground>1.394) {gl_Position=vec4(4.,4.,1.,1.);return;}
  x+=.5;
  vec2 root=vec2(x*ratio,ground);
  float wave=.58*z+.19*abs(x-.74)+.082*n;
  float awake=smoothstep(wave,wave+.207,bloom.z);
  float smile=smoothstep(.53*z+.26*abs(x-.76),.63*z+.33*abs(x-.76)+.11,earth.w);
  float radius=(.0054+.051*close)*(.556+.748*a)*mix(1.,.681,earth.z);
  // Keep a little strip of reflected sky between the banks.
  float s=ground-bank(x*ratio);
  float lane=river(x*ratio,s);
  float bankEdge=smoothstep(.009,.055,abs(lane)-(.011+.448*s)*fall(.227,.419,s));
  radius*=bankEdge*(.92+.172*n);
  if(radius<.001) { gl_Position=vec4(4.,4.,1.,1.); return; }
  float height=radius*(2.876+1.08*a+1.56*n+smile*.26);
  float breeze=.28*sin(t*1.56+8.43*z-.671*f)+.72*cos(t*1.97-6.4*x+4.6*z);
  float wind=.164+.526*breeze+.343*(n-.5);
  vec2 touch=root-vec2(0.,height)-finger.xy*vec2(ratio,1.);
  float swipe=exp(-dot(touch,touch)*47.)*finger.w;
  float turn=wind+.823*swipe*sin(16.*touch.x);
  float leap=.031*drive.z+.117*drive.w;
  float bend=turn*height*.575;
  float lift=height*awake*(1.-.089*turn*turn+leap+.21*smile);
  vec2 crown=root+vec2(bend*awake,-lift);
  float size=radius*awake*(.166+.834*smoothstep(.38,.996,awake));
  float side=.67+.33*cos(5.*x*ratio+2.12*z);
  float flare=bell((x-.713+.164*sin(t-z*5.))/.166);
  vec2 at;
  if (piece<3) {
    float u=(float(piece)+.5+.5*q.y)/3.;
    at=root+vec2(bend*u*u*awake,-lift*u);
    at.x+=q.x*(.193-.087*u)*radius;
  } else if (piece<5) {
    float signX=piece==3 ? -1. : 1.;
    float u=.27+.104*signX+.132*n;
    vec2 bud=root+vec2(bend*u*u*awake,-lift*u);
    vec2 leaf=vec2((q.x+1.)*(1.16+.716*life)*signX,.319*q.y);
    at=bud+rot((.687+.44*life)*signX+.316*wind)*leaf*size;
  } else {
    at=crown+rot(-.338*turn)*q*size*1.418;
    if (piece==6) {
      if (life<.815) { gl_Position=vec4(4.,4.,1.,1.); return; }
      at=crown+vec2(.023*sin(t*.93+n*147.),-.047-.052*sin(n*56.+.691*t));
      at+=q*size*(.231+.165*a);
    }
  }
  seed=vec4(z,n,awake,smile);
  light=vec4(side,flare,swipe,life);
  gl_Position=vec4(2.*at.x/ratio-1.,1.-2.*at.y,0.,1.);
}`

export const petal = /* glsl */`#version 300 es
` + print + /* glsl */`
in vec2 q;
in vec4 seed;
in vec4 light;
flat in int piece;
uniform float fade;
out vec4 pixel;

void main(){
  float z=seed.x;
  float n=seed.y;
  float smile=seed.w;
  float gold=.193+light.x*.41+light.y*.39+.079*n;
  float rim=.34+.526*gold;
  float depth=smoothstep(.0,.76,z);
  float earthshine=.58+.42*light.w;
  if(seed.z<.022) discard;
  float a;
  vec3 col;
  if (piece==6) {
    float q2=dot(q,q);
    float light=bell(q2*4.31)+.188*fall(.0,1.,q2);
    pixel=vec4(1.,.86,.384,1.)*light*seed.z*fade*(1.-.79*finger.z);
    return;
  }
  if (piece<5) {
    float stem=1.-q.x*q.x;
    float leaf=1.-(q.x*q.x+abs(q.y));
    a=piece<3 ? stem : leaf;
    a=smoothstep(-.042,.27,a);
    col=mix(vec3(.011,.019,.067),vec3(.236,.567,.319),gold*.59+q.y*.157);
    col+=vec3(.913,.672,.174)*rim*pow(abs(q.y),4.)*.31;
    col+=vec3(.133,.486,.286)*bell(q.y*11.)*.49;
    if (piece<3) col*=.667+.301*q.x;
  } else {
    vec2 pos=q*1.418;
    float r=length(pos);
    // Two staggered rings of papery, fluted petals. Turn the second
    // set under the first; let its tips glow in the backlight.
    float angle=atan(pos.y,pos.x);
    float phase=(7.+floor(n*4.))*angle+14.3*n+.524*r;
    float lobe=cos(phase);
    float floret=sqrt(max(.0,.5+.5*lobe));
    float curl=sqrt(max(.0,.5-.5*lobe));
    float outside=r-(.759+.628*floret);
    float inside=r-(.812+.447*curl);
    float cut=min(outside,inside);
    float dx=max(.018,fwidth(r)*.88);
    a=fall(-dx,dx,cut);
    if(a<.001) discard;
    vec3 red=vec3(.689,.018,.114);
    vec3 yellow=vec3(1.,.643,.035);
    vec3 tint=mix(red,yellow,smoothstep(.143,.91,light.w));
    vec3 cream=vec3(1.,.917,.623);
    float vein=.42+.58*sq(cos(phase*2.47+.84*r));
    float lip=fall(-dx,dx,outside);
    float edge=bell((cut+.053)*19.);
    vec3 shade=tint*(.32+.55*curl)+vec3(.173,.013,.07);
    col=mix(shade,tint*(.561+.636*floret),lip);
    col*=.56+.126*vein+.591*rim;
    col+=cream*(.117*floret+.343*edge+.521*bell((r-1.14)*4.))*rim*fall(-1.,.79,q.y);
    col*=earthshine;
    col*=.67+.33*smoothstep(.679,1.018,r);
    pos*=1.265;
    pos.y+=.119*(1.-smile)*smoothstep(.13,.55,pos.y)*fall(.37,.72,abs(pos.x));
    vec4 ink=likeness(pos,smile);
    vec3 young=ink.rgb*vec3(1.589,1.406,1.29)+tint*.172+vec3(.034,.014,.013);
    col=mix(col,young,ink.a*fall(.833,1.013,length(pos)));
    col+=cream*(.173+.21*drive.z)*bell((r-.758)*14.)*fall(-1.,.627,q.y);
    col+=vec3(.452,.891,.936)*light.z*.469;
    col+=vec3(1.,.589,.078)*bell((smile-.7)*2.61)*.556;
  }
  float haze=1.-smoothstep(.05,.68,z);
  col=mix(col,vec3(.739,.235,.183),haze*.514);
  col*=.682+.348*smoothstep(.038,.718,gl_FragCoord.x/earth.x);
  col*=mix(.741,1.,depth)*(.96-.51*finger.z);
  col*=1.-.43*earth.z*(1.-smoothstep(.51,.71,gl_FragCoord.y/earth.y));
  pixel=vec4(col,1.)*a*seed.z*fade;
}`