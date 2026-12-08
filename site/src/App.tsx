import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react"
import Below from "./Below"
import Download, { OS_KEY_LEGENDS, OS_NAMES, OS_SHORTCUTS, osOf, type Os } from "./Download"
import { ANOMALY_NAV } from "./nav"
import { guessPlatform, refinePlatform, type Platform } from "./platform"
import { OptionKey, SoundToggle, useShout } from "./Shout"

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
          <nav className="install__os section-switch" aria-label="Hex">
            <a href={import.meta.env.BASE_URL} aria-current="page">
              Dictation
            </a>
            <a href={`${import.meta.env.BASE_URL}meetings/`}>Meetings</a>
          </nav>
        </header>

        <div className="show">
          <div className="show__head" ref={head}>
            <img src={`${import.meta.env.BASE_URL}shout-idle.webp`} alt="" width="640" height="640" decoding="async" fetchPriority="high" />
          </div>
          <OptionKey
            os={os}
            phase={shout.phase}
            onStart={(el) => shout.start(el, OS_KEY_LEGENDS[os])}
            onIntent={shout.intent}
            onPress={shout.pressKey}
          />
        </div>

        <section className="hero">
          <div className="hero__copy" data-avoid>
            <h1 aria-label="Speak. It appears.">
              <span className="hero__word" data-title-word="0">
                Speak.
              </span>{" "}
              <span className="hero__word" data-title-word="1">
                It
              </span>{" "}
              <span className="hero__word" data-title-word="2">
                appears.
              </span>
            </h1>
            <p className="hero__device">
              {os === "mobile"
                ? "Local voice dictation for iOS and Android. Dictate right inside the keyboard, in any app, on your phone."
                : `Local voice dictation for ${OS_NAMES[os]}. Hold ${OS_SHORTCUTS[os]}, say what you mean, and Hex pastes it where you are.`}
            </p>
            {/* Scripts off: the line above is only the page's first guess, so name
                every platform; index.html's <noscript> stylesheet swaps them. */}
            <p className="hero__any">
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
