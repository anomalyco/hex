// Curved sections, revolved solids and real eyelid shells. No screen-
// space feature offsets: a turn carries everything, including the
// interior of the mouth, through the lens and the depth buffer together.
import { bones } from './anatomy.js'

export const sculpture = /* glsl */`#version 300 es
precision highp float;
precision highp int;
layout(location=0) in vec4 chart;
uniform vec2 stage;
uniform vec4 box;
uniform vec4 material;
uniform vec4 lamp;

flat out int part;
flat out float side;
out vec2 q;
out vec3 local;
out vec3 point;
out vec3 normal;
out vec3 detail;
out vec2 uv;

const float pi = 3.14159265;
float sq(float x) { return x*x; }
float sat(float x) { return clamp(x,0.,1.); }
float bell(float x) { return exp(-x*x); }
mat2 rot(float x) { return mat2(cos(x),sin(x),-sin(x),cos(x)); }
vec2 ring(float x) { return vec2(cos(x),sin(x)); }
` + bones + /* glsl */`
float cup(vec2 p,float side) {
  vec2 u = (p-root(side))/socket(side);
  float f = length(u);
  float well = -.117*(1.-smoothstep(.81,1.21,f));
  return well+.018*bell((f-1.248)/.192);
}
float cheek(vec2 p) {
  float near = p.x<0.?-1.:1.;
  float z = cup(p,near);
  if (action.y>.001) z += cup(p,0.)*smoothstep(.0,.37,action.y);
  float upper = max(0.,mouth.w);
  vec2 t = (p-vec2(near*.406,.192-.051*upper))/vec2(.212,.185);
  z += (.038+.052*upper)*exp(-dot(t,t));
  // A corner of the smile pulls the cheek in; pursing both lips
  // pushes the centre of the muzzle forward against it.
  vec2 crease = p-vec2(near*span()+jaw.x,lips(near).x);
  z -= (.012+.019*upper)*exp(-dot(crease,crease)*223.);
  vec2 breath = (p-vec2(jaw.x,.32))/vec2(.259,.178);
  z += (.009+.032*mouth.z)*exp(-dot(breath,breath));
  vec2 perch = (p-root(near)+vec2(0,.264))/vec2(.258,.133);
  z += .024*exp(-dot(perch,perch));
  if (p.y>.04) {
    float cut = incision(p);
    float rim = .009+.011*mouth.x;
    z += rim*bell((cut-.046)/.053)-.026*bell(max(0.,cut)/.038);
  }
  z -= .008*jaw.y*bell((abs(p.x)-.42)/.085);
  return z;
}
vec3 egg(vec2 grid, out vec3 N) {
  // Spend most of the tessellation budget where the lips and sockets
  // change curvature. Keep both poles and the seam at the back.
  vec2 ext = grid*2.-1.;
  float lat = ext.y*mix(1.08,pi*.5,sq(sq(ext.y)));
  float lon = ext.x*mix(1.316,pi,sq(sq(ext.x)));
  vec3 b = vec3(sin(lon)*cos(lat),sin(lat),cos(lon)*cos(lat));
  vec2 r = sizeAt(b.y);
  vec3 p = vec3(b.x*r.x,b.y,b.z*r.y);
  vec2 slope = (sizeAt(b.y+.002)-sizeAt(b.y-.002))*250.;
  N = vec3(b.x/r.x, b.y-dot(b.xz*b.xz,slope/r), b.z/r.y);
  if (b.z>.084 && abs(b.x)<.97) {
    float h = cheek(p.xy);
    float mask = smoothstep(.084,.49,b.z);
    vec2 e = vec2(.0054,0.);
    vec2 dh = vec2(cheek(p.xy+e)-cheek(p.xy-e),cheek(p.xy+e.yx)-cheek(p.xy-e.yx))/.0108;
    p.z += h*mask;
    N.xy -= dh*mask*N.z;
  }
  return p;
}

// Eyelid leaves ride over the ball. Each edge rolls over into a small
// bevel. They meet on a curved seam rather than shrinking the eyeball.
vec3 globe(vec2 grid, int which, float side, out vec3 N, out vec3 ball) {
  vec2 origin = root(side);
  float born = side==0. ? smoothstep(.0,.31,action.y) : 1.;
  vec3 r = vec3(socket(side),side==0.?.14:.174*look.w);
  float ax = (grid.x-.5)*pi, x = sin(ax);
  float t = (grid.y-.5)*2.*pi;
  float rolled = 0.;
  if (which!=BALL) {
    vec2 ab = eyelid(side,x);
    float dir = which==UPPER ? -1. : 1.;
    float boundary = which==UPPER ? ab.x : ab.y;
    float travel = grid.y;
    float flare = sin(smoothstep(.0,.18,travel)*1.57);
    t = mix(boundary,dir*1.848,travel);
    r += .005 + flare*.017;
    rolled = (1.-flare)*dir;
  }
  vec3 u = vec3(x,cos(ax)*sin(t),cos(ax)*cos(t));
  vec3 p = u*r;
  N = normalize(u/r) + vec3(0.,-1.2*cos(t),1.2*sin(t))*rolled;
  float lean = side==0.?.583:.09;
  p.yz = rot(lean)*p.yz;
  p.xz = rot(-side*.239)*p.xz;
  N.yz = rot(lean)*N.yz;
  N.xz = rot(-side*.239)*N.xz;
  ball = p;
  return vec3(origin,skin(origin)-.068) + p*born;
}

vec3 bridge(float s, float x) {
  vec2 xy = eyebrow(s,clamp(x,-1.,1.));
  return vec3(xy,skin(xy)+.047);
}
vec3 eyebrowTube(vec2 grid, float s, out vec3 N) {
  float t = (grid.x*2.-1.)*1.286;
  float x = clamp(t,-1.,1.);
  vec3 p = bridge(s,x);
  float a = (t-x)*(pi/.572);
  float h = arch.z*mix(.048,.031,smoothstep(-.73,1.,x));
  vec3 forward = normalize(bridge(s,x+.022)-bridge(s,x-.022));
  vec3 tangent = normalize(cross(forward,vec3(0,0,1)));
  vec3 up = cross(tangent,forward);
  vec2 n = ring(grid.y*2.*pi)*cos(a);
  N = up*n.x + tangent*n.y + forward*sin(a);
  return p + h*N*vec3(1.,1.,.80);
}

vec3 jawPart(vec2 grid, int which, float signY, out vec3 N) {
  float x = grid.x*2.-1., v = grid.y, w = span();
  float arc = max(0.,1.-x*x);
  vec2 lip = lips(x);
  float h = max(.001,lip.y-lip.x);
  vec2 xy = vec2(w*x+jaw.x, mix(lip.x,lip.y,v));
  float depth;
  if (which==THROAT) {
    xy += vec2(x,v*2.-1.)*.104;
    depth = .132+.129*sin(pi*v)*arc;
    N = vec3(-x,.5-v,1.);
  } else if (which==TOOTH) {
    float upper = signY<0.?1.:0.;
    float show = .79+.21*cos(x*3.1);
    float stress = smoothstep(1.33,2.79,mouth.y);
    float gap = pow(abs(sin(x*4.*pi)),14.)*max(stress,material.z);
    float crown = min(mix(.049*max(material.z,stress),.093+.027*stress,upper),h*.501)*show*smoothstep(.084,.244,mouth.x);
    float base = mix(lip.y,lip.x,upper);
    xy.y = mix(base+signY*.027,base-signY*crown*(1.-.192*gap),v);
    depth = .071+.048*x*x+.012*cos(pi*v)+.017*gap;
    N = vec3(x*.46,signY*(.34-.85*v),1.);
  } else {
    // Two lobes and a central groove. Its upper plane tips into the light.
    vec2 a = ring((grid.y-.5)*pi);
    vec2 b = ring((grid.x-.5)*pi);
    vec3 ball = vec3(b.y*a.x,a.y,b.x*a.x);
    float u = .642*ball.x;
    float low = lips(u).y;
    xy = vec2(u*w+jaw.x,low-.037*h+.449*h*ball.y+.014*bell(u/.088));
    depth = .139-.065*ball.z+.013*bell(u/.064);
    N = ball+vec3(-.17*sin(9.*u)*bell(u/.22),0.,0.);
  }
  return vec3(xy,skin(xy)-depth);
}

vec3 accessories(vec2 grid, int which, float s, out vec3 N, out vec3 info) {
  float u = 2.*grid.x-1., v = 2.*grid.y-1.;
  float move = smoothstep(.5,.97,material.z);
  float a = u*pi;
  vec2 r = ring(a), theta = ring(.5*pi*v);
  vec3 n = vec3(r.y*theta.x,theta.y,r.x*theta.x);
  vec3 p;
  N = n;
  info = n;
  if (which==GLASS) {
    float dropping = props.z==1. ? 0. : 1.-props.x;
    float slip = props.w;
    vec2 local = vec2(u*1.09,v*.348);
    info = vec3(local,0.);
    // He peers over the glasses before he loses them. Pivot the
    // fronts forward, keeping both ends tucked behind the ears
    // until the bridge slips completely free.
    float x = clamp(local.x,-.59,.59);
    float t = sat(abs(local.x-x)*2.);
    float ruined = props.z==1. ? move : 0.;
    float tilt = .31*dropping-.271*ruined;
    vec2 shift = vec2(-.156*dropping+.133*ruined,-.093-1.508*dropping+.107*ruined);
    float radius = skull.x*.988;
    float phi = asin(.59/radius)+1.61*t;
    float temple = radius*sin(phi);
    float z = .838*cos(phi)+(1.058-.374*x*x-.143*sq(local.y)-.838*cos(asin(.59/radius)))*sq(1.-t);
    vec2 pos = vec2(t>0.?sign(u)*temple:x,local.y+.048*t);
    float rake = 0.;
    if (slip>0.) {
      float free = smoothstep(.432,.986,slip);
      float seat = mix(1.-smoothstep(.03,.71,t),1.,free);
      float slipIn = smoothstep(.0,.43,slip)*seat;
      float tip = .786*slipIn;
      pos.y += local.y*(cos(tip)-1.);
      shift += vec2(.019,.174)*slipIn+vec2(.318,1.391)*free;
      tilt -= .089*slipIn+.453*free;
      rake = sin(tip);
      z += .093*slipIn-local.y*rake+.06*free;
    }
    p = vec3(rot(-tilt)*pos+shift,z+.083*ruined);
    N = vec3(x*.778+5.73*sign(u)*t,local.y*.4-.08+rake,1.);
  } else if (which==KNIT) {
    p = vec3(n.x*.842,-.563+n.y*.584,n.z*.811);
    if (p.y>-.59) p.y = -.59;
    p.xy = rot(.093)*p.xy;
    N.xy = rot(.093)*N.xy;
  } else if (which==CUFF) {
    vec2 b = ring(v*pi);
    p = vec3(.848*r.y,-.612+.084*b.y,.826*r.x);
    p.xz *= 1.+.061*b.x;
    N = vec3(r.y*b.x,b.y,r.x*b.x);
    p.xy = rot(.093)*p.xy;
  } else if (which==BAND) {
    float t = a*.528;
    vec2 b = ring(v*pi);
    p = vec3(sin(t)*(.952+.046*b.x),-cos(t)*(1.089+.048*b.x),.019+.106*b.y);
    // One end of the headband still feeds into the crushed left
    // earcup. Let its top disappear into the fold at his temple.
    float remnant = move*(1.-smoothstep(-1.,-.47,u));
    p += remnant*vec3(.147,.163+.136*seat.z,.371);
    p.x -= move*.099*bell((u+.612)/.228);
    N = vec3(sin(t)*b.x,-cos(t)*b.x,b.y);
  } else if (which==EAR) {
    // Only the dented left cup survives the merger. It tilts towards
    // the audience with its owner as he prepares to interrupt.
    float cuff = (1.-step(.0,s))*move;
    vec3 disk = vec3(.159,.258,.207)*n;
    disk.x *= 1.+.16*cuff;
    disk.y *= 1.-.072*cuff;
    disk.x += .034*cuff*bell((n.y+.156)/.28);
    float angle = cuff*(.207-.354*seat.z);
    mat2 tip = rot(angle);
    mat2 turn = rot(-.643*cuff);
    disk.xz = turn*disk.xz;
    disk.xy = tip*disk.xy;
    p = vec3(.941*s,.046,.034)+disk+vec3(.146,.202,.351)*cuff;
    N = n/vec3(.159,.258,.207);
    N.xz = turn*N.xz;
    N.xy = tip*N.xy;
  } else if (which==POM) {
    p = vec3(.102,-1.146,.0)+.125*n;
  } else {
    p = vec3(.247,-.991,.0)+n*vec3(.241,.224,.225);
  }
  if (which!=GLASS) p.y -= move*.116;
  return p;
}

void main() {
  uv = chart.xy;
  part = int(chart.z);
  side = chart.w;
  vec3 N, p;
  detail = vec3(0.);
  if (part==SHELL) p = egg(uv,N);
  else if (part<=LOWER) p = globe(uv,part,side,N,detail);
  else if (part==BROW) p = eyebrowTube(uv,side,N);
  else if (part<=TONGUE) p = jawPart(uv,part,side,N);
  else p = accessories(uv,part,side,N,detail);
  local = p;
  // Apply the same tissue and jaw deformations to every attached piece.
  if (material.z>.001) {
    float phase = lamp.w*1.7+action.x*19.;
    vec2 f = vec2(sin(5.6*p.y+phase+p.z),cos(5.4*p.x+phase*.694));
    p.xy += material.z*(.019*f+.016*p.xy*(f.y+material.w));
  }
  float h = 1.+latch()*smoothstep(.13,.98,p.y);
  vec3 deform = vec3(inversesqrt(skull.z),skull.z*h,1.);
  normal = normalize(basis*(N/deform));
  point = basis*(p*deform);
  float lens = 1.-.111*point.z;
  // A volume-preserving dimple in camera space. The centre sinks
  // exactly under the point, the displaced material rises in a lip.
  // d/du ((u-1) exp(-u)) = (2-u) exp(-u), for the new normal.
  if (touch.z>.001 && point.z>0. && part<=TONGUE) {
    vec2 projected = point.xy/lens;
    vec2 offset = (projected-touch.xy)/touch.w;
    float u = dot(offset,offset);
    float press = .483*touch.z*exp(-u)*smoothstep(.0,.24,point.z);
    float h = press*(u-1.)*touch.w;
    normal.xy -= 2.*press*(2.-u)*offset*normal.z/lens;
    point.z += h;
    lens = 1.-.111*point.z;
    point.xy = lens*projected;
  }
  q = point.xy;
  vec2 film = box.xy*lens+point.xy*box.z;
  gl_Position = vec4(film/stage*vec2(2.,-2.),-.54*point.z,lens);
}`
