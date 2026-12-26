# Hex Design System

Hex's window, meeting capsules, transcription picker, and onboarding are
drawn with [Rune](https://github.com/anomalyco/rune) in OpenCode's design
language:

- **`rune-kit`** provides the generic components, named after
  `@opencode/ui`'s: `Button`, `IconButton`, `Switch`, `SegmentedControl`,
  `Select`, `Menu`, `Popover`, `TextInput`, `TextArea`, `Badge`, `Progress`,
  and the rest.
- **`rune-theme-opencode`** provides every colour, elevation, radius, type
  style, and motion token (`rune_theme_opencode::kit(dark)`), which is
  `@opencode/ui`'s tokens as data. Hex follows the system appearance, so every
  view works in light and dark; Labs › Appearance can force the main window
  light or dark. The dictation HUD (including its previews) and the meeting
  recording pill (including its expanded controls and finished summary) always draw dark. Other
  overlays follow the OS.

The window follows OpenCode Desktop's layout: a deep-background sidebar and a
raised, rounded content panel. A pane's header reads the same in every pane:
the title (with a leading back button on a drill-in subpage), then search,
filters, and actions at the end. A feature that is off shows its setup screen without that
header: the setup's own icon, heading, and line name the pane, and its one
button turns the feature on. Search settings (⌘K or Ctrl+K) lives in the
sidebar, including during setup. A result names its destination and moves
focus there without changing a setting; its row stays shaded for a moment,
and a draft still saving keeps it from opening. One index
([`find_popover/catalog.rs`](../src/rune_ui/find_popover/catalog.rs)) serves
the popover and the sidebar: every row `copy_row` draws needs an entry with
its title in the interface language, its English source, English keywords
(former titles included), and the heading the row sits under.
`scripts/check find_popover` renders every scene and fails when a row has no
entry or its title or section drifts; a row of a feature that is off says so
("Meetings is off") and leads to where it turns on. Labs › New settings
layout (off by default, `labs.new_settings_window`) turns the button into a
filled 32 pt search field above a 216 pt sidebar with 32 pt items and plain
outline icons: typing replaces the navigation with results grouped by sidebar
item, and labs stop at three before "Show all N labs". ⌘F (Ctrl+F) focuses the
field, except in Labs, which keeps its own search; ⌘K still opens the popover. Results stay after a pick, the first
Escape clears them, the next leaves the field. Pane search stays local: Labs
and Annotations search from the header, while a list with a detail view
keeps search over the list. Scroll bars rest hidden, whatever the system
preference, and show while a body scrolls or the pointer is over it, so a
pointer without a wheel still finds a thumb to drag. The Paste Last picker's
list is the one exception: its scroll bar rests in view when the list
overflows, so its length reads while ⌥⇧V is held. Hex keeps its own information, sections, and
copy; the look comes from the kit.

The screenshot and recording editor
([`rune_ui/screenshot_thumbnail/editor/`](../src/rune_ui/screenshot_thumbnail/editor.rs))
runs as a native Rune `WindowSpec` window with `Titlebar` and `ChromeInsets`
clearance: macOS traffic lights sit at the top-left (`insets.leading`), Windows
and Linux keep OS-native or Rune-drawn trailing caption controls
(`insets.trailing`), row 1 of the still topbar and recording header clears both
edges by 8 pt and exposes a `.window_drag()` header band (wrapped row 2 sits
below the traffic-light band), and neither toolbar draws a duplicate close
button.

The dictation HUD ([`rune_hud.rs`](../src/rune_hud.rs)) is outside the
system: Dot scope is a shader (`rune_hud.wgsl`) drawn
by a Rune overlay's compositor on every OS, hand-tuned in HUD Lab.

## Rules

1. **Kit tokens only.** Views name kit tokens through `Paint`
   ([`rune_ui/controls.rs`](../src/rune_ui/controls.rs)): `p.k.c.*` colours,
   `p.k.ty.*` type, `p.k.radius.*`, `p.k.elevation.*`, `p.k.motion.*`, or
   the `Paint` shorthands (`text`, `muted`, `faint`, `accent`, `danger`,
   `success`). The raw numbers left in views are layout metrics: row heights,
   column widths, and gaps. Never write a colour literal outside the theme
   crate.
2. **Kit components first.** Use a `rune-kit` component when one fits. When
   Hex needs more, extend the Hex piece below that does the job, or add one
   beside it; never keep two helpers for the same job.
3. **One accent per screen.** The kit's contrast button
   (`ButtonKind::Primary`) marks at most one action per screen: the thing the
   person came to do. A meeting capsule is its own screen. States are not
   actions: an ongoing state (recording, an available update) is a Secondary
   button with a `status_dot`. `ButtonKind::Danger` is for destructive and
   armed confirmations only; success colours mark ready and live states only.
4. **Few visible actions.** A detail header shows its one to three most common
   actions; the rest go in an overflow menu, with the destructive choice last.
   A destructive choice ends in "…" and keeps its two-step confirmation.
   Space presses the focused button; Return presses only a `.default_button()`.
   Make one the confirming action of a dialog, a tour step, or a recoverable
   confirmation once it shows, never a pane's standing action, and never an
   irreversible one (Clear all history, Confirm delete of a mode).
5. **Hover is instant, and only on one target.** A settings row never paints
   a hover or press fill; only the controls inside it react (a row that
   toggles is a `pressable_row`). Hover fills belong to things that are one
   clickable target: list rows, picker rows, sidebar items. Every `.hover(…)`
   needs nothing extra: the window's root sets
   `.hover_motion_within(Anim::INSTANT, Anim::INSTANT)` (and each overlay
   window's root does too), so every hover below it, kit controls and popups
   included, switches with no fade either way. Never give an element its own
   `hover_motion`. Press and selection motion stay as the
   kit draws them, except in lists: a `list_row` or list + detail `item`
   selects on the pointer's press with no press overlay, and the selected
   fill and the detail swap in that frame (`select_at_once`).
6. **Verify by looking.** Render every view you touched with a `--snap` scene
   in light and dark (see [Verification](#verification)).
7. **Sizes come from `METRICS`, `MODAL`, and `CAPSULE`; a new number is a
   new token with a name.** Row heights are tokens (`min_h` + `center_y`),
   never hand-typed vertical padding. Avoid off-scale spacing literals,
   non-token radii (`>= 3`), ad-hoc `TextStyle::new`, `.mono()`, and private
   `PADDING`/`MODAL_WIDTH`/`STATS_WIDTH` constants in `src/rune_ui/`.

## Settings

- **Group by the decision.** General starts with the shortcut, language
  and speech model. The three copyable agent prompts come next, with
  Install and Manage on the heading line. Audio groups the microphone
  with playback during dictation. Put recognition options with Vocabulary
  and startup options with Launch at login. History links back to its
  retention control in General.
- **Use tone to group rows.** `card_surface` sits on `surface_base` with
  `border_muted` hairlines from edge to edge between rows. Save elevation for controls
  and overlays. Labs gives a category the full column, with switches on
  the same right edge and enabled options under their own switch.
- **Labs › New settings layout (`rows_v2`).** The window fills `page`, the
  content panel `bg_base`, and groups `layer_01` with a `0.5 pt`
  `border_muted` ring and `r: 8` (`radius.lg`). Rows use `ROW_PAD` (`20`)
  above and below, `row_px` (`20`) inside, `row_title` (`13/530/16`) and
  `row_description` (`13/440/18`), with plain 16 pt outline icons that are
  opt-in (`SettingsRowsIcons::None` by default) and no tiles. Sections sit
  `32` apart and headings `16` above their cards. The sidebar is 216 wide
  with 32 pt items (`r: 8`, edge 10, inset 8, label gap 8), Search 32 tall,
  and Labs last with a 12 pt tail gap; shortcut keycaps are flat 18 pt
  squares with 3 pt gaps and no tray, and dark-mode row primary buttons use
  `layer_03` with a `border_strong` hairline. Classic keeps its raised
  `surface_base` cards, 16 pt inset rows, 44 pt minimums and recessed key
  trays.
- **Leave room for the words.** A heading with actions takes the height of
  the taller side, then the full label gap. Titles and descriptions can wrap.
  Output stacks the preview below the example if the pair doesn't fit.
  In History and Meetings the list yields space to the document.
- **Keep navigation predictable.** Use `p.selection()` on the sidebar,
  lists and filter chips. The kit's pressed overlay is one step stronger
  than hover against each background, including the light sidebar. Give the
  selected page a stronger label and an accent glyph. Labs participates in
  the same arrow navigation as the other panes. Select on press, cancel an
  outgoing recorder or confirmation, and give each scroll body its own key.
  Labs follows What's new. Update messages appear above the version and
  credit so the refresh button stays put without an empty status row.

## Navigation

### View switching & filtering

These rules govern the `RefinedNavigation` (`Dev`-only) lab and all new
panes until graduation.

- **One control per job.** Never put a `SegmentedControl` in a pane header
  to switch between content and settings (`Recordings | Settings`). Move
  subordinate configuration behind a trailing `Settings` (or `Retention`)
  button that drills into a subpage with a leading back button (`←`,
  `Escape` returns). When a pane's list lives in unified `History` (such as
  `Capture`), keep the pane settings-only with no header switch (`Capture`
  is already settings-only on macOS; Linux and Windows join it under
  `RefinedNavigation`).
- **No stacked tab rows.** At most one horizontal filter or sub-view strip
  per pane. Reuse the shared underline rail
  (`controls::rail::underline_rail`: `28 pt` height, `2 pt` `text_accent`
  bottom bar, `16 pt` horizontal scroll fade, `role="tablist"`) directly
  beneath search or the pane header for fixed category/kind sets that stay
  scannable at once, always including `All`. Show per-tab counts only when
  volume matters (`History` kinds); omit counts on static category rails
  (`Labs`). Keep orthogonal boolean filters (`Show enabled`) as a separate
  toggle button in the header beside search (keeping its own count) rather
  than a competing rail tab; in `Labs`, hide the category rail while
  `Show enabled` is active (showing all enabled labs grouped by category and
  restoring the selected category when toggled off). Reserve dropdowns and
  menus for unbounded sets (such as user-created tags).
- **Segmented controls stay local.** Reserve `SegmentedControl` for `2–5`
  mutually exclusive inline setting values (e.g. `System | Light mode | Dark
  mode`) and same-item lenses (`Cleaned | Raw`). Use
  `SegmentedLook::recessed` (single-border recessed track + lifted pill, no
  concentric double ring, never an active pill darker than its track).
  Always supply an AccessKit `label` and build via `Paint::window_with`.
- **Search stays uniform.** One filled search field
  (`controls::search::FilledSearch`: `30 pt`, `r: 8`, borderless surface
  fill, focus border, clear button when non-empty; Labs › New settings
  layout's sidebar field is `sidebar_v2::SEARCH_H` = `32 pt`, `r: 8`).
- **Consistent rails and anchored split borders.** Pane title, underline
  rail, section headings, card outer edges, `list_detail`, and `lists::split`
  align to `page_edge` (`20 pt` under Labs › New settings layout, `16 pt`
  Classic; headings stay flush in the new layout). Non-empty split panes (`list_detail::body`
  in `Normal`/`Compact` and `lists::split`) open with a full-width
  `border_weak` top hairline (`split-top-rule`) so the vertical divider ends
  in a crisp T-junction; omit that rule on empty states and settings views.
- **Honest empty states.** When a list is empty because of an active filter
  or search, name the active filter/search and offer a `Clear filters`
  button.

## Spatial scale (4 pt base)

Base 4 pt. Allowed steps: **2** (title to its description, row to row), **4, 6,
8, 10, 12, 16, 24, 32, 48**. Use 6 and 10 pt for intermediate gaps and padding.
Reserve 14 pt for derived concentric capsule values and kit controls.
Under Labs › New settings layout the pane has one edge on each side: the pane
title, section headings, cards, fields, and toolbar actions all sit
`page_edge` (`20 pt`) in, with `heading_inset = 0` so headings stay flush with
their cards. Classic keeps its 16 pt page edge with headings 16 pt inside the
cards. A heading with an action uses that same inset at both ends. A fold
button or chip extends past its label so the words stay aligned even on hover.
A sheet keeps its title, headings and footer on the 32 pt line too. A split
list uses the search icon's inset (10) for the text inside its selection.

| Token | Value | Use |
|---|---:|---|
| `page_edge` / `heading_inset` | 20 / 0 (16 / 16 Classic) | Labs › New settings layout: pane title, headings, cards, fields, and toolbar actions share one 20 pt edge; headings stay flush with cards |
| `METRICS.gutter` | 32 | Modal titles and footers (Classic gutter) |
| `METRICS.row_px` / `edge()` | 16 | Row inset inside Classic cards and the Classic page edge; `controls::row_px(p)` = `ROW_PAD` (`20`) in the new layout |
| `controls::ROW_PAD` | 20 | Vertical padding above and below rows under Labs › New settings layout |
| `section_gap` (`METRICS.section_gap + 8`) | 32 | Between sections under Labs › New settings layout (`24` Classic) |
| `label_gap` | 16 | Section label to its card under Labs › New settings layout (`8` Classic) |
| `sidebar_v2::{WIDTH, ITEM_H, SEARCH_H}` | 216 / 32 / 32 | Sidebar width, navigation item and Search height (`r: 8`, edge 10, inset 8, label gap 8, tail gap 12; plain outline icons) |
| `pane_header` (`METRICS.header_h - 4`) | 52 | Pane header height under Labs › New settings layout, `pt: 2` |
| `METRICS.row_h_compact` | 28 | Menu row |
| `METRICS.row_h` | 44 | Minimum for a one-line setting |
| `METRICS.row_h_described` | 60 | Minimum for a title and description or an agent prompt |
| `METRICS.copy_tail` | 2 | Extra space below a title and description to centre the visible letters in the row |
| `METRICS.value_bleed` | 8 | How far the value button extends beyond its chevron's alignment line |
| `METRICS.item_h` | 52 | Two-line list item in split panes |
| `METRICS.icon` / `icon_lead` | 16 / 28 | `p.row_icon` and `lists::lead_mark` centre icons and marks on the first title line |
| `METRICS.list_w` / `reading_w` | 320 / 320 | Preferred list width and minimum text width in a reading pane |
| `METRICS.detail_pad` | 24 | From the split rule to the detail text; the far side follows the page edge |
| `METRICS.fact_label_w` | 120 | Fact label column width |
| `METRICS.copy_w` | 280 | Centred empty-state and option copy width |
| `ModalWidth::{Narrow, Medium, Wide}` | 460 / 560 / 640 | Sounds, Stats / Calls, Auto-send rules / Shortcut mode, Vocabulary |
| `MODAL.{top, bottom, gap, margin}` | 20 / 16 / 16 / 24 | Modal vertical rhythm and window clearance |
| `CAPSULE.radius` / `window_inset` | 14 / 4 | Capsule shell radius and transparent window margin |
| `CAPSULE.{chip, row, button}_inset` | 4 / 6 / 8 | Concentric inner insets (radii 10 / 8 / 6) |
| `CAPSULE.row_px` / `text_rail()` | 10 / 16 | Text rail matches `METRICS.row_px` (icon spine 24, label rail 40) |
| `CAPSULE.{header_h, row_h, row_gap}` | 36 / 44 / 2 | Recording and ready panel vertical rhythm |
| `CAPSULE.{island_h, banner_h, close, panel_w}` | 40 / 44 / 28 / 252 | Island, banner, ✕ hit box, and panel width |
| `overlay_dock::GAP` | 8 | Between floating surfaces sharing a screen edge (meeting capsules, Annotate, the HUD) |

## Concentric radius system

`R_inner = R_outer - inset` whenever the inner shape sits closer to the corner
than `R_outer`; equal insets on both axes at a corner. When `inset >= R_outer`
the inner shape is free and takes its component's own token.

| Shape | Radius | Token | Proof |
|---|---:|---|---|
| Badge, tone tag | 2 | `radius.xs` | |
| Small button, value button | 4 | `radius.sm` | |
| Selected segment | 4 | `radius.sm` | Track `md` (6) − 2 pt groove on every edge |
| Prompt hover and search result | 4 | `radius.sm` | Card or popover `lg` (8) − 4 pt inset |
| Push button, select, text field, list row fill, error panel | 6 | `radius.md` | |
| Sidebar item, sidebar Search field | 8 | `sidebar_v2::RADIUS` | Theme `lg` under Labs › New settings layout |
| Card, detail card, window content panel, empty-state badge, new-layout group | 8 | `radius.lg` | Sits 16 inside the panel: free |
| Modal, picker | 10 | `radius.xl` | Cards sit 16 inside: free, stay 8 |
| Capsule shell (island, banner, panel, list, popover, toolbar, the recording pill at rest and open) | 14 | `CAPSULE.radius` | One silhouette: a capsule that opens changes its size, never its corners |
| Capsule chip, inset 4 | 10 | `radius.xl` | `14 - 4` (compile-time assert) |
| Capsule row, inset 6 | 8 | `radius.lg` | `14 - 6` (compile-time assert) |
| Capsule push button, inset 8 | 6 | `radius.md` | `14 - 8` (compile-time assert) |
| Switch track, thumb | 4, 2 | `Switch::web()` | 24 × 16 track, 12 × 12 thumb inset 2 pt |
| Dot, knob | `h / 2` | pill | |

Agent prompts have the same icon size, title weight and text column as the
settings above them. Each is a two-line row. Its hover sits 4 pt inside the
card and the dividers, so it needs only 12 pt of padding to put both icons
on the usual 16 pt inset. Centre both icons on the whole prompt, even when
the title wraps.

## Typography by role

Seven sizes: 22 (headline), 18 (display), 17 (pane title under Labs › New
settings layout; 15 Classic), 14, 13, 12, 11. Never place two styles of the same
size beside each other to make hierarchy; step size (13 over 12) or colour.
Use `p.tabular(...)` (`'tnum' 1`) on any number that changes in place or
stacks in a column; reserve `ty.mono` for code, paths, and commands only.

| Role | Helper / Token | Colour |
|---|---|---|
| Section heading | `p.section_label()` (`ty.ui_medium.lh(16)`, 13/530/16 under Labs › New settings layout) | `text_base` under the new layout, `text_muted` Classic |
| Kind detail title | `p.title()` (`ty.body_medium`, 14/500/21) | `text_base` |
| Document title leading its own full-width column (meeting name) | `ld::card_heading` (`HEADLINE`, 22/600/28, tracking −0.3) | `text_base` |
| Pane title | `VIEW_TITLE` (17/600/22 under Labs › New settings layout; 15/610/20 Classic) | `text_base` |
| Setup and modal titles, user-content detail title, stat number | `p.display()` (`DISPLAY`, 18/600/24; `p.tabular` for stats) | `text_base` |
| Document body: transcript, summary | `p.k.ty.body` (14/400/21) | `text_base` |
| Row value | `p.label()` (`ty.ui_medium` lh 16) | `text_base` |
| Heading inside a detail, capsule title/primary row, button | `p.strong()` (`ty.ui_medium`, 13/530/20) | `text_base` |
| Sidebar item, selectable list title | `p.item_title(selected)` (13/440/20, 530 when selected) | `text_base` / `text_muted` |
| Row title, capsule secondary row | `p.row_title()` (`ty.ui`, 13/440/20); Labs › New settings layout `controls::row_title(p)` (`ui_medium.lh(16)`, 13/530/16) | `text_base` / `text_muted` |
| Setting or prompt description | `ty.text_xsmall` (12/400/18) Classic; Labs › New settings layout `controls::row_description(p)` (`ty.ui.lh(18)`, 13/440/18) | `text_muted` |
| Note, detail meta, capsule detail/summary, empty hint | `p.description()` (`DESCRIPTION`, 12/440/16) | `text_muted` |
| List item meta, sidebar footer, "Copied" hint | `p.meta()` (`ty.small`, 11/440/12) | `text_muted` / `success.fg` |
| List time, transcript timestamp | `p.tabular(p.meta())` | `text_muted` |
| Group label, speaker label, tag | `p.k.ty.small_medium` (11/530/12) | `text_muted` / tone |
| Timer, elapsed time, countdown | `p.clock()` (`ty.ui_medium` + tnum) | `text_muted` |
| Code, paths, commands | `p.k.ty.mono` (12/400/18) | `text_muted` / `text_faint` |

## Capsule grammar

| Part | Rule |
|---|---|
| Shell | `CAPSULE.radius` (14), `bg_base`, hair `border_base`, `elevation.overlay`, 4 pt transparent window inset |
| Island (one line) | 40 high; 32 pt chips at inset 4, radius 10; `p.strong()` labels |
| Banner (offer, reminder, call ended) | 44 high (56 for two lines); 28 pt push buttons at inset 8, gap 8; Primary last |
| Panel | 252 wide; header 36; 44 pt rows, radius 8, at inset 6, 2 apart; text rail 16 |
| Row | 16 pt icon, 8 gap; lead action = `p.strong()` in `text_base`, no rest fill; `p.row_title()` in `text_muted` for the rest; every row fills with `hover` only under the pointer |
| Title band | `p.strong()` title, `p.tabular(p.meta())` meta 2 below; a 14 pt ↗ trails the title at 0.6, whole on hover; link hover keeps 8 pt clear below |
| Foot link (open recording) | Under the rows, 2 apart, radius 8: "Open in Hex" in `p.row_title()` `text_muted` on the 16 pt rail with the same ↗, 36 high; once the call has words, their last 3 lines in `p.description()` `text_muted`, anchored to the newest, the oldest fading out (`panel/peek.rs`) |
| Icon slot (call ended, recording automatically) | 36 pt slot at inset 10 holding the 26 pt app icon (radius 6); the slot carries the state: an 8 pt `danger` dot ringed 2 pt in `bg_base` on the icon's bottom-right corner = recording live, a ring round the icon = ending |
| Timer | `p.clock()`, 8 pt `status_dot` 6 before it |
| ✕ | 28 pt box, `CLOSE_SMALL` in a `GhostMuted` icon button, centred on the icon spine (24) in panels and banners alike; destroys only after confirmation |
| Confirmation | `capsule_confirm`: no icon, title + description on the 16 pt rail, equal-width Keep (neutral) and Danger buttons at inset 8, hugs content |
| Countdown | Ring round the control that will act (✕, Undo, app icon); no drain bars |
| Hint | `p.meta()` in `success` with a 12 pt check ("Copied") |

## Hex pieces

These live in [`rune_ui/controls.rs`](../src/rune_ui/controls.rs) and
[`rune_ui/lists.rs`](../src/rune_ui/lists.rs) and compose kit components:

| Job | Piece |
|---|---|
| Settings page (the gutter and the rhythm between sections) | `page` (cards on the page's edge filling the panel width, labels `row_px` inside Classic; in Labs › New settings layout labels stay flush with cards at `page_edge = 20`) or `bare_page` (free-standing content on the page's edge); their numbers are `METRICS`, the one set of layout tokens |
| Settings card, titled group, or group with an action | `card`, `section`, `section_with` (also in sheets). Only the leading group of essentials can go without a heading. Keep settings visible. Reserve disclosures for instructions and fine adjustments. |
| Settings row (title, description, control) | `setting_row`, `described_row`, `link_row`, `toggle_row`. A whole-row toggle uses `pressable_row` with `row_switch`. Use `p.row_icon` for a glyph and `lists::lead_mark` for a number, app icon or dot. Output and Annotate share `step_row` for numbered steps with an optional description and tag. |
| A few exclusive choices / a dropdown | `segmented`, `select` (the value and a chevron, no field, in rows and modals alike) |
| A value whose choices open in a sheet, not a menu | `sheet_button` (the value and a trailing chevron) |
| Main, other, and destructive actions | `button(…, ButtonKind::{Primary, Secondary, Danger}, …)` in a pane header, a modal footer, or free-standing; inside a row: `lists::row_button` (24 pt, `ROW_CONTROL_H`, as tall as a row's select or value, so an action never stands taller than the choice beside it; `small_button` is its Secondary; dark-mode Primary under Labs › New settings layout uses `style_primary_button` via `Button::skin_with`); icon only (with an accessible label): `icon_button` |
| Modal shell, scrim, and transition | `modal_panel` (`ModalWidth`, title on the text rail, footer on the control rail) inside `modal_sheet` (`modal_transition` scale 0.96 + fade, `modal_scrim_transition`); a body that may outgrow a short window goes in `modal_scroll_body`, so the title and footer stay visible. For an action or status on the title line, pass `modal_header` to `modal_panel_under` |
| Capsule destructive confirmation | `capsule_confirm` (no icon, title + detail on the 16 pt rail, Keep / Danger buttons at inset 8, hugs content) |
| Shortcut keycaps | `keycaps` (Classic: Small keys in a recessed tray as tall as a recorder; Labs › New settings layout: compact flat 18 pt squares with a 3 pt gap, no tray); one live key that sinks when pressed: `keycap` inside `key_tray`; the recorder is `settings::hotkey_control` |
| Status (never clickable) | `tone_tag`; a live or recorded state: `status_dot` |
| Short message under a control | `note` |
| Wrapped text | Rune's pretty wrapping is on for every window (`rune::text::set_pretty_wrap`, set in `rune_ui::build` and `offscreen::runtime`), so no paragraph ends on a lone short word. Text cut with `max_lines` wraps greedily, so show a description whole where it fits; text that grows while it's read opts out with `wrap_greedy` |
| Text entry saved when typing pauses | `text_field` |
| Keyboard highlight in a search popover, and the shade on the row a result opens | `Highlight`, `landing_shade` (through `copy_row`'s `.landing`) |
| Reading panes (Meetings, History) | `list_detail::body` splits `list_column` and the document with a hairline. Put search over the list, aligned with the detail header. Group labels and row text start under the search icon. `row_end` reserves the width of hover actions that replace the timestamp. The document uses `card_header`, `card_title`, `meta_text`, `ghost_icon`, `card_scroll` and `facts`, or `empty_state` with no selection. |
| List + detail (Activity, Modes) | `split` with a fixed-width list, `list_row`, `group_label`, `detail_header`, `detail_title`, `section_label`, `fact` |
| Keyboard-selectable list (sidebar, list + detail, picker languages) | `source_list` around rows made with `list_row` or `source_item` |
| Nothing to show, errors | `message`, `placeholder`, `error_panel` |
| A permission's Allow / Allowed control | `permission_control`, `allowed` |
| A feature's setup screen, shown until it is on (Meetings, Annotate) | `lists::setup_header` (icon badge, heading, one line), one `card` of the things worth deciding first, and the one Primary button that turns it on, in a `METRICS.setup_w` column centred in the pane, with no pane header above it |
| Slider | `slider` |

Pane-specific pieces stay in their pane module: the listener card and model
cards in [`rune_ui/settings.rs`](../src/rune_ui/settings.rs) and
[`rune_ui/picker.rs`](../src/rune_ui/picker.rs), the onboarding pieces in
[`rune_ui/onboarding_kit`](../src/rune_ui/onboarding_kit.rs), the capsules in
[`rune_ui/meeting_capsules.rs`](../src/rune_ui/meeting_capsules.rs), and the Agent setup
sheet's rows in [`rune_ui/agent_card/sheet.rs`](../src/rune_ui/agent_card/sheet.rs): each leads
with its mark (an agent's own logo from `assets/icons/agents/`, drawn in `text_base` like any
icon) in a 28 pt `bg_base` tile with a hair `border_muted`, radius `md`. Paths
truncate in the middle to keep both the folder and the filename visible.
`platform::Capabilities` decides which panes and rows exist on each OS; a
missing capability omits the row instead of imitating it.

## Copy

- Sentence case for every label, button, title, and section label:
  "Open settings", "Stop & transcribe", "Permissions needed". Proper nouns keep
  their capitals: Hex, OpenCode, Apple Intelligence, Finder, Zoom.
- One product name: "Hex", in copy, comments, and docs alike. `HEX_*`
  environment variables are identifiers, not copy.
- Use "…" (one character) for ellipses, for both progress ("Saving…") and for
  buttons that open a further choice ("Choose a file…").
- Row descriptions are one phrase with no closing period ("Hold to dictate,
  release to transcribe"). Two sentences keep their periods.
- Keep one direct line per control. Don't add intro paragraphs above cards,
  repeat field labels per row, put state words next to switches, or warn
  "cannot be undone" beside a two-step confirmation.
- Every translated string (`tr`, `tr_fill`, `tr_named`) needs every
  language in [`desktop/i18n.rs`](../src/desktop/i18n.rs);
  `every_translated_string_has_every_language` scans each UI source.
  Developer-only panes (Activity, HUD Lab) stay English.
- Exception: native macOS menus (`macos_rune/status_item.rs` and the app menu in
  `macos_rune.rs`) follow the macOS title-case convention ("Check for
  Updates…", "Paste Last Dictation", "Stop & Transcribe").

## Tune a local window

To try the panel without starting the service or reading your settings,
run `cargo run --features live-knobs -- app -- --scene mac-settings`.
Use `mac-settings-rows` for the new layout; on macOS,
`mac-settings-rows-knobs` is the same fixture with Capture (Screenshots
and Annotate) available in the sidebar. To run the full app with a
separate data folder on macOS:

```sh
HEX_APPLICATION_SUPPORT_DIR="$HOME/Library/Application Support/hex-dev" cargo run --features live-knobs -- app
```

In the settings window, press Control+Option+Command+K on macOS or
Ctrl+Alt+Shift+K on Windows and Linux. At 1,200 pt or wider the panel docks
on the right. Drag its left edge to resize it. In a narrower window it
floats over Hex and you can drag its header. Resize Hex to switch between
the two without losing edits. Try `--size 1320x760` after the scene name.

Expand a group in the dock or choose one from the floating menu. Click the
target to pick a row or heading directly. The floating panel moves out of
the way while you pick. Pick the pane title for View heading or the gutter
beside a card for View container. Window is available only in the panel.
Search controls the sidebar search field and the input in the ⌘K palette.

Expand **Groups** for the three spacing sliders. **Gap between groups** changes
the space after each group. **Heading to group gap** changes the space
between a section heading and its card. **Gap below view title** adjusts
the inset below the fixed header. It moves the first heading, bare card,
Labs filters or both columns of a reading pane. At zero the content starts
at the header edge. Centered empty states have no top inset.
Click the target and pick any of these gaps or a card edge.
For example, pick the space between General and Shortcut. Picking the
heading itself opens **Section headings** for its type, color and inset.

In `mac-voice-filter`, pick an effect tile, the waveform or the Example /
Your voice switch. Open Adjust effect before picking a slider. These controls
change the layout while leaving the audio settings alone.

In Meetings or History, pick a list item for List rows, or the search row
or document for Reading panes. Pick an empty state’s badge to adjust its
size and spacing. Pick a settings description for its type, color and gap,
a row for its title and icon, or a push button for its size and corners.
Controls labeled “Extra” add to each component’s own measurements.
The same controls work with Labs › New settings layout on or off.

Drag a slider or choose a token. Copy puts the current group’s values on
the clipboard. Reset restores the group and Undo steps back through edits.
Escape closes the panel; edits and presets last until the window state is
discarded. They never write settings or change HUD Lab. Release builds
and builds stamped with `HEX_BUILD_CHANNEL` omit the inspector.
The `live-knobs` feature is opt-in and default CI omits it; run its
feature-specific tests with
`HEX_NO_AUDIO=1 cargo nextest run --locked --features live-knobs --bin hex knobs_preview`.

## Verification

```sh
# Headless renders of named fixture scenes (`SCENES` in src/rune_ui/scenes.rs):
cargo run -- app -- --list-scenes
cargo run -- app -- --snap /tmp/hex-modes.png --scene modes
cargo run -- app -- --snap /tmp/hex-modes-light.png --scene modes --theme light
cargo run -- app -- --snap /tmp/hex-mac-settings.png --scene mac-settings
cargo run -- app -- --snap /tmp/hex-find.png --scene mac-settings-search --size 860x560
cargo run -- app -- --snap /tmp/hex-sidebar-search.png --scene mac-sidebar-search
# Both themes of several scenes into one folder:
OUT=/tmp/hex-snaps scripts/snap-set.sh modes mac-settings
# Goldens (light and dark) and pane behavior:
scripts/check rune_ui
# After an intended visual change, rewrite the goldens (Linux only):
HEX_UPDATE_GOLDENS=1 scripts/check rune_ui
```

On a machine without a GPU, render on lavapipe with
`VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`. Goldens live in
`tests/golden/` and are compared within a small per-pixel tolerance. The golden
tests run only on Linux; from a Mac, dispatch `check-linux.yml` on the branch
and take its `golden-actual` artifact. Look at every changed image and commit
it with the change that caused it. A scene is a fixture, not native end-to-end
proof: the meeting capsules and the HUD have no scene, and the real window,
overlays, and input still need a person on each OS.
