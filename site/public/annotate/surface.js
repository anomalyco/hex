// Stage units are hundredths of the hero's resting radius. Each draw
// covers one little patch of the stage, with the same pixel footprint
// for the character, its outline, and the accessories in front of it.
export const vertex = /* glsl */`#version 300 es
uniform vec2 stage;
uniform vec4 box;
out vec2 q;
void main() {
  vec2 v = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2. - 1.;
  bool plate = box.w<0.;
  q = plate ? v : v*box.w;
  vec2 point = box.xy + (plate ? v*vec2(box.z,-box.w) : q*box.z);
  gl_Position = vec4(point / stage * vec2(2., -2.), 0., 1.);
}`

export const surface = /* glsl */`#version 300 es
precision highp float;
precision highp int;
in vec2 q;
out vec4 pixel;
uniform float aa;
uniform vec4 box;
uniform vec4 lamp; // point on the shell, red pencil intensity, elapsed seconds
uniform vec4 material; // lacquer, space, tissue, beat
uniform sampler2D tissue;
const vec3 key = vec3(-.5, -.6, .62);
const vec3 ivory = vec3(.977, .956, .898);
const vec3 pencil = vec3(1., .213, .132);
const vec3 ice = vec3(.29, .55, 1.);
const float pi = 3.14159265;
float sat(float n) { return clamp(n, 0., 1.); }
float sq(float n) { return n*n; }
float fall(float a, float b, float x) { return 1.-smoothstep(a,b,x); }
float bell(float x) { return exp(-x*x); }
float dot2(vec2 v) { return dot(v,v); }
float cover(float d) { return fall(-aa, aa, d); }
float box2(vec2 p, vec2 halfSize, float r) {
  vec2 d = abs(p) - halfSize + r;
  return length(max(d,0.)) + min(0.,max(d.x,d.y)) - r;
}
float stroke(vec2 p, vec2 a, vec2 b) {
  vec2 l = b-a;
  return length(p-a-l*sat(dot(p-a,l)/max(1e-6,dot(l,l))));
}
float oval(vec2 p, vec2 r) {
  vec2 e = p/r;
  float k = length(e);
  return (k-1.) * max(.0001,k) / max(length(e/r),.0006);
}
mat2 rot(float a) {
  float c = cos(a), s = sin(a);
  return mat2(c,s,-s,c);
}
float grit(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * vec3(.1031,.1030,.0973));
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f*f*(3.-2.*f);
  return mix(mix(grit(i),grit(i+vec2(1,0)),f.x),
             mix(grit(i+vec2(0,1)),grit(i+vec2(1)),f.x),f.y);
}
vec3 unitNormal(vec2 p) {
  return normalize(vec3(p,sqrt(max(.001,1.-dot2(p)))));
}
// One sheet of translucent, lacquered gel. Membranes and the faces
// pressing through them use the same coordinates. The coarse folds
// actually bend the highlights; the capillaries are below the varnish.
vec3 gel(vec3 normal, vec2 p, float pulse) {
  vec2 flow = vec2(.008*sin(1.11*lamp.w), .006*cos(.95*lamp.w));
  vec4 tissue0 = texture(tissue,.421*p+flow+vec2(.27,.87));
  vec4 tissue1 = texture(tissue,p*.858-.67*flow+.026*tissue0.r);
  vec2 fold = tissue0.ba-.5+.36*(tissue1.ba-.5);
  float surface = .71*tissue0.r+.29*tissue1.r;
  float nerve = tissue0.g+.412*tissue1.g;
  float tide = .5+.5*sin(dot(p,vec2(5.4,8.6))-.83*lamp.w+surface*4.4);
  float ribbon = sin(44.*p.x+12.*p.y+14.*surface+.41*tide);
  vec3 n = normalize(normal-vec3(fold*(.182+.047*pulse)+.008*ribbon,0.));
  vec3 r = reflect(vec3(0.,0.,-1.),n);
  float side = sat(1.-n.z);
  float l = dot(n,vec3(-.642,-.711,.276));
  float light = sat(.238+.816*l);
  float thin = sat(.18+.97*surface+.16*tide-.24*nerve);
  vec3 col = mix(vec3(.092,.009,.018),vec3(.421,.036,.029),thin*(.38+.767*light));
  col *= .84+.2*surface;
  col += vec3(.19,.014,.013)*sq(light);
  col += vec3(.029,.019,.042)*sat(dot(n,vec3(.33,.862,.353)));
  col += vec3(.073,.031,.024)*sq(tide)*light;
  // Light that has passed through the sheet lights the far side of
  // a fold. The red line and the pale reflection never travel as one.
  float back = sat(.6-.57*l);
  float through = pow(side,1.66)*(.297+.372*thin+.249*back);
  col += through*vec3(.637,.057,.067);
  col += vec3(1.,.025,.017)*sq(nerve)*(.267+.419*pulse)*(.32+.8*tide);
  col += vec3(.093,.026,.025)*nerve*tide;
  col += pulse*vec3(.142,.013,.003)*(.4+.6*thin);
  // The long ceiling bank, a small white card and two coloured rims.
  float soft = sat(dot(n,normalize(vec3(-.724,-.849,1.68))));
  float hard = sat(dot(n,normalize(vec3(-.619,-.651,1.242))));
  float kicker = sat(dot(n,normalize(vec3(.694,-.488,.813))));
  float cool = sat(dot(n,normalize(vec3(.813,.37,.499))));
  vec2 strip = rot(-.595)*(r.xy-vec2(-.438,-.756));
  float reflected = fall(-.052,.041,box2(strip,vec2(.389,.087),.079))*smoothstep(-.1,.42,r.z);
  float pane = bell((r.y+.369-.11*r.x)/.044)*smoothstep(.18,.65,r.z);
  float rail = bell((r.y-.44-.16*r.x)/.11)*fall(-.4,.064,r.z);
  float wet = sat(.391+.61*surface+.226*light);
  col += vec3(.389,.192,.141)*pow(soft,18.)*wet;
  col += vec3(1.,.874,.787)*(1.194*pow(hard,136.)+.72*reflected+.16*pane)*wet;
  col += vec3(.859,.469,.498)*(.916*pow(kicker,89.)+.176*rail)*wet;
  col += vec3(.674,.531,.774)*.42*pow(cool,70.);
  col += vec3(.592,.078,.059)*bell((n.z-.24)/.074)*sat(-n.x+.24);
  col += vec3(.173,.068,.064)*sq(1.-side)*sat(.34+r.y)*.18;
  return col;
}`
