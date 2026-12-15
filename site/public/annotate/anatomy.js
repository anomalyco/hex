// Units are local to a head: y down, z toward camera, radius 1 from
// crown to equator. The skin and its cast shadows use the very same
// attachment curves as the eyeballs, brow tubes, lids, lips and teeth.
import { labels } from './mesh.js'

export const bones = labels + /* glsl */`
uniform mat3 basis;
uniform vec4 skull;   // width, taper, stretch, eye spacing
uniform vec4 look;    // gaze, pupil dilation, eye size
uniform vec4 lids;    // upper left/right, lower left/right
uniform vec4 brow;    // lift L/R, angle L/R
uniform vec4 arch;    // arch L/R, brow weight, visible
uniform vec4 mouth;   // aperture, width, rounded vowel, smile
uniform vec4 jaw;     // lateral shift, tension, smirk, drop
uniform vec4 props;   // shades, flash, prop, slip
uniform vec4 rim;     // light colour, azimuth
uniform vec4 touch;    // projected contact, force, radius
uniform vec4 seat;     // depth, immersion of the host, resistance, solo
uniform vec4 action;  // identity, third eye, fusion, opacity

float latch() { return .201*smoothstep(.17,.963,mouth.x)+.081*jaw.w; }
vec2 sizeAt(float y) {
  float cheek = smoothstep(-.09,.83,y);
  float lift = .036*sat(mouth.w)*bell((y-.31)/.224);
  return vec2(skull.x*(1.-skull.y*y)*(1.+lift-.23*latch()*cheek),.853*(1.-.073*y));
}
float skin(vec2 xy) {
  vec2 q = sizeAt(xy.y);
  return q.y*sqrt(max(.0001, 1.-sq(xy.x/q.x)-sq(xy.y)));
}
vec2 root(float side) {
  return side==0. ? vec2(.019*sin(action.x*4.),-.634) : vec2(skull.w*.914*side,-.103);
}
vec2 socket(float side) {
  if (side==0.) return vec2(.138,.142);
  float twist = sin(31.*action.x)*side;
  return vec2(.159,.199)*look.w*(1.+.193*action.z*twist);
}
vec2 eyelid(float side, float x) {
  float top = side<0.?lids.x:lids.y;
  float bottom = side<0.?lids.z:lids.w;
  float angle = side<0.?brow.z:brow.w;
  if (side==0.) { top = 1.-action.y; bottom = .038; angle = 0.; }
  float seam = .134+.071*(1.-x*x) - angle*x*side*.135;
  float hi = mix(-1.08+.127*x*x-angle*.359*x*side,seam+.012,sat(top));
  float lo = mix(1.043-bottom*.927,seam-.012,smoothstep(.52,1.,top));
  return asin(clamp(vec2(hi,lo),-1.,1.));
}
vec2 eyebrow(float side, float t) {
  float tilt = side<0.?brow.z:brow.w;
  float lift = side<0.?brow.x:brow.y;
  float curve = side<0.?arch.x:arch.y;
  vec2 p = root(side);
  p.x += side*(t*.151+.004);
  p.y -= .274*look.w+.046+.106*lift;
  p.y -= .164*curve*(1.-t*t) + t*.11*tilt;
  return p;
}
float span() {
  return (.196+.083*mouth.y+.119*mouth.x*(.57+.43*mouth.y)+.029*max(mouth.w,0.))*(1.-.49*mouth.z);
}
float hinge() { return .308+.014*mouth.x; }
vec2 lips(float x) {
  float f = max(0., 1.-x*x);
  float y = hinge()-.107*mouth.w*x*x-.067*jaw.z*x*(.56+.44*abs(x));
  float h = (.376+.051*material.z)*mouth.x*(1.+.208*mouth.z);
  return y+vec2(-(.024+.071*mouth.z+.036*jaw.w)*mouth.x*pow(f,.54),
    h*pow(f,mix(.712,.53,mouth.z)));
}
float incision(vec2 p) {
  float w = span();
  float u = clamp((p.x-jaw.x)/w,-1.,1.);
  vec2 y = lips(u);
  float x = abs(p.x-jaw.x)-w;
  float m = (y.y-y.x)*1.41*abs(u)/w;
  if (x>.0) return length(vec2(x,p.y-y.x));
  return max(y.x-p.y,(p.y-y.y)*inversesqrt(1.+m*m));
}
`
