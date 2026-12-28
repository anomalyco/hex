// The Blood Hex beta page at /hex/blood/: a standalone direct-link page in
// public/blood/. It lives at its trailing-slash address so ./numbers.js and
// ./vials.js resolve, keeps plain-text data-n values in sync with numbers.js,
// and stays compact for Workers static assets.
import { getWorkerAssetsDir } from "@cloudflare/build-output-utils"
import { expect, test } from "bun:test"
import { existsSync, readFileSync, statSync } from "node:fs"
import { join, resolve } from "node:path"
import { lookup, release } from "./public/blood/numbers.js"
import worker from "./worker"

const root = resolve(import.meta.dirname)
const dir = join(root, "public/blood")
const html = readFileSync(join(dir, "index.html"), "utf8")
const FILES = ["index.html", "numbers.js", "vials.js", "favicon.svg", "og.png"]

function decode(text: string): string {
  return text
    .replace(/&nbsp;/g, "\u00a0")
    .replace(/&times;/g, "×")
    .replace(/&amp;/g, "&")
    .replace(/&middot;/g, "·")
    .replace(/\s+/g, " ")
    .trim()
}

function environment(host = "anoma.ly") {
  return {
    ASSETS: {
      fetch: (request: Request) => {
        const pathname = new URL(request.url).pathname
        if (pathname === "/blood/" || pathname === "/blood/index.html") {
          return Promise.resolve(new Response(html, { headers: { "Content-Type": "text/html; charset=utf-8" } }))
        }
        return Promise.resolve(new Response("Not found", { status: 404 }))
      },
    },
    FILES: { get: () => Promise.resolve(null), head: () => Promise.resolve(null) },
    CANONICAL_HOST: host,
  } as unknown as Parameters<typeof worker.fetch>[1]
}

test("/hex/blood redirects to its trailing-slash address", async () => {
  const response = await worker.fetch(new Request("https://anoma.ly/hex/blood?x=1"), environment())
  expect(response.status).toBe(301)
  expect(response.headers.get("Location")).toBe("https://anoma.ly/hex/blood/?x=1")
})

test("/hex/beta and /hex/beta/ redirect to /hex/blood/", async () => {
  for (const path of ["/hex/beta", "/hex/beta/"]) {
    const response = await worker.fetch(new Request(`https://anoma.ly${path}`), environment())
    expect(response.status).toBe(302)
    expect(response.headers.get("Location")).toBe("https://anoma.ly/hex/blood/")
  }
})

test("/hex/blood/ serves index.html with beta.12, canonical, and social tags", async () => {
  const response = await worker.fetch(new Request("https://anoma.ly/hex/blood/"), environment())
  expect(response.status).toBe(200)
  expect(response.headers.get("Content-Security-Policy")).toBeNull()
  expect(response.headers.get("X-Content-Type-Options")).toBe("nosniff")
  expect(response.headers.get("X-Robots-Tag")).toBeNull()
  const body = await response.text()
  expect(body).toContain("4.0.0-beta.12")
  expect(body).toContain('<link rel="canonical" href="https://anoma.ly/hex/blood/">')
  expect(body).toContain('<meta property="og:url" content="https://anoma.ly/hex/blood/">')
  expect(body).toContain('<meta property="og:image" content="https://anoma.ly/hex/blood/og.png">')
  expect(body).toContain('<meta name="twitter:card" content="summary_large_image">')
  expect(body).toContain('<meta name="twitter:image" content="https://anoma.ly/hex/blood/og.png">')

  const preview = await worker.fetch(new Request("https://dev.anoma.ly/hex/blood/"), environment("dev.anoma.ly"))
  expect(preview.headers.get("X-Robots-Tag")).toBe("noindex, nofollow")
})

test("every data-n value in index.html matches numbers.js", () => {
  expect(release.version).toBe("4.0.0-beta.12")
  const matches = [...html.matchAll(/<([a-z0-9]+)\b[^>]*\bdata-n="([^"]+)"[^>]*>([\s\S]*?)<\/\1>/gi)]
  expect(matches.length).toBe(51)
  const drift: string[] = []
  for (const [, , key, inner] of matches) {
    const expected = lookup(key)
    if (expected === null) {
      drift.push(`${key}: missing from numbers.js`)
      continue
    }
    const actual = decode(inner)
    const want = expected.replace(/\s+/g, " ").trim()
    if (actual !== want) drift.push(`${key}: "${actual}" != "${want}"`)
  }
  expect(drift).toEqual([])
})

test("ships only the expected files, a 1200x630 og.png, and stays under 350 KB", () => {
  const shipped = [...new Bun.Glob("**/*").scanSync({ cwd: dir, dot: true })].sort()
  expect(shipped).toEqual([...FILES].sort())
  let total = 0
  for (const file of FILES) total += statSync(join(dir, file)).size
  expect(total).toBeLessThan(350 * 1024)

  const png = readFileSync(join(dir, "og.png"))
  expect(png.subarray(0, 8).toString("hex")).toBe("89504e470d0a1a0a")
  expect(png.readUInt32BE(16)).toBe(1200)
  expect(png.readUInt32BE(20)).toBe(630)
})

test("built output includes all /hex/blood/ assets when built", () => {
  if (!existsSync(join(root, ".cloudflare/output"))) return
  const out = join(getWorkerAssetsDir(root), "blood")
  for (const file of FILES) expect(existsSync(join(out, file))).toBe(true)
})