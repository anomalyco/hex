// The site footer, one copy for the landing page (Below.tsx, which renders this
// string) and every static page (the labs.ts shell): the row of pages, the
// comparisons, a 48 px spacer, and the Anomaly signature with the copyright line,
// which ends in the link to the privacy policy (a twelfth link does not fit the
// row of pages in one line). Its CSS is public/site-footer.css, so the markup and
// the styles cannot drift.
//
// The link to the page you are on takes aria-current="page"; pass the page's
// site path (`/hex/mac`) or nothing on the landing page (its own link is Hex).
import { withBase } from "./base"

// The home page's list, in its order and its words. Hex is the home page itself
// (the sub-pages' old row of links began with it). GitHub leaves the site;
// llms.txt is a text file beside the pages.
const LINKS: [label: string, href: string][] = [
  ["Hex", "/"],
  ["Changelog", "/changelog"],
  ["Meetings", "/meetings/"],
  ["MCP", "/mcp"],
  ["Mac", "/mac"],
  ["Windows", "/windows"],
  ["Linux", "/linux"],
  ["iOS", "/iphone"],
  ["Android", "/android"],
  ["GitHub", "https://github.com/anomalyco/hex"],
  ["llms.txt", "/llms.txt"],
]

const COMPARISONS: [label: string, href: string][] = [
  ["Hex vs Wispr Flow", "/vs-wispr-flow"],
  ["Hex vs Superwhisper", "/vs-superwhisper"],
  ["Hex vs Granola", "/vs-granola"],
]

// The comparison after the one at `page` (its site path), in the footer's order, and round to the first after the
// last: where the other product's name in a comparison page's headline goes (src/compare.ts). Nothing for a page that
// is not in the list, or when it is the only one.
export function nextComparison(page: string): { label: string; href: string } | undefined {
  const at = COMPARISONS.findIndex(([, href]) => withBase(href) === page)
  if (at < 0 || COMPARISONS.length < 2) return undefined
  const [label, href] = COMPARISONS[(at + 1) % COMPARISONS.length]
  return { label, href: withBase(href) }
}

function link([label, href]: [string, string], page: string | undefined): string {
  const target = href.startsWith("https://") ? href : withBase(href)
  const current = target === page ? ' aria-current="page"' : ""
  return `<a href="${target}"${current}>${label}</a>`
}

export function siteFooter(page: string = withBase("/")): string {
  const links = LINKS.map((entry) => link(entry, page)).join("")
  const comparisons = COMPARISONS.map((entry) => link(entry, page)).join("")
  const privacy = link(["Privacy", "/privacy"], page)
  return `<footer class="site-footer"><nav class="site-footer__links" aria-label="More about Hex">${links}</nav><nav class="site-footer__links site-footer__links--compare" aria-label="Compare Hex">${comparisons}</nav><div class="site-footer__spacer" aria-hidden="true"></div><div class="copyright"><img src="${withBase("/footer-signature.svg")}" alt="" aria-hidden="true" width="163" height="64"><p>©2026 <a href="https://anoma.ly">Anomaly</a>. All rights reserved. · ${privacy}</p></div></footer>`
}
