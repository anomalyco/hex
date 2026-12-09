// One grey family with the option key and the egg. The key's face is cool (OKLCH hue 269, chroma 0.0098), and the egg's
// lacquer is the same; the surfaces were the warm text ink (#f2f2ef) at a low alpha over the page's #070707, which comes
// out with no hue at all, and read as another material. Each surface now has that hue, and from the panel's lightness up
// that chroma (fainter washes have less, in step with their lightness over the ground), at the lightness it had.
//
// Over the neutral ground a tinted fill needs a strong ink at a low alpha (the alpha is a little more than it was); on a
// surface, lines and pressed fills are the family's white (--tone) at the alphas they had; on a faint wash, which is
// nearly the ground, lines take a stronger ink (--wash-ink). The text ink is not changed.
//
// These are the values for the static pages (the shell in labs.ts) and the Meetings page's own section; src/styles.css
// has the same lines in its :root for the home page (subpages.test.ts holds the two together), and public/switch.css
// and the Meetings bundle carry the two they use as plain values.
export const TONES = `--tone: 240, 242, 247;
  --wash-ink: 212, 222, 251;
  --paper: #f0f2f6;
  --surface: rgba(158, 185, 254, 0.073);
  --surface-line: rgba(var(--tone), 0.102);
  --surface-rule: rgba(var(--tone), 0.075);
  --surface-edge: rgba(var(--tone), 0.141);
  --surface-press: rgba(var(--tone), 0.1);
  --ground-tint: rgba(195, 212, 255, 0.117);
  --ground-edge: rgba(208, 221, 254, 0.154);
  --ground-edge-strong: rgba(228, 235, 255, 0.307);
  --wash: rgba(163, 185, 251, 0.045);
  --wash-faint: rgba(159, 189, 249, 0.033);`
