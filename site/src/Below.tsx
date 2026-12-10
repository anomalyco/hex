// Below the hero: one spec sheet, the questions, and the footer, on the install
// stack's width, hairlines, and text spine. Every word is in the prerendered
// HTML, and the questions are native <details>, so nothing here needs scripts.
// index.html's FAQPage carries the same questions and answers (seo.test.ts).
import type { ReactNode } from "react"
import { withBase } from "./base"
import { siteFooter } from "./footer"

const FACTS = [
  { term: "Free", detail: "No account" },
  { term: "Offline", detail: "No network needed" },
  { term: "Private", detail: "Audio stays local" },
  { term: "Open source", detail: "MIT licensed" },
]

const FEATURES: { id: string; title: string; line: string; tags: ReactNode[] }[] = [
  {
    id: "dictation",
    title: "Offline dictation",
    line: "Hold a key, speak, and release. A local model types what you said wherever your cursor is.",
    tags: ["Parakeet", "Whisper", "Apple Speech"],
  },
  {
    id: "meetings",
    title: "Meetings without bots",
    line: "Hex records your mic and system audio, and writes the transcript locally. No bot joins the call.",
    tags: ["Chapters", "Notes", <a href={withBase("/meetings/")}>Meetings ↗</a>],
  },
  {
    id: "annotate",
    title: "Annotate & transforms",
    line: "Send a screenshot, window, or iPhone capture to OpenCode. Rewrite dictated text with your own JavaScript.",
    tags: ["Screenshots", <a href={withBase("/docs/transforms")}>hex.config.ts ↗</a>],
  },
  {
    id: "cli",
    title: "CLI & MCP",
    line: "Drive Hex from a terminal, transcribe a file, or let your coding agent read your meetings.",
    tags: ["hex transcribe", <a href={withBase("/mcp")}>hex mcp ↗</a>],
  },
]

const QUESTIONS: { question: string; answer: ReactNode }[] = [
  {
    question: "Is Hex free?",
    answer: "Yes. Hex is free and open source under the MIT license, with no account, subscription, or word limit.",
  },
  {
    question: "Does Hex work offline?",
    answer: "Yes. After a one-time model download, dictation and meeting transcription run entirely on your machine.",
  },
  {
    question: "Which speech models does Hex run?",
    answer: "Local Parakeet and Whisper models, Apple Speech on the Mac, or your own GGUF model.",
  },
  {
    question: "Does a bot join my meetings?",
    answer: "No. Hex records your microphone and system audio itself, so there is no bot in the call.",
  },
  {
    question: "Can my coding agent read my meetings?",
    answer: (
      <>
        Yes. <a href={withBase("/mcp")}>hex mcp</a> is a read-only MCP server for OpenCode, Claude Code, Claude Desktop, and
        Cursor.
      </>
    ),
  },
  {
    question: "Where does my data go?",
    answer: "Nowhere. Audio, transcripts, and history stay on your machine.",
  },
]

// A plus of two bars. When its question opens, the upright bar draws in to its middle and the plus is a minus
// (styles.css, .faq__upright), as on the OpenCode site: two hairlines with square ends.
function PlusIcon() {
  return (
    <svg aria-hidden="true" className="faq__mark" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.5} shapeRendering="crispEdges">
      <path d="M4.5 12h15" />
      <path className="faq__upright" d="M12 4.5v15" />
    </svg>
  )
}

export default function Below() {
  return (
    <>
      <section className="details">
        <div className="stack">
          <ul className="facts">
            {FACTS.map((fact) => (
              <li key={fact.term}>
                <strong>{fact.term}</strong>
                <span>{fact.detail}</span>
              </li>
            ))}
          </ul>
          <div className="features">
            {FEATURES.map((feature) => (
              <section key={feature.id} className="feature" aria-labelledby={feature.id}>
                <h2 id={feature.id}>{feature.title}</h2>
                <p>{feature.line}</p>
                <ul className="feature__tags">
                  {feature.tags.map((tag, index) => (
                    <li key={index}>{tag}</li>
                  ))}
                </ul>
              </section>
            ))}
          </div>
        </div>

        <section className="stack faq" aria-labelledby="faq">
          <h2 className="stack__title" id="faq">
            Questions
          </h2>
          {QUESTIONS.map((entry) => (
            <details key={entry.question}>
              <summary>
                <span>{entry.question}</span>
                <PlusIcon />
              </summary>
              <p>{entry.answer}</p>
            </details>
          ))}
        </section>
      </section>

      <div className="site-footer-host" dangerouslySetInnerHTML={{ __html: siteFooter() }} />
    </>
  )
}