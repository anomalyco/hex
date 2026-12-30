// Every page the site builds carries the landing page's header and the one
// shared footer (src/nav.ts, src/footer.ts), exactly once each. The page
// writers hand back their HTML, so this covers the home page, the comparison
// and platform pages, the Labs pages, the changelog, MCP, and the phone pages
// without a build.
import { expect, test } from "bun:test"
import { readdirSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { CHANGELOG_PATH, releasesFrom, renderChangelog } from "./src/changelog"
import { COMPARISONS, renderComparison } from "./src/compare"
import { siteFooter } from "./src/footer"
import { TONES } from "./src/tones"
import { ANDROID_PATH, IPHONE_PATH, PRIVACY_PATH, renderAndroid, renderIphone, renderPrivacy } from "./src/iphone"
import { INDEX_PATH, type Lab, renderIndex, renderLab, pagePath } from "./src/labs"
import { LINUX_PATH, renderLinux } from "./src/linux"
import { MAC_PATH, renderMac } from "./src/mac"
import { renderMcp } from "./src/mcp"
import { finishAnnotate } from "./src/annotate-page"
import { finishMeetings } from "./src/meetings-page"
import { ANOMALY_NAV } from "./src/nav"
import { render } from "./src/prerender"
import { renderWindows, WINDOWS_PATH } from "./src/windows"
import catalog from "./src/labs.json"

const ORIGIN = "https://anoma.ly/hex"
const root = import.meta.dirname
const labs = catalog.labs as Lab[]
const notes = join(root, "..", "docs/releases")
const releases = releasesFrom(readdirSync(notes).map((name) => ({ name, text: readFileSync(join(notes, name), "utf8") })))
const INSTALL = { command: "sh", deb: "hex.deb", rpm: "hex.rpm", nix: "nix", aur: "hex-bin" }
const read = (path: string) => readFileSync(join(root, path), "utf8")

// Path → the page's HTML. The home page's header and CSS link are in its
// index.html around the React root, so it is checked against that file.
const STATIC: [string, string][] = [
  ...COMPARISONS.map((comparison): [string, string] => [comparison.path, renderComparison(comparison, ORIGIN)]),
  [MAC_PATH, renderMac(ORIGIN, { dmg: "hex.dmg", homebrew: "brew install hex" })],
  [WINDOWS_PATH, renderWindows(ORIGIN, { x64: "hex-setup.exe", arm64: "hex-arm64.exe", command: "install.ps1" })],
  [LINUX_PATH, renderLinux(ORIGIN, INSTALL)],
  [CHANGELOG_PATH, renderChangelog(releases, ORIGIN)],
  ["/hex/mcp", renderMcp(ORIGIN)],
  [IPHONE_PATH, renderIphone(ORIGIN)],
  [ANDROID_PATH, renderAndroid(ORIGIN)],
  [PRIVACY_PATH, renderPrivacy(ORIGIN)],
  [INDEX_PATH, renderIndex(labs, ORIGIN)],
  [pagePath(labs[0]), renderLab(labs[0], { dev: true }, ORIGIN)],
]
const HOME = render()
// The showcase's own header is the Meetings page's (another agent's); only its
// footer is this repository's one.
const MEETINGS = finishMeetings(read("./public/meetings/index.html"), ORIGIN)
const ANNOTATE = finishAnnotate(read("./public/annotate/index.html"), ORIGIN)
// The kit's script, then the script of the logo's menu (a right-click on the lockup copies the brand's files as SVG).
const KIT_SCRIPTS = '<script src="/hex/brand/anomaly-nav/anomaly-nav.js" defer></script>\n<script src="/hex/brand/anomaly-nav/anomaly-brand-menu.js" defer data-manifest="brand-menu-hex.json"></script>'

test("every generated page carries the shared header and footer exactly once", () => {
  for (const [path, html] of STATIC) {
    expect({ path, nav: html.split(ANOMALY_NAV).length - 1 }).toEqual({ path, nav: 1 })
    expect({ path, github: html.split('class="anomaly-github"').length - 1 }).toEqual({ path, github: 1 })
    expect({ path, footer: html.split(siteFooter(path)).length - 1 }).toEqual({ path, footer: 1 })
    expect({ path, crumb: html.includes('class="crumb"') }).toEqual({ path, crumb: false })
    // The footer marks the page you are on, when it lists it.
    if (path === MAC_PATH) expect(html).toContain('<a href="/hex/mac" aria-current="page">Mac</a>')
    if (path === CHANGELOG_PATH) expect(html).toContain('<a href="/hex/changelog" aria-current="page">Changelog</a>')
    // The privacy policy is linked from every page, on the footer's copyright line, and marked on its own page.
    expect({ path, privacy: html.split(`All rights reserved. · <a href="/hex/privacy"${path === PRIVACY_PATH ? ' aria-current="page"' : ""}>Privacy</a>`).length - 1 }).toEqual({ path, privacy: 1 })
    // No page keeps a row of links the footer repeats: the phone pages have none, a lab keeps its way to every lab.
    if (path === IPHONE_PATH || path === ANDROID_PATH || path === PRIVACY_PATH) expect({ path, row: html.includes('<section class="about">') }).toEqual({ path, row: false })
    if (path.startsWith(`${INDEX_PATH}/`)) expect(html).toContain(`<p><a href="${INDEX_PATH}">Browse Labs</a></p>\n</section>`)
  }
  expect(HOME.split(ANOMALY_NAV).length - 1).toBe(1)
  expect(HOME.split(siteFooter()).length - 1).toBe(1)
  expect(HOME).not.toContain('aria-current="page">Changelog')
  // Its own link is the footer's first, and marked.
  expect(HOME).toContain('<a href="/hex/" aria-current="page">Hex</a>')
  expect(HOME).toContain('All rights reserved. · <a href="/hex/privacy">Privacy</a>')
  expect(MEETINGS.split('<nav class="anomaly-nav"').length - 1).toBe(1)
  expect(ANNOTATE.split('<nav class="anomaly-nav"').length - 1).toBe(1)
  // Hex has no Anomaly A, divider or product switcher: on every page the row starts with the lockup, and nothing of the three is left in the page.
  for (const [path, html] of [...STATIC, ["/hex/", HOME], ["/hex/meetings/", MEETINGS], ["/hex/annotate/", ANNOTATE]]) {
    for (const part of ["anomaly-nav-a", "anomaly-nav-mark", "anomaly-nav-bar", "anomaly-switcher"]) expect({ path, part, there: html.includes(part) }).toEqual({ path, part, there: false })
    expect({ path, lockupFirst: /<nav class="anomaly-nav" aria-label="Anomaly" data-anomaly-nav(?: data-avoid)? data-ground="soft"><span class="anomaly-nav-ground" aria-hidden="true">(?:<i><\/i>){5}<\/span><a class="anomaly-nav-home" href="\/hex\/"/.test(html) }).toEqual({ path, lockupFirst: true })
  }
  expect(MEETINGS.split('class="anomaly-github"').length - 1).toBe(1)
  expect(MEETINGS.split(siteFooter("/hex/meetings/")).length - 1).toBe(1)
  expect(MEETINGS).toContain('<a href="/hex/meetings/" aria-current="page">Meetings</a>')
  expect(ANNOTATE.split('class="anomaly-github"').length - 1).toBe(1)
  expect(ANNOTATE).toContain('<a href="/hex/annotate/" aria-current="page">Annotate</a>')
  // Three-tab switch, in order, on Dictation, Meetings and Annotate: one current tab, one Annotate link in the header.
  for (const [path, at, html, current] of [
    ["/hex/", "dictation", HOME, '<a aria-current="page">Dictation</a>'],
    ["/hex/meetings/", "meetings", MEETINGS, '<a href="/hex/meetings/" aria-current="page">Meetings</a>'],
    ["/hex/annotate/", "annotate", ANNOTATE, '<a href="/hex/annotate/" aria-current="page">Annotate</a>'],
  ] as const) {
    const start = html.indexOf('<nav class="install__os section-switch"')
    expect({ path, switch: start >= 0 }).toEqual({ path, switch: true })
    const nav = html.slice(start, html.indexOf("</nav>", start) + 6).replace(/\s+/g, " ")
    expect({ path, at: nav.includes(`data-at="${at}"`) }).toEqual({ path, at: true })
    if (path !== "/hex/") {
      expect(nav).toMatch(/<a href="\/hex\/"(?: aria-current="page")?>Dictation<\/a>/)
      expect(nav).toMatch(/<a href="\/hex\/meetings\/"(?: aria-current="page")?>Meetings<\/a>/)
      expect(nav).toMatch(/<a href="\/hex\/annotate\/"(?: aria-current="page")?>Annotate<\/a>/)
      expect(nav.match(/href="\/hex\/annotate\/"/g)?.length).toBe(1)
    } else {
      // The dev/test render has no Vite BASE_URL; the source names the same three pages under it.
      const app = read("./src/App.tsx")
      expect(app).toContain('<a href={import.meta.env.BASE_URL} aria-current="page">')
      expect(app).toContain("href={`${import.meta.env.BASE_URL}meetings/`}>Meetings</a>")
      expect(app).toContain("href={`${import.meta.env.BASE_URL}annotate/`}>Annotate</a>")
    }
    expect(nav.match(/aria-current="page"/g)?.length).toBe(1)
    expect(nav).toContain(current)
    // One Annotate link in the switch: the phone picker's trigger names the section too, not as a link.
    expect(nav.match(/>Annotate<\/a>/g)?.length).toBe(1)
  }
})

test("the header's and footer's stylesheets load once on every page", () => {
  for (const [path, html] of STATIC) {
    expect({ path, footerCss: html.split('<link rel="stylesheet" href="/hex/site-footer.css">').length - 1 }).toEqual({ path, footerCss: 1 })
    expect({ path, kit: html.split('<link rel="stylesheet" href="/hex/brand/anomaly-nav/anomaly-nav.css">').length - 1 }).toEqual({ path, kit: 1 })
    // The logo's menu: its script once, directly after the kit's script, with Hex's manifest.
    expect({ path, menu: html.split(KIT_SCRIPTS).length - 1 }).toEqual({ path, menu: 1 })
    expect({ path, menuScript: html.split("anomaly-brand-menu.js").length - 1 }).toEqual({ path, menuScript: 1 })
  }
  expect(MEETINGS.split('<link rel="stylesheet" href="/hex/site-footer.css">').length - 1).toBe(1)
  // The home page loads both from index.html, around the React root.
  expect(read("./index.html")).toContain('<link rel="stylesheet" href="%BASE_URL%site-footer.css" />')
  // The change between Dictation and Meetings: one stylesheet, linked by both, and both switches have the pill it slides.
  expect(read("./index.html")).toContain('<link rel="stylesheet" href="%BASE_URL%switch.css" />')
  expect(MEETINGS.split('<link rel="stylesheet" href="/hex/switch.css">').length - 1).toBe(1)
  expect(ANNOTATE.split('<link rel="stylesheet" href="/hex/switch.css">').length - 1).toBe(1)
  expect(HOME).toMatch(/<nav class="install__os section-switch" aria-label="Hex" data-at="dictation"[^>]*><i class="section-switch__pill" aria-hidden="true"><\/i>/)
  expect(MEETINGS).toMatch(/data-at="meetings" onkeydown="[^"]+">\n      <i class="section-switch__pill" aria-hidden="true"><\/i>/)
  expect(ANNOTATE).toMatch(/data-at="annotate" onkeydown="[^"]+">\n      <i class="section-switch__pill" aria-hidden="true"><\/i>/)
  expect(read("./public/switch.css")).toContain("@view-transition")
  // The white flash (Chrome 152 draws the old page's picture of a WebGPU canvas as opaque white): each page's stage is a part of its own in the change
  // in every phase, outside every media query, and its old picture is never shown. A rewrite of switch.css lost these rules once (10 December 2026).
  const change = read("./public/switch.css")
  expect(change).toMatch(/\nmain\.page:not\(#page\) > canvas\.stage,\nmain#page > #stage \{\n  view-transition-name: hex-stage;\n\}\n/)
  expect(change).toMatch(/\n::view-transition-old\(hex-stage\) \{\n  display: none;\n\}\n/)
  for (const name of ["hex-still-d", "hex-line-d", "hex-sub-d", "hex-more-d", "hex-still-m", "hex-line-m", "hex-sub-m", "hex-more-m", "hex-switch-pill", "anomaly-switch"]) {
    expect({ name, named: change.includes(`view-transition-name: ${name};`) }).toEqual({ name, named: true })
  }
  expect(MEETINGS).toContain('<div class="stage" id="stage"')
})

test("the shared header caps the marks and demo controls at one centered width", () => {
  expect(read("./index.html")).toContain('href="%BASE_URL%site-header.css"')
  for (const html of [MEETINGS, ANNOTATE, ...STATIC.map(([, html]) => html)]) {
    expect(html.split('href="/hex/site-header.css"').length - 1).toBe(1)
  }
  const css = read("./public/site-header.css")
  expect(css).toContain("--hex-nav-width: 1920px;")
  expect(css).toContain("--hex-nav-inset: max(0px, (100% - var(--hex-nav-width)) / 2);")
  expect(css).toMatch(/\.anomaly-nav\s*\{[^}]*margin-left: var\(--hex-nav-inset\)/)
  expect(css).toMatch(/\.anomaly-github,\s*\.header \.sound\s*\{[^}]*margin-right: var\(--hex-nav-inset\)/)
  expect(read("./public/annotate/shell.css")).toMatch(/#studio \.top\s*\{[^}]*max-width: var\(--hex-nav-width\)/)
})

test("the surfaces are one grey family on every page: the home page's tokens are the static pages'", () => {
  const css = read("./src/styles.css")
  for (const line of TONES.split("\n")) expect(css).toContain(`\n  ${line.trim()}\n`)
  // The static pages and the Meetings page's own section carry them; no surface is the warm text ink at an alpha.
  expect(renderMac(ORIGIN, { dmg: "hex.dmg", homebrew: "brew install hex" })).toContain("--surface: rgba(204, 221, 255, 0.0588);")
  expect(MEETINGS).toContain("--wash-faint: rgba(209, 221, 252, 0.0275);")
  for (const file of ["./src/styles.css", "./src/intent.ts", "./src/mcp.ts", "./src/labs.ts", "./src/meetings-page.ts", "./public/switch.css"]) {
    expect({ file, warm: /(background|border)[a-z-]*:[^;]*(242, 242, 239|#f2f2ef)/.test(read(file)) }).toEqual({ file, warm: false })
  }
  expect(read("./index.html")).toContain('<link rel="stylesheet" href="/brand/anomaly-nav/anomaly-nav.css" />')
})

test("the three main pages share one ground and dark theme: #070707, Annotate's stage and nav ground included", () => {
  // Dictation (src/styles.css, index.html) and Meetings (public/meetings/style.css) sit on #070707.
  expect(read("./index.html")).toMatch(/<meta name="theme-color" content="#070707"\s*\/?>/)
  expect(read("./src/styles.css")).toMatch(/background:\s*#070707;/)
  expect(read("./src/styles.css")).toMatch(/color-scheme:\s*only dark;/)
  expect(read("./public/meetings/style.css")).toMatch(/html\s*\{[^}]*background:\s*#070707;/)
  expect(MEETINGS).toMatch(/<meta name="color-scheme" content="dark"\s*\/?>/)
  // Annotate keeps its own guide footer and demo; its ground, theme metadata, nav ground and the #studio
  // gradient's outer stop match the other two pages, so the stage light fades to the same #070707.
  const annotate = read("./public/annotate/page.css")
  expect(annotate).toMatch(/:root\s*\{[^}]*--bg:\s*#070707;/)
  expect(annotate).toMatch(/:root\s*\{[^}]*color-scheme:\s*only dark;/)
  expect(annotate).toMatch(/#studio\s*\{[^}]*background:\s*radial-gradient\([^;]*#070707\s+100%\)/)
  expect(ANNOTATE).toMatch(/<meta name="theme-color" content="#070707"\s*\/?>/)
  expect(ANNOTATE).toMatch(/<meta name="color-scheme" content="dark"\s*\/?>/)
  expect(read("./public/annotate/shell.css")).toMatch(/--anomaly-ground:\s*#070707;/)
})

test("the logo's menu: every page loads its script after the kit's, and the lockup link says it has a menu", () => {
  expect(MEETINGS.split(KIT_SCRIPTS).length - 1).toBe(1)
  expect(MEETINGS.split("anomaly-brand-menu.js").length - 1).toBe(1)
  expect(ANNOTATE.split(KIT_SCRIPTS).length - 1).toBe(1)
  expect(ANNOTATE.split("anomaly-brand-menu.js").length - 1).toBe(1)
  // The home page makes both script elements after hydration: the kit's, then the menu's with its manifest set before it is added.
  expect(read("./src/main.tsx")).toMatch(/document\.head\.append\(navigation\)\n[^\n]*\nconst brandMenu = document\.createElement\("script"\)\nbrandMenu\.src = `\$\{import\.meta\.env\.BASE_URL\}brand\/anomaly-nav\/anomaly-brand-menu\.js`\nbrandMenu\.dataset\.manifest = "brand-menu-hex\.json"\ndocument\.head\.append\(brandMenu\)/)
  for (const html of [ANOMALY_NAV, MEETINGS, ANNOTATE]) expect(html.split('<a class="anomaly-nav-home" href="/hex/" aria-label="Hex home" aria-haspopup="menu"').length - 1).toBe(1)
  // The three files of the menu and the brand files its manifest names are in the site. Hex lists each ink as its own card: the logo and the
  // lockup in black, then in white; no wordmark and no Black / White card.
  const manifest = JSON.parse(read("./public/brand/anomaly-nav/brand-menu-hex.json")) as { ink: boolean; rows: { kind: string; ink: string; file: string }[] }
  expect(manifest.ink).toBe(false)
  expect(manifest.rows.map((row) => `${row.ink} ${row.kind}`)).toEqual(["black logo", "black lockup", "white logo", "white lockup"])
  for (const row of manifest.rows) expect(read(`./public/brand/${row.file.split("?")[0]}`)).toStartWith("<svg")
  for (const file of ["anomaly-brand-menu.js", "anomaly-brand-menu.css"]) expect(read(`./public/brand/anomaly-nav/${file}`).length).toBeGreaterThan(0)
})
