// bun scripts/annotate/wasm.ts, from site/. The ordinary site build uses
// the checked-in binaries. Rebuild both together: the score, poses and
// page use the same timing and voice tables.
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const tmp = mkdtempSync(join(tmpdir(), "hex-annotate-"))
const compiler = [process.env.BLOOD || "blood-0.0.2", "--db", join(tmp, "store")]
const optimize = [
  "bunx", "--package", "binaryen@123.0.0", "wasm-opt", "-Oz",
  "--enable-bulk-memory", "--enable-sign-ext", "--enable-nontrapping-float-to-int", "--enable-simd",
]
const modules = [
  ["studio.lacquer", "studio.wasm"],
  ["hexsfx.sfx_render", "annotate-sfx.wasm"],
] as const

function run(...cmd: string[]) {
  const result = Bun.spawnSync(cmd, { cwd: tmp, stdout: "inherit", stderr: "inherit" })
  if (!result.success) throw new Error(`${cmd[0]} failed (${result.exitCode})`)
}

try {
  run(...compiler, "load", import.meta.dir)
  for (const [entry, file] of modules) {
    const path = join(tmp, file)
    run(...compiler, "build", entry, "--target", "wasm32-unknown-unknown", "--cdylib", "-o", path)
    run(...optimize, path, "-o", path)
    const bytes = readFileSync(path)
    const module = new WebAssembly.Module(bytes)
    const imports = WebAssembly.Module.imports(module)
    if (imports.length) throw Error(`${file} needs host imports: ${imports.map(i => i.name).join(", ")}`)
    const { exports } = new WebAssembly.Instance(module, {})
    for (const name of ["memory", "blood_alloc", "blood_free"]) {
      if (!(name in exports)) throw Error(`${file} has no ${name}`)
    }
    console.log(`${file}: ${bytes.length} bytes, ${Object.keys(exports).length} exports`)
  }
  for (const [, file] of modules) {
    copyFileSync(join(tmp, file), join(import.meta.dir, "../../public/annotate", file))
  }
} finally {
  rmSync(tmp, { force: true, recursive: true })
}
