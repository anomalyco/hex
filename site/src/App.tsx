import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react"
import Below from "./Below"
import Download, { OS_KEY_LEGENDS, OS_NAMES, OS_SHORTCUTS, osOf, type Os } from "./Download"
import { ANOMALY_GITHUB, ANOMALY_NAV } from "./nav"
import { guessPlatform, refinePlatform, type Platform } from "./platform"
import { OptionKey, SoundToggle, useShout } from "./Shout"

// The headline: two short sentences with the key between them, each written as it reads, with its full stop. The
// line is centred by its ink, from the first letter's to the last stop's, and the two gaps beside the key are equal
// by ink. So `ink` says where the ink stands against the boxes, in ems: how far inside the left half's box its first
// letter starts (the S: its side bearing); how far its last mark passes the box's right edge (the stop after "Speak":
// negative, the stop ends inside its box); how far inside the right half's box its first letter starts (the I of
// "It"); and how far inside that box the last stop ends. Measure all four again for new words.
// `width` sizes the type on a phone: the widest line the page has had to fit in one row there, in ems ("You speak. It
// appears."). The line is shorter now; the number stays, so the type keeps its size.
type Headline = { left: string[]; right: string[]; ink: [start: number, left: number, right: number, end: number]; width: number }
const HEADLINE: Headline = { left: ["Speak."], right: ["It", "appears."], ink: [0.0485, -0.0245, 0.0776, 0.0245], width: 9.2 }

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
      <span aria-hidden="true" dangerouslySetInnerHTML={{ __html: ANOMALY_GITHUB }} />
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
          {/* Left and Right move between the three links, as on the platform tabs; Enter follows the link. */}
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
            {/* (Below 400 px, or when enlarged text leaves the tabs too little room on the header row,
                public/switch.css and public/switch.js make this the phone picker: the trigger names the current
                section and the three real links open in a popover under it. Without scripts the trigger is hidden,
                the wrapper is display: contents, and the links are the tabs.) */}
            <button
              type="button"
              className="section-switch__trigger"
              aria-expanded="false"
              aria-controls="section-switch-menu"
              aria-label="Section: Dictation"
            >
              <span className="section-switch__current" aria-hidden="true">
                Dictation
              </span>
              <svg className="section-switch__chevron" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
                <path d="M2.5 4.25 6 7.75l3.5-3.5" />
              </svg>
            </button>
            <div className="section-switch__menu" id="section-switch-menu">
              <a href={import.meta.env.BASE_URL} aria-current="page">
                Dictation
              </a>
              <a href={`${import.meta.env.BASE_URL}meetings/`}>Meetings</a>
              <a href={`${import.meta.env.BASE_URL}annotate/`}>Annotate</a>
            </div>
          </nav>
        </header>

        <div className="show">
          <div className="show__head" ref={head}>
            <img src={`${import.meta.env.BASE_URL}shout-idle.webp`} alt="" width="640" height="640" decoding="sync" fetchPriority="high" />
          </div>
        </div>

        <section className="hero">
          {/* (The headline's own lengths, in ems, for the line and for the gaps round it: src/styles.css.) */}
          <div
            className="hero__copy"
            style={
              { "--ink-a": headline.ink[0], "--ink-l": headline.ink[1], "--ink-r": headline.ink[2], "--ink-z": headline.ink[3], "--line-em": headline.width } as CSSProperties
            }
          >
            {/* The key sits in the headline, between its two halves. It is the h1's
                sibling, not its child, so the heading's text is the headline's
                words alone; the h1 is a subgrid of this line and the key takes
                the middle track. The show's cards keep clear of the h1 and of
                the paragraph, not of the whole copy: the h1 gets smaller when
                the key has gone, and the cards take that room. */}
            <div className="hero__line">
              <h1 aria-label={`${headline.left.join(" ")} ${headline.right.join(" ")}`} data-avoid>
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
                ? "Free local voice dictation for iOS and Android. Dictate right inside the keyboard, in any app, on your phone."
                : `Free local voice dictation for ${OS_NAMES[os]}. Hold ${OS_SHORTCUTS[os]}, say what you mean, and Hex pastes it where you are.`}
            </p>
            {/* Scripts off: the line above is only the page's first guess, so name
                every platform; index.html's <noscript> stylesheet swaps them. */}
            <p className="hero__any" data-avoid>
              Free local voice dictation for Mac, Windows, Linux, iOS, and Android. Hold your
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
