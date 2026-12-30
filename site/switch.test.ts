// The phone section picker: below 400 px, or when enlarged text leaves the three tabs too little room on the header
// row, the shared switch becomes a trigger naming the current section, with the same three links in a popover
// (public/switch.css, public/switch.js). Without scripts, or when the tabs fit, the switch is still the three tabs.
// The browser checks live outside this suite.
import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { finishAnnotate } from "./src/annotate-page"
import { finishMeetings } from "./src/meetings-page"
import { render } from "./src/prerender"

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8")
const ORIGIN = "https://anoma.ly/hex"
const MEETINGS = finishMeetings(read("./public/meetings/index.html"), ORIGIN)
const ANNOTATE = finishAnnotate(read("./public/annotate/index.html"), ORIGIN)
const css = read("./public/switch.css")
const js = read("./public/switch.js")
const PAGES = [
  { label: "Dictation", html: render(), links: false },
  { label: "Meetings", html: MEETINGS, links: true },
  { label: "Annotate", html: ANNOTATE, links: true },
] as const

const attrs = (tag: string) => Object.fromEntries([...tag.matchAll(/([\w-]+)="([^"]*)"/g)].map((match) => [match[1], match[2]]))

test("all three pages render the picker: trigger names the current section, the menu holds the same three real links", () => {
  for (const page of PAGES) {
    const html = page.html
    const start = html.indexOf('<nav class="install__os section-switch"')
    const nav = html.slice(start, html.indexOf("</nav>", start))
    expect(start).toBeGreaterThanOrEqual(0)
    // One trigger button: it opens the menu it controls and its name is the current section.
    const button = [...nav.matchAll(/<button\b[^>]*>/g)].map((match) => match[0]).find((tag) => tag.includes("section-switch__trigger"))
    expect(button).toBeDefined()
    const trigger = attrs(button!)
    expect(trigger.type).toBe("button")
    expect(trigger["aria-expanded"]).toBe("false")
    expect(trigger["aria-controls"]).toBe("section-switch-menu")
    expect(trigger["aria-label"]).toBe(`Section: ${page.label}`)
    expect(nav).toContain(`class="section-switch__current" aria-hidden="true">${page.label}</span>`)
    expect(nav).toContain('class="section-switch__chevron"')
    // One menu wrapper with the id the trigger controls; it is not hidden or inert in the markup (the script owns
    // inert while the picker is closed).
    expect(nav.split('id="section-switch-menu"').length - 1).toBe(1)
    const wrapper = nav.slice(nav.indexOf('id="section-switch-menu"')).match(/^[^>]*>/)?.[0] ?? ""
    expect(wrapper).not.toContain("inert")
    expect(wrapper).not.toContain("hidden")
    // The same three real links, in order, with exactly one marked as the current page.
    const menu = nav.slice(nav.indexOf('id="section-switch-menu"'))
    const links = [...menu.matchAll(/<a\b([^>]*)>([^<]+)<\/a>/g)].map((match) => ({ ...attrs(match[1]), text: match[2] }))
    expect(links.map((link) => link.text)).toEqual(["Dictation", "Meetings", "Annotate"])
    expect(links.filter((link) => link["aria-current"] === "page").map((link) => link.text)).toEqual([page.label])
    if (page.links) {
      expect(links.map((link) => link.href)).toEqual(["/hex/", "/hex/meetings/", "/hex/annotate/"])
    }
  }
  // Home renders under Vite, where BASE_URL is the /hex/ base: the source names the same three addresses.
  const app = read("./src/App.tsx")
  expect(app).toContain('aria-label="Section: Dictation"')
  expect(app).toMatch(/<a href=\{import\.meta\.env\.BASE_URL\} aria-current="page">/)
  expect(app).toContain("`${import.meta.env.BASE_URL}meetings/`}>Meetings</a>")
  expect(app).toContain("`${import.meta.env.BASE_URL}annotate/`}>Annotate</a>")
})

test("all three pages load the shared script blocking in the head; the picker is gated on scripts, the 400 px boundary and the text fit", () => {
  const inline = '<script src="/hex/switch.js"></script>'
  for (const [name, raw, built] of [["meetings", read("./public/meetings/index.html"), MEETINGS], ["annotate", read("./public/annotate/index.html"), ANNOTATE]] as const) {
    for (const html of [raw, built]) {
      expect({ name, count: html.split(inline).length - 1 }).toEqual({ name, count: 1 })
      const at = html.indexOf(inline)
      expect({ name, inHead: at > html.indexOf("<head>") && at < html.indexOf("</head>") && at < html.indexOf("<body") }).toEqual({ name, inHead: true })
      expect({ name, deferred: /<script[^>]*switch\.js[^>]*(?:defer|async)/.test(html) }).toEqual({ name, deferred: false })
    }
  }
  const home = read("./index.html")
  expect(home.split('<script src="%BASE_URL%switch.js"></script>').length - 1).toBe(1)
  expect(home.indexOf("%BASE_URL%switch.js")).toBeLessThan(home.indexOf("</head>"))
  // One shared plain script: no module imports, no dependencies. It sets the class the picker needs, then turns the
  // picker on below 400 px or on the header row when the text-fit check says the tabs no longer have room.
  expect(js).not.toMatch(/^\s*(?:import|export)\b/m)
  expect(js).toContain('html.classList.add("has-section-picker")')
  expect(js).toContain('matchMedia("(max-width: 399.98px)")')
  expect(js).toContain('matchMedia("(max-width: 40rem)")')
  expect(js).toContain('html.dataset.picker = "popover"')
  // No debug diagnostics ride along with the fit state.
  for (const debug of ["pickerReason", "pickerNeed", "pickerRoom", "data-picker-reason", "data-picker-need", "data-picker-room"]) expect(js).not.toContain(debug)
  // Fallback: before the picker rules nothing depends on the script's class; the trigger is hidden and the menu
  // wrapper is transparent, so the links stay the three tabs with scripts off or when the picker is off. The picker
  // rules themselves key on data-picker="popover", not on a fixed media query.
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "")
  const picker = rules.indexOf("html.has-section-picker")
  expect(picker).toBeGreaterThan(0)
  const base = rules.slice(0, picker)
  expect(base).not.toContain("has-section-picker")
  expect(base).toMatch(/\.section-switch__trigger \{\s*display: none;/)
  expect(base).toMatch(/\.section-switch__menu \{\s*display: contents;/)
  expect(rules).not.toContain("@media (max-width: 399.98px)")
  expect(rules.slice(picker)).toContain('html.has-section-picker[data-picker="popover"]')
})

test("the larger-text fit shares its tab measures with the stylesheet and re-checks on text, size and control changes", () => {
  // The stylesheet defines the tabs' measures beside the tab rules; the script reads those names to measure the tabs
  // at the current root text size without switching the picker off.
  for (const name of ["--sw-tab-font", "--sw-tab-gap", "--sw-tab-pad", "--sw-tab-frame", "--sw-tab-edge"]) {
    expect(css).toContain(`${name}:`)
    expect(js).toContain(`"${name}"`)
  }
  // Re-checked on root style/class changes, stylesheets added or removed after load, font loading, a root box
  // resize, the header-row media change and the shell phase (a demo's mute button or call).
  expect(js).toContain('attributeFilter: ["style", "class"]')
  expect(js).toContain('"STYLE"')
  expect(js).toContain('"LINK"')
  expect(js).toContain('"loadingdone"')
  expect(js).toContain("ResizeObserver")
  expect(js).toContain('headerRow.addEventListener("change", scheduleFit)')
  expect(js).toContain('attributeFilter: ["data-phase", "class"]')
})

test("links are followed without delay; Tab out, Escape, outside and history close it", () => {
  // A click on a link closes the popover at once and lets the browser navigate: no preventDefault around the link.
  const linkClick = js.slice(js.indexOf('menu.addEventListener("click"'), js.indexOf("focusout"))
  expect(linkClick).toContain("set(false, false, true)")
  expect(linkClick).not.toContain("preventDefault")
  // WebKit can move Tab or Shift+Tab to BODY with a null relatedTarget: after the browser moves focus, close only
  // if focus left the nav (in-menu Tab and trigger-to-link Tab keep it open). focusout still ignores a null
  // relatedTarget, which is also what a pointer blur on the trigger gives.
  const tab = js.slice(js.indexOf('event.key === "Tab" && open'), js.indexOf('event.key === "Tab" && open') + 260)
  expect(tab).toContain("setTimeout")
  expect(tab).toContain("!nav.contains(document.activeElement)")
  expect(tab).toContain("set(false)")
  const focusout = js.slice(js.indexOf('nav.addEventListener("focusout"'), js.indexOf('nav.addEventListener("focusout"') + 260)
  expect(focusout).toContain("relatedTarget")
  expect(focusout).toContain("next instanceof Node")
  expect(js).toContain('event.key === "Escape" && open')
  for (const hook of ['"pointerdown"', '"resize"', '"pageshow"', '"popstate"', 'getElementById("recorder")']) expect(js).toContain(hook)
})

test("the phone head size is shared by Dictation and Meetings and keeps the base size as its floor", () => {
  const styles = read("./src/styles.css")
  expect(css).toContain("--head-room: max(var(--head-base), var(--head-phone));")
  expect(css).toMatch(/--head-phone:\s*0px;/)
  expect(css).toMatch(/@media \(max-width: 40rem\)\s*\{\s*:root\s*\{[^}]*--head-phone:\s*clamp\([^;]*350px\);/)
  expect(styles).toMatch(/--head-box:[^;]*var\(--head-room\)/)
  expect(css).toMatch(/--bean:[^;]*var\(--head-room\)/)
  expect(css).toMatch(/html #page > \.hero::before\s*\{[^}]*max-height:[^;]*var\(--head-room\) - var\(--head-base\)/)
})

test("the phone Meetings head shifts down within the spacer, tapering to zero when space is tight", () => {
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "")
  const base = rules.indexOf("html #page > .hero::before")
  const phone = rules.indexOf("@media (max-width: 30rem)", base)
  expect(phone).toBeGreaterThan(base)
  expect(rules.slice(0, phone)).not.toMatch(/--meet-head-shift|\.hero::after/)
  const phones = rules.slice(phone)
  expect(phones).toMatch(/html main#page\.page\s*\{[^}]*--meet-head-shift:\s*50px;/)
  expect(phones).toMatch(/html #page > \.hero::after\s*\{(?=[^}]*max-height:\s*var\(--meet-head-shift\);)(?=[^}]*order:\s*-1;)[^}]*\}/)
  expect(phones).toMatch(/html #page > \.hero::before\s*\{[^}]*max-height:[^;]*- var\(--meet-head-shift\)\);/)
})
