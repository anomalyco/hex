// Finishes the Hex Annotate launch page in the built site (public/annotate/
// copied by Vite): writes its canonical address and social tags for this
// mode's origin into index.html, adds the crawlable section, title, and
// structured data (src/annotate-page.ts), and refuses a file Workers static
// assets can't serve.
//
//   bun scripts/annotate/build.ts --mode dev
import { getWorkerAssetsDir } from "@cloudflare/build-output-utils"
import { readFileSync, statSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { parseArgs } from "node:util"
import { canonicalOriginForMode } from "../../src/base"
import { finishAnnotate } from "../../src/annotate-page"
import data from "../../src/release-data.json"
import { ANNOTATE_CARD, ANNOTATE_DIR, annotateHead, runtimeFiles, stripHead } from "./bundle"

const { values } = parseArgs({ options: { mode: { type: "string" } } })
const origin = canonicalOriginForMode(values.mode)
const dir = join(getWorkerAssetsDir(resolve(import.meta.dirname, "../..")), ANNOTATE_DIR)

const bundle = runtimeFiles(dir)
if (bundle.missing.length) throw new Error(`Annotate names files it doesn't have: ${bundle.missing.map((m) => `${m.from} → ${m.ref}`).join(", ")}`)
// Workers static assets serve files up to 25 MiB.
const LIMIT = 25 * 1024 * 1024
let bytes = 0
for (const file of [...bundle.files, ANNOTATE_CARD]) {
  const size = statSync(join(dir, file)).size
  if (size > LIMIT) throw new Error(`annotate/${file} is ${size} bytes, over the 25 MiB asset limit`)
  bytes += size
}

const index = join(dir, "index.html")
const html = stripHead(readFileSync(index, "utf8"))
if (!html.includes("</head>")) throw new Error("annotate/index.html has no </head>")
writeFileSync(index, finishAnnotate(html.replace("</head>", `${annotateHead(origin)}</head>`), origin).replaceAll("__HEX_VERSION__", data.version))
console.log(`Annotate: ${bundle.files.length + 1} files, ${(bytes / 1024 / 1024).toFixed(2)} MiB.`)
