// Renders the Hex Annotate launch page's Open Graph / Twitter card
// (public/annotate/og-annotate.png, 1200 × 630): the Hex mark, "Hex Annotate"
// with a wet red ink loop around Annotate, one line, and the capsule Hex shows
// while a rule sends a capture. It gives away nothing of the film or the live
// ending. Regenerate with `bun run generate:og-annotate`.
import { chromium } from "playwright"
import { readFileSync } from "node:fs"
import { fileURLToPath } from "node:url"

const font = readFileSync(new URL("../../node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2", import.meta.url)).toString("base64")

const mark = (size: number, stroke: string) => `<svg width="${size}" height="${size}" viewBox="0 0 36 36" fill="none" stroke="${stroke}" stroke-linejoin="round">
  <path stroke-width="2.4" d="M18 3.1 30.9 10.55v14.9L18 32.9 5.1 25.45v-14.9Z"/>
  <path stroke-width="2" d="M18 9.1 25.71 13.55v8.9L18 26.9l-7.71-4.45v-8.9Z"/>
  <path fill="${stroke}" stroke="none" d="m18 13.3 4.07 2.35v4.7L18 22.7l-4.07-2.35v-4.7Z"/>
</svg>`

// A loop drawn by hand: it overshoots where it started, like Annotate's ink.
const loop = `<svg class="loop" width="500" height="172" viewBox="0 0 500 172" fill="none">
  <path d="M40 72C68 32 152 18 254 18c122 0 216 26 220 68 4 44-100 68-242 68C104 154 22 134 22 94c0-26 28-48 76-60" stroke="#dc2626" stroke-width="7" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
<span class="badge">1</span>`

const html = `<!doctype html>
<style>
  @font-face { font-family: Inter; src: url(data:font/woff2;base64,${font}) format("woff2"); font-weight: 100 900; }
  html, body { margin: 0; width: 1200px; height: 630px; background: #070707; }
  body {
    display: flex; flex-direction: column; align-items: center; justify-content: center; box-sizing: border-box; padding-bottom: 4px;
    background: radial-gradient(ellipse 620px 360px at 600px 250px, rgba(255, 255, 255, 0.05), transparent 70%), #070707;
    color: #f3f3f0; font-family: Inter, sans-serif; font-feature-settings: "cv02", "cv03", "cv04", "cv11", "ss01";
    -webkit-font-smoothing: antialiased; text-align: center;
  }
  .mark { display: block; margin-bottom: 30px; }
  h1 { margin: 0; font-size: 96px; font-weight: 560; letter-spacing: -0.045em; line-height: 1; }
  h1 .ink { position: relative; display: inline-block; margin-left: 0.2em; }
  .loop { position: absolute; left: -52px; top: -40px; filter: drop-shadow(0 1.5px 2px rgba(220, 38, 38, 0.25)); }
  .badge {
    position: absolute; right: -66px; top: -30px; display: grid; place-items: center; width: 34px; height: 34px; border-radius: 50%;
    background: #dc2626; color: #fff; font-size: 19px; font-weight: 650; letter-spacing: 0; box-shadow: 0 0 0 3px #070707;
  }
  p { margin: 30px 0 0; color: #9b9da3; font-size: 32px; font-weight: 450; letter-spacing: -0.015em; line-height: 1.3; }
  .pill {
    display: flex; align-items: center; gap: 14px; margin-top: 50px; padding: 10px 10px 10px 18px; border-radius: 999px;
    background: linear-gradient(#1b1b1d, #141416); border: 1px solid rgba(255, 255, 255, 0.09);
    box-shadow: 0 1px 0 rgba(255, 255, 255, 0.06) inset, 0 18px 40px rgba(0, 0, 0, 0.55), 0 2px 6px rgba(0, 0, 0, 0.4);
    font-size: 23px; font-weight: 500; letter-spacing: -0.01em;
  }
  .pill svg { display: block; }
  .pill__state { color: #8d8f95; }
  .pill__state b { color: #ecece8; font-weight: 560; }
  .rule { padding: 3px 10px; border-radius: 8px; background: rgba(255, 255, 255, 0.07); color: #a9abb1; font-size: 18px; }
  .undo { margin-left: 4px; padding: 9px 20px; border-radius: 999px; background: #f3f3f0; color: #0b0b0c; font-weight: 560; }
</style>
<div class="mark">${mark(68, "#f3f3f0")}</div>
<h1>Hex <span class="ink">Annotate${loop}</span></h1>
<p>Circle it. Say it. Your coding agent gets it.</p>
<div class="pill">
  <svg width="24" height="24" viewBox="0 0 20 20"><circle cx="10" cy="10" r="8" stroke="rgba(255,255,255,0.14)" stroke-width="2.4" fill="none"/><circle cx="10" cy="10" r="8" stroke="#f3f3f0" stroke-width="2.4" fill="none" stroke-linecap="round" stroke-dasharray="50.3" stroke-dashoffset="18" transform="rotate(-90 10 10)"/></svg>
  <span class="pill__state">Sending to <b>hex-site</b></span>
  <span class="rule">Rule</span>
  <span class="undo">Undo</span>
</div>`

// CHROMIUM_PATH points at another Chromium when Playwright's own isn't downloaded.
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH })
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, deviceScaleFactor: 1 })
  await page.setContent(html)
  await page.evaluate(() => document.fonts.ready)
  await page.screenshot({ path: fileURLToPath(new URL("../../public/annotate/og-annotate.png", import.meta.url)) })
} finally {
  await browser.close()
}
