// The comparison pages, Hex for Mac, Windows, and Linux, and the crawlable half of Meetings:
// prerendered and complete, their questions word for word in their FAQPage,
// honest about platforms and limits, and linked from the landing page.
import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { COMPARISONS, GRANOLA, renderComparison, SUPERWHISPER, WISPR_FLOW } from "./src/compare"
import { nextComparison, siteFooter } from "./src/footer"
import { LINUX_PATH, renderLinux } from "./src/linux"
import { MAC_PATH, renderMac } from "./src/mac"
import { renderWindows, WINDOWS_PATH } from "./src/windows"
import { finishMeetings, MEETINGS_DESCRIPTION, MEETINGS_QUESTIONS, MEETINGS_TITLE } from "./src/meetings-page"
import { render } from "./src/prerender"
import worker from "./worker"

const ORIGIN = "https://anoma.ly/hex"
const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8")
const INSTALL = {
  command: "curl -fsSL https://anoma.ly/hex/install-linux.sh | sh",
  deb: "curl -fLo /tmp/hex.deb https://anoma.ly/hex/download/linux-x64-deb && sudo apt install /tmp/hex.deb",
  rpm: "curl -fLo /tmp/hex.rpm https://anoma.ly/hex/download/linux-x64-rpm && sudo dnf install /tmp/hex.rpm",
  nix: "nix profile add github:anomalyco/hex",
}
const WINDOWS_INSTALL = {
  x64: "https://anoma.ly/hex/download/windows-x64-setup",
  arm64: "https://anoma.ly/hex/download/windows-arm64-setup",
  command: 'powershell -ExecutionPolicy Bypass -Command "iwr https://anoma.ly/hex/install-windows.ps1 -OutFile install-windows.ps1; ./install-windows.ps1"',
}
const MAC_INSTALL = { dmg: "https://anoma.ly/hex/download/macos-arm64-dmg", homebrew: "brew install --cask anomalyco/tap/hex" }

const text = (markup: string) =>
  markup
    .replace(/<[^>]+>/g, " ")
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ")
    .replace(/\s+([,.)])/g, "$1")
    .trim()

type Graph = { "@graph": Array<Record<string, unknown>> }
function graphOf(page: string): Graph["@graph"] {
  const block = page.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)?.[1]
  return (JSON.parse(block as string) as Graph)["@graph"]
}

// Each structured question and answer is on the page, word for word.
function expectFaqVisible(page: string) {
  const faq = graphOf(page).find((node) => node["@type"] === "FAQPage") as { mainEntity: Array<{ name: string; acceptedAnswer: { text: string } }> }
  expect(faq.mainEntity.length).toBeGreaterThanOrEqual(4)
  const visible = text(page)
  for (const entry of faq.mainEntity) expect(visible).toContain(`${entry.name} ${entry.acceptedAnswer.text}`)
}

test("each comparison is prerendered with its canonical, social tags, and a card", () => {
  for (const comparison of COMPARISONS) {
    const page = renderComparison(comparison, ORIGIN)
    const url = `https://anoma.ly${comparison.path}`
    expect(page).toContain(`<link rel="canonical" href="${url}">`)
    expect(page).toContain(`<meta property="og:url" content="${url}">`)
    expect(page).toContain(`<meta property="og:image" content="${url}.png">`)
    expect(page).toContain('<meta name="twitter:card" content="summary_large_image">')
    // (The name is a link to the next comparison: the test below.)
    expect(text(page.match(/<h1 class="vs__title">.*?<\/h1>/s)?.[0] ?? "")).toBe(`Hex vs ${comparison.name}`)
    // Room for header art: none until a comparison sets it.
    expect(page).not.toContain("vs__art\"")
    expect(renderComparison({ ...comparison, art: { src: "/hex/vs.webp", alt: "Hex versus", width: 1440, height: 640 } }, ORIGIN)).toContain('<figure class="vs__art"><img src="/hex/vs.webp"')
    expect(page.match(/<h1[ >]/g)).toHaveLength(1)
    expect(comparison.description.length).toBeLessThanOrEqual(200)
    expect(comparison.title.length).toBeLessThanOrEqual(65)
    expect(page).toContain(`When ${comparison.name} may fit better`)
    // The other side is sourced and dated.
    for (const [, href] of comparison.sources) expect(page).toContain(`href="${href}"`)
    expect(page).toContain("read on November 28, 2026")
    expectFaqVisible(page)
    expect(graphOf(page).map((node) => node["@type"])).toEqual(["WebPage", "SoftwareApplication", "FAQPage", "BreadcrumbList"])
  }
})

test("the comparisons state the facts each side's pages state", () => {
  const wispr = text(renderComparison(WISPR_FLOW, ORIGIN))
  for (const fact of ["Transcription needs an internet connection", "$15 a month", "Notetaker", "Remote server for Notetaker meetings", "Not supported", "Intel Mac"]) {
    expect(wispr).toContain(fact)
  }
  const superwhisper = text(renderComparison(SUPERWHISPER, ORIGIN))
  for (const fact of ["$8.49 a month", "$249.99 once", "Wayland only", "macOS 14", "Parakeet Free Pro", "x86_64 and ARM64"]) {
    expect(superwhisper).toContain(fact)
  }
  // Superwhisper ships on Linux and has a CLI and MCP on the Mac; the page must not say otherwise.
  expect(superwhisper).not.toMatch(/Superwhisper[^.]*(no Linux|not on Linux|Mac and iOS only)/)
  const granola = text(renderComparison(GRANOLA, ORIGIN))
  for (const fact of ["Transcription needs a live connection", "30 days of meeting history", "$14", "$35", "AWS in the US", "each speaker named", "Apple Watch"]) {
    expect(granola).toContain(fact)
  }
  // Both record without a bot; the page must not claim Granola joins the call.
  expect(granola).not.toMatch(/Granola (joins|sends a bot|uses a bot)/)
  for (const page of [wispr, superwhisper, granola]) {
    // (The footer names each platform's page.)
    for (const platform of ["Mac", "Windows", "Linux"]) expect(page).toContain(platform)
    expect(page).not.toContain("—")
  }
})

test("the Linux page offers this release's commands and every desktop's path", () => {
  const page = renderLinux(ORIGIN, INSTALL)
  expect(page).toContain('<link rel="canonical" href="https://anoma.ly/hex/linux">')
  expect(page).toContain("<title>Hex for Linux: offline voice dictation for X11 and Wayland</title>")
  for (const command of Object.values(INSTALL)) expect(page).toContain(command.replaceAll("&", "&#38;"))
  expect(page).not.toContain("yay -S hex-bin")
  expect(renderLinux(ORIGIN, { ...INSTALL, aur: "yay -S hex-bin" })).toContain("yay -S hex-bin")
  for (const phrase of ["anomaly.hex:dictation", "dbus-update-activation-environment", "wtype", "RemoteDesktop portal", "GlobalShortcuts portal", "Ctrl+Alt+Space", "AVX2", "glibc 2.36", "PipeWire", "Vulkan"]) {
    expect(page).toContain(phrase)
  }
  // Copy buttons stay hidden until the page's one script shows them; the nav's
  // A is the page's other button and is always visible.
  const buttons = (page.match(/<button [^>]*>/g) ?? []).filter((button) => !button.includes('class="anomaly-nav-a"'))
  expect(buttons).toHaveLength(4)
  for (const button of buttons) expect(button).toMatch(/ hidden>$/)
  expect(page.match(/<script>/g)).toHaveLength(1)
  expectFaqVisible(page)
})

test("the Windows page offers this release's installers and command, and every Windows path", () => {
  const page = renderWindows(ORIGIN, WINDOWS_INSTALL)
  expect(page).toContain('<link rel="canonical" href="https://anoma.ly/hex/windows">')
  expect(page).toContain("<title>Hex for Windows: offline voice dictation for Windows 10 and 11</title>")
  expect(page).toContain(`href="${WINDOWS_INSTALL.x64}"`)
  expect(page).toContain(`href="${WINDOWS_INSTALL.arm64}"`)
  expect(page).toContain(WINDOWS_INSTALL.command.replaceAll('"', "&#34;"))
  for (const phrase of ["left Alt", "Ctrl+Alt+V", "Vulkan 1.2", "AVX2", "ARM64", "WASAPI loopback", "/hex/labs/opencode-in-wsl", "SmartScreen", "hex mcp", "%APPDATA%\\hex"]) {
    expect(page).toContain(phrase)
  }
  // The download links work without scripts; only the copy button waits for one.
  const buttons = (page.match(/<button [^>]*>/g) ?? []).filter((button) => !button.includes('class="anomaly-nav-a"'))
  expect(buttons).toHaveLength(1)
  for (const button of buttons) expect(button).toMatch(/ hidden>$/)
  expect(page.match(/<script>/g)).toHaveLength(1)
  expect(page.match(/<h1[ >]/g)).toHaveLength(1)
  expectFaqVisible(page)
})

test("the Mac page offers this release's DMG and Homebrew, and the Mac's models and meetings", () => {
  const page = renderMac(ORIGIN, MAC_INSTALL)
  expect(page).toContain('<link rel="canonical" href="https://anoma.ly/hex/mac">')
  expect(page).toContain("<title>Hex for Mac: offline voice dictation and meeting recorder</title>")
  expect(page).toContain(`href="${MAC_INSTALL.dmg}"`)
  expect(page).toContain(MAC_INSTALL.homebrew)
  for (const phrase of ["Apple silicon", "macOS 15", "Parakeet", "Whisper", "Apple Speech", "GGUF", "Core Audio process tap", "ScreenCaptureKit", "Annotate", "/hex/iphone", "Option-Shift-V", "hex mcp"]) {
    expect(page).toContain(phrase)
  }
  const buttons = (page.match(/<button [^>]*>/g) ?? []).filter((button) => !button.includes('class="anomaly-nav-a"'))
  expect(buttons).toHaveLength(1)
  expect(page.match(/<h1[ >]/g)).toHaveLength(1)
  expectFaqVisible(page)
})

test("the Meetings build adds the crawlable section, title, and FAQ to the showcase", () => {
  const html = finishMeetings(read("./public/meetings/index.html"), ORIGIN)
  expect(html).toContain(`<title>${MEETINGS_TITLE}</title>`)
  expect(html).toContain(`<meta name="description" content="${MEETINGS_DESCRIPTION}">`)
  expect(html.match(/<title>/g)).toHaveLength(1)
  expect(html.match(/<meta name="description"/g)).toHaveLength(1)
  expect(html.indexOf('<section class="mx"')).toBeLessThan(html.indexOf('<footer class="site-footer">'))
  for (const phrase of ["How Hex records a meeting", "WASAPI loopback", "PipeWire", "Core Audio process tap", "hex meetings show latest --md", "hex mcp"]) {
    expect(html).toContain(phrase)
  }
  expect(MEETINGS_QUESTIONS.length).toBe(5)
  expectFaqVisible(html)
  expect(() => finishMeetings("<html><head></head><body></body></html>", ORIGIN)).toThrow()
})

test("the other product's name in each comparison's headline links to the next comparison, and the last to the first", () => {
  const order = [...siteFooter().matchAll(/<a href="(\/hex\/vs-[a-z-]+)">(Hex vs [^<]+)<\/a>/g)].map((m) => ({ href: m[1], label: m[2] }))
  // The cycle is the footer's list, and every comparison page is in it.
  expect(order.map((entry) => entry.href)).toEqual(COMPARISONS.map((comparison) => comparison.path))
  COMPARISONS.forEach((comparison, i) => {
    const next = order[(i + 1) % order.length]
    expect(nextComparison(comparison.path)).toEqual(next)
    const h1 = renderComparison(comparison, ORIGIN).match(/<h1[^>]*>(.*?)<\/h1>/s)?.[1] ?? ""
    expect(h1).toBe(
      `Hex <span class="vs__vs">vs</span> <a class="vs__next" href="${next.href}" title="Next comparison: ${next.label}" aria-label="${comparison.name}. Next comparison: ${next.label}">${comparison.name}</a>`,
    )
  })
  expect(order.length).toBe(3)
  expect(nextComparison("/hex/vs-granola")?.href).toBe("/hex/vs-wispr-flow")
  expect(nextComparison("/hex/mac")).toBeUndefined()
})

const PAGES = ["/hex/mac", "/hex/windows", "/hex/linux", "/hex/vs-wispr-flow", "/hex/vs-superwhisper", "/hex/vs-granola"]

test("the landing page's footer and the agent files link every new page", () => {
  const footer = render().slice(render().indexOf("<footer"))
  for (const href of PAGES) expect(footer).toContain(`href="${href}"`)
  const sitemap = read("./public/sitemap.xml")
  for (const path of [...PAGES, "/hex/meetings/"]) expect(sitemap).toContain(`<loc>__ORIGIN__${path.slice("/hex".length)}</loc>`)
  for (const file of ["./public/llms.txt", "./public/llms-full.txt"]) {
    const body = read(file)
    for (const page of PAGES) expect(body).toContain(`https://anoma.ly${page}`)
  }
  // Every page links every other, and the home page, from the shared footer and
  // nowhere else: the row of links each page had above it is gone.
  for (const page of [...COMPARISONS.map((comparison) => renderComparison(comparison, ORIGIN)), renderLinux(ORIGIN, INSTALL), renderWindows(ORIGIN, WINDOWS_INSTALL), renderMac(ORIGIN, MAC_INSTALL)]) {
    expect(page).not.toContain('<section class="about">')
    const foot = page.slice(page.indexOf("<footer"))
    for (const href of ["/hex/", "/hex/meetings/", "/hex/mcp", ...PAGES]) expect(foot).toContain(`<a href="${href}"`)
  }
  expect(read("./scripts/build.ts")).toContain("scripts/pages.ts")
  expect([MAC_PATH, WINDOWS_PATH, LINUX_PATH]).toEqual(["/hex/mac", "/hex/windows", "/hex/linux"])
})

test("every page draws Hex's real mark: the Hex lockup from the nav kit, with no Anomaly A, divider or product switcher", () => {
  const gone = ['class="anomaly-nav-a"', 'class="anomaly-nav-mark"', 'class="anomaly-nav-bar"', 'class="anomaly-switcher"', 'popovertarget="anomaly-switcher"', 'aria-controls="anomaly-switcher"']
  // The tab icon is the kit's Hex logo, dark ink for a light tab strip and
  // light ink for a dark one.
  const favicon = read("./public/favicon.svg")
  expect(favicon).toContain("@media (prefers-color-scheme: dark)")
  expect(favicon).toContain('fill="#0a0a0a"')
  expect(favicon).toContain('fill="#fafafa"')
  expect(favicon).toContain("M32.000000000,1.750000000")
  const nav = read("./src/nav.ts")
  for (const part of gone) expect({ part, nav: nav.includes(part) }).toEqual({ part, nav: false })
  for (const file of ["./src/nav.ts", "./src/labs.ts", "./public/meetings/index.html", "./public/annotate/index.html"]) {
    expect(read(file)).toContain("M32.000000000,1.750000000")
    expect(read(file)).not.toContain("M26.3 69.5")
  }
  expect(nav).toContain('data-anomaly-nav data-avoid data-ground="soft"><span class="anomaly-nav-ground" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></span><a class="anomaly-nav-home" href="${BASE_PATH}/" aria-label="Hex home" aria-haspopup="menu" style="--slot:2.5747">')
  expect(nav).toContain('<span class="anomaly-nav-lockup" style="--x:0.0;--y:-0.1231;--w:2.5747;--h:1.25" aria-hidden="true"><svg viewBox="0 0 205.93 100"')
  expect(read("./src/App.tsx")).toContain("ANOMALY_NAV")
  for (const page of [...COMPARISONS.map((comparison) => renderComparison(comparison, ORIGIN)), renderLinux(ORIGIN, INSTALL), renderWindows(ORIGIN, WINDOWS_INSTALL), renderMac(ORIGIN, MAC_INSTALL)]) {
    for (const part of gone) expect({ part, page: page.includes(part) }).toEqual({ part, page: false })
    expect(page).toContain('<span class="anomaly-nav-lockup" style="--x:0.0;--y:-0.1231;--w:2.5747;--h:1.25" aria-hidden="true"><svg viewBox="0 0 205.93 100"')
    expect(page).toContain('<link rel="icon" type="image/svg+xml" href="/hex/favicon.svg?v=20261215concentric" media="(prefers-color-scheme: light)">')
  }
})

test("the new pages are noindex on dev.anoma.ly", async () => {
  const env = {
    ASSETS: { fetch: () => Promise.resolve(new Response("<!doctype html>", { status: 200 })) },
    FILES: { get: () => Promise.resolve(null), head: () => Promise.resolve(null) },
    CANONICAL_HOST: "dev.anoma.ly",
  } as unknown as Parameters<typeof worker.fetch>[1]
  for (const path of [...PAGES, "/hex/meetings/"]) {
    const response = await worker.fetch(new Request(`https://dev.anoma.ly${path}`), env)
    expect(response.status).toBe(200)
    expect(response.headers.get("X-Robots-Tag")).toBe("noindex, nofollow")
  }
})
