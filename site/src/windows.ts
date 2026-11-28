// Hex for Windows at /hex/windows: this build's installers and install
// command (src/release.ts, passed in by scripts/pages.ts), where speech runs,
// the shortcut, Meetings on WASAPI, and OpenCode in WSL. Every claim is checked
// against docs/windows.md and docs/features/meetings.md.
import { withBase } from "./base"
import { about, breadcrumbs, download, faqPage, hexApp, questions, STYLE, type Question } from "./intent"
import { escape, shell } from "./labs"
import { copy, COPY_SCRIPT } from "./mcp"

export const WINDOWS_PATH = withBase("/windows")
export const WINDOWS_CARD_PATH = withBase("/windows.png")
export const WINDOWS_CARD = { title: "Hex for Windows", line: "Offline voice dictation and meeting notes for Windows 10 and 11. Free, open source, x64 and ARM64." }

const TITLE = "Hex for Windows: offline voice dictation for Windows 10 and 11"
const DESCRIPTION =
  "Free, open-source voice dictation for Windows. Hold left Alt, speak, and a local model types into any app. Meetings with no bot, on Windows 10 and 11, x64 and ARM64."

// The installers and command the home page's Windows tab offers for this build's release.
export type WindowsInstall = { x64: string; arm64: string; command: string }

const mono = (text: string) => `<code class="cmd">${escape(text)}</code>`

const SPEECH: [label: string, value: string][] = [
  ["x64", "Transcribes on the GPU through Vulkan 1.2, which a current NVIDIA, AMD, or Intel driver includes. Without one, Hex uses the CPU and Settings says so"],
  ["ARM64", "Transcribes on the CPU"],
  ["Models", "Parakeet and Whisper from Hex's catalog, or your own GGUF file. Parakeet Unified English on a GPU transcribes while you speak"],
  ["Offline", "After the first model download, dictation and meetings need no network"],
]

const REQUIREMENTS: [label: string, value: string][] = [
  ["System", "64-bit Windows 10 or 11"],
  ["Processor", "x64 with AVX2 (2013 or newer), or ARM64"],
  ["Graphics", "Optional. A Vulkan 1.2 driver lets an x64 PC transcribe on the GPU"],
  ["Nothing else", "No Visual C++ Redistributable, and no administrator rights"],
]

const QUESTIONS: Question[] = [
  {
    question: "Does Hex run on Windows on ARM?",
    answer: "Yes. Hex has its own ARM64 installer for Windows 10 and 11, and transcribes on the CPU there.",
  },
  {
    question: "Do I need a GPU?",
    answer: "No. On an x64 PC, Hex transcribes on the GPU through Vulkan when the graphics driver has it, and on the CPU when it doesn't.",
  },
  {
    question: "Does Hex work offline on Windows?",
    answer: "Yes. The first run downloads a speech model. After that, dictation and meeting transcription make no network request.",
  },
  {
    question: "Why does SmartScreen warn about Hex?",
    answer: "SmartScreen can warn about a publisher it hasn't seen much yet. Choose More info, then Run anyway. Hex then updates itself from a signed feed.",
  },
  {
    question: "Is Hex for Windows free?",
    answer: "Yes. Hex is free and open source under the MIT license, with no account, subscription, or word limit.",
  },
]

export function renderWindows(origin: string, install: WindowsInstall): string {
  const url = `${origin}/windows`
  const rows = [
    `<div class="row row--copy"><span class="row__label">x64</span><span class="row__value">${mono("HexSetup.exe")}<small>Most PCs, Intel or AMD.</small></span>${download(install.x64, "Hex for Windows x64")}</div>`,
    `<div class="row row--copy"><span class="row__label">ARM64</span><span class="row__value">${mono("HexSetup.exe")}<small>Snapdragon and other ARM PCs.</small></span>${download(install.arm64, "Hex for Windows ARM64")}</div>`,
    `<div class="row row--copy"><span class="row__label">PowerShell</span><span class="row__value">${mono(install.command)}<small>The same install, scripted. Remove it with <code>install-windows.ps1 -Uninstall</code>.</small></span>${copy(install.command, "the PowerShell command")}</div>`,
  ].join("\n")
  const list = (entries: [string, string][]) => entries.map(([label, value]) => `<div class="row"><span class="row__label">${label}</span><span>${value}</span></div>`).join("\n")

  const body = `<div class="intent">
<p class="eyebrow">Hex for Windows</p>
<h1>Voice dictation for Windows</h1>
<p class="lede">Hold left Alt, speak, and Hex types what you said into the app you're in. A speech model runs on your PC, and nothing you say leaves it.</p>

<h2>Install</h2>
<p class="sub">For Windows 10 and 11. The installer needs no administrator rights, adds Hex to the Start menu, and puts <code>hex</code> on your PATH. The first run downloads a speech model.</p>
<div class="rows">
${rows}
</div>
<p class="note">If SmartScreen says it protected your PC, choose More info, then Run anyway. Hex keeps itself up to date.</p>

<h2>Speech on your PC</h2>
<div class="rows">
${list(SPEECH)}
</div>

<h2>The shortcut</h2>
<p class="text">Hold left Alt to dictate and let go to paste. Alt counts only when it's held alone, so Alt+Tab, Alt+F4, and AltGr work as before. Tap it twice quickly to keep recording without holding, and paste your last dictation again with Ctrl+Alt+V. Rebind either one in Settings, to a key, a chord, or a mouse button.</p>
<p class="note">To share the key with a push-to-talk key in Discord or a game, turn on Share dictation shortcut with other apps under Advanced.</p>

<h2>Meetings on Windows</h2>
<p class="text"><a href="${withBase("/meetings/")}">Hex Meetings</a> records your microphone and, through WASAPI loopback, the outputs your call plays on, so no bot joins the call and a headset that isn't the default output is still heard. Hex notices a call in Zoom, Teams, Slack, or your browser, names Meet and Teams pages, and transcribes on your PC. Turn it on in the Meetings tab. Windows asks for no extra permission.</p>

<h2>OpenCode, on Windows or in WSL</h2>
<p class="text">Modes can rewrite what you dictate with your own OpenCode model, and Annotate sends a screenshot or window to an OpenCode session. Hex finds OpenCode running on Windows. If yours runs in WSL2, turn on <a href="${withBase("/labs/opencode-in-wsl")}">Labs › OpenCode in WSL</a> and Hex uses the one in your default distribution.</p>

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
<p class="note">Settings and history live in <code>%APPDATA%\\hex</code>, logs and models in <code>%LOCALAPPDATA%\\hex</code>. The <a href="https://github.com/anomalyco/hex/blob/dev/docs/windows.md">Windows guide</a> has the details.</p>

${questions(QUESTIONS)}

${about(WINDOWS_PATH)}
</div>
${COPY_SCRIPT}`

  return shell(
    origin,
    {
      title: TITLE,
      description: DESCRIPTION,
      url: WINDOWS_PATH,
      image: WINDOWS_CARD_PATH,
      imageAlt: `${WINDOWS_CARD.title}. ${WINDOWS_CARD.line}`,
      jsonLd: {
        "@context": "https://schema.org",
        "@graph": [
          hexApp(origin, {
            "@id": `${url}#app`,
            name: "Hex for Windows",
            url,
            operatingSystem: "Windows 10, Windows 11",
            processorRequirements: "x64 (AVX2) or ARM64",
            downloadUrl: `${origin}/download/windows-x64-setup`,
            description: DESCRIPTION,
          }),
          faqPage(url, QUESTIONS),
          breadcrumbs(origin, url, "Windows"),
        ],
      },
    },
    body,
    { crumb: { href: WINDOWS_PATH, label: "Windows" }, style: STYLE },
  )
}
