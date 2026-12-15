import { contact } from './capture.js'
import { arrive } from './motion.js'
import { review } from './replay.js'
import { slab, studio } from './blood.js'

const platform = slab(Uint8Array,8)
const history = slab(Uint32Array,6)
const events = ['example','show','receipt','ready','-1','1']
const arrows = { ArrowLeft:'-1', ArrowRight:'1' }
const systems = ['mac','pc']
const tabId = tab => tab.dataset.route ?? systems.indexOf(tab.dataset.os)

// Keep only the current packet decoded. Reading a full-size canvas back
// for PNG compression can block the frame that delivers the next edit.
// Transfer a snapshot; the original remains available for live replay.
let press, ticket = 0
const pending = new Map()
function printer() {
  if (press!==undefined) return press
  press = null
  if (!globalThis.OffscreenCanvas?.prototype.convertToBlob) return
  press = new Worker(new URL('./archive.js', import.meta.url), { type:'module' })
  press.onmessage = ({data:{ id, blob }}) => {
    pending.get(id)?.(blob)
    pending.delete(id)
  }
  press.onerror = press.onmessageerror = () => {
    press?.terminate()
    press = null
    for (const resolve of pending.values()) resolve()
    pending.clear()
  }
  return press
}

async function print(canvas) {
  let bitmap
  try {
    if (printer()) {
      bitmap = await createImageBitmap(canvas)
      const blob = await new Promise(resolve=>{
        const id = ++ticket
        press.postMessage({ id, bitmap },[bitmap])
        pending.set(id,resolve)
      })
      if (blob) return blob
    }
  } catch {
    bitmap?.close()
  }
  // Browsers without transferable bitmaps can still archive the capture.
  return new Promise(resolve=>canvas.toBlob(blob=>resolve(blob ?? canvas)))
}

async function shelve({ image, print:clean, note, frame, track, word }) {
  const [ink, paper] = await Promise.all([print(image), print(clean)])
  return { image:ink, print:paper, note, frame, track, word }
}

async function decode(source) {
  if (!(source instanceof Blob)) return source
  const picture = await createImageBitmap(source)
  try {
    const canvas = document.createElement('canvas')
    canvas.width = picture.width
    canvas.height = picture.height
    canvas.getContext('2d').drawImage(picture,0,0)
    return canvas
  } finally { picture.close() }
}

async function unroll(entry) {
  const data = await entry
  const [image, paper] = await Promise.all([decode(data.image), decode(data.print)])
  return { ...data, image, print:paper }
}

// The production build inserts this reference below the editable page.
// Keep its example until the visitor has an actual handoff to inspect.
export function guide(listen) {
  const panel = document.querySelector('.mx')
  if (!panel) return { show() {}, example() {} }
  const html = document.documentElement, output = panel.querySelector('#packet-image')
  const label = panel.querySelector('#packet-label'), list = panel.querySelector('#transcript')
  const first = [...list.children]
  const still = panel.querySelector('#example-crops')
  const all = selector => [...panel.querySelectorAll(selector)]
  const { written } = new TextEncoder().encodeInto(html.dataset.platform ?? '',platform.data)
  function switchTo(key, index) {
    const mask = studio.hex_picker_tab(platform.ptr,written,index)
    for (const item of all(`[data-${key}]`)) {
      const pressed = !!(mask & (1<<tabId(item)))
      item.setAttribute('aria-pressed', String(pressed))
      if (key==='os' && pressed) panel.dataset.system = item.dataset.os
    }
    if (key==='route') for (const table of all('[data-match]')) {
      table.hidden = !(mask & (1<<table.dataset.match))
      if (!table.hidden) arrive(table, (u, opacity) => ({ opacity, transform: `translateY(${6*(1-u)}px)` }), .25)
    }
  }
  switchTo('os',-1)
  for (const key of ['os', 'route']) {
    for (const tab of all(`[data-${key}]`)) tab.addEventListener('click', () => switchTo(key,tabId(tab)))
  }
  const figure = panel.querySelector('.packet')
  const pages = panel.querySelector('#packet-pages')
  const archive = []
  const number = pages.querySelector('span')
  const emblem = figure.querySelector('figcaption use')
  let latest, release
  // Only the numeric cursor crosses the boundary. Never retain a view
  // into the shared heap across a decode or a callback.
  const book = new Uint32Array(history.len)
  function update(event, value = 0) {
    history.data.set(book)
    const result = studio.hex_picker_history(history.ptr,history.len,events.indexOf(event),value)
    book.set(history.data)
    return result
  }
  function display({ captures, session }, direction) {
    release?.()
    list.replaceChildren()
    const cells = []
    contact(captures, output, cells)
    still.hidden = true
    output.hidden = false
    pages.hidden = !book[5]
    emblem.setAttribute('href',session ? '#i-opencode' : '#i-chat')
    label.textContent = session || 'Pasted prompt'
    number.textContent = `${book[0]} of ${book[1]}`
    output.setAttribute('aria-label',`Marked screenshots. ${captures.map(c=>c.note.text).join(' ')}`)
    release = review(figure, captures, cells, list, listen)
    if (direction) arrive(output,(p,opacity)=>({ opacity,transform:`translateX(${direction*12*(1-p)}px)` }),.27)
  }
  async function turn(event, key) {
    const direction = update(event)
    if (!direction) return
    const sequence = book[2]
    const row = archive[book[3]]
    if (key) {
      key.preventDefault()
      pages.querySelector(`[data-turn="${direction}"]`).focus({preventScroll:true})
    }
    const item = row ? { session:row.session, captures:await Promise.all(row.frames.map(unroll)) } : latest
    if (update('ready',sequence)) display(item,direction)
  }
  document.getElementById('receipt').addEventListener('click',()=>turn('receipt'))
  pages.addEventListener('click', e=>{
    const direction = e.target.closest('button')?.dataset.turn
    if (direction) turn(direction)
  })
  figure.addEventListener('keydown', e=>{
    if (arrows[e.key]) turn(arrows[e.key],e)
  })
  return {
    get latest() { return latest?.captures },
    example() {
      update('example')
      archive.length = 0
      latest = undefined
      release?.()
      release = undefined
      output.hidden = pages.hidden = true
      output.width = 0
      still.hidden = false
      emblem.setAttribute('href','#i-folder')
      label.textContent = 'Example capture'
      list.replaceChildren(...first)
    },
    show(captures, session) {
      const slot = update('show',!!globalThis.window?.createImageBitmap)
      if (slot) archive[slot] = { session:latest.session, frames:latest.captures.map(shelve) }
      latest = { captures, session }
      display(latest)
    },
  }
}
