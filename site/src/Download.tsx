import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type RefObject } from "react"
import { ANDROID_PATH, IOS_PATH } from "./base"
import type { Platform } from "./platform"
import { RELEASE } from "./release"

// The four tabs' marks read as one size: the Windows flag's (its ink is 10.5 by 11 px in a 15.2 px box, 81 square px
// of ink). Each of the others is drawn in a view box that brings its ink to that: by its area where it is solid (the
// Apple), and by its height and a heavier line where it is an outline (the terminal, the phone: an outline that weighed
// as much as the flag would be a slab). Each ink's middle is on its box's middle; the Apple's a hair higher, for its leaf.
export function AppleMark() {
  return (
    <svg aria-hidden="true" viewBox="3.12 3.49 18.9 18.9" className="mark">
      <path d="M16.68 12.9c.02 2.3 2.02 3.06 2.04 3.07-.02.06-.32 1.1-1.05 2.17-.63.92-1.29 1.84-2.32 1.86-1.01.02-1.34-.6-2.5-.6-1.15 0-1.51.58-2.47.62-.99.04-1.74-.99-2.38-1.91-1.3-1.88-2.3-5.32-.96-7.65a3.7 3.7 0 0 1 3.15-1.91c.98-.02 1.91.66 2.5.66.6 0 1.72-.82 2.9-.7.49.02 1.88.2 2.77 1.5-.07.04-1.65.96-1.68 2.89ZM14.81 7.27c.53-.64.89-1.53.79-2.41-.76.03-1.68.51-2.23 1.15-.49.57-.92 1.47-.8 2.34.85.07 1.71-.43 2.24-1.08Z" />
    </svg>
  )
}

export function WindowsMark() {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" className="mark">
      <path d="M4 5.6 10.5 4.7v6.6H4zM11.4 4.6 20 3.4v7.9h-8.6zM4 12.2h6.5v6.6L4 17.9zM11.4 12.2H20v7.9l-8.6-1.2z" />
    </svg>
  )
}

export function LinuxMark() {
  return (
    <svg aria-hidden="true" viewBox="1.5 1.5 21 21" strokeWidth="2.2" className="mark mark--stroke">
      <path d="M5 5.5h14v13H5zM8 9l2.5 2.5L8 14M12.5 14H16" />
    </svg>
  )
}

export function MobileMark() {
  return (
    <svg aria-hidden="true" viewBox="0.75 0.75 22.5 22.5" strokeWidth="2.5" className="mark mark--stroke">
      <rect x="7" y="3.5" width="10" height="17" rx="2.2" />
      <path d="M10.5 16.4h3" />
    </svg>
  )
}

export type Os = "mac" | "windows" | "linux" | "mobile"
export type DesktopOs = Exclude<Os, "mobile">

// The key and name each desktop tab shows, so the hero follows the tab the
// visitor picks instead of staying on their own OS.
export const OS_SHORTCUTS: Record<DesktopOs, string> = {
  mac: "Option",
  windows: "Alt",
  linux: "Alt+Space",
}

export const OS_NAMES: Record<DesktopOs, string> = {
  mac: "Mac",
  windows: "Windows",
  linux: "Linux",
}

// The hero keycap's legend, in the site's lowercase keycap voice.
export const OS_KEY_LEGENDS: Record<Os, string> = {
  mac: "option",
  windows: "alt",
  linux: "alt + space",
  mobile: "option",
}

function useCopy(): [boolean, (text: string) => void] {
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1600)
    return () => clearTimeout(timer)
  }, [copied])
  return [
    copied,
    (text) => {
      void navigator.clipboard?.writeText(text).then(() => setCopied(true))
    },
  ]
}

type Arch = "x64" | "arm64"

interface Choice {
  id: string
  label: string
}

interface Row {
  label: string
  note?: string
  file?: string
  href?: string
  external?: boolean
  actionLabel?: string
  command?: string
  // A small switch inside the row, e.g. x64/ARM64 or the Linux package format.
  choices?: Choice[]
  chosen?: string
  choose?: (id: string) => void
}

type Package = "deb" | "rpm" | "nix" | "aur"

interface Choices {
  arch: Arch
  setArch: (arch: Arch) => void
  pkg: Package
  setPkg: (pkg: Package) => void
}

const ARCHES: Choice[] = [
  { id: "x64", label: "x64" },
  { id: "arm64", label: "ARM64" },
]

const OSES: { id: Os; label: string; mark: ReactNode }[] = [
  { id: "mac", label: "macOS", mark: <AppleMark /> },
  { id: "windows", label: "Windows", mark: <WindowsMark /> },
  { id: "linux", label: "Linux", mark: <LinuxMark /> },
  { id: "mobile", label: "Mobile", mark: <MobileMark /> },
]

function rows(os: Os, intelMac: boolean, { arch, setArch, pkg, setPkg }: Choices): Row[] {
  const linux = RELEASE.linux
  const archSwitch = { choices: ARCHES, chosen: arch, choose: (id: string) => setArch(id as Arch) }
  // Hex runs only on Apple silicon, so an Intel Mac gets the reason, not a download.
  if (os === "mac" && intelMac) return [{ label: "Download", note: "Requires an Apple silicon Mac" }]
  if (os === "mac")
    return [
      { label: "Download", note: "Apple silicon, macOS 15 or later", file: RELEASE.mac.url },
      { label: "Homebrew", command: RELEASE.homebrew },
    ]
  if (os === "windows")
    return [
      { label: "Installer", file: arch === "arm64" ? RELEASE.windowsArm64.url : RELEASE.windowsX64.url, ...archSwitch },
      { label: "PowerShell", command: RELEASE.windows.command },
    ]
  if (os === "mobile")
    return [
      {
        label: "iOS",
        note: "App Store, iOS 18 or later",
        href: IOS_PATH,
        external: true,
        actionLabel: "Get Hex for iOS on the App Store",
      },
      {
        label: "Android",
        note: "Hex Preview APK, Android 12 or later",
        href: ANDROID_PATH,
        actionLabel: "Get Hex Preview for Android",
      },
    ]
  const packages: (Choice & { command: string })[] = [
    { id: "deb", label: "Debian", command: linux.deb[arch] },
    { id: "rpm", label: "Fedora", command: linux.rpm[arch] },
    { id: "nix", label: "Nix", command: RELEASE.nix },
    ...(linux.aur !== undefined ? [{ id: "aur", label: "AUR", command: linux.aur }] : []),
  ]
  const chosenPackage = packages.find((entry) => entry.id === pkg) ?? packages[0]
  return [
    { label: "Script", command: linux.command },
    {
      label: "Package",
      command: chosenPackage.command,
      choices: packages,
      chosen: chosenPackage.id,
      choose: (id) => setPkg(id as Package),
    },
    { label: "Binary", file: linux.binary[arch], ...archSwitch },
  ]
}

export function osOf(platform: Platform): Os {
  if (platform.startsWith("windows")) return "windows"
  if (platform.startsWith("linux")) return "linux"
  if (platform === "mobile") return "mobile"
  return "mac"
}

const archOf = (platform: Platform): Arch => (platform.endsWith("arm64") ? "arm64" : "x64")

const ICON = { viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", strokeWidth: 1.8, strokeLinecap: "round", strokeLinejoin: "round" } as const

function CopyIcon() {
  return (
    <svg aria-hidden="true" className="stack__icon" {...ICON}>
      <rect x="8.5" y="8.5" width="11" height="11" rx="2" />
      <path d="M15.5 8.5V6.5a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2" />
    </svg>
  )
}

function CheckIcon() {
  return (
    <svg aria-hidden="true" className="stack__icon" {...ICON}>
      <path d="m5 12.5 4.5 4.5L19 7.5" />
    </svg>
  )
}

function DownloadIcon() {
  return (
    <svg aria-hidden="true" className="stack__icon" {...ICON}>
      <path d="M12 4.5v11M7 11l5 5 5-5M5 19.5h14" />
    </svg>
  )
}

function ExternalIcon() {
  return (
    <svg aria-hidden="true" className="stack__icon" {...ICON}>
      <path d="M7 17 17 7M9 7h8v8" />
    </svg>
  )
}

function ArrowRightIcon() {
  return (
    <svg aria-hidden="true" className="stack__icon" {...ICON}>
      <path d="M5 12h14M13 6l6 6-6 6" />
    </svg>
  )
}

function StackRow({ row }: { row: Row }) {
  const [copied, copy] = useCopy()
  return (
    <div className="stack__row">
      <span className="stack__label">{row.label}</span>
      <span className="stack__value">
        {row.choices && (
          <span className="stack__choices" role="group" aria-label={`${row.label} option`}>
            {row.choices.map((choice) => (
              <button
                key={choice.id}
                type="button"
                aria-pressed={choice.id === row.chosen}
                onClick={() => row.choose?.(choice.id)}
              >
                {choice.label}
              </button>
            ))}
          </span>
        )}
        {row.command !== undefined ? <code title={row.command}>{row.command}</code> : <span>{row.note}</span>}
      </span>
      {row.command === undefined && row.file === undefined && row.href === undefined ? null : row.command !== undefined ? (
        <button
          type="button"
          className="stack__action"
          onClick={() => copy(row.command!)}
          aria-label={copied ? "Copied" : `Copy ${row.label} command`}
          title={copied ? "Copied" : "Copy"}
        >
          {copied ? <CheckIcon /> : <CopyIcon />}
        </button>
      ) : row.href !== undefined ? (
        <a
          className="stack__action stack__action--primary"
          href={row.href}
          aria-label={row.actionLabel ?? `Open ${row.label}`}
          title={row.external ? "Open App Store" : "Open"}
        >
          {row.external ? <ExternalIcon /> : <ArrowRightIcon />}
        </a>
      ) : (
        <a
          className="stack__action stack__action--primary"
          href={row.file}
          aria-label={`Download ${row.label}${row.note ? ` (${row.note})` : ""}`}
          title="Download"
        >
          <DownloadIcon />
        </a>
      )}
    </div>
  )
}

// The selected tab and the panel's top edge are one outline, drawn in SVG from
// the measured tab: the tab's sides, its top, the two feet where they flare
// into the panel, and the panel's top line and corners. One path means one
// stroke weight and one anti-aliasing, with no cover patch over the canvas.
// The panel shows one platform's rows, while the slot keeps the tallest
// platform's height, so switching tabs never moves the page.
type JoinGeometry = { width: number; tabTop: number; radius: number; tabRadius: number; flare: number; leftEdge: boolean; rightEdge: boolean }

// The slide's ease, cubic-bezier(0.32, 0.72, 0, 1), solved for its y.
function easeSlide(t: number): number {
  if (t <= 0) return 0
  if (t >= 1) return 1
  const x1 = 0.32, y1 = 0.72, x2 = 0, y2 = 1
  const cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx
  const cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by
  const x = (u: number) => ((ax * u + bx) * u + cx) * u
  const y = (u: number) => ((ay * u + by) * u + cy) * u
  let u = t
  for (let i = 0; i < 8; i++) {
    const slope = (3 * ax * u + 2 * bx) * u + cx
    if (Math.abs(slope) < 1e-6) break
    const step = (x(u) - t) / slope
    if (Math.abs(step) < 1e-6) break
    u = Math.min(1, Math.max(0, u - step))
  }
  return y(u)
}

// The fill runs around the inside of the tab; the stroke runs the same way
// along its edge and out along the panel's top line to each corner.
function joinPaths(x: number, width: number, geometry: JoinGeometry): { fill: string; stroke: string } {
  const { width: panel, tabTop, radius, tabRadius, flare, leftEdge, rightEdge } = geometry
  const right = x + width
  const top = tabTop + tabRadius
  const leftRadius = leftEdge ? 0 : radius
  const rightRadius = rightEdge ? 0 : radius
  const stroke = leftEdge
    ? `M 0 0 L ${x} ${top}`
    : `M 0 ${leftRadius} A ${leftRadius} ${leftRadius} 0 0 1 ${leftRadius} 0 L ${x - flare} 0 A ${flare} ${flare} 0 0 0 ${x} ${-flare} L ${x} ${top}`
  const middle = `A ${tabRadius} ${tabRadius} 0 0 1 ${x + tabRadius} ${tabTop} L ${right - tabRadius} ${tabTop} A ${tabRadius} ${tabRadius} 0 0 1 ${right} ${top} L ${right} ${-flare}`
  const end = rightEdge
    ? `L ${right} 0 L ${panel} 0`
    : `A ${flare} ${flare} 0 0 0 ${right + flare} 0 L ${panel - rightRadius} 0 A ${rightRadius} ${rightRadius} 0 0 1 ${panel} ${rightRadius}`
  const fill = [
    `M ${x} 0`,
    `L ${x} ${top}`,
    `A ${tabRadius} ${tabRadius} 0 0 1 ${x + tabRadius} ${tabTop} L ${right - tabRadius} ${tabTop} A ${tabRadius} ${tabRadius} 0 0 1 ${right} ${top}`,
    `L ${right} ${-flare}`,
    rightEdge ? `L ${right} 0` : `A ${flare} ${flare} 0 0 0 ${right + flare} 0`,
    `L ${leftEdge ? 0 : x - flare} 0`,
    leftEdge ? "" : `A ${flare} ${flare} 0 0 0 ${x} ${-flare}`,
    "Z",
  ].filter(Boolean).join(" ")
  return { fill, stroke: `${stroke} ${middle} ${end}` }
}

function useFolderTabs(
  root: RefObject<HTMLDivElement | null>,
  list: RefObject<HTMLDivElement | null>,
  panel: RefObject<HTMLDivElement | null>,
  stacks: RefObject<HTMLDivElement | null>,
  slot: RefObject<HTMLDivElement | null>,
  fill: RefObject<SVGPathElement | null>,
  outline: RefObject<SVGPathElement | null>,
  selected: Os,
) {
  useLayoutEffect(() => {
    const element = root.current, tablist = list.current, frame = panel.current, grid = stacks.current, holder = slot.current
    const fillPath = fill.current, strokePath = outline.current
    if (!element || !tablist || !frame || !grid || !holder || !fillPath || !strokePath) return
    let drawn: { x: number; width: number } | undefined
    let frameRequest = 0
    let sliding = false
    const draw = (x: number, width: number) => {
      const tab = tablist.querySelector<HTMLElement>('[aria-selected="true"]')
      if (!tab) return
      const slotBox = holder.getBoundingClientRect(), frameBox = frame.getBoundingClientRect(), tabBox = tab.getBoundingClientRect()
      const radius = parseFloat(getComputedStyle(frame).borderTopLeftRadius) || 0
      const geometry: JoinGeometry = {
        width: slotBox.width,
        tabTop: tabBox.top - slotBox.top,
        radius,
        tabRadius: parseFloat(getComputedStyle(tab).borderTopLeftRadius) || 0,
        flare: parseFloat(getComputedStyle(element).fontSize) * 0.5,
        leftEdge: x < 1,
        rightEdge: x + width > slotBox.width - 1,
      }
      const paths = joinPaths(x, width, geometry)
      fillPath.setAttribute("d", paths.fill)
      strokePath.setAttribute("d", paths.stroke)
    }
    const place = (animate: boolean) => {
      const tab = tablist.querySelector<HTMLElement>('[aria-selected="true"]')
      if (!tab) return
      const slotBox = holder.getBoundingClientRect(), tabBox = tab.getBoundingClientRect(), frameBox = frame.getBoundingClientRect()
      const target = { x: tabBox.left - slotBox.left, width: tabBox.width }
      const edges: string[] = []
      if (target.x < 2) edges.push("start")
      if (frameBox.right - tabBox.right < 2) edges.push("end")
      element.dataset.edge = edges.join(" ")
      tablist.dataset.measured = ""
      const heights = [...grid.children].map((child) => (child as HTMLElement).offsetHeight)
      grid.style.setProperty("--stack-h", `${heights[OSES.findIndex((entry) => entry.id === selected)] ?? 0}px`)
      holder.style.minHeight = `${frame.offsetHeight - grid.offsetHeight + Math.max(...heights)}px`

      if (!drawn || !animate || sliding) {
        drawn = target
        draw(target.x, target.width)
        return
      }
      const from = drawn
      const started = performance.now()
      sliding = true
      cancelAnimationFrame(frameRequest)
      const step = (now: number) => {
        const t = Math.min(1, (now - started) / 280)
        const k = easeSlide(t)
        draw(from.x + (target.x - from.x) * k, from.width + (target.width - from.width) * k)
        if (t < 1) frameRequest = requestAnimationFrame(step)
        else {
          sliding = false
          drawn = target
        }
      }
      frameRequest = requestAnimationFrame(step)
    }
    place(element.dataset.animate !== undefined)
    // Tab widths change when Inter finishes loading or the viewport resizes.
    const observer = new ResizeObserver(() => {
      if (!sliding) place(false)
    })
    observer.observe(element)
    document.fonts?.ready.then(() => {
      if (!sliding) place(false)
    })
    return () => {
      observer.disconnect()
      cancelAnimationFrame(frameRequest)
    }
  }, [root, list, panel, stacks, slot, fill, outline, selected])
}

// Every OS, architecture, and package for a visitor without scripts, because
// the tabs and the switches inside a row are buttons. It is hidden whenever
// scripts run; index.html's <noscript> stylesheet shows it and hides the
// switcher.
interface PlainRow {
  label: string
  note?: string
  file?: string
  href?: string
  linkLabel?: string
  accessibleName?: string
  command?: string
  // The architecture a download is for, read into its accessible name.
  arch?: string
}

const PLAIN_OSES: { id: Os; label: string; rows: PlainRow[] }[] = [
  {
    id: "mac",
    label: "macOS",
    rows: [
      { label: "Download", note: "Apple silicon, macOS 15 or later", file: RELEASE.mac.url },
      { label: "Homebrew", command: RELEASE.homebrew },
    ],
  },
  {
    id: "windows",
    label: "Windows",
    rows: [
      { label: "Installer x64", arch: "x64", file: RELEASE.windowsX64.url },
      { label: "Installer ARM64", arch: "ARM64", file: RELEASE.windowsArm64.url },
      { label: "PowerShell", command: RELEASE.windows.command },
    ],
  },
  {
    id: "linux",
    label: "Linux",
    rows: [
      { label: "Script", command: RELEASE.linux.command },
      { label: "Debian x64", command: RELEASE.linux.deb.x64 },
      { label: "Debian ARM64", command: RELEASE.linux.deb.arm64 },
      { label: "Fedora x64", command: RELEASE.linux.rpm.x64 },
      { label: "Fedora ARM64", command: RELEASE.linux.rpm.arm64 },
      ...(RELEASE.linux.aur === undefined ? [] : [{ label: "AUR", command: RELEASE.linux.aur }]),
      { label: "Nix", command: RELEASE.nix },
      { label: "Binary x64", arch: "x64", file: RELEASE.linux.binary.x64 },
      { label: "Binary ARM64", arch: "ARM64", file: RELEASE.linux.binary.arm64 },
    ],
  },
  {
    id: "mobile",
    label: "Mobile",
    rows: [
      {
        label: "iOS",
        note: "App Store, iOS 18 or later",
        href: IOS_PATH,
        linkLabel: "App Store",
        accessibleName: "Get Hex for iOS on the App Store",
      },
      {
        label: "Android",
        note: "Hex Preview APK, Android 12 or later",
        href: ANDROID_PATH,
        linkLabel: "Hex Preview",
        accessibleName: "Get Hex Preview for Android",
      },
    ],
  },
]

// "Download Hex for Windows x64", and just macOS without an architecture.
function downloadName(platform: string, arch: string | undefined): string {
  return arch === undefined ? `Download Hex for ${platform}` : `Download Hex for ${platform} ${arch}`
}

function PlainInstall() {
  return (
    <div className="install__plain">
      <p className="install__plain-note">JavaScript is off, so every platform is listed.</p>
      {PLAIN_OSES.map((platform) => {
        const heading = `install-plain-${platform.id}`
        return (
          <section key={platform.id} className="stack" aria-labelledby={heading}>
            <h2 className="stack__title" id={heading}>
              {platform.label}
            </h2>
            {platform.rows.map((row) => (
              <div key={row.label} className="stack__row">
                <span className="stack__label">{row.label}</span>
                <span className="stack__value">
                  {row.command === undefined ? (
                    <>
                      {row.note !== undefined && <span>{row.note}</span>}
                      <a
                        className="stack__link"
                        href={row.href ?? row.file}
                        aria-label={row.accessibleName ?? downloadName(platform.label, row.arch)}
                      >
                        {row.linkLabel ?? "Download"}
                      </a>
                    </>
                  ) : (
                    <code title={row.command}>{row.command}</code>
                  )}
                </span>
              </div>
            ))}
          </section>
        )
      })}
    </div>
  )
}

export default function Download({
  platform,
  os,
  onChooseOs,
}: {
  platform: Platform
  // The selected tab is the page's, so the hero's key and copy follow it.
  os: Os
  onChooseOs(os: Os): void
}) {
  const [chosenArch, setArch] = useState<Arch>()
  const arch = chosenArch ?? archOf(platform)
  const [pkg, setPkg] = useState<Package>("deb")
  const choices = { arch, setArch, pkg, setPkg }
  const install = useRef<HTMLDivElement>(null)
  const tabs = useRef<HTMLDivElement>(null)
  const panel = useRef<HTMLDivElement>(null)
  const stacks = useRef<HTMLDivElement>(null)
  const slot = useRef<HTMLDivElement>(null)
  const joinFill = useRef<SVGPathElement>(null)
  const joinStroke = useRef<SVGPathElement>(null)
  useFolderTabs(install, tabs, panel, stacks, slot, joinFill, joinStroke, os)

  const choose = (next: Os, animate: boolean) => {
    if (animate && install.current) install.current.dataset.animate = ""
    onChooseOs(next)
  }

  // A tablist moves with the arrow keys, Home and End.
  const move = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const index = OSES.findIndex((entry) => entry.id === os)
    const last = OSES.length - 1
    const next =
      event.key === "ArrowRight" ? (index === last ? 0 : index + 1)
      : event.key === "ArrowLeft" ? (index === 0 ? last : index - 1)
      : event.key === "Home" ? 0
      : event.key === "End" ? last
      : -1
    if (next < 0) return
    event.preventDefault()
    choose(OSES[next].id, true)
    tabs.current?.querySelectorAll<HTMLElement>('[role="tab"]')[next]?.focus()
  }

  return (
    <div className="hero__action install install--a" data-avoid ref={install}>
      {/* The tabs sit on the panel's top edge: the selected one opens into it. */}
      <div className="install__os" role="tablist" aria-label="Operating system" ref={tabs} onKeyDown={move}>
        {OSES.map((entry) => (
          <button
            key={entry.id}
            id={`install-tab-${entry.id}`}
            type="button"
            role="tab"
            tabIndex={entry.id === os ? 0 : -1}
            aria-selected={entry.id === os}
            aria-controls={`install-panel-${entry.id}`}
            onClick={() => choose(entry.id, true)}
          >
            {entry.mark}
            <span>{entry.label}</span>
          </button>
        ))}
      </div>
      {/* The panel shows one platform's rows; the slot keeps the tallest
          platform's height, so switching tabs never moves the page. */}
      <div className="install__slot" ref={slot}>
        <div className="install__panel" ref={panel}>
          <div className="install__stacks" ref={stacks}>
            {OSES.map((entry) => (
              <div
                key={entry.id}
                id={`install-panel-${entry.id}`}
                className="stack"
                role="tabpanel"
                aria-labelledby={`install-tab-${entry.id}`}
                data-active={entry.id === os ? "" : undefined}
                inert={entry.id !== os}
              >
                {rows(entry.id, platform === "mac-intel", choices).map((row) => (
                  <StackRow key={row.label} row={row} />
                ))}
              </div>
            ))}
          </div>
        </div>
        <svg className="install__join" aria-hidden="true">
          <path ref={joinFill} className="install__join-fill" />
          <path ref={joinStroke} className="install__join-stroke" />
        </svg>
      </div>
      <PlainInstall />
    </div>
  )
}
