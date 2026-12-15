import { studio } from './runtime.js'
import { notes } from './voice.js'
export { slab, studio, sfx, visual, audio } from './runtime.js'

// The labels are for DOM, voice-reel and accessibility bindings. Blood uses
// one-based slots and a single u32 for the active treatments on a revision.
const names = ['',...notes.map(n=>n.id),'print','echo','steps','example']
const parts = ' title link copy face ground earth guest all aside choir'.split(' ')
const bits = new Map()
for (let i=0; studio.hex_look(i); i++) bits.set(names[studio.hex_look(i)],1<<i)
export const noteId = key => Math.max(0,names.indexOf(key))
export const noteKey = id => names[id]
export const partId = key => Math.max(0,parts.indexOf(key))
export const partKey = id => parts[id]
export function pageBits(page) {
  let flags = 0
  for (const key of page) flags |= bits.get(key)
  return flags
}
