// The Hex Annotate launch page (/hex/annotate/) is a standalone page built
// outside the site: plain HTML, two classic scripts, CSS, the FRICTION film
// with its poster and captions, and the live ending's voice clips. It lives in
// public/annotate/ exactly as the page loads it, plus its social card.
// runtimeFiles walks the page's references from index.html (attributes, CSS
// url(), path-like string literals, and the voice clips clips.json names), so
// only what the page loads ships.
import { existsSync, readFileSync } from "node:fs"
import { dirname, join, normalize } from "node:path"

// The folder in the built site, served at ANNOTATE_PATH + "/" (src/base.ts).
export const ANNOTATE_DIR = "annotate"
// Drawn by scripts/generate/og-annotate.ts.
export const ANNOTATE_CARD = "og-annotate.png"
// The film, its poster, and its captions, which the build and tests name.
export const ANNOTATE_FILM = "friction.mp4"
export const ANNOTATE_POSTER = "poster.webp"
export const ANNOTATE_CAPTIONS = "captions.vtt"

const FOLLOW = /\.(html|css|js|json)$/
// A cache-busting query (chaos-audio/clips.json?v=3) still names the file.
const LITERAL = /["'`]((?:\.{1,2}\/)?[A-Za-z0-9_-][A-Za-z0-9_./-]*\.(?:css|js|mjs|json|mp3|mp4|m4a|wav|ogg|vtt|webp|png|jpe?g|gif|svg|avif|woff2?))(?:\?[A-Za-z0-9=&._-]*)?["'`]/g
// The voice bank's manifest names clips by id; chaos-audio.js fetches <id>.m4a beside it.
const CLIPS = "clips.json"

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
  if (file.endsWith(".html")) for (const m of text.matchAll(/\s(?:href|src|poster)="([^"]*)"/g)) add(m[1], true, false)
  if (file.endsWith(".html") || file.endsWith(".css")) for (const m of text.matchAll(/url\(\s*["']?([^"')]+)["']?\s*\)/g)) add(m[1], true, false)
  // Classic scripts: every string resolves against the page.
  if (file.endsWith(".js")) for (const m of text.matchAll(LITERAL)) add(m[1], false, true)
  if (file.endsWith(CLIPS)) {
    for (const clip of JSON.parse(text) as { id: string }[]) add(join(dirname(file), `${clip.id}.m4a`), true, true)
  }
  return refs
}

// Session ids and the bundle's own social and canonical tags, which the build
// writes instead (scripts/annotate/build.ts).
export function stripHead(html: string): string {
  return html.replace(/^[ \t]*<(?:meta (?:name="opencode-session"|property="og:|name="twitter:)|link rel="canonical")[^>]*>[ \t]*\r?\n?/gm, "")
}

const TITLE = "Hex Annotate"
const LINE = "Circle it. Say it. Hex sends it to your coding agent."
const CARD_ALT = "The Hex mark above the words Hex Annotate, a red ink circle, and Hex's capsule reading Sending to hex-site with an Undo button."

// The page's canonical address and social tags, for the origin the build targets.
export function annotateHead(origin: string): string {
  const url = `${origin}/${ANNOTATE_DIR}/`
  const card = `${url}${ANNOTATE_CARD}`
  return [
    `<link rel="canonical" href="${url}">`,
    `<meta property="og:type" content="video.other">`,
    `<meta property="og:site_name" content="Hex">`,
    `<meta property="og:url" content="${url}">`,
    `<meta property="og:title" content="${TITLE}">`,
    `<meta property="og:description" content="${LINE}">`,
    `<meta property="og:image" content="${card}">`,
    `<meta property="og:image:type" content="image/png">`,
    `<meta property="og:image:width" content="1200">`,
    `<meta property="og:image:height" content="630">`,
    `<meta property="og:image:alt" content="${CARD_ALT}">`,
    `<meta property="og:video" content="${url}${ANNOTATE_FILM}">`,
    `<meta property="og:video:type" content="video/mp4">`,
    `<meta property="og:video:width" content="1920">`,
    `<meta property="og:video:height" content="1080">`,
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
