// The live Annotate page is a standalone HTML document. Follow its
// local references, including the module workers and recorded notes.
import { existsSync, readFileSync } from "node:fs"
import { basename, dirname, join, normalize, resolve } from "node:path"
import { transform } from "lightningcss"
import { minifySync } from "rolldown/experimental"
import { voice } from "../../public/annotate/voice.js"

// The folder in the built site, served at ANNOTATE_PATH + "/" (src/base.ts).
export const ANNOTATE_DIR = "annotate"
// Drawn by scripts/generate/og-annotate.ts.
export const ANNOTATE_CARD = "og-annotate.png"
export const ANNOTATE_VOICE = [voice]

const FOLLOW = /\.(html|css|js|json)$/
// A cache-busting query (page.css?v=3) still names the file.
const LITERAL = /["'`]((?:\.{1,2}\/)?[A-Za-z0-9_-][A-Za-z0-9_./-]*\.(?:css|js|mjs|bin|wasm|json|mp3|m4a|wav|ogg|webp|png|jpe?g|gif|svg|avif|woff2?))(?:\?[A-Za-z0-9=&._-]*)?["'`]/g

type Ref = { ref: string; strict: boolean; fromPage: boolean }

function isRelative(ref: string): boolean {
  return Boolean(ref) && !/^(?:[a-z][a-z0-9+.-]*:|\/|#)/i.test(ref)
}

function referencesIn(file: string, text: string): Ref[] {
  const refs: Ref[] = []
  const add = (ref: string, strict: boolean, fromPage: boolean) => {
    const path = ref.split(/[?#]/)[0]
    if (isRelative(path)) refs.push({ ref: path, strict, fromPage })
  }
  if (file.endsWith(".html")) for (const m of text.matchAll(/\s(?:href|src)="([^"]*)"/g)) add(m[1], true, false)
  if (file.endsWith(".html") || file.endsWith(".css")) for (const m of text.matchAll(/url\(\s*["']?([^"')]+)["']?\s*\)/g)) add(m[1], true, false)
  // All module files sit beside index.html: every string resolves against the page.
  if (file.endsWith(".js")) for (const m of text.matchAll(LITERAL)) add(m[1], ANNOTATE_VOICE.includes(m[1]) || /\.(js|wasm|bin)$/.test(m[1]), true)
  return refs
}

// Session ids and the bundle's own social and canonical tags, which the build
// writes instead (scripts/annotate/build.ts).
export function stripHead(html: string): string {
  return html.replace(/^[ \t]*<(?:meta (?:name="opencode-session"|property="og:|name="twitter:)|link rel="canonical")[^>]*>[ \t]*\r?\n?/gm, "")
}

const TITLE = "Hex Annotate"
const LINE = "Redesign this page with Hex Annotate. Draw while you talk, then send your marks and a transcript to OpenCode."
const CARD_ALT = "A worried pencil sketch beside “This webiste kind of sucks.” The typo is circled in red."

// The page's canonical address and social tags, for the origin the build targets.
export function annotateHead(origin: string): string {
  const url = `${origin}/${ANNOTATE_DIR}/`
  const card = `${url}${ANNOTATE_CARD}`
  return [
    `<link rel="canonical" href="${url}">`,
    `<meta property="og:type" content="website">`,
    `<meta property="og:site_name" content="Hex">`,
    `<meta property="og:locale" content="en_US">`,
    `<meta property="og:url" content="${url}">`,
    `<meta property="og:title" content="${TITLE}">`,
    `<meta property="og:description" content="${LINE}">`,
    `<meta property="og:image" content="${card}">`,
    `<meta property="og:image:type" content="image/png">`,
    `<meta property="og:image:width" content="1200">`,
    `<meta property="og:image:height" content="630">`,
    `<meta property="og:image:alt" content="${CARD_ALT}">`,
    `<meta name="twitter:card" content="summary_large_image">`,
    `<meta name="twitter:title" content="${TITLE}">`,
    `<meta name="twitter:description" content="${LINE}">`,
    `<meta name="twitter:image" content="${card}">`,
    `<meta name="twitter:image:alt" content="${CARD_ALT}">`,
  ].map((tag) => `${tag}\n`).join("")
}

export type Bundle = { files: string[]; missing: { from: string; ref: string }[] }

// The files the page loads, relative to dir, starting from index.html. An
// HTML or CSS reference or a voice clip that names no file is missing; a
// script's string that names no file is only a string.
export function runtimeFiles(dir: string): Bundle {
  const seen = new Set<string>()
  const missing: { from: string; ref: string }[] = []
  const queue = ["index.html"]
  while (queue.length) {
    const file = queue.shift()!
    if (seen.has(file)) continue
    seen.add(file)
    if (!FOLLOW.test(file)) continue
    for (const { ref, strict, fromPage } of referencesIn(file, readFileSync(join(dir, file), "utf8"))) {
      const path = normalize(fromPage ? ref : join(dirname(file), ref))
      if (!path.startsWith("..") && existsSync(join(dir, path))) queue.push(path)
      else if (strict) missing.push({ from: file, ref })
    }
  }
  return { files: [...seen].sort(), missing }
}

// Keep the program and its worker entry points. Sharing the score
// with the orchestra shouldn't mean fetching a tree of JS files before
// the visitor's first stroke. Vite copies public/ without bundling it.
const entries = ["annotate.js", "orchestra.js", "synth.js", "lacquer.js", "archive.js"]

// Store the shader sections together. They share most of their vocabulary,
// even across the planet, the type and the actors. Only WebGL needs these
// bytes. Leave the JS expressions which assemble each program intact.
const glsl = /\/\* glsl \*\/\s*`([^`$]*)`/g
function packPrograms(dir: string, files: string[]) {
  const sources = new Map<string, string>()
  const blocks: string[] = []
  for (const file of files) {
    if (!file.endsWith(".js")) continue
    const path = resolve(dir, file)
    const code = readFileSync(path, "utf8")
    sources.set(path, code.replace(glsl, (_, block: string) => {
      const text = block.replace(/\/\/[^\n]*/g, "").trim()
        .replace(/\s*([(){};,=*?:])\s*/g, "$1")
        .replace(/\s*\n\s*/g, "\n")
      // A block can consist solely of #version. Keep the line break
      // before the next block's precision declaration when joined.
      return JSON.stringify(`@${blocks.push(text + "\n") - 1};`)
    }))
  }
  const bytes = Bun.gzipSync(blocks.join("\0"), { level: 9, mtime: 0 })
  const name = `light-${Bun.hash(bytes).toString(36)}.bin`
  return { sources, name, bytes }
}

// The page and each worker are independent ES modules. A worker receives
// its compiled Blood module by structured clone, not by loading the page.
// The binding is stored as a gzip asset just like the shaders and WASM.
// Import a module with an explicit JS MIME type, then release its URL.
function loader(name: string) {
  return `try{const r=await fetch(${JSON.stringify(name)})
if(!r.ok)throw Error("Missing Annotate browser bindings")
const bytes=r.body.pipeThrough(new DecompressionStream("gzip"))
const src=await new Response(bytes,{headers:{"Content-Type":"text/javascript"}}).blob()
const url=URL.createObjectURL(src)
try{await import(url)}finally{URL.revokeObjectURL(url)}}catch(e){document.documentElement.dataset.static="";console.error(e)}
`
}

// These are real files in the output budget, before the HTTP layer. Raw
// .wasm files stay in public/ for local editing and the numerical tests.
export function packedPreloads(html: string) {
  return html.replace(/(\.wasm)(\?v=\d+")/g, "$1.pack$2")
}

// All bytes beside the finished HTML, including the social image.
export async function browserAssets(dir: string, files: string[]) {
  const programs = packPrograms(dir, files)
  const build = await Bun.build({
    entrypoints: entries.map(file => join(dir, file)),
    target: "browser",
    splitting: false,
    // The page module has a blob URL; files and workers live beside the document.
    define: { HEX_GLSL: JSON.stringify(programs.name), HEX_PACKED: "true", "import.meta.url": "document.baseURI" },
    plugins: [{
      name: "annotate-shaders",
      setup(builder) {
        builder.onLoad({ filter: /\.js$/ }, ({ path }) => ({
          contents: programs.sources.get(path)!,
          loader: "js",
        }))
      },
    }],
  })
  if (!build.success) throw new AggregateError(build.logs, "Cannot build the Annotate scripts")
  const assets = new Map<string, Blob>()
  assets.set(programs.name, new Blob([programs.bytes]))
  // Minify after linking so Oxc can fold local expressions.
  for (const output of build.outputs) {
    const name = basename(output.path)
    const result = minifySync(name, await output.text())
    if (result.errors.length) throw new AggregateError(result.errors, `Cannot minify ${name}`)
    if (name === "annotate.js") {
      const bytes = Bun.gzipSync(result.code, { level: 9, mtime: 0 })
      const packed = `bindings-${Bun.hash(bytes).toString(36)}.pack`
      assets.set(packed, new Blob([bytes]))
      assets.set(name, new Blob([loader(packed)]))
    } else {
      assets.set(name, new Blob([result.code]))
    }
  }
  for (const file of entries) if (!assets.has(file)) throw new Error(`Missing Annotate module: ${file}`)
  for (const file of [...files, ANNOTATE_CARD]) {
    if (file === "index.html" || file.endsWith(".js")) continue
    const path = join(dir, file)
    if (file.endsWith(".wasm")) {
      const bytes = Bun.gzipSync(readFileSync(path), { level: 9, mtime: 0 })
      assets.set(file + ".pack", new Blob([bytes]))
    } else if (file.endsWith(".css")) {
      const result = transform({ filename: file, code: readFileSync(path), minify: true })
      assets.set(file, new Blob([result.code.toString()]))
    } else {
      assets.set(file, Bun.file(path))
    }
  }
  return assets
}
