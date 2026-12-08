/// <reference types="vite/client" />

// The nav kit's script (public/brand/anomaly-nav/anomaly-nav.js) installs this.
interface Window {
  AnomalyNav?: { setup: (nav: Element) => void; all: () => void }
}
