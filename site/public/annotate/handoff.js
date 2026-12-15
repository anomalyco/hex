// The contact sheet for a manual capture. Only the hands-on route
// asks the visitor to finish the first send.
import { noteId, slab, studio } from './blood.js'
import { animate, arrive, reduced } from './motion.js'
import { caption, levelAt } from './edits.js'
import { sound } from './audio.js'
import { lines } from './voice.js'

const short = [
  'Fix typo. Add button.',
  'New title. 3D mascot.', 'Instructions and voice.',
]
const parts = {
  title:'Headline', copy:'Description', link:'Download', face:'Mascot',
  ground:'Background', earth:'Earth', guest:'Friends', all:'Website',
}

export function captionFor(notes) {
  const first = notes[0]
  const slot = studio.hex_layout_caption(innerWidth,notes.length,noteId(first.id),noteId(notes[1]?.id),first.text?.length)
  if (slot===6) return caption(notes)
  if (slot===5) return `${parts[first.target]} edit`
  if (slot===4) return first.text
  if (slot===3) return `${notes.length} edits`
  return short[slot]
}

const frames = slab(Float64Array,72)
export function confirmSend(prompt, receipt) {
  const flag = document.getElementById('confirmed')
  flag.querySelector('span').textContent = receipt.label
  if (reduced.matches) {
    arrive(prompt)
    return
  }
  studio.hex_layout_confirm(frames.ptr,frames.len)
  const a = frames.data
  const [ms,from,enter,leave,to,length,duration,delay] = a
  const shown = animate(flag,[
    { opacity:0, transform:`translateY(${from}px)` },
    { opacity:1, transform:'translateY(0)', offset:enter },
    { opacity:1, offset:leave },
    { opacity:0, transform:`translateY(${to}px)` },
  ],ms)
  if (shown) shown.onfinish = () => { flag.querySelector('span').textContent = '' }
  animate(prompt,Array.from({ length },(_,i) => ({
    transform:`translateY(${a[8+2*i]}px)`, opacity:a[9+2*i],
  })),duration,delay)
}

export function promptSend(page, speaker) {
  const note = lines.send, start = performance.now()
  let raf
  sound.speak(note)
  const stopCue = () => {
    cancelAnimationFrame(raf)
    sound.silence()
    speaker.rest()
  }
  function play(now) {
    if (studio.hex_layout_cue(frames.ptr,frames.len,start,now,note.duration)) return stopCue()
    const [elapsed,sample] = frames.data
    page.look(levelAt(note,sample),null,note,elapsed)
    raf = requestAnimationFrame(play)
  }
  play(start)
  return stopCue
}
