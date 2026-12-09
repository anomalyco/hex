import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react"
import Below from "./Below"
import Download, { OS_KEY_LEGENDS, OS_NAMES, OS_SHORTCUTS, osOf, type Os } from "./Download"
import { ANOMALY_NAV } from "./nav"
import { guessPlatform, refinePlatform, type Platform } from "./platform"
import { OptionKey, SoundToggle, useShout } from "./Shout"

// The headline: two halves with the key between them, which stays on the
// window's centre line. The two gaps beside the key are equal by ink, so `ink`
// says where each half's ink stands against its own box there, in ems: how far
// the last letter of the left half passes its box's right edge (the k of
// "speak": the headline's negative letter-spacing ends the box short of the
// letter), and how far inside its box the first letter of the right half
// starts (the I of "It": its side bearing). Measure both again for new words.
// `width` is the closed line's width in ems, its stop included; a phone sizes the type to fit it.
// The halves are written without full stops. When the key has left the line, each half is a short sentence and
// gets its full stop (and its capital): that is the click's doing (styles.css, Shout.tsx), for any wording.
type Headline = { left: string[]; right: string[]; ink: [left: number, right: number]; width: number }
const HEADLINE: Headline = { left: ["You", "speak"], right: ["It", "appears"], ink: [0.0455, 0.0776], width: 9.2 }

// What a screen reader says for the h1, in both states: the two sentences.
const sentence = (words: string[]) => `${words.join(" ").replace(/^./, (c) => c.toUpperCase())}.`

function Half({ words, from }: { words: string[]; from: number }) {
  return (
    <span className="hero__half">
      {words.flatMap((word, i) => [
        i > 0 ? " " : null,
        <span className="hero__word" data-title-word={from + i} key={i}>
          {word}
        </span>,
      ])}
    </span>
  )
}

function GitHubLink() {
  return (
    <a className="anomaly-github" href="https://github.com/anomalyco/hex" aria-label="Hex on GitHub">
      <span
        style={{ "--anomaly-github": `url(${import.meta.env.BASE_URL}brand/anomaly-nav/svg/github.svg)` } as CSSProperties}
        aria-hidden="true"
      />
    </a>
  )
}

export default function App() {
  // The nav kit's script loads from index.html, before React draws the header in
  // development, where the page is not prerendered. Set it up after mount; the
  // kit's setup is idempotent, and a prerendered build's nav is already set up.
  useEffect(() => {
    window.AnomalyNav?.all()
  }, [])

  // The prerendered HTML is the Mac page; switch before the first paint, then
  // refine with client hints.
  const [platform, setPlatform] = useState<Platform>("mac")
  useLayoutEffect(() => {
    let current = true
    const guess = guessPlatform()
    setPlatform(guess)
    void refinePlatform(guess).then((refined) => {
      if (current && refined !== guess) setPlatform(refined)
    })
    return () => {
      current = false
    }
  }, [])

  // The install tabs and the hero's key are one choice: clicking a tab takes
  // the hero to that OS, until then it follows the detected platform.
  const [chosenOs, setChosenOs] = useState<Os>()
  const os = chosenOs ?? osOf(platform)

  const headline = HEADLINE

  const root = useRef<HTMLElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const head = useRef<HTMLDivElement>(null)
  const shout = useShout(root, canvas, head)

  return (
    <>
      <main className="page" ref={root} data-phase={shout.phase}>
        <canvas ref={canvas} className="stage" aria-hidden="true" />
        <header className="header" id="header">
          <div className="header__brand" dangerouslySetInnerHTML={{ __html: ANOMALY_NAV }} />
          <div className="header__tools" data-avoid>
            {shout.phase === "started" && <SoundToggle muted={shout.muted} onToggle={shout.toggleMuted} />}
            <GitHubLink />
          </div>
          {/* Left and Right move between the two links, as on the platform tabs; Enter follows the link. */}
          <nav
            className="install__os section-switch"
            aria-label="Hex"
            data-at="dictation"
            onKeyDown={(event) => {
              if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return
              const links = [...event.currentTarget.querySelectorAll("a")]
              const at = links.indexOf(document.activeElement as HTMLAnchorElement)
              if (at < 0) return
              links[(at + (event.key === "ArrowRight" ? 1 : links.length - 1)) % links.length].focus()
              event.preventDefault()
            }}
          >
            <i className="section-switch__pill" aria-hidden="true" />
            <a href={import.meta.env.BASE_URL} aria-current="page">
              Dictation
            </a>
            <a href={`${import.meta.env.BASE_URL}meetings/`}>Meetings</a>
          </nav>
        </header>

        <div className="show">
          <div className="show__head" ref={head}>
            <img src={`${import.meta.env.BASE_URL}shout-idle.webp`} alt="" width="640" height="640" decoding="sync" fetchPriority="high" />
          </div>
        </div>

        <section className="hero">
          <div className="hero__copy">
            {/* The key sits in the headline, between its two halves. It is the h1's
                sibling, not its child, so the heading's text is the headline's
                words alone; the h1 is a subgrid of this line and the key takes
                the middle track. The show's cards keep clear of the h1 and of
                the paragraph, not of the whole copy: the h1 gets smaller when
                the key has gone, and the cards take that room. */}
            <div
              className="hero__line"
              style={{ "--ink-l": headline.ink[0], "--ink-r": headline.ink[1], "--line-em": headline.width } as CSSProperties}
            >
              <h1 aria-label={`${sentence(headline.left)} ${sentence(headline.right)}`} data-avoid>
                <Half words={headline.left} from={0} /> <Half words={headline.right} from={headline.left.length} />
              </h1>
              <OptionKey
                os={os}
                phase={shout.phase}
                onStart={(el) => shout.start(el, OS_KEY_LEGENDS[os])}
                onIntent={shout.intent}
                onPress={shout.pressKey}
              />
            </div>
            <p className="hero__device" data-avoid>
              {os === "mobile"
                ? "Local voice dictation for iOS and Android. Dictate right inside the keyboard, in any app, on your phone."
                : `Local voice dictation for ${OS_NAMES[os]}. Hold ${OS_SHORTCUTS[os]}, say what you mean, and Hex pastes it where you are.`}
            </p>
            {/* Scripts off: the line above is only the page's first guess, so name
                every platform; index.html's <noscript> stylesheet swaps them. */}
            <p className="hero__any" data-avoid>
              Local voice dictation for Mac, Windows, Linux, iOS, and Android. Hold your
              shortcut or dictate from your phone&apos;s keyboard, and Hex types what you said.
            </p>
          </div>

          <Download platform={platform} os={os} onChooseOs={setChosenOs} />
        </section>
      </main>
      <Below />
    </>
  )
}
