import { describe, expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

const mainJs = readFileSync(resolve(import.meta.dir, "src/shout/main.js"), "utf8")

describe("shout hero reduced motion", () => {
  test("does not trap prefers-reduced-motion visitors in the opening 16 s calm loop", () => {
    expect(mainJs).not.toContain('reduced && clock >= arcAt("clipped")')
    expect(mainJs).not.toContain("if (reduced) return 0.06")
  })

  test("keeps camera shake, tremble, and screen-shatter disabled under reduced motion", () => {
    expect(mainJs).toContain("const calm = reduced ? 0 : 1")
    expect(mainJs).toContain("setTimeout0(F.dizzy - F.end, startDizzyExhale)")
  })
})