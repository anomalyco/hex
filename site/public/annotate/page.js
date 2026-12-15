import { pageBits, slab, studio } from './blood.js'
import { animate, arrive, reduced } from './motion.js'
import { ink } from './ink.js'
import { slots } from './presence.js'
import { stage } from './stage.js'

const get = s => document.querySelector(s)
const rect = node => node.getBoundingClientRect()
const changeLabel = { title: 'Headline', link: 'Download link', face: 'Mascot', ground: 'Background', earth: 'Earth', guest: 'Friends', copy: 'Description', all: 'Website' }

// One scratch tape, sized for the two glyphs and their flying dot.
// Each edit submits whole tracks to the compositor, never individual ticks.
const tape = slab(Float64Array,1166)
const cue = slab(Float64Array,8)
function measure(i,{ x,y,width,height }) {
  const a = tape.data
  a[i] = x; a[i+1] = y; a[i+2] = width; a[i+3] = height
}
// Each header identifies a track's length, duration, delay and first sample.
function track(slot,stride,pose) {
  const a = tape.data, h = 4*slot, first = a[h+3]
  return [Array.from({ length:a[h] },(_,i) => pose(a,first+i*stride)),a[h+1],a[h+2]]
}
const transform = (a,i,unit='px') => `translate(${a[i]}${unit},${a[i+1]}${unit}) scale(${a[i+2]},${a[i+3]})`
const color = (a,i) => `rgb(${a[i+4]} ${a[i+5]} ${a[i+6]})`

function rollLine(node, incoming, order, receiver, b, root) {
  if (reduced.matches) return
  studio.hex_layout_line(tape.ptr,tape.len,incoming,order,
    b?.left ?? 0,b?.top ?? 0,root?.left ?? 0,root?.top ?? 0)
  if (!incoming) {
    node.style.left = tape.data[8]+'px'
    node.style.top = tape.data[9]+'px'
  }
  const act = animate(node,...track(0,4,(a,i) => ({
    opacity:a[i], transform:`translateY(${a[i+1]}%)`,
    clipPath:`inset(${a[i+2]}% -12% ${a[i+3]}% -12%)`,
  })))
  if (!incoming) {
    act.effect.updateTiming({ fill:'both' })
    act.onfinish = act.oncancel = () => node.remove()
  }
  const dot = incoming && node.querySelector('.full-stop')
  if (dot && dot!==receiver) {
    animate(dot,...track(1,3,(a,i) => ({
      opacity:a[i], transform:`translateY(${a[i+1]}em) scale(${a[i+2]})`,
    })))
  }
  return act
}

// Keep the departing line alive through the first part of the typeset
// change. Copy its measured typography, not an interactive DOM subtree.
function liftTitle(root, title, donor) {
  const bounds = rect(root)
  for (const el of root.querySelectorAll('.outgoing')) el.remove()
  if (reduced.matches) return
  let order = 0
  for (const line of title.querySelectorAll('.line')) {
    const b = rect(line)
    if (!b.width) continue
    const style = getComputedStyle(line)
    const out = document.createElement('div')
    out.className = 'outgoing'
    out.setAttribute('aria-hidden', 'true')
    for (const k of ['fontFamily', 'fontStyle', 'fontWeight', 'fontSize', 'letterSpacing',
      'lineHeight', 'color', 'textShadow', 'backgroundImage', 'backgroundClip',
      'webkitTextFillColor', 'webkitTextStroke', 'padding', 'transform']) {
      out.style[k] = style[k]
    }
    // Chrome's visible face lives in the stage, its mould in the DOM.
    if (style.color === 'rgba(0, 0, 0, 0)') out.style.color = out.style.webkitTextFillColor = 'var(--paper)'
    out.append(...Array.from(line.childNodes, node => {
      if (node.nodeType === Node.TEXT_NODE) return node.cloneNode()
      const label = document.createElement('span')
      label.textContent = node.textContent
      label.style.marginLeft = getComputedStyle(node).marginLeft
      if (node===donor) label.style.visibility = 'hidden'
      if (donor && node.contains(donor) && node.id==='spelling') {
        const [left,right] = label.textContent.split('i')
        label.replaceChildren(left,get('.shaft').cloneNode(true),right)
      }
      return label
    }))
    root.append(out)
    rollLine(out,false,order++,null,b,bounds)
  }
}

function mark(node) {
  const b = rect(node)
  return [b.left,b.top,b.height,parseFloat(getComputedStyle(node).fontSize)]
}

function passDot(root, from, target, back) {
  const b = rect(root)
  studio.hex_layout_pass(tape.ptr,tape.len,back,innerWidth,b.x,b.y,...from,...mark(target))
  const point = document.createElement('span')
  point.className = 'passing-stop'
  point.style.left = `${tape.data[4]}px`
  point.style.top = `${tape.data[5]}px`
  point.setAttribute('aria-hidden','true')
  root.append(point)
  const cover = animate(target,[{opacity:0},{opacity:0}],tape.data[1])
  const flight = animate(point,...track(0,7,(a,i) => ({ transform:transform(a,i), backgroundColor:color(a,i) })))
  flight.onfinish = flight.oncancel = () => { point.remove(); cover.cancel() }
}

function spelling(pair, show, correcting) {
  const glyphs = [...pair.children]
  pair.append(glyphs[0])
  if (!show) return
  const widths = glyphs.map(node => parseFloat(getComputedStyle(node).width))
  const stem = glyphs.findIndex(node => node.textContent==='i')
  studio.hex_layout_spell(tape.ptr,tape.len,rect(pair).width,...widths,stem,correcting)
  glyphs.forEach((glyph,j) => {
    animate(glyph,...track(j,5,(a,i) => ({
      transform:`translate(${a[i]}px,${a[i+1]}em) rotate(${a[i+2]}deg) scale(${a[i+3]},${a[i+4]})`,
    })))
    if (j===stem) {
      animate(glyph.querySelector('#point'),...track(2,7,(a,i) => ({
        color:color(a,i), transform:transform(a,i,'em'),
      })))
    }
  })
}

function punch(link, slot) {
  animate(link.querySelector('.plunger'),...track(slot,1,(a,i) => ({ transform:`translateY(${a[i]}px)` })))
}

function strike(link, parts, from, delay) {
  from.forEach((b,i) => measure(4*i,b))
  parts.forEach((el,i) => measure(8+4*i,rect(el)))
  measure(16,rect(link))
  studio.hex_layout_strike(tape.ptr,tape.len,link.offsetWidth,link.offsetHeight,delay)
  animate(link.querySelector('.key-face'),...track(0,5,(a,i) => ({ transform:transform(a,i), opacity:a[i+4] })))
  punch(link,3)
  // Against a half-raised key a fixed foreground would lose the
  // top or bottom half of each letter for a few frames.
  parts.forEach((node,j) => animate(node,...track(1+j,4,(a,i) => ({
    transform:`translate(${a[i]}px,${a[i+1]}px) scale(${a[i+2]})`,
    mixBlendMode:'difference', color:a[i+3] ? '#91afff' : '#ededed',
  }))))
}

function resizeButton(link, parts, before, after) {
  measure(0,before)
  measure(4,after)
  studio.hex_layout_resize(tape.ptr,tape.len)
  animate(link,...track(0,4,(a,i) => ({ transform:transform(a,i) })))
  const letters = track(1,2,(a,i) => ({ transform:`translateY(${a[i]}em) scaleY(${a[i+1]})` }))
  for (const child of parts) animate(child,...letters)
  if (tape.data[8]) punch(link,2)
}

function shift(node, mode, before, after) {
  if (reduced.matches) return mode ? arrive(node) : undefined
  measure(0,before)
  measure(4,after)
  studio.hex_layout_shift(tape.ptr,tape.len,mode)
  if (!tape.data[0]) return
  if (mode===3) return animate(node,...track(0,4,(a,i) => ({
    transformOrigin:'0 0', transform:transform(a,i),
  })))
  return animate(node,...track(0,2,(a,i) => ({
    transform:`translate(${a[i]}px,${a[i+1]}px)`,
  })))
}

function stop(node) {
  for (const a of node.getAnimations()) if (!('transitionProperty' in a)) a.cancel()
}

// A click on a neighbour can reflow a moving line. Keep its flight if
// the anchors still agree, otherwise retarget from the displayed bounds.
function carry(node, mode, before) {
  const now = rect(node)
  if (before.left===now.left && before.top===now.top && before.width===now.width && before.height===now.height) return
  stop(node)
  return shift(node,mode,before,rect(node))
}

// Measure once before and after the live site changes. Keep the real
// buttons, their keyboard focus and their pointer targets throughout.
export function pageView(root) {
  const rig = stage(root,get('#portrait'),get('#field'),ink)
  const name = get('.title'), link = get('#dl'), copy = get('[data-edit="copy"]')
  const actors = [name,link,copy]
  const pair = get('#pair')
  const scrawl = get('#scrawl')
  let write
  const ring = new ResizeObserver(([e]) => {
    if (e.contentRect.width) ink.imprint(scrawl,e.contentRect,write)
    write = false
  })
  ring.observe(scrawl.parentElement)
  const platform = document.documentElement.dataset.platform
  get('#key-name').textContent = get('#dictate').textContent = platform==='linux' ? 'Alt+Space' : platform.startsWith('windows') ? 'Alt' : 'Option'

  function apply(prev, next, changed, plate, writing) {
    const was = actors.map(rect)
    const parts = [...link.querySelectorAll('svg,.label')]
    const fromParts = parts.map(rect)
    studio.hex_layout_revision(tape.ptr,tape.len,pageBits(prev),pageBits(next),root.hasAttribute('data-metal'),reduced.matches)
    const [lettering,pass,back,swap,show,solved,imprint,prop,button,delay,blurb] = tape.data
    const describe = blurb ? slots([...copy.children]) : null
    for (const el of [link,...link.children,link.querySelector('.plunger')]) stop(el)
    if (lettering || swap) {
      for (const s of root.querySelectorAll('.passing-stop')) s.remove()
      for (const el of [name,get('#point'),...pair.children,...name.querySelectorAll('.line, .full-stop')]) stop(el)
    }
    let donor,receiver,from
    if (pass) {
      const point = get('#point'), stop = name.querySelector('.full-stop')
      donor = back ? stop : point
      receiver = back ? point : stop
      from = mark(donor)
    }
    if (lettering===1) liftTitle(root,name,donor)
    if (swap) {
      spelling(pair,show,solved)
      ring.disconnect()
      get(solved ? '#last' : '#spelling').append(scrawl)
      write = !!imprint
      ring.observe(scrawl.parentElement)
    }
    root.dataset.look = [...next].join(' ')
    describe?.()
    rig.set(next,!!prop,changed,plate,writing)
    if (donor) passDot(root,from,receiver,back)
    if (lettering===1) {
      let order = 0
      for (const line of name.querySelectorAll('.line')) {
        if (line.offsetWidth) rig.print(rollLine(line,true,order++,receiver))
      }
    } else {
      const move = carry(name,3,was[0])
      if (move) rig.print(move)
    }
    if (button===3) strike(link,parts,fromParts,delay)
    else if (button===4) resizeButton(link,parts,was[1],rect(link))
    else if (button>=0) shift(link,button,was[1],rect(link))
    carry(copy,0,was[2])
    if (changed) return changed.map(n => changeLabel[n.target]).join(', ') + ' updated.'
  }
  let after, protest
  function play(ms) {
    rig.play(ms)
    studio.hex_layout_play(cue.ptr,cue.len,ms,ms!=null,reduced.matches)
    const a = cue.data
    after = a[0]
    const revert = get('#revert')
    if (revert.hidden===!!a[1]) {
      const commit = slots([revert])
      revert.hidden = !a[1]
      commit()
    }
    if (a[2] && !protest) {
      protest = ink.loop(get('#revert span'),{
        at:a[3], clock:()=>after, seed:a[4], dur:a[5], scale:a[6], pad:a[7], borrow:rig.cuff,
      })
      root.setAttribute('data-dissent','')
    } else if (protest && !a[2]) {
      protest.cancel()
      protest = undefined
      root.removeAttribute('data-dissent')
    }
  }
  function flush(skipping) {
    // An immediate second Review can catch the letters in mid-swap
    // or the button still underlined. Print the accepted revision.
    if (skipping) {
      for (const node of [...actors, ...root.querySelectorAll('.passing-stop,.outgoing')]) {
        for (const a of node.getAnimations({ subtree:true })) {
          if (!('transitionProperty' in a)) a.finish()
        }
      }
    }
    rig.flush()
  }
  return { apply, flush, look: rig.look, help:rig.help, strum:rig.strum, sing:rig.sing, conduct:rig.conduct, dial:rig.dial, hangup:rig.hangup, play, pause: rig.pause }
}
