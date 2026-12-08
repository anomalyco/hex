// Hex chaos foley: every cue is synthesized here (sine/triangle partials plus a few millisecond-long
// filtered transients). No samples, no sustained noise. Voice lines are recorded clips (chaos-audio/).
(() => {
  'use strict';
  let ctx = null, master, sfx, chimes, glass, voiceBus, analyser, noiseBuf, levelBuf;
  const MASTER = 1; // voice clips are mastered to -16 LUFS like the film, so the 1:07.7 handoff lands at the same loudness
  let muted = localStorage.getItem('hex-chaos-sound') === 'off';
  let current = null; // the playing voice source
  const buffers = new Map();

  function ac() {
    if (!ctx) {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) return null;
      ctx = new AC();
      const comp = ctx.createDynamicsCompressor();
      comp.threshold.value = -4; comp.knee.value = 4; comp.ratio.value = 12; comp.attack.value = 0.002; comp.release.value = 0.12; // safety limiter only: -16 LUFS speech peaks sit under it
      master = ctx.createGain(); master.gain.value = muted ? 0 : MASTER;
      master.connect(comp); comp.connect(ctx.destination);
      sfx = ctx.createGain(); sfx.gain.value = 0.62; sfx.connect(master);
      chimes = ctx.createGain(); chimes.gain.value = 1; chimes.connect(sfx);
      // glass bus: the jail's thuds, cracks and shatter share one limiter so a full shard cascade never peaks above about -12 dBFS
      const gl = ctx.createDynamicsCompressor(); gl.threshold.value = -16; gl.knee.value = 2; gl.ratio.value = 20; gl.attack.value = 0.001; gl.release.value = 0.09;
      glass = ctx.createGain(); glass.gain.value = 1; glass.connect(gl); gl.connect(sfx);
      analyser = ctx.createAnalyser(); analyser.fftSize = 512; levelBuf = new Float32Array(analyser.fftSize);
      voiceBus = ctx.createGain(); voiceBus.gain.value = 1; voiceBus.connect(analyser); analyser.connect(master);
      noiseBuf = ctx.createBuffer(1, ctx.sampleRate * 0.25, ctx.sampleRate);
      const d = noiseBuf.getChannelData(0); for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
    }
    if (ctx.state === 'suspended') ctx.resume().catch(() => {});
    return ctx;
  }
  const unlock = () => ac();
  addEventListener('pointerdown', unlock, { capture: true, passive: true });
  addEventListener('keydown', unlock, { capture: true });

  // ---- primitives ----
  // Every envelope opens over at least 4 ms and decays exponentially to -80 dB before the source stops: no DC steps, no clicks.
  function tone({ f = 440, f2, type = 'sine', t = 0, a = 0.005, d = 0.2, g = 0.1, bus, detune = 0 }) {
    const c = ac(); if (!c || muted) return;
    a = Math.max(0.004, a);
    const t0 = c.currentTime + t, o = c.createOscillator(), e = c.createGain();
    o.type = type; o.frequency.setValueAtTime(f, t0); o.detune.value = detune;
    if (f2) o.frequency.exponentialRampToValueAtTime(f2, t0 + a + d * 0.8);
    e.gain.setValueAtTime(0.0001, t0); e.gain.exponentialRampToValueAtTime(g, t0 + a); e.gain.exponentialRampToValueAtTime(0.0001, t0 + a + d);
    o.connect(e); e.connect(bus || sfx); o.start(t0); o.stop(t0 + a + d + 0.05);
  }
  function tick({ f = 3000, q = 4, t = 0, d = 0.012, g = 0.1, type = 'bandpass', bus }) { // a short band-limited transient (a click, never a hiss)
    const c = ac(); if (!c || muted) return;
    const t0 = c.currentTime + t, s = c.createBufferSource(), fl = c.createBiquadFilter(), e = c.createGain(), at = 0.004;
    d = Math.max(0.008, d);
    s.buffer = noiseBuf; fl.type = type; fl.frequency.value = f; fl.Q.value = q;
    e.gain.setValueAtTime(0, t0); e.gain.linearRampToValueAtTime(g, t0 + at); e.gain.exponentialRampToValueAtTime(0.0001, t0 + at + d);
    s.connect(fl); fl.connect(e); e.connect(bus || sfx); s.start(t0, Math.random() * 0.15); s.stop(t0 + at + d + 0.03);
  }
  const ping = (f, t, g, d, bus = glass) => { tone({ f, t, g, d, bus }); tone({ f: f * 2.41, t: t + 0.002, g: g * 0.28, d: d * 0.5, bus }); }; // inharmonic glass partials
  const bell = (f, t, g, d = 0.9, bus) => { tone({ f, t, g, d, bus }); tone({ f: f * 2.76, t, g: g * 0.22, d: d * 0.45, bus }); tone({ f: f * 5.4, t, g: g * 0.06, d: d * 0.2, bus }); };

  // ---- cues ----
  const cues = {
    key(i = 0) { // scissor switch: tight top click + soft bottom-out thock
      tick({ f: 4200, q: 3, g: 0.09, d: 0.005, t: i * 0.07 });
      tone({ f: 1900, f2: 900, d: 0.012, g: 0.03, t: i * 0.07 });
      tone({ f: 190, f2: 120, d: 0.03, g: 0.05, t: i * 0.07 + 0.004 });
    },
    nib() { tone({ f: 320, f2: 240, d: 0.05, g: 0.03 }); tone({ f: 1250, d: 0.025, g: 0.008 }); }, // felt tip touching down: a soft tap, no scratchy noise drag
    quartz() { tone({ f: 3520, d: 0.03, g: 0.035 }); tone({ f: 5280, d: 0.015, g: 0.015 }); },
    chime() { bell(1318.5, 0, 0.06, 0.9, chimes); bell(1975.5, 0.075, 0.045, 1.0, chimes); },
    sent() { bell(1568, 0, 0.05, 0.7, chimes); bell(2349, 0.06, 0.035, 0.8, chimes); },
    sparkle() { [2093, 2637, 3136, 3951, 4699].forEach((f, i) => tone({ f, t: i * 0.035, d: 0.22, g: 0.028 })); },
    glint() { tone({ f: 2637, t: 0, d: 0.3, g: 0.03 }); tone({ f: 3951, t: 0.05, d: 0.35, g: 0.025 }); },
    pop() { tone({ f: 620, f2: 920, d: 0.05, g: 0.035 }); },
    whisper() { tone({ f: 900, f2: 1350, d: 0.06, g: 0.016 }); tone({ f: 2700, t: 0.012, d: 0.05, g: 0.006 }); }, // a polite ghost pill appearing
    pulse() { tone({ f: 1760, d: 0.18, g: 0.012 }); tone({ f: 2637, t: 0.05, d: 0.2, g: 0.008 }); },
    swell() { tone({ f: 150, f2: 230, a: 0.06, d: 0.42, g: 0.07, type: 'triangle' }); tone({ f: 2637, t: 0.26, d: 0.3, g: 0.03 }); tone({ f: 3951, t: 0.31, d: 0.35, g: 0.025 }); },
    thud(i = 0.5) { // knuckle on thick glass: damped low-mid body (180-340 Hz), soft knock, one faint 1.8 kHz ping
      i = Math.max(0.15, Math.min(1, i));
      tone({ f: 340, f2: 180, a: 0.005, d: 0.12, g: 0.32 * i, bus: glass });
      tone({ f: 240, f2: 185, a: 0.006, d: 0.16, g: 0.14 * i, type: 'triangle', bus: glass });
      tick({ f: 900, q: 0.9, g: 0.08 * i, d: 0.012, type: 'lowpass', bus: glass });
      ping(1800 + Math.random() * 60, 0.004, 0.024 * i, 0.22);
    },
    crack(n = 3) { // short, crisp, bandpassed 3.2-5.5 kHz transients
      const g = 0.13 + Math.min(0.1, n * 0.012);
      for (let k = 0; k < 3; k++) tick({ f: 3200 + Math.random() * 2300, q: 5, g, d: 0.01, t: k * (0.009 + Math.random() * 0.009), bus: glass });
      ping(4200 + Math.random() * 900, 0.004, g * 0.18, 0.09);
    },
    shatter() { // a soft body thump, then a cascading crystalline burst of eleven staggered glass pings, limited to about -12 dBFS
      tone({ f: 260, f2: 120, a: 0.005, d: 0.2, g: 0.13, bus: glass });
      tick({ f: 4200, q: 1.1, g: 0.06, d: 0.04, bus: glass });
      const shards = [2637, 3136, 3520, 4186, 4699, 5274, 5920, 6272];
      shards.sort(() => Math.random() - 0.5).forEach((f, k) => ping(f * (0.985 + Math.random() * 0.03), 0.015 + k * 0.042 + Math.random() * 0.025, 0.03 * Math.pow(0.9, k), 0.28 + Math.random() * 0.3));
      [2093, 3136, 4186].forEach((f, k) => bell(f, 0.42 + k * 0.07, 0.016, 0.9, glass)); // the resolve
    },
    boing() { // a spring's whisper: barely there, deadpan
      const c = ac(); if (!c || muted) return;
      const t0 = c.currentTime, o = c.createOscillator(), lfo = c.createOscillator(), lg = c.createGain(), e = c.createGain();
      o.frequency.setValueAtTime(260, t0); o.frequency.exponentialRampToValueAtTime(390, t0 + 0.06); o.frequency.exponentialRampToValueAtTime(300, t0 + 0.24);
      lfo.frequency.value = 22; lg.gain.value = 14; lfo.connect(lg); lg.connect(o.frequency);
      e.gain.setValueAtTime(0.0001, t0); e.gain.exponentialRampToValueAtTime(0.03, t0 + 0.012); e.gain.exponentialRampToValueAtTime(0.0001, t0 + 0.26);
      o.connect(e); e.connect(sfx); o.start(t0); lfo.start(t0); o.stop(t0 + 0.3); lfo.stop(t0 + 0.3);
    },
    latch() { tick({ f: 900, q: 1, g: 0.08, d: 0.01, type: 'lowpass' }); tone({ f: 95, f2: 70, d: 0.05, g: 0.1 }); tick({ f: 2300, q: 5, g: 0.05, d: 0.004, t: 0.028 }); },
    fax() { tone({ f: 1100, d: 0.11, g: 0.012, a: 0.01 }); tone({ f: 2100, d: 0.11, g: 0.01, a: 0.01, t: 0.16 }); tone({ f: 1100, d: 0.11, g: 0.008, a: 0.01, t: 0.34 }); },
    unwind() { [1568, 1318.5, 1046.5, 784].forEach((f, k) => tone({ f, t: k * 0.07, d: 0.42, g: 0.035, type: 'triangle' })); },
    deny() { tone({ f: 330, d: 0.12, g: 0.05, type: 'triangle' }); tone({ f: 220, t: 0.12, d: 0.22, g: 0.05, type: 'triangle' }); tick({ f: 600, q: 1, g: 0.06, d: 0.015, t: 0.12, type: 'lowpass' }); },
    print() { tick({ f: 1800, q: 2, g: 0.025, d: 0.006 }); tone({ f: 240, d: 0.02, g: 0.015 }); },
    knock() { tone({ f: 180, f2: 120, d: 0.05, g: 0.06 }); tick({ f: 1600, q: 2, g: 0.04, d: 0.008 }); },
  };

  // ---- voice ----
  function load(id) {
    if (buffers.has(id)) return buffers.get(id);
    const p = fetch(`chaos-audio/${id}.m4a?v=3`).then((r) => { if (!r.ok) throw new Error(r.status); return r.arrayBuffer(); })
      .then((b) => new Promise((res, rej) => ac().decodeAudioData(b, res, rej)));
    buffers.set(id, p); p.catch(() => buffers.delete(id));
    return p;
  }
  function stopVoice() { // 12 ms fade, never a hard cut
    const s = current; current = null; if (!s) return;
    try { const t = ctx.currentTime; s._g.gain.setValueAtTime(s._g.gain.value, t); s._g.gain.linearRampToValueAtTime(0, t + 0.012); s.stop(t + 0.02); } catch { try { s.stop(); } catch {} }
  }
  // Resolves with the clip's duration in seconds once it starts (or the fallback when audio is unavailable).
  async function voice(id, fallback = 2.4) {
    stopVoice();
    const c = ac(); if (!c) return fallback;
    try {
      const buf = await Promise.race([load(id), new Promise((_, rej) => setTimeout(() => rej(new Error('slow')), 1200))]);
      if (c.state !== 'running') return buf.duration; // still locked: keep the caption timing, skip the sound
      const s = c.createBufferSource(), g = c.createGain(); s.buffer = buf; s._g = g; s.connect(g); g.connect(voiceBus); s.start(); current = s; s.onended = () => { if (current === s) current = null; };
      return buf.duration;
    } catch { return fallback; }
  }
  function level() { // 0..1 voice loudness for the HUD waveform
    if (!analyser || !current) return 0;
    analyser.getFloatTimeDomainData(levelBuf); let s = 0; for (let i = 0; i < levelBuf.length; i++) s += levelBuf[i] * levelBuf[i];
    return Math.min(1, Math.sqrt(s / levelBuf.length) * 5.5);
  }
  function setMuted(m) { muted = m; localStorage.setItem('hex-chaos-sound', m ? 'off' : 'on'); if (master) master.gain.setTargetAtTime(m ? 0 : MASTER, ctx.currentTime, 0.02); }
  function muteChimes(m) { ac(); if (chimes) chimes.gain.setTargetAtTime(m ? 0 : 1, ctx.currentTime, 0.02); }
  function preload(ids) { if (ac()) ids.forEach((id) => load(id).catch(() => {})); }

  window.HexSfx = { ...cues, voice, stopVoice, level, preload, setMuted, muteChimes, get muted() { return muted; } };
})();