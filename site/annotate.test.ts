// The Hex Annotate launch page at /hex/annotate/: a standalone page (the
// FRICTION film and its live ending) plus the crawlable section the build adds
// (src/annotate-page.ts). It must load only files it ships, carry no session
// ids or private strings, fit Workers static assets, download the real Hex
// outside the chaos, and live at its trailing-slash address so its relative
// paths resolve.
import { expect, test } from "bun:test"
import { readFileSync, statSync } from "node:fs"
import { join } from "node:path"
import { ANNOTATE_CARD, ANNOTATE_CAPTIONS, ANNOTATE_FILM, ANNOTATE_POSTER, annotateHead, runtimeFiles, stripHead } from "./scripts/annotate/bundle"
import { ANNOTATE_DESCRIPTION, ANNOTATE_QUESTIONS, ANNOTATE_TITLE, annotateJsonLd, finishAnnotate } from "./src/annotate-page"
import { ANNOTATE_PATH } from "./src/base"
import worker from "./worker"

const dir = new URL("./public/annotate/", import.meta.url).pathname
const html = readFileSync(join(dir, "index.html"), "utf8")
const chaos = readFileSync(join(dir, "chaos.js"), "utf8")
const env = () => ({ CANONICAL_HOST: "anoma.ly" }) as unknown as Parameters<typeof worker.fetch>[1]

test("the page names only files it ships, film and voice clips included", () => {
  const bundle = runtimeFiles(dir)
  expect(bundle.missing).toEqual([])
  for (const file of [ANNOTATE_FILM, ANNOTATE_POSTER, ANNOTATE_CAPTIONS, "chaos.js", "chaos.css", "chaos-audio.js", "chaos-audio/clips.json"]) {
    expect(bundle.files).toContain(file)
  }
  const clips = JSON.parse(readFileSync(join(dir, "chaos-audio/clips.json"), "utf8")) as { id: string }[]
  expect(clips.length).toBe(16)
  for (const clip of clips) expect(bundle.files).toContain(`chaos-audio/${clip.id}.m4a`)
})

test("every shipped file is one the page loads, or its card", () => {
  const loaded = new Set([...runtimeFiles(dir).files, ANNOTATE_CARD])
  const shipped = [...new Bun.Glob("**/*").scanSync({ cwd: dir, dot: true })]
  expect(shipped.filter((file) => !loaded.has(file))).toEqual([])
})

test("files fit Workers static assets, and the film stays a fast load", () => {
  for (const file of new Bun.Glob("**/*").scanSync({ cwd: dir })) expect(statSync(join(dir, file)).size).toBeLessThan(25 * 1024 * 1024)
  expect(statSync(join(dir, ANNOTATE_FILM)).size).toBeLessThan(16 * 1024 * 1024)
})

test("the committed page carries no session id, private string, or social tags of its own", () => {
  expect(stripHead(html)).toBe(html)
  for (const file of new Bun.Glob("**/*.{html,js,css,json,vtt}").scanSync({ cwd: dir })) {
    const text = readFileSync(join(dir, file), "utf8")
    for (const secret of ["opencode-session", "ses_", "/Users/", "ts.net", "kitlangton"]) expect([file, secret, text.includes(secret)]).toEqual([file, secret, false])
  }
})

test("Download Hex is a real download outside the chaos", () => {
  expect(html).toContain('<a class="dl" id="dl" href="/hex/download/macos-arm64-dmg">')
  for (const target of ["/hex/download/windows-x64-setup", "/hex/download/windows-arm64-setup", "/hex/linux"]) expect(html).toContain(target)
  // No download attribute: the link follows the Worker's redirect to the installer.
  expect(html).not.toMatch(/id="dl"[^>]*\sdownload[\s=>]/)
  // The cart gag only runs while the chaos is on, and the receipt's button reuses the real link.
  expect(chaos).toContain("$('#dl').addEventListener('click', (e) => { if (!state.on) return;")
  expect(chaos).toContain("<a class=\"real\" href=\"${$('#dl').getAttribute('href')}\">Download Hex (for real)</a>")
})

test("the public page shows no artifact clutter; the wave picker waits for ?director=1", () => {
  for (const id of ['id="chips"', 'id="metrics"', 'id="vo"', 'id="stills"', 'id="files"', "receipt.json", "stems/", "hx-dir"]) expect(html).not.toContain(id)
  expect(chaos).toContain("if (DIRECTOR) (")
  // The page's real links, which Wave 11 morphs and Esc restores.
  for (const href of ['href="/hex/"', 'href="/hex/meetings/"', 'href="/hex/docs/transforms"', 'href="/hex/changelog"', 'href="https://github.com/anomalyco/hex"']) expect(html).toContain(href)
  expect(html).toContain('<link rel="stylesheet" href="chaos.css?v=4">')
})

test("the build writes the canonical address and the card for its origin", () => {
  const head = annotateHead("https://anoma.ly/hex")
  expect(head).toContain('<link rel="canonical" href="https://anoma.ly/hex/annotate/">')
  expect(head).toContain('<meta property="og:image" content="https://anoma.ly/hex/annotate/og-annotate.png">')
  expect(head).toContain('<meta name="twitter:card" content="summary_large_image">')
  expect(head).toContain('<meta property="og:title" content="Hex Annotate">')
  expect(stripHead(html.replace("</head>", head + "</head>"))).toBe(html)
})

test("the built page adds the crawlable section, title, and structured data", () => {
  const built = finishAnnotate(html, "https://anoma.ly/hex")
  expect(built).toContain(`<title>${ANNOTATE_TITLE}</title>`)
  expect(built).toContain(ANNOTATE_DESCRIPTION.slice(0, 40))
  expect(built.indexOf('<section class="mx"')).toBeLessThan(built.indexOf('<footer class="site-footer">'))
  for (const phrase of ["How Hex Annotate works", "Works with your agent", "Where it runs", "Questions", ".hexannotation", "summary.md", "contact-sheet.png", "annotation.json", "1.5 seconds", "Claude Code, Codex, and Pi", "hex annotate inspect"]) {
    expect(built).toContain(phrase)
  }
  const ld = annotateJsonLd("https://anoma.ly/hex").match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)?.[1]
  const graph = (JSON.parse(ld as string) as { "@graph": Array<Record<string, unknown>> })["@graph"]
  expect(graph.map((node) => node["@type"])).toEqual(["SoftwareApplication", "VideoObject", "FAQPage"])
  expect((graph[2] as { mainEntity: unknown[] }).mainEntity).toHaveLength(ANNOTATE_QUESTIONS.length)
})

test("/hex/annotate redirects to its trailing-slash address", async () => {
  expect(ANNOTATE_PATH).toBe("/hex/annotate")
  const response = await worker.fetch(new Request("https://anoma.ly/hex/annotate?x=1"), env())
  expect(response.status).toBe(301)
  expect(response.headers.get("Location")).toBe("https://anoma.ly/hex/annotate/?x=1")
})

test("the landing page links Annotate in the header, and every agent file and the sitemap name it", () => {
  const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8")
  expect(read("./src/App.tsx").match(/annotate\/`\}>\s*Annotate/g)?.length).toBe(1)
  expect(read("./public/sitemap.xml")).toContain("<loc>__ORIGIN__/annotate/</loc>")
  for (const file of ["./public/llms.txt", "./public/llms-full.txt", "./public/skill.md"]) expect(read(file)).toContain("https://anoma.ly/hex/annotate/")
  expect(read("./scripts/build.ts")).toContain("scripts/annotate/build.ts")
})
