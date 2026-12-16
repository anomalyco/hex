// Static guide, download links and FAQ. The demo replaces only the example capture.
import { withBase } from "./base"
import { faqPage, hexApp, type Question } from "./intent"
import { escape } from "./labs"

export const ANNOTATE_TITLE = "Hex Annotate: show your coding agent what to fix"
export const ANNOTATE_DESCRIPTION =
  "Draw on your screen as you talk. Hex pairs your words with marked screenshots. Paste them into your coding agent or send them to an OpenCode session."

const sharing: Question = {
  question: "Who can see the capture?",
  answer: "Hex saves a <code>.hexannotation</code> folder on your computer. It includes marked images, <code>summary.md</code> and the <code>annotation.json</code> manifest. Once you share it, your agent’s settings determine what goes to its model.",
}
const agents: Question = {
  question: "Can I use Claude Code, Codex or Pi?",
  answer: "Yes. Stopping a capture copies it to your clipboard, ready to paste; on Mac, <em>Option Shift V</em> pastes the image and summary together. You can also click <em>Paste</em> on the capsule or point your agent to <code>summary.md</code> in the capture folder.",
}
const manual: Question = {
  question: "Does Hex send it automatically?",
  answer: "By default, Hex suggests a session and waits for you to choose. Save a rule to send future captures automatically.",
}
const local: Question = {
  question: "Does it work on localhost?",
  answer: "Yes. Hex can match a local server to its project folder. A rule for <code>hex.localhost</code> still works if the port changes.",
}

export const ANNOTATE_QUESTIONS = [sharing, agents, local, manual]

const icon = (name: string) => `<svg aria-hidden="true"><use href="#i-${name}"/></svg>`
const keys = (chord: string) => `<span class="keys">${chord.split(" ").map(key =>
  `<kbd>${key === "Option" || key === "Shift" ? `${icon(key.toLowerCase())}<span class="sr-only">${key}</span>` : key}</kbd>`,
).join(" ")}</span>`

function steps() {
  const chord = (mac: string, pc: string) => `<span class="mac">${keys(mac)}</span><span class="pc">${keys(pc)}</span>`
  return `<div class="instructions">
    <h2>Draw as you talk.</h2>
    <p>Circle a typo, then point to a button. Say what you want changed as you draw. Both edits go in one request.</p>
    <div class="platforms" role="group" aria-label="Operating system">
      <button data-os="mac" aria-pressed="true">Mac</button>
      <button data-os="pc" aria-pressed="false">Windows &amp; Linux</button>
    </div>
    <dl class="steps">
      <div><dt>Tap to start recording</dt><dd>${chord("Option Shift S", "F9")}</dd></div>
      <div><dt>Hold and move to draw</dt><dd>${chord("Option Shift S", "F9")}</dd></div>
      <div><dt>Tap again to stop</dt><dd>${chord("Option Shift S", "F9")}</dd></div>
      <div><dt>Paste into your agent</dt><dd>${chord("Option Shift V", "Ctrl V")}</dd></div>
    </dl>
  </div>`
}

function inspector() {
  const mark = `<svg class="loop" aria-hidden="true" viewBox="0 0 250 103" preserveAspectRatio="none">
    <path d="M205 14C170 0 54 6 24 31C-13 62 20 94 87 95C153 96 235 82 240 52 C248 10 167 0 99 13"/>
    <path d="M225 25C205 4 97 1 56 20M23 81C81 113 210 91 235 59" stroke-width="1"/>
  </svg>`
  return `<div>
    <figure class="packet" id="capture-log" tabindex="-1">
      <figcaption>
        ${icon("folder")}<span id="packet-label">Example capture</span><small>contact-sheet.webp</small>
        <span id="packet-pages" role="group" aria-label="Capture history" hidden>
          <button data-turn="-1" aria-label="Previous capture">${icon("down")}</button>
          <span></span>
          <button data-turn="1" aria-label="Next capture">${icon("down")}</button>
        </span>
      </figcaption>
      <div id="example-crops" class="crops">
        <div><span>This <em>webiste${mark}</em><br>kind of sucks.</span></div>
        <div>${icon("download")}Download Hex${mark}</div>
      </div>
      <canvas role="img" aria-label="The marked screenshots" hidden id="packet-image"></canvas>
      <ol id="transcript"><li><b>1</b>Okay, first, fix this typo.</li><li><b>2</b>And turn this into a proper download button.</li></ol>
    </figure>
    <p class="explain">Hex crops around your marks and combines them into one image. Your agent gets that image and a transcript, in the order you spoke.</p>
  </div>`
}

const routes = [
  ["Page URL", "globe", "hex.localhost", "hex", "Hex site"],
  ["Desktop app", "crop", "Calendar", "calendar", "Event editor"],
  ["Terminal folder", "folder", "web/docs", "docs", "Getting started"],
]

function routing() {
  return `<article class="chapter" id="routes">
    <div>
      <h2>Which session gets it?</h2>
      <p>On <code>hex.localhost</code>, Hex looks up the project folder behind the server and suggests an OpenCode session. Click <em>Send to…</em> next to it to choose a recent session, or paste into another agent.</p>
      <p>After sending, click <em>Always…</em>, check the site and session, then click <em>Save rule</em>.</p>
    </div>
    <div class="route">
      <div class="platforms" role="group" aria-label="Example match">
        ${routes.map(([label], i) => `<button data-route="${i}" aria-pressed="${i === 0}">${label}</button>`).join("")}
      </div>
      ${routes.map(([label, type, source, project, session], i) => `<dl class="match" data-match="${i}" ${i ? "hidden" : ""}>
        <div><dt>${icon(type)}${label}</dt><dd>${source}</dd></div>
        <div><dt>${icon("folder")}Project folder</dt><dd>${project}/</dd></div>
        <div><dt>${icon("opencode")}Suggested session</dt><dd>${session}</dd></div>
      </dl>`).join("")}
    </div>
  </article>`
}

const platforms = [
  ["Mac", "mac", "macOS 15 or later on Apple silicon"],
  ["Windows", "windows", "Windows 10 or 11 on x64 or ARM64"],
  ["Linux", "linux", "X11 or Wayland with a screencast portal"],
]

export function annotateDetails(): string {
  return `<section class="mx" aria-label="How Hex Annotate works">
    <article class="chapter" id="mx-how" tabindex="-1">
      ${steps()}
      ${inspector()}
    </article>
    ${routing()}
    <div class="questions">
      ${ANNOTATE_QUESTIONS.map(({ question, answer }) => `<details><summary>${question}${icon("down")}</summary><p>${answer}</p></details>`).join("")}
    </div>
    <div class="format">With Annotate agent tools on in Labs, run <code>hex annotate inspect --marks</code>. <a href="https://github.com/anomalyco/hex/blob/dev/docs/hex-annotation.md">Capture format ${icon("external")}</a></div>
    <article id="download">
      <h2>Get Hex.</h2>
      <p>Annotate comes with Hex. It’s free and <a href="https://github.com/anomalyco/hex">open source</a>.</p>
      <div class="systems">${platforms.map(([os, slug, requirements]) =>
        `<a href="${withBase(`/${slug}`)}"><span>Hex for ${os} ${icon("external")}</span><small>${requirements}</small></a>`,
      ).join("")}</div>
    </article>
  </section>\n`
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
      faqPage(url, ANNOTATE_QUESTIONS),
    ],
  }
  return `<script type="application/ld+json">${JSON.stringify(graph)}</script>`
}

// The built page: the search title and description, the structured data, and
// the section above the page's footer.
export function finishAnnotate(html: string, origin: string): string {
  const end = "</main>"
  for (const [what, found] of [
    ["<title>", /<title>[^<]*<\/title>/.test(html)],
    ['<meta name="description">', /<meta name="description" content="[^"]*">/.test(html)],
    [end, html.includes(end)],
  ] as const) {
    if (!found) throw new Error(`annotate/index.html has no ${what}`)
  }
  return html
    .replace(/<title>[^<]*<\/title>/, `<title>${escape(ANNOTATE_TITLE)}</title>`)
    .replace(/<meta name="description" content="[^"]*">/, `<meta name="description" content="${escape(ANNOTATE_DESCRIPTION)}">`)
    .replace("</head>", `${annotateJsonLd(origin)}\n</head>`)
    .replace(end, `${annotateDetails()}${end}`)
}
