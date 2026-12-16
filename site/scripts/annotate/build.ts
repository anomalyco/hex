// Finishes the Hex Annotate launch page in the built site (public/annotate/
// copied by Vite): writes its canonical address and social tags for this
// mode's origin into index.html, adds the crawlable section, title, and
// structured data (src/annotate-page.ts), and enforces the page budget.
//
//   bun scripts/annotate/build.ts --mode dev
import { getWorkerAssetsDir } from "@cloudflare/build-output-utils"
import { readFileSync, unlinkSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { parseArgs } from "node:util"
import { canonicalOriginForMode } from "../../src/base"
import { finishAnnotate } from "../../src/annotate-page"
import data from "../../src/release-data.json"
import { ANNOTATE_DIR, annotateHead, browserAssets, packedPreloads, runtimeFiles, stripHead } from "./bundle"

const { values } = parseArgs({ options: { mode: { type: "string" } } })
const origin = canonicalOriginForMode(values.mode)
const dir = join(getWorkerAssetsDir(resolve(import.meta.dirname, "../..")), ANNOTATE_DIR)

const bundle = runtimeFiles(dir)
if (bundle.missing.length) throw new Error(`Annotate names files it doesn't have: ${bundle.missing.map((m) => `${m.from} → ${m.ref}`).join(", ")}`)

const index = join(dir, "index.html")
const html = packedPreloads(stripHead(readFileSync(index, "utf8")))
if (!html.includes("</head>")) throw new Error("annotate/index.html has no </head>")
const page = finishAnnotate(html.replace("</head>", `${annotateHead(origin)}</head>`), origin).replaceAll("__HEX_VERSION__", data.version)

// Count the finished HTML and the exact bytes we'll write (before HTTP compression).
const assets = await browserAssets(dir, bundle.files)
let bytes = Buffer.byteLength(page)
for (const asset of assets.values()) bytes += asset.size
if (bytes >= 1024 * 1024) throw new Error(`Annotate is ${bytes} bytes. Keep the finished page under 1 MiB.`)

// Replace only Vite's verbatim copies in the generated assets tree.
for (const [file, output] of assets) if (/\.(?:js|css|bin|pack)$/.test(file)) await Bun.write(join(dir, file), output)
for (const file of bundle.files) if (/\.(js|wasm)$/.test(file) && !assets.has(file)) unlinkSync(join(dir, file))
writeFileSync(index, page)
console.log(`Annotate: ${assets.size + 1} files, ${bytes} bytes.`)
