// coasts.png is a one-bit equirectangular land mask rasterized from
// Natural Earth (public domain, world-atlas 2.0.2, land-110m). Everything
// else, including the weather and city lights, is computed here.
import { surface } from './surface.js'

export const planet = surface + /* glsl */`
uniform sampler2D coasts;
uniform vec4 eclipse;
uniform vec4 orbit;      // rotation, pitch, cloud drift, alpha
uniform vec4 joins[7];   // position, radius and contact pressure in globe space

uniform sampler2D crayon;
uniform vec4 paper; // lean in the picture, tilt in depth, rotation, opacity

vec4 rings(vec2 p, vec4 base, float cover) {
  // Invert the projection onto the ink plane. Test that fragment
  // against the globe, so even an open underline can go behind it.
  vec2 u = rot(-paper.x)*p;
  u.y /= cos(paper.y);
  vec2 ink = rot(-paper.z)*u;
  float mature = smoothstep(.0,.79,paper.y);
  float z = u.y*sin(paper.y);
  float ground = sqrt(max(.0,1.-dot(p,p)));
  float front = smoothstep(-.046,.034,z-ground);
  float seen = 1.-cover*mature*(1.-front);
  float r = length(u);
  vec2 uv = .5+.2*ink;
  vec4 pigment = texture(crayon,uv);
  float haze = textureLod(crayon,uv,2.76).a;
  float shadow = textureLod(crayon,uv-vec2(.007,.014),2.17).a;
  float sky = fall(1.482,1.63,length(p))*fall(2.157,2.471,r);
  float alpha = seen*sky*paper.w;
  float sheen = .5+.5*dot(normalize(u+vec2(.0001)),vec2(cos(3.*paper.z),sin(3.*paper.z)));
  float fire = pow(sat(sheen),34.);
  vec3 c = mix(pigment.rgb,vec3(1.,.264,.107)+vec3(.34,.52,.39)*fire,mature);
  vec3 light = vec3(1.,.131,.032)+fire*vec3(.63,.721,.472);
  float dust = texture(tissue,uv*11.).g;
  float grit = (.192+dust)*mature;
  base.rgb *= 1.-.73*shadow*alpha*cover*mature;
  float a = sat(pigment.a*(1.+grit))*alpha;
  vec4 paint = vec4(c*a,a);
  paint.rgb += light*alpha*mature*haze*(.39+.78*fire+.45*grit);
  return paint+base*(1.-paint.a);
}

float zone(vec2 place, vec2 centre, vec2 span) {
  vec2 p = (place-centre)/span;
  return exp(-dot(p,p));
}

// The weather follows the planet, with separate drift at each height.
// Wind the fronts around a moving low off the Atlantic coast. Sampling
// the same field towards the sun places the shadow just below the cloud.
vec2 weather(vec2 uv, float humidity) {
  float age = orbit.z-.043;
  vec2 p = uv+vec2(age*.59,.0);
  vec2 storm = vec2(.394-.21*age,.387+.082*age);
  vec2 d = (p-storm)*vec2(1.76,1.);
  float k = length(d);
  float wind = 3.77*fall(-.006,.077,k);
  vec2 whirl = rot(-wind-2.1*age)*d;
  vec2 a = (whirl-d)/vec2(1.76,1.)+p;
  vec4 gust = texture(tissue,vec2(2.,2.)*a+vec2(.167,.746));
  vec2 curl = rot(4.19*gust.r+.867*sin(p.y*29.))*(gust.ba-.5);
  float jet = smoothstep(.047,.328,abs(a.y-.5));
  a.y += .014*sin(p.x*31.+2.4*sin(14.*p.y))+.043*(gust.r-.5);
  a.x += .014*cos(p.y*54.)*jet+.012*(gust.r-.56);
  float front = texture(tissue,a*vec2(5.,5.)+.007*curl).r;
  vec2 ribbon = a+.007*curl+.009*front;
  float fine = texture(tissue,ribbon*vec2(13.,17.)-vec2(.3*age,.31)).r;
  float high = texture(tissue,a*vec2(9.,23.)+.011*curl+vec2(.26*age,.734)).r;
  float mass = .41*gust.r+.38*front+.21*fine;
  float stream = smoothstep(.474,.787,mass+.086*jet+.104*(humidity-.57));
  float silk = smoothstep(.545,.82,.73*high+.27*front)*(.243+.583*jet);
  float cyclone = 0.;
  if (k<.076) {
    // A broken eyewall. Let the fronts feed into it instead of
    // stamping a perfectly white, three-armed spiral on the Atlantic.
    vec2 ridged = whirl+.0027*(gust.ba-.5)+.007*(fine-.53);
    float band = atan(ridged.y,ridged.x)+2.15*gust.r+.76*front;
    float crest = sat(.475+.479*cos(3.*band)+.212*sin(7.*band-1.2));
    float shroud = bell((k-.014)/.022);
    float spray = texture(tissue,rot(.43)*a*vec2(42.,61.)+.013*curl).r;
    float breakup = smoothstep(.146,.714,.614*spray+.395*fine);
    cyclone = smoothstep(.003,.012,k)*shroud*(.276+.524*crest+.39*fine)*breakup;
    cyclone += .43*bell((k-.009)/.0045);
    stream *= smoothstep(.007,.033,k);
  }
  return vec2(sat(stream+silk*.53+cyclone),fine);
}

vec3 world(vec2 p, vec3 n, float edgeLight) {
  vec3 s = n;
  s.xy = rot(.315)*s.xy;
  s.yz = rot(orbit.y)*s.yz;
  float lat = asin(clamp(s.y,-1.,1.));
  vec2 uv = vec2(atan(s.x,s.z)*.5,lat)/pi+vec2(.5+orbit.x,.5);
  vec2 place = (fract(uv)-.5)*vec2(360.,-180.);
  vec4 rain = texture(tissue,uv*vec2(3.,2.));
  vec4 rough = texture(tissue,uv*vec2(8.,5.)+vec2(.0,.7));
  vec4 rock = texture(tissue,uv*vec2(16.,9.)+.017*rough.r);
  float ground = .632*rain.r+.274*rough.r+.094*rock.r;
  vec2 geo = uv+(rough.ba-.5)*.0021;
  float land = texture(coasts,geo).r;
  float shelf = textureLod(coasts,geo,2.89).r;
  float shoal = textureLod(coasts,geo,4.37).r;
  // Broad dry belts break into the mountain and river field. Degrees
  // north are positive even though our screen and map run downwards.
  float arid = zone(place,vec2(12,23),vec2(37,10))+
    .86*zone(place,vec2(47,24),vec2(17,11))+
    .82*zone(place,vec2(134,-25),vec2(21,9))+
    .78*zone(place,vec2(81,37),vec2(31,11))+
    .63*zone(place,vec2(-111,33),vec2(12,10))+
    .63*zone(place,vec2(21,-23),vec2(12,11));
  float dunes = smoothstep(.179,.767,arid+.316*(ground-.417));
  float frost = smoothstep(1.044,1.358,abs(lat)+.206*(ground-.507));
  float polar = smoothstep(1.155,1.476,abs(lat));
  float snow = sat(frost+.923*zone(place,vec2(-42,73),vec2(20,12)));
  float hill = abs(rough.r-.54)+.269*abs(rock.r-.48);
  float peaks = smoothstep(.212,.494,hill);
  float woodland = sat(.6-.8*abs(lat)+.78*(ground-.338));
  vec3 earth = mix(vec3(.383,.384,.218),vec3(.04,.207,.134),woodland);
  earth = mix(earth,vec3(.727,.521,.327)+.175*(ground-.45),dunes);
  earth = mix(earth,vec3(.523,.443,.374),peaks*.61);
  earth += dot((rock.ba-.5)+.53*(rough.ba-.5),vec2(.103,.138))+.156*(rock.r-.524);
  earth = mix(earth,vec3(.847,.912,.96),sat(snow+.33*peaks*peaks));
  vec3 ocean = mix(vec3(.015,.072,.152),vec3(.042,.193,.361),ground);
  ocean += vec3(.035,.315,.276)*(.49*shoal+.604*shelf)*(1.-land);
  vec3 col = mix(ocean,earth,land);
  // A projection around the pole, not a knot of longitudes.
  float pack = texture(tissue,rot(-2.*pi*orbit.x)*s.xz*.716).r;
  vec3 icecap = mix(vec3(.37,.613,.84),vec3(.947,.962,.996),sat(pack*1.46));
  col = mix(col,icecap,polar);

  // A fine light network under the cloud shadow. Concentrate the
  // brightest pools on populated coastal plains and the Nile valley.
  vec2 pin = uv*vec2(1327.,643.);
  float centre = grit(floor(pin));
  float town = smoothstep(.746,.98,centre);
  float rim = bell((shoal-.725)/.207);
  float cities = (rim+.61*rough.g+.46*rock.g+.08)*land*(1.-frost);
  float nile = zone(place,vec2(31.,25.),vec2(1.3,9.3));
  float density = (.29+ground*1.2)*(1.-.958*dunes)+2.6*nile;
  float neon = town*cities*density*(.61+1.53*rain.g);
  vec3 dark = vec3(.004,.011,.032)+col*.039+
    vec3(.984,.557,.203)*(neon+.043*cities*density);

  vec3 sun = normalize(vec3(-.93,-.456,.427));
  float facing = dot(n,sun);
  vec2 cloud = weather(uv,1.-dunes);
  vec2 low = weather(uv+vec2(-.00143,-.001783),1.-dunes);
  float cover = cloud.x*(1.-polar);
  float lit = sat(facing);
  col *= 1.-.43*low.x*(1.-polar);
  float glitter = sat(dot(n,normalize(sun+vec3(0.,0.,1.))));
  float glint = (1.-land)*(.613*pow(glitter,93.)+.126*pow(glitter,19.));
  col += vec3(1.,.899,.69)*(.847+.236*rough.r)*glint;
  float depth = sat(.86+.139*cloud.y+.218*(cloud.x-low.x));
  vec3 vapour = mix(vec3(.427,.671,.941),vec3(1.,.994,.989),depth);
  col = mix(col,vapour*depth,cover);
  dark = mix(dark,vec3(.034,.052,.092),cover*.676);
  // The polar curtain grazes the night side. It belongs to the tilted
  // globe, not the camera, so even the fringe turns under the pencil.
  float angle = 2.*pi*uv.x;
  float band = abs(lat)+.062*sin(angle*4.+.27*lamp.w)+.069*sin(angle*3.)-.031*rain.y;
  float polarLight = bell((band-1.16)/.049)*(.086+.39*rough.g+.319*rock.g);
  dark += mix(vec3(.021,.659,.536),vec3(.207,.216,.622),smoothstep(1.11,1.28,band))*
    polarLight*(.761+.23*sin(51.*angle+.84*lamp.w))*(1.-.43*cover);
  float day = smoothstep(-.152,.198,facing);
  col = mix(dark,col*(.451+.721*sqrt(lit)),day);
  float twilight = bell((facing-.025)/.114);
  col += vec3(.237,.096,.038)*twilight*(.21+.72*cover);
  float air = pow(1.-sat(n.z),2.55);
  float ozone = exp(-15.*max(.0,n.z));
  col += vec3(.141,.471,1.)*(.427*air+.388*edgeLight+.165*ozone)*(.493+.816*lit);
  col += ivory*edgeLight*pow(sat(.5+.56*dot(p,sun.xy)),3.);
  return col;
}

// From the focal plane down, the liquid narrows into a stalk. Its
// end sags as surface tension pulls the next bead clear of the skin.
float neck(vec2 p, float length, float width) {
  float u = sat(p.y/max(.01,length));
  float r = width*(.131+.954*pow(1.-u,7.)+.48*pow(u,8.));
  return distance(p,vec2(0.,clamp(p.y,0.,length)))-r;
}
float unionOf(float a, float b, float k) {
  float h = sat(.5+.5*(a-b)/k);
  return mix(a,b,h)-k*h*(1.-h);
}

float dew(vec2 p, float scale, float age, float phase) {
  float cycle = fract(age*.523+phase);
  float swell = smoothstep(.042,.694,cycle);
  float tail = .63*fall(.72,.88,cycle)+.37+.63*smoothstep(.884,1.,cycle);
  float size = .031*scale*(.29+.81*swell);
  float chain = scale*(.24+.092*swell)*tail;
  p.x += scale*.008*sin(4.*age+p.y*11.+phase*3.)*p.y;
  float strand = neck(p,chain,.047*scale);
  float loose = max(0.,cycle-.723);
  vec2 q = (p-vec2(0.,(.24+.092*swell)*scale+sq(loose)*4.76))*vec2(1.,.797+.213*fall(.51,.68,cycle));
  float bead = length(q)-size*fall(.871,1.,cycle);
  float tip = length(p-vec2(0.,chain))-.016*scale;
  return unionOf(min(tip,strand),bead,.018);
}
void main() {
  float growth = material.z;
  float pulse = material.w;
  vec2 p = q;
  vec2 P = p;
  float fold = smoothstep(.15,.82,growth);
  vec4 warp = textureLod(tissue,.297*p+vec2(.0,.007*lamp.w),4.28);
  vec2 tide = vec2(sin(4.48*p.y-.68*lamp.w),cos(6.11*p.x-1.07*lamp.w));
  p += fold*((.018+.016*pulse)*tide + .011*(warp.r-.521));
  float radius = length(p);
  float d = radius-1.;
  float beads = 1., arrival = 2.;
  float pressure = 0., wall = 0., valley = 0., shelter = 0.;
  // A soft union for the silhouette and a second, independent set of
  // caps for the body. The skin bunches at the foot of each face,
  // stretching between neighbours rather than outlining six disks.
  if (growth>.001) {
    for (int i=0; i<7; i++) {
      vec4 anchor = joins[i];
      vec2 v = p-anchor.xy;
      float k = anchor.w;
      float r = max(.091,anchor.z);
      float b = length(v*vec2(1.033,.959))-.942*r;
      float pad = .218;
      float blend = sat(.5+.5*(b-d)/pad);
      d = mix(d,mix(b,d,blend)-pad*blend*(1.-blend),k);
      vec2 disk = v/r;
      float dish = length(disk*vec2(1.013,.91));
      if (i<6) {
        float reach = (dish-.34)*r+.063*sin(float(i)*3.19+1.13)+.053*tide.y;
        arrival = min(arrival,reach);
      }
      float cap = exp(-sq(dish*.946));
      float tight = 1.008+.164*dot(v,anchor.xy)+.023*sin(8.4*v.y+6.3*v.x);
      float band = dish-tight+.24*(dish-.46);
      float seam = bell(band/.196);
      wall += k*(.282*cap+.008*seam-.03*bell((band-.163)/.217));
      valley += k*(.557*bell((band-.077)/.224)+.138*seam);
      pressure += k*cap;
      float shadow = length((v-vec2(.019,.05))/r*vec2(1.04,.938));
      shelter += k*fall(.647,1.025,shadow);
      if (i==6) {
        float socket = length((disk-vec2(.026,.18))*vec2(1.097,1.034));
        wall += k*(.03*bell((socket-1.082)/.193)-.074*bell((socket-.798)/.195));
        shelter += k*.733*fall(.891,1.188,socket);
      }
    }
    // The edge is slightly scalloped as pressure reaches the rim.
    float crest = sin(14.*p.x-7.*p.y+lamp.w*1.41);
    d -= fold*(.0059*crest+.0038*sin(32.*p.x+15.*p.y-lamp.w*.79));
    if (fold>.391 && P.y>.74 && abs(P.x)<.69) {
      float k = smoothstep(.391,1.,fold);
      vec2 bottom = joins[4].xy;
      vec2 centre = vec2(bottom.x-.034,bottom.y+.154);
      beads = dew(P-centre,.969*k,lamp.w,.763);
      beads = min(beads,dew(P-vec2(-.269,.821),.783*k,lamp.w,0.));
      beads = min(beads,dew(P-vec2(.422,.816),.69*k,lamp.w,.533));
      d = unionOf(d,beads,.076*k+.002);
    }
  }
  vec2 dir = normalize(vec2(dFdx(d),-dFdy(d))+vec2(1e-7));
  float a = cover(d);
  float sun = sat(dot(normalize(p+vec2(.0001)),vec2(-.83,-.55)));
  float edge = exp(min(0.,d)*66.);
  // Contact starts at six different points. The advancing rims touch,
  // trapping a last crescent of ocean in the hollow between them.
  float converted = sat((growth-.148)/.82);
  float pocket = 0., weld = 0.;
  float day = 1.;
  if (converted>.001) {
    vec2 z = rot(-.537)*p;
    z.y += .078*sin(z.x*6.73+.831)+.027*warp.a;
    float bubble = bell(length((z-vec2(.022,.05))*vec2(2.477,7.872)));
    float t = .244+.867*arrival+.046*(warp.r-.553)+.284*bubble;
    float front = converted-clamp(t,.076,.906);
    day = fall(-.057,.043,front);
    weld = bell((front-.003)/.061);
    pocket = bubble*day*smoothstep(.447,.823,converted);
  }
  float depth = .469*sqrt(max(.0001,1.-sq(max(0.,1.+d))));
  // Folds form between adjacent air pockets. Banding their normals,
  // instead of painting highlights on top, lets the wet reflection
  // follow the changing depth of the crease.
  float muscle = .026*sin(7.8*p.x+4.7*p.y+.787*sin(6.7*p.x-3.9*p.y+lamp.w*.9));
  muscle += .024*sin(4.3*p.x-9.2*p.y+.82*sin(5.1*p.y+.41*lamp.w));
  float rope = 0.;
  vec2 v = p+.021*tide;
  float curving = sin(4.1*p.y+1.29*sin(5.13*p.x)+.379*sin(.71*lamp.w));
  vec2 field = vec2(v.x-float(.366)-.084*curving,v.y-.157*sin(4.56*p.x+.67)+.16);
  float seam = min(abs(field.x),abs(field.y+.057*curving));
  float inset = fall(.19,.74,pressure);
  rope = (.021*bell(seam/.017)-.024*bell((seam-.054)/.039))*inset;
  depth += wall+fold*(muscle+rope)+.052*weld;
  vec2 slope = vec2(dFdx(depth),-dFdy(depth))*.77/aa;
  vec3 outer = normalize(vec3(-slope,.976));
  if (beads<.008 && d>-.046 && beads<d+.021) {
    vec2 n = dir*sat(1.+min(.0,beads)*30.);
    outer = normalize(mix(outer,unitNormal(n),smoothstep(-.04,-.002,d)));
  }
  // A much smaller corona once the light comes from inside.
  vec3 air = mix(vec3(.997,.032,.013),vec3(.14,.466,1.),day);
  float halo = exp(-max(d,0.)*mix(36.,15.,day))*(.185+.57*sun);
  halo += (.22+.2*day)*exp(-max(d,0.)*5.)*pow(sun,7.);
  halo *= fall(.19,.39,d);
  // A last point of white light comes over the limb. It bends with
  // the axis the visitor drags; the planet occults the lower rays.
  vec3 sunrise = vec3(0.);
  if (growth<.64 && P.x<-.18 && P.y<-.21 && d>-.18) {
    vec2 pole = vec2(-.728,-.686);
    vec2 dawn = rot(.119*sin(.228*lamp.w)+.348*(orbit.y-.22))*pole;
    vec2 q = rot(-.143)*(P-1.007*dawn);
    float distance = length(q);
    float fog = .05*exp(-distance*6.83)+.318*exp(-distance*14.4);
    float blur = .013+.51*aa;
    float ray = bell(q.y/(.004+.37*aa))*bell(q.x/.167);
    float star = bell(q.x/(.004+.39*aa))*bell(q.y/.094);
    float point = 1.5*bell(distance/blur)+.848*bell(distance/.031);
    float occlusion = fall(.0,.29,growth)*smoothstep(-.087,.002,d);
    sunrise = occlusion*(vec3(.514,.728,1.)*(2.45*fog+.657*ray+.627*star)+
      vec3(1.,.984,.916)*point+vec3(.879,.524,.428)*.283*bell(distance/.047));
    sunrise *= fall(.17,.372,distance);
  }
  if (a<.001 && halo<.001 && paper.w<=.0) discard;
  vec3 col = vec3(0.);
  if (a>.001) {
    if (day>.001) {
      vec2 sea = P*(1.-.069*weld-.047*fold)+.021*fold*tide;
      col = world(sea,unitNormal(sea),edge);
      if (eclipse.z>.01) {
        // A continental-scale contact shadow, a little east of noon.
        vec2 uv = rot(-eclipse.w)*(P-eclipse.xy)/eclipse.z;
        vec2 lens = vec2(abs(uv.x),uv.y);
        float glass = box2(lens-vec2(.341,.0),vec2(.297,.226),.107);
        float arm = stroke(lens,vec2(.596,-.109),vec2(.989,-.083))-.034;
        float shade = fall(-.037,.117,min(glass,arm));
        col *= 1.-vec3(.794,.739,.646)*shade*smoothstep(.794,1.213,eclipse.z);
      }
      vec3 deep = vec3(.033,.276,.689)+.264*warp.r+vec3(.17,.294,.483)*sun;
      col = mix(col,deep,.75*pocket);
      col *= 1.-sat(.429*shelter+.413*weld);
    }
    if (growth>.001) {
      vec3 shell = gel(outer,P,pulse);
      float thin = sat(.149-.123*pressure+.604*warp.r);
      float rim = fall(.0,.12,abs(d));
      shell *= (1.-.513*sat(valley))*(1.-.391*sat(shelter));
      shell += vec3(.536,.023,.012)*pow(rim,2.)*(.116+.71*sun)*thin;
      shell += vec3(1.,.206,.151)*edge*(.276+.63*sun);
      shell += vec3(.481,.133,.207)*rim*sat(dot(dir,vec2(.62,.76)))*thin;
      shell += vec3(.717,.154,.079)*weld*(.337+.813*sat(-outer.y));
      // A taut transparent film spans two dull, blood-filled folds.
      // Curl the reflection around the folds rather than whitening
      // the valleys themselves. The outer edge echoes the old enamel.
      vec3 reflection = reflect(vec3(0.,0.,-1.),outer);
      float meniscus = sat(valley+.127*warp.r);
      float gloss = bell((reflection.y+.273-.331*reflection.x)/.069);
      float tooth = bell((reflection.y+.563+.13*reflection.x)/.023);
      float crescent = smoothstep(.153,.787,outer.x)*bell((outer.z-.49)/.227);
      shell += mix(vec3(.341,.052,.029),vec3(.495,.629,.936),crescent)*
        (.292*gloss+tooth*.183)*meniscus*sat(reflection.z+.427);
      shell += vec3(.167,.184,.312)*crescent*(.368+.347*thin);
      shell += vec3(.063,.129,.237)*bell((d+.037)/.013)*sq(sat(dir.x+.238*dir.y));
      shell += vec3(.173,.041,.032)*pow(sat(dot(outer,vec3(.431,.536,.721))),19.)*sq(thin);
      float pool = fall(-.017,.013,beads)*smoothstep(-.039,-.004,d);
      shell += pool*(vec3(.367,.038,.024)+ivory*.86*pow(sat(dot(dir,vec2(-.64,-.76))),29.));
      col = mix(col,shell,1.-day);
    }
    col += lamp.z*sat(dot(dir,lamp.xy))*pencil*exp(min(d,0.)*12.);
    col += (grit(floor(gl_FragCoord.xy))-.5)*.014;
  }
  vec4 outside = vec4(air*halo*(.48+.33*day),sat(halo*.61));
  pixel = mix(outside,vec4(min(col,vec3(1.)),1.),a)*orbit.w;
  float light = sat(max(sunrise.z,sunrise.r));
  pixel += orbit.w*vec4(sunrise,light*(1.-pixel.a));
  if (paper.w>.0) pixel = rings(P,pixel,a);
}`
