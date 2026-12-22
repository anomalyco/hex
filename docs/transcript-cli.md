# Read transcripts from the command line

`hex` reads retained dictations and recorded meetings directly from disk on
macOS, Windows, and Linux without starting or contacting a running app. On macOS,
use `/Applications/Hex.app/Contents/MacOS/hex` if `hex` is not on your PATH.

```sh
hex history --since 3d --app 'OpenCode Beta' --grep problems --json
hex history --since 2026-10-20 --until 2026-10-21 --raw --oldest-first --limit 500
hex history --since 7d --search 'problems board' --json
hex history stats --since 7d --json   # Labs › Dictation stats
hex meetings list --since 7d --json
hex meetings show latest --md
hex meetings show 1790000500000-1002 --json
hex meetings show 1790000500000-1002 --from 113:03 --to 120:43 --md
hex meetings chapters latest --json
hex meetings show 1790003000000-1005 --chapter 2
hex meetings show latest --srt > call.srt
hex meetings search 'release schedule'
hex meetings search --meeting latest 'release schedule'
hex meetings search pricing --tag Acme --json     # Labs › Meeting tags
hex meetings list --tag Acme --since 7d --json
hex meetings tags list --prefix ac --json
hex meetings tags add 1790000500000-1002 Kickoff
hex meetings tags remove 1790000500000-1002 Kickoff
```

## History filters apply before the limit

`history` returns successful retained results, including Send and Voice Action.
Each result has a timestamp, application, recorded processing mode if present,
and final text. `--raw` adds the stored pre-processing transcript. Older entries
may have no app or mode; Hex does not infer missing metadata. With Labs › Keep
recordings on, an entry whose WAV is still beside the store adds its absolute
path as `recording` in JSON; every other entry omits it.

- `--since` is inclusive and `--until` is exclusive. A date alone means local
  midnight; `--until 2026-10-20` includes all of October 20.
- Times accept `3d`, `36h`, `90m`, `2w`, `today`, `yesterday`, `now`, dates,
  local date-times, RFC 3339, or Unix milliseconds (10-digit values are seconds).
  Relative times count backwards from the query time.
- `--app` matches the entire application name, ignoring case.
- `--grep` matches a case-insensitive literal substring in raw or final text,
  including raw text when `--raw` is absent. It is not a regular expression.
- `--search QUERY` ranks the remaining entries with the meeting search's
  stemmed, fuzzy BM25 over final and raw text, so `bord` finds `board` and
  `scheduling` finds `schedule`. Quoted phrases are required, exact (stemmed)
  matches. Unmatched entries are dropped. It combines with the other filters and
  cannot be used with `--oldest-first`. Statistics cover only the filtered,
  unexpired entries, so scores compare within one response, not across queries.
- Results sort by timestamp and then ID, newest first; with `--search`, by score
  and then newest first. `--oldest-first` reverses the time order. `--limit`
  defaults to 50 and accepts 1–10,000.
- The saved retention window filters expired entries even before the app's next
  cleanup. Missing settings use seven days. Invalid settings fail rather than
  silently widening the retention window. Off preserves existing entries and
  prevents new ones, matching the History pane.

## History stats sum up what is retained

`history stats` (Labs › Dictation stats, `hex labs on history-stats`, off by
default) prints a summary of the retained entries: dictations, words (the
inserted text split on whitespace), words per minute (words over recorded
audio minutes, counting only entries with audio; unknown without any), how
many entries Output changed (inserted text differs from the transcript, ignoring
surrounding whitespace), the daily streak (consecutive local days with an entry,
ending today or, with none yet today, yesterday), and active days. The printed
text names the five most used applications, and the JSON's `top_apps` carries
the same five. `--json` also carries the last 30 local days' dictation counts
(oldest first, empty days at zero) and each mode's Output time: its runs,
median, and slowest processing time, rewrite plus any transformations. The
daily series always ends today and ignores `--until`, and it is empty when
nothing matches the filters; Output time leaves out runs that fell back and
runs that only applied transformations. With the toggle off it fails, naming
the command that turns it on, before History is read. `--since` and `--until`
narrow it with the same time syntax; the retention window always applies. It
counts only what History still holds: nothing is kept after retention removes
an entry, and which replacements fired is not tracked.

## Meetings use the same queries as MCP

`meetings list` defaults to 20 entries (maximum 200). It accepts `--since` and
`--until`, using the same time syntax as history. Meetings qualify when their
duration overlaps the range; they sort newest first. Active recordings are
included and labeled. Unreadable folders are reported, not repaired. To
catch up on meetings that finished while a companion app was offline, list
from a saved cursor and deduplicate by id
([streams.md](streams.md#catching-up-after-being-offline)).

`meetings show` accepts an exact ID, an unambiguous prefix of at least six
characters, or `latest` (the newest readable meeting, including one in progress).
The default and `--md` return full Markdown with metadata, stored notes, and
speaker turns. `--json` returns transcript entries with relative millisecond
offsets. No notes or transcripts are generated.

`--from` and `--to` limit `show` to part of the meeting, with either output.
They take offsets into the meeting as `mm:ss` (minutes may exceed 59, as in
`113:03`), `h:mm:ss`, or seconds (`90`, `1.14`, `90s`, `1.5m`), rounded to the
millisecond; either may be omitted. Minutes and hours are whole numbers,
seconds stay below 60, and so do `h:mm:ss` minutes; negative, infinite, or
overflowing offsets are rejected. Every entry overlapping the range is included
whole, so the first and last entries may start before `--from` or end after
`--to`. Markdown adds a `- Range:` line; JSON adds `range`. A `--from` at or
after `--to` (an omitted `--from` is 0, so `--to 0` fails), or at or after the
meeting's end, is an error. A recording in progress runs until now, so a range
past its rolling transcript so far is empty rather than an error, and one past
now fails with "so far". The MCP `get_transcript` tool takes the same range as
`start`/`end` or, as separate schema fields, `from`/`to`; giving both names for
one bound is an error.

`meetings chapters` lists the chapters a meeting recorded with
Live chapters (`meetings.live_chapters`): number, `mm:ss–mm:ss` span, model-written name, and
one line, and whether the boundaries were corrected after Stop. It takes the
same IDs as `show`. A meeting without chapters says so (text) or returns an empty
`chapters` list (JSON); nothing is generated. `show --chapter N` returns only
chapter N's entries (counting from 1), with a `## <name>` section in Markdown
and `chapter` in JSON; it cannot be combined with `--from`/`--to`, and a number
outside the list is an error. Plain `show` Markdown adds a `## Chapters` list
when there are any.

`show --srt` and `show --vtt` write timed subtitles to stdout instead, for
example `hex meetings show latest --vtt > call.vtt`. They take the same IDs, `--from`/`--to`, and `--chapter` as the other outputs
and conflict with `--md`, `--json`, and each other. Each transcript entry (a
speaker turn) becomes one cue timed by its offsets from the meeting's start,
not by word timings: SRT numbers its cues, uses `HH:MM:SS,mmm` times, and
prefixes the text `You:` or `Them:`; VTT starts with `WEBVTT`, uses
`HH:MM:SS.mmm` times and `<v You>`/`<v Them>` voice tags, and escapes `&`, `<`,
and `>`. A remote entry whose speaker the meeting has named carries that name
in place of `Them` (macOS and Windows, `meetings.speaker_names`, Slack huddles). An end before its start is clamped to the start, entries with no text
are skipped, and blank lines and `-->` are removed from the text so a cue
can't break.

`meetings search QUERY` uses the MCP query's stemmed, fuzzy BM25 ranking over
transcripts and stored notes. Quoted phrases constrain the search. `--meeting ID`
(exact ID, unique prefix, or `latest`) limits the search to one meeting.
`--since`, `--until`, and `--limit` (default 10, maximum 50) are supported;
output is text, or `MeetingSearch` with `--json`. Search for a timestamp, then
read around it with `show --from/--to`.

## Meeting tags (Labs)

With Labs › Meeting tags on (`hex labs on meeting-tags`), the commands read and
write the same tags as the Meetings pane:

- `meetings list --tag NAME` lists only meetings with that tag, and
  `meetings search QUERY --tag NAME` searches only them; matches are still
  words in their transcripts and notes, so a meeting tagged `Acme` is searched
  even if nobody said "Acme". Tags match ignoring case. `--tag` conflicts with
  `--meeting`.
- `meetings tags list [--prefix P] [--json]` lists every tag on any meeting,
  once regardless of case, sorted, with how many meetings carry it; `--prefix`
  keeps those starting with `P` (ignoring case).
- `meetings tags add ID TAG` and `meetings tags remove ID TAG` (same IDs as
  `show`; `--json` prints `{version, id, tags}`) behave like the picker: a tag
  another meeting has in any case is reused with its spelling, adding a tag the
  meeting has or removing one it lacks changes nothing, other tags stay, and
  the exported Markdown's `tags:` frontmatter follows. A recording in progress
  can't be tagged, and a meeting holds at most 20 tags.
- Meeting JSON rows (`list`, `show`, `chapters`, `search`) carry `tags`, `[]`
  for an untagged meeting.

While the lab is off, `--tag` and `meetings tags` refuse with an error and rows
carry no `tags` field.

## Meeting details in exported Markdown (Labs)

With Labs › Meeting details in Markdown on (`hex labs on meeting-export-details`),
each exported meeting Markdown file opens with YAML frontmatter that tools can
read without parsing the transcript:

```yaml
---
id: "1798033729000-1001"          # the same id `hex meetings show` takes
started: "2026-12-23T13:48:49Z"   # UTC
duration_seconds: 1805            # omitted while unknown
participants:                     # remote speakers Hex named; [] when none
  - "Alex Kim"
attendees:                        # calendar guests; omitted without any
  - "Alex Kim"
tags:                             # only while Labs › Meeting tags is on
  - "Acme"
---
```

Speakers told apart only by voice (`Speaker 1`, …) are not listed. The details
are written whenever Hex writes the whole file (a new export, or a rewrite of
one you haven't edited). For a single index of every meeting, use
`hex meetings list --json`, whose rows carry the same id, start, duration,
speakers, and tags.

Exact stems clearly outrank fuzzy matches. Passages matching every unquoted
term exactly come first, whatever their scores. Within each tier a prefix
counts half as much as an exact stem, one or two edits 0.35, and a Soundex
sound-alike 0.2, also for the share of terms a passage covers. Spelling
fallbacks (edits and sound-alikes) are tried only for a term found exactly in
fewer than three passages, and never reach a word in more than 0.5% of the
passages searched (and at least five), except that a term with no exact match
still reaches a common word one edit away (never two). So `blob` does not pull
in `blog`, `Bob`, or `believe` once three passages say `blob`, and `media` does
not pull in a word as common as `made`. When several words in a passage could
stand for one term, the exact stem wins, then the higher score, the more
trusted match, and the alphabetically first word, so results never vary between
runs. `hex history --search` uses the same ranking, with an entry's raw and
final text counted as one document (so a word in both counts once) and its
better text as the hit.

With Labs › Vocabulary help on, both searches (and MCP
`search_transcripts`) also read the saved vocabulary
from `settings.json` without loading or migrating it. A query word that is a
one-word vocabulary term also finds its "sounds like" spellings and the term
split into two adjacent words (0.5, like a prefix), and words that sound like
it (0.3) unless they are common. Neither ever counts as an exact match.

Debug builds retain `meeting record`, `watch`, `probe`, `transcribe`, and other
developer commands. Their `meeting list/show` commands use the read-only query
path too. The plural `meetings` commands are available in release builds.
Everything above only reads, except `meetings tags add`/`remove`, which
rewrite that meeting's `manifest.json` (and its exported Markdown) on disk
without contacting the app, which shows the change on its next rescan.
`meetings delete <id>`, `meetings retranscribe <id>`,
`meetings restore-transcript <id>`, and `meetings import <file>` go through
the running Hex over `/control`
([`cli.md`](cli.md#commands)). A meeting transcribed again in another language
carries `transcript_language` in its manifest.

## JSON version 1

Every JSON response has integer `version: 1`. Consumers should ignore unknown
fields; incompatible field changes require a new version. All `*_ms` fields are
integer milliseconds. Absolute timestamps use Unix time. Nullable fields are
present as `null`, except `raw_text`, which is omitted without `--raw`,
`score` and `snippet`, which are omitted without `--search`, `recording`, which
is omitted unless Labs › Keep recordings still holds the entry's audio file,
`range`, which
is omitted without `--from` or `--to`, `chapters`, which is omitted when a
meeting has none, `chapter`, which is omitted without `--chapter`, and a
meeting's `speakers` and an entry's `speaker`, which are omitted unless the
meeting has named speakers (macOS and Windows, `meetings.speaker_names`), and a
meeting's `tags`, which is omitted while Labs › Meeting tags is off. `yearly`
is always present in `hex history stats` output, which refuses while Labs ›
Dictation stats is off.
JSON goes to stdout; errors go to stderr with a nonzero exit status. Empty
results are successful responses. `truncated` reports the query's output limit,
not data already expired or evicted from the store.

```ts
type History = {
  version: 1
  retention: "off" | "day" | "week" | "month" | "forever"
  truncated: boolean
  entries: {
    id: number
    timestamp_ms: number
    application: string | null
    mode: string | null
    kind: "dictation" | "send" | "voice_action" | "printed" | "raw"
    final_text: string
    raw_text?: string // present only with --raw
    score?: number // present only with --search; higher is more relevant
    snippet?: string // present only with --search; matches wrapped in **
    recording?: string // absolute path to the kept WAV; only while Labs › Keep recordings has it
  }[]
}

type HistoryStats = { // hex history stats --json
  version: 1
  retention: "off" | "day" | "week" | "month" | "forever"
  dictations: number
  words: number
  audio_ms: number
  typing_wpm: number // the typing speed time_saved_ms assumes; saved as typing_wpm, 40 by default
  time_saved_ms: number // words / typing_wpm minutes minus audio_ms, floored at 0
  words_per_minute: number | null // null without recorded audio
  changed_by_output: number
  streak_days: number
  active_days: number
  hours: number[] // 24 local hours, index 0 = midnight
  busiest_hour: number | null // 0–23, the earliest hour on a tie
  daily: { day: number; dictations: number }[] // the last 30 local days, oldest first, zero on empty days, always ending today; empty when nothing matches; day is days since 1970-01-01, local time
  top_apps: { application: string; dictations: number }[] // at most 5, most first
  output_time: { profile: string; runs: number; median_ms: number; slowest_ms: number }[] // the 4 most run modes; an even count's median is the mean of its two middle runs, rounded down; fallback and transformation-only runs are left out
  yearly: { // always present; the command refuses while Labs › Dictation stats is off
    dictations: number // every kept day, not only what History still retains
    words: number
    audio_ms: number
    hours: number[] // 24 local hours across every kept day
    days: { day: number; dictations: number; words: number; audio_ms: number; hours: number[] }[] // at most 400 days, oldest first
  }
}

type Meeting = {
  id: string
  title: string
  timestamp_ms: number
  duration_ms: number
  application: string | null
  status: "starting" | "recording" | "transcribing" | "complete" | "interrupted" | "failed"
  in_progress: boolean
  transcript_source: "final" | "rolling" | "missing" // older builds also reported "draft"
  warnings: string[]
  speakers?: { // only when the meeting has named or voice-clustered speakers (meetings.speaker_names or Labs › Speaker diarization)
    id: string // per meeting, short and opaque ("s1"); never a call app's user id
    name: string // cleaned participant name, or "Speaker 1", "Speaker 2", … when separated by voice
    voice?: number // 1-based anonymous voice cluster number when separated by voice
    from: "call_app" | "calendar" | "user" | "voice"
  }[]
  tags?: string[] // only while Labs › Meeting tags is on; [] when untagged
}
type MeetingList = {
  version: 1
  meetings: Meeting[]
  skipped: { id: string; reason: string }[]
  truncated: boolean
}
type MeetingShow = {
  version: 1
  meeting: Meeting
  notes: { title: string; summary: string; generated_at_ms: number } | null
  range?: { from_ms: number; to_ms: number | null } // only with --from or --to
  chapters?: Chapter[] // only when the meeting has chapters
  chapter?: Chapter // only with --chapter
  entries: { // with a range or chapter, only the entries in it
    source: "microphone" | "system" // You / Them
    start_ms: number // relative to the meeting start
    end_ms: number
    text: string
    speaker?: string // a speakers[].id on a remote entry; omitted when Hex is not sure who spoke
  }[]
}
type Chapter = {
  number: number // counting from 1
  title: string // model-written
  summary: string // one line; may be empty
  start_ms: number // relative to the meeting start
  end_ms: number // the next chapter's start, or the meeting's end (now while recording)
}
type MeetingSearch = { // hex meetings search --json
  version: 1
  query: string
  meetings_searched: number
  hits: { // best first, at most --limit
    meeting: Meeting
    offset_ms: number | null // relative to the meeting start; null for stored notes
    speaker: string // "Notes" for stored notes
    score: number
    snippet: string // matches wrapped in **
    matched: string[] // the query terms or phrases the passage matched
  }[]
  skipped: { id: string; reason: string }[]
  truncated: boolean
}
type MeetingTags = { // hex meetings tags list --json
  version: 1
  tags: { name: string; meetings: number }[]
}
type MeetingChapters = {
  version: 1
  meeting: Meeting
  chapters: Chapter[] // empty when none are stored
  refined: boolean // boundaries corrected over the whole transcript after Stop
}
```

## Reads never start or change the app

These commands dispatch before logging, instance locking,
local API startup, permissions, GUI, and Hex Microphone. They open no microphone,
load no model, make no network request, and create no files or directories.
History reads one file descriptor, so an atomic replacement yields a complete
old or new snapshot. Malformed history produces an error without recovery writes.

Data comes from `~/Library/Application Support/hex`. `HEX_APPLICATION_SUPPORT_DIR` overrides the
root for fixtures or a mirrored copy (`%APPDATA%\hex` on Windows,
`~/.local/share/hex` or `$XDG_DATA_HOME/hex` on Linux). These commands are
available on every OS.

## Retention stays bounded in one store

The history cap is now 10,000 entries or 16 MiB of raw plus final text, whichever
is reached first, up from 2,000 / 4 MiB. Per-entry limits, owner-only files,
atomic replacement, expiry, explicit deletion, and Clear all remain shared with
the History pane. Older entries already evicted cannot be recovered by this change.

Keeping one store avoids a second set of expiry and deletion rules. A monthly
archive would need atomic rollover, ID deduplication, expiry while idle, and
deletion across every file. The larger cap is a bounded increment using the
existing store; it still rewrites the JSON file on each successful result. The
cap is not a guarantee to retain every result within a chosen window, and
Forever is also hard-capped. No separate archive is created.
