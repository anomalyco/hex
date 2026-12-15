import { audio, noteId, sfx as w, slab } from './blood.js'
import { pit } from './pit.js'
import { lines, notes, voice } from './voice.js'
import { instruments, synthesize, vowel, stringNote, walls } from './synth.js'
export { instruments, synthesize }

let band, ctx, masterGain, softClip, desk, mix, drag, pen, watchdog, first
let muted = false
const cache = new Map(), keys = new Map(), names = Object.keys(instruments)
const batch = slab(Float64Array, 256, w), hand = slab(Float64Array, 12, w)
const work = slab(Float64Array, 50, w)
const WIRE = 21, SYLLABLE = 23, GRAIN = 24
if (typeof window !== 'undefined') {
  try { muted = localStorage.getItem('hex-annotate-sound') === 'off' } catch {}
}

function warm() {
  try {
    const worker = new Worker(new URL('./synth.js', import.meta.url), { type: 'module' })
    worker.onmessage = ({ data: { name, variant, pcm, pitch } }) => {
      const key = pitch ?? name + ':' + variant
      if (!cache.has(key)) cache.set(key, pcm)
    }
    worker.postMessage({ module: audio.module, rate: ctx.sampleRate })
  } catch { /* A blocked worker can render lazily. */ }
}

function stereo(pcm) {
  const frames = pcm.length / 2, b = ctx.createBuffer(2, frames, ctx.sampleRate)
  b.copyToChannel(pcm.subarray(0, frames), 0)
  b.copyToChannel(pcm.subarray(frames), 1)
  return b
}
function buffer(id, take, rate, hz) {
  const key = id === WIRE ? take : names[id] + ':' + take
  const pcm = cache.get(key)
  if (pcm && !(pcm instanceof Float32Array)) return pcm
  let b
  if (id === WIRE) {
    const data = pcm ?? stringNote(w, rate, hz)
    if (!data) return
    b = ctx.createBuffer(1, data.length, rate)
    b.copyToChannel(data, 0)
  } else b = stereo(pcm ?? synthesize(w, names[id], take, ctx.sampleRate))
  cache.set(key, b)
  return b
}

// Each note has independent faders for speech and the pencil.
// Only the effects pass through the pocket, sidechain and saturator.
function bus(output, cleanup) {
  const gain = ctx.createGain()
  gain.connect(output)
  return {
    gain, sources: new Set(),
    detach() { gain.disconnect(); cleanup?.() },
  }
}
function consoleMix() {
  const duckGain = ctx.createGain(), pocketEQ = ctx.createBiquadFilter()
  pocketEQ.type = 'peaking'
  pocketEQ.frequency.value = desk.hz
  pocketEQ.Q.value = desk.q
  pocketEQ.connect(duckGain).connect(softClip)
  return {
    voiceGen: bus(masterGain),
    sfxGen: bus(pocketEQ, () => { pocketEQ.disconnect(); duckGain.disconnect() }),
    duckGain, pocketEQ,
  }
}
function fadeOut(layer) {
  const t = ctx.currentTime, level = layer.gain.gain
  w.hex_sound_fade(work.ptr, work.len, t, 0)
  const [end, stop] = work.data
  level.setValueAtTime(level.value, t)
  level.linearRampToValueAtTime(0, end)
  for (const s of layer.sources) s.stop(stop)
  // The audio clock can stall in a background tab. Detach on the final
  // source's onended, rather than a wall-clock timeout.
  layer.retired = true
  if (!layer.sources.size) layer.detach()
}
function source(layer, b, cleanup) {
  const s = ctx.createBufferSource()
  s.buffer = b
  layer.sources.add(s)
  s.onended = () => {
    layer.sources.delete(s)
    cleanup?.()
    if (layer.retired && !layer.sources.size) layer.detach()
  }
  return s
}
function silence() {
  clearTimeout(watchdog)
  drag = pen = null
  if (!mix) return
  fadeOut(mix.voiceGen)
  fadeOut(mix.sfxGen)
  mix = null
}
function wake() {
  if (ctx.state !== 'running') void ctx.resume().catch(() => {})
}
function openConsole() {
  if (muted) return
  if (!ctx) {
    const AC = window.AudioContext || window.webkitAudioContext
    try { ctx = new AC({ latencyHint: 'interactive' }) } catch { return }
    ctx.onstatechange = () => { if (!muted && ctx.state === 'interrupted') wake() }
    try { if (navigator.audioSession) navigator.audioSession.type = 'playback' } catch {}
    first = w.hex_sound_init(batch.ptr, batch.len, ctx.sampleRate)
    const curve = slab(Float32Array, 4097, w)
    w.hex_sound_console(work.ptr, work.len, curve.ptr, curve.len, ctx.sampleRate)
    const [level, oversample, hz, q, loopStart, loopEnd, low, lowQ, follow, take, takeStop, lift, liftStop] = work.data
    desk = { hz, q, loopStart, loopEnd, low, lowQ, follow, take, takeStop, lift, liftStop }
    masterGain = ctx.createGain()
    masterGain.gain.value = level
    masterGain.connect(ctx.destination)
    softClip = ctx.createWaveShaper()
    softClip.oversample = oversample + 'x'
    softClip.curve = curve.data.slice()
    curve.free()
    softClip.connect(masterGain)
    // Safari needs a real source in the activation gesture.
    const prime = ctx.createBufferSource()
    prime.buffer = ctx.createBuffer(1, 1, ctx.sampleRate)
    prime.connect(masterGain)
    prime.start()
    warm()
    try { band = pit(ctx, masterGain, audio.module) } catch { /* No worker. */ }
  }
  mix ??= consoleMix()
}
function unlock() {
  openConsole()
  if (mix) wake()
}

function place(node, output, pan) {
  const p = ctx.createStereoPanner?.()
  if (p) {
    p.pan.value = pan
    node.connect(p).connect(output)
  } else node.connect(output)
  return p
}

// Read one row before rendering: a cold sample can grow the WASM heap.
function playRow(id, take, delay, gain, speed, pan, to, span) {
  if (id === SYLLABLE) return syllable(take, speed, pan, delay, gain)
  if (id === GRAIN) return trace(take, pan, delay)
  const b = buffer(id, take, span, speed)
  if (!b) return
  const layer = mix.sfxGen, level = ctx.createGain()
  level.gain.value = gain
  if (id === WIRE) {
    const p = place(level, layer.gain, pan)
    const s = source(layer, b, () => (p ?? level).disconnect())
    s.connect(level)
    s.start(ctx.currentTime + delay)
    return
  }
  const t = ctx.currentTime + delay
  let p
  if ((pan || to) && ctx.createStereoPanner) {
    p = ctx.createStereoPanner()
    p.pan.setValueAtTime(pan, t)
    if (span) p.pan.linearRampToValueAtTime(to, t + span)
    level.connect(p).connect(layer.gain)
  } else level.connect(layer.gain)
  const s = source(layer, b, () => (p ?? level).disconnect())
  s.connect(level)
  s.playbackRate.value = speed
  s.start(t)
  return s
}
function play(cue, ...args) {
  if (!mix || muted) return
  const end = cue(batch.ptr, batch.len, ...args)
  let last
  for (let i = first; i < end; i += 8) last = playRow(...batch.data.subarray(i, i+8))
  return last
}

const panAt = x => w.hex_sound_pan(x, innerWidth)
function grain(take, pan) {
  const f = ctx.createBiquadFilter(), g = ctx.createGain()
  let p
  const s = source(mix.sfxGen, buffer(instruments.fibre[0], take), () => (p ?? g).disconnect())
  s.loop = true
  s.loopStart = desk.loopStart
  s.loopEnd = desk.loopEnd
  f.type = 'lowpass'
  const t = ctx.currentTime
  f.frequency.setValueAtTime(desk.low, t)
  f.Q.value = desk.lowQ
  g.gain.setValueAtTime(0, t)
  s.connect(f).connect(g)
  p = place(g, mix.sfxGen.gain, pan)
  s.start(t)
  return { s, f, g, p }
}
function trace(take, pan, duration) {
  const { s, f, g } = pen = grain(take, pan)
  w.hex_sound_trace(work.ptr, work.len, ctx.currentTime, duration)
  const a = work.data
  for (let i = 0; i < 6; i += 2) g.gain.linearRampToValueAtTime(a[i], a[i+1])
  g.gain.linearRampToValueAtTime(0, a[6])
  f.frequency.exponentialRampToValueAtTime(a[7], a[6])
  s.stop(a[6])
}
function takePencil() {
  if (!pen) return
  const t = ctx.currentTime, level = pen.g.gain
  level.cancelScheduledValues(t)
  level.setTargetAtTime(0, t, desk.take)
  pen.s.stop(t + desk.takeStop)
  pen.up?.stop()
  pen = undefined
}
function idlePencil() {
  drag?.g.gain.setTargetAtTime(0, ctx.currentTime, hand.data[9])
}
function rub({ v, pr, sAcc, vx, vy }, x) {
  if (!mix || muted) return
  w.hex_sound_rub(hand.ptr, hand.len, batch.ptr, batch.len, !drag, v, pr, sAcc, vx, vy, x, innerWidth)
  drag ??= grain(hand.data[11], hand.data[2])
  const { s, f, g, p } = drag, a = hand.data, t = ctx.currentTime
  s.playbackRate.setTargetAtTime(a[0], t, a[1])
  p?.pan.setTargetAtTime(a[2], t, a[3])
  f.frequency.setTargetAtTime(a[4], t, a[5])
  g.gain.setTargetAtTime(a[6], t, a[7])
  clearTimeout(watchdog)
  watchdog = setTimeout(idlePencil, a[8])
}
function lift(x) {
  clearTimeout(watchdog)
  if (drag) {
    drag.g.gain.setTargetAtTime(0, ctx.currentTime, desk.lift)
    drag.s.stop(ctx.currentTime + desk.liftStop)
    drag = null
  }
  play(w.hex_sound_lift, x, innerWidth)
}

// Decode once on the first gesture. A stale request must not start
// speaking after the network or decoder catches up.
let data, decoded, reflection
function preload() {
  if (!data) data = fetch(voice+'?v=4').then(r => r.ok ? r.arrayBuffer() : null).catch(() => null)
  return data
}
if (typeof window !== 'undefined' && !muted) preload()
function master() {
  return decoded ??= preload().then(bytes => bytes && ctx.decodeAudioData(bytes)).catch(() => null)
}
function room(owner, direct, send) {
  if (!send || !ctx.createConvolver) return
  if (!reflection) {
    const pcm = walls(w, ctx.sampleRate)
    if (!pcm) return
    reflection = stereo(pcm)
  }
  const path = ctx.createConvolver(), gain = ctx.createGain()
  path.normalize = false
  path.buffer = reflection
  gain.gain.value = send
  direct.connect(path).connect(gain).connect(owner.voiceGen.gain)
}
function part(owner, buffer, t, offset, span, trim, speed, pan, send, attack, release, end) {
  const gate = ctx.createGain(), src = source(owner.voiceGen, buffer)
  gate.gain.setValueAtTime(0, t)
  gate.gain.linearRampToValueAtTime(trim, attack)
  gate.gain.setValueAtTime(trim, release)
  gate.gain.linearRampToValueAtTime(0, end)
  src.playbackRate.value = speed
  src.connect(gate)
  room(owner, gate, send)
  if (pan) place(gate, owner.voiceGen.gain, pan)
  else gate.connect(owner.voiceGen.gain)
  src.start(t, offset, span)
}

function speak(note, offset = 0) {
  silence()
  const id = noteId(note.id)
  if (!w.hex_sound_line(work.ptr, work.len, id, note.duration, offset)) return
  const [remaining, alt, dry, duck, flat, pocket, release] = work.data
  unlock()
  if (!mix) return
  const owner = mix, start = ctx.currentTime
  band?.duck(remaining, !!alt)
  for (const [param, idle, active] of [[mix.duckGain.gain, dry, duck], [mix.pocketEQ.gain, flat, pocket]]) {
    param.setValueAtTime(active, start)
    param.setValueAtTime(active, start + remaining)
    param.linearRampToValueAtTime(idle, start + remaining + release)
  }
  master().then(buffer => {
    if (!buffer || mix !== owner || muted) return
    const other = notes[alt-1]
    const end = w.hex_sound_sing(work.ptr, work.len, id, note.offset, note.duration,
      other?.offset ?? 0, other?.duration ?? 0, start, offset, ctx.currentTime)
    for (let i = 0; i < end; i += 10) part(owner, buffer, ...work.data.subarray(i, i+10))
  })
}

function syllable(id, hz, pan, wait, hum) {
  wake()
  const owner = mix, rate = ctx.sampleRate
  w.hex_sound_vowel(work.ptr, work.len, ctx.currentTime, wait, rate, lines.no.offset, lines.no.duration)
  const [t, damp, at, n] = work.data
  const key = keys.get(id) ?? {}
  keys.set(id, key)
  const request = key.request = {}
  if (key.level) {
    key.level.cancelScheduledValues(t)
    key.level.setTargetAtTime(0, t, damp)
  }
  master().then(reel => {
    if (muted || owner !== mix || key.request !== request) return
    if (!reel) return play(w.hex_sound_bell, wait, hz, pan)
    if (!key.buffer) {
      const take = reel.getChannelData(0).subarray(at, at+n)
      const pcm = vowel(w, take, rate, hz)
      key.buffer = ctx.createBuffer(1, take.length, rate)
      key.buffer.copyToChannel(pcm ?? take, 0)
      key.pitched = !!pcm
    }
    const end = w.hex_sound_reply(work.ptr, work.len, t, ctx.currentTime, hz, key.pitched, key.buffer.duration, hum)
    if (!end) return
    const a = work.data, g = ctx.createGain()
    let p
    const src = source(owner.sfxGen, key.buffer, () => {
      (p ?? g).disconnect()
      if (key.level === g.gain) key.level = null
    })
    key.level = g.gain
    key.level.setValueAtTime(0, a[0])
    for (let i = 3; i < end; i += 2) key.level.linearRampToValueAtTime(a[i], a[i+1])
    src.playbackRate.value = a[2]
    src.connect(g)
    p = place(g, owner.sfxGen.gain, pan)
    src.start(a[0], a[1])
  })
}

export const sound = {
  unlock, speak, takePencil, rub, lift, silence, panAt,
  hit(name, delay = 0, gain = 1, speed = 1, pan = 0, endPan = pan, variant) {
    return play(w.hex_sound_hit, instruments[name][0], delay, gain, speed, pan, endPan, variant ?? -1)
  },
  answer(i, pan, wait = 0) { openConsole(); play(w.hex_sound_answer, i, pan, wait) },
  pluck(beat, string, pan, gain, delay = 0, sing = false) {
    play(w.hex_sound_pluck, beat, string, pan, gain, delay, sing)
  },
  mark(duration, x = innerWidth / 2, resumed = false) {
    const up = play(w.hex_sound_mark, duration, x, innerWidth, resumed)
    if (up) pen.up = up
  },
  playMusic(t) { if (!muted) band?.play(t) },
  pauseMusic() { band?.pause() },
  follow(x) { if (pen?.p) pen.p.pan.setTargetAtTime(panAt(x), ctx.currentTime, desk.follow) },
  get muted() { return muted },
  setMuted(value) {
    muted = value
    try { localStorage.setItem('hex-annotate-sound', value ? 'off' : 'on') } catch {}
    if (muted) { silence(); band?.pause() }
    else { unlock(); play(w.hex_sound_unmute) }
  },
  keys(up = false, count = 3) { play(w.hex_sound_keys, up, count) },
  pull(id) { unlock(); play(w.hex_sound_pull, ['burst', 'catch', 'strain'].indexOf(id)) },
  send() { play(w.hex_sound_send) },
  changed(id, index = 0) { play(w.hex_sound_changed, noteId(id), index) },
  undo() { play(w.hex_sound_undo) },
}
