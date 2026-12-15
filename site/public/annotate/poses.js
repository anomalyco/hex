import { noteId, pageBits, slab, studio } from './blood.js'
import { reduced } from './motion.js'

function blank() {
  return {
    x: 0, y: -4, r: 100, width: .862, taper: .112, stretch: 1, roll: 0,
    spacing: .292, turn: 0, pitch: 0, gx: 0, gy: 0, pupil: .77, eyes: 1,
    left: .12, right: .12, squint: .06,
    browL: .06, browR: .06, angleL: 0, angleR: 0, archL: .089, archR: .089, heavy: 1, brows: 1,
    open: 0, wide: .37, round: 0, smile: .18, smirk: 0, drop: 0,
    shades: 0, glint: 1, role: 0, rim: [1., .866, .672], key: 2.86,
    seed: .067, watch: 0, opacity: 1, fuse: 0, solid: 1, live: 0, flush: 0, dip: [1.4,0,0,0],
  }
}

// pose_frame.blood writes one header, seven 48-number rows and the glasses.
// Keep ordinary mutable objects: the stage, pen and guest acts can all pose
// the same face later in the frame, including through light.pilot.
const channels = 'typo name solid shades chrome friends sound space planet together near merge mine flush x y gx gy voice graft air ink kick stretch jump'.split(' ')
const clock = 't beat pulse hush after'.split(' ')
const planet = 'x y r spin pitch clouds live opacity'.split(' ')
const common = 'x y r stretch roll turn pitch gx gy pupil eyes left right squint browL browR angleL angleR archL archR brows open wide round smile smirk drop watch fuse live depth key song'.split(' ')
const host = 'solid flush slant press slip shades glint seat'.split(' ')
const singer = 'width role seed opacity heavy resist cord'.split(' ')
const glasses = 'x y r width turn pitch roll stretch slip gy glint altitude eclipse role shades'.split(' ')
const features = 'left right squint browL browR turn pitch roll stretch smile flush'.split(' ')
const contact = 'x y load radius dx dy'.split(' ')

function read(obj, data, at, keys) {
  for (let i=0; i<keys.length; i++) obj[keys[i]] = data[at+i]
}

function face(a, data, at, extra) {
  read(a,data,at,common)
  for (let i=0; i<3; i++) a.rim[i] = data[at+33+i]
  read(a,data,at+36,extra)
}

function text(data, at, run) {
  for (let i=0; i<run.length; i++) data[at+i] = run.charCodeAt(i)
}

export function rig() {
  const state = slab(Float64Array,65), frame = slab(Float64Array,399)
  studio.hex_pose_start(state.ptr,state.len)
  const hero = blank(), people = Array.from({ length:6 },blank), satellite = blank()
  const rims = people.map(a=>a.rim)
  const earth = {}, bite = {}, light = { earth, pilot:hero }
  const p = { hero, people, earth, bite, light }

  // Copy a take only when the speaker changes. Blood reads the three raw
  // strings and the stop times from the same buffer on every frame.
  let reel = slab(Float64Array,512), source, id = 0, length = 0
  function bind(note) {
    source = note
    id = noteId(note?.id)
    length = 0
    if (!note) return
    const { delivery = '', envelope = '', air = '', duration = 0, closures } = note
    const end = 4 + delivery.length + envelope.length + air.length
    length = end + (closures?.length ?? 0)
    if (length>reel.len) {
      reel.free()
      reel = slab(Float64Array,length)
    }
    const data = reel.data
    data[0] = delivery.length
    data[1] = envelope.length
    data[2] = air.length
    data[3] = duration
    text(data,4,delivery)
    text(data,4+delivery.length,envelope)
    text(data,4+delivery.length+envelope.length,air)
    if (closures) data.set(closures,end)
  }

  return function sample(dt, page, gazeX, gazeY, level, age, elapsed = 0, ms = null, line, pressing = false, studying = false) {
    if (line?.note!==source) bind(line?.note)
    studio.hex_pose_frame(state.ptr,state.len,frame.ptr,frame.len,reel.ptr,length,
      dt,pageBits(page),gazeX,gazeY,level,age,elapsed,ms??0,+(ms!=null),
      id,line?.ms??0,+pressing,+studying,+!!reduced.matches,hero.width)
    const data = frame.data
    read(p,data,0,channels)
    p.flight = !!data[25]
    read(light,data,26,clock)
    read(earth,data,31,planet)
    bite.press = data[39]
    bite.open = data[40]
    hero.pencil = data[41]
    hero.released = !!data[42]
    face(hero,data,48,host)
    for (let i=0; i<4; i++) hero.dip[i] = data[92+i]
    for (let i=0; i<6; i++) {
      people[i].rim = rims[i]
      face(people[i],data,96+48*i,singer)
    }
    if (hero.released) read(satellite,data,384,glasses)
    light.satellite = hero.released ? satellite : undefined
    light.wet = light.centre = p.mine
    light.space = p.space
    light.type = p.name
    light.air = p.air
    light.chrome = p.chrome
    light.kick = p.kick
    light.nibX = p.gx
    light.nibY = p.gy
    light.ink = p.ink
    // These overlays belong to one draw, even when the light object is reused.
    if (light.finger) light.finger = undefined
    if (light.surface) light.surface = undefined
    if (light.pointer) light.pointer = undefined
    if (light.orbit) light.orbit = undefined
    if (light.modem!=null) light.modem = undefined
    return p
  }
}

export function globeSpin() {
  const s = slab(Float64Array,13)
  s.data.fill(0)
  return (p, dt, tip) => {
    const e = p.earth
    if (studio.hex_pose_spin(s.ptr,s.len,dt,+!!reduced.matches,p.mine??0,
      e.x,e.y,e.r,e.spin,e.clouds,e.pitch,+!!tip,tip?.x??0,tip?.y??0,+!!tip?.held)) return
    const data = s.data
    e.spin = data[10]
    e.clouds = data[11]
    e.pitch = data[12]
  }
}

export function flinch() {
  const s = slab(Float64Array,34), touch = {}
  s.data.fill(0)
  return (a, dt, nib) => {
    const before = s.data
    for (let i=0; i<features.length; i++) before[23+i] = a[features[i]]
    studio.hex_pose_touch(s.ptr,s.len,dt,+!!reduced.matches,a.x,a.y,a.r,a.solid,
      +!!nib,nib?.x??0,nib?.y??0,nib?.force??0)
    const data = s.data
    read(touch,data,17,contact)
    read(a,data,23,features)
    a.touch = touch
  }
}
