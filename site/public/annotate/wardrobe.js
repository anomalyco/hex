// Black acetate, prescription wire, ribbed wool and spun metal. These
// materials are on the turned meshes; none are sprites over the face.
export const wardrobe = /* glsl */`
uniform sampler2D coasts;
vec4 shades(vec3 n,vec3 v) {
  bool scholar = props.z==1.;
  float side = sign(detail.x);
  vec2 g = vec2(abs(detail.x),detail.y);
  vec2 b = g - vec2(.301,.0);
  float span = scholar ? .205 : .245;
  float lift = b.y + b.x*(scholar ? 0. : .115);
  float rad = mix(.062,.139,smoothstep(-.15,.08,lift));
  vec2 a = vec2(b.x*(1.+.186*lift),lift);
  float lens = box2(a,vec2(span,.194),scholar ? .099:rad);
  float nose = stroke(g,vec2(0.,-.062),vec2(.052,-.05));
  if (scholar) {
    lens = length(a)-span;
    nose = abs(length((g-vec2(0.,-.019))*vec2(1.,1.39))-.107);
    if (g.y>-.029) nose = 1.;
  }
  float stop = scholar ? mix(1.059,.633,material.z) : 1.059;
  float arm = stroke(g,vec2(.300+span,-.103),vec2(stop,-.077));
  float bar = min(nose,arm);
  float thickness = scholar ? .0157:.032;
  float line = min(abs(lens),bar)-thickness;
  float alpha = cover(line);
  float fade = scholar ? 1.-.172*smoothstep(.591,.88,material.z) : smoothstep(.15,.56,props.x);
  fade *= fall(.794,1.01,props.w);
  if (lens>aa && alpha<.001 || fade<.001) discard;
  float u = lens/thickness;
  float bevel = smoothstep(.2,1.,abs(u));
  vec2 t = normalize(vec2(dFdx(lens),-dFdy(lens))+vec2(1e-6));
  vec3 N = normalize(n + vec3(t,0.)*bevel*sign(u)*1.19);
  if (bar<abs(lens)) N = normalize(n+vec3(0.,g.y<-.1?-.674:.27,0.));
  vec3 R = reflect(-v,N);
  float light = sat(.47-.53*N.y);
  float hair = bell((abs(u)-.57)/.27);
  vec3 metal = mix(vec3(.193,.089,.013),vec3(1.,.696,.298),light);
  metal += ivory*(.78*hair*light+.29*pow(sat(dot(N,v)),11.));
  vec3 frame = vec3(.014,.011,.02)+.132*light*vec3(.817,.866,1.);
  frame += .195*vec3(.836,.896,.986)*hair*light;
  frame += .143*area(R,.023,0.);
  frame *= .84+.162*sat(1.-3.*b.y);
  if (props.z<0.) frame += vec3(.164,.311,.481)*light*hair*fall(2.21,3.58,socketMap.w);
  if (scholar) frame = metal*mix(1.,.9,material.z);
  else {
    float stud = length(a-vec2(.244,-.103));
    frame = mix(frame,ivory*(.487+.637*bell((a.y+.111)/.009)),cover(stud-.016));
    frame += vec3(.157,.228,.26)*pow(sat(.46+.54*dot(t,vec2(.84,-.49))),16.)*hair;
    frame += vec3(.73,.536,.31)*bell((stud-.0091)/.0041);
  }
  vec3 glass = vec3(.876,.766,.588);
  if (lens<=aa) {
    vec2 p = vec2(side*a.x,a.y);
    float bend = .07*sq(p.x*3.86)+.092*a.x;
    vec2 room = p+.069*n.xy+.023*point.xy;
    float y = room.y + bend - .068*look.y;
    float glow = returnLight.x;
    vec2 tracer = vec2(side*.439+room.x*1.25,2.32*y);
    vec4 reflection = texture(probe,vec2(.5*tracer.x+.5,.5));
    float curve = y-.046*(reflection.g-.5)*glow;
    float dusk = fall(-.023,.042,curve);
    glass = mix(vec3(.039,.015,.032),vec3(.037,.096,.155),dusk);
    glass += mix(vec3(.48,.082,.034),vec3(.813,.388,.157),dusk)*bell(curve/.073);
    glass += vec3(.893,.592,.424)*bell((curve-.005)/.0068)*.63;
    glass += .644*fibres(tracer,.068);
    // Reflected lettering bends through the two prescription surfaces.
    if (!scholar) {
      vec2 word = (room+vec2(.057,.081))*vec2(-3.29,6.62)+.5;
      word.y += .158*side+sq(room.x*3.71)*.732-.15*look.y;
      float ghost = lettering(word,aa*4.92);
      glass += mix(vec3(.19,.198,.233),vec3(.137,.263,.34),spill.z)*ghost*(1.-material.y);
      glass += vec3(.127,.212,.319)*bell((curve+.127+.147*room.x)/.021)*.484;
    }
    vec2 sun = vec2(-.073-.026*side,-.004);
    float flash = bell(length((room-sun)*vec2(18.,23.)));
    glass += ivory*flash*mix(.914,.49,step(0.,side));
    glass += .537*ivory*returnLight.y*bell((room.y-.104)/.039)*fall(-.174,.138,room.x);
    // A small, real reflection of the approaching Earth.
    if (material.y>.002) {
      vec2 p = (room+vec2(.082+.026*side,.038-.166*props.w))/mix(.059,.117,material.y);
      float r = length(p);
      vec3 s = unitNormal(p);
      s.xy = rot(.315)*s.xy;
      s.yz = rot(.225)*s.yz;
      vec2 uv = vec2(atan(s.x,s.z)*.5,asin(s.y))/pi+.5;
      float land = texture(coasts,uv+vec2(returnLight.z,0.)).r;
      vec3 sky = vec3(.013,.021,.056);
      vec3 reflection = mix(vec3(.029,.195,.462),vec3(.472,.416,.246),land);
      reflection += .324*texture(tissue,p*.17+.08).r;
      reflection *= sat(.378-dot(p,vec2(.842,.65)));
      sky = mix(sky,reflection,fall(.927,1.,r))+ice*bell((r-.962)*14.)*.53;
      sky += vec3(.86,.243,.164)*bell((y-.023)/.014)*.64;
      if (props.z<0.) {
        // Blue hour over the Caribbean. The horizon now belongs to
        // the planet wearing the glasses, not the one on the lenses.
        float worn = fall(.35,2.8,socketMap.w)*smoothstep(.62,.979,socketMap.z);
        vec2 ray = vec2(room.x,y)+n.xy*.091;
        float curve = ray.y+.329*sq(ray.x)-.021;
        vec3 edge = mix(vec3(.033,.024,.064),vec3(.014,.126,.197),fall(-.03,.056,curve));
        edge += vec3(.184,.408,1.)*.625*bell(curve/.048);
        edge += vec3(.531,.844,.975)*.748*bell((curve+.009)*130.);
        edge += ivory*.913*bell(length((ray-vec2(-.091,-.004))*vec2(18.,32.)));
        vec2 star = floor(room*96.);
        edge += .619*ivory*smoothstep(.984,1.,grit(star))*fall(-.13,-.015,curve);
        sky = mix(sky,edge,worn);
      }
      glass = mix(glass,sky,material.y);
    }
    float slide = p.x + .44*p.y + .08*n.x;
    float blink = bell((slide+.324*side+.835-1.68*props.y)/.23);
    glass += ivory*.39*blink;
    glass += vec3(.406,.532,.847)*.52*bell((slide+.132)*15.);
    glass += vec3(.613,.669,.786)*.63*bell((slide+.201)*57.);
    glass *= .53+.47*fall(-.076,.0,lens);
    if (scholar) glass = vec3(.386,.276,.168)+.192*glass;
  }
  float materialAlpha = cover(lens)*(scholar ? .107:1.);
  return vec4(mix(glass,frame,alpha),fade*max(materialAlpha,alpha));
}

vec4 textile(vec3 n,vec3 v) {
  float x = 2.*uv.x-1., y = 2.*uv.y-1.;
  float wet = material.z;
  float front = sat(dot(n,v));
  float l = sat(.43+.63*dot(n,normalize(vec3(-.582,-.741,.453))));
  float dust = grit(floor(local.xy*185.+local.z*36.));
  vec3 c;
  if (part==BAND || part==EAR) {
    float roll = smoothstep(.71,.789,abs(detail.x));
    float turn = pow(1.-front,2.);
    vec3 shell = enamel(n,v,.03,.56)+.06*l;
    vec3 felt = vec3(.037,.037,.046)*(.4+.6*l)+.011*dust;
    if (part==EAR) {
      c = mix(felt,shell,smoothstep(.145,.28,abs(detail.x)));
      c += ivory*bell((abs(detail.x)-.731)/.064)*(.3+.5*l);
      c += rim.rgb*turn*.53;
      c += ice*roll*pow(front,9.)*.33;
      if (side>0.) {
        float stripe = bell((abs(detail.x)-.491)/.184);
        c += vec3(.021,.861,.812)*(stripe*.771+.37*turn)*(1.-wet);
      }
      if (side<0.) {
        float u = abs(detail.x);
        float cuff = smoothstep(.18,.284,u)*fall(.68,.741,u);
        float dent = bell((detail.y+.067)/.16);
        vec3 paint = vec3(.018,.747,.627)*(.176+.707*l+.066*dust);
        paint += ivory*.67*bell((u-.516)/.043)*sat(.32-.64*detail.y);
        paint *= 1.-.407*wet*dent;
        c = mix(c,paint,cuff*.894);
        c += vec3(.016,.917,.834)*turn*(.24+.31*wet);
        c += vec3(.068,.199,.163)*smoothstep(.69,.96,u)*l;
        c *= 1.-.348*bell((u-.785)/.049);
        c += vec3(.287,.058,.023)*wet*sq(sat(detail.y+.12));
        return vec4(c,1.);
      }
    } else {
      c = .63*shell+vec3(.53,.519,.582)*sq(l)*turn;
      c += (1.-wet)*vec3(.04,.923,.851)*(.11+.517*l+.384*turn+.317*bell((detail.y-.33)*6.));
      if (abs(detail.y)<.21) c += ivory*.112;
      if (x<-.464) {
        float exposed = fall(-.813,-.473,x);
        float piping = bell((detail.y+.191)/.133);
        c += vec3(.062,.587,.49)*piping*exposed;
        c = mix(c,vec3(.472,.014,.01)*l,wet*(1.-exposed));
        return vec4(c,1.-wet*(1.-exposed));
      }
    }
  } else if (part==KNOT) {
    vec3 coat = vec3(.456,.079,.135);
    float twirl = sin(23.*atan(detail.y,detail.x)+3.*detail.z);
    c = coat*(.24+.835*l)*(.93+.156*twirl)+.032*dust;
    c += vec3(.593,.216,.286)*pow(1.-front,2.);
  } else {
    float rolled = part==POM ? dot(n,v) : 1.;
    float k = cos(58.*pi*x+.308*sin(69.*y));
    float fiber = .94+.162*k+.098*sin(163.*pi*x-3.*y)+.124*dust;
    c = vec3(.882,.429,.053)*(.27+.785*l)*fiber;
    if (part==POM) c *= .79+.49*dust;
    c += ivory*pow(1.-sat(front*rolled),3.)*.33;
    c += vec3(.268,.139,.066)*pow(l,3.)*(.3+.7*sq(k));
    if (part==KNIT && y>-.043) discard;
  }
  c = mix(c,vec3(.285,.041,.047),wet*.63);
  return vec4(c,1.-smoothstep(.388,.796,wet));
}
`
