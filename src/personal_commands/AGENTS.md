# Hex Custom Transformations

<!-- Hex writes this file and replaces it when it changes. -->

This folder configures custom text transformations for Hex. Edit `hex.config.ts` (or `hex.config.js`; keep only one). `hex.d.ts` types `@hex/commands` and is managed by Hex.

Hex runs the config in an embedded QuickJS engine and hot-reloads after local `.ts`/`.js`/`.json` edits (type annotations are erased in place; enums, namespaces, parameter properties, and `import x = require()` are unsupported). No Node, Bun, or npm packages are used.

- Allowed imports: `@hex/commands`, `node:child_process` (`exec`, `execFile`), `node:util` (`promisify`), and relative files (`./lib.ts`, `./data.json`).
- `fetch` and `node:child_process` run only after you approve the config in Hex's Output pane (pass dictated text via `execFile` args/`input`, never a shell string).
- Check types locally with `npx -y -p typescript tsc`. Full contract, limits, and examples: https://anoma.ly/hex/docs/transforms

```ts
import { defineHexConfig } from "@hex/commands"

export default defineHexConfig({
  transformations: {
    "trim-whitespace": {
      name: "Trim whitespace",
      description: "Remove leading and trailing whitespace",
      transform: (text) => text.trim(),
    },
  },
})
```

Do not reuse built-in IDs (`lowercase`, `spongebob-case`, `no-trailing-punctuation`).
