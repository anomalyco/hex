// Hex Labs on the web: a page per lab at /hex/labs/<id>, the index at
// /hex/labs, and each lab's social card. labs.json comes from the Rust Labs
// registry (src/labs/web.rs in the app), so a lab's title, line, group, and
// OSes are never copied by hand; scripts/labs.ts writes the pages at build.
import { DEV_DOWNLOAD_PATH, withBase } from "./base"
import { siteFooter } from "./footer"
import { TONES } from "./tones"
import { ANOMALY_GITHUB, ANOMALY_NAV } from "./nav"

export type Os = "macos" | "windows" | "linux"

export type Lab = {
  id: string
  title: string
  summary: string
  group: string
  groupTitle: string
  oses: Os[]
  added: string
}

// Where a lab ships. `stable` names the stable version that has it; a lab
// it doesn't have (or every lab, when the build couldn't tell) is in the Dev
// build only.
export type Channel = { stable: string } | { dev: true }

const OS_NAMES: Record<Os, string> = { macos: "Mac", windows: "Windows", linux: "Linux" }

// The dev build's download per OS: the Worker's /hex/download/dev/<target>
// redirects, and /hex/download/dev the Mac's.
const DEV_DOWNLOADS: Record<Os, string> = {
  macos: DEV_DOWNLOAD_PATH,
  windows: withBase("/download/dev/windows-x64-setup"),
  linux: withBase("/download/dev/linux-x64-deb"),
}

export function escape(text: string): string {
  return text.replace(/[&<>"']/g, (character) => `&#${character.charCodeAt(0)};`)
}

// A card's line as a sentence: the window's lines mostly leave off the stop.
export function sentence(text: string): string {
  return /[.!?]$/.test(text) ? text : `${text}.`
}

// The social card's line: the first sentence of a long one.
export function cardLine(summary: string): string {
  const line = sentence(summary)
  if (line.length <= 130) return line
  const end = line.search(/[.;](\s|$)/)
  return end > 0 ? `${line.slice(0, end)}.` : line
}

export function osList(oses: Os[]): string {
  const names = oses.map((os) => OS_NAMES[os])
  return names.length < 3 ? names.join(" and ") : `${names.slice(0, -1).join(", ")}, and ${names.at(-1)}`
}

// Newest first; labs added the same day keep the registry's order.
export function newestFirst(labs: Lab[]): Lab[] {
  return labs
    .map((lab, index) => ({ lab, index }))
    .sort((a, b) => b.lab.added.localeCompare(a.lab.added) || a.index - b.index)
    .map(({ lab }) => lab)
}

// The Rust file in a stable release tag that declares every `Feature::name`.
export const STABLE_SOURCE_PATH = "src/labs/feature.rs"

// The `hex labs …` names a stable version's Rust source knows: its
// `Feature::name` strings, which every lab id is.
export function inSource(lab: Lab, source: string): boolean {
  return source.includes(`"${lab.id}"`)
}

export const pagePath = (lab: Lab) => withBase(`/labs/${lab.id}`)
// The card's ?v= changes with what it shows, so link previews that cached an
// older card fetch the new one.
export function cardVersion(lab: Lab): string {
  let hash = 0x811c9dc5
  for (const character of `${lab.title}\n${lab.summary}\n${lab.oses.join(",")}`) {
    hash = Math.imul(hash ^ character.codePointAt(0)!, 0x01000193) >>> 0
  }
  return hash.toString(36)
}
export const cardPath = (lab: Lab) => withBase(`/labs/${lab.id}.png?v=${cardVersion(lab)}`)
export const INDEX_PATH = withBase("/labs")
export const INDEX_CARD_PATH = withBase("/labs.png")

const STYLE = `
:root { color-scheme: only dark;
  ${TONES}
}
html { background: #070707; }
* { box-sizing: border-box; }
@view-transition { navigation: auto; }
.anomaly-nav-home { view-transition-name: anomaly-nav-home; }
.anomaly-github { view-transition-name: anomaly-github; }
::view-transition-old(root), ::view-transition-new(root) { animation-duration: 150ms; }
@media (prefers-reduced-motion: reduce) { ::view-transition-group(*), ::view-transition-old(*), ::view-transition-new(*) { animation: none !important; } }
body { margin: 0; min-height: 100vh; background: radial-gradient(circle at 50% -10%, rgba(255,255,255,0.06), transparent 520px), #070707; color: #f2f2ef; font: 16px/1.55 Inter, ui-sans-serif, system-ui, sans-serif; font-feature-settings: "cv02", "cv03", "cv04", "cv11", "ss01"; -webkit-font-smoothing: antialiased; }
a { color: inherit; }
/* The landing page's header, on a static page: the Hex lockup at the window's top-left
   and the GitHub mark at its top-right, per the Anomaly placement rule
   (23.5 px and 27.5 px at 641 px and wider, 16 px and 18 px at 640 px and
   narrower). The header spans the window, so nothing has to cancel a column. */
/* The row stays at the top of the window (the kit fixes the navigation and the GitHub mark): the header keeps the height they gave it, and the ground
   that comes in behind the row on scroll is the page's #070707. */
.header { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; width: 100%; min-height: 75.5px; padding: 23.5px 27.5px 24px 23.5px; }
/* (The softer ground, data-ground="soft" in the markup: the page's colour at 84 % where the kit has 76 %, so the white headline is calm as it passes under the row.) */
.anomaly-nav { --anomaly-ground: #070707; --anomaly-ground-tint: 84%; }
/* The logo's menu took its colours from the product switcher, which Hex does not have: the switcher's dark ones, named here. */
html .anomaly-brand-menu { --bg: #151516; --fg: #f4f2ec; --soft: #a3a09a; --line: rgb(255 255 255 / .12); --hover: rgb(255 255 255 / .07); }
.header__brand { display: flex; align-items: center; }
/* The mark's centre is on the lockup's row: 37.5 px from the top (27.5 px for a mark of 20 px: 4 px under the row's top). */
.header__tools { display: flex; align-items: center; gap: 1rem; margin-top: 4px; }
@media (max-width: 40rem) {
  .header { min-height: 64px; padding: 16px 16px 24px 16px; }
  .header__tools { margin-top: 2px; }
  .header .anomaly-nav { --anomaly-h: 24px; }
}
main { max-width: 720px; margin: 0 auto; padding: 72px 24px 96px; }
/* A page that starts with an eyebrow puts its title on the same line as a page
   that starts with its title: the eyebrow takes the first 14 + 21.7 px of it. */
main.main--eyebrow { padding-top: 36.3px; }
.eyebrow { margin: 0 0 14px; color: #8a8b90; font-size: 14px; font-weight: 500; letter-spacing: 0.01em; }
h1 { margin: 0; font-size: clamp(40px, 8vw, 64px); font-weight: 600; letter-spacing: -0.035em; line-height: 1.04; text-wrap: balance; }
.summary { margin: 18px 0 0; color: #b4b5ba; font-size: 20px; line-height: 1.45; max-width: 32em; text-wrap: pretty; }
.actions { display: flex; flex-wrap: wrap; gap: 12px; margin: 40px 0 0; }
.button { display: inline-flex; align-items: center; justify-content: center; min-height: 48px; padding: 0 22px; border-radius: 999px; font-weight: 600; text-decoration: none; transition: background-color 120ms ease, border-color 120ms ease; }
.button--primary { background: var(--paper); color: #070707; }
.button--primary:hover { background: #ffffff; }
.button--secondary { border: 1px solid #2c2d31; background: #121214; }
.button--secondary:hover { border-color: #46474d; }
.note + .note { margin-top: 6px; }
.note { margin: 18px 0 0; color: #8a8b90; font-size: 15px; max-width: 36em; }
.note a { text-decoration-color: #4a4b50; text-underline-offset: 3px; }
.note a:hover { text-decoration-color: currentColor; }
code { white-space: nowrap; font: 14px "OpenMono", ui-monospace, SFMono-Regular, Menlo, monospace; color: #d6d7db; background: #141416; border: 1px solid #222326; border-radius: 6px; padding: 2px 6px; }
/* A page's last line: a link that belongs to its subject and is not in the footer (a lab's way to every lab). */
.about { margin: 24px 0 0; color: #8a8b90; font-size: 15px; }
.about p { margin: 0; }
ol { list-style: none; margin: 40px 0 0; padding: 0; }
li { border-top: 1px solid #1d1e21; }
li a { display: grid; grid-template-columns: 1fr auto; gap: 4px 24px; padding: 18px 0; text-decoration: none; }
li a:hover .title { text-decoration: underline; text-decoration-color: #4a4b50; text-underline-offset: 4px; }
.title { font-size: 18px; font-weight: 600; letter-spacing: -0.01em; }
.line { grid-column: 1; color: #a3a4a9; font-size: 15px; }
.meta { grid-row: 1 / span 2; grid-column: 2; align-self: center; color: #6f7075; font-size: 13px; text-align: right; white-space: nowrap; }
.index-intro { margin: 18px 0 0; color: #b4b5ba; font-size: 18px; max-width: 34em; }
`

// Hex's mark, as the navigation draws it (the concentric mark in the kit's logo-hex.svg): the same path, scaled into
// the 144.6 x 166.97 ink slot of the old square box so its size and place do not change.
export const MARK = `<svg aria-hidden="true" viewBox="-22.15 -10.95 188.9 188.9"><path fill-rule="evenodd" transform="translate(-16.014551 -4.814551) scale(2.75983)" d="
    M32.000000000,1.750000000 58.197268464,16.875000000 58.197268464,47.125000000 32.000000000,62.250000000 5.802731536,47.125000000 5.802731536,16.875000000Z
    M32.000000000,6.946152423 53.697268464,19.473076211 53.697268464,44.526923789 32.000000000,57.053847577 10.302731536,44.526923789 10.302731536,19.473076211Z
    M32.000000000,12.544872981 48.848634232,22.272436491 48.848634232,41.727563509 32.000000000,51.455127019 15.151365768,41.727563509 15.151365768,22.272436491Z
    M32.000000000,17.741025404 44.348634232,24.870512702 44.348634232,39.129487298 32.000000000,46.258974596 19.651365768,39.129487298 19.651365768,24.870512702Z
    M32.000000000,23.339745962 39.500000000,27.669872981 39.500000000,36.330127019 32.000000000,40.660254038 24.500000000,36.330127019 24.500000000,27.669872981Z" fill="currentColor"/></svg>`

export type Meta = { title: string; description: string; url: string; image: string; imageAlt: string; jsonLd?: unknown }

function head(origin: string, meta: Meta, style: string, code: boolean): string {
  const url = `${origin}${meta.url.slice("/hex".length)}`
  const image = `${origin}${meta.image.slice("/hex".length)}`
  const tags = [
    `<meta charset="utf-8">`,
    `<meta name="viewport" content="width=device-width, initial-scale=1">`,
    `<meta name="theme-color" content="#070707">`,
    `<meta name="color-scheme" content="dark">`,
    // As on the landing page: hold the first frame (and the transition's new
    // snapshot) until the header's markup is parsed.
    `<link rel="expect" href="#header" blocking="render">`,
    `<title>${escape(meta.title)}</title>`,
    `<meta name="description" content="${escape(meta.description)}">`,
    `<link rel="canonical" href="${escape(url)}">`,
    `<meta property="og:type" content="website">`,
    `<meta property="og:site_name" content="Hex">`,
    `<meta property="og:locale" content="en_US">`,
    `<meta property="og:title" content="${escape(meta.title)}">`,
    `<meta property="og:description" content="${escape(meta.description)}">`,
    `<meta property="og:url" content="${escape(url)}">`,
    `<meta property="og:image" content="${escape(image)}">`,
    `<meta property="og:image:type" content="image/png">`,
    `<meta property="og:image:width" content="1200">`,
    `<meta property="og:image:height" content="630">`,
    `<meta property="og:image:alt" content="${escape(meta.imageAlt)}">`,
    `<meta name="twitter:card" content="summary_large_image">`,
    `<meta name="twitter:title" content="${escape(meta.title)}">`,
    `<meta name="twitter:description" content="${escape(meta.description)}">`,
    `<meta name="twitter:image" content="${escape(image)}">`,
    `<meta name="twitter:image:alt" content="${escape(meta.imageAlt)}">`,
    `<link rel="icon" type="image/svg+xml" href="/hex/favicon.svg?v=20261215concentric" media="(prefers-color-scheme: light)">`,
    `<link rel="icon" type="image/svg+xml" href="/hex/favicon-dark.svg?v=20261215concentric" media="(prefers-color-scheme: dark)">`,
    `<link rel="icon" type="image/png" sizes="32x32" href="/hex/favicon-32.png?v=20261215concentric" media="(prefers-color-scheme: light)">`,
    `<link rel="icon" type="image/png" sizes="32x32" href="/hex/favicon-32-dark.png?v=20261215concentric" media="(prefers-color-scheme: dark)">`,
    // The mono face (OpenMono, public/fonts/). A page that has code asks for its Regular with the page.
    ...(code ? [`<link rel="preload" as="font" type="font/woff2" crossorigin href="${withBase("/fonts/openmono-400-basic.woff2")}">`] : []),
    `<link rel="stylesheet" href="${withBase("/fonts/openmono.css")}">`,
    `<link rel="stylesheet" href="${withBase("/brand/anomaly-nav/anomaly-nav.css")}">`,
    `<link rel="stylesheet" href="${withBase("/site-footer.css")}">`,
    // Warm the landing page, so going back to it is as quick as the switch.
    `<link rel="prefetch" href="${withBase("/")}">`,
    `<script src="${withBase("/brand/anomaly-nav/anomaly-nav.js")}" defer></script>`,
    `<script src="${withBase("/brand/anomaly-nav/anomaly-brand-menu.js")}" defer data-manifest="brand-menu-hex.json"></script>`,
    ...(meta.jsonLd === undefined ? [] : [`<script type="application/ld+json">${JSON.stringify(meta.jsonLd)}</script>`]),
    `<style>${STYLE}${style}</style>`,
  ]
  return tags.join("\n")
}

// A static page in the Labs pages' look: the landing page's header (the Hex
// lockup, the GitHub mark), the body, then the one shared footer (src/footer.ts).
// The iPhone pages (src/iphone.ts) use it too, with their own styles.
export function shell(origin: string, meta: Meta, body: string, page: { style?: string } = {}): string {
  return `<!doctype html>
<html lang="en">
<head>
${head(origin, meta, page.style ?? "", /<(?:code|pre)[\s>]/.test(body))}
</head>
<body>
<header class="header" id="header">
<div class="header__brand">${ANOMALY_NAV}</div>
<div class="header__tools"><a class="anomaly-github" href="https://github.com/anomalyco/hex" aria-label="Hex on GitHub"><span aria-hidden="true">${ANOMALY_GITHUB}</span></a></div>
</header>
<main${body.slice(0, body.indexOf("<h1")).includes('class="eyebrow"') ? ' class="main--eyebrow"' : ""}>
${body}
</main>
${siteFooter(meta.url)}
</body>
</html>
`
}

function getHex(lab: Lab, channel: Channel): { href: string; label: string; where: string } {
  if ("stable" in channel) {
    return { href: withBase("/"), label: "Get Hex", where: `In Hex ${escape(channel.stable)} and later.` }
  }
  const [first, ...rest] = lab.oses
  const others = rest.map((os) => `<a href="${DEV_DOWNLOADS[os]}">${OS_NAMES[os]}</a>`)
  return {
    href: DEV_DOWNLOADS[first],
    label: `Get Hex Dev for ${OS_NAMES[first]}`,
    where: `In the Dev build, not yet in a stable release.${others.length ? ` Dev build for ${others.join(" or ")}.` : ""}`,
  }
}

// The deep link opens Settings › Labs on the lab's card. Only the Mac app
// registers hex://, so labs Mac doesn't have offer the command alone.
export function renderLab(lab: Lab, channel: Channel, origin: string): string {
  const description = `${sentence(lab.summary)} A Hex Labs feature for ${osList(lab.oses)}.`
  const get = getHex(lab, channel)
  const mac = lab.oses.includes("macos")
  const open = mac ? `<a class="button button--primary" href="hex://labs/${escape(lab.id)}">Open in Hex</a>` : ""
  const getClass = mac ? "button--secondary" : "button--primary"
  const first = mac ? "No Hex yet? Get it first, then come back and press Open in Hex." : `Turn it on in Settings › Labs.`
  const body = `<p class="eyebrow">Hex Labs · ${escape(lab.groupTitle)} · ${escape(osList(lab.oses))}</p>
<h1>${escape(lab.title)}</h1>
<p class="summary">${escape(sentence(lab.summary))}</p>
<div class="actions">${open}<a class="button ${getClass}" href="${get.href}">${escape(get.label)}</a></div>
<p class="note">${get.where}</p>
<p class="note">${first} Or run <code>hex labs on ${escape(lab.id)}</code>.</p>
<section class="about">
<p>Labs are features we're trying out, each off until you turn it on in Settings › Labs.</p>
<p><a href="${INDEX_PATH}">Browse Labs</a></p>
</section>`
  return shell(
    origin,
    {
      title: `${lab.title} · Hex Labs`,
      description,
      url: pagePath(lab),
      image: cardPath(lab),
      imageAlt: `Hex Labs: ${lab.title}. ${cardLine(lab.summary)}`,
    },
    body,
    // (The page ends at its last line, 36 px above the footer's links, as the home page does.)
    { style: "main { padding-bottom: 0; }\n" },
  )
}

export function renderIndex(labs: Lab[], origin: string): string {
  const items = newestFirst(labs)
    .map(
      (lab) =>
        `<li><a href="${pagePath(lab)}"><span class="title">${escape(lab.title)}</span><span class="line">${escape(sentence(lab.summary))}</span><span class="meta">${escape(lab.groupTitle)} · ${escape(osList(lab.oses))}</span></a></li>`,
    )
    .join("\n")
  const body = `<h1>Hex Labs</h1>
<p class="index-intro">Features we're trying out, newest first. Each is off until you turn it on in Settings › Labs.</p>
<p class="index-intro">This is a selection. For the full list on your device, open Settings › Labs.</p>
<ol>
${items}
</ol>`
  return shell(
    origin,
    {
      title: "Hex Labs",
      description: "Features Hex is trying out, each off until you turn it on in Settings › Labs.",
      url: INDEX_PATH,
      image: INDEX_CARD_PATH,
      imageAlt: "Hex Labs: features Hex is trying out.",
    },
    body,
  )
}
