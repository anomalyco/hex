// The shared browser ABI for the Annotate controls. Pass observations to
// Blood, then apply its view and ordered list of crop handles to the DOM.
import { studio as w, slab, partId } from './blood.js'
import { slots, disable } from './presence.js'
import { expand } from './motion.js'
import { captionFor } from './handoff.js'

const $ = id => document.getElementById(id)
const scene = $('studio')
const phrase = $('phrase')
const visible = 'stop discard shortcut finish recorder preview dispatch send choose skip-rule accept wave transport receipt always rule exit more history reply'.split(' ').map($)
const animated = 'shortcut finish recorder preview send choose skip-rule accept wave transport more history'.split(' ').map($)
animated.push(...scene.querySelectorAll('.top .mark,.links a'))
let mounted = false
const disabled = ['dial','preview','undo','redo'].map($)
const pulse = [null,$('shortcut'),$('finish'),$('send'),$('accept')]
const phases = ['ready','recording','review','sending','offer','playing']
const output = slab(Uint32Array,5)
export const state = slab(Uint32Array,6)
state.data.fill(0)

const platforms = ['', 'mac','windows-x64','windows-arm64','linux','mobile']
const targets = $('dl').closest('.download-row').dataset
const downloads = ['', $('dl').href,targets.x64,targets.arm,targets.linux,'#download']
const ua = navigator.userAgent, data = navigator.userAgentData
function platform(i) {
  document.documentElement.dataset.platform = platforms[i]
  $('dl').href = downloads[i]
  if (i>=2 && i<=4) $('shortcut').setAttribute('aria-keyshortcuts','F9')
}
const os = w.hex_platform(platforms.indexOf(new URLSearchParams(location.search).get('platform')),
  !!(/iPhone|iPod|iPad|Android/.test(ua) || data?.mobile),
  /Macintosh/.test(ua) && navigator.maxTouchPoints>1,
  /Windows/.test(ua) || data?.platform==='Windows', /\bARM64\b|\baarch64\b/i.test(ua),
  /Mac OS X|Macintosh/.test(ua) || data?.platform==='macOS', /Linux|X11|CrOS/.test(ua) || data?.platform==='Linux')
platform(os)
if ((os===2 || os===3) && data?.getHighEntropyValues) {
  data.getHighEntropyValues(['architecture']).then(h=>{
    if (h.architecture) platform(w.hex_platform(0,0,0,1,h.architecture==='arm',0,0))
  }).catch(()=>{})
}
const hotkey = $('shortcut').getAttribute('aria-keyshortcuts')
export const keys = hotkey==='F9' ? 1 : 3

const hints = [
  [],
  ['Circle “webiste” or press Play.', 'Circle “webiste”.'],
  ['Your turn. Click to edit or drag to draw.', 'Tap or draw.'],
  ['Drag across the choir or play 1–6.', 'Play the choir.'],
]

export function controls(phase,ctx,bits,captures,receipt,session,page,speaker) {
  w.hex_controls(state.ptr,state.len,output.ptr,output.len,phases.indexOf(phase),ctx,bits)
  const [show,off,flags,next,caption] = output.data
  const manual = !!(flags&16)
  const commit = mounted ? slots(animated) : null
  const pause = $('transport')
  const width = pause.hidden ? 0 : pause.offsetWidth
  mounted = true
  $('confirmed').querySelector('span').textContent = ''
  for (const node of [phrase,$('confirmed')]) {
    for (const a of node.getAnimations()) if (a.id!=='line') a.cancel()
  }
  for (let i=0;i<disabled.length;i++) disable(disabled[i],!!(off & 1<<i))
  scene.dataset.phase = phase
  scene.toggleAttribute('data-playground',!!(flags&1))
  scene.toggleAttribute('data-lesson',!!(flags&2))
  scene.toggleAttribute('data-auto',!!(flags&4))
  if (off&1) page.hangup()
  for (let i=0;i<visible.length;i++) visible[i].hidden = !(show & 1<<i)
  $('exit').textContent = flags&32 ? 'Restore page' : 'Make it 1997'
  commit?.()
  $('preview').inert = !!(flags&8) || $('preview').hidden
  if (width && !pause.hidden) expand(pause,width)
  if (session) $('rule').textContent = `Auto-send to ${session}…`
  if (caption===5) phrase.textContent = captionFor(captures.map(c=>c.note))
  else if (caption===4) {
    const count = captures.length
    const edits = count===1 ? 'this edit' : count===2 ? 'both edits' : `all ${count} edits`
    phrase.textContent = `Press Send to OpenCode to apply ${edits}.`
  } else if (caption) {
    if (manual) $('shortcut').removeAttribute('aria-keyshortcuts')
    else $('shortcut').setAttribute('aria-keyshortcuts',hotkey)
    if (receipt) $('receipt').querySelector('span').textContent = receipt.label
    $('mascot').setAttribute('aria-label',manual ? 'Change the little guy' : 'Play demo')
    for (const part of ['title','copy']) {
      scene.querySelector(`[data-edit="${part}"]`).setAttribute('aria-description',manual ?
        part==='title' ? 'Change the lettering' : 'Change the description' : 'Play demo')
    }
    scene.querySelector('.draw-here').hidden = !manual
    phrase.textContent = hints[caption][+(innerWidth<=610)]
    $('shortcut').querySelector('span').textContent = manual ? 'Replay' : 'Play demo'
    $('shortcut').querySelector('use').setAttribute('href',manual ? '#i-restart' : '#i-play')
    speaker.rest()
  }
  return pulse[next]
}

const sheet = slab(Uint32Array,32)
let ids = slab(Uint32Array,64)
export function crops(captures,turns) {
  const n = captures.length, m = turns.length
  if (n+m>ids.len) {
    ids.free()
    ids = slab(Uint32Array,(n+m)*2)
  }
  const input = ids.data
  let k = 0
  for (const c of captures) input[k++] = partId(c.note.target)
  for (const t of turns) input[k++] = partId(t.note.target)
  if (w.hex_contact_sheet(sheet.ptr,sheet.len,ids.ptr,n,ids.ptr+4*n,m)) throw Error('Unknown print target')
  const data = sheet.data
  return {
    keep:Array.from(data.subarray(2,2+data[0]),i=>captures[i]),
    fresh:Array.from(data.subarray(12,12+data[1]),i=>turns[i]),
    delay:data.slice(22,22+data[1]),
  }
}

const travel = slab(Float64Array,16)
export function delivery(durations) {
  travel.data.set(durations,6)
  w.hex_delivery(travel.ptr,4,travel.ptr+48,durations.length)
  const [send,arrow,peek,prompt] = travel.data
  return { send,arrow,peek,prompt }
}

const info = slab(Float64Array,4)
export function direct(sheet,kind,cue,ctx,time) {
  const command = w.hex_direct(state.ptr,state.len,info.ptr,info.len,sheet.ptr,sheet.len,kind,cue.index,ctx,time)
  return { command, phase:phases[info.data[0]], budget:info.data[0] }
}
export function pose(sheet,t,open,page,ink,next,approach) {
  const op = w.hex_frame(state.ptr,state.len,info.ptr,info.len,sheet.ptr,sheet.len,open<<2,t)
  const [progress,ms,lead,alpha] = info.data
  if (op===1) page.play(t)
  if (lead>0) approach(lead-1)
  ink.paint()
  const hand = ink.cursor.sample(t,op===2 || op===3 ? next : null,ms,lead<0)
  if (op===2 && hand) page.look(0,hand)
  if (op===4 || op===5) {
    const b = $('pair').getBoundingClientRect()
    page.look(0,null,null,-ms,op===5 && { x:b.left+b.width/2, y:b.top+b.height/2+scrollY })
  }
  $('progress').style.opacity = alpha
  $('progress').style.transform = `scaleX(${progress})`
}
