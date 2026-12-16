// bun run generate:og-annotate. Use the real heading, pencil and mascot.
// Serve only these checked-in assets, with an inert origin and no network.
// Optional lossless packing pass, from site/:
// uv run --with pyoxipng==9.1.1 python -c 'import oxipng as p; p.optimize("public/annotate/og-annotate.png", level=4, deflate=p.Deflaters.zopfli(8))'
import { chromium } from "playwright"
import { $ } from "bun"
import { fileURLToPath } from "node:url"

const css = `/* Same type, ink, and graphite as the live page. A flat stock avoids
   banding in the background once the preview is indexed. */
html, body, #studio { width: 1200px; height: 630px; overflow: hidden; }
#studio { background: #0d0d0e; --type: 132px; --measure: 1044px; --figure: 402px; display: block; }
#tools, #studio .links, .site-footer, .mx, .download-row { display: none; }
#studio .top { width: var(--measure); height: 150px; }
.mark { font-size: 32px; margin-left: -6px; }
.mark svg:not([width]) { width: 50px; height: 50px; margin-right: 8px; }
.section { font-size: 29px; }
.section::before { margin-inline: 22px; }
#work { position: static; padding: 0; }
#page { display: block; }
.intro { padding-top: 20px; }
.blurb { margin-top: 55px; font-size: 30px; letter-spacing: -.033em; }
.blurb button { max-width: 488px; white-space: pre-line; color: #cfced0; }
#art { position: absolute; top: 111px; left: 725px; width: 404px; }`
const caption = "Draw as you talk.\nWatch this page change."
const dir = new URL("../../public/annotate/", import.meta.url)
const browser = await chromium.launch({ headless: true, args: ["--mute-audio"], executablePath: process.env.CHROMIUM_PATH })
try {
  const page = await browser.newPage({
    viewport: { width: 1200, height: 630 },
    deviceScaleFactor: 1,
    reducedMotion: "reduce",
  })
  const root = "https://hex.invalid/"
  await page.route("**/*", async route => {
    const url = new URL(route.request().url())
    if (url.origin + "/" !== root) return route.abort()
    const file = url.pathname === "/" ? "index.html" : url.pathname.slice(1)
    const source = Bun.file(new URL(file, dir))
    if (!await source.exists()) return route.fulfill({ status: 404 })
    if (file !== "index.html") return route.fulfill({ path: fileURLToPath(new URL(file, dir)) })
    const html = (await source.text()).replace("</head>", `<style>${css}</style></head>`)
    await route.fulfill({ body: html, contentType: "text/html" })
  })
  await page.goto(root)
  await page.evaluate(async text => {
    document.querySelector(".blurb .rough")!.textContent = text
    await document.fonts.ready
  }, caption)
  await page.waitForFunction(() => {
    const ink = document.querySelector<HTMLCanvasElement>("#scrawl")
    const face = document.querySelector<HTMLCanvasElement>("#portrait")
    return ink?.style.width && face && face.getContext("2d")!.getImageData(face.width / 2, face.height / 2, 1, 1).data[3]
  })
  const png = await page.screenshot({ animations: "disabled" })
  const out = fileURLToPath(new URL("og-annotate.png", dir))
  await $`magick png:- -strip +dither -colors 56 -define png:compression-level=9 PNG8:${out} < ${png}`
} finally {
  await browser.close()
}
