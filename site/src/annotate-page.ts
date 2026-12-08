// The crawlable half of /hex/annotate/. The launch page in public/annotate/ is
// a film and a live ending that plays dark patterns on the visitor, so the
// build (scripts/annotate/build.ts) adds this below it: how Annotate works,
// which agents read a capture, where it runs, and the questions, with a title,
// description, and structured data that say the same. Checked against the
// source: the shortcut (src/app_settings/hotkeys.rs), the 1.5 s send hold
// (src/capture_host/routing.rs), the package (docs/hex-annotation.md), and the
// agent tools behind Labs › Agent tools for captures (skills/hex-annotate).
import { withBase } from "./base"
import { faqPage, hexApp, MONO, type Question } from "./intent"
import { escape } from "./labs"

export const ANNOTATE_TITLE = "Hex Annotate: circle it, say it, send it to your coding agent"
export const ANNOTATE_DESCRIPTION =
  "Draw on your screen and talk. Hex Annotate records the marks, your voice, and your clicks, and sends the capture to OpenCode, Claude Code, Codex, or Pi. Local, free, and open source on Mac, Windows, and Linux."

const HOW: [label: string, value: string][] = [
  ["Shortcut", "Press <kbd>⌥⇧S</kbd> on a Mac, or <kbd>F9</kbd> on Windows and Linux, to start a capture, and hold it to draw. Change it in the Annotate tab."],
  ["Ink, voice, clicks", "Talk while you point. Hex records the screen, your voice, your clicks, and the red marks you draw, and transcribes the words on your computer."],
  ["Smart routing", "Hex picks the OpenCode session from what's in front: the page's URL, the project behind a <code>localhost</code> dev server, the desktop app, or the terminal's folder. Auto-send rules send a match without asking."],
  ["One bundle", "Each capture is a <code>.hexannotation</code> folder: <code>summary.md</code>, <code>contact-sheet.png</code>, keyframes in <code>frames/</code>, and <code>annotation.json</code> with every word, mark, and click."],
  ["Undo", "Before a rule sends a capture, an Undo ring drains on Hex's capsule for 1.5 seconds. Click Undo and nothing goes."],
  ["Local", "Captures stay on your computer, in a folder only you can read (<code>0700</code>, files <code>0600</code>, on macOS and Linux). Hex uploads nothing."],
]

const WHERE: [os: string, shortcut: string, notes: string][] = [
  ["macOS 15, Apple silicon", "⌥⇧S", "Asks once for Screen Recording and the microphone"],
  ["Windows 10 and 11", "F9", "x64 and ARM64. Captures stay machine-local in <code>%LOCALAPPDATA%\\hex\\annotations</code>"],
  ["Linux", "F9", "X11, and Wayland desktops with the screen-cast portal"],
]

export const ANNOTATE_QUESTIONS: Question[] = [
  {
    question: "Does Hex Annotate upload my screen?",
    answer: "No. Captures are written to a private folder on your computer, and Hex hands them only to the coding agent you run.",
  },
  {
    question: "Does it work with native desktop apps and localhost?",
    answer: "Yes. Annotate captures any screen or window, and routes by the app in front, the page's URL, or the project folder behind a localhost dev server.",
  },
  {
    question: "How does my agent read a capture?",
    answer: "OpenCode gets it in the session Hex picked. Any agent can read the folder, summary.md first. With Labs › Agent tools for captures on, hex annotate inspect, zoom, and frames look closer.",
  },
  {
    question: "Is Hex Annotate free and open source?",
    answer: `Yes. Annotate is part of Hex, free and open source under the MIT license, with no account. <a href="https://github.com/anomalyco/hex">The source is on GitHub</a>.`,
  },
]

// Scoped to .mx, on the page's black and Inter, at the home page's sheet width
// (the same spec sheet as src/meetings-page.ts).
const STYLE = `<style>
.mx { max-width: 42.5rem; margin: 0 auto; padding: clamp(3rem, 8vw, 5rem) 1.25rem 1rem; color: #f2f2ef; font-size: 16px; line-height: 1.55; }
.mx h2 { margin: 3.5rem 0 0; font-size: 1.25rem; font-weight: 620; letter-spacing: -0.015em; line-height: 1.2; }
.mx h2:first-child { margin-top: 0; }
.mx h3 { margin: 1.6rem 0 0.35rem; font-size: 1rem; font-weight: 600; letter-spacing: -0.01em; }
.mx p { margin: 0; color: #b4b5ba; text-wrap: pretty; }
.mx .mx__sub { margin-top: 0.5rem; color: #8a8b90; font-size: 0.9375rem; }
.mx a { color: inherit; text-decoration: underline; text-decoration-color: #4a4b50; text-underline-offset: 3px; }
.mx a:hover { text-decoration-color: currentColor; }
.mx a:focus-visible { outline: 2px solid #a9b9ff; outline-offset: 3px; }
.mx code { color: #d6d7db; font: 0.8125rem ${MONO}; }
.mx kbd { padding: 0.05rem 0.35rem; border: 1px solid #2a2b2f; border-radius: 0.3rem; background: #121214; color: #e6e6e3; font: 0.8125rem ${MONO}; }
.mx dl { margin: 1.25rem 0 0; border-bottom: 1px solid #1d1e21; }
.mx dl div { display: grid; grid-template-columns: 8.5rem minmax(0, 1fr); gap: 0 1rem; padding: 0.8rem 0; border-top: 1px solid #1d1e21; font-size: 0.9375rem; }
.mx dt { color: #f2f2ef; font-weight: 500; }
.mx dd { margin: 0; color: #b4b5ba; text-wrap: pretty; }
.mx table { width: 100%; margin: 1.25rem 0 0; border-bottom: 1px solid #1d1e21; border-collapse: collapse; }
.mx th, .mx td { padding: 0.8rem 1rem 0.8rem 0; border-top: 1px solid #1d1e21; font-size: 0.9375rem; text-align: left; vertical-align: top; }
.mx thead th { padding-top: 0; border-top: 0; color: #8a8b90; font-size: 0.8125rem; font-weight: 500; }
.mx tbody th { width: 11rem; color: #f2f2ef; font-weight: 500; }
.mx td { color: #b4b5ba; }
.mx td:last-child { padding-right: 0; }
.mx pre { margin: 1.25rem 0 0; overflow-x: auto; padding: 1rem 1.125rem; border: 1px solid rgba(242, 242, 239, 0.1); border-radius: 0.8rem; background: rgba(242, 242, 239, 0.025); color: #d6d7db; font: 0.8125rem/1.7 ${MONO}; }
.mx pre code { font: inherit; }
.mx pre span { color: #6f7075; }
.mx__agents { margin: 1.25rem 0 0; padding: 0; list-style: none; border-bottom: 1px solid #1d1e21; }
.mx__agents li { padding: 0.8rem 0; border-top: 1px solid #1d1e21; color: #b4b5ba; font-size: 0.9375rem; }
.mx__agents b { color: #f2f2ef; font-weight: 500; }
.mx__links { margin-top: 3.5rem !important; color: #8a8b90 !important; font-size: 0.875rem; }
@media (max-width: 36rem) {
  .mx dl div { grid-template-columns: minmax(0, 1fr); gap: 0.25rem; }
  .mx tbody th { width: auto; }
  .mx thead { display: none; }
  .mx tr { display: grid; padding: 0.8rem 0; border-top: 1px solid #1d1e21; }
  .mx th, .mx td { padding: 0; border: 0; }
}
</style>`

export function annotateDetails(): string {
  const how = HOW.map(([label, value]) => `<div><dt>${label}</dt><dd>${value}</dd></div>`).join("\n")
  const where = WHERE.map(([os, shortcut, notes]) => `<tr><th scope="row">${os}</th><td><kbd>${shortcut}</kbd></td><td>${notes}</td></tr>`).join("\n")
  const questions = ANNOTATE_QUESTIONS.map((entry) => `<h3>${escape(entry.question)}</h3>\n<p>${entry.answer}</p>`).join("\n")
  return `${STYLE}
<section class="mx" aria-labelledby="mx-how">
<h2 id="mx-how">How Hex Annotate works</h2>
<p class="mx__sub">Show your coding agent the bug instead of describing it. Annotate is built into Hex and on by default.</p>
<dl>
${how}
</dl>

<h2>Works with your agent</h2>
<ul class="mx__agents">
<li><b>OpenCode.</b> Hex sends the capture straight into a running session, with the 1.5 second Undo and Auto-send rules.</li>
<li><b>Claude Code, Codex, and Pi.</b> Hand them the capture's folder. Labs › Install agent skill from Annotate writes the hex-annotate skill into each one.</li>
</ul>
<pre><code>hex annotate list                         <span># newest captures first</span>
hex annotate inspect --marks              <span># what was said, drawn, and clicked</span>
hex annotate zoom --mark 2                <span># a closer look at mark 2</span>
hex annotate frames --from 0:04 --to 0:06 <span># the frames in between</span>
hex annotate skill                        <span># the guide your agent reads</span></code></pre>
<p class="mx__sub"><code>inspect</code>, <code>zoom</code>, <code>frames</code>, and <code>skill</code> need Labs › Agent tools for captures (<code>hex labs on annotate-agent-tools</code>). They read files and never start Hex.</p>

<h2>Where it runs</h2>
<table>
<thead><tr><th scope="col">System</th><th scope="col">Shortcut</th><th scope="col">Notes</th></tr></thead>
<tbody>
${where}
</tbody>
</table>

<h2>Questions</h2>
${questions}

<p class="mx__links"><a href="${withBase("/")}">Get Hex</a> · <a href="${withBase("/meetings/")}">Meetings</a> · <a href="${withBase("/mcp")}">MCP</a> · <a href="${withBase("/changelog")}">Changelog</a> · <a href="${withBase("/mac")}">Mac</a> · <a href="${withBase("/windows")}">Windows</a> · <a href="${withBase("/linux")}">Linux</a></p>
</section>
`
}

export function annotateJsonLd(origin: string): string {
  const url = `${origin}/annotate/`
  const graph = {
    "@context": "https://schema.org",
    "@graph": [
      hexApp(origin, {
        "@id": `${url}#app`,
        name: "Hex Annotate",
        url,
        description: ANNOTATE_DESCRIPTION,
        applicationSubCategory: "Screen annotation for coding agents",
        operatingSystem: "macOS 15, Windows 10, Windows 11, Linux",
        isPartOf: { "@id": `${origin}/#app` },
      }),
      {
        "@type": "VideoObject",
        "@id": `${url}#film`,
        name: "Hex Annotate: FRICTION",
        description: "A launch film for Hex Annotate. Circle it, say it, and Hex sends it to your coding agent.",
        thumbnailUrl: `${url}poster.webp`,
        contentUrl: `${url}friction.mp4`,
        uploadDate: "2026-12-08T00:00:00Z",
        duration: "PT1M15S",
      },
      faqPage(url, ANNOTATE_QUESTIONS),
    ],
  }
  return `<script type="application/ld+json">${JSON.stringify(graph)}</script>`
}

// The built page: the search title and description, the structured data, and
// the section above the page's footer.
export function finishAnnotate(html: string, origin: string): string {
  const footer = '<footer class="site-footer">'
  for (const [what, found] of [
    ["<title>", /<title>[^<]*<\/title>/.test(html)],
    ['<meta name="description">', /<meta name="description" content="[^"]*">/.test(html)],
    [footer, html.includes(footer)],
  ] as const) {
    if (!found) throw new Error(`annotate/index.html has no ${what}`)
  }
  return html
    .replace(/<title>[^<]*<\/title>/, `<title>${escape(ANNOTATE_TITLE)}</title>`)
    .replace(/<meta name="description" content="[^"]*">/, `<meta name="description" content="${escape(ANNOTATE_DESCRIPTION)}">`)
    .replace("</head>", `${annotateJsonLd(origin)}\n</head>`)
    .replace(footer, `${annotateDetails()}${footer}`)
}
