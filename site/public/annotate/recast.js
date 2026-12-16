// The last edit escapes the page. Blood directs the printing, the
// selection and the cast; these are the actual words and browser nodes.
import { pageBits, slab, studio } from './blood.js'
import { reduced } from './motion.js'
import { edition, vista } from './capture.js'
import { closeup, handles, head } from './grin.js'

const lines = [
  null,
  ['me','I speak.','You change.','I’ll take it from here.'],
  ['smile','I smile.','You smile.','You can let go now.'],
  ['obey','I smile.','He smiles.','You can let go now.'],
]

function copy(root) {
  const get = s => root.querySelector(s)
  const title = document.title
  const names = [
    [get('.mark .section').previousSibling,'Me'],
    [get('.mark .section').firstChild,'Everywhere'],
    [get('.links a').firstChild,'How I work '],
    [get('.links a + a').firstChild,'Me '],
    ...[...document.querySelectorAll('.mx h2')].map((h,i)=>[h.firstChild,
      ['Speak like me.', 'Send everything to me.', 'Get me.'][i] ?? 'Me.']),
  ].map(([n,text])=>[n,n.data,text])
  const heading = document.createElement('span'), copy = document.createElement('span')
  const label = document.createElement('span')
  for (const el of [heading,copy,label]) el.className = 'revision'
  heading.id = 'decree'
  const headline = get('.title')
  headline.append(heading)
  get('[data-edit="copy"]').append(copy)
  get('#dl .label').after(label)
  const curl = slab(Float64Array,2*Math.max(...lines.slice(1).map(line=>line[2].length)))
  let previous = 0
  return (id=0) => {
    if (previous === id) return
    previous = id
    if (!id) {
      document.title = title
      headline.removeAttribute('aria-label')
      for (const [node,old] of names) node.data = old
      root.removeAttribute('data-recast')
      return
    }
    const [state,first,second,text] = lines[id]
    root.dataset.recast = state
    document.title = `${first} ${second}`
    headline.setAttribute('aria-label',document.title)
    for (const [node,,name] of names) node.data = name
    // Keep it as one real sentence for selection and screen readers.
    heading.replaceChildren(first,document.createElement('br'))
    const smile = studio.hex_closing_curl(curl.ptr,curl.len,id,second.length)
    for (let i=0;i<second.length;i++) {
      const ch = document.createElement('span')
      ch.textContent = second[i]
      if (smile) {
        ch.style.setProperty('--rise',`${curl.data[2*i].toFixed(3)}em`)
        ch.style.setProperty('--tilt',`${curl.data[2*i+1].toFixed(2)}deg`)
      }
      heading.append(ch)
    }
    copy.textContent = text
    label.textContent = 'Download me'
  }
}

function marquee(root,cursor) {
  const frame = document.createElement('div')
  frame.id = 'select-all'
  frame.setAttribute('aria-hidden','true')
  for (let i=0;i<4;i++) frame.append(document.createElement('i'))
  frame.hidden = true
  root.append(frame)
  return p => {
    if (!p?.[33]) {
      frame.hidden = true
      return
    }
    frame.hidden = false
    frame.style.cssText = `left:${p[34]}px;top:${p[35]}px;width:${p[36]}px;height:${p[37]}px;opacity:${p[38]}`
    if (p[33]===2 && p[43]) cursor.select(p[39],p[40]-scrollY,p[41],p[42])
  }
}

export function kingdom(root,cursor) {
  const select = marquee(root,cursor), print = copy(root), editPath = handles(root)
  const sheet = slab(Float64Array,44), sunFace = head(), child = head()
  let card, active, home
  const map = root.querySelector('.intro')
  const flag = (id,on) => {
    if (root.hasAttribute(id)!==on) root.toggleAttribute(id,on)
  }
  return (p, layout, camera, page, ms, pointer) => {
    if (!studio.hex_closing_clock(sheet.ptr,sheet.len,pageBits(page),ms!=null,ms)) {
      if (!active) return
      select()
      editPath()
      print()
      card = home = active = undefined
      flag('data-mosaic',false)
      flag('data-rift',false)
      for (const k of ['--tear','--slide','--shrink','--echo','--smile','--force']) root.style.removeProperty(k)
      map.style.removeProperty('transform-origin')
      return
    }
    active = true
    const { width:w, height:h, k } = layout
    const v = vista(w,h), q = layout.quiet?.[2]
    const { narrow } = v, still = reduced.matches
    studio.hex_closing_world(sheet.ptr,sheet.len,w,h,k,narrow,v.x,v.y,v.r,
      q?.[0],q?.[1],q?.[2],q?.[3],pointer.left??NaN,pointer.top??NaN,scrollY,p.light.pulse,p.light.t,still)
    const [b,after,day,grid,cells,sun,rock,field,joy,fault,focus,end,rush,x,y,r,beat,flow,touch,speed,
      ex,ey,decree,photo,force,slide,tear,shrink,echo,smile,lift,cx,cy] = sheet.data
    if (photo===1) card ??= edition(root)
    if (photo===2) card = undefined
    if (grid && !home) {
      const box = map.getBoundingClientRect()
      map.style.transformOrigin = `${cx-box.left}px ${cy-box.top-scrollY}px`
      home = true
    }
    select(sheet.data)
    print(decree)
    root.style.setProperty('--force',force)
    flag('data-mosaic',!!grid)
    flag('data-rift',!!fault)
    root.style.setProperty('--slide',`${slide.toFixed(2)}px`)
    root.style.setProperty('--tear',`${tear.toFixed(2)}px`)
    root.style.setProperty('--shrink',shrink)
    root.style.setProperty('--echo',echo)
    root.style.setProperty('--smile',smile)
    const f = {
      b,day,grid,cells,sun,rock,field,joy,fault,focus,end,card,
      beat,flow,x,y,r,narrow,voice:p.voice,rush,touch,speed,eye:[ex,ey],
    }
    if (!grid && !day) return f
    sunFace.load(p.hero)
    if (lift) child.load(p.people[5])
    studio.hex_closing_cast(sheet.ptr,sheet.len,sunFace.ptr,sunFace.len,child.ptr,child.len,
      w,h,narrow,camera.x,camera.y,camera.d,still)
    f.face = sunFace.apply(day ? p.hero : { ...p.hero })
    if (lift) {
      f.survivor = child.apply(p.people[5])
      closeup(f,layout,camera,after)
    }
    editPath(f,k)
    return f
  }
}

export function stillFrame(ms) {
  return studio.hex_closing_still(ms!=null,ms) || undefined
}
