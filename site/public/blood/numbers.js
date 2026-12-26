// Every published number lives here. For the next beta, edit this file and re-check the page:
// index.html repeats these values as plain text for search engines and readers without scripts,
// and opening the page on localhost lists any spot where the two disagree.

// TODO(beta.6): Version is bumped to 4.0.0-beta.6 for the draft page, while `pairs` below still
// hold the published 4.0.0-beta.5 measurements (no invented beta.6 sizes). Once release.yml
// publishes 4.0.0-beta.6:
//   1. Replace `pairs.{bundle,binary,dmg,zip,libs,build}.blood` (and any re-measured memory/CLI
//      rows) with exact beta.6 values, and mirror them into index.html's `data-n` text + meta tags.
//   2. Fill in `downloads[*].sizeMb` below (in MB, 1 decimal) for Windows and Linux, and verify
//      `macos-arm64-dmg` (derived from `pairs.dmg.blood`).
//   3. If `pairs.build.blood` is updated from beta.6's release.yml (runs-on: blacksmith-6vcpu-macos-26),
//      update footnote 3 in index.html from the 4.0.0-beta.5 3-vCPU runner note to a 6-vCPU runner.
//   4. Update `site/blood.test.ts` version assertions from "4.0.0-beta.5" to "4.0.0-beta.6".
//   5. Re-render `site/public/blood/og.png` (1200x630).
export const release = {
  version: "4.0.0-beta.6",
  baseline: "Rust Hex 3.9.1 / dev-2388",
}

// Blood Hex against Rust Hex (macOS Apple silicon). The smaller number wins every time.
// TODO(beta.6): Update `.blood` values below once 4.0.0-beta.6 artifacts are published.
export const pairs = {
  bundle: { blood: 23.4, rust: 125.4, unit: "MB", digits: 1, win: "smaller" },
  binary: { blood: 13.9, rust: 124.1, unit: "MB", digits: 1, win: "smaller" },
  dmg: { blood: 13.1, rust: 49.8, unit: "MB", digits: 1, win: "smaller" },
  zip: { blood: 12.2, rust: 48.9, unit: "MB", digits: 1, win: "smaller" },
  libs: { blood: 32, rust: 70, unit: "", digits: 0, win: "fewer" },
  build: { blood: 54, rust: 351, unit: "s", digits: 0, win: "faster" },
  clip12: { blood: 132.9, rust: 529.3, unit: "ms", digits: 1, win: "faster", infer: { blood: 54, rust: 121 } },
  clip59: { blood: 246.0, rust: 831.3, unit: "ms", digits: 1, win: "faster", infer: { blood: 171, rust: 438 } },
  hit: { blood: 16.8, rust: 103.3, unit: "ms", digits: 1, win: "faster" },
  miss: { blood: 10.9, rust: 104.2, unit: "ms", digits: 1, win: "faster" },
  idle: { blood: 21.9, rust: 46.4, unit: "MB", digits: 1, win: "less" },
  peak: { blood: 22.1, rust: 187.2, unit: "MB", digits: 1, win: "less" },
}

const RELEASE_BASE = "https://anoma.ly/release/hex/desktop/beta"

// Direct beta-channel downloads. `sizeMb: null` hides the size badge until exact beta.6 sizes land.
// TODO(beta.6): Fill in exact published `sizeMb` (1 decimal) for each artifact after release.yml.
export const downloads = {
  "macos-arm64-dmg": {
    url: `${RELEASE_BASE}/macos-arm64-dmg`,
    label: "Download for macOS",
    meta: "macOS 15+ · Apple silicon · Signed & notarized",
    sizeMb: pairs.dmg.blood, // TODO(beta.6): currently 4.0.0-beta.5 DMG size via pairs.dmg.blood
  },
  "windows-x64-zip": {
    url: `${RELEASE_BASE}/windows-x64-zip`,
    label: "Download for Windows",
    meta: "Windows 10/11 · x64 · Signed ZIP",
    sizeMb: null, // TODO(beta.6): exact windows-x64-zip size in MB
  },
  "linux-x64-deb": {
    url: `${RELEASE_BASE}/linux-x64-deb`,
    label: "Download for Linux",
    meta: "Linux x64 · .deb · Ubuntu 24.04+ / Debian",
    sizeMb: null, // TODO(beta.6): exact linux-x64-deb size in MB
    install: `curl -fLo /tmp/hex.deb ${RELEASE_BASE}/linux-x64-deb && sudo apt install /tmp/hex.deb`,
  },
  "linux-x64-tar": {
    url: `${RELEASE_BASE}/linux-x64-tar`,
    label: "Download for Linux",
    meta: "Linux x64 · .tar.gz",
    sizeMb: null, // TODO(beta.6): exact linux-x64-tar size in MB
  },
  "linux-arm64-deb": {
    url: `${RELEASE_BASE}/linux-arm64-deb`,
    label: "Download for Linux",
    meta: "Linux arm64 · .deb · Ubuntu 24.04+ / Debian",
    sizeMb: null, // TODO(beta.6): exact linux-arm64-deb size in MB
    install: `curl -fLo /tmp/hex.deb ${RELEASE_BASE}/linux-arm64-deb && sudo apt install /tmp/hex.deb`,
  },
  "linux-arm64-tar": {
    url: `${RELEASE_BASE}/linux-arm64-tar`,
    label: "Download for Linux",
    meta: "Linux arm64 · .tar.gz",
    sizeMb: null, // TODO(beta.6): exact linux-arm64-tar size in MB
  },
}

// Shipped in beta.3, measured inside the warm app (M5 Max, interleaved ABBA). Milliseconds.
export const next = {
  version: "beta.3",
  decode: [
    { clip: "2.5 s", from: "2.61", to: "0.47" },
    { clip: "11.8 s", from: "8.38", to: "1.63" },
    { clip: "58.8 s", from: "32.7", to: "6.80" },
  ],
  total: [
    { clip: "2.5 s", from: "26.5", to: "7.3" },
    { clip: "11.8 s", from: "39.4", to: "16.2" },
    { clip: "58.8 s", from: "127.8", to: "70.4" },
  ],
}

const NB = "\u00a0"
export const plain = (value, digits) => value.toFixed(digits)
export const withUnit = (p, value) => plain(value, p.digits) + (p.unit ? NB + p.unit : "")

// bundle.blood → 24.3 MB, bundle.less → 101.1 MB, bundle.x → 5.2×
export function lookup(path) {
  if (path === "version") return release.version
  const [key, field] = path.split(".")
  const p = pairs[key]
  if (!p) return null
  if (field === "x") return (p.rust / p.blood).toFixed(1) + "×"
  if (field === "less") return withUnit(p, p.rust - p.blood)
  if (field === "infer-blood") return p.infer.blood + NB + p.unit
  if (field === "infer-rust") return p.infer.rust + NB + p.unit
  return withUnit(p, p[field])
}

export function bindNumbers(root = document) {
  const drift = []
  const put = (el, name, text) => {
    if (text === null || el.textContent === text) return
    if (el.textContent.replace(/\s/g, " ").trim() !== text.replace(/\s/g, " ")) drift.push(`${name}: "${el.textContent.trim()}" is now "${text}"`)
    el.textContent = text
  }
  for (const el of root.querySelectorAll("[data-n]")) put(el, el.dataset.n, lookup(el.dataset.n))
  for (const cell of root.querySelectorAll("[data-next]")) {
    const [kind, i] = cell.dataset.next.split(".")
    const { from, to } = next[kind][i]
    put(cell.querySelector("s"), cell.dataset.next, from)
    put(cell.querySelector("b"), cell.dataset.next, to + NB + "ms")
    cell.style.setProperty("--share", ((to / from) * 100).toFixed(1) + "%")
  }
  for (const row of root.querySelectorAll("#ledger tr[style]")) {
    const p = pairs[row.querySelector("[data-n]")?.dataset.n.split(".")[0]]
    if (p) row.style.setProperty("--share", ((p.blood / p.rust) * 100).toFixed(1) + "%")
  }
  if (drift.length && /^(localhost|127\.)/.test(location.hostname)) console.info("index.html has older numbers than numbers.js:\n" + drift.join("\n"))
}

const PLATFORMS = ["mac", "mac-intel", "windows-x64", "windows-arm64", "linux", "linux-arm64"]

function platformOverride() {
  const value = new URLSearchParams(location.search).get("platform")
  return PLATFORMS.includes(value) ? value : null
}

function guessPlatform() {
  const forced = platformOverride()
  if (forced) return forced
  const agent = navigator.userAgent || ""
  const data = navigator.userAgentData
  const hint = data?.platform || ""
  if (/iPhone|iPod|iPad|Android/.test(agent) || data?.mobile) return "mac"
  if (/Macintosh/.test(agent) && navigator.maxTouchPoints > 1) return "mac"
  if (/Windows/.test(agent) || hint === "Windows") {
    return /\bARM64\b|\baarch64\b/i.test(agent) ? "windows-arm64" : "windows-x64"
  }
  if (/Mac OS X|Macintosh/.test(agent) || hint === "macOS") return "mac"
  if (/Linux|X11|CrOS/.test(agent) || hint === "Linux") {
    return /\baarch64\b|\barmv8/i.test(agent) ? "linux-arm64" : "linux"
  }
  return "mac"
}

async function refinePlatform(guess) {
  if (platformOverride()) return guess
  const data = navigator.userAgentData
  if (!data?.getHighEntropyValues) return guess
  try {
    const { architecture } = await data.getHighEntropyValues(["architecture"])
    if (guess.startsWith("windows") && architecture) return architecture === "arm" ? "windows-arm64" : "windows-x64"
    if (guess.startsWith("linux") && architecture) return architecture === "arm" ? "linux-arm64" : "linux"
    if (guess === "mac" && architecture === "x86") return "mac-intel"
  } catch {
    // Client hints are optional; keep the initial guess.
  }
  return guess
}

export function bindDownloads(root = document) {
  const btn = root.querySelector("[data-dl-primary]")
  const label = root.querySelector("[data-dl-label]")
  const size = root.querySelector("[data-dl-size]")
  const meta = root.querySelector("[data-dl-meta]")
  const heroCmd = root.querySelector("[data-dl-cmd]")
  const heroCmdCode = heroCmd?.querySelector("code")

  const apply = (platform) => {
    const key =
      platform === "windows-x64" || platform === "windows-arm64"
        ? "windows-x64-zip"
        : platform === "linux-arm64"
          ? "linux-arm64-deb"
          : platform === "linux"
            ? "linux-x64-deb"
            : "macos-arm64-dmg"
    const entry = downloads[key]
    if (btn) btn.setAttribute("href", entry.url)
    if (label) label.textContent = entry.label
    if (size) {
      if (typeof entry.sizeMb === "number") {
        size.textContent = plain(entry.sizeMb, 1) + NB + "MB"
        size.hidden = false
      } else {
        size.hidden = true
      }
    }
    if (meta) {
      if (platform === "windows-arm64") {
        meta.textContent = "Windows 10/11 · x64 (ARM64 coming soon) · Signed ZIP"
      } else if (platform === "mac-intel") {
        meta.textContent = "macOS 15+ · Apple silicon required · Signed & notarized"
      } else {
        meta.textContent = entry.meta
      }
    }
    if (heroCmd && heroCmdCode) {
      if (entry.install) {
        heroCmdCode.textContent = entry.install
        heroCmd.hidden = false
      } else {
        heroCmd.hidden = true
      }
    }
    for (const link of root.querySelectorAll("[data-dl-key]")) {
      link.toggleAttribute("data-current", link.dataset.dlKey === key)
    }
  }

  for (const copyBtn of root.querySelectorAll("[data-copy-cmd]")) {
    copyBtn.addEventListener("click", () => {
      const code = copyBtn.closest(".cmd")?.querySelector("code")?.textContent?.trim()
      if (!code || !navigator.clipboard) return
      navigator.clipboard.writeText(code).then(() => {
        const prev = copyBtn.textContent
        copyBtn.textContent = "Copied"
        setTimeout(() => { copyBtn.textContent = prev }, 1500)
      }).catch(() => {})
    })
  }

  const initial = guessPlatform()
  apply(initial)
  refinePlatform(initial).then((refined) => {
    if (refined !== initial) apply(refined)
  })
}
