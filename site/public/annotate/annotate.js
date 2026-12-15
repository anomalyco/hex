import { studio as w, slab, pageBits, partId } from './blood.js'
import { controls, crops, delivery, state, keys, direct, pose } from './main_io.js'
import { history, suggest, lesson, tap } from './edits.js'
import { lines } from './voice.js'
import { phrases, timeline } from './sequence.js'
import { conductor } from './conductor.js'
import { performer } from './performer.js'
import { captionFor, confirmSend, promptSend } from './handoff.js'
import { ink } from './ink.js'
import { changeLine, disable, dismissSurface, openSurface, reclaim, setLine, settlePrint, slots } from './presence.js'
import { sound } from './audio.js'
import { drawing } from './draw.js'
import { attach, contact, snapshot } from './capture.js'
import { picker } from './picker.js'
import { pageView } from './page.js'
import { guide } from './guide.js'
import { stopReplay } from './replay.js'

const $ = id => document.getElementById(id)
const studio = $('studio'), log = history(), prompt = $('phrase'), options = $('options')
const announce = text => { $('announcement').textContent = text }
const focus = id => $(id).focus({ preventScroll:true })
const hub = picker($('sheet'), {
  submit, ruleChanged, discard, paste,
  get guided() { return !!transport },
})
const inspect = guide(()=>{
  const op = action('guide')
  if (!op) return false
  page.hangup()
  if (op===2) settle()
  if (op===3) pauseDraft(true)
  hub.close(false)
})
const page = pageView(studio)
const speaker = performer(page,announce)
const draft = slab(Float64Array,3)
draft.data.fill(0)
let take, frame, transport, autoSend, receipt, next, peek, stopCue
let captures = [], suspended = []

// Browser handles and sampled facts only. main_action.blood owns the
// gates, tutorial, interrupts, pending delivery and offer history.
const events = 'guide block prepare drag release tap cancel_stroke strum start record_step review_take after_review peek prompt submitted rule_change change reset run begin finish transport shortcut_key can_open leave offscreen save sound propose exit toggle_pause continue pause dismiss'.split(' ')
function context() {
  return !!transport | transport?.paused<<1 | hub.open<<2 | hub.inspecting<<3 | hub.choosing<<4 |
    !!hub.auto<<5 | hands.held<<6 | !!take<<7 | !!captures.length<<8 | !!autoSend<<9 |
    draft.data[0]<<10 | !!receipt<<11 | !!receipt?.session<<12 | log.finished<<13 |
    log.undo<<14 | log.redo<<15 | document.hidden<<16 | !options.hidden<<17 | !$('reply').hidden<<18
}
function action(event,arg=0) {
  return w.hex_action(state.ptr,state.len,context(),pageBits(log.page),events.indexOf(event),arg)
}
function mode(phase, write) {
  dismiss()
  function update() {
    promptFor(controls(phase,context(),pageBits(log.page),captures,receipt,hub.auto,page,speaker))
    write?.()
  }
  if (studio.hasAttribute('data-painted')) changeLine(prompt,update)
  else update()
}
function promptFor(button) {
  if (button===next) return
  next?.removeAttribute('data-next')
  next = button
  next?.setAttribute('data-next','')
}
function revealRule(spoken = false) {
  mode('playing',()=>{ if (spoken) prompt.textContent = 'Always send here…' })
  hub.show('rule',$('transport'),null,true)
  promptFor($('sheet').querySelector('[data-action=save]'))
}
function saveExample() {
  if (!action('save')) return
  hub.close(false)
  hub.demo = true
  sound.hit('lock')
  mode('playing')
}

// Capture before the sheet receives its ordinary manual click.
const guidedButtons = [null,'','accept','save','send','choose']
studio.addEventListener('click',e=>{
  const button = e.target.closest('button')
  const hit = e.target.closest('a,#transport,#sound') ? 0 : button===next ? 1 : button===$('send') ? 2 : 3
  const target = next ? next.dataset.action || next.id : null
  const op = w.hex_press(context(),hit,guidedButtons.indexOf(target))
  if (!op) return
  e.preventDefault()
  e.stopPropagation()
  if (op===1) return
  if (op===2) revealRule()
  else {
    if (op===3) saveExample()
    transport.press(guidedButtons[op])
  }
  if (!document.activeElement?.closest('#transport,#sound')) focus('transport')
},true)

function dismiss() {
  if (options.hidden) return
  for (const item of options.children) item.toggleAttribute('data-listed',!item.hidden)
  dismissSurface(options,()=>{ options.hidden = true })
  $('more').setAttribute('aria-expanded','false')
}
on('more',()=>{
  if (!options.hidden) return dismiss()
  hub.close(false)
  const previous = reclaim(options)
  options.hidden = false
  $('more').setAttribute('aria-expanded','true')
  options.querySelector(':not([hidden]):is(a, button)')?.focus({ preventScroll:true })
  openSurface(options,previous)
})
document.addEventListener('pointerdown',e=>{
  if (!options.hidden && !options.contains(e.target) && !$('more').contains(e.target)) dismiss()
},true)
options.addEventListener('click',dismiss)
options.addEventListener('focusout',e=>{
  if (!options.contains(e.relatedTarget) && e.relatedTarget!==$('more')) dismiss()
})

function holdOffer() {
  clearTimeout(peek)
  stopCue?.()
  stopCue = undefined
}
for (const event of ['focusin','pointerdown','keydown']) document.addEventListener(event,holdOffer)
function land() {
  holdOffer()
  for (const node of studio.querySelectorAll('.attachment')) settlePrint(node)
  for (const animation of $('thumb').getAnimations()) animation.cancel()
}
function clear(keep,lift=false) {
  stopReplay()
  pauseDraft(false)
  land()
  cancelAnimationFrame(frame)
  clearTimeout(autoSend)
  autoSend = take = undefined
  captures = []
  ink.clear(!lift,keep)
  studio.removeAttribute('data-marking')
  speaker.rest()
}
function abandon() {
  hub.close(false)
  clear()
  sound.silence()
}
function settle() {
  abandon()
  mode('ready')
}
function discard() {
  settle()
  announce('Edit cancelled.')
}

const draftTime = () => w.hex_draft(draft.ptr,draft.len,performance.now(),0)
function pauseDraft(stop) {
  if (!w.hex_draft(draft.ptr,draft.len,performance.now(),stop ? 1 : 2)) return
  const sending = !!action('pause')
  if (stop) {
    clearTimeout(autoSend)
    cancelAnimationFrame(frame)
    sound.silence()
  }
  const commit = slots(['transport','finish','recorder','more'].map($))
  $('transport').hidden = !stop
  $('finish').hidden = $('recorder').hidden = stop || sending
  if (sending) {
    disable($('preview'),!stop)
    $('more').hidden = !stop
  }
  commit()
  toggle(stop)
  freeze(stop)
}
function continueDraft() {
  const op = action('continue')
  if (!op) return
  const focused = document.activeElement===$('transport')
  pauseDraft(false)
  if (op===2) {
    submit(hub.auto)
    if (focused) focus('shortcut')
  } else {
    if (focused) focus('finish')
    take.resume()
    step()
  }
}
function step() {
  if (!take) return
  take.sample(draftTime())
  if (action('record_step',take.done)) review()
  else frame = requestAnimationFrame(step)
}
function start(notes=lesson(log.page),stroke) {
  const op = action('start')
  if (!op) return
  stopReplay()
  continueDraft()
  if (op&2) abandon()
  if (op&4) {
    for (const note of notes) take.add(note,stroke)
    return
  }
  const keyboard = $('tools').contains(document.activeElement)
  hub.close(false)
  land()
  mode('recording',()=>{
    if (keyboard) focus('finish')
    const turns = phrases(notes,draftTime())
    turns[0].stroke = stroke
    take = speaker.read(turns,draftTime,true)
    step()
  })
  if (!stroke) sound.keys(false,keys)
}

const hands = drawing($('work'),{
  get blocked() { return !!action('block') },
  prepare() {
    const op = action('prepare')
    stopReplay()
    if (op&1) hub.close(false)
    continueDraft()
    if (op&2) settle()
    sound.takePencil()
  },
  draw(stroke,over) {
    switch (action('drag',partId(over))) {
      case 1: return studio.setAttribute('data-marking','')
      case 2: return start([suggest(log.page,over)],stroke)
      case 3:
        sound.unlock()
        mode('recording',()=>{ prompt.textContent = 'Draw around a detail…' })
        $('time').textContent = '0:00'
    }
  },
  release(stroke,part) {
    const op = action('release',partId(part))
    if (op<=2) {
      stroke.part = part
      return play(op===2 ? stroke : undefined)
    }
    const note = suggest(log.page,part)
    stroke.part = note.target
    ink.claim(stroke.part)
    if (op===3) take.correct(stroke,note)
    else start([note],stroke)
  },
  strum:e=>!!action('strum') && page.strum(e),
  sing:page.sing, conduct:page.conduct, dial:page.dial,
  tap(part,event) {
    switch (action('tap')) {
      case 1: return play(undefined,event)
      case 2: return start([suggest(log.page,part)])
      case 3: return change(-1)
      case 4:
        hub.close(false)
        stopReplay()
        announce(apply(tap(log.page,part)))
        mode('ready')
    }
  },
  cancel(stroke) {
    take?.forget(stroke)
    const op = action('cancel_stroke',take?.turns.length)
    if (!op) return
    if (op===1) return studio.removeAttribute('data-marking')
    cancelAnimationFrame(frame)
    take = undefined
    speaker.rest()
    sound.silence()
    mode(op===2 ? 'ready' : 'review')
    if (op===3) ink.arrow($('go'))
  },
})

// A screenshot is a synchronous barrier. Read the page before the next
// edge in a late display frame can apply an edit to it.
function review(budget=Infinity) {
  if (!action('review_take')) return
  pauseDraft(false)
  page.flush(!take.done)
  cancelAnimationFrame(frame)
  const turns = take.turns
  const keyboard = $('recorder').contains(document.activeElement) || document.activeElement===$('finish')
  take.finish()
  take = undefined
  sound.unlock()
  sound.keys(true,keys)
  const plan = crops(captures,turns)
  const fresh = plan.fresh.map(t=>snapshot(t.note,t.stroke && ink.points(t.note.target)))
  captures = plan.keep.concat(fresh)
  contact(captures,$('thumb'))
  $('count').hidden = captures.length===1
  $('count').textContent = captures.length
  const notes = captures.map(c=>c.note)
  const session = hub.auto
  const printing = w.hex_print(context(),notes.length)
  if (printing===2) setLine(prompt,captionFor(notes))
  mode(printing ? 'sending' : 'review')
  const times = fresh.map((crop,i)=>attach(crop,$('thumb'),plan.delay[i],budget) ?? -1)
  const view = delivery(times)
  const op = action('after_review',notes.length)
  if (op===1) autoSend = setTimeout(()=>submit(session),view.send)
  if (op<2) return
  announce(`${notes.map(n=>n.text).join(' ')} ${prompt.textContent}`)
  if (keyboard) focus('send')
  ink.arrow($('go'),view.arrow)
  if (op===3) peek = setTimeout(()=>{
    const show = action('peek')
    if (show) hub.show('capture',$('preview'),captures,true)
    if (show===2) peek = setTimeout(()=>{
      if (action('prompt')) stopCue = promptSend(page,speaker)
    },view.prompt)
  },view.peek)
}
function apply(edits,plate,writing) {
  const prev = log.page
  log.commit(edits)
  sound.unlock()
  const result = page.apply(prev,log.page,edits,plate,writing)
  edits.forEach((note,i)=>sound.changed(note.id,i))
  return result
}
function submit(session, showReceipt=false) {
  if (!captures.length) return
  hub.close(false)
  const edits = captures.map(c=>c.note)
  inspect.show(captures,session)
  const keyboard = $('tools').contains(document.activeElement)
  const plate = captures.find(c=>c.orbit)?.orbit
  const writing = ink.letter()
  clear(undefined,!!plate && captures.length===1)
  hub.sent = session
  receipt = { session,label:session ? `Sent to ${session}` : 'Sent from your agent' }
  sound.unlock()
  sound.send()
  const result = apply(edits,plate,writing)
  announce(`${receipt.label}. ${result}`)
  switch (action('submitted')) {
    case 1: return mode('playing',()=>{ if (showReceipt) prompt.textContent = receipt.label })
    case 2:
      mode('offer',()=>{ prompt.textContent = receipt.label })
      if (keyboard) focus('accept')
      return
    case 3:
      mode('ready')
      if (!$('receipt').hidden) confirmSend(prompt,receipt)
      if (keyboard) focus('shortcut')
  }
}
function propose() {
  if (!action('propose')) return
  clear()
  sound.silence()
  mode('ready')
  hub.show('rule',$('more'))
}
function ruleChanged(name) {
  sound.unlock()
  sound.hit('lock')
  switch (action('rule_change',!!name)) {
    case 1:
      mode('ready')
      announce(`Rule saved. Future notes on this site go to ${name}.`)
      return focus('more')
    case 2:
      pauseDraft(false)
      clearTimeout(autoSend)
      autoSend = undefined
      land()
      sound.silence()
      mode('review')
      ink.arrow($('go'))
      announce('Rule removed. Review your capture.')
      return focus('send')
    case 3:
      settle()
      announce('Rule removed.')
      focus('more')
  }
}

function toggle(paused) {
  const op = action('toggle_pause')
  if (!paused) {
    stopReplay()
    if (op&1) hub.close(false)
  }
  const name = paused ? 'Resume' : 'Pause'
  const label = op&2 ? 'demo' : op&4 ? 'sending' : 'recording'
  $('transport').setAttribute('aria-label',`${name} ${label}`)
  $('transport').querySelector('span').textContent = name
  $('transport').querySelector('use').setAttribute('href',paused ? '#i-play' : '#i-pause')
  studio.toggleAttribute('data-paused',paused)
}
function freeze(held) {
  page.pause(held)
  ink.pause(held)
  if (held) {
    suspended = studio.getAnimations({ subtree:true }).filter(a=>
      a.playState==='running' && a.effect?.target?.closest('#work, .attachment, #thumb, .outgoing, #sheet[open]'))
    for (const animation of suspended) animation.pause()
  } else {
    for (const animation of suspended) if (animation.playState==='paused') animation.play()
    suspended = []
  }
}
function play(stroke,event) {
  const op = action('run')
  if (!op) return
  hands.cancel()
  if (op===2) change(0,true)
  else clear(stroke)
  for (const button of $('work').querySelectorAll('button')) button.inert = true
  if (action('begin',partId(stroke?.part))) studio.setAttribute('data-marking','')
  sound.unlock()
  ink.cursor.begin($('shortcut'),stroke,event)
  const approach = i=>speaker.approach(script.cues[i].turns,script.time)
  const script = conductor({
    pull:sound.pull,
    start(cue,t) {
      const { command,phase } = direct(timeline,0,cue,context(),t)
      if (stroke && command&1) {
        cue.turns.find(turn=>turn.note.target===stroke.part).stroke = stroke
        stroke = undefined
      }
      mode(phase,()=>{
        take = speaker.read(cue.turns,script.time,cue.send)
        take.sample(t)
      })
      if (command&2) sound.keys(false,keys)
    },
    peek(cue,t) {
      const { command } = direct(timeline,1,cue,context(),t)
      if (command===1) {
        hub.show('choose',$('choose'),null,true)
        promptFor($('sheet').querySelector('[data-session]'))
      } else if (command===2) hub.show('capture',$('preview'),captures,true)
    },
    finish(cue,t) {
      const { command,budget } = direct(timeline,2,cue,context(),t)
      if (command<=2) {
        review(budget)
        if (command===2) promptFor($('choose'))
        return
      }
      if (command===3) speaker.rest()
      else take?.finish()
      take = undefined
      if (command===5) queueMicrotask(()=>script.press('save'))
      if (command===7) revealRule(true)
      if (command===6) setLine(prompt,'Always send here…')
    },
    apply(cue,t) {
      switch (direct(timeline,3,cue,context(),t).command) {
        case 1: return submit(hub.auto)
        case 2: return apply(cue.notes)
        case 3: return submit(hub.suggestion,true)
        case 4:
          saveExample()
          mode('playing')
          setLine(prompt,`Rule saved for ${hub.auto}.`)
          sound.playMusic(t)
      }
    },
    pose(t) {
      take?.sample(t)
      pose(timeline,t,hub.open,page,ink,next,approach)
    },
    pause() {
      toggle(true)
      sound.silence()
      sound.pauseMusic()
      freeze(true)
    },
    resume(t) {
      toggle(false)
      sound.unlock()
      if (action('sound')===2) sound.playMusic(t)
      freeze(false)
      take?.resume(t)
    },
    done() {
      const playing = document.activeElement===$('transport')
      log.finish()
      receipt = undefined
      ink.cursor.end()
      action('finish')
      hub.demo = false
      for (const button of $('work').querySelectorAll('button')) button.inert = false
      sound.pauseMusic()
      page.play(null)
      transport = undefined
      mode('ready')
      announce('Your turn. Click to change something or draw to annotate it.')
      if (playing) focus('shortcut')
    },
  })
  transport = script
  mode('playing',()=>{ prompt.textContent = 'Fix the typo and the download link.' })
  script.resume()
  focus('transport')
}

function togglePlayback() {
  switch (action('transport')) {
    case 1: return continueDraft()
    case 2: return transport.resume()
    case 3: return transport.pause()
  }
}
function change(dir,replay=false) {
  const op = action('change',dir<0 ? 1 : dir>0 ? 2 : 0)
  if (!op) return
  hands.cancel()
  const prev = log.page
  if (op===1) { discard(); return focus('shortcut') }
  abandon()
  if (dir) log.move(dir)
  else if (replay) {
    hub.reset()
    log.reset()
    action('reset')
    inspect.example()
  } else log.rewind()
  receipt = undefined
  page.apply(prev,log.page)
  sound.unlock()
  if (replay) return
  sound.undo()
  mode('ready')
  announce(dir<0 ? 'Edit undone.' : dir>0 ? 'Edit restored.' : 'Edits reset.')
}
function shortcut() {
  switch (action('shortcut_key')) {
    case 1: return togglePlayback()
    case 2: return play()
    case 3: return propose()
    case 4: return review()
    case 5: return start()
  }
}

function on(id,fn) { $(id).addEventListener('click',fn) }
on('shortcut',e=>play(undefined,e))
on('transport',togglePlayback)
on('finish',()=>review())
on('stop',()=>review())
on('discard',discard)
on('exit',()=>{
  if (action('exit')) return change(-1)
  stopReplay()
  announce(apply([lines.retro]))
  mode('ready')
})
on('reply',()=>{
  if ($('reply').hidden) return
  stopReplay()
  page.help()
  focus('more')
})
on('send',()=>submit(hub.suggestion))
on('accept',propose)
on('skip-rule',()=>{ settle(); announce('Rule skipped.'); focus('shortcut') })
on('undo',()=>change(-1))
on('redo',()=>change(1))
on('reset',()=>change(0))
on('choose',()=>hub.show('choose',$('choose')))
on('always',()=>hub.show('rule',$('more')))
on('rule',()=>{ if (action('can_open')) hub.show('rule',$('more')) })
on('preview',()=>{
  if (!action('can_open')) return
  const clips = captures.length ? captures : inspect.latest
  if (clips) hub.show('capture',$('preview'),clips)
})
function paste() { hub.show('paste',$('choose'),captures) }
function volume() {
  const label = sound.muted ? 'Unmute demo' : 'Mute demo'
  $('sound').title = label
  $('sound').setAttribute('aria-label',label)
  $('sound').querySelector('use').setAttribute('href',sound.muted ? '#i-silent' : '#i-speaker')
}
on('sound',()=>{
  sound.setMuted(!sound.muted)
  const op = action('sound',sound.muted)
  if (op===2) sound.playMusic(transport.time())
  if (op) take?.resume()
  volume()
})
volume()
mode('ready')

const keyNames = ['', 'Escape','Enter','Space','?','F9','KeyS','KeyZ','KeyV']
const bindings = [
  null,null,togglePlayback,()=>next.click(),shortcut,()=>change(-1),()=>change(1),paste,
  ()=>submit(hub.suggestion),continueDraft,()=>{ dismiss(); focus('more') },()=>hub.close(),
  ()=>{ const offering = studio.dataset.phase==='offer'; hands.cancel(); if (action('dismiss')) { if (offering) { settle(); announce('Rule skipped.') } else discard() } },()=>$('reply').click(),
]
document.addEventListener('keydown',e=>{
  if (e.key==='Escape' && options.hidden && stopReplay()) return
  const ignore = e.repeat || e.defaultPrevented || studio.getBoundingClientRect().bottom<80 ||
    !!e.target.closest('input,textarea,[contenteditable]')
  const mods = e.shiftKey | e.ctrlKey<<1 | e.metaKey<<2 | e.altKey<<3 |
    !e.target.closest('button,a')<<4 | ignore<<5 | !!next<<6
  const key = ['?','Escape','Enter'].includes(e.key) ? e.key : e.code
  const cmd = w.hex_key(context(),keyNames.indexOf(key),mods)
  if (cmd>0 && cmd<10) e.preventDefault()
  bindings[cmd]?.()
})
function interrupt(event) {
  holdOffer()
  if (event==='leave') {
    page.hangup()
    stopReplay()
    hands.cancel()
  }
  switch (action(event)) {
    case 1: transport.pause(); break
    case 2: settle(); break
    case 3: pauseDraft(true)
  }
  if (event==='leave') sound.silence()
}
addEventListener('blur',()=>interrupt('leave'))
document.addEventListener('visibilitychange',()=>{ if (document.hidden) interrupt('leave') })
new IntersectionObserver(([entry])=>{
  if (!entry.isIntersecting) interrupt('offscreen')
}).observe($('bar'))
