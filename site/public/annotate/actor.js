import { surface } from './surface.js'
import { bones } from './anatomy.js'
import { studio } from './features.js'
import { wardrobe } from './wardrobe.js'
import { webSafe } from './raster.js'

export const actor = surface + bones + webSafe + /* glsl */`
flat in int part;
flat in float side;
in vec3 local;
in vec3 point;
in vec3 normal;
in vec3 detail;
in vec2 uv;
uniform vec4 dip;
uniform vec2 drag;
uniform vec4 socketMap; // centre, radius, and altitude in globe coordinates
` + studio + wardrobe + /* glsl */`
void main() {
  vec3 n = normalize(normal);
  vec3 v = normalize(vec3(0.,0.,9.009)-point);
  float wet = material.z, pulse = material.w;
  vec2 plane = q/(1.-.111*point.z);
  if (part==GLASS && props.z<0.) {
    vec2 planet = socketMap.xy+socketMap.z*plane;
    float back = socketMap.w+point.z*socketMap.z;
    if (dot(planet,planet)+sq(max(0.,back))<1.) discard;
  }
  float beam = 1.;
  float gleam = 0.;
  if (material.x<.999) {
    // On contact you can see the finished sculpture through a drop of
    // clear lacquer. When the edit lands, the rest of the coat follows.
    float x = plane.x, t = material.x;
    float run = .138*bell((x+.42-.37*t)*7.5)+.091*bell((x-.422)*12.)
      -.088*bell((x+.627)*9.);
    beam = dip.x+x*(dip.y+x*(dip.z+x*dip.w))-plane.y+4.*t*(1.-t)*run;
    if (touch.z>.006) {
      // Signed distance to a tapered trail, including the two tangent
      // joins. Clamp the far radius to keep a curve at any pen speed.
      vec2 o = plane-touch.xy;
      vec2 axis = drag*min(1.,.417*touch.z/max(.001,length(drag)));
      float d = max(.0001,length(axis));
      float k = min(.838,.167*touch.z/d);
      float across = abs(o.x*axis.y-o.y*axis.x);
      float u = sat((dot(o,axis)-k*across*inversesqrt(1.-k*k))/(d*d));
      vec2 offset = o-axis*u;
      beam = max(beam,.363*touch.z-d*k*u-length(offset));
      gleam = bell((offset.x+.143)/.101)*sat(.37-6.*offset.y);    }
    if (beam<-.023) discard;
    gleam += bell((x+1.48-3.18*t)/.113);
  }
  float alpha = 1.;
  vec3 color;
  if (part==SHELL || part==UPPER || part==LOWER) {
    // Skip the lacquer only where the membrane covers it completely.
    vec2 world = socketMap.xy+socketMap.z*plane;
    vec4 vein = wet>.001 ? texture(tissue,.521*world+vec2(.2,.83)) : vec4(0.);
    float field = vein.r+.151*vein.g+wet*1.519;
    const float opaque = 1.267;
    bool covered = field>=opaque;
    color = part==SHELL ? face(n,v,covered) : covered ? vec3(0.) : lid(n,v);
    if (wet>.001) {
      float falloff = sat(dot(n,v));
      float dark = 1.;
      float fold = 0.;
      float joint = 0.;
      // The cut, sockets and wet rim are physical interruptions in
      // the gel. Let each one occlude the part of the face below it.
      if (part==SHELL) {
        float eye = local.x<0.?-1.:1.;
        vec2 delta = local.xy-root(eye);
        float d = length((delta-vec2(.008,.014))/socket(eye))-1.;
        if (action.y>.08) {
          vec2 d3 = (local.xy-root(0.))/socket(0.);
          d = min(d,length(d3)-1.+1.42*fall(.047,.381,action.y));
        }
        float mouthEdge = incision(local.xy);
        dark = (1.-.86*fall(.05,.513,d))*(1.-.867*fall(.008,.069,mouthEdge));
        fold = .35*bell((d-.27)/.168)*sat(n.y+.17)+.27*bell((mouthEdge-.041)/.026);
        // Only a facial patch survives the union. Let the skin fan
        // out under the eye sockets and hinge into the neighbour's
        // fold instead of feathering the contour of the whole egg.
        float band = length((local.xy-vec2(0.,-.046))*vec2(1.17,1.));
        float face = fall(.369,.795,band);
        float slight = min(d*.189,mouthEdge);
        float edges = fall(.026,.149,slight);
        float keep = max(edges,face);
        joint = 1.-keep;
        float seat = keep+(.118*(vein.r-.5)+.046*vein.g)*fall(.65,1.,keep);
        alpha *= mix(1.,smoothstep(.027,.974,seat)*smoothstep(.128,.294,local.z),action.z);
      } else {
        dark = .47+.53*smoothstep(.023,.36,uv.y);
        fold = .12*bell((uv.y-.19)/.088);
      }
      float coat = smoothstep(.982,opaque,field);
      float lip = bell((field-1.134)*19.);
      vec3 skin = gel(n,world,pulse)*dark;
      skin += vec3(.233,.043,.04)*sq(joint)*sat(.53-.46*n.y);
      skin += vec3(.457,.172,.127)*fold*sat(dot(n,vec3(-.77,-.458,.42)));
      skin += vec3(.386,.037,.019)*fold;
      skin *= 1.-.154*action.z*bell((falloff-.47)/.269);
      color = mix(color,skin,coat)*(1.-.29*lip)+.263*lip*ivory;
    }
    // The host comes back through the membrane. His enamel reflects
    // the red floor but stays immaculate above the little wet collar.
    if (part==SHELL && seat.y>.001) {
      float crease = plane.y-.814+.724*sq(plane.x)+.031*sin(10.14*plane.x+lamp.w*.7);
      float edge = bell((crease+.008)/.046);
      float rim = pow(1.-sat(dot(n,v)),3.);
      float low = smoothstep(-.81,.916,plane.y);
      vec3 stain = vec3(.897,.081,.064);
      color += seat.y*stain*(.214*rim+.092*sq(low)+.247*edge);
      color *= 1.-seat.y*(.42*bell((crease+.042)/.063)+.426*rim);
      vec3 cap = normalize(vec3(1.44*plane.x,-.116+sin(27.*crease),1.));
      vec3 fold = gel(cap,world,pulse)+vec3(.172,.013,.016)*edge;
      fold += ivory*.37*bell((crease-.017)/.011)*sat(.51-.36*plane.x);
      color = mix(color,fold,seat.y*smoothstep(-.021,.007,crease));
      alpha *= 1.-seat.y*smoothstep(.046,.211,crease);
    }
  } else if (part==BALL) color = eyeball(n,v);
  else if (part==BROW) {
    color = ivoryBrow(n,v);
    alpha *= arch.w;
  } else if (part<=TONGUE) color = cavity(n,v);
  else {
    vec4 outfit = part==GLASS ? shades(n,v) : textile(n,v);
    alpha *= outfit.a;
    color = outfit.rgb;
  }
  // A shared room. At the sides of the globe, the far eye and the
  // end of the smile turn around its rim into reflected red light.
  if (seat.x>.001) {
    float shade = seat.x*(1.-.341*sat(point.z));
    color *= 1.-shade*vec3(.636,.882,.91);
    color += vec3(.147,.018,.012)*shade*sat(-n.x-.42*n.y);
    if (part!=SHELL && part!=GLASS && part!=EAR) {
      float behind = fall(.047,.326,point.z);
      alpha *= 1.-behind*smoothstep(.297,.538,seat.x);
    }
  } else if (seat.x<0.) {
    color *= 1.-seat.x;
  }
  // The first six vowels light their owners from inside. The cast
  // all have to share the same colour after the order comes down.
  if (seat.w>.001) {
    float spill = .183*bell((local.y-.343)/.266)*bell(local.x/.424);
    if (part==THROAT) {
      // A bright filament below the tongue. Dark corners preserve
      // the depth of the throat and separate the two rows of teeth.
      vec2 wall = (uv-vec2(.5,.521))*vec2(4.78,6.94);
      float tunnel = length(wall);
      spill += .866*bell(tunnel)+.211*bell((tunnel-.764)/.241);
    } else if (part==TOOTH) {
      spill = .271*bell((uv.y-.886)/.283);
    } else if (part==TONGUE) {
      spill += .236*sat(-n.y);
    } else if (part==BALL) {
      spill += .471*bell((n.y-.46)/.134);
    } else {
      spill += .132*sat(n.y)*bell(local.x/.516);
    }
    color += seat.w*spill*(.014+rim.rgb*rim.rgb);
  }
  color += (grit(floor(gl_FragCoord.xy))-.5)*(.012+.013*wet);
  if (material.x<.999) {
    float gloss = sat(-.716*n.x-.262*n.y+.27);
    float ridge = beam+.015*(noise(plane*67.)-.5);
    // Two reflections, separated by the dark underside of the roll.
    float crest = bell((ridge-.012)/.016);
    color *= .98-.62*bell((ridge-.031)/.021);
    color += vec3(.692,.319,.153)*.34*bell((beam-.072)/.104);
    color += ivory*bell((beam-.047)/.008)*(.242*gloss+.369*gleam);
    color = mix(color,vec3(.977,.371,.166),.821*bell(ridge/.01));
    color += ivory*crest*(.26+.374*gloss+.614*gleam);
    color += ivory*1.853*gleam*bell(beam/.032);
    alpha *= smoothstep(-.014,-.001,ridge);  }
  if (touch.z>.001 && part<=TONGUE) {
    vec2 e = (plane-touch.xy)/touch.w;
    float u = dot(e,e);
    float light = touch.z*sat(n.z)*smoothstep(.0,.21,point.z)*(.251+.749*material.x);
    color *= 1.-.52*light*exp(-2.1*u);
    color += pencil*light*(.71*exp(-1.7*u)+.114*bell((length(e)-1.17)/.276));
    if (material.x<.999) {
      vec2 streak = e+vec2(.616,.741);
      float caustic = length(streak);
      color += ivory*(1.-material.x)*touch.z*(
        .931*bell((length(e)-.971)*13.)*bell(caustic*2.18)+.749*bell(caustic*9.3));
    }
  }
  if (modem>0.) {
    if (part==SHELL || part==LOWER || part==UPPER) {
      float u = sat(.15+.834*dot(n,vec3(-.661,-.694,.427)));
      float edge = sq(1.-sat(dot(n,v)));
      color = color*1.33 + vec3(.031,.112,.573)*u;
      color += vec3(.274,.518,1.)*sq(u);
      color += vec3(.846,.116,1.)*edge;
      if (props.z>.1) color = color*.74+rim.rgb*(.192+.531*u);
    }
    color = indexed(color);
  }
  alpha *= action.w;
  pixel = vec4(clamp(color,0.,1.)*alpha,alpha);
}`
