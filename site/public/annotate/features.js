// Studio cards stay bolted to the room as the performer turns. Lighting
// and contact are evaluated on the actual surface, in camera coordinates.
export const studio = /* glsl */`
uniform sampler2D probe;
uniform vec3 returnLight; // backlight, bounce from the key, orbital position

// See the real heading twice: once on the page and once backwards in
// the curved lacquer. Sample the mip that the cornea can resolve.
uniform sampler2D mould;
uniform vec3 spill; // visible type, soft consonants, chrome
float lettering(vec2 p, float footprint) {
  vec2 range = min(p,1.-p);
  float edge = smoothstep(.003,.069,min(range.x,range.y));
  vec2 sz = vec2(textureSize(mould,0));
  float lod = log2(max(1.,sz.x*footprint));
  float ink = textureLod(mould,clamp(p,0.,1.),lod).r;
  return edge*ink*spill.x*fall(5.8,8.2,lod);
}
vec3 fibres(vec2 p, float rough) {
  vec4 rays = texture(probe,vec2(.5*p.x+.5,.5));
  float near = p.y+.5;
  float r = mix(.014,.061,rough);
  float spread = fall(0.,r*2.1,max(rays.r-near,near-rays.b));
  float strand = bell((near-rays.g)/r);
  float wisp = bell((near-rays.r)/r)+.77*bell((near-rays.b)/r);
  vec3 fiery = mix(vec3(.956,.142,.071),vec3(1.,.46,.126),rays.a);
  float cool = bell((near-rays.r)/(r*.88));
  return (fiery*(.21*spread+.263*wisp)+vec3(1.,.71,.426)*.896*strand+vec3(.169,.39,.716)*.656*cool)*
    (.73+.44*rays.a)*returnLight.x;
}
float card(vec3 ray, vec3 light, vec2 size, float roundness) {
  vec3 z = normalize(light);
  if (dot(ray,z)<.03) return 2.;
  vec3 x = normalize(vec3(-z.y,z.x,0.));
  vec3 y = cross(z,x);
  vec2 v = vec2(dot(ray,x),dot(ray,y)) / max(.025,dot(ray,z));
  return box2(v,size,roundness);
}

// The key is a long diffused panel with two leaves. A cooler vertical
// book light gives the opposite side of the black shell a contour, and
// the flag between the two keeps a strip of true black at the temples.
vec3 area(vec3 ray, float softness, float warp) {
  float front = card(ray,vec3(-.566,-.832,-.425),vec2(.302,.078),.067)+warp;
  float diffuser = card(ray,vec3(-.618,-.741,-.374),vec2(.501,.238),.188);
  float edge = card(ray,vec3(.594,-.747,-.173),vec2(.193,.037),.033)+warp;
  float rail = card(ray,vec3(-.145,-.872,.416),vec2(.552,.047),.042);
  float shade = bell((ray.x+.335)/.027);
  float panel = fall(-.031-softness,.033+softness,front);
  float spill = exp(-max(0.,front)*6.8);
  vec3 c = vec3(1.,.973,.932)*((1.-.269*shade)*.823*panel+.136*spill);
  c += vec3(.117,.141,.181)*fall(-.1,.21,diffuser);
  c += vec3(.236,.299,.41)*fall(-.043-softness,.052+softness,edge);
  c += vec3(.039,.048,.057)*fall(-.084,.126,rail);
  vec2 window = rot(.216)*(ray.xy-vec2(.732,-.11));
  float bank = box2(window,vec2(.053,.442),.052);
  float perimeter = fall(-.439,.026,ray.z)*(.271*bell((bank-.049)/.184)+.432*bell(bank/.056));
  c += vec3(.229,.338,.489)*perimeter;
  return c;
}

vec3 enamel(vec3 n, vec3 v, float roughness, float warm) {
  float facing = sat(dot(n,v));
  float fresnel = 1.-facing;
  vec3 r = reflect(-v,n);
  vec2 direction = normalize(n.xy+vec2(.0001));
  vec2 azimuth = vec2(cos(rim.w),sin(rim.w));
  float up = sat(-.81*n.y-.29*n.x+.17);
  float diff = sat(dot(n,normalize(vec3(-.55,-.88,.516))));
  float falloff = sat(.49+.51*dot(direction,azimuth));
  float mustard = pow(falloff,3.21);
  float horizon = smoothstep(.19,.72,r.y);
  // Charcoal over a warm ground, then a clear coat. A pale edge on
  // the far cheek catches the return through the smoked ceiling.
  vec3 c = vec3(.041,.041,.053)+vec3(.107,.112,.126)*sq(diff);
  c += vec3(.056,.056,.072)*sq(up)*(.43+.59*facing);
  c += vec3(.095,.080,.061)*horizon*fall(.01,.8,n.y)*fresnel;
  c += vec3(.036,.041,.062)*pow(sat(dot(r,normalize(vec3(.364,.327,.721)))),7.);
  c += vec3(.018,.013,.008)*warm;
  float skin = (noise(local.xy*73.+local.z*31.)-.5);
  float dress = smoothstep(.39,.91,dot(normalize(point),n));
  c += area(r,roughness,.0023*skin) * (.93+.12*fresnel)*(.174+.826*dress);
  float edge = pow(fresnel,7.);
  float wrap = pow(fresnel,2.49);
  vec3 bounce = mix(vec3(.357,.353,.443),rim.rgb,mustard);
  c += bounce*(wrap*(.128+.485*mustard)+edge*(.252+.915*mustard));
  c += rim.rgb*mustard*.103*bell((facing-.30)/.114);
  c += vec3(.17,.097,.059)*sq(sat(n.y))*wrap;
  float sun = sat(dot(direction,vec2(-.871,-.484)));
  c += ice*material.y*sun*(.723*wrap+.76*edge);
  if (returnLight.x>.001 && r.z<-.02) {
    // Intersect a reflected ray with the curved luminous backdrop.
    vec2 hit = (point.xy+r.xy*(.84+.41*point.z))*.349;
    c += fibres(hit,.19+roughness)*(.24+.64*wrap)*smoothstep(.02,.52,-r.z);
  }
  c += ivory*returnLight.y*(.016+.34*wrap)*bell((direction.y-.718)/.215)*fall(-.75,-.22,-direction.x);
  float ember = sat(dot(direction,lamp.xy));
  c += pencil*lamp.z*(.01+.083*pow(ember,7.)+.908*wrap*sq(ember));
  // Fine orange peel under the clear coat and a broad return off the
  // floor. The brighter skin sits just inside the cool silhouette.
  float peel = noise(107.*local.xy+local.z*61.);
  float rimlight = pow(sat(dot(direction,vec2(.968,.239))),2.4);
  float brush = .72+.28*noise(14.*local.xy);
  float isRight = smoothstep(-.41,.8,direction.x);
  c += vec3(.23,.263,.42)*isRight*bell((facing-.31)/.21)*.294;
  c += vec3(.643,.714,.92)*rimlight*bell((facing-.107)/.057)*.614;
  c += vec3(.43,.275,.208)*(.078+.096*returnLight.x)*bell((r.y-.683+.083*r.x)/.16)*sq(sat(n.y));
  c += mix(vec3(.018,.021,.031),vec3(.143,.082,.08),warm)*sq(sat(.31+.89*n.y));
  c += vec3(.028,.023,.023)*(.31+brush)*peel*sq(1.-facing);
  c += vec3(.169,.196,.305)*bell((n.z-.38+.154*n.y)/.17)*.169;
  if (returnLight.x>.001) {
    float edge = pow(fresnel,1.76);
    vec3 cord = fibres(vec2(point.x*.651,point.y*.281),.64);
    c += (.068+.047*spill.y+.331*edge)*cord*sat(abs(n.x)-.27);
    c += returnLight.x*vec3(.109,.023,.008)*sq(sat(n.y))*(.417+.74*spill.y);
  }
  c += vec3(.6,.525,.44)*skin*.011;
  return c;
}

float shadow(vec2 p,float s,float turn) {
  vec2 offset = vec2(.027+.011*turn,.051);
  float u = clamp(((p.x-offset.x)*s-skull.w*.914)/.151,-1.,1.);
  vec2 mount = eyebrow(s,u);
  float d = length(p-offset-mount);
  float h = length(p-mount);
  return 1.-arch.w*(.48*fall(.003,.093,d)+.26*fall(.034,.104,h));
}

vec3 face(vec3 n,vec3 v,bool covered) {
  // The opening still exposes the teeth after the enamel is buried.
  vec2 p = local.xy;
  bool lip = p.y>.037 && abs(p.x)<.63 && local.z>.19;
  float cutLine = lip ? incision(p) : 1.;
  float open = smoothstep(.024,.093,mouth.x);
  if (cutLine<-.001 && open>.001) discard;
  if (covered) return vec3(0.);
  vec3 c = enamel(n,v,.001,.16);
  if (local.z>.07) {
    float side = p.x<0.?-1.:1.;
    vec2 s = root(side);
    vec2 d = (p-s)/socket(side);
    float r = length(d);
    float eyelight = sat(dot(normalize(d+vec2(.001)),vec2(.48,.877)));
    // The light reaches the far wall of a carved socket, and dies off
    // behind the eye and under the bridge of the brow.
    float soften = smoothstep(-.73,.43,d.y)*fall(1.117,1.49,r);
    c = mix(c,vec3(.087,.083,.099)+.048*eyelight,soften*.59);
    c *= 1.-.72*fall(.95,1.27,r);
    c += vec3(.057,.064,.076)*eyelight*bell((r-1.19)/.091);
    c *= shadow(p,side,look.x);
    float shade = mix(props.x,1.,step(.5,props.z)*step(props.z,1.5));
    if (shade>.01) {
      vec2 f = d*socket(side)-vec2(.059*side,.084-.97*(1.-shade)+.182*smoothstep(0.,.43,props.w)+1.39*smoothstep(.432,.986,props.w));
      float w = box2(f,vec2(.29,.227),.128);
      c *= 1.-.69*fall(-.067,.127,w)*smoothstep(.1,.97,shade);
    }
    if (lip) {
      float d = cutLine;
      float lamp = sat(.5+.5*n.y);
      float u = clamp((p.x-jaw.x)/span(),-1.,1.);
      float a = lips(u).x;
      float above = smoothstep(-.032,.043,p.y-a);
      float cut = (1.-open)*.0095;
      c *= 1.-.82*fall(-.003,.027,d-cut);
      c += vec3(.189,.186,.206)*bell((d-.024-cut)/.012)*above;
      c += vec3(.066,.059,.083)*bell((d-.055)/.026)*above*lamp;
      c *= 1.-.53*bell((d-.045)/.033)*(1.-above);
      c = mix(c,vec3(.004,.003,.005),cover(d-cut));
    }
  }
  return c;
}

vec3 eyeball(vec3 n,vec3 v) {
  float raw = material.z;
  vec3 light = normalize(vec3(-.6,-.83,.423));
  float k = sat(dot(n,light));
  float front = sat(dot(v,n));
  float th = (uv.y-.5)*2.*pi;
  vec2 slits = eyelid(side,sin((uv.x-.5)*pi));
  float ceiling = th-slits.x, deck = slits.y-th;
  float blink = side==0.?1.-action.y:(side<0.?lids.x:lids.y);
  float wet = side==0.?1.:raw;

  vec3 white = mix(vec3(.483,.512,.611),ivory,smoothstep(.06,.729,front));
  white *= .746+.232*k+.17*front;
  white += vec3(.112,.059,.034)*bell((front-.611)/.185);
  vec3 axis = normalize(v+vec3(.482*look.x-.024*side,.495*look.y,0.));
  vec3 x = normalize(cross(vec3(0,1,0),axis));
  vec3 y = cross(axis,x);
  vec3 ball = basis*detail;
  float size = side==0. ? .077:.086*look.w*(1.-.33*smoothstep(1.47,2.701,mouth.y));
  vec2 p = vec2(dot(ball,x),dot(ball,y))/size;
  float px = min(.28,aa/size);
  float r = length(p), a = atan(p.y,p.x);
  float pupil = mix(.419+.309*look.z,.362+.263*look.z,wet);
  if (side==0.) pupil = .294;
  // A fine amber annulus on the back wall of the iris. The clear cover
  // carries the key light, the tiny reversed heading and a lower catch.
  float shift = .061*(front-.727);
  vec2 muscle = p+look.xy*.065*(1.-sat(r));
  float arc = atan(muscle.y,muscle.x);
  float w = 23.*arc+action.x*7.+sin(arc*8.)*.41;
  float stria = .518+.218*sin(w+sin(r*7.))+.18*cos(3.*w)+.102*sin(131.*arc);
  float chamber = max(0.,r-pupil);
  float ember = bell((chamber-.107-shift)/.169);
  float amber = sat(.165+.655*stria+.17*r+.127*ember);
  vec3 iris = mix(vec3(.053,.032,.022),vec3(.343,.165,.063),amber);
  iris += vec3(.171,.073,.02)*ember*stria;
  iris *= .43+.91*sat(.45+.58*p.y-.116*p.x);
  if (wet>.001) {
    vec3 flesh = mix(vec3(.721,.213,.171),vec3(.986,.851,.741),front);
    float artery = texture(tissue,ball.xy*2.57+action.x).g;
    flesh = mix(flesh,vec3(.691,.012,.011),sat(2.34*artery)*fall(.77,1.,front));
    white = mix(white,flesh,wet);
    float turn = a+sin(17.*r+action.x*29.)*.059;
    float sun = max(0.,.652+.19*sin(19.*turn)+.115*cos(5.*turn)+.14*sin(7.*a+13.*r));
    vec3 gold = mix(vec3(.147,.015,.012),vec3(.873,.518,.121),sun);
    gold += vec3(.496,.218,.081)*bell((r-pupil-.114)/.109);
    gold *= .51+.58*sat(.38+.5*p.y);
    iris = mix(iris,gold,wet);
  }
  iris *= 1.-.83*smoothstep(.79,1.,r);
  vec3 c = mix(white,iris,fall(1.-px,1.+px,r));
  c = mix(c,vec3(.005,.004,.007),fall(pupil-px,pupil+px,r));
  c *= .82+.231*front;
  c *= 1.-.49*exp(-max(ceiling,0.)*3.74)-.16*exp(-max(deck,0.)*7.);
  c *= 1.-.42*pow(1.-front,2.);
  // A window reflected by both corneas. Let it slip over the edge of
  // the pupil when the eye turns. A second, much smaller catchlight sits low.
  vec2 gleam = p+.227*look.xy;
  vec2 banner = gleam*vec2(-.541,1.023)+vec2(.538,.584);
  banner.y += sq(gleam.x)*.14;
  float reflected = lettering(banner,px*.649)*fall(.761,1.24,r)*(1.-wet);
  c += vec3(.181,.177,.203)*reflected*(.68+.49*spill.z);
  c += vec3(.145,.199,.301)*(.382+.226*wet)*bell((gleam.y+.446-.116*gleam.x)/.281)*fall(.52,1.17,r);
  float high = mix(-.46,.28,smoothstep(.2,.726,blink));
  float A = box2(rot(.55)*(gleam-vec2(-.403,high)),vec2(.246,.144),.12);
  float B = length(gleam-vec2(.399,.465))-.088;
  float C = length(gleam-vec2(-.636,high+.362))-.069;
  c += vec3(1.,.824,.742)*.35*bell((A+.027)*4.1);
  c += vec3(.771,.893,1.)*.714*fall(-px,px,C);
  c += wet*(ivory*.46*bell((front-.874)/.058)*sat(-.4-p.y));
  c += vec3(.179,.202,.253)*bell((r-.969)/.047)*sat(p.y)*front;
  c += vec3(.389,.471,.626)*bell((r-.848)/.043)*bell((p.x-.32)/.45)*sat(p.y);
  c *= 1.-.213*bell((r-1.052)/.068);
  c = mix(c,vec3(1.42,1.5,1.68),fall(-px,px,A));
  c = mix(c,vec3(.819,.862,.978),fall(-px,px,B));
  vec2 red = p-.691*lamp.xy;
  float meniscus = bell((deck-.169)/.046);
  float crescent = bell((gleam.x-.354)/.453);
  c += vec3(.969,.953,.911)*meniscus*(.051+.476*crescent)*smoothstep(.081,.272,ceiling);
  c += lamp.z*pencil*(.093+.57*bell((length(red)-.16)/.154));
  if (returnLight.x>.001) {
    vec2 wave = vec2(.731*side+.247*gleam.x,.521*(gleam.y-.596-.113*gleam.x));
    c += fibres(wave,.26)*(.188+.152*spill.y)*fall(.478,1.13,r);
  }
  return c;
}

vec3 lid(vec3 n,vec3 v) {
  float lower = part==LOWER ? 1. : 0.;
  float d = uv.y;
  vec3 c = mix(enamel(n,v,.054,.7),vec3(.06,.06,.074),.39+.38*lower);
  c *= .62+.38*smoothstep(.0,.4,uv.y);
  c += vec3(.073,.078,.086)*bell((d-.083)/.047)*(.35+.37*lower);
  c += ivory*bell((d-.046)/.024)*sat(dot(n,vec3(-.66,-.46,.551)))*.115;
  c *= 1.-.63*fall(.0,.052,d);
  return c;
}
vec3 ivoryBrow(vec3 n,vec3 v) {
  float l = sat(dot(n,normalize(vec3(-.318,-.811,.519))));
  float shade = smoothstep(-.75,.51,dot(n,vec3(-.353,-.79,.35)));
  vec3 c = ivory*(.576+.3*shade+.193*sqrt(l));
  c += vec3(.18,.16,.124)*pow(sat(dot(n,normalize(vec3(-.371,-.726,.82)))),16.);
  c *= .81+.19*sat(dot(v,n));
  return c;
}

vec3 cavity(vec3 n,vec3 v) {
  float d = incision(local.xy);
  float x = 2.*uv.x-1.;
  float wet = material.z;
  float light = sat(dot(n,normalize(vec3(-.41,-.824,.427))));
  vec3 c = vec3(.011,.004,.009)+vec3(.168,.017,.019)*wet;
  if (part==TOOTH) {
    if (mouth.x<.107 || (side>0. && wet<.241)) discard;
    // Smooth ivory at first. As the mouth spreads each crown turns
    // in its own bed and catches a hard, narrow wet reflection.
    float row = 4.*pi*x+.127*wet*sin(7.*x+side);
    float ridge = abs(sin(row));
    float band = cos(2.*row);
    float gap = pow(ridge,17.);
    c = mix(ivory,vec3(.984,.895,.711),wet);
    c *= .977-.293*sq(x)-gap*(.071+.434*wet);
    c *= .364+.586*smoothstep(.0,.69,uv.y)+.094*light;
    c += .156*ivory*bell((uv.y-.813)/.091);
    c += vec3(.079,.047,.041)*sq(sat(-x))*light;
    c += .068*ivory*sq(sat(dot(n,v)))*bell((band-.36)/.913);
    float gleam = bell((cos(row-.58))*5.);
    c += ivory*wet*(.03*band+.26*gleam*bell((uv.y-.59)/.102));
    float edge = smoothstep(.021,.102,mouth.x)*wet;
    c = mix(c,vec3(.503,.051,.066),edge*fall(.209,.433,uv.y+.044*band));
  } else if (part==TONGUE) {
    if (mouth.x<.176) discard;
    vec2 uv = local.xy*73.;
    float gloss = pow(sat(dot(n,normalize(v+key))),17.);
    float soft = pow(sat(dot(n,v)),3.);
    float grain = noise(uv*4.);
    c = mix(vec3(.401,.038,.071),vec3(.906,.257,.261),light);
    c += vec3(.137,.086,.076)*soft;
    c += vec3(.331,.209,.223)*gloss;
    c += vec3(.052,.037,.039)*(grain-.43);
    c *= 1.-.31*bell(local.x/.022);
    c *= .46+.54*sat(n.z);
    c *= .67+.33*smoothstep(.192,.374,mouth.x);
  } else {
    c += vec3(.079,.014,.031)*sq(uv.y);
    c += vec3(.08,.007,.018)*wet*bell((uv.y-.31)/.11);
  }
  c *= .288+.712*fall(-.061,-.004,d);
  return c;
}
`
