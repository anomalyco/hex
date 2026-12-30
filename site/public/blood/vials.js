// Real-time WebGL2 "Precision Vacutainer" 3D blood vials.
// Zero dependencies, single canvas, pure GLSL ES 3.00, exact levels from numbers.js.
import { pairs } from "./numbers.js"

const ORDER = ["bundle", "binary", "dmg", "peak"]
const COUNT = 8
const VIAL_H = 7.34
const PITCH = 0.128 // ~7.3 deg studio elevation

const VERT = `#version 300 es
precision highp float;
const vec2 POS[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
void main() {
  gl_Position = vec4(POS[gl_VertexID], 0.0, 1.0);
}
`

const FRAG = `#version 300 es
precision highp float;

out vec4 fragColor;

uniform vec2 u_res;            // physical pixels
uniform float u_dpr;
uniform float u_time;
uniform int u_rows;            // 1 desktop, 2 mobile
uniform vec4 u_rowInfo[2];     // (centerX, baseY, halfSpanX, rPx)
uniform vec4 u_vialPos[8];     // (cx, baseY, rPx, isBlood)
uniform vec4 u_vialState[8];   // (fill, tiltX, tiltZ, bodyTilt)
uniform vec4 u_vialWave[8];    // (rippleA, rippleB, phase, stir)
uniform vec4 u_crack[8];       // growing stage, strike age, first chips age, breach age
uniform vec4 u_impact[8];      // two (azimuth, height) pairs
uniform vec4 u_leak[8];        // breach azimuth, height, travel, spread
uniform bool u_chips;

const float PITCH = 0.128;
const float CP = 0.9918192;
const float SP = 0.1276506;
const float R_IN = 0.892;
const float Y_CH_BOT = 0.34;
const float Y_CH_TOP = 5.05;
const float IOR_GLASS = 1.51;
const float IOR_LIQ = 1.35;

// Exact linear equivalent of .rack background #0b0b0d
const vec3 BG_SRGB = vec3(11.0, 11.0, 13.0) / 255.0;
const vec3 BG_LIN = vec3(0.00335, 0.00335, 0.00402);

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

float ign(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

vec3 linToSrgb(vec3 c) {
  c = max(c, vec3(0.0));
  vec3 lo = c * 12.92;
  vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
  return mix(lo, hi, step(vec3(0.0031308), c));
}

// Gentle highlight roll-off that preserves deep blacks and rich crimson saturation
vec3 tonemap(vec3 c) {
  c = max(c, vec3(0.0));
  float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
  // Mostly luminance-preserving roll-off so deep ruby stays pure crimson, never salmon/orange
  vec3 pc = c / (1.0 + c * 0.42);
  vec3 lc = c / (1.0 + luma * 0.58);
  return clamp(mix(lc, pc, 0.28), 0.0, 1.0);
}

float fresnelSchlick(float cosTheta, float f0) {
  float x = clamp(1.0 - cosTheta, 0.0, 1.0);
  float x2 = x * x;
  return f0 + (1.0 - f0) * x2 * x2 * x;
}

// Soft-edged vertical strip helper on azimuth angle phi = atan(d.x, d.z)
float strip(float x, float a, float b, float soft) {
  return smoothstep(a - soft, a + soft, x) * (1.0 - smoothstep(b - soft, b + soft, x));
}

// Dark-field studio environment for optical glass (sleek dual vertical softboxes + crisp negative fill)
vec3 envGlass(vec3 d) {
  float phi = atan(d.x, d.z); // 0 = toward camera, -pi/2 = left, +pi/2 = right
  float y = d.y;
  float vMask = smoothstep(-0.78, -0.10, y) * (1.0 - smoothstep(0.58, 0.96, y));

  // Primary left vertical softbox: sleek silky band + razor-thin bright outer edge
  float leftMain = strip(phi, -1.56, -1.04, 0.11) * 0.68;
  float leftCrisp = strip(phi, -2.08, -1.86, 0.055) * 1.55;

  // Secondary right vertical softbox: softer & narrower + crisp delicate rim
  float rightMain = strip(phi, 1.12, 1.54, 0.12) * 0.42;
  float rightRim = strip(phi, 1.92, 2.14, 0.055) * 1.15;

  // Subtle back-edge kickers for curved shoulder & neck crescents (dark center!)
  float backL = strip(phi, -2.62, -2.30, 0.10) * 0.52;
  float backR = strip(phi, 2.30, 2.62, 0.10) * 0.42;

  // Overhead side-weighted softboxes (bright curved crescents on left/right of shoulder, dark center!)
  float sideMask = strip(phi, -2.15, -0.75, 0.28) * 1.25 + strip(phi, 0.80, 2.15, 0.28) * 0.85;
  float topBox = smoothstep(0.32, 0.82, y) * (0.14 + sideMask);
  // Thin crisp horizontal band for the shoulder-neck ring
  float topRing = exp(-pow((y - 0.52) / 0.10, 2.0)) * (0.22 + 0.55 * sideMask);

  float floorB = smoothstep(-0.18, -0.68, y) * 0.05;

  float s = (leftMain + leftCrisp + rightMain + rightRim + backL + backR) * vMask;
  vec3 col = vec3(0.003, 0.0035, 0.0045);
  col += vec3(0.95, 0.97, 1.0) * s;
  col += vec3(0.94, 0.96, 1.0) * (topBox + topRing);
  col += vec3(0.82, 0.85, 0.90) * floorB;
  return col;
}

// Brushed dark-titanium studio reflection (Leica/Apple-titanium contrast, matching 02-vacutainer-pro)
vec3 envTitanium(vec3 d, float grain) {
  float phi = atan(d.x, d.z);
  // Crisp bright silver-titanium band left-of-center
  float lKey = exp(-pow((phi + 0.96) / 0.30, 2.0)) * 0.92;
  float lCore = exp(-pow((phi + 1.02) / 0.13, 2.0)) * 0.88;
  // Soft left edge fill, dipping dark at extreme rim
  float lEdge = exp(-pow((phi + 1.98) / 0.34, 2.0)) * 0.16;
  // Secondary softer band on the right
  float rFill = exp(-pow((phi - 1.24) / 0.34, 2.0)) * 0.44;
  float rCore = exp(-pow((phi - 1.36) / 0.12, 2.0)) * 0.28;
  // Deep dark-gunmetal trough in the center
  float mid = 0.022 + 0.018 * exp(-pow((phi - 0.12) / 0.55, 2.0));
  // Overhead sheen for top chamfer
  float top = smoothstep(0.28, 0.85, d.y) * 0.65;
  float bot = smoothstep(-0.15, -0.8, d.y);

  float v = (mid + lKey + lCore + lEdge + rFill + rCore) * (1.0 - 0.68 * bot) + top;
  v *= 0.93 + 0.14 * grain;
  return vec3(0.92, 0.93, 0.90) * v;
}

// --- Revolved geometry (R = 1.0, y in [0, 7.34]) ---

float sdBevelCyl(vec2 q, float r, float y0, float y1, float rb, float rt) {
  float ym = 0.5 * (y0 + y1);
  float rad = q.y < ym ? rb : rt;
  float h = 0.5 * (y1 - y0) - rad;
  vec2 d = vec2(q.x - (r - rad), abs(q.y - ym) - h);
  return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - rad;
}

float sdCap(vec2 q) {
  float d = sdBevelCyl(q, 0.935, 6.885, 7.34, 0.030, 0.088);
  if (q.y > 7.20 && q.x < 0.72) {
    float g = 0.017 * exp(-pow((q.x - 0.53) / 0.042, 2.0));
    float dish = 0.006 * (1.0 - smoothstep(0.46, 0.54, q.x));
    d += (g + dish) * smoothstep(7.24, 7.335, q.y);
  }
  return d;
}

float sdCollar(vec2 q) {
  float d = sdBevelCyl(q, 0.902, 6.245, 6.885, 0.072, 0.036);
  // Subtle rolled crimp bead near the very bottom
  return d;
}

float glassOuterR(float y) {
  if (y <= 0.0) return 0.76;
  if (y < 0.24) {
    float dy = 0.24 - y;
    return 0.76 + sqrt(max(0.0, 0.0576 - dy * dy));
  }
  if (y <= 5.40) return 1.0;
  if (y < 5.88) {
    float t = (y - 5.40) / 0.48;
    float s = t * t * (3.0 - 2.0 * t);
    return mix(1.0, 0.645, s);
  }
  return 0.645;
}

float glassInnerR(float y) {
  if (y <= Y_CH_BOT) return 0.0;
  if (y < 0.52) {
    float dy = 0.52 - y;
    return (R_IN - 0.18) + sqrt(max(0.0, 0.0324 - dy * dy));
  }
  if (y <= 5.32) return R_IN;
  if (y < 5.84) {
    float t = (y - 5.32) / 0.52;
    float s = t * t * (3.0 - 2.0 * t);
    return mix(R_IN, 0.545, s);
  }
  return 0.545;
}

float sdGlassOuter(vec2 q) {
  if (q.y < 0.24) {
    return sdBevelCyl(q, 1.0, 0.0, 1.2, 0.24, 0.0);
  }
  float dr = q.x - glassOuterR(q.y);
  if (q.y > 5.25 && q.y < 6.02) dr *= 0.60;
  float dy = q.y - 6.28;
  return max(dr, dy);
}

float sdGlassInner(vec2 q) {
  if (q.y < 0.52) {
    // Slightly domed inner punt for optical realism
    float punt = 0.025 * (1.0 - smoothstep(0.0, 0.62, q.x));
    return sdBevelCyl(vec2(q.x, q.y - punt), R_IN, Y_CH_BOT, 1.4, 0.18, 0.0);
  }
  float dr = q.x - glassInnerR(q.y);
  if (q.y > 5.18 && q.y < 5.98) dr *= 0.60;
  float dy = q.y - 6.28;
  return max(dr, dy);
}

// Returns vec2(dist, matId): 1 = glass, 2 = collar, 3 = cap
vec2 mapOuter(vec3 p) {
  vec2 q = vec2(length(p.xz), p.y);
  if (q.y < 6.12) {
    return vec2(sdGlassOuter(q), 1.0);
  }
  float dg = sdGlassOuter(q);
  float dc = sdCollar(q);
  float ds = sdCap(q);
  vec2 res = vec2(dg, 1.0);
  if (dc < res.x) res = vec2(dc, 2.0);
  if (ds < res.x) res = vec2(ds, 3.0);
  return res;
}

vec3 calcNormalMat(vec3 p, float mat) {
  float r = length(p.xz);
  vec2 radDir = r > 1e-5 ? p.xz / r : vec2(0.0, 1.0);
  vec2 q = vec2(r, p.y);
  const float e = 0.0022;
  float dr, dy;
  if (mat < 1.5) {
    if (p.y > 0.25 && p.y < 5.39) return vec3(radDir.x, 0.0, radDir.y);
    if (p.y > 5.89 && p.y < 6.26) return vec3(radDir.x, 0.0, radDir.y);
    if (p.y >= 5.39 && p.y <= 5.89) {
      float slope = (glassOuterR(p.y + e) - glassOuterR(p.y - e)) / (2.0 * e);
      return normalize(vec3(radDir.x, -slope, radDir.y));
    }
    dr = sdGlassOuter(q + vec2(e, 0.0)) - sdGlassOuter(q - vec2(e, 0.0));
    dy = sdGlassOuter(q + vec2(0.0, e)) - sdGlassOuter(q - vec2(0.0, e));
  } else if (mat < 2.5) {
    dr = sdCollar(q + vec2(e, 0.0)) - sdCollar(q - vec2(e, 0.0));
    dy = sdCollar(q + vec2(0.0, e)) - sdCollar(q - vec2(0.0, e));
  } else {
    dr = sdCap(q + vec2(e, 0.0)) - sdCap(q - vec2(e, 0.0));
    dy = sdCap(q + vec2(0.0, e)) - sdCap(q - vec2(0.0, e));
  }
  vec2 n2 = normalize(vec2(dr, dy) + vec2(0.0, 1e-7));
  return vec3(radDir.x * n2.x, n2.y, radDir.y * n2.x);
}

vec3 calcNormalInner(vec3 p) {
  float r = length(p.xz);
  vec2 radDir = r > 1e-5 ? p.xz / r : vec2(0.0, 1.0);
  if (p.y > 0.53 && p.y < 5.31) return vec3(radDir.x, 0.0, radDir.y);
  vec2 q = vec2(r, p.y);
  const float e = 0.003;
  float dr = sdGlassInner(q + vec2(e, 0.0)) - sdGlassInner(q - vec2(e, 0.0));
  float dy = sdGlassInner(q + vec2(0.0, e)) - sdGlassInner(q - vec2(0.0, e));
  vec2 n2 = normalize(vec2(dr, dy) + vec2(0.0, 1e-7));
  return vec3(radDir.x * n2.x, n2.y, radDir.y * n2.x);
}

// Ray vs infinite vertical cylinder of radius R. Returns (t0, t1), t0 > t1 if miss.
vec2 hitCyl(vec3 ro, vec3 rd, float R) {
  float a = dot(rd.xz, rd.xz);
  if (a < 1e-6) return vec2(1e5, -1e5);
  float b = dot(ro.xz, rd.xz);
  float c = dot(ro.xz, ro.xz) - R * R;
  float disc = b * b - a * c;
  if (disc < 0.0) return vec2(1e5, -1e5);
  float s = sqrt(disc);
  return vec2((-b - s) / a, (-b + s) / a);
}

// Liquid surface height at local (x, z)
float liqHeight(vec2 xz, float y0, vec2 tilt, vec4 wave) {
  float r2 = dot(xz, xz);
  float r = sqrt(r2);
  float rn = clamp(r / R_IN, 0.0, 1.0);
  // Primary 2D slosh plane
  float h = y0 + tilt.x * xz.x + tilt.y * xz.y;
  // Second-harmonic silky wave + radial ripple
  float ph = wave.z;
  float w1 = wave.x * sin(xz.x * 3.35 + ph) * cos(xz.y * 2.15 - ph * 0.68);
  float w2 = wave.y * cos(r * 5.6 - ph * 1.35) * (1.0 - 0.30 * rn * rn);
  // Subtle concave capillary meniscus climbing the inner glass wall
  float men = 0.052 * pow(rn, 5.2);
  return clamp(h + w1 + w2 + men, Y_CH_BOT + 0.04, 5.30);
}

vec3 liqNormal(vec2 xz, float y0, vec2 tilt, vec4 wave) {
  const float e = 0.014;
  float hx = liqHeight(xz + vec2(e, 0.0), y0, tilt, wave) - liqHeight(xz - vec2(e, 0.0), y0, tilt, wave);
  float hz = liqHeight(xz + vec2(0.0, e), y0, tilt, wave) - liqHeight(xz - vec2(0.0, e), y0, tilt, wave);
  return normalize(vec3(-hx / (2.0 * e), 1.0, -hz / (2.0 * e)));
}

// Find first crossing of ray (ro + t*rd) with y = liqHeight in [t0, t1]
// Returns tHit (< 0 if no crossing)
float hitLiqSurface(vec3 ro, vec3 rd, float t0, float t1, float y0, vec2 tilt, vec4 wave) {
  if (t1 <= t0 + 1e-4) return -1.0;
  // Quick vertical bounds reject
  float amp = (abs(tilt.x) + abs(tilt.y)) * R_IN + abs(wave.x) + abs(wave.y) + 0.065;
  float yA = ro.y + rd.y * t0;
  float yB = ro.y + rd.y * t1;
  if (min(yA, yB) > y0 + amp || max(yA, yB) < y0 - amp) return -1.0;

  const int STEPS = 10;
  float dt = (t1 - t0) / float(STEPS);
  float prevT = t0;
  vec3 pp = ro + rd * prevT;
  float prevF = pp.y - liqHeight(pp.xz, y0, tilt, wave);
  for (int i = 1; i <= STEPS; i++) {
    float curT = t0 + dt * float(i);
    vec3 cp = ro + rd * curT;
    float curF = cp.y - liqHeight(cp.xz, y0, tilt, wave);
    if ((prevF > 0.0 && curF <= 0.0) || (prevF < 0.0 && curF >= 0.0)) {
      float a = prevT, b = curT, fa = prevF;
      for (int j = 0; j < 5; j++) {
        float m = 0.5 * (a + b);
        vec3 mp = ro + rd * m;
        float fm = mp.y - liqHeight(mp.xz, y0, tilt, wave);
        if ((fa > 0.0 && fm > 0.0) || (fa < 0.0 && fm < 0.0)) {
          a = m; fa = fm;
        } else {
          b = m;
        }
      }
      return 0.5 * (a + b);
    }
    prevT = curT;
    prevF = curF;
  }
  return -1.0;
}

// Crisp tiny suspended micro-bubbles inside blood vials
vec4 traceBubbles(vec3 ro, vec3 rd, float tMax, float y0, vec2 tilt, vec4 wave, float seed) {
  float depth = y0 - Y_CH_BOT;
  if (depth < 0.15) return vec4(0.0);
  float stir = wave.w;
  float ph = wave.z;
  float bestT = tMax;
  vec3 bestCol = vec3(0.0);
  float bestA = 0.0;

  for (int i = 0; i < 8; i++) {
    float fi = float(i);
    float h1 = hash12(vec2(seed * 13.7 + fi, 1.3));
    float h2 = hash12(vec2(seed * 7.3 + fi, 4.9));
    float h3 = hash12(vec2(seed * 19.1 + fi, 8.7));
    float h4 = hash12(vec2(seed * 5.9 + fi, 12.1));

    // Only show ~5-6 at rest, up to 8 when stirred
    float vis = i < 5 ? 1.0 : smoothstep(0.05, 0.45, stir);
    if (vis <= 0.001) continue;

    float ang = h1 * 6.28318 + stir * 1.4 * sin(ph * 0.55 + fi * 1.7);
    float rad = (0.16 + 0.56 * sqrt(h2)) * R_IN;
    // Cluster slightly toward the upper half and just below the meniscus
    float yf = i < 3 ? (0.68 + 0.25 * h3) : (0.18 + 0.72 * h3);
    yf = fract(yf + stir * 0.18 * (0.5 + 0.5 * h4) * (0.5 + 0.5 * sin(ph * 0.4 + fi)));
    vec2 bxz = vec2(cos(ang), sin(ang)) * rad;
    float surfY = liqHeight(bxz, y0, tilt, wave);
    float br = 0.017 + 0.024 * h4 * h4;
    if (i == 0) br = 0.036;
    float by = clamp(Y_CH_BOT + 0.12 + yf * max(0.05, surfY - Y_CH_BOT - 0.18), Y_CH_BOT + 0.12, surfY - br * 1.15);
    vec3 bc = vec3(bxz.x, by, bxz.y);

    vec3 oc = ro - bc;
    float b = dot(oc, rd);
    float c = dot(oc, oc) - br * br;
    float disc = b * b - c;
    if (disc > 0.0) {
      float t = -b - sqrt(disc);
      if (t > 0.0 && t < bestT) {
        bestT = t;
        vec3 n = normalize(oc + rd * t);
        float ndv = clamp(dot(n, -rd), 0.0, 1.0);
        // Glistening translucent ruby-rose micro-bubble (luminous rim + crisp bright highlight, never dark specks!)
        float rim = pow(1.0 - ndv, 1.6);
        vec3 lDir = normalize(vec3(-0.48, 0.58, 0.66));
        float spec = pow(max(dot(reflect(-lDir, n), -rd), 0.0), 7.0);
        float core = pow(ndv, 1.4);
        vec3 col = vec3(0.45, 0.045, 0.05) * rim
                 + vec3(0.22, 0.02, 0.022) * core
                 + vec3(1.45, 0.82, 0.80) * spec;
        float atten = exp(-t * 0.55);
        bestCol = col * atten * vis;
        bestA = vis * smoothstep(0.0, 0.35, ndv) * 0.75;
      }
    }
  }
  return vec4(bestCol, bestA);
}

// Shade the matte-charcoal beveled rubber stopper
vec3 shadeCap(vec3 p, vec3 n, vec3 rd) {
  vec3 v = -rd;
  float ndv = clamp(dot(n, v), 0.0, 1.0);
  // Subtle micro-rubber grain
  float g = hash12(floor(vec2(atan(p.x, p.z) * 90.0, p.y * 140.0))) - 0.5;
  float isTop = smoothstep(0.25, 0.85, n.y);

  // Cool matte slate-charcoal albedo (darker side, softly lit slate-grey top oval matching 02-vacutainer-pro)
  vec3 albedo = mix(vec3(0.030, 0.034, 0.040), vec3(0.082, 0.090, 0.100), isTop);
  albedo *= 1.0 + g * 0.035;

  // Soft wrapped studio lighting
  vec3 lKey = normalize(vec3(-0.62, 0.68, 0.40));
  vec3 lFill = normalize(vec3(0.70, 0.35, 0.45));
  vec3 lTop = vec3(0.0, 1.0, 0.0);
  float dKey = clamp((dot(n, lKey) + 0.38) / 1.38, 0.0, 1.0);
  float dFill = clamp((dot(n, lFill) + 0.45) / 1.45, 0.0, 1.0);
  float dTop = clamp(dot(n, lTop), 0.0, 1.0);

  vec3 col = albedo * (0.24 + 0.92 * dKey + 0.32 * dFill + 1.05 * dTop);

  // Delicate recessed concentric center ring on the flat top face
  float r = length(p.xz);
  if (p.y > 7.26) {
    float ringAO = 1.0 - 0.30 * exp(-pow((r - 0.53) / 0.048, 2.0));
    float ringLip = 0.022 * exp(-pow((r - 0.59) / 0.026, 2.0));
    float innerDish = 1.0 - 0.09 * (1.0 - smoothstep(0.45, 0.52, r));
    col = col * ringAO * innerDish + vec3(0.82, 0.87, 0.94) * ringLip;
  }

  // Soft broad rubber sheen on the beveled top rim and left side
  vec3 h = normalize(lKey + v);
  float spec = pow(max(dot(n, h), 0.0), 12.0) * 0.036;
  float bevelRim = smoothstep(0.18, 0.72, n.y) * (1.0 - smoothstep(0.78, 0.98, n.y));
  col += vec3(0.82, 0.87, 0.94) * (spec + bevelRim * 0.068 * (0.5 + 0.5 * dKey));

  // Crisp subtle dark seam where stopper overhangs the titanium collar
  col *= smoothstep(6.878, 6.915, p.y) * 0.72 + 0.28;
  // Soft grazing roll-off
  col += vec3(0.03, 0.034, 0.04) * pow(1.0 - ndv, 3.0) * (1.0 - 0.5 * isTop);
  return col;
}

// Shade the brushed dark-titanium crimp collar
vec3 shadeCollar(vec3 p, vec3 n, vec3 rd) {
  vec3 v = -rd;
  vec3 refl = reflect(rd, n);
  float phi = atan(p.x, p.z);
  // Fine horizontal & vertical brushed metal grain
  float gH = hash12(vec2(floor(p.y * 260.0), floor(phi * 18.0)));
  float gV = hash12(vec2(floor(phi * 220.0), floor(p.y * 24.0)));
  float grain = mix(gH, gV, 0.55) - 0.5;

  // Slightly flatten vertical normal component for anisotropic brushed-cylinder sheen
  vec3 anisoR = normalize(vec3(refl.x, refl.y * 0.55, refl.z));
  vec3 env = envTitanium(anisoR, grain);

  float ndv = clamp(dot(n, v), 0.0, 1.0);
  float f = fresnelSchlick(ndv, 0.58);
  vec3 base = vec3(0.045, 0.047, 0.048);
  vec3 col = base * 0.45 + env * (0.42 + 0.48 * f);

  // Crisp bright top chamfer line right below the stopper's shadow seam
  float topLip = exp(-pow((p.y - 6.845) / 0.018, 2.0));
  float topShadow = smoothstep(6.885, 6.848, p.y);
  col *= mix(0.22, 1.0, topShadow);
  col += vec3(0.65, 0.68, 0.70) * topLip * (0.25 + 0.75 * clamp(env.r, 0.0, 1.0));

  // Soft bottom rolled-crimp bevel highlight & underside AO
  float botAO = smoothstep(6.245, 6.325, p.y);
  float botLip = exp(-pow((p.y - 6.31) / 0.022, 2.0));
  col *= mix(0.16, 1.0, botAO);
  col += vec3(0.45, 0.47, 0.49) * botLip * 0.35;

  return col;
}

// Evaluate liquid volume color along a ray segment [pA -> pB] of length len
vec3 shadeLiquidVolume(vec3 pA, vec3 pB, float len, vec3 bgBehind, float isBlood, float y0, float fill) {
  vec3 pm = 0.5 * (pA + pB);
  float hNorm = clamp((pm.y - Y_CH_BOT) / max(0.25, y0 - Y_CH_BOT), 0.0, 1.0);
  float nearBot = exp(-(pm.y - Y_CH_BOT) * 4.2);
  float nearBotTight = exp(-(pA.y - Y_CH_BOT) * 8.5);
  float rx = pA.x / R_IN;

  if (isBlood > 0.5) {
    // Deep, velvety, jewel-like oxygenated-crimson / garnet via Beer-Lambert absorption
    vec3 sigma = vec3(1.55, 11.5, 13.0);
    vec3 trans = exp(-sigma * len);

    float edgeGlow = smoothstep(0.48, 0.98, abs(rx));
    float leftStrip = exp(-pow((rx + 0.56) / 0.22, 2.0));
    float rightStrip = exp(-pow((rx - 0.62) / 0.20, 2.0));
    float centerCore = exp(-rx * rx * 2.4);

    // Tight bottom glow so even low 10.5% vials keep a deep dark-garnet body above a glowing ruby base!
    float botPool = exp(-max(0.0, pA.y - Y_CH_BOT) * 11.5);
    float botSoft = exp(-max(0.0, pm.y - Y_CH_BOT) * 6.5) * (1.0 - 0.45 * hNorm);

    // Deep velvety dark-garnet core (matches 02-vacutainer-pro!)
    vec3 sss = vec3(0.058, 0.0007, 0.0011) * (0.55 + 0.65 * (1.0 - centerCore * 0.52));
    // Subtle rich crimson vertical luminance refracted from the left/right softboxes
    sss += vec3(0.105, 0.0014, 0.0020) * (leftStrip * 1.0 + rightStrip * 0.55);
    // Vivid ruby-crimson near the thin outer edges
    sss += vec3(0.22, 0.0028, 0.0036) * edgeGlow * (0.55 + 0.45 * (1.0 - hNorm));
    // Luminous ruby glow pooling right along the bottom of the chamber
    sss += vec3(0.36, 0.0045, 0.0045) * botSoft * (0.55 + 0.60 * centerCore);
    sss += vec3(0.88, 0.018, 0.010) * botPool * (0.45 + 0.70 * centerCore);
    // Delicate crimson rim right under the meniscus
    float nearTop = exp(-max(0.0, y0 - pA.y) * 12.0);
    sss += vec3(0.18, 0.004, 0.005) * nearTop * (0.35 + 0.65 * edgeGlow);

    vec3 backLight = bgBehind * 0.9 + vec3(0.38, 0.008, 0.008) * (0.25 + 0.75 * botPool + 0.65 * edgeGlow);
    return backLight * trans + sss * (1.0 - exp(-len * 2.1));
  } else {
    // Cool frosted-pewter translucent "before" fluid (moody opalescent slate-silver, NOT flat grey!)
    vec3 sigma = vec3(0.78, 0.74, 0.68);
    vec3 trans = exp(-sigma * len);

    float leftBand = exp(-pow((rx + 0.48) / 0.28, 2.0));
    float rightBand = exp(-pow((rx - 0.58) / 0.26, 2.0));
    float edgeSoft = smoothstep(0.55, 0.97, abs(rx));
    float centerDip = 1.0 - 0.28 * exp(-pow((rx - 0.08) / 0.46, 2.0));

    // Gentle milky vertical gradient: deeper slate-pewter upper-mid, softly brighter near base
    float vGrad = mix(0.155, 0.068, smoothstep(0.0, 0.75, hNorm));
    float cloud = 0.009 * sin(pm.y * 1.65 + rx * 2.1) * cos(pm.y * 0.9 - rx * 1.7);

    vec3 pewter = vec3(0.74, 0.81, 0.90) * (vGrad * centerDip + cloud);
    pewter += vec3(0.82, 0.88, 0.96) * (leftBand * 0.082 + rightBand * 0.036 + edgeSoft * 0.035);
    // Brighter luminous milky base bounce
    pewter += vec3(0.86, 0.91, 0.98) * (nearBot * 0.14 + nearBotTight * 0.24);
    // Soft brightening right beneath the meniscus
    float nearTop = exp(-max(0.0, y0 - pA.y) * 9.0);
    pewter += vec3(0.84, 0.90, 0.97) * nearTop * 0.065;

    float scatter = 1.0 - exp(-len * 1.4);
    return bgBehind * trans * 0.45 + pewter * (0.42 + 0.58 * scatter);
  }
}

// Find exit t of ray inside inner cavity starting at ro (already inside)
float exitInnerCavity(vec3 ro, vec3 rd) {
  vec2 tc = hitCyl(ro, rd, R_IN);
  float tMax = max(tc.y, 0.001);
  // Clamp against bottom & top planes
  if (rd.y < -1e-5) tMax = min(tMax, max(0.001, (Y_CH_BOT - ro.y) / rd.y));
  if (rd.y > 1e-5) tMax = min(tMax, max(0.001, (6.28 - ro.y) / rd.y));
  vec3 pe = ro + rd * tMax;
  if (ro.y > 0.54 && ro.y < 5.30 && pe.y > 0.54 && pe.y < 5.30) {
    return tMax;
  }
  // Refine inside curved base or shoulder/neck
  float t = 0.01;
  for (int i = 0; i < 14; i++) {
    vec3 p = ro + rd * t;
    float d = -sdGlassInner(vec2(length(p.xz), p.y));
    if (d < 0.002 || t >= tMax) break;
    t += max(d * 0.85, 0.008);
  }
  return min(t, tMax);
}

// Unroll the wall at this sample. Project distances back into screen pixels
// before splitting each cut into a silver edge, a shadow and a buried echo.
struct Wall {
  vec2 uv, scale, ghost;
  float shear;
};

vec2 projectCut(Wall w, vec2 v) {
  return v * w.scale + vec2(0.0, w.shear * v.x);
}

void cut(Wall w, vec2 a, vec2 b, float growth, float weight, inout vec4 best) {
  if (growth <= 0.0) return;
  if (abs(w.uv.y - (a.y + b.y) * 0.5) > abs(a.y - b.y) * 0.5 + 0.23) return;
  vec2 d = projectCut(w, b - a);
  vec2 p = projectCut(w, w.uv - a);
  float inv = inversesqrt(max(dot(d,d), 0.0001));
  vec2 t = d * inv;
  vec2 n = vec2(-t.y, t.x);
  float key = dot(n, vec2(-0.80, 0.60));
  if (key < 0.0) n = -n;
  float along = dot(p,t);
  float beyond = along - clamp(along, 0.0, min(1.0, growth) / max(inv, 0.00001));
  float dist = length(vec2(beyond, dot(p,n)));
  if (dist < abs(best.x)) {
    float tip = smoothstep(0.0, 0.27, growth - along * inv);
    best.xyz = vec3(dot(p,n) < 0.0 ? -dist : dist, abs(key), weight * tip);
  }
  vec2 q = p + w.ghost;
  float h = clamp(dot(q,t) * inv, 0.0, min(growth, 1.0));
  best.w = min(best.w, length(q - d * h) + 0.55 * (1.0 - weight));
}

vec4 fractures(Wall w, vec4 hit, float stage, float seed, inout vec2 outlet) {
  vec4 best = vec4(100.0, 0.0, 0.0, 100.0);
  vec2 prev = hit.xy;
  vec2 origin = hit.xy;
  float spin = seed * 2.37 + origin.x + origin.y * 0.37;
  for (int i = 0; i < 11; i++) {
    bool second = i >= 7;
    if (second && stage <= 2.0) break;
    float k = float(i);
    float h = hash12(vec2(k + spin, seed));
    float j = hash12(vec2(seed + 4.1, k));
    float angle = spin + (second ? k * 1.57 : k * 0.898) + (j - 0.5) * 0.53;
    vec2 ray = vec2(cos(angle), sin(angle));
    vec2 side = vec2(-ray.y, ray.x);
    vec2 a = second ? hit.zw : origin;
    float size = second ? 0.40 + h * 0.55 : 1.06 + h * 0.86;
    float g = second ? (stage - 2.0) * 0.55 : (stage - float(i % 2)) * 0.35;
    if (i == 10) g = stage - 4.0;
    float weight = second ? 0.59 : 0.82 + j * 0.18;
    vec2 b = a + (ray * 0.21 + side * (h - 0.5) * 0.12) * size;
    vec2 c = a + (ray * 0.43 + side * (j - 0.5) * 0.17) * size;
    vec2 d = a + (ray * 0.69 - side * (h - 0.5) * 0.24) * size;
    vec2 e = a + (ray + side * (j - 0.5) * 0.26) * size;
    cut(w, a, b, g / 0.21, weight, best);
    cut(w, b, c, (g - 0.21) / 0.22, weight * 0.91, best);
    cut(w, c, d, (g - 0.43) / 0.26, weight * 0.80, best);
    cut(w, d, e, min(1.0, (g - 0.69) / 0.31), weight * 0.67, best);
    if (!second) {
      // Broken polygonal stress fronts, tied to the actual ray joints.
      vec2 joint = i <= 2 ? b : c;
      if (i > 0 && i != 3 && i != 5) {
        float arc = stage - (i <= 2 ? 1.35 : 2.4);
        vec2 mid = mix(prev, joint, 0.56) - ray * (0.03 + h * 0.08);
        cut(w, prev, mid, arc * 3.1, 0.52, best);
        cut(w, mid, joint, arc * 3.1 - 1.0, 0.48, best);
      }
      if (i == 0 || i == 4 || i == 6)
        cut(w, c, c + ray * 0.28 + side * (j - 0.75) * 0.51, stage - (i == 6 ? 4.0 : 1.6), 0.56, best);
      prev = joint;
    }
  }

  // A running split down to the wet seam, then back up to the shoulder.
  if (stage > 2.0) {
    vec2 tip = origin;
    for (int i = 0; i < 2; i++) {
      vec2 end = i == 0 ? outlet : vec2(-origin.x * 0.64, 5.49);
      vec2 a = origin;
      float reach = i == 0 ? min(1.0, 1.32 / max(0.1, origin.y - end.y)) : 0.0;
      float g = min(stage - 2.0, 1.0) * reach + smoothstep(3.0, i == 0 ? 3.7 : 4.0, stage) * (1.0 - reach);
      float count = clamp(ceil(abs(end.y - origin.y) * 2.2), 2.0, 9.0);
      for (int k = 1; k <= 9; k++) {
        float f = float(k);
        if (f > count) break;
        vec2 b = mix(origin, end, f / count);
        if (f < count) b.x += (hash12(vec2(seed + float(i), f)) - 0.5) * 0.45;
        float growth = g * count - f + 1.0;
        if (growth <= 0.0) break;
        if (i == 0) tip = mix(a, b, min(1.0, growth));
        cut(w, a, b, growth, 0.87, best);
        if (k == 3 && growth >= 1.0) cut(w, b, b + vec2(0.38, i == 0 ? -0.28 : 0.28), stage - 3.1, 0.58, best);
        a = b;
      }
    }
    if (stage > 3.7) {
      float g = smoothstep(3.7, 4.0, stage);
      vec2 heel = vec2(outlet.x - 0.14, 0.39);
      vec2 kink = mix(outlet, heel, 0.42) - vec2(0.047, 0.0);
      cut(w, outlet, kink, g / 0.42, 0.74, best);
      cut(w, kink, heel, (g - 0.42) / 0.58, 0.60, best);
    }
    outlet = tip;
  }
  return best;
}

const vec3 SILVER = vec3(0.86, 0.94, 1.0);

vec3 fluid(float blood) {
  return mix(vec3(0.17, 0.19, 0.215), vec3(0.54, 0.003, 0.008), blood);
}

vec3 wetGlass(vec3 col, vec2 uv, vec4 leak, float blood, float stage, float px, float level) {
  float start = min(leak.y, level - 0.08);
  if (start < 0.42 || (stage < 4.0 && start < leak.y)) return col;
  float head = mix(start, 0.085 + blood * 0.025, leak.z);
  float trail = clamp(start - uv.y, 0.0, start - head);
  float x = uv.x - leak.x - 0.029 * sin(trail * 6.0) - 0.012 * sin(trail * 13.0);
  float bead = smoothstep(2.75, 3.0, stage) * (0.061 + 0.023 * blood * leak.z + 0.043 * sin(leak.z * 3.14));
  vec2 q = vec2(x, (uv.y - head) * 0.80);
  float r = length(q) - bead;
  vec2 stem = vec2(x, uv.y - start + trail);
  float width = mix(0.032, 0.048, blood) * smoothstep(0.0, 0.09, trail);
  float s = length(stem) - width;
  if (s < r && width > 0.001) {
    r = s;
    q = stem / width;
  } else q /= max(0.001, bead);
  if (r > px * 2.0 || bead < 0.001) return col;
  vec3 n = vec3(q, sqrt(max(0.0, 1.0 - dot(q,q))));
  float shine = pow(clamp(dot(n, vec3(-0.49, 0.48, 0.73)), 0.0, 1.0), 20.0);
  vec3 body = fluid(blood) * (0.06 + (0.44 + 0.43 * blood) * n.z * n.z + 0.72 * max(0.0, -n.y));
  float glint = strip(n.x, -0.65, -0.49, 0.16) * (0.55 + 0.45 * sin(17.0 * trail + 0.6));
  body += SILVER * (1.52 * shine + mix(0.24, 0.14, blood) * glint);
  col *= mix(0.45 - 0.21 * blood, 1.0, smoothstep(0.0, px * 1.7, r));
  return mix(body, col, smoothstep(-0.32 * px, 0.32 * px, r));
}

vec3 shadeCuts(vec3 col, vec3 p, vec3 ray, vec2 uv, vec4 hit, vec4 crack, int idx, float blood, float y0, vec2 tilt, vec4 wave) {
  float radius = max(1.0, u_vialPos[idx].z);
  float px = 1.0 / radius;
  vec4 leak = u_leak[idx];
  vec3 inner = p + ray * ((1.0 - R_IN) / max(0.45, -dot(p.xz, ray.xz)));
  Wall w = Wall(uv, radius * vec2(max(0.26, p.z), CP), vec2(0.0), radius * SP * p.x);
  w.ghost = projectCut(w, vec2(atan(inner.x, max(0.001, inner.z)), inner.y) - uv);
  vec4 line = fractures(w, hit, crack.x, float(idx + 1), leak.xy);
  float level = liqHeight(R_IN * vec2(sin(leak.x), cos(leak.x)), y0, tilt, wave);
  vec2 delta = uv - hit.xy;
  float dist = length(delta);
  float flash = 1.0 - smoothstep(0.0, 0.125, crack.y);
  float width = (0.48 + 0.17 * u_dpr + 0.21 * exp(-dist * 4.0)) * sqrt(max(0.0, line.z));
  float light = 1.0 - smoothstep(0.09, 0.71, abs(line.x - width * 0.42) / max(0.001, width));
  float shadow = 1.0 - smoothstep(0.10, 0.95, abs(line.x + width * 0.68) / max(0.001, width));
  float ghost = 1.0 - smoothstep(0.0, 0.72, line.w);
  float wet = smoothstep(2.0, 3.0, crack.x) * (1.0 - smoothstep(level - 0.08, level, uv.y));
  float edge = 1.0 - smoothstep(1.18, 1.47, abs(uv.x));
  edge *= strip(uv.y, 0.17, 5.49, 0.05);
  vec3 c = mix(col, fluid(blood) * 0.55, wet * (1.0 - smoothstep(0.0, 1.75, abs(line.x))) * 0.58);
  c *= 1.0 - 0.91 * shadow;
  c += SILVER * (light * (0.22 + 0.7 * line.y + flash) * line.z + ghost * 0.10);

  // Faceted chip with a dark center and a fresh bright lip.
  float pit = dist / (0.033 + crack.x * 0.012);
  if (pit < 1.6) {
    float a = dist < 0.0001 ? 0.0 : atan(delta.y, delta.x);
    float grain = abs(sin(3.0 * a + 0.52 * sin(5.0 * a + hit.y)));
    pit *= 0.76 + 0.39 * grain + 0.09 * sin(11.0 * a + dist * 88.0);
    float key = max(0.0, dot(delta, vec2(-0.8, 0.6)) / max(dist, 0.0001));
    c = mix(SILVER * (0.009 + 0.18 * grain * smoothstep(0.26, 0.64, pit)), c, smoothstep(0.78, 1.14, pit));
    c += SILVER * (0.13 + key * 0.82) * strip(pit, 0.59, 0.94, 0.15);
  }
  c += SILVER * (flash * 2.4 * exp(-dist * 8.0));
  col = mix(col, c, edge);
  return crack.x > 2.75 ? wetGlass(col, uv, leak, blood, crack.x, px, level) : col;
}

// Shade a glass hit point (outer wall -> inner cavity -> liquid/air/plug -> back wall)
vec3 shadeGlass(vec3 pOut, vec3 nOut, vec3 rd, vec3 bgCol, float isBlood, float fill, vec2 tilt, vec4 wave, int idx) {
  float seed = float(idx) + 1.0;
  vec4 crack = u_crack[idx];
  bool cracked = crack.x > 0.0 && pOut.y < 5.55 && pOut.z > 0.04;
  vec2 uv = vec2(0.0);
  vec4 hit = vec4(0.0);
  if (cracked) {
    uv = vec2(atan(pOut.x, pOut.z), pOut.y);
    hit = u_impact[idx];
    if (crack.x > 2.0) {
      vec2 q = uv - hit.xy;
      float phi = dot(q,q) < 1e-8 ? 0.0 : atan(q.y, q.x);
      // Only the nearest spoke can jitter across this sample.
      float spin = seed * 2.37 + hit.x + hit.y * 0.37;
      float angle = mod(phi - spin + 0.449, 6.283185);
      float k = floor(angle / 0.898);
      float ray = k * 0.898 + (hash12(vec2(seed + 4.1, k)) - 0.5) * 0.53;
      float sector = angle - 0.449 < ray ? mod(k + 6.0, 7.0) : k;
      float jog = (hash12(vec2(sector, seed)) - 0.5) * 0.076 * smoothstep(2.0, 3.0, crack.x);
      jog *= (1.0 - smoothstep(0.62, 1.64, length(q))) * smoothstep(0.23, 0.58, pOut.z);
      jog *= strip(uv.y, 0.28, 5.36, 0.13);
      vec3 facet = nOut + vec3(nOut.z, 0.59, -nOut.x) * jog;
      nOut = facet * inversesqrt(max(dot(facet, facet), 0.0001));
    }
  }
  vec3 v = -rd;
  float cosI = clamp(dot(nOut, v), 0.0, 1.0);
  float fOut = fresnelSchlick(cosI, 0.042);
  vec3 rOut = reflect(rd, nOut);
  vec3 specOut = envGlass(rOut);

  // Refract into outer glass (air -> glass)
  vec3 rdG = refract(rd, nOut, 1.0 / IOR_GLASS);
  if (dot(rdG, rdG) < 0.001) rdG = rOut;

  float y0 = mix(Y_CH_BOT, Y_CH_TOP, clamp(fill, 0.0, 1.0));

  // Find inner cavity entry along (pOut, rdG)
  float tIn = -1.0;
  if (pOut.y > 0.56 && pOut.y < 5.28) {
    vec2 tc = hitCyl(pOut, rdG, R_IN);
    if (tc.x <= tc.y && tc.y > 0.0) {
      float cand = max(tc.x, 0.001);
      float cy = pOut.y + rdG.y * cand;
      if (cy > 0.52 && cy < 5.32) tIn = cand;
    }
  }
  if (tIn < 0.0) {
    float t = 0.008;
    for (int i = 0; i < 16; i++) {
      vec3 p = pOut + rdG * t;
      vec2 q = vec2(length(p.xz), p.y);
      if (sdGlassOuter(q) > 0.015) break;
      float di = sdGlassInner(q);
      if (di < 0.0025) { tIn = t; break; }
      t += max(di * 0.82, 0.012);
      if (t > 2.2) break;
    }
  }

  vec3 insideCol = bgCol;

  if (tIn < 0.0) {
    // Ray stays entirely in the thick optical glass wall (side rim, shoulder curve, or thick bottom base!)
    float rx = pOut.x;
    float edgeBand = smoothstep(0.72, 0.99, abs(rx));
    // Dark-field crystal edge with crisp bright internal reflection line
    vec3 gEnv = envGlass(rdG);
    insideCol = bgCol * 0.35 + gEnv * 0.22;

    if (pOut.y < 0.42) {
      // Thick flat-rounded optical glass base (acts as a glowing lens!)
      float by = clamp(pOut.y / 0.36, 0.0, 1.0);
      float center = exp(-rx * rx * 1.65);
      float ring1 = exp(-pow((by - 0.28) / 0.14, 2.0));
      float ring2 = exp(-pow((by - 0.72) / 0.16, 2.0));
      float botRim = exp(-pow((by - 0.10) / 0.07, 2.0));
      float darkLine = 1.0 - 0.55 * exp(-pow((by - 0.48) / 0.08, 2.0));
      if (isBlood > 0.5) {
        // Jewel-like glowing ruby optical glass base with crisp dark garnet band & bright silver-rose bottom rim
        float darkBand = 1.0 - 0.78 * exp(-pow((by - 0.52) / 0.11, 2.0));
        vec3 ruby = vec3(1.25, 0.018, 0.010) * (ring1 * 1.05 + ring2 * 0.72) * (0.32 + 0.88 * center);
        ruby += vec3(1.65, 0.095, 0.035) * ring1 * center * 0.85;
        ruby += vec3(0.95, 0.58, 0.55) * botRim * (0.28 + 0.72 * center);
        ruby += vec3(0.14, 0.002, 0.003) * (1.0 - 0.45 * edgeBand);
        insideCol = ruby * darkBand;
      } else {
        float darkBand = 1.0 - 0.68 * exp(-pow((by - 0.50) / 0.10, 2.0));
        vec3 silver = vec3(0.72, 0.78, 0.86) * (ring1 * 0.58 + ring2 * 0.42) * (0.38 + 0.72 * center);
        silver += vec3(1.15, 1.22, 1.30) * botRim * (0.35 + 0.65 * center);
        silver += vec3(0.08, 0.095, 0.115);
        insideCol = silver * darkBand;
      }
    } else if (pOut.y > 5.32) {
      // Shoulder & neck thick glass rim: crisp bright specular ring + dark contrast
      float sh = smoothstep(5.32, 5.65, pOut.y) * (1.0 - smoothstep(5.78, 6.02, pOut.y));
      insideCol = bgCol * 0.25 + envGlass(reflect(rdG, -nOut)) * (0.48 + 0.45 * sh);
      if (isBlood > 0.5 && pOut.y > 5.88) {
        // Subtle dark burgundy bounce in the neck glass (signature detail from 02-vacutainer-pro!)
        insideCol += vec3(0.14, 0.008, 0.012) * (1.0 - 0.5 * abs(rx));
      }
    } else {
      // Side wall of the cylinder: subtle tint bleed from liquid below y0
      float inLiqBand = 1.0 - smoothstep(y0 - 0.04, y0 + 0.04, pOut.y);
      vec3 rimTint = isBlood > 0.5 ? vec3(0.55, 0.025, 0.025) : vec3(0.34, 0.38, 0.43);
      float brightLine = exp(-pow((abs(rx) - 0.935) / 0.028, 2.0));
      insideCol = mix(vec3(0.012, 0.013, 0.016), rimTint, inLiqBand * 0.65);
      insideCol += vec3(0.75, 0.80, 0.86) * brightLine * (0.28 + 0.22 * (1.0 - inLiqBand));
    }
  } else {
    vec3 pIn = pOut + rdG * tIn;
    vec3 nIn = calcNormalInner(pIn); // points outward (from cavity into glass)
    float surfAtEntry = liqHeight(pIn.xz, y0, tilt, wave);
    bool startsInLiq = (pIn.y < surfAtEntry) && (pIn.y < 5.32);

    if (startsInLiq) {
      // Glass -> Liquid
      vec3 rdL = refract(rdG, nIn, IOR_GLASS / IOR_LIQ);
      if (dot(rdL, rdL) < 0.001) rdL = reflect(rdG, nIn);
      float tExit = exitInnerCavity(pIn, rdL);
      float tSurf = hitLiqSurface(pIn, rdL, 0.002, tExit, y0, tilt, wave);
      float len = tSurf > 0.0 ? tSurf : tExit;
      vec3 pEnd = pIn + rdL * len;

      vec3 vol = shadeLiquidVolume(pIn, pEnd, len, bgCol, isBlood, y0, fill);

      // If ray hits the underside of a tilted/rippling wave, add glossy TIR reflection!
      if (tSurf > 0.0) {
        vec3 nL = -liqNormal(pEnd.xz, y0, tilt, wave);
        vec3 rL = reflect(rdL, nL);
        float cL = clamp(dot(nL, -rdL), 0.0, 1.0);
        float fL = fresnelSchlick(cL, 0.12);
        vec3 underCol = isBlood > 0.5
          ? (vec3(0.85, 0.05, 0.06) + envGlass(rL) * vec3(1.1, 0.35, 0.35))
          : (vec3(0.38, 0.42, 0.47) + envGlass(rL) * 0.55);
        vol = mix(vol, underCol, clamp(fL * 0.75, 0.15, 0.85));
      }

      // Glistening luminous micro-bubbles inside blood vials
      if (isBlood > 0.5) {
        vec4 bub = traceBubbles(pIn, rdL, len, y0, tilt, wave, seed);
        vol += bub.rgb * bub.a;
      }

      // Crisp luminous front meniscus contact line right where liquid kisses the inner glass wall
      float dMen = surfAtEntry - pIn.y;
      float menLine = exp(-pow(dMen / 0.020, 2.0));
      float menGlow = exp(-dMen / 0.055);
      if (isBlood > 0.5) {
        vol += vec3(0.95, 0.09, 0.09) * menLine * 0.68 + vec3(0.28, 0.006, 0.008) * menGlow * 0.42;
      } else {
        vol += vec3(0.62, 0.68, 0.76) * menLine * 0.58 + vec3(0.20, 0.23, 0.27) * menGlow * 0.22;
      }

      // Subtle inner-wall reflection
      float fIn = fresnelSchlick(clamp(dot(nIn, -rdG), 0.0, 1.0), 0.008);
      insideCol = mix(vol, envGlass(reflect(rdG, nIn)) * 0.55, fIn * 0.5);
    } else {
      // Glass -> Air
      float cosIn = clamp(dot(nIn, -rdG), 0.0, 1.0);
      vec3 rdA = refract(rdG, nIn, IOR_GLASS);
      bool tir = dot(rdA, rdA) < 0.001;
      if (tir) {
        // Total internal reflection inside the empty glass wall -> crisp bright crystal rim!
        vec3 rTir = reflect(rdG, nIn);
        insideCol = bgCol * 0.2 + envGlass(rTir) * 0.62;
        if (pIn.y > 5.35 && pIn.y < 5.95) insideCol *= 1.25;
      } else {
        float tExit = exitInnerCavity(pIn, rdA);
        vec3 airCol = bgCol * 0.92;

        // Subtle back inner-wall reflection (keeps center crystal-clear dark-field!)
        vec3 pBack = pIn + rdA * tExit;
        vec3 nBack = -calcNormalInner(pBack);
        float fBack = fresnelSchlick(clamp(dot(nBack, -rdA), 0.0, 1.0), 0.025);
        vec3 rBack = reflect(rdA, nBack);
        airCol += envGlass(rBack) * (0.035 + 0.24 * fBack);

        // Check inner rubber stopper plug visible inside the narrow glass neck
        if (pIn.y > 5.80 || pBack.y > 5.80) {
          vec2 tp = hitCyl(pIn, rdA, 0.50);
          if (tp.x <= tp.y && tp.x < tExit && tp.y > 0.0) {
            float th = max(tp.x, 0.0);
            vec3 pp = pIn + rdA * th;
            if (pp.y > 5.96 && pp.y < 6.32) {
              vec3 plugCol = vec3(0.010, 0.011, 0.013);
              float plugShade = 0.5 + 0.5 * (-pp.x / 0.50);
              plugCol += vec3(0.018, 0.020, 0.024) * plugShade;
              // Signature subtle deep-burgundy reflection on the stopper plug of blood vials!
              if (isBlood > 0.5) {
                float bMask = smoothstep(5.96, 6.08, pp.y) * (1.0 - smoothstep(6.20, 6.30, pp.y));
                plugCol += vec3(0.075, 0.0025, 0.004) * (0.45 + 0.55 * bMask);
              }
              airCol = plugCol;
            }
          }
          // Thin crisp horizontal glass ring highlights at the shoulder-neck crease
          float crease = exp(-pow((pIn.y - 5.85) / 0.032, 2.0));
          float shRing = exp(-pow((pIn.y - 5.58) / 0.042, 2.0));
          airCol += vec3(0.82, 0.86, 0.92) * (crease * 0.24 + shRing * 0.16) * (0.25 + 0.75 * abs(pIn.x));
        }

        // Check if ray hits the 3D top liquid surface from above!
        float tSurf = hitLiqSurface(pIn, rdA, 0.001, tExit, y0, tilt, wave);
        if (tSurf > 0.0) {
          vec3 pS = pIn + rdA * tSurf;
          vec3 nL = liqNormal(pS.xz, y0, tilt, wave);
          float cosL = clamp(dot(nL, -rdA), 0.0, 1.0);
          float fL = fresnelSchlick(cosL, 0.032);
          vec3 rL = reflect(rdA, nL);

          // Refract down into the liquid
          vec3 rdL = refract(rdA, nL, 1.0 / IOR_LIQ);
          if (dot(rdL, rdL) < 0.001) rdL = rL;
          float tLExit = exitInnerCavity(pS, rdL);
          vec3 pLEnd = pS + rdL * tLExit;
          vec3 under = shadeLiquidVolume(pS, pLEnd, tLExit, bgCol, isBlood, y0, fill);

          // Crisp glossy studio reflection on the tilted/rippling liquid surface!
          vec3 surfEnv = envGlass(rL);
          // Extra crisp overhead specular for wave crests
          vec3 lWave1 = normalize(vec3(-0.48, 0.82, -0.32));
          vec3 lWave2 = normalize(vec3(0.55, 0.78, -0.28));
          float wSpec = pow(max(dot(rL, lWave1), 0.0), 36.0) * 1.65
                      + pow(max(dot(rL, lWave2), 0.0), 28.0) * 0.95;

          float rn = clamp(length(pS.xz) / R_IN, 0.0, 1.0);
          float rimRing = smoothstep(0.76, 0.99, rn);

          if (isBlood > 0.5) {
            // Deep glossy crimson-garnet surface with crisp white-rose specular ribbons on wave crests!
            vec3 reflCol = surfEnv * vec3(1.05, 0.65, 0.66) * 0.62 + vec3(1.85, 1.45, 1.45) * wSpec * 1.15;
            vec3 topTint = under * 0.95 + vec3(0.14, 0.004, 0.006) * (0.30 + 0.70 * rimRing);
            airCol = mix(topTint, reflCol, clamp(0.14 + 0.74 * fL, 0.0, 0.88));
            // Luminous crimson-white curved meniscus ring where liquid kisses the glass wall
            airCol += vec3(1.15, 0.20, 0.20) * pow(rimRing, 2.4) * 0.65;
            // Crisp specular glint along sloped wave crests
            float slope = clamp(1.0 - nL.y, 0.0, 1.0);
            airCol += vec3(1.55, 1.18, 1.18) * wSpec * (0.32 + 0.85 * slope);
          } else {
            vec3 reflCol = surfEnv * vec3(0.92, 0.96, 1.0) * 0.55 + vec3(1.15, 1.22, 1.28) * wSpec * 0.45;
            vec3 topTint = under * 0.78 + vec3(0.085, 0.095, 0.11);
            airCol = mix(topTint, reflCol, clamp(0.20 + 0.65 * fL, 0.0, 0.85));
            airCol += vec3(0.72, 0.78, 0.86) * pow(rimRing, 2.2) * 0.52;
          }
        }

        // Subtle dark-crimson bounce just above the blood meniscus on the inner wall
        if (isBlood > 0.5 && pIn.y > surfAtEntry && pIn.y < surfAtEntry + 0.18) {
          float dUp = pIn.y - surfAtEntry;
          airCol += vec3(0.32, 0.018, 0.02) * exp(-dUp * 18.0) * (0.3 + 0.7 * abs(pIn.x));
        }

        float fIn = fresnelSchlick(cosIn, 0.038);
        insideCol = mix(airCol, envGlass(reflect(rdG, nIn)) * 0.65, fIn * 0.55);
      }
    }
  }

  // Subtle dark contact AO right underneath the overhanging titanium crimp collar
  if (pOut.y > 6.08) {
    float colAO = smoothstep(6.255, 6.13, pOut.y);
    insideCol *= mix(0.22, 1.0, colAO);
    specOut *= mix(0.35, 1.0, colAO);
  }

  // Extra jewel-like crispness on the curved shoulder & neck crescents
  float shoulderBoost = 1.0 + 0.75 * smoothstep(5.38, 5.64, pOut.y) * (1.0 - smoothstep(5.78, 6.05, pOut.y));
  float edgeDark = mix(0.45, 1.0, smoothstep(0.0, 0.16, cosI));

  // Over deep blood liquid, keep white glass haze restrained so the crimson stays rich & saturated!
  float overBlood = isBlood * (1.0 - smoothstep(y0 - 0.05, y0 + 0.08, pOut.y));
  float reflW = clamp(fOut * 0.88 + 0.022, 0.0, 0.85) * mix(1.0, 0.36, overBlood);
  vec3 col = insideCol * (1.0 - fOut * 0.58) * edgeDark + specOut * reflW * shoulderBoost;

  // Sleek, crisp vertical softbox specular streaks on both sides (matching 02-vacutainer-pro!)
  if (pOut.y > 0.20 && pOut.y < 5.55) {
    float nx = nOut.x;
    float sL = exp(-pow((nx + 0.58) / 0.085, 2.0)) * 0.068;
    float sLEdge = exp(-pow((nx + 0.84) / 0.026, 2.0)) * 0.18;
    float sR = exp(-pow((nx - 0.62) / 0.075, 2.0)) * 0.038;
    float sREdge = exp(-pow((nx - 0.86) / 0.024, 2.0)) * 0.12;
    float fade = smoothstep(0.20, 0.45, pOut.y) * (1.0 - smoothstep(5.35, 5.55, pOut.y));
    float liqAtten = mix(1.0, 0.32, overBlood);
    vec3 streakTint = mix(vec3(0.95, 0.97, 1.0), vec3(1.0, 0.52, 0.52), overBlood * 0.55);
    col += streakTint * (sL + sLEdge + sR + sREdge) * fade * liqAtten;
  }

  if (cracked) return shadeCuts(col, pOut, rdG, uv, hit, crack, idx, isBlood, y0, tilt, wave);
  return col;
}

// Intersect the orthographic view with y = 0, then shape the wet footprint in XZ.
vec3 puddle(vec3 bg, vec2 d, vec4 leak, float blood, float radius) {
  if (leak.w <= 0.0) return bg;
  vec2 size = vec2(1.18, 1.42) * leak.w;
  vec2 q = (vec2(d.x, -d.y / SP) - vec2(sin(leak.x) * 0.62, 1.18)) / max(size, vec2(0.001));
  float l = length(q);
  if (l > 1.6) return bg;
  vec2 n = q / max(l, 0.001);
  float edge = l - 1.0 + 0.052 * sin(6.2 * n.x + n.y) + 0.080 * n.x * n.y + 0.043 * sin(5.0 * n.y);
  float dist = edge * radius * size.x / max(1.0, length(vec2(n.x, n.y / SP)));
  vec3 dye = fluid(blood);
  bg += dye * 0.07 * (1.0 - smoothstep(0.0, 0.45, edge)) * leak.w;
  float rim = strip(dist, -1.5, -0.28, 0.72);
  float key = strip(n.x, -0.80, -0.34, 0.16) * smoothstep(0.0, 0.54, n.y);
  float streak = strip(q.x, -0.58, -0.08, 0.12) * strip(q.y + q.x * 0.13, 0.32, 0.43, 0.09);
  vec3 pool = dye * (max(0.05, 0.16 + 0.12 * blood + 0.19 * q.y) + 0.64 * rim);
  vec3 gloss = mix(SILVER, vec3(1.0, 0.81, 0.76), blood);
  pool += gloss * rim * (key * 0.53 + 0.14 * strip(n.x, 0.54, 0.82, 0.18)) + SILVER * 0.56 * streak;
  pool *= (0.17 + 0.83 * smoothstep(0.0, 0.92, -dist)) * smoothstep(0.64, 1.35, length(vec2(d.x, d.y / SP)));
  return mix(bg, pool, (1.0 - smoothstep(-0.43, 0.43, dist)) * smoothstep(0.0, 0.16, leak.w));
}

// Separate clocks keep the first chips on the floor when the next split opens.
vec3 flecks(vec3 col, vec2 fc) {
  for (int i = 0; i < 8; i++) {
    vec4 c = u_crack[i];
    if (c.x <= 2.0) continue;
    vec4 vp = u_vialPos[i];
    vec2 d = (fc - vp.xy) / max(1.0, vp.z);
    if (abs(d.x) > 1.85 || d.y < -0.42 || d.y > 5.8) continue;
    if (d.y > 0.38 && c.z > 0.86 && (c.x <= 3.0 || c.w > 0.86) && c.y > 0.35) continue;
    vec2 o = u_impact[i].xy;
    vec2 start = vec2(sin(o.x), o.y * CP - cos(o.x) * SP);
    for (int k = 0; k < 12; k++) {
      bool dust = k >= 10;
      if ((k >= 3 && c.x <= 3.0) || (dust && (c.x < 4.0 || c.y > 0.35))) break;
      float age = dust ? c.y : (k < 3 ? c.z : c.w);
      float h = hash12(vec2(float(k), float(i) + 1.0));
      float j = (float((k / 2) % 5) + 0.94 * fract(h * 21.7)) * 0.2;
      float t = age / (0.39 + 0.24 * h);
      float bounce = clamp((t - 1.0) * 4.0, 0.0, 1.0);
      float u = min(1.0, t);
      float x = (k % 2 == 0 ? 1.0 : -1.0) * (0.55 + 0.98 * j);
      float y = j < 0.55 ? -0.17 - h * 0.13 : 0.05 - h * 0.28;
      vec2 p = vec2(mix(start.x, x, 0.94 * u + 0.06 * bounce), mix(start.y, y, u * u));
      p.y += (1.4 + 1.25 * j) * u * (1.0 - u) + 0.52 * bounce * (1.0 - bounce);
      vec2 q = (d - p) * vp.z;
      float a = 1.14 * (h - 0.5) + (1.0 - u) * (7.5 + 12.0 * j);
      vec2 axis = vec2(cos(a), sin(a));
      q = vec2(dot(q, axis), dot(q, vec2(-axis.y, axis.x)));
      float size = dust ? 0.53 : 0.76 + h * 0.83;
      float sd = abs(q.x) * 0.32 + abs(q.y) - size * (0.31 + u_dpr * 0.23);
      float glint = 0.12 + 1.32 * smoothstep(-0.42, 0.55, q.y + h - 0.36);
      float alpha = 1.0 - smoothstep(-0.42, 0.42, sd);
      if (dust) alpha *= 1.0 - smoothstep(0.05, 0.35, age);
      else if (k % 4 != 1) alpha *= mix(1.0, 0.13 + 0.28 * fract(h * 9.3), bounce);
      col = mix(col, SILVER * glint, alpha);
    }
  }
  return col;
}

// Compute the seamless matte dark studio floor + contact shadows + subtle ruby/pewter caustics
vec3 evalStudio(vec2 fc) {
  vec3 col = BG_LIN;

  // Broad, soft matte-charcoal studio floor spotlight per row (matches 02-vacutainer-pro!)
  for (int r = 0; r < 2; r++) {
    if (r >= u_rows) break;
    vec4 ri = u_rowInfo[r];
    float rPx = ri.w;
    float dx = (fc.x - ri.x) / max(ri.z * 1.18, 1.0);
    float dy = (fc.y - ri.y) / max(rPx, 1.0);
    // Floor sits below & slightly behind baseY; fades softly upward into near-black backdrop
    float yDown = dy < 0.0 ? exp(-pow(dy / 2.35, 2.0)) : exp(-pow(dy / 1.45, 2.0));
    float xFall = exp(-dx * dx * 1.65);
    float pool = yDown * xFall;
    // Slight subtle horizon lift right behind the vial bases
    float horizon = exp(-pow((dy - 0.35) / 2.6, 2.0)) * exp(-dx * dx * 1.25) * 0.32;
    col += vec3(0.024, 0.0255, 0.028) * pool + vec3(0.0095, 0.010, 0.0115) * horizon;
  }

  // Per-vial soft contact shadow + subtle bounce / ruby caustic glow
  for (int i = 0; i < 8; i++) {
    vec4 vp = u_vialPos[i];
    float rPx = vp.z;
    if (rPx <= 0.5) continue;
    vec2 d = (fc - vp.xy) / rPx;
    if (abs(d.x) > 3.2 || d.y > 1.2 || d.y < -2.6) continue;

    vec4 st = u_vialState[i];
    float isBlood = vp.w;
    float tiltX = st.y;
    float fill = st.x;

    // Tight dark contact occlusion directly under the resting glass ring
    float aoTight = exp(-pow(d.x / 0.88, 2.0) - pow((d.y + 0.06) / 0.16, 2.0));
    // Broader soft grounding shadow
    float aoSoft = exp(-pow(d.x / 1.32, 2.0) - pow((d.y + 0.22) / 0.48, 2.0));
    // Very soft forward shadow
    float aoWide = exp(-pow(d.x / 1.75, 2.0) - pow((d.y + 0.55) / 0.92, 2.0));
    col *= (1.0 - 0.86 * aoTight) * (1.0 - 0.52 * aoSoft) * (1.0 - 0.22 * aoWide);

    // Subtle refracted caustic glow on the matte floor right in front of each vial
    float shift = tiltX * 0.35;
    float cCore = exp(-pow((d.x - shift) / 0.58, 2.0) - pow((d.y + 0.16) / 0.14, 2.0));
    float cBloom = exp(-pow((d.x - shift * 1.4) / 1.18, 2.0) - pow((d.y + 0.42) / 0.52, 2.0));
    if (isBlood > 0.5) {
      float strength = 0.78 + 0.35 * clamp(fill, 0.0, 1.0) + 0.22 * abs(tiltX);
      col += vec3(0.11, 0.006, 0.005) * cCore * strength;
      col += vec3(0.032, 0.0022, 0.0025) * cBloom * strength;
    } else {
      col += vec3(0.028, 0.031, 0.035) * cCore;
      col += vec3(0.009, 0.010, 0.012) * cBloom;
    }
    if (u_crack[i].x > 3.0 && abs(d.y) < 0.55)
      col = puddle(col, d, u_leak[i], isBlood, rPx);
  }

  return col;
}

// Trace a single vial at physical-pixel coordinate fc. Returns vec4(color, alpha).
vec4 renderVial(int idx, vec2 fc, vec3 bgCol) {
  vec4 vp = u_vialPos[idx];
  float rPx = vp.z;
  vec4 st = u_vialState[idx];
  vec4 wv = u_vialWave[idx];

  float px = (fc.x - vp.x) / rPx;
  float py = (fc.y - vp.y) / rPx;

  // Orthographic ray pitched down by PITCH (~6 deg)
  vec3 ro = vec3(px, py * CP + 4.0 * SP, -py * SP + 4.0 * CP);
  vec3 rd = vec3(0.0, -SP, -CP);

  // Subtle rigid rock around the resting bottom rim when clicked/shaken
  float ang = st.w;
  if (abs(ang) > 1e-4) {
    float pivX = ang > 0.0 ? -0.76 : 0.76;
    float ca = cos(-ang), sa = sin(-ang);
    vec2 p = ro.xy - vec2(pivX, 0.0);
    ro.xy = vec2(p.x * ca - p.y * sa, p.x * sa + p.y * ca) + vec2(pivX, 0.0);
    rd.xy = vec2(rd.x * ca - rd.y * sa, rd.x * sa + rd.y * ca);
  }

  // Analytic bounding cylinder cull (r = 1.015)
  vec2 tc = hitCyl(ro, rd, 1.015);
  if (tc.x > tc.y) return vec4(0.0);
  float tStart = max(tc.x - 0.02, 0.0);
  float tEnd = tc.y + 0.02;

  // Fast path: exact analytic cylinder intersection in the straight glass body!
  float tHit = -1.0;
  float mat = 0.0;
  float minD = 1e5;

  float yAtStart = ro.y + rd.y * tStart;
  if (yAtStart > 0.42 && yAtStart < 5.34) {
    vec2 tb = hitCyl(ro, rd, 1.0);
    if (tb.x <= tb.y) {
      float yh = ro.y + rd.y * tb.x;
      if (yh > 0.25 && yh < 5.39) {
        tHit = tb.x;
        mat = 1.0;
        minD = 0.0;
      }
    } else {
      // Slightly outside silhouette -> compute exact pixel AA coverage
      return vec4(0.0);
    }
  }

  // General revolved-SDF sphere trace (base, shoulder, neck, collar, stopper)
  if (tHit < 0.0) {
    float t = tStart;
    // Skip straight down to y = 7.36 plane for grazing rays hitting the flat stopper top
    if (ro.y + rd.y * t > 7.36 && rd.y < -1e-4) {
      t = max(t, (7.36 - ro.y) / rd.y);
    }
    for (int i = 0; i < 56; i++) {
      if (t > tEnd) break;
      vec3 p = ro + rd * t;
      if (p.y < -0.18 && rd.y <= 0.0) break;
      vec2 m = mapOuter(p);
      if (m.x < minD) minD = m.x;
      if (m.x < 0.0012) {
        tHit = t;
        mat = m.y;
        break;
      }
      t += max(m.x, 0.0018);
    }
  }

  if (tHit < 0.0) return vec4(0.0);

  vec3 p = ro + rd * tHit;
  vec3 n = calcNormalMat(p, mat);
  vec3 col;
  if (mat < 1.5) {
    col = shadeGlass(p, n, rd, bgCol, vp.w, st.x, st.yz, wv, idx);
  } else if (mat < 2.5) {
    col = shadeCollar(p, n, rd);
  } else {
    col = shadeCap(p, n, rd);
  }

  // 4x RGSS in main() handles silhouette & flat-top AA cleanly with zero grazing-angle holes
  return vec4(col, 1.0);
}

void main() {
  vec2 fc = gl_FragCoord.xy;
  vec3 bg = evalStudio(fc);
  vec3 col = bg;

  // Find which vial AABB (if any) this pixel touches; empty pixels exit immediately!
  int hitIdx = -1;
  for (int i = 0; i < 8; i++) {
    vec4 vp = u_vialPos[i];
    float rPx = vp.z;
    if (rPx <= 0.5) continue;
    float dx = abs(fc.x - vp.x);
    float dy = fc.y - vp.y;
    if (dx <= rPx * 1.32 && dy >= -rPx * 0.26 && dy <= rPx * 7.62) {
      hitIdx = i;
      break;
    }
  }

  if (hitIdx >= 0) {
    // 4x rotated-grid supersampling only inside the tight vial AABB for razor-sharp
    // meniscus, collar seams, shoulder highlights, and silhouette edges!
    const vec2 OFF[4] = vec2[4](
      vec2(-0.375, -0.125),
      vec2( 0.125, -0.375),
      vec2( 0.375,  0.125),
      vec2(-0.125,  0.375)
    );
    vec3 acc = vec3(0.0);
    for (int s = 0; s < 4; s++) {
      vec4 v = renderVial(hitIdx, fc + OFF[s], bg);
      acc += mix(bg, v.rgb, v.a);
    }
    col = acc * 0.25;
  }

  if (u_chips) col = flecks(col, fc);
  vec3 srgb = linToSrgb(tonemap(col));

  // Seamless edge fade to exact .rack background (zero rectangular seam on any display)
  float padX = 18.0 * u_dpr;
  float padY = 14.0 * u_dpr;
  float ex = smoothstep(0.0, padX, fc.x) * smoothstep(0.0, padX, u_res.x - fc.x);
  float ey = smoothstep(0.0, padY, fc.y) * smoothstep(0.0, padY, u_res.y - fc.y);
  float mask = ex * ey;

  // Subtle interleaved-gradient-noise dither to prevent 8-bit banding in dark gradients
  float dither = (ign(fc) - 0.5) / 255.0;
  srgb = clamp(mix(BG_SRGB, srgb, mask) + dither, 0.0, 1.0);

  // Premultiplied alpha fading smoothly to transparent at the very outer border
  fragColor = vec4(srgb * mask, mask);
}
`

function compile(gl, type, src) {
  const sh = gl.createShader(type)
  gl.shaderSource(sh, src)
  gl.compileShader(sh)
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh)
    gl.deleteShader(sh)
    throw new Error("Shader compile failed: " + log)
  }
  return sh
}

function createProgram(gl) {
  const vs = compile(gl, gl.VERTEX_SHADER, VERT)
  const fs = compile(gl, gl.FRAGMENT_SHADER, FRAG)
  const prog = gl.createProgram()
  gl.attachShader(prog, vs)
  gl.attachShader(prog, fs)
  gl.linkProgram(prog)
  gl.deleteShader(vs)
  gl.deleteShader(fs)
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    const log = gl.getProgramInfoLog(prog)
    gl.deleteProgram(prog)
    throw new Error("Program link failed: " + log)
  }
  return prog
}

export function initVials() {
  const rack = document.querySelector(".rack")
  const stage = rack?.querySelector(".vials-stage")
  const canvas = rack?.querySelector(".vials-canvas")
  const slots = rack ? Array.from(rack.querySelectorAll(".tube-slot")) : []
  if (!rack || !stage || !canvas || slots.length !== COUNT) return

  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)")
  const isReduced = () => reduced.matches

  const gl = canvas.getContext("webgl2", {
    alpha: true,
    premultipliedAlpha: true,
    antialias: false,
    depth: false,
    stencil: false,
    powerPreference: "high-performance",
  })
  if (!gl) return

  let prog = null
  let vao = null
  let loc = null

  function setupGL() {
    prog = createProgram(gl)
    vao = gl.createVertexArray()
    gl.bindVertexArray(vao)
    gl.useProgram(prog)
    loc = {
      res: gl.getUniformLocation(prog, "u_res"),
      dpr: gl.getUniformLocation(prog, "u_dpr"),
      time: gl.getUniformLocation(prog, "u_time"),
      rows: gl.getUniformLocation(prog, "u_rows"),
      rowInfo: gl.getUniformLocation(prog, "u_rowInfo[0]"),
      vialPos: gl.getUniformLocation(prog, "u_vialPos[0]"),
      vialState: gl.getUniformLocation(prog, "u_vialState[0]"),
      vialWave: gl.getUniformLocation(prog, "u_vialWave[0]"),
      crack: gl.getUniformLocation(prog, "u_crack[0]"),
      impact: gl.getUniformLocation(prog, "u_impact[0]"),
      leak: gl.getUniformLocation(prog, "u_leak[0]"),
      chips: gl.getUniformLocation(prog, "u_chips"),
    }
  }

  try {
    setupGL()
  } catch (err) {
    console.warn("Blood Hex 3D vials unavailable, using CSS fallback:", err)
    return
  }

  // Build per-vial physics state from numbers.js
  const vials = []
  for (let p = 0; p < ORDER.length; p++) {
    const data = pairs[ORDER[p]]
    const frac = Math.max(0.02, Math.min(1, data.blood / data.rust))
    for (let side = 0; side < 2; side++) {
      const isBlood = side === 1
      const target = isBlood ? frac : 1.0
      vials.push({
        idx: p * 2 + side,
        pair: p,
        isBlood,
        target,
        fill: isReduced() ? target : 1.0,
        drainDelay: 0.08 + p * 0.11,
        drainDur: 1.02,
        drainT: isBlood && !isReduced() ? 0 : 99,
        drainKicked: false,
        // 2D coupled slosh tilt (rad-ish slope)
        tx: 0, tz: 0, vtx: 0, vtz: 0,
        // Second-harmonic & radial ripple modes
        ra: 0, rb: 0, vra: 0, vrb: 0,
        phase: p * 1.7 + side * 2.3,
        stir: 0,
        // Subtle rigid rock around bottom rim (rad)
        bt: 0, vbt: 0,
        // CSS-pixel layout rect (relative to stage)
        cx: 0, baseY: 0, topY: 0, rCss: 24,
        lastSign: p % 2 === 0 ? 1 : -1,
        taps: 0, lastTap: 0, stage: 0, from: 0,
        strike: -99, chips: -99, breach: -99, loss: 0,
      })
    }
  }

  const posBuf = new Float32Array(COUNT * 4)
  const stateBuf = new Float32Array(COUNT * 4)
  const waveBuf = new Float32Array(COUNT * 4)
  const crackBuf = new Float32Array(COUNT * 4)
  const impactBuf = new Float32Array(COUNT * 4)
  const leakBuf = new Float32Array(COUNT * 4)
  const rowBuf = new Float32Array(8)
  let rowCount = 1
  let dpr = 1
  let width = 1
  let height = 1
  let rafId = 0
  let lastNow = 0
  let simTime = 0
  let visible = true
  let contextLost = false
  let dirty = true

  function measure() {
    const sr = stage.getBoundingClientRect()
    if (sr.width < 10 || sr.height < 10) return false
    dpr = Math.min(window.devicePixelRatio || 1, 2)
    width = Math.max(1, Math.round(sr.width * dpr))
    height = Math.max(1, Math.round(sr.height * dpr))
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    }

    const rowMap = []
    for (let i = 0; i < COUNT; i++) {
      const r = slots[i].getBoundingClientRect()
      const cxCss = r.left - sr.left + r.width * 0.5
      const rCss = Math.min(r.width * 0.5, r.height / (VIAL_H + 0.24))
      const baseCssFromTop = r.bottom - sr.top - rCss * 0.13
      const baseGl = (sr.height - baseCssFromTop) * dpr
      const cxGl = cxCss * dpr
      const rGl = rCss * dpr

      const v = vials[i]
      v.cx = cxCss
      v.baseY = baseCssFromTop
      v.topY = baseCssFromTop - VIAL_H * rCss
      v.rCss = rCss

      posBuf[i * 4 + 0] = cxGl
      posBuf[i * 4 + 1] = baseGl
      posBuf[i * 4 + 2] = rGl
      posBuf[i * 4 + 3] = v.isBlood ? 1.0 : 0.0

      // Group into rows (1 on desktop, 2 on mobile)
      let grp = rowMap.find((g) => Math.abs(g.baseGl - baseGl) < rGl * 2.0)
      if (!grp) {
        grp = { baseGl, minX: cxGl - rGl, maxX: cxGl + rGl, rGl }
        rowMap.push(grp)
      } else {
        grp.minX = Math.min(grp.minX, cxGl - rGl)
        grp.maxX = Math.max(grp.maxX, cxGl + rGl)
      }
    }

    rowCount = Math.min(2, rowMap.length)
    rowBuf.fill(0)
    for (let i = 0; i < rowCount; i++) {
      const g = rowMap[i]
      rowBuf[i * 4 + 0] = 0.5 * (g.minX + g.maxX)
      rowBuf[i * 4 + 1] = g.baseGl
      rowBuf[i * 4 + 2] = 0.5 * (g.maxX - g.minX) + g.rGl * 0.9
      rowBuf[i * 4 + 3] = g.rGl
    }
    dirty = true
    return true
  }

  const settle = 3.1
  function smooth(t) {
    t = Math.max(0, Math.min(1, t))
    return t * t * (3 - 2 * t)
  }

  function stepPhysics(dt) {
    if (isReduced()) {
      for (const v of vials) {
        v.strike = v.chips = v.breach = -99
        v.fill = v.target - v.loss
        v.tx = v.tz = v.vtx = v.vtz = 0
        v.ra = v.rb = v.vra = v.vrb = 0
        v.bt = v.vbt = v.stir = 0
        v.drainT = 99
      }
      return false
    }

    const sub = 2
    const h = dt / sub
    let active = false

    for (const v of vials) {
      // One-shot staggered drain on load for the 4 right ("after") vials
      if (v.isBlood && v.drainT < v.drainDelay + v.drainDur) {
        v.drainT += dt
        const u = Math.max(0, Math.min(1, (v.drainT - v.drainDelay) / v.drainDur))
        const ease = 1 - Math.pow(1 - u, 3.2)
        v.fill = 1.0 + (v.target - 1.0) * ease
        if (u > 0.02 && u < 0.92) {
          v.stir = Math.max(v.stir, 0.42 * (1 - u * 0.5))
          v.vra += (v.lastSign * 0.35 * Math.sin(u * 14.0)) * dt
        }
        if (u > 0.55 && !v.drainKicked) {
          v.drainKicked = true
          // Gentle natural settling slosh as the drain slows to its true level
          v.vtx += v.lastSign * 1.15
          v.vtz += -v.lastSign * 0.45
          v.vra += v.lastSign * 0.52
          v.vrb += 0.36
          v.stir = Math.max(v.stir, 0.65)
        }
        if (u >= 1) v.fill = v.target
        active = true
      }

      if (v.stage) {
        const age = simTime - v.breach
        if (simTime - v.strike < 0.90 || age < settle) active = true
        if (v.stage >= 4) {
          // During the intro, take the loss from the still-descending column.
          const level = v.drainT < v.drainDelay + v.drainDur ? v.fill : v.target
          v.fill = level - v.loss * smooth(age / settle)
        }
      }

      // Slightly heavier/more viscous on full "before" vials; lively & glossy on low "after" vials
      const k = v.isBlood ? 58.0 : 44.0
      const damp = v.isBlood ? 2.65 : 4.2
      const maxTilt = v.isBlood ? Math.min(0.44, 0.20 + v.fill * 0.98) : 0.15
      const maxRip = v.isBlood ? 0.155 : 0.048

      for (let s = 0; s < sub; s++) {
        // Rigid bottom-rim rock (tiny 1-2 deg tactile tilt)
        const abt = -240.0 * v.bt - 13.5 * v.vbt
        v.vbt += abt * h
        v.bt += v.vbt * h
        if (Math.abs(v.bt) > 0.036) {
          v.bt = Math.sign(v.bt) * 0.036
          v.vbt *= 0.4
        }

        // Coupled 2D slosh spring (subtle cross-coupling turns a swipe into a 3D swirl)
        const atx = -k * v.tx - damp * v.vtx - 5.5 * v.tz - abt * 0.32
        const atz = -k * 1.06 * v.tz - damp * v.vtz + 5.5 * v.tx
        v.vtx += atx * h
        v.vtz += atz * h
        v.tx += v.vtx * h
        v.tz += v.vtz * h

        // Soft clamp so liquid stays cleanly inside the chamber
        const tLen = Math.hypot(v.tx, v.tz)
        if (tLen > maxTilt) {
          const sc = maxTilt / tLen
          v.tx *= sc
          v.tz *= sc
          v.vtx *= 0.78
          v.vtz *= 0.78
        }

        // Second-harmonic wave & radial ripple
        const drive = (Math.abs(v.vtx) + Math.abs(v.vtz)) * (v.isBlood ? 0.16 : 0.06)
        const ara = -108.0 * v.ra - 2.6 * v.vra + Math.sin(v.phase * 1.3) * drive * 12.0
        const arb = -148.0 * v.rb - 3.3 * v.vrb + Math.cos(v.phase * 0.9) * drive * 9.0
        v.vra += ara * h
        v.vrb += arb * h
        v.ra = Math.max(-maxRip, Math.min(maxRip, v.ra + v.vra * h))
        v.rb = Math.max(-maxRip * 0.8, Math.min(maxRip * 0.8, v.rb + v.vrb * h))
      }

      const speed = Math.hypot(v.vtx, v.vtz)
      const energy =
        v.tx * v.tx + v.tz * v.tz +
        (v.vtx * v.vtx + v.vtz * v.vtz) * 0.02 +
        (v.ra * v.ra + v.rb * v.rb) * 4.0 +
        (v.vra * v.vra + v.vrb * v.vrb) * 0.02 +
        v.bt * v.bt * 12.0 + v.vbt * v.vbt * 0.05 +
        v.stir * v.stir * 0.01

      if (energy > 1.8e-5) {
        v.phase += dt * (3.4 + Math.min(6.2, speed * 2.5 + v.stir * 3.0))
        v.stir *= Math.exp(-1.45 * dt)
        if (v.stir < 0.015) v.stir = 0
        active = true
      } else if (v.drainT >= v.drainDelay + v.drainDur) {
        v.tx = v.tz = v.vtx = v.vtz = 0
        v.ra = v.rb = v.vra = v.vrb = 0
        v.bt = v.vbt = v.stir = 0
      }
    }

    return active
  }

  function draw() {
    if (contextLost || !prog) return
    let chips = false
    for (let i = 0; i < COUNT; i++) {
      const v = vials[i]
      stateBuf[i * 4 + 0] = v.fill
      stateBuf[i * 4 + 1] = v.tx
      stateBuf[i * 4 + 2] = v.tz
      stateBuf[i * 4 + 3] = v.bt
      waveBuf[i * 4 + 0] = v.ra
      waveBuf[i * 4 + 1] = v.rb
      waveBuf[i * 4 + 2] = v.phase
      waveBuf[i * 4 + 3] = v.stir
      if (!v.stage) continue
      const j = i * 4
      const age = simTime - v.strike
      const breach = simTime - v.breach
      const snap = 1 - Math.max(0, 1 - age / 0.098) ** 3
      crackBuf[j] = v.from + (v.stage - v.from) * snap
      crackBuf[j + 1] = age
      crackBuf[j + 2] = simTime - v.chips
      crackBuf[j + 3] = breach
      if (age < 0.14) stateBuf[j + 3] += 0.005 * Math.sin(148 * age) * (1 - age / 0.14)
      if (v.stage >= 3) chips = true
      if (v.stage >= 4) {
        leakBuf[j + 2] = smooth((breach - 0.10) / 1.48)
        leakBuf[j + 3] = smooth((breach - 1.32) / (settle - 1.32)) * (1 + 0.11 * Math.max(0, crackBuf[j] - 4))
      }
    }
    gl.viewport(0, 0, width, height)
    gl.useProgram(prog)
    gl.bindVertexArray(vao)
    gl.uniform2f(loc.res, width, height)
    gl.uniform1f(loc.dpr, dpr)
    gl.uniform1f(loc.time, simTime)
    gl.uniform1i(loc.rows, rowCount)
    gl.uniform4fv(loc.rowInfo, rowBuf)
    gl.uniform4fv(loc.vialPos, posBuf)
    gl.uniform4fv(loc.vialState, stateBuf)
    gl.uniform4fv(loc.vialWave, waveBuf)
    gl.uniform4fv(loc.crack, crackBuf)
    gl.uniform4fv(loc.impact, impactBuf)
    gl.uniform4fv(loc.leak, leakBuf)
    gl.uniform1i(loc.chips, chips ? 1 : 0)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    dirty = false
  }

  function tick(now) {
    rafId = 0
    if (!visible || document.hidden || contextLost) return
    const dt = lastNow ? Math.min(0.033, Math.max(0.001, (now - lastNow) / 1000)) : 1 / 60
    lastNow = now
    simTime += dt
    const stillActive = stepPhysics(dt)
    draw()
    if (stillActive) {
      rafId = requestAnimationFrame(tick)
    } else {
      lastNow = 0
    }
  }

  function wake() {
    if (rafId || !visible || document.hidden || contextLost) return
    lastNow = 0
    rafId = requestAnimationFrame(tick)
  }

  function impulse(v, ix, iz, rip = 0.5, rock = 0, stir = 0.6) {
    if (isReduced()) return
    const scale = v.isBlood ? 1.0 : 0.42
    v.vtx += ix * scale
    v.vtz += iz * scale
    v.vra += (ix >= 0 ? 1 : -1) * rip * scale
    v.vrb += rip * 0.72 * scale
    v.vbt += rock
    v.stir = Math.min(1.2, v.stir + stir * (v.isBlood ? 1.0 : 0.2))
    wake()
  }

  function hitVial(x, y, pad = 1.25) {
    let best = null
    let bestD = Infinity
    for (const v of vials) {
      if (y < v.topY - v.rCss * 0.4 || y > v.baseY + v.rCss * 0.5) continue
      const dx = Math.abs(x - v.cx)
      if (dx <= v.rCss * pad && dx < bestD) {
        best = v
        bestD = dx
      }
    }
    return best
  }

  // Invert the rim pivot and pitch at the front cylinder, using the displayed
  // tilt at pointerdown (including the brief ring after a strike).
  function impact(v, x, y) {
    const a = stateBuf[v.idx * 4 + 3]
    const pivot = a > 0 ? -0.76 : 0.76
    const dx = (x - v.cx) / Math.max(1, v.rCss) - pivot
    const py = (v.baseY - y) / Math.max(1, v.rCss)
    let theta = 0, height = 0
    for (let i = 0; i < 4; i++) {
      const dy = (py + Math.sin(PITCH) * Math.cos(theta)) / Math.cos(PITCH)
      const local = pivot + dx * Math.cos(a) + dy * Math.sin(a)
      theta = Math.asin(Math.max(-1, Math.min(1, local)))
      height = dy * Math.cos(a) - dx * Math.sin(a)
    }
    return [Math.max(-0.82, Math.min(0.82, theta)), height > 5.5 ? 4.85 : Math.max(0.65, Math.min(4.95, height))]
  }

  function tap({ v, point, at, dir }) {
    if (!v.stage && at - v.lastTap > 3000) v.taps = 0
    v.lastTap = at
    if (++v.taps < 4) return
    const j = v.idx * 4
    v.from = v.stage
    v.stage = Math.min(5, v.stage + 1)
    v.strike = simTime
    if (v.stage === 1) {
      impactBuf.set(point, j)
      const side = point[0] > 0 ? -1 : 1
      leakBuf[j] = Math.max(-0.78, Math.min(0.78, point[0] * 0.68 + side * (0.22 + 0.03 * v.idx)))
      leakBuf[j + 1] = Math.max(0.43, Math.min(point[1] - 0.10, 0.34 + 4.71 * v.target * 0.44))
    }
    if (v.stage === 3) {
      v.chips = simTime
      const x = impactBuf[j], y = impactBuf[j + 1]
      if (Math.hypot(point[0] - x, point[1] - y) < 0.46) {
        point = [x + (x > 0 ? -0.41 : 0.41), y + (y > 2.8 ? -0.71 : 0.71)]
      }
      impactBuf.set(point, j + 2)
    }
    if (v.stage === 4) {
      v.breach = simTime
      const above = v.target - (leakBuf[j + 1] - 0.34) / 4.71
      v.loss = Math.max(0, Math.min(v.target - 0.035, above * 0.45, 0.30))
    }
    if (isReduced()) {
      stepPhysics(0)
      draw()
    } else {
      impulse(v, dir * 0.7, -0.18, 0.36, dir * 0.15)
      impulse(vials[v.idx ^ 1], dir * 0.3, 0.12, 0.13, dir * 0.08, 0.1)
    }
  }

  // Count only completed taps. Swipes still kick the fluid immediately.
  let press = null
  function checkDrag(e) {
    if (press && press.id === e.pointerId && Math.hypot(press.x - e.clientX, press.y - e.clientY) > 12) press = null
  }
  stage.addEventListener("pointerup", (e) => {
    checkDrag(e)
    if (!press || press.id !== e.pointerId) return
    tap(press)
    press = null
  }, { passive: true })
  function cancelPress(e) {
    if (press && press.id === e.pointerId) press = null
  }
  stage.addEventListener("pointercancel", cancelPress, { passive: true })

  let lastPx = null
  let lastPy = null
  let lastPt = 0

  stage.addEventListener("pointermove", (e) => {
    checkDrag(e)
    const sr = stage.getBoundingClientRect()
    const x = e.clientX - sr.left
    const y = e.clientY - sr.top
    const now = performance.now()
    const v = hitVial(x, y, 1.35)
    stage.style.cursor = v ? "pointer" : ""

    if (lastPx !== null && !isReduced()) {
      const dt = Math.max(8, now - lastPt)
      const vx = ((x - lastPx) / dt) * 16 // px per ~60Hz frame
      const vy = ((y - lastPy) / dt) * 16
      const dragging = (e.buttons & 1) !== 0
      if (v && (Math.abs(vx) > 0.35 || Math.abs(vy) > 0.35)) {
        const gain = dragging ? 0.22 : 0.11
        const ix = Math.max(-2.6, Math.min(2.6, vx * gain))
        const iz = Math.max(-1.6, Math.min(1.6, vy * gain * 0.55))
        const rock = dragging ? Math.max(-0.35, Math.min(0.35, -vx * 0.018)) : Math.max(-0.10, Math.min(0.10, -vx * 0.004))
        impulse(v, ix, iz, Math.min(0.9, Math.hypot(ix, iz) * 0.42), rock, Math.min(0.5, Math.hypot(ix, iz) * 0.18))
      }
    }
    lastPx = x
    lastPy = y
    lastPt = now
  }, { passive: true })

  stage.addEventListener("pointerleave", (e) => {
    cancelPress(e)
    lastPx = lastPy = null
    stage.style.cursor = ""
  }, { passive: true })

  stage.addEventListener("pointerdown", (e) => {
    if (e.pointerType === "mouse" && e.button !== 0) return
    const sr = stage.getBoundingClientRect()
    const x = e.clientX - sr.left
    const y = e.clientY - sr.top
    lastPx = x
    lastPy = y
    lastPt = performance.now()
    const v = hitVial(x, y, 1.55)
    if (!v) return cancelPress(e)
    const off = (x - v.cx) / Math.max(1, v.rCss)
    const dir = Math.abs(off) > 0.18 ? -Math.sign(off) : (v.lastSign *= -1)
    press = { id: e.pointerId, x: e.clientX, y: e.clientY, v, point: impact(v, x, y), at: lastPt, dir }
    impulse(v, dir * 2.75, (Math.random() - 0.5) * 1.45, 1.45, dir * 0.34, 1.0)
    // Tiny sympathetic whisper in its paired neighbor
    const mate = vials[v.idx ^ 1]
    if (mate) impulse(mate, dir * 0.42, 0.15, 0.18, 0, 0.18)
  }, { passive: true })

  // Gentle scroll ripple
  let lastScrollY = window.scrollY
  let lastScrollT = 0
  window.addEventListener("scroll", () => {
    if (!visible || isReduced()) return
    const now = performance.now()
    const dy = window.scrollY - lastScrollY
    lastScrollY = window.scrollY
    if (Math.abs(dy) < 2 || now - lastScrollT < 40) return
    lastScrollT = now
    const mag = Math.max(-0.55, Math.min(0.55, dy * 0.012))
    for (let i = 0; i < COUNT; i++) {
      const s = i % 2 === 0 ? 1 : -1
      impulse(vials[i], mag * 0.35 * s, mag * 0.65, Math.abs(mag) * 0.38, 0, Math.abs(mag) * 0.18)
    }
  }, { passive: true })

  // Context loss / restore -> graceful CSS fallback
  canvas.addEventListener("webglcontextlost", (e) => {
    e.preventDefault()
    contextLost = true
    if (rafId) { cancelAnimationFrame(rafId); rafId = 0 }
    rack.classList.remove("has-webgl")
  })

  canvas.addEventListener("webglcontextrestored", () => {
    try {
      setupGL()
      contextLost = false
      rack.classList.add("has-webgl")
      if (measure()) draw()
      wake()
    } catch {
      rack.classList.remove("has-webgl")
    }
  })

  // Resize, visibility, and offscreen pause
  const ro = new ResizeObserver(() => {
    if (contextLost || !rack.classList.contains("has-webgl")) return
    if (measure() && visible && !document.hidden) draw()
  })
  ro.observe(stage)

  const io = new IntersectionObserver((entries) => {
    visible = entries.some((en) => en.isIntersecting)
    if (visible) {
      if (dirty) draw()
      wake()
    } else if (rafId) {
      cancelAnimationFrame(rafId)
      rafId = 0
      lastNow = 0
    }
  }, { threshold: 0.01 })
  io.observe(rack)

  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && visible) {
      if (dirty) draw()
      wake()
    } else if (rafId) {
      cancelAnimationFrame(rafId)
      rafId = 0
      lastNow = 0
    }
  })

  reduced.addEventListener("change", () => {
    stepPhysics(0)
    draw()
  })

  // Activate synchronously, measure exact slot positions, and render frame 1 before revealing
  rack.classList.add("has-webgl")
  if (!measure()) {
    rack.classList.remove("has-webgl")
    return
  }
  draw()
  if (gl.getError() !== gl.NO_ERROR) {
    rack.classList.remove("has-webgl")
    return
  }
  if (!isReduced()) wake()
}
