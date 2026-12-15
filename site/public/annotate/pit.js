// A worker renders the score once. Transport controls only schedule new
// reads from that buffer; Blood maps between wall time and audio time.
import { sfx as w, slab } from './runtime.js'

export function pit(ctx, output, module) {
  let recording, playing, request
  const worker = new Worker(new URL('./orchestra.js', import.meta.url), { type: 'module' })
  worker.postMessage({ module })
  const times = slab(Float64Array, 4, w)
  worker.onmessage = ({ data: { pcm, rate } }) => {
    const n = pcm.length / 2
    recording = ctx.createBuffer(2, n, rate)
    recording.copyToChannel(pcm.subarray(0, n), 0)
    recording.copyToChannel(pcm.subarray(n), 1)
    if (request) start(performance.now())
  }
  worker.onerror = () => worker.terminate()

  function start(ready) {
    const at = ctx.currentTime
    if (!w.hex_sound_music(times.ptr, times.len, request.t, request.at, ready, at,
      request.duckAt ?? 0, request.seconds ?? 0)) {
      request = undefined
      return
    }
    if (!recording) return
    const [t, offset, attack, remaining] = times.data
    const source = ctx.createBufferSource()
    const gate = ctx.createGain(), pocket = ctx.createGain()
    source.buffer = recording
    source.connect(gate).connect(pocket).connect(output)
    gate.gain.setValueAtTime(0, at)
    gate.gain.linearRampToValueAtTime(1, attack)
    const part = playing = { source, gate, pocket, t, at }
    source.onended = () => {
      if (playing === part) playing = undefined
      pocket.disconnect()
    }
    source.start(at, offset)
    if (request.duckAt != null) duck(remaining, request.ensemble)
  }

  function duck(seconds, ensemble) {
    if (!playing) {
      if (request) Object.assign(request, { duckAt: ctx.currentTime, seconds, ensemble })
      return
    }
    const gain = playing.pocket.gain, t = ctx.currentTime
    if (!w.hex_sound_duck(times.ptr, times.len, playing.t, playing.at, t, seconds, ensemble)) return
    const [level, attack, hold, release] = times.data, value = gain.value
    gain.cancelScheduledValues(t)
    gain.setValueAtTime(value, t)
    gain.linearRampToValueAtTime(level, attack)
    gain.setValueAtTime(level, hold)
    gain.linearRampToValueAtTime(1, release)
  }
  function pause() {
    request = undefined
    if (!playing) return
    const { gate, source } = playing
    const t = ctx.currentTime, value = gate.gain.value
    w.hex_sound_fade(times.ptr, times.len, t, 1)
    const [end, stop] = times.data
    gate.gain.cancelScheduledValues(t)
    gate.gain.setValueAtTime(value, t)
    gate.gain.linearRampToValueAtTime(0, end)
    source.stop(stop)
    playing = undefined
  }
  return {
    play(t) {
      pause()
      request = { t, at: performance.now() }
      start(request.at)
    },
    pause, duck,
  }
}
