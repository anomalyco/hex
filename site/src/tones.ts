// One grey family with the option key and the egg. The key's face is cool (OKLCH hue 269, chroma 0.0098), and the egg's
// lacquer is the same; the surfaces were the warm text ink (#f2f2ef) at a low alpha over the page's #070707, which comes
// out with no hue at all, and read as another material. Each surface now has that hue at the lightness it had, with four
// tenths of the key's chroma (about 0.004 from the panel's lightness up; fainter washes have less, in step with their
// lightness over the ground): a large surface reads bluer than a small key at the same chroma, and at the key's own
// chroma the panels looked blue. The light tiles (--paper) are halfway from the warm text ink to neutral, so that they
// do not read cooler than the text beside them.
//
// Over the neutral ground a tinted fill needs a strong ink at a low alpha (the alpha is a little more than it was); on a
// surface, lines and pressed fills are the family's white (--tone) at the alphas they had; on a faint wash, which is
// nearly the ground, lines take a stronger ink (--wash-ink). The text ink is not changed.
//
// These are the values for the static pages (the shell in labs.ts) and the Meetings page's own section; src/styles.css
// has the same lines in its :root for the home page (subpages.test.ts holds the two together), and public/switch.css
// and the Meetings bundle carry the two they use as plain values.
export const TONES = `--tone: 240, 241, 245;
  --wash-ink: 218, 224, 237;
  --paper: #f2f2f0;
  --surface: rgba(204, 221, 255, 0.0588);
  --surface-line: rgba(var(--tone), 0.106);
  --surface-rule: rgba(var(--tone), 0.075);
  --surface-edge: rgba(var(--tone), 0.145);
  --surface-press: rgba(var(--tone), 0.1);
  --ground-tint: rgba(227, 236, 255, 0.1059);
  --ground-edge: rgba(234, 240, 254, 0.1412);
  --ground-edge-strong: rgba(237, 240, 248, 0.302);
  --wash: rgba(205, 217, 247, 0.0392);
  --wash-faint: rgba(209, 221, 252, 0.0275);`
