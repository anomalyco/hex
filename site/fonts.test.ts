// The mono face is OpenMono (public/fonts/: ten subset files, their stylesheet,
// and the licence that must ship beside them). Every page links the one
// stylesheet, every mono stack starts with the face, and a page that has code
// asks for the Regular with the page.
import { expect, test } from "bun:test"
import { existsSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { PRIVACY_PATH, renderPrivacy } from "./src/iphone"
import { renderMcp } from "./src/mcp"
import { finishMeetings } from "./src/meetings-page"

const ORIGIN = "https://anoma.ly/hex"
const root = import.meta.dirname
const read = (path: string) => readFileSync(join(root, path), "utf8")
const SHEET = '<link rel="stylesheet" href="/hex/fonts/openmono.css">'
const PRELOAD = '<link rel="preload" as="font" type="font/woff2" crossorigin href="/hex/fonts/openmono-400-basic.woff2">'

test("the font's stylesheet names only files that ship, with the licence", () => {
  const files = [...read("./public/fonts/openmono.css").matchAll(/url\("([^"]+)"\)/g)].map((match) => match[1])
  expect(files.length).toBe(10)
  for (const file of files) expect({ file, ships: existsSync(join(root, "public/fonts", file)) }).toEqual({ file, ships: true })
  expect(read("./public/fonts/OFL.txt")).toContain("SIL OPEN FONT LICENSE Version 1.1")
})

test("every page links the stylesheet once, and a page with code preloads the Regular", () => {
  const mcp = renderMcp(ORIGIN)
  expect(mcp.split(SHEET).length - 1).toBe(1)
  expect(mcp.split(PRELOAD).length - 1).toBe(1)
  const privacy = renderPrivacy(ORIGIN)
  expect({ path: PRIVACY_PATH, sheet: privacy.split(SHEET).length - 1, preload: privacy.includes(PRELOAD) }).toEqual({ path: PRIVACY_PATH, sheet: 1, preload: false })
  // The showcase is imported as it ships; the build gives its --mono the face.
  const meetings = finishMeetings(read("./public/meetings/index.html"), ORIGIN)
  expect(meetings.split(SHEET).length - 1).toBe(1)
  expect(meetings).toContain(':root { --mono: "OpenMono", ui-monospace,')
  // The home page links both from index.html: its install rows are in the first screen.
  const home = read("./index.html")
  expect(home).toContain('<link rel="stylesheet" href="%BASE_URL%fonts/openmono.css" />')
  expect(home).toContain('<link rel="preload" as="font" type="font/woff2" crossorigin href="%BASE_URL%fonts/openmono-400-basic.woff2" />')
})

test("every mono stack starts with OpenMono", () => {
  for (const path of ["./src/styles.css", "./src/intent.ts", "./src/mcp.ts", "./src/labs.ts", "./src/meetings-page.ts", "./src/shout/cards.js"]) {
    const stacks = read(path).match(/[^\n;{]*ui-monospace[^\n;]*/g) ?? []
    expect({ path, stacks: stacks.length > 0 }).toEqual({ path, stacks: true })
    for (const stack of stacks) expect({ path, stack, first: stack.includes('"OpenMono", ui-monospace') }).toEqual({ path, stack, first: true })
  }
})
