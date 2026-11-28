// Hex for Mac at /hex/mac: this build's DMG and Homebrew command
// (src/release.ts, passed in by scripts/pages.ts), the speech models, the
// shortcut, Meetings, Annotate, and the iPhone keyboard. Every claim is checked
// against docs/features/ (dictation.md, meetings.md, capture.md) and the
// iPhone page (src/iphone.ts).
import { IOS_PATH, withBase } from "./base"
import { about, breadcrumbs, download, faqPage, hexApp, questions, STYLE, type Question } from "./intent"
import { escape, shell } from "./labs"
import { copy, COPY_SCRIPT } from "./mcp"

export const MAC_PATH = withBase("/mac")
export const MAC_CARD_PATH = withBase("/mac.png")
export const MAC_CARD = { title: "Hex for Mac", line: "Offline voice dictation and meeting notes with no bot. Free, open source, on Apple silicon." }

const TITLE = "Hex for Mac: offline voice dictation and meeting recorder"
const DESCRIPTION =
  "Free, open-source voice dictation for Mac. Hold Option, speak, and a local model types into any app. Records meetings with no bot. Apple silicon, macOS 15 or later."

// The DMG and Homebrew command the home page's macOS tab offers for this build's release.
export type MacInstall = { dmg: string; homebrew: string }

const mono = (text: string) => `<code class="cmd">${escape(text)}</code>`

const MODELS: [label: string, value: string][] = [
  ["Parakeet", "Fast models from NVIDIA. Parakeet Unified English transcribes while you speak, on the GPU through Metal"],
  ["Whisper", "OpenAI's models, for many languages"],
  ["Apple Speech", "The speech recognition built into macOS"],
  ["Your own", "A compatible GGUF file, or one already in your Hugging Face cache"],
]

const REQUIREMENTS: [label: string, value: string][] = [
  ["Mac", "Apple silicon"],
  ["System", "macOS 15 or later"],
  ["Meetings", "System Audio Recording, which Hex asks for only when you use Meetings"],
  ["Summaries", "Apple Intelligence, if you want titles and summaries written on your Mac"],
]

const QUESTIONS: Question[] = [
  {
    question: "Does Hex work on Intel Macs?",
    answer: "No. Hex needs a Mac with Apple silicon and macOS 15 or later.",
  },
  {
    question: "Does Hex work offline on a Mac?",
    answer: "Yes. After a one-time model download, dictation and meeting transcription run on your Mac with no network.",
  },
  {
    question: "Which speech models can I use?",
    answer: "Parakeet and Whisper from Hex's catalog, Apple Speech, or a compatible GGUF file you add. Each runs on your Mac.",
  },
  {
    question: "Does a bot join my meetings?",
    answer: "No. Hex records your microphone and system audio on your Mac, so nothing joins the call.",
  },
  {
    question: "Is Hex for Mac free?",
    answer: "Yes. Hex is free and open source under the MIT license, with no account, subscription, or word limit.",
  },
]

export function renderMac(origin: string, install: MacInstall): string {
  const url = `${origin}/mac`
  const rows = [
    `<div class="row row--copy"><span class="row__label">Download</span><span class="row__value">${mono("Hex.dmg")}<small>Apple silicon, macOS 15 or later.</small></span>${download(install.dmg, "Hex for Mac")}</div>`,
    `<div class="row row--copy"><span class="row__label">Homebrew</span><span class="row__value">${mono(install.homebrew)}<small>Also links the <code>hex</code> command.</small></span>${copy(install.homebrew, "the Homebrew command")}</div>`,
  ].join("\n")
  const list = (entries: [string, string][]) => entries.map(([label, value]) => `<div class="row"><span class="row__label">${label}</span><span>${value}</span></div>`).join("\n")

  const body = `<div class="intent">
<p class="eyebrow">Hex for Mac</p>
<h1>Voice dictation for Mac</h1>
<p class="lede">Hold Option, speak, and Hex types what you said into the app you're in. A speech model runs on your Mac, so it works offline and your voice never leaves it.</p>

<h2>Install</h2>
<p class="sub">Open Hex and it asks for the permissions it needs, then downloads a speech model.</p>
<div class="rows">
${rows}
</div>

<h2>Speech models</h2>
<p class="sub">Every model runs on your Mac. Pick one in Settings, and switch any time.</p>
<div class="rows">
${list(MODELS)}
</div>

<h2>The shortcut</h2>
<p class="text">Hold Option to dictate and let go to paste. Tap it twice quickly to keep recording without holding, and paste your last dictation again with Option-Shift-V. Rebind it in Settings to a modifier, a chord, Fn, or a function key.</p>

<h2>Meetings on your Mac</h2>
<p class="text"><a href="${withBase("/meetings/")}">Hex Meetings</a> records your microphone and system audio through a Core Audio process tap, or ScreenCaptureKit with Screen Recording, so no bot joins the call. It notices a call in Zoom, Teams, Slack, FaceTime, or your browser, offers to record it, and transcribes on your Mac. With Apple Intelligence on, it writes a title and short summary on your Mac too. Turn it on in the Meetings tab.</p>

<h2>Annotate</h2>
<p class="text">Capture a screen, a window, a region, or a cabled iPhone, and talk while you point. Hex transcribes what you said alongside the capture and sends both to an OpenCode session.</p>

<h2>On your iPhone</h2>
<p class="text"><a href="${withBase("/iphone")}">Hex for iPhone</a> is a keyboard you talk to. It turns speech into text on your iPhone, with no account and no cloud. <a href="${IOS_PATH}">Free on the App Store</a>, for iOS 18 or later.</p>

<h2>Requirements</h2>
<div class="rows">
${list(REQUIREMENTS)}
</div>

<h2>From a terminal</h2>
<pre class="block"><code>hex status --json               <span class="dim"># what Hex is doing</span>
hex dictation toggle            <span class="dim"># bind this anywhere</span>
hex transcribe call.m4a         <span class="dim"># a file, whether or not Hex runs</span>
hex meetings show latest --md   <span class="dim"># the last meeting as Markdown</span>
hex mcp                         <span class="dim"># meetings for your coding agent</span></code></pre>
<p class="note">Homebrew links <code>hex</code> for you. With the DMG, link it yourself, then <a href="${withBase("/mcp")}">set up hex mcp</a> for OpenCode, Claude Code, Claude Desktop, or Cursor.</p>
<pre class="block"><code>ln -s /Applications/Hex.app/Contents/MacOS/hex ~/.local/bin/hex</code></pre>

${questions(QUESTIONS)}

${about(MAC_PATH)}
</div>
${COPY_SCRIPT}`

  return shell(
    origin,
    {
      title: TITLE,
      description: DESCRIPTION,
      url: MAC_PATH,
      image: MAC_CARD_PATH,
      imageAlt: `${MAC_CARD.title}. ${MAC_CARD.line}`,
      jsonLd: {
        "@context": "https://schema.org",
        "@graph": [
          hexApp(origin, {
            "@id": `${url}#app`,
            name: "Hex for Mac",
            url,
            operatingSystem: "macOS 15",
            processorRequirements: "Apple silicon (arm64)",
            downloadUrl: `${origin}/download/macos-arm64-dmg`,
            description: DESCRIPTION,
          }),
          faqPage(url, QUESTIONS),
          breadcrumbs(origin, url, "Mac"),
        ],
      },
    },
    body,
    { crumb: { href: MAC_PATH, label: "Mac" }, style: STYLE },
  )
}
