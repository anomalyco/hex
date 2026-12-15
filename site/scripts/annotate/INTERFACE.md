# Hex Annotate in the browser

Blood runs the performance and the editor. The browser supplies a clock,
input events and measurements, holds DOM nodes, bitmaps and audio buffers,
and executes drawing, animation and playback commands. WebGL runs the
shaders. The page uses a recorded voice and local example sessions.

## Rebuild

The site ships the two binaries in `public/annotate`. Editing a `.blood`
file means updating those binaries too. From `site/`, with Blood 0.0.2,
its matching standard library and `wasm-ld` on hand:

```sh
bun scripts/annotate/wasm.ts
bun run build
bun test
```

`BLOOD` overrides `blood-0.0.2`. Set `BLOOD_STD_STORE` if the compiler
can't find its standard library. `wasm.ts` loads this directory into a fresh
temporary store, builds both libraries for `wasm32-unknown-unknown`, runs
Binaryen 123 and instantiates each with an empty import object. It replaces
the checked-in pair only after both builds succeed.

`bundle.ts` links the page and four workers. It stores the two binaries and
the browser module in gzip `.pack` files, and the GLSL sections in one
`.bin`. `runtime.js` streams the decompressed modules to WebAssembly. The
page imports the decompressed ES module from a temporary blob URL, so its
workers resolve against the document. `build.ts` counts every output file,
including the HTML, social card and recording, before HTTP compression.
The limit is strictly less than 1 MiB.

## Where decisions live

| Blood source | Responsibility |
| --- | --- |
| `main_score`, `main_stage`, `tempo` | Cue sheet, transport, press deadlines, voice cuts, stage clock and the last silent beat |
| `main_controller`, `main_action`, `main_bridge` | First run, live buttons, interruptions, hotkeys and free play |
| `main_edits`, `main_pick`, `marks`, `picker_*` | Target selection, revisions, history, suggested sessions, rules and archive |
| `ink_*`, `gesture_*`, `layout_*`, `main_motion` | Pencil, page motion, recording, crop geometry, contact sheet and replay |
| `pose_*`, `closing_*`, `band_*` | Acting, choir, playable handwriting, fusion, forced smile and survivor |
| `studio_*`, `graphite_*`, `set_*` | Scene composition, geometry, textures, Canvas fallback and the 1997 page |
| `easing`, `spring` | Shared timing curves, retargeting and Rune's motion sampler |
| `score_*`, `sound_*`, `hex_sfx`, `orchestra`, `answer` | Composition, synthesis, acoustics, voice and music direction |

## Boundary rules

- `studio.lacquer` and `hexsfx.sfx_render` are library roots. The page
  creates one instance of each. Workers receive compiled modules, instantiate
  them in their own heaps and transfer copies of finished buffers.
- A Blood slice is `(byte address, element count)`. Use `slab` in `runtime.js`
  with the matching typed array. Re-read `.data` after anything that can grow
  memory. Reuse frame scratch and call `.free()` when a temporary buffer's
  owner finishes. The caller owns all mutable state.
- `hex_transport` drains edges in time order. Run each command synchronously:
  an earlier screenshot must see its own revision even if several edits
  arrive on one frame. The display clock and sample boundaries stay `f64`.
- Only a superseded screenshot goes to `archive.js`. It compresses a copy
  of each marked and clean canvas to PNG. Blood still owns the history
  slot and decides whether a decoded packet is current.
- A revision's bits describe its appearance. Its object identity owns the
  handwriting, orbit texture and survivor. Preserve the exact handle on
  Undo and Redo, even for two pages that look the same.
