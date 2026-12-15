import { surface } from './surface.js'

// There is one more voice in the room. Each crown is turned a few
// degrees in its seat. Both rows recede toward the hinge at either end.
// Distances in key heights, y=0 where the moving cap meets its shadow.
export const bite = surface + /* glsl */`
vec4 crown(float x, float y, float row, float bend) {
  float phase = x*(3.066+.788*bend)+.064+.33*row;
  float index = floor(phase);
  float seed = sin(index*91.24+.543*row);
  float height = .113+.014*seed-.013*row;
  float width = .132-.009*row;
  vec2 p = vec2((fract(phase)-.5)*.27,y);
  p *= rot(seed*.064-.09*bend*sign(x));
  p.x *= .96+.075*p.y/height;
  float d = box2(p,vec2(width,height),.056);
  vec2 b = p/vec2(width,height);
  float flank = sq(b.x);
  float bevel = smoothstep(-.04,0.,d);
  vec3 n = normalize(vec3(b.x*(.29+.364*flank+.61*bevel),b.y*(.41+bevel),1.));
  float key = sat(dot(n,normalize(vec3(-.49,-.666+.81*row,.75))));
  float bright = .647+.24*key-.217*bend-.172*flank+.047*seed;
  vec3 c = vec3(.989,.851,.657+.038*seed)*bright;
  c = mix(c,vec3(.461,.046,.051),fall(-.87,-.087,b.y)*.84);
  c += vec3(.231,.041,.027)*sq(flank);
  c += ivory*.22*bell((b.y-.61)/.379);
  float strip = (n.x+.137+.06*n.y)*9.;
  c += ivory*.506*bell(strip)*bell((n.y-.197)*6.1);
  c += vec3(.264,.268,.309)*bevel*sat(n.y);
  // The very edge of a crown transmits light from its neighbour. A
  // thinner, blue line of sky lives in the enamel over that colour.
  float root = bell((b.y+.619+.26*flank)*5.6);
  c *= 1.-.169*root;
  float lip = bell((b.y-.679+.158*flank-.04*seed)/.222);
  c += mix(vec3(.357,.184,.119),vec3(.097,.213,.393),sat(.24+.8*b.x))*lip;
  c += vec3(.664,.859,1.)*bell((n.x-.194)/.082)*bell((n.y+.061)/.279)*.318;
  c *= .981+.044*noise(vec2(x*126.,y*19.)+.08*sin(71.*b.x));
  return vec4(c,cover(d));
}

void main() {
  float mass = material.x;
  float mouth = material.y;
  float room = material.z;
  float scale = min(box.z/(-2.*box.w),2.19);
  float y = .5*q.y+.25;
  float x = scale*q.x;
  float width = scale*(.623+.243*mass-.046*mouth);
  float u = x/width;
  float bend = u*u;
  float arc = sqrt(max(0.,1.-bend));
  float opening = room*(.393+.596*mouth)*mass;
  float chin = (opening+.18)*arc-.18;
  float lower = chin-y;
  float d = max(-lower,max(-y-.113,abs(x)-width));
  if (d>.039) discard;

  float fold = .092*sin(7.*x+lamp.w)+.07*sin(17.*u+1.1);
  vec3 c = vec3(.042,.006,.014)+vec3(.212,.016,.018)*bend;
  // The tongue pushes up against the lower incisors on the second word.
  vec2 tip = vec2((x+.048+.091*sin(lamp.w*4.2))/.844,(lower-.077)/(.248+.09*lamp.z));
  tip.y += .053*cos(tip.x*4.98);
  float muscle = length(tip)-1.;
  vec3 tongue = mix(vec3(.306,.019,.038),vec3(.823,.162,.208),sat(tip.y));
  tongue *= (.947-.26*bell(tip.x/.069)+.13*noise(tip*38.))*(1.-.238*abs(tip.x));
  tongue += vec3(.743,.453,.402)*bell((muscle+.157)*19.)*fall(.5,.82,abs(tip.x));
  c = mix(c,tongue,cover(muscle*.193)*smoothstep(.25,.442,opening));

  float root = .063-.041*bend+.01*fold;
  vec4 bottom = crown(x,lower-.058,1.,bend);
  vec4 top = crown(x,y-root,0.,bend);
  c = mix(c,bottom.rgb,bottom.a*smoothstep(.225,.393,opening));
  c = mix(c,top.rgb,top.a);
  // A tiny bead of tension between upper and lower rows.
  float thread = x-.837-.079*sin(4.61*y+lamp.w*1.27)-.04*mouth;
  float wet = fall(.003,.006+aa,abs(thread));
  c += vec3(.589,.447,.412)*wet*smoothstep(.34,.538,opening)*smoothstep(.074,.18,y);
  float snag = x+.611+.068*mouth-.042*fold;
  float pinch = sat((y-.157)/max(.05,chin-.373));
  float strand = (snag-.063*pinch)*(.351+3.2*pinch*(1.-pinch));
  float adhesion = smoothstep(.13,.212,y)*smoothstep(.184,.273,lower);
  c += vec3(.582,.712,.799)*bell(strand/(.005+.36*aa))*adhesion;
  float seam = .081+.016*bend+.014*sin(x*21.1)+.015*fold;
  float lip = lower-seam;
  vec3 n = normalize(vec3(.336*u,-(lip+.046)*28.,1.));
  vec3 gum = gel(n,vec2(x,y)*.91,lamp.z);
  gum += vec3(.354,.038,.057)*bell((lip+.04)*19.);
  c = mix(c,gum,fall(-.008,.012,lip));
  c *= .21+.79*smoothstep(-.005,.136,y);
  c *= .756+.244*arc;
  c += vec3(1.,.14,.069)*.283*bell(d*139.);
  float a = cover(d);
  pixel = vec4(c*a,a);
}`
