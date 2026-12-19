import { cloudflare } from "@cloudflare/vite-plugin"
import react from "@vitejs/plugin-react"
import { defineConfig, type Plugin, type ViteDevServer } from "vite"
import { BASE_PATH } from "./src/base.ts"

// Dev only: Vite's SPA fallback answers /hex/meetings/ with the landing page, so
// the switch's Meetings link would show Hex again (production serves the
// directory index). Send the directory's own index.html instead, and the plain
// path to the trailing-slash one, as the Worker does, so its relative files load.
function meetingsDirectory(): Plugin {
  return {
    name: "hex-meetings-directory",
    configureServer(server) {
      // The config has no Node types; name only what this middleware uses.
      type Request = { url?: string }
      type Response = { writeHead(status: number, headers: Record<string, string>): { end(): void } }
      server.middlewares.use((request, response, next) => {
        const { url } = request as Request
        const [path, query = ""] = (url ?? "").split("?")
        if (path === `${BASE_PATH}/meetings`) {
          ;(response as Response).writeHead(301, { location: `${BASE_PATH}/meetings/${query ? `?${query}` : ""}` }).end()
        } else if (path === `${BASE_PATH}/meetings/`) {
          ;(request as Request).url = `${BASE_PATH}/meetings/index.html${query ? `?${query}` : ""}`
          next()
        } else {
          next()
        }
      })
    },
  }
}

// Dev only: the build puts the server-rendered page into index.html (prerender),
// but dev served an empty #root, so the header and the rest arrived only after
// React ran: a flash of nothing between the two pages. Render the page into the
// HTML here too, so the first paint is the page (main.tsx hydrates it).
function devPrerender(): Plugin {
  const marker = '<div id="root"></div>'
  let server: ViteDevServer | undefined
  return {
    name: "hex-dev-prerender",
    apply: "serve",
    configureServer(dev) {
      server = dev
    },
    async transformIndexHtml(html) {
      // The stylesheet otherwise arrives with the module graph, after the first
      // paint; `?direct` makes it a render-blocking stylesheet in dev (the build
      // still bundles the import in main.tsx).
      const withStyles = html.replace(
        "</head>",
        `<link rel="stylesheet" href="${BASE_PATH}/src/styles.css?direct" />\n</head>`,
      )
      if (!server || !withStyles.includes(marker)) return withStyles
      try {
        const { render } = (await server.ssrLoadModule("/src/prerender.tsx")) as { render: () => string }
        return withStyles.replace(marker, `<div id="root">${render()}</div>`)
      } catch (error) {
        server.config.logger.warn(`dev prerender failed, serving an empty root: ${String(error)}`)
        return withStyles
      }
    },
  }
}

// The Cloudflare plugin only shapes the client build into Build Output for `cf deploy`.
// Dev stays plain Vite, and the SSR build only feeds the prerender.
export default defineConfig(({ command, isSsrBuild }) => ({
  plugins: [meetingsDirectory(), devPrerender(), react(), ...(command === "build" && !isSsrBuild ? [cloudflare()] : [])],
  base: `${BASE_PATH}/`,
  // strobe builds with STROBE_SOURCEMAP=hidden: maps beside the scripts for its profiles, the scripts unchanged.
  build: { sourcemap: (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env.STROBE_SOURCEMAP as "hidden" | undefined },
}))
