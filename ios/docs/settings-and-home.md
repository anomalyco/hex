# Settings and Home

Part of [Hex for iPhone](../README.md).

Home's single screen and the four Settings pages, the Labs list,
and every `--snap-state` scene the app and the keyboard render.

## Settings (`ContentView`, `HEXMobile/Settings/`)

Home fits one screen: the
Hex header (with "Ready" or "Finish setup ›" on the right, swapping with the recording and warm-mic pills),
Dictate, and four rows that each open a short page, then **iOS Settings ↗**
(Hex's page in iOS Settings), **Run setup again** and **What's new** (see
[What's new](#whats-new)), and last **Privacy
policy**, **Support**, **Report on GitHub** and **Email us** (see
[Feedback and contact](#feedback-and-contact)), **Rate Hex on the App Store** and **Hex for Mac, Windows &
Linux** (the desktop app, at `https://anoma.ly/hex`), then **Acknowledgements**.
After 10 completed dictations (counted silently in the App Group under
`successful_dictation_count`), the container app invokes Apple's native StoreKit review
prompt at most once per `CFBundleShortVersionString` on a calm Home open (never inside the
keyboard extension, onboarding, a link handoff, or active dictation). Privacy policy (App Review
5.1.1(i)) and Support open in Safari inside Hex (`HexLinks`, base URL
`https://anoma.ly/hex`). Each row has a one-line description at most. While Home or its
setup sheet shows (and Hex is active), Home reads the setup state once a second
(`KeyboardSetupMonitor.refresh`), as well as when Hex comes to the foreground and when the
keyboard reports Full Access, so a change made with Hex still in front (the keyboard's Allow
Paste flag in one of Hex's own fields, a keyboard added from Settings beside Hex in iPad
Split View) shows within a second; on a Settings page it doesn't run. Home's speech model
card opens Settings › Dictation at Speech model in keyboard; the page opened from Home's
list starts at the top.

In a wide window (a regular width: the iPhone Duo unfolded, an iPad) Home is two columns
from the top: the header, Dictate, its transcript and model cards on the left; the four pages
and every link below them on the right. The Settings pages keep one column, 680 pt wide,
each page's title lined up with its cards' leading edge. An iPhone (compact width) keeps its
500 pt column everywhere. The pages, one file each in `HEXMobile/Settings/`
(`DictationSettingsPage`, `KeyboardSettingsPage`, `PrivacySettingsPage`,
`ExperimentsSettingsPage`):

- **Dictation:** Style, Dictation language and Translate what I say; under **Formatting**,
  Lowercase, Format lists, and Spoken punctuation, Numbers as digits and End with a period,
  those three hidden while Style is Verbatim, which ignores them (their values are kept);
  **Live words** (iOS 26 and later): **Off**, **In bar** or **Into field**, one choice
  stored in Show what I say's and Type as I speak's two App Group keys (`LiveDictationMode`:
  Into field when Type as I speak's is on, In bar when only Show what I say's is, Off when
  neither; picking one writes both, so the two together, which 1.0.4 allowed, keep working
  until another is picked); then Clean up what I say and Custom vocabulary (below the
  switch while it's on: its list, then the **Word replacements** and **Words file** rows,
  and **Undo last import** while an import can still be undone; see
  [dictation.md](dictation.md#word-replacements-and-hex-words-files-settings--dictation--custom-vocabulary));
  and last Speech model in keyboard, then **Model**: **English** (the
  default) or **Multilingual** (`SpeechModelChoice`, from Experiments until 2026-11-24, on
  iPhones with 6 GB or more), with what the picked one means and its status below,
  Keep mic warm and Microphone.
- **Keyboard:** Keyboard, **Full** (the default) or **Dictation bar** (stored
  as `FullKeyboardSettings.isEnabled`, App Group key `experiments.fullKeyboard`
  from when the full keyboard was an experiment: unset or true is Full, false
  the dictation bar, so testers who turned that experiment off keep the bar;
  an iPad follows the same choice, where until build 117 it always showed the bar), with
  Auto-start (Never, On switch by default, or Always) below it while the dictation bar is
  chosen, and Languages, Hex key and Number row (off by default) while Full is; under
  **Typing**, only while Full is chosen, Auto-capitalization, Autocorrect (with Spatial
  autocorrect below it while it's on), Swipe typing, Suggest swear words and Vocabulary (Hex's
  custom vocabulary list, how many words it holds); under **Feedback**, Key pop-ups (Full
  only), Animate suggestions (Full only; off, the strip's words fade rather than spring into
  place), Haptics (the dictation bar uses it too; Strength below it while it's on: Light, the
  default until you choose, Medium or Strong; choosing one plays a key tick at it), Emoji key,
  Emoji suggestions (Full only; the strip's emoji, with or without the key) and Clear emoji
  history while either is on, which asks first; and a field to try the keyboard in.
- **Privacy:** "Everything stays on this iPhone", Learn how I type (what it
  learned below the switch), and under **Advanced**, Record typing logs (off
  by default) with its Typing logs viewer while it's on.
- **Labs**, in four groups: **Dictation**: Two-language dictation, Voice isolation and Clean up with Apple Intelligence;
  **Languages**: Hinglish (Hindi in Latin letters), Greeklish (Greek in Latin letters),
  Korean keyboard (두벌식), Swipe typing in more languages (on until turned off) and German spatial autocorrect
  (greyed, its value kept, unless Autocorrect and Spatial autocorrect are on); **Keyboard
  layout**: Comma and period keys, Dvorak punctuation keys, Quick accents, ABC under the
  emoji key, Key colors (its Color menu below the switch while it's on) and Join the
  keyboard when unfolded (only on a foldable iPhone, `FullKeyboardView.isFoldable`);
  **Typing**: Smart context autocorrect (on until turned off on 6 GB+ iPhones, where the app
  auto-downloads its typing model over Wi-Fi; below it while it is on, or while its model is
  on the iPhone: where the model stands and Download, Cancel, Try again or Remove; greyed,
  with "Needs an iPhone with 6 GB of memory", where it can't run), Adaptive touch (on until
  turned off; below it while it is on, its status, Shift key targets — on until turned off —
  and Reset touch learning), Two-thumb selection, Trackpad haptics (on until turned off),
  Steadier key haptics (on until turned off), Delete swiped words letter by letter, Hide word
  suggestions, Emoji shortcodes and Learn each language separately. Six Labs switches are on
  until turned off for new/unset users while preserving any explicit stored off choice:
  Adaptive touch, Shift key targets, Smart context autocorrect, Swipe typing in more
  languages, Trackpad haptics, and Steadier key haptics.
  Last, **Report on GitHub**, for testers to say how an experiment went.

Simulator scenes: `--snap-state settings-home` (ready), `settings-whats-new` (Home with What's new open), `setup` (keyboard
added, Full Access not confirmed yet), `setup-sheet`, `setup-sheet-microphone`
(before iOS has asked for the microphone), and
`settings-<dictation|keyboard|privacy|experiments>[-on][-end]`, and
`model-card-<waiting|downloading|ready>` (Home's speech model card, with English
dictation and no keyboard limit, so nothing downloads),
`settings-dictation-model-<english|multilingual>-<waiting|downloading|ready>` (Settings ›
Dictation › Model with that model picked and its download in that state; waiting wants
`--simulate-cellular`, which makes Hex read the connection as off Wi-Fi). Each settings scene writes
its page's switches to the App Group: off by default, on with `-on`; switches that are
on by default (Spatial autocorrect, Swipe typing, Emoji key, Emoji suggestions) stay on,
except the default-on Labs switches, written off without `-on` so Labs renders as before.
`-end` starts the page scrolled to the bottom. `settings-privacy-confirm`
opens Record typing logs' consent dialog. `--experiment-keyboard-themes` turns
Key colors on, and `--keyboard-theme automatic|black|white|navy|forest|ember|burgundy`
picks the theme. A theme colours the keys only (every keycap, special keys included, their
pressed and held states, the key pop-ups and the labels), the same in light and dark; the
background stays iOS's glass, matching the band iOS draws above a third-party keyboard and
the globe row below it, and the strip, emoji panel, menus and dictation bar keep the system
look.

## What's new (`HEXMobile/WhatsNew/`)

A sheet over Home, at full height with a grab bar: "What's new in Hex", then the release's
items one under another, each a picture from the real app over a name and one sentence, and
**Continue** kept at the bottom. Continue or swiping the sheet down closes it. Home's
**What's new** row (under Run setup again) opens the same sheet any time.

When it shows by itself (`WhatsNew`, `WhatsNewMoment`):

- Each list belongs to the App Store version that brings it (`WhatsNew.releases`, newest
  first). A build shows the newest list at or below its `CFBundleShortVersionString`, so
  TestFlight's 9.0.0 shows the newest list too, once. A version without a list of its own
  shows nothing new: the last list has shown by then.
- Once: the list is marked seen (`whatsNew.seen` in Hex's own `UserDefaults`, the list's
  version) as it appears. A lock or a quit part-way doesn't bring it back.
- Never on a first run: when onboarding opened at launch (a new install, or setup left
  part-way), the current list is marked seen as Home first shows after it. Someone
  updating has `onboarding.completed`, so the list is due.
- Only on a plain open, over Home itself: it waits 1 s after Hex comes to the front, then
  shows only if no link opened Hex since it was last in the background (the keyboard's
  hand-off or Open Hex, a Hex words file, setup), no setup sheet, Settings page or other
  sheet is showing, nothing is recording or transcribing, Hex isn't asking for the
  microphone and Hex is active. Otherwise it waits for the next open.
- The keyboard never reads or shows it, and it downloads nothing.

A release with something new adds one `WhatsNewRelease` at the top of `WhatsNew.releases`
(its version, then each item's picture name, name, sentence and VoiceOver label, with
Simplified Chinese in `Localizable.xcstrings`) and its pictures in
`Assets.xcassets/WhatsNew/<name>.imageset`. Pictures are crops of real simulator
screenshots, never drawn: dark (Hex is always dark), one JPEG at 3× (quality 82, 1206 px
wide on an iPhone 18 Pro), with a `zh-Hans` variant where the picture shows Hex's own words.
1.0.5's six files are 261 KB. The 1.0.5 crops, from iPhone 18 Pro screenshots (1206 × 2622):

| Picture | Scene | Crop (w×h+x+y) |
| --- | --- | --- |
| `languages` | `full-keyboard-typing-dark --keyboard-layout sv --dictation-language sv-SE` | 1206x800+0+1766 |
| `emoji` | `full-keyboard-emoji-word-dark` (debug builds) | 1206x470+0+1766 |
| `replacements` | Settings › Dictation › Custom vocabulary › Word replacements, three entries added by hand | 1206x530+0+1030 |
| `kept` (and `zh-Hans`) | `full-keyboard-strip-stopped-dark` (debug builds) | 1206x470+0+1766 |
| `key-colors` | `full-keyboard-typing-dark --experiment-keyboard-themes --keyboard-theme burgundy` | 1206x800+0+1766 |

## Feedback and contact (`HexLinks`)

Hex for iPhone has no in-app feedback upload. Both contact actions leave the app so the
person chooses what to send and sends it directly:

- **Report on GitHub** (Home and the end of Settings › Labs): opens
  `https://github.com/anomalyco/hex/issues/new/choose` outside the app with
  `UIApplication.shared.open` (not `SFSafariViewController`), so the default browser or
  GitHub app keeps the person's existing sign-in.
- **Email us** (Home): opens a `mailto:` draft to `HexLinks.feedbackEmail` with subject
  `Hex for iPhone` and a short editable body containing Hex's version and build, the iOS
  version, and the iPhone model identifier. If no mail app can handle `mailto:`, an alert
  shows the address with a **Copy** button.
