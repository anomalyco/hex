# Meetings

Record a call locally: Hex captures the other participants (system audio) and
you (microphone) as separate tracks, transcribes them locally, and saves a
Markdown transcript with `You` and `Them` turns. Recording starts automatically
only for calls answered Always record (Meetings › Settings › Calls), and
never stops automatically unless the Calls sheet's Stop when the call ends is
on or Labs › Stop every call recording when the call ends is on (see
[meetings.auto-stop](#record)). This map describes macOS; [Linux and Windows](#linux-and-windows)
lists where they differ.

Linked checks are locators unless an executed result is recorded below.

Every reader (pane, CLI, MCP, Copy Last and delta paste) uses the same
retention admission: expired finished meetings are hidden even before a
Trash sweep succeeds, while `final.pending` drafts remain readable. The
sweep still enumerates hidden folders so a failed Trash operation can retry.
Final transcript reads require both published NDJSON and Markdown. With
only NDJSON, readers use the rolling draft; read-only queries never rename
the Markdown temporary file. Explicit recovery can finish that publication.
Checks: `retention_expires_meetings_by_when_they_ended_and_skips_active_ones`,
`pending_final_keeps_an_expired_draft_visible_even_in_a_warm_query_cache`, and
`incomplete_final_publication_stays_a_draft_until_explicit_recovery`.

## How To Get To It

```ts
Meetings pane (macOS, Windows, and Linux)            // meetings.opt-in; off by default (graduated from Labs)
├── Off -> Meetings stays in the sidebar (hidden only under DisableMeetings);
│   its pane shows the one-screen setup (Turn on Meetings -> meetings.enabled = true)
├── On -> header switch Recordings | Settings; menu-bar / tray items, call detection
│   Settings view: When a call starts, After a meeting, Export, Advanced ▸
│   ├── System Audio Recording                  // meetings.permission; asked only now
│   │   ├── Untrusted row shown / Allow -> retired Hex IDs cleared (`ScreenCapture` + `AudioCapture`)
│   │   ├── Allow -> macOS prompt the first time (tour's permission_control)
│   │   ├── Decided before -> Privacy pane + drag guide ("System Audio Recording Only")
│   │   ├── Asked -> pulse; TCC preflight re-read on each poll, no reopen needed
│   │   ├── Returned from System Settings still untrusted -> "Still grey? Fix it"
│   │   │   (`AudioCapture` reset on running bundle + retired IDs, re-prompt / guide)
│   │   └── Granted -> the Allow pill morphs into a green Allowed; moves to Advanced
│   ├── After a meeting -> Summaries, Keep meetings, Keep audio (Same as
│   │   meetings by default)
│   ├── Export -> Transcript folder (~/Documents/Hex Meetings; Reveal opens
│   │   the folder itself; choose another folder; its error shows here),
│   │   Descriptive meeting file names, Separate notes file (both off;
│   │   meetings.export.*)
│   │   └── Summaries pop-up (meetings.summaries; one-time migration
│   │       "meeting-summaries-choice" from the two retired switches)
│   │       ├── Off -> "No titles or summaries"
│   │       ├── On this Mac (default) -> Apple Intelligence only; "Titles and
│   │       │   short summaries, written on this Mac"; never sends anything to
│   │       │   OpenCode, so the old OpenCode fallback is gone
│   │       │   └── Apple Intelligence unavailable -> the option stays chosen
│   │       │       but disabled ("Turn on Apple Intelligence in System
│   │       │       Settings"); the row's line turns amber "Turn on Apple
│   │       │       Intelligence in System Settings to write them on this Mac";
│   │       │       a meeting records notes_error as before
│   │       └── OpenCode -> "Sends the transcript to your OpenCode model";
│   │           Model nests under it: a searchable picker of the running
│   │           OpenCode's models (refreshed each time it opens; no Refresh),
│   │           "OpenCode's default model" first (clears
│   │           meetings.opencode_model, so every title and summary is one
│   │           request that names no model: OpenCode's own default answers,
│   │           and the transcript never reaches another provider); a pick is
│   │           used alone, no fallback.
│   │           OpenCode missing or failing -> a notice with Check again /
│   │           Retry, the saved model kept and shown by its ID (#1107, #1301)
│   │       // checks: summaries_are_one_choice_with_opencode_s_model_under_it,
│   │       // on_this_mac_without_apple_intelligence_stays_chosen_with_the_fix
│   │       // (tests/panes.rs); scenes meetings-summaries,
│   │       // meetings-summaries-unavailable, meetings-summary-model
│   ├── Advanced -> Show recording indicator (on by default; corner-snapping
│   │   capsule) and the System Audio Recording row once allowed
│   └── When a call starts -> the Calls row, then (macOS) Connect calendar
│       │   and reminders before meetings // meetings.calendar
│       ├── Calls row -> the answer every call gets ("Ask each time"), the
│       │   icons of up to four apps and websites with their own answer
│       │   (then "+N"), and a line naming them ("Slack huddles: Record
│       │   automatically", or "2 apps and websites answer differently");
│       │   the whole row opens the Calls sheet // meetings.policy
│       │   └── Calls sheet
│       │       ├── When a call starts -> Ask each time (default) / Record
│       │       │   automatically / Don't offer, each with what it does
│       │       │   (meetings.default_policy). Choosing one moves every app
│       │       │   and website that followed the old answer with it.
│       │       │   └── Stop when the call ends (off;
│       │       │       meetings.stop_when_call_ends) nests under Record
│       │       │       automatically while it is the answer or any app or
│       │       │       website records automatically; its line names the
│       │       │       grace (AUTO_STOP_GRACE, 30 s). Labs › Stop every call
│       │       │       recording when the call ends extends the same stop to
│       │       │       the other recordings (see Record); the two switches are
│       │       │       separate, and each one alone is enough for its own
│       │       │       recordings
│       │       ├── Apps and websites -> every app and website Hex has seen
│       │       │   a call in, newest first, then those with a saved answer
│       │       │   it hasn't seen since; each row: icon, name, last seen
│       │       │   (Today, Yesterday, weekday, else date) and its answer.
│       │       │   Rows that follow the default read dimmed; Don't offer
│       │       │   rows stay listed
│       │       │   └── nothing yet -> "Apps and websites show up here after
│       │       │       Hex sees a call in them."
│       │       └── Done / Escape -> close (Escape closes an open row menu
│       │           first)
│       │       // checks: the_calls_sheet_saves_the_default_and_each_answer,
│       │       // an_empty_calls_sheet_says_what_fills_it (tests/panes.rs);
│       │       // scenes meetings-calls, meetings-calls-empty
│       ├── Icons: the app's own icon from the application catalog (macOS
│       │   bundles, Linux .desktop entries, Windows executables), loaded
│       │   off the UI thread and cached; a website gets its service's
│       │   mark when known, else a globe; nothing is fetched
│       ├── Labs › Select all calendars -> one Select all / Deselect all button
│       │   beside the Calendars row // labs.calendar_bulk_select
│       └── Labs › Upcoming meetings in menu bar -> the same meetings in the status menu // labs.calendar_menu
└── Off -> Controller idles; no microphone-activity inspection or shortcut;
           the pane returns to its setup screen

Debug builds -> Recording and settings available without opt-in (DEVELOPER_FEATURES_ENABLED)
Agents -> hex mcp (read-only MCP server; works whether or not Meetings is on)
Subtitles -> hex meetings show <id> --srt | --vtt   // always on (#633; graduated from Labs)
             one cue per transcript entry (You / Them), timed by entry offsets,
             not word timings (docs/transcript-cli.md; no export button in the
             window yet)
Apps -> GET /meetings/events on the local API      // always on (#964; graduated from Labs)
        one SSE event per meeting once its final transcript is written:
        {"type":"meeting.finished","id":"<id>"}, nothing else; one subscriber
        (docs/streams.md)
Recordings list icons                               // always on (#1290; graduated from Labs)
        each row's title gets a small faint icon: Zoom, Google Meet, Teams,
        Slack, or Webex when the meeting's app names it, else a neutral call
        icon (FaceTime, Discord, WhatsApp, manual recordings)
        (platform_icon in rune_ui/meetings.rs; CallProvider::from_meeting_app in
        calendar.rs; check: platform_icons_fall_back_to_a_neutral_one; goldens
        meetings light/dark show Zoom, FaceTime, and the neutral icon)
Import audio                                        // Labs › Import audio, off by default (macOS)
        Meetings header -> Import audio… beside Start recording; only while
        the lab is on and nothing records
        ├── While an import runs the button stays visible; choosing another
        │   file is refused until it finishes
        ├── Native picker filters WAV, M4A, MP3, AIFF, AIF, and CAF
        ├── Off -> no button, dialog, decoder, or watcher command
        └── see Import Audio (Labs) below
Delete transcript lines                       // Labs › Delete transcript lines, off by default (every OS)
        finished meeting detail -> Select lines beside Copy; every turn gets a check column
        ├── Press a turn (You and Them together) to select every published line
        │   under it; adjacent same-speaker entries within 3 s coalesce into one
        │   turn, so the request carries all their (source, start_ms, end_ms) keys
        ├── The bar counts the turns clicked (Delete 1 line / Delete {n} lines,
        │   with singular strings for one); Delete lines… only arms, the
        │   confirmation sends one request, and Escape or Cancel leaves without asking
        ├── Its summary, provisional title, and chapters are removed with the
        │   lines, since their stored text came from them; Regenerate summary
        │   reads the edited transcript
        └── see Delete transcript lines (Labs) below
Live transcript scrolling                           // always on (#1332; graduated from Labs)
        while the selected meeting is Starting or Recording (no Stop
        pending), the detail card's scroll sticks to the bottom: new turns
        stay in view; scrolling up stops following, scrolling back to the
        bottom follows again. Finished meetings scroll by hand
        (follows_live_transcript in rune_ui/meetings.rs; not observed on a real call)
```

Requires the selected local dictation model, Microphone, and System Audio
Recording (the "System Audio Recording Only" list under Privacy & Security ›
Screen & System Audio Recording; `NSAudioCaptureUsageDescription`). Screen
Recording alone still works through the ScreenCaptureKit fallback. The opt-in is `meetings.enabled` in `settings.json`, alongside
`meetings.show_recording_indicator` (default `true`),
`meetings.recording_indicator_corner` (default `top_right`), and
`meetings.recording_indicator_display` (only chosen while Labs › Indicator on
any display is on; left out of the file while the indicator rests on the
primary display) ([app_settings.rs](../../src/app_settings.rs)
`MeetingSettings`). Recording
refuses to start without either grant and asks macOS for System Audio Recording.

## Linux and Windows

The same controller, recorder, transcript pipeline, store, pane, capsules,
and notes run on both Linux and Windows (in the sidebar, off by default). Only these
adapters differ ([meeting/linux.rs](../../src/meeting/linux.rs),
[meeting/windows.rs](../../src/meeting/windows.rs),
[microphone_activity/linux.rs](../../src/microphone_activity/linux.rs),
[microphone_activity/windows.rs](../../src/microphone_activity/windows.rs),
[meeting/runtime.rs](../../src/meeting/runtime.rs)):

```ts
System audio                                      // meetings.system-audio
├── Linux -> one pw-record per hardware sink, each capturing that output's
│   monitor (stream.capture.sink, node.dont-fallback/dont-reconnect, and
│   target.object = "<sink>"), mixed into the one system track (#1801), so a
│   call playing on a headset or dock that isn't the default output is
│   recorded. Sinks come from `pactl get-default-sink` and
│   `pactl -f json list sinks`, keeping only sinks whose properties carry
│   `device.api` (alsa, bluez5, ...) so a virtual sink (EasyEffects,
│   filter-chain, loopback, combine, null) is not captured alongside the
│   hardware sink it forwards into: the default first among them, each once,
│   and a name that would change pw-record's property string (a quote, brace,
│   backslash, or whitespace) is skipped. When no listed sink is a device,
│   only the default is captured. A capture that ends while its sink is still
│   listed is started again on the next 2 s check, backing off 500 ms up to
│   5 s while it keeps ending (one that ran a second starts the wait over),
│   and retried until Stop; the other outputs keep recording untouched. The
│   source fails only when no capture is left (naming the last one's exit) or
│   when no monitor delivered audio for 3 s. That same check re-reads the
│   sink list and reopens the source when the set changed, keeping the open
│   captures when the sound server can't be read or lists nothing (a changed
│   default alone does not reopen); a fallback capture reopens into one per
│   output once sinks can be read. When that read fails or lists nothing, one
│   untargeted pw-record follows the default output as before. No pw-record
│   -> recording refuses with "Install
│   PipeWire's pw-record"; --raw only where its help lists it (PipeWire
│   1.3.81+), since 1.2 and older reject it and already pipe raw audio on -
│   // checks: every_hardware_output_is_captured_with_the_default_first,
│   // a_virtual_default_and_hardware_outputs_capture_only_the_hardware,
│   // only_virtual_sinks_capture_just_the_default,
│   // a_sink_listed_twice_is_captured_once, nothing_listed_captures_nothing
│   // (audio/output_route.rs); a_capture_targets_its_own_sink_and_the_
│   // fallback_keeps_the_default,
│   // a_sink_name_that_would_change_the_property_string_is_skipped,
│   // a_reordered_sink_list_is_not_a_change,
│   // an_exited_monitor_is_restarted_while_its_sink_keeps_its_name, and
│   // a_monitor_that_ends_right_after_each_restart_keeps_backing_off
│   // (meeting/linux.rs); the mix by
│   // audio_on_any_output_reaches_the_system_track (meeting/capture.rs, now
│   // run on every platform); NOT verified by hand: no multi-sink capture has
│   // been recorded on a real PipeWire session, and whether target.object
│   // links each pw-record to that sink's monitor is unconfirmed
└── Windows -> WASAPI loopback (cpal) of the outputs the call app plays on,
    mixed into the one system track, so a call playing on a headset that
    isn't the default output is recorded (#1221). A call recording prefers
    the outputs where the app's own microphone holder also plays, then any
    output one of its processes plays on, so a virtual mixer's (SteelSeries
    Sonar, VB-Cable, Voicemeeter) playback of the user's processed
    microphone and replay of the call is not mixed in; for a manual
    recording, every active output is heard. While a detected call app has
    no playback session yet, or its sessions can't be read, every output is
    heard until the 2 s check finds the app's outputs. When none of the
    app's outputs open, Hex hears every output and stops following the app
    for that source. Silence while nothing plays is padded on resume. A
    route check every 2 s reopens on a changed output list while hearing
    every one, or when the app's outputs move (by endpoint id): a changed
    microphone-holder set, or any change between app sets. Outputs chosen
    from the microphone holder stay open for an app set that still covers
    them: that is the same call seen without its holder, so reopening only
    for a second process's extra outputs would reopen back on the next
    check once the holder returns. Once the outputs came from an app set,
    only that same set stays open, because a new endpoint would otherwise
    never be heard. A temporarily absent session or a failed enumeration
    keeps the current outputs too. A source that stopped following the app
    because none of its outputs would open follows it again when a changed
    output list reopens it. An output whose loopback fails is dropped while
    the others keep recording.
    // checks: the selection is pure and tested in
    // meeting/loopback_route.rs: the_microphone_holder_s_output_beats_
    // another_process_of_the_same_app,
    // a_microphone_holder_that_plays_nothing_falls_back_to_the_app_s_outputs,
    // the_mixer_s_microphone_endpoint_is_never_chosen,
    // an_app_with_no_active_render_session_hears_every_output,
    // a_manual_recording_hears_every_output, and its route changes by
    // a_different_microphone_holder_output_reopens,
    // an_app_output_set_that_covers_the_current_one_does_not_reopen,
    // an_app_output_set_that_leaves_out_the_current_one_reopens,
    // an_app_set_that_grows_beyond_an_app_set_reopens,
    // an_app_set_equal_to_the_microphone_holder_s_does_not_reopen,
    // every_output_keeps_what_is_open; the mix still by
    // audio_on_any_output_reaches_the_system_track (meeting/capture.rs, shared
    // with Linux);
    // unverified on real hardware
Call detection                                    // meetings.detect
├── Linux -> one pw-dump --monitor: running Stream/Input/Audio nodes that are
│   not monitor captures, by application.process.binary (node or client)
└── Windows -> active IAudioSessionManager2 sessions on every capture device,
    by process image name
    └── executables map to the macOS keys (zoom -> us.zoom.xos, chrome ->
        com.google.Chrome, ms-teams.exe -> com.microsoft.teams2, ...)
Browser calls -> a browser holding the microphone is a browser call after 20 s
    ├── browsers: chrome, chromium, brave, helium (helium-browser), firefox,
    │   zen (zen, zen-bin; the Flatpak or tarball build, content processes
    │   included), msedge, vivaldi (vivaldi-bin, vivaldi-stable,
    │   vivaldi-snapshot; a Vivaldi web app runs in Vivaldi's process);
    │   others are not detected (#1105)
    ├── Linux -> offered as "<browser> call detected": no site is read yet, so a
    │   call on any website (Teams on the web, a Teams web app/PWA, Meet, ...)
    │   is a browser call, never the Microsoft Teams (or other service's)
    │   choice; Always record isn't offered for it
    └── Windows -> the microphone-holding browser's visible windows are read
        through UI Automation, at most six, one read in flight and 2 s for
        the whole read (a hung provider leaves their titles): a page address
        or window title naming a call (Meet, a Teams page, ...) offers that
        service with its site, and Always record follows it like any known
        call; a page that names no call stays "<browser> call detected"
        └── the browser executable's windows, not the microphone process's:
            a Chromium audio utility process has none; each window's search
            stops at its first Document, so a page's content is not
            searched, and the whole-window title is reduced to the page's
            (Edge's profile name, its other-tab count, and the zero-width
            space in its name removed)
Stop when the call ends -> the same row and 30 s grace as macOS
    (meetings.stop_when_call_ends). The call app counts as present while it
    holds the microphone OR still plays output: Windows any active render
    session on any output of its processes (IAudioSessionManager2), Linux a
    running Stream/Output/Audio node of its executable in the same pw-dump
    graph. A failed read counts as playing, so a muted call is never stopped;
    on Linux the graph is briefly empty right after its monitor (re)starts,
    which reads as not playing, harmless because the microphone read is empty
    too and an absence only counts after 3 s. Windows and macOS skip an
    individual output, session, or process that can't be read
    // checks: running_output_streams_say_whether_an_app_still_plays
    // (microphone_activity/linux.rs); Windows has no automated check
    ├── not observed on a real muted call on either OS
    └── A page naming a different call ends the recording after the same
        grace (#1775) on Windows too, untested there; never on Linux, which
        reads no site
Labs › Stop every call recording when the call ends -> the same switch as
    macOS (labs.stop_any_call_recording, off by default): an offered or
    by-hand recording stops 3 s after the call app it watches leaves the
    microphone and goes quiet, then 30 s of grace under the "Hex stops
    recording in 30 s unless you keep recording" capsule, with Keep
    recording and the call coming back dropping the stop, even with Stop
    when the call ends off. There is no calendar here, so no calendar
    reminder's recording to stop. An offered recording watches the app
    detection named (a browser holds the microphone until it lets it go;
    its page is not read for this). A by-hand recording watches the one
    native call app on the microphone when it starts: the executable names
    (ms-teams.exe, teams-for-linux, zoom, ...) map to the same canonical
    keys detection uses, with browsers left out
    └── On GNOME Wayland without Labs › Call recording controls on GNOME
        the capsule can't show: an offered call is started with the
        Meetings pane's Start recording, a by-hand start, so a browser call
        isn't watched, and a by-hand recording stops about 30 s after its
        call ends with no Keep recording prompt shown
    // check: windows_and_linux_executables_link_to_their_canonical_call_app
    // (meeting/watcher/call_end.rs); not observed on a real Windows or
    // Linux call
Permissions -> none asked; the System Audio Recording row is macOS-only
Calendar -> none (no Connect calendar row)
Notes and live chapters -> After a meeting › Summaries is a switch (off by
    default; on = OpenCode): "Titles and short summaries. Sends the transcript
    to your OpenCode model"; Model nests under it while on, as on macOS
    (migrated from Summarize with OpenCode)
    // check: summaries_are_a_switch_off_a_mac (tests/panes.rs)
    ├── Summarize -> "Writing a title and summary with OpenCode…" (never
    │   Apple Intelligence off a Mac that has it)
    └── No writer (OpenCode not running) -> "Notes could not be written." with
        the reason, recorded as notes_error (#1151: it was dropped silently)
Idle sleep -> systemd-inhibit idle:sleep (Linux),
    SetThreadExecutionState (Windows) while recording
Tray -> Record meeting, Stop & transcribe, Copy last meeting transcript
    while Meetings is on
Quit while recording or transcribing -> audio kept; the transcript finishes at
    the next launch
Offer capsule can't open (Linux; GNOME on Wayland opens no interactive
    overlay there, only the HUD on XWayland, #1271)
    -> 2 s after the offer Rune reports the overlay unavailable -> logged
       "meeting recording offer could not show", and the window opens on
       Meetings saying so with Rune's reason; its Start recording records;
       while Labs › Call recording controls on GNOME is off, the note
       names it
    ├── Labs › Call recording controls on GNOME on (off by default, #1274),
    │   layer-shell missing, this user's Xwayland already running (checked at
    │   each show; never started) -> offer and recording capsules float on
    │   XWayland: override-redirect, clicks on their buttons, never keyboard
    │   focus; if Rune still can't open them, the pane path above
    │   // checks: linux/meeting_capsules.rs gating tests; not run on GNOME
    └── not observed on a real GNOME session; no automated check
Files -> Reveal files opens the recording folder itself (Explorer and
    xdg-open open it); Reveal Markdown additionally appears while the
    exported .md exists and selects it (Explorer gets `/select,"<path>"`,
    with the switch outside the quotes so a folder such as `Hex Meetings`
    stays one path) or opens the folder holding it (xdg-open); Delete moves
    to the freedesktop Trash or the Recycle Bin
    // checks: explorer_opens_a_folder_itself_without_the_select_switch;
    // not observed on a real Windows machine
```

The pane's Start recording, Stop & transcribe, Rename, Delete, Reveal, and
Summarize run in the window's own process there. Until
[#566](https://github.com/anomalyco/hex/issues/566) they went to the OS host,
which ignored meeting requests, so a deleted recording stayed listed and no
error showed. Check: `pane_requests_reach_the_window_s_own_meetings` in
[rune_ui/meetings.rs](../../src/rune_ui/meetings.rs); a Recycle Bin delete on
a real Windows PC has not been observed.

Not on Linux yet: website names for browser calls (Windows reads its
browsers' windows, macOS their tabs). Not on Linux and Windows yet: Copy
section from the tray (`hex meetings` and `hex mcp` are wired through
`ControlCli` on every OS). Dragging a capsule to
another corner works on Windows, on X11 desktops, and on a capsule floated on
XWayland (GNOME with Labs › Call recording controls on GNOME), though none of
that has been tried by hand on a real Windows PC or X11 desktop; only a native
Wayland capsule returns to the corner it started in
(`primary_screen_size` in
[rune_ui/meeting_capsules/screen.rs](../../src/rune_ui/meeting_capsules/screen.rs)).
Every capsule otherwise stays on the primary display, on every OS; Labs ›
Indicator on any display is the opt-in that lets a release land on the display
under the pointer (macOS and Windows, `labs.meeting_indicator_display`; see
[the floating indicator](#record)).
Verified: Linux and Windows x64 build and lint
(`cargo clippy`, `cargo xwin clippy`); the single default-output PipeWire
monitor capture and the pw-dump parsing were checked by hand on Arch/niri
before #1801. Not verified: the multi-sink capture #1801 added has not been
run against a real PipeWire session (neither has `target.object` been shown to
link each `pw-record` to that sink's monitor), a recorded call end to end on
either OS, Windows loopback and session detection on hardware, the
audio-output read behind Stop when the call ends (a Windows render session
and a Linux PipeWire output node on a real muted call), and whether the new
Teams on Windows may play through msedgewebview2.exe: Hex does not map that
process to Teams, so its output would not count as playing.

## Choosing meeting audio (Labs)

Labs › Choose meeting audio (`labs.meeting_audio_source`, off by default,
every OS) adds **Computer audio** to Meetings › Settings: all computer
audio, one output device, or one app. The
choice is saved in `labs.meeting_audio_source_choice` as `"all"`,
`{"app":{"id":…,"name":…}}`, or `{"output":{"id":…,"name":…}}`
([meeting/audio_source.rs](../../src/meeting/audio_source.rs)). With the lab
off, the saved choice is ignored and the system track is exactly today's; on
with All computer audio chosen, it is too. Every OS capture source re-reads
the effective choice on its 2 s route check: another choice reopens it, and
Linux follows a chosen app's streams in place, so a choice applies
mid-recording.

```ts
Computer audio                                  // labs.meeting_audio_source
├── all computer audio -> every output, as before
├── one output -> only that output's monitor, loopback, or device
│   ├── macOS -> a Core Audio tap on that device's UID, its own aggregate,
│   │   excluding Hex's own sounds
│   ├── Windows -> that WASAPI endpoint's cpal loopback, matched by the
│   │   endpoint id the pane listed; one that isn't listed records silence
│   ├── Linux -> that sink's monitor, the one the pane listed
│   └── Windows and Linux record Hex's own sounds played on that output, as
│       all computer audio does there
├── one app -> only that app's playback
│   ├── macOS -> every one of the app's Core Audio process objects, its
│   │   helpers by canonical bundle id included and whether it plays now or
│   │   not, so a helper that starts playing is heard without a rebuild;
│   │   Hex's own audio never
│   ├── Windows -> WASAPI process loopback of its executable's process tree,
│   │   such as ms-teams.exe (Windows 10 version 2004 or later); its
│   │   process-tree roots are looped back once each and mixed, so choosing
│   │   a launcher such as Chrome, Terminal, or Steam also records every app
│   │   it launched. The pane names an app by its playing session's process,
│   │   climbing to a parent only for a known helper of it (a WebView2
│   │   helper, or the browser's own child sharing its executable) that
│   │   started first, so new Teams' WebView2 children are Teams and an app
│   │   Chrome or Hex launched is listed as itself
│   └── Linux -> its running Stream/Output/Audio nodes in PipeWire, added and
│       removed as they appear and go
├── chosen source isn't present -> the system track records silence and keeps
│   its place on the timeline; the 2 s route check starts recording when it
│   appears
│   ├── an app that isn't playing -> silence until it plays
│   └── an output that was unplugged -> silence until it returns
├── the choice changes -> the open source reports it on its route check and
│   reopens with the new choice, so it applies mid-recording
├── never every output -> a chosen source never falls back to all audio
└── save -> a malformed or unknown saved value loads as all computer audio,
    and a saved app or device missing from the list stays the shown choice
    with "not playing now" or "not connected"
```

Listing runs off the window thread
([rune_ui/meetings/audio_source.rs](../../src/rune_ui/meetings/audio_source.rs)):
Linux reads `pactl -f json list sinks` and the one PipeWire `pw-dump
--monitor` graph, macOS reads Core Audio process objects and output devices,
and Windows reads `IAudioSessionManager2` render sessions and cpal's outputs.
The Meetings row asks again every 3 s while its Settings view shows. An app is
named on Windows by the process its playing session's helper chain reaches,
and Hex's own playback and its `pw-cat` children are left out on Linux.

On macOS the choice is a private Core Audio process tap
([meeting/macos/system_audio.rs](../../src/meeting/macos/system_audio.rs)).
Every output keeps the global tap that excludes Hex, with ScreenCaptureKit as
its fallback. One app taps `initMonoMixdownOfProcesses` over every one of
the chosen app's Core Audio process objects, whether it plays output now or
not, so a browser's renderers or Teams' and Zoom's helpers are the app, a
helper that starts playing is heard without rebuilding the tap, and Hex's own
processes never are. A tap rebuilt for a changed process set first forwards
the audio it already queued, but the rebuild is not lossless: the audio
between that queue and the new tap's first IO cycle is lost.
One output taps `initExcludingProcesses:andDeviceUID:withStream:` with stream
0, and its private aggregate names that device as its main and clock device
instead of the default output; the device is not a sub-device, which is what
left USB interfaces delivering nothing to the IOProc, and a tap-only aggregate
is built if Core Audio refuses that. A chosen app's process objects, or a
chosen output's presence, is re-read on the same 2 s route check the default
output uses and the tap is rebuilt in place when it changes; while nothing
matches, the source delivers no audio and the track writer pads the gap when
it returns. A chosen source never falls back to ScreenCaptureKit, which would
record the whole display, and never widens to all audio: a tap that cannot be
created fails that stream and the supervisor retries it. A chosen source
needs System Audio Recording consent for the tap even when Screen Recording
is granted, since only a process tap records just that app or output; an
unanswered prompt fails the open, and the supervisor's next open succeeds
once it is answered. Output devices are listed by
`kAudioDevicePropertyDeviceUID` with the name Core Audio reports
(`kAudioObjectPropertyName`), the default first.

On Linux the choice is one `pw-record` for the chosen sink, or one per
running Stream/Output/Audio node of the chosen app
([meeting/linux.rs](../../src/meeting/linux.rs)). An app's captures are added
and removed in place on each 2 s route check, so a stream that opens mid-call
is heard without the gap a reopened source would leave; each spawned capture
carries its own generation, and its audio and exit are ignored once its slot
holds a newer capture, so a stopped stream's buffered packets are never mixed
into the one that replaced it and its exit never kills that child. While the
chosen app or sink is absent the source records synthesized silence, which is
kept out of the digital-silence watch: waiting for a chosen source to return
is not a stalled stream.

On Windows the choice is read as the system source opens: one output
opens that endpoint's existing cpal loopback, and a chosen app opens WASAPI
process loopback (`ActivateAudioInterfaceAsync` on
`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`, which converts the app's rate and
channels into the requested format) for each process-tree root whose
executable matches the id, mixed into the one track
([meeting/windows/process_loopback.rs](../../src/meeting/windows/process_loopback.rs)).
The pane names an app by the process a playing session belongs to: it climbs
to the parent only when the child is a known helper of that parent
(`msedgewebview2.exe` under its host app, or a process sharing the browser's
own executable) and the parent's creation time, from `GetProcessTimes`,
is earlier than the child's, so a recycled pid cannot stand in for a launcher
that never started it. Anything else - a game Steam started, a site or PWA
Chrome opened, a program Terminal or VS Code ran - is listed as its own app,
so its session is not attributed to the launcher. Recording is by process
tree, though: choosing a launcher app (Chrome, Terminal, Steam, VS Code)
also records every app it launched, and choosing the launched app records
only that app. A WebView2 helper is never attributed to Hex, and Hex's own
pid is never a capture root. The walk stops at `explorer.exe`,
`svchost.exe`, `services.exe`, `wininit.exe`, a reserved pid, an exited
parent, or a cycle. New Teams' `msedgewebview2.exe` children are therefore
listed and captured as `ms-teams.exe`, a WebView2 tree is not looped back
per session, and a WebView2 helper with no host in the process list is not
listed as an app of its own, since capturing `msedgewebview2.exe` would
record every app that uses WebView2. A chosen output that is unplugged closes
its loopback and records silence; the 2 s route check opens it again when it
returns. An app that isn't running, or whose process set changes, is
re-listed on the same check and reopens then. An app that is running but
whose roots would not open fails the open, so the supervisor retries with its
bounded backoff rather than staying silent; once one root records, a root
that fails to open or whose stream ends is retried on its own with that same
backoff while the others keep recording. The choice never widens to every
output either way. Process loopback needs
Windows 10 version 2004 (build 19041) or later; on an older build the
activation fails and keeps being retried, and the track records silence
meanwhile. With the lab off, or All computer audio chosen, the Windows source
is exactly the loopback described above, call-app routing included, and its
route check never reports a choice change while the lab is off.

Checks: `a_choice_records_only_its_own_source`,
`an_apps_streams_are_added_and_removed_without_reopening_the_source`,
`a_capture_targets_its_own_sink_and_the_fallback_keeps_the_default`,
`an_exited_monitor_is_restarted_while_its_sink_keeps_its_name`, and
`an_event_from_a_replaced_capture_never_reaches_its_slot`
([meeting/linux.rs](../../src/meeting/linux.rs));
`a_chosen_sources_synthesized_silence_is_not_a_stall`
([meeting/capture.rs](../../src/meeting/capture.rs));
`running_output_streams_name_their_apps_and_node_targets` and
`hex_own_playback_is_never_an_app_to_choose`
([microphone_activity/linux.rs](../../src/microphone_activity/linux.rs));
`a_chosen_meeting_app_taps_every_one_of_its_processes`,
`a_helper_process_belongs_to_the_app_its_bundle_id_names`, and
`hex_is_never_an_app_a_meeting_records`
([microphone_activity.rs](../../src/microphone_activity.rs));
`an_audio_session_belongs_to_its_top_most_ancestor_outside_the_shell`,
`an_app_launched_by_another_app_is_its_own_app`,
`a_browser_child_sharing_its_executable_is_the_browser`,
`a_webview_helper_merges_with_the_app_that_hosts_it`,
`a_parent_that_started_after_its_child_does_not_merge`,
`a_parent_cycle_stops_the_ancestor_walk`, and
`an_app_id_matches_its_executable_regardless_of_case`
([microphone_activity/windows.rs](../../src/microphone_activity/windows.rs));
`a_meeting_lists_each_output_once_with_the_default_first`
([audio/output_route.rs](../../src/audio/output_route.rs));
`an_output_is_named_by_its_endpoint_id_or_its_name` and
`a_saved_output_matches_only_its_own_endpoint`
([meeting/windows.rs](../../src/meeting/windows.rs)), and
`the_roots_of_an_app_are_its_processes_whose_parent_is_not_its_own`,
`the_executable_matches_regardless_of_case_and_only_exactly`,
`an_orphan_whose_parent_has_exited_is_a_root`,
`hex_is_never_a_part_of_a_capture_target`,
`process_loopback_asks_for_16_bit_stereo_at_the_requested_rate`, and
`interleaved_16_bit_frames_become_mono_float`
([meeting/windows/process_loopback.rs](../../src/meeting/windows/process_loopback.rs));
the choice's serde and gate tests in
[meeting/audio_source.rs](../../src/meeting/audio_source.rs);
`an_invalid_meeting_audio_source_choice_loads_all_computer_audio` and the
save/load round trip ([app_settings/persistence/tests.rs](../../src/app_settings/persistence/tests.rs));
`meeting_audio_source_lists_all_audio_and_keeps_a_missing_choice_visible`
([rune_ui/tests/panes.rs](../../src/rune_ui/tests/panes.rs)). Not verified on a
real PipeWire session: whether `target.object` links a capture stream to an
app's playback node, like the existing unverified sink targeting, and whether
a `pw-record` added mid-call links without reopening the others. macOS app
taps compile and lint, but no app capture has been recorded on hardware, so
neither the timing a rebuilt tap's forwarded audio lands at nor its
non-lossless gap is measured. macOS output-device taps are unverified on
hardware too: none has been recorded, so a device-pinned tap's aggregate
clock is unmeasured. Not verified on Windows hardware either: no Windows
machine has recorded with the chosen output or app, and CI has no audio
devices, so the WASAPI process loopback is compiled and its pure logic tested
there but never opened. An app that plays call audio from a helper outside
its process tree is not captured; a child process, WebView2 behind the new
Teams included, is part of the tree.

## Sub-features

### Detect And Offer

```ts
Zoom / Teams / Slack huddle / FaceTime / WhatsApp / Discord / browser call uses the microphone
  (WhatsApp: net.whatsapp.WhatsApp, the older desktop.WhatsApp, WhatsApp.exe or
  WhatsApp.Root.exe on Windows, web.whatsapp.com in a browser; 20 s, as voice
  notes also hold the microphone; Gather: com.gather.GatherV2 and its helpers,
  com.gather.Gather, Gather.exe, app.v2.gather.town and app.gather.town; 20 s,
  as sitting in a space can hold it; Discord: com.hnc.Discord and its helpers,
  its Canary and PTB builds, Discord.exe, the Linux discord binary and Flatpak,
  #1283)
Signal / Telegram / WeChat / LINE / Webex / Element / Phone / Kontur Talk call, or a
  browser call on voice.google.com, messenger.com, facetime.apple.com,
  web.groupme.com, webex.com, or ktalk.ru       // always on (graduated from Labs)
  (Signal: org.whispersystems.signal-desktop; Telegram: ru.keepcoder.Telegram,
  com.tdesktop.Telegram, org.telegram.desktop; WeChat: com.tencent.xinWeChat;
  LINE: jp.naver.line.mac; Webex: com.webex.meetingmanager,
  com.cisco.webexmeetingsapp, Cisco-Systems.Spark (CiscoCollabHost.exe on
  Windows); Element: im.riot.app; Phone: com.apple.mobilephone; Kontur Talk
  (Толк): kontur.talk and its kontur.talk.helper* helpers, and any *.ktalk.ru
  page as one ktalk.ru site, #2890;
  Signal, Telegram, WeChat, LINE, Element, Messenger, and GroupMe wait 20 s,
  as voice notes and clips also hold the microphone; Webex, Kontur Talk, and
  Phone wait 2 s)
  -> CoreAudio input process -> canonical host app   // parent PID + bundle ID
  -> On the microphone for 2 s by the monotonic clock // meetings.detect
     │   Google Meet, Banshee (banshee.app), and Teams pages
     │   (teams.microsoft.com, teams.cloud.microsoft, teams.live.com) in a
     │   browser count as known services; a slow watcher loop never
     │   stretches the time
     └── Browser on a page that is not a known call site -> 20 s,
         so voice notes and dictation fields are not offered
  -> Provider = the website when known, else the app; the website's answer
     when it has one, else the app's (a browser's answer covers its other
     sites), else the default (meetings.default_policy, Ask each time).
     A Teams page uses the Microsoft Teams app's answer.
     The watcher records the provider in the seen list (below).
     ├── Don't offer -> nothing shown; an earlier offer stays snoozed
     ├── Always record -> starts recording, no offer   // meetings.auto-record
     │   └── a default of Always record starts only calls Hex can
     │       name (not a browser on an unknown page); those are offered
     │   └── recording capsule says "Started automatically" for 10 s; with the
     │       indicator off, a "Recording automatically" capsule with Stop
     │       and ✕ (✕ only hides it; the recording goes on, in the menu bar).
     │       Its icon slot is the call-ended capsule's: the call app's icon
     │       (the provider's mark for a web call), with the red recording dot
     │       on its bottom-right corner where call ended draws its ring
     │       (RecordingStarted carries app and application;
     │       auto_started.rs; icon loading not observed on a real call)
     └── Ask -> Capsule below the menu bar, focus-free  // meetings.offer
         ├── Title: the app named first, "Google Meet call detected", "meet.jit.si call detected",
         │   "Brave Browser call detected" (site unknown), or the meeting's name
          ├── The app's local icon, or the website's bundled service mark when
          │   known. Otherwise a neutral call icon, never the hosting browser's.
          │   The same 24 pt slot keeps the title aligned as a local icon loads.
          ├── Record -> request this call once, without waiting for the animation
          │   ├── The same surface contracts in its corner, the offer fading out
          │   │   under its moving edge. “Starting…” shows at the pill's resting
          │   │   place, and only once a start has taken 180 ms; a quicker start
          │   │   goes straight to the timer. Reduce Motion lands the pill and
          │   │   fades the arrival
          │   ├── Only once capture starts -> live field + timer, or hide if the indicator is off
          │   ├── A pointer left over Record doesn't expand the pill or press Stop
          │   └── Withdrawal before acceptance, replacement, or failure ends the pending view;
          │       recording failures keep the usual recovery. Manual and automatic starts
          │       without an offer don't show this transition.
         ├── Not now -> Close
         ├── … -> "<provider>" · "Change anytime in Settings" (capsule widens)
         │   │   No rule is saved and no recording starts. The choices stay
         │   │   open past the timeout, until answered or the offer is withdrawn.
         │   ├── Don't offer -> saved, close; the app's row shows
         │   │   in the Calls sheet at once
         │   ├── Always record -> saved, records
         │   │   this call too; the row shows in the Calls sheet at once
         │   │   └── not offered for a browser on an unknown page
         │   └── Cancel -> Back to Record / Not now; if the original timer
         │       already fired, the compact offer gets another 20 s
         └── 20 s timeout while compact -> Close       // never records on timeout
             └── unanswered -> the snooze ends the moment the call app leaves
                 the microphone, so a call joined after its pre-join screen is
                 offered again when it retakes it (#1267; check
                 `a_timed_out_offer_is_offered_again_when_the_call_retakes_the_microphone`;
                 not observed on a real Meet call)
  -> Same call is snoozed by key and app until off the microphone for 60 s,
     offered or recorded; a call still on the microphone after its recording
     was stopped (by hand, or on its own) is not started again
     └── Absence counts from the last time the call app was on the microphone,
         a gap included (sleep, Meetings off, a recording): an app that left
         the microphone during a recording is not snoozed for another minute
     ├── A call whose page names a meeting code (Google Meet's, from the
     │   address or a code-only tab title) is snoozed by that code: another
     │   code in the same browser is a new call and is offered or recorded;
     │   a `/meet/<code>` address (Arc opening a Calendar link) resolves to
     │   its code, and a page without a code still counts as the snoozed
     │   call (#1113)
     │   └── While that recording is an automatic one with Stop when the
     │       call ends on, the page is still read every 2 s: another code
     │       showing for 4 s ends the recording's call (see Record). The code
     │       the page named is remembered while the browser stays on the
     │       microphone: a read that still names the ended call, or none, is
     │       taken as the new call, so going back to the old call in that
     │       window is recorded under the new call's name. The new recording
     │       keeps the ended code, so its page naming it never ends it. The
     │       memory clears on a detection, a read naming another call, the
     │       call app leaving the microphone, Keep recording, the page
     │       returning to the recorded call during the 30 s grace (a hand
     │       stop keeps it), while Meetings is off, or two minutes after the
     │       page named the new call
     └── Stopped by hand, or on its own after its call ended -> the snooze
         ends once the call app has been off the microphone for 3 s (seen
         while transcribing too), so the next call in the same app is offered
         or recorded again; an app already gone that long when its recording
         stops ends the snooze at once, so retaking the microphone is a new
         call. A dismissed offer keeps the minute for a muted call dropping
         off mid-call. Checks:
         `a_different_meet_call_in_the_same_browser_is_not_snoozed_by_the_first`,
         `meet_prefixed_addresses_are_snoozed_by_their_own_codes`,
         `extracts_a_meet_code_from_a_meet_prefixed_address`,
         `a_stopped_call_s_app_is_snoozed_only_until_it_leaves_for_a_few_seconds`,
         `an_automatic_call_ended_stop_offers_the_call_again_when_it_returns`,
         `a_hand_stopped_call_still_on_the_microphone_stays_snoozed`
  -> "Left the call" prompt after the call app is off the microphone for 3 s
  -> Times are wall-clock runs: observations more than 10 s apart (sleep, a
     stalled loop) start a stability run again instead of counting the gap
     └── A call off the microphone for at most 2 s (a missed check) keeps
         its run; a longer release starts it over

Answers persist as `meetings.providers` (`key`, `label`, `policy`:
`ask` / `always_record` / `never_offer`, shown as Ask each time / Record
automatically / Don't offer) in `settings.json`; a call without one takes
`meetings.default_policy` (same values, `ask` by default, so a file from
before it keeps asking). The older `meetings.never_offer` list reads as
Don't offer entries and is rewritten as `providers` on the next load.

The seen list is `seen-calls.json` in the data folder: owner-only, at most
64 apps and websites (key, name, app ID, last seen), oldest dropped first,
written by the meeting watcher when it detects a call and read by the window
only while Meetings › Settings or the Calls sheet shows. It is not a setting:
not in `settings.json`, with no `hex settings` key. Check:
`src/meeting/seen_calls.rs` tests.
```

Call detection knows Brave, Chrome, Safari, Firefox, Edge, Arc
(`company.thebrowser.Browser`, foreground name `Arc`; its tab is read like
Brave's), Helium (`net.imput.helium`, helpers included; `helium` and
`helium-browser` on Linux, `helium.exe` on Windows), Ardia
(`com.ardia.browser`, its Chromium audio service reports
`com.ardia.browser.helper`), Zen (`app.zen-browser.zen`; Firefox-based, so its
helpers are `app.zen-browser.*` rather than `org.mozilla.*`, and on Linux the
microphone's `zen` or `zen-bin` binary maps to it), Vivaldi
(`com.vivaldi.Vivaldi`; `vivaldi-bin` and friends on Linux, `vivaldi.exe` on
Windows), and Aside (`at.studio.AsideBrowser`, whose Chromium audio service
reports `at.studio.AsideBrowser.helper`; tab titles end in ` - Aside`). Arc
was missing until #801, so its Meet calls were never detected; Vivaldi was
missing until #1105, so its calls
(Teams in a Vivaldi web app included) were never offered; Ardia and Zen were
missing until #1875, so their calls were never offered; Aside was missing
until #2525, so its Meet calls were never detected. Checks:
`a_google_meet_call_in_arc_records_after_about_two_seconds`,
`a_google_meet_call_in_aside_records_after_about_two_seconds`,
`vivaldi_on_the_microphone_is_a_browser_call`,
`ardia_on_the_microphone_is_a_named_browser_call`, and
`zen_on_the_microphone_is_a_named_browser_call`. Not observed on a real
Vivaldi, Ardia, Zen, or Aside call.

Teams pages (`teams.microsoft.com`, `teams.cloud.microsoft`, and
`teams.live.com`) are known call sites: a browser on one is a
Microsoft Teams call after 2 s. They use the Microsoft Teams app's
`com.microsoft.teams2` answer, so Always record set for the app covers its
website too; an answer saved earlier for a Teams page's own address still
applies to that host until the app's answer is set, which drops it. Check:
`teams_web_calls_are_the_teams_service`; not observed on a
real browser Teams call.

Detection also recognizes Signal, Telegram, WeChat, LINE, Webex, Element, and
the Phone app as call apps on every OS with Meetings (once Labs › More call
apps, now always on): the Electron
apps' helpers fold to their parents, and Windows and Linux executables
(`signal`, `signal-desktop`, `telegram`, `telegram-desktop`, `wechat`,
`weixin`, `line`, `webex`, `ciscocollabhost`, `element`, `element-desktop`)
map to the same keys in [microphone_activity.rs](../../src/microphone_activity.rs).
The Webex app is `com.webex.meetingmanager`, `com.cisco.webexmeetingsapp`, or
Cisco's current `Cisco-Systems.Spark` bundle, and `CiscoCollabHost.exe` is its
Windows host. Signal, Telegram, WeChat, LINE, Element, Messenger, and GroupMe
keep WhatsApp's about-20 s threshold because voice notes and clips hold the
microphone too; Webex, Kontur Talk, and Phone take the normal 2 s. On macOS, where Hex reads
the browser's page, pages on `voice.google.com` (Google Voice), `messenger.com`,
`facetime.apple.com` (FaceTime), and `web.groupme.com` are named, and any
`webex.com` subdomain is Webex, with one `webex.com` provider choice covering
them all. Kontur Talk (Толк) is the `kontur.talk` app with its
`kontur.talk.helper*` helpers, and any `*.ktalk.ru` page (each company has its
own subdomain) is Kontur Talk under one `ktalk.ru` provider choice; its
Windows and Linux executables are not mapped. The Calls sheet lists them once Hex has seen a call in them. A
FaceTime page gets its own `facetime.apple.com` answer, shown as
"FaceTime (web)", which does not follow the FaceTime app's. A Webex page's
`webex.com` answer covers every subdomain. Their answers work as the
existing services' do. The microphone app list in `hex meeting probe` and the
logs resolves and merges these apps' helpers under the parent app. Phone calls are not verified on a real
call: Continuity call audio may be held by `com.apple.avconferenced` instead
of `com.apple.mobilephone`.
Checks: `more_call_apps_are_named_with_their_websites`,
`a_telegram_voice_note_is_not_offered_but_a_sustained_call_is`, and
`a_messenger_voice_clip_is_not_offered_but_a_sustained_call_is` in
[meeting/detection.rs](../../src/meeting/detection.rs);
`more_call_app_bundle_variants_and_executables_canonicalize` in
[microphone_activity.rs](../../src/microphone_activity.rs). Not observed: any
of these apps or websites on a real call, the Phone app's Continuity audio in
particular.

Chromium and Electron apps (Brave, Chrome, Helium, Ardia, Edge, Arc, Slack,
Teams) capture microphone audio in sandboxed `audio.mojom.AudioService` utility
processes (`*.helper`) that do not register with `NSRunningApplication`; Zoom
uses `us.zoom.CptHost`, Firefox uses `org.mozilla.plugincontainer`, Zen uses
`app.zen-browser.plugincontainer`, Safari uses `com.apple.WebKit.GPU` (`Safari
Graphics and Media`), and FaceTime uses `com.apple.avconferenced`.
[microphone_activity.rs](../../src/microphone_activity.rs) attributes each input
process to its canonical host app via parent PID lineage, CoreAudio's
`kAudioProcessPropertyBundleID`, and `NSRunningApplication`. When Brave uses the
microphone and is not snoozed, `ContextSnapshot::capture_for_meeting` in
[dictation/context.rs](../../src/dictation/context.rs) reads the active tab of Brave's front window,
even if Brave is behind another window. When that AppleScript read fails or
answers nothing (Automation not allowed, a failing script; #827, Arc), the
page comes from the browser process's focused web area through Accessibility
(`AXURL`), still behind another window; the first failure per browser is
logged as `could not read the browser tab`. The script names the tab through
the front window for each property instead of keeping it in a variable,
which Arc failed to resolve on every read (#1113; not yet observed against a
live Arc). Arc (and other Chromium browsers)
behind another app often exposes no web area either, so without a page the
browser's own focused window title is used: a tab titled `Meet - …` /
`Meet – …` counts as a Google Meet call on `meet.google.com` (2 s, Always
record applies); the landing page ("Google Meet") does not. Before this, a
Meet call in a background Arc without Automation was an unnamed browser call
(#827). Check:
`a_google_meet_call_in_arc_without_its_address_is_known_by_its_title`; not yet
observed against a live background Arc. Background tabs are not searched: a
call open in one says nothing about which tab holds the microphone, and a
voice note elsewhere would otherwise get a known service's 2 s threshold or
trigger Always record. (A call in a background tab is therefore judged by the
active tab's page, which is the unknown-page 20 s for a new site.) That query is
an AppleScript round trip, so the watcher starts it on its own
thread (at most one at a time) and reads the newest answer,
at most 5 s after it finished; a slow or timed-out query (the existing 2 s
limit) never holds up the loop. A browser that just started holding the
microphone is queried once a second for 30 s, enough to name the call before
the 20 s unknown-page threshold; after that it is queried every 30 s, and the
page remembered from the last answer names the call in between. Answers and
the remembered page are dropped
while Hex records, Meetings is off, the browser is snoozed for a call without
a meeting code, or no browser holds
the microphone; a query in flight at that moment is not repeated beside itself,
and its answer is discarded. One recording is the exception: an automatic
browser call whose page named a code, with Stop when the call ends on,
keeps its browser's page being read every 2 s for as long as it records, so
the page naming another call can end it (see Record). That read is the newest
answer alone, never the remembered page, so one glimpse of another call cannot
be replayed. The call it names is kept when the recording stops: the browser
never left the microphone, so later reads that still name the ended call or
none cannot snooze it, and Hex starts the call the page named before the stop.
A read still naming the ended call is taken as that new call (going back to
the old call in that window is recorded under the new call's name), and the
new recording keeps the ended code, so its page naming it never ends it.
When a browser's page is found for a run already
under way (the first pass had no answer yet), the run keeps counting, now
toward the known service's 2 s. When no answer names a page, the last page a browser showed while
it held the microphone names the call for 60 s (`BrowserPageMemory`), so the
site survives a failed query, Hex being in front, or the 30 s between slow
queries. Safari, Chrome, Firefox and
Edge expose no URL, so their calls are unnamed unless the foreground context
says otherwise. Banshee has no recognised room path, so any `banshee.app` page
counts; it appears in the Calls sheet once Hex sees a call there. Not observed: the
new tab query against a live Brave with a Banshee call (the script compiles, and
the thread and memory are unit-tested with fake queries); the Banshee URL shape
was not available, so the host rule is a guess at "any page".

On Windows the page comes from the browser's own windows through UI Automation
([windows/context.rs](../../src/windows/context.rs)): every visible window of
the browser's executable, since the audio utility process that holds a
Chromium browser's microphone has none, at most six, one read in flight and 2 s
for the whole read. One automation instance and one COM initialization serve
the windows, and each window's search stops at its first Document, so a page's
own content is never searched (UI Automation searches in pre-order, so many
tabs or bookmarks do not defeat it). The titles are read first, so a hung
provider still answers with them; a whole-window title is reduced to the page's
(Edge's profile name, its count of the window's other tabs, and the zero-width
space in its own name removed) before detection reads it.
[meeting/detection.rs](../../src/meeting/detection.rs)'s `call_page` picks the
page from what was read, by the same rule macOS uses for its Accessibility
pages: a page address that names a call wins, and a call's tab title outranks
another window's address. A window titled `Meet - …` names a Meet call when no
address does; with neither, the call stays a plain "<browser> call detected". Not
observed on a real Windows Meet or Teams call.

On 2026-10-21 Brave opened the microphone for 3-6 s at a time on
problems.kitlangton.com (board voice notes) and each burst got a "Browser call
call detected" offer; that is what the 20 s browser threshold prevents.
A second Banshee call on 2026-10-26 got no offer in the 30 s before Kit started
recording by hand: the "about 20 s" threshold was 40 loop observations, and each
loop took about 0.9 s (500 ms sleep plus the browser inspection), so an unknown
browser page needed about 37 s. The thresholds are now clock time, and the
foreground context monitor no longer runs an AppleScript read every poll
(README's website-context section): it reads a scriptable browser's page when
the browser comes to the front and once a dictation capture is real (held past
its hold threshold, or at a finish that lands earlier, or at the control
command's start). The watcher's own queries (once a second for the first 30 s a
browser holds the microphone, then every 30 s) keep naming the call, so after
the first 30 s a tab change can take up to 30 s to be noticed.
Checks: `a_slow_loop_still_offers_an_unknown_browser_call_after_about_20_seconds`,
`a_slow_loop_still_ends_a_snooze_after_a_minute`,
`a_stalled_loop_does_not_count_the_gap_as_time_on_the_microphone`,
`banshee_is_offered_after_about_two_seconds`,
`the_site_is_resolved_while_hex_is_in_front`,
`a_page_seen_minutes_ago_no_longer_names_the_call`,
`a_remembered_page_belongs_to_its_browser_and_its_call`,
`finding_the_page_keeps_the_run_toward_the_known_threshold`,
`a_voice_note_on_another_site_is_not_a_banshee_call`,
`a_gap_with_the_app_absent_counts_as_absence`,
`a_recorded_call_that_left_the_microphone_is_not_snoozed_for_another_minute`,
`a_slow_tab_query_never_holds_up_the_loop`,
`a_reset_drops_the_answer_in_flight_without_starting_a_second_query`,
`an_answer_is_dated_by_when_its_query_finished`,
`tab_queries_back_off_after_the_first_thirty_seconds_and_reset`,
`a_watched_page_is_queried_every_two_seconds_instead_of_backing_off`,
`a_cold_tab_query_then_its_answer_leads_to_a_banshee_offer`,
`a_call_switch_fires_once_after_another_code_holds_for_a_few_seconds`,
`a_brief_glance_at_another_call_does_not_end_a_recording`,
`keeping_a_different_call_never_ends_the_recording_for_that_code`,
`a_call_switch_without_a_recorded_code_never_fires`,
`a_call_switched_to_while_the_browser_stays_on_the_microphone_is_not_snoozed`,
`a_call_switched_to_before_the_stop_is_detected_while_the_page_still_names_the_ended_one`,
`a_call_switched_to_before_the_stop_is_detected_from_a_page_that_names_no_call`,
`forgetting_a_switched_call_snoozes_the_ended_calls_page_again`,
`a_read_naming_a_third_call_clears_the_switched_call_and_offers_it`,
`the_snooze_ending_clears_the_switched_call`,
`a_switched_call_is_forgotten_after_two_minutes_without_a_detection`,
`a_recording_started_for_a_switched_call_keeps_the_ended_code`,
`the_page_returning_during_the_grace_forgets_the_switched_call`,
`a_hand_stop_keeps_the_switched_call`,
`only_an_automatic_browser_call_with_a_code_keeps_reading_its_page`,
`keep_recording_disarms_the_call_switch_stop_too`,
`keep_recording_keeps_the_code_that_was_counting`,
`the_page_naming_the_recorded_call_again_withdraws_a_pending_stop`,
`the_call_coming_back_withdraws_a_pending_absence_stop_once` and
`a_snoozed_or_non_browser_application_is_not_queried` (meeting/watcher.rs),
`the_meeting_tab_query_reads_only_the_active_tab` (dictation/context.rs),
`a_windows_chrome_on_a_meet_page_is_a_meet_call`,
`a_windows_edge_on_a_meet_title_without_its_address_is_a_meet_call`,
`windows_window_titles_lose_the_browser_profile_and_other_tabs`,
`a_call_s_address_is_chosen_before_another_window_s_page`,
`a_call_s_title_drops_another_window_s_address`,
`a_browser_with_no_call_page_keeps_its_first_page`,
`a_browser_voice_note_is_not_offered_but_a_sustained_browser_call_is`,
`offer_titles_name_the_service_site_or_browser_without_repeating_call`,
`choices_apply_to_the_site_when_known_and_the_app_otherwise`,
`always_record_starts_after_the_same_stability_time_as_an_offer`, and
`never_offer_and_snoozed_calls_never_start` in
[meeting/detection.rs](../../src/meeting/detection.rs);
`meeting_providers_ask_by_default_and_legacy_never_offer_entries_stay_never` in
[app_settings.rs](../../src/app_settings.rs); the capsule checks in
[meeting_capsules.rs](../../src/rune_ui/meeting_capsules.rs)
(`always_record_saves_the_choice_and_records_this_call`,
`never_offer_saves_the_choice_and_dismisses`,
`a_browser_on_an_unknown_page_cannot_be_set_to_always_record`,
`an_offer_names_the_call_without_asking_about_consent`,
`a_withdrawn_stop_brings_back_the_recording_capsule_and_closes_its_notice`,
`an_automatic_recording_says_so_at_first`); and
`meetings_settings_save_and_ask_for_system_audio` (Linux pane tests). The
controller loop that turns `Detection::Record` into a recording has no
automated test; it shares the manual Record path.

`the_offer_menu_stays_usable_past_the_unanswered_deadline` presses … on a
fixture Slack huddle, opens the rules on that same Rune surface and delivers the scheduled
20 s timeout. The choices remain clickable; no controller command or policy
write comes from opening them. `cancel_returns_to_a_timed_clickable_offer` and
`an_untouched_offer_times_out_without_a_choice` check the compact path.
The detector withdraws a held offer when its call's snooze ends, another
detection replaces it, Meetings turns off, or recording begins. The timeout
and the Record request refer to that offer, not just its app: a late one
cannot answer a later huddle. These checks exercise fixture input, timers and
requests, not a native overlay, a live Slack call or a recorder.

The compact offer and the rules fit their labels around 28 pt controls inside
a 44 pt surface. More and Cancel move the shell's free edge; its corner and
native window stay put. Reduce motion fades between resting widths instead.
`the_offer_keeps_its_corner_controls_and_clear_input_margin` checks both
motions, English and French, the rounded input region and the three 8 pt
clearances at the end action. `the_offer_has_no_default_key_and_names_each_focus_target`
checks the Rune actions (native panels do not take keyboard focus).
`HEX_DETECTED_OFFERS=<folder>` with the `detected_offer_sheet` test renders
the production view for each detected source on a GPU, using synthetic detector
inputs and the rendering computer's installed app icons. No network or call is needed.

`a_record_click_keeps_its_corner_until_the_worker_is_live` exercises Record
on the same surface at each corner, with an immediate or delayed start, a
second click and Reduce Motion.
Observed on macOS with synthetic events: the 500 ms open lost no frames of
the capsule (previously 30 at 60 fps). An AppKit probe addressed mouse events
to the real panel: one visible window and frame across 50 samples, never key,
one start command and no stop; the clear margin ignored the pointer. This
does not exercise the recorder, permission dialogs or native Linux/Windows input.

Sources: [meeting/detection.rs](../../src/meeting/detection.rs),
[microphone_activity.rs](../../src/microphone_activity.rs),
[dictation/context.rs](../../src/dictation/context.rs), the controller in
[meeting/watcher.rs](../../src/meeting/watcher.rs) (which logs `INFO` when an
offer is triggered), and the offer capsule in
[meeting_capsules.rs](../../src/rune_ui/meeting_capsules.rs).
Checks: `resolves_unregistered_chromium_and_electron_audio_helpers_to_their_host_apps`,
`resolves_helper_bundle_ids_when_parent_lookup_is_unavailable`,
`attributes_safari_webkit_gpu_and_facetime_avconferenced_only_when_active`,
`canonical_bundle_matching_covers_supported_apps_and_variants`,
`classifies_helper_and_host_microphone_applications`,
`cleans_google_meet_titles_and_ignores_raw_meet_codes`,
`switching_tabs_during_a_snoozed_browser_call_does_not_re_offer`,
`parses_brave_tab_url_and_title_output`,
`requires_stability_and_offers_once_per_session`,
`a_brief_microphone_release_does_not_re_offer_the_same_call`, and
`named_meetings_keep_their_title_and_app_calls_use_the_app`.
Observed (2026-10-19): live CoreAudio process inspection on Studio and a headless
Brave WebRTC `getUserMedia({audio: true})` reproduction on Pro confirmed
`com.brave.Browser.helper` and `com.tinyspeck.slackmacgap.helper` had
`NSRunningApplication == nil` before parent/bundle resolution and resolved to
`com.brave.Browser` and `com.tinyspeck.slackmacgap` afterward.

The capsules have no `--snap` scene. `HEX_CAPSULE_SNAPS=<folder> cargo test
--bin hex capsule_snapshots` renders the offer, its choices, the
calendar reminders, the automatic-recording states, the recording pill (at
rest, open, copied, silent, from a bottom corner) and the finished meeting
panel in light and dark on a Mac with a GPU.

### Calendar Reminders

```ts
Meetings > Settings > Calendar                       // meetings.calendar (macOS)
├── Connect calendar -> macOS full-access prompt, on this click only
│   ├── Granted -> meetings.calendar.connected = true; reminders on, 1 min lead
│   │   └── trusts the prompt's answer: macOS keeps reporting "not determined"
│   │       to the asking process until it relaunches
│   └── Denied / Restricted / write-only -> "Calendar access is off"
│       └── Open settings -> Privacy & Security › Calendars
└── Connected
    ├── Remind me before meetings -> on by default
    ├── Remind me -> At start / 1 / 2 / 5 min
    ├── Calendars -> All calendars, or "2 of 3 calendars"; each switched in the menu
    │   └── Labs › Select all calendars: a Select all / Deselect all button beside it (off by default)
    └── Next 3 meetings: title, "Today · 2:30 PM" ("Today · 14:30" outside
        English), provider icon when it has a call link

Meeting = not all-day, declined, free, or cancelled, AND has other attendees or a
          Zoom / Google Meet / Teams / Slack huddle / Webex link (URL, location, notes)

Lead time reached (or Mac wakes within 5 min of the start)   // meetings.reminder
  -> Reminder capsule, offer-capsule placement, focus-free
     ├── "Design sync" · "Starts in 1 min · Zoom"
     │   ├── Not now -> close; this call is not offered when detected
     │   ├── Join & record (only with a link) -> open the link, then record
     │   └── Record -> recording titled "Design sync" with its attendees
     └── Service set to Always record: "Starts in 1 min · Hex records automatically"
         ├── Don't record -> close; the detected call neither offers nor auto-records
         └── Join (only with a link) -> open the link; Always record starts on detection
  -> Closes 60 s after the start (at least 30 s after showing); withdrawn if the
     meeting is cancelled, moved, or reminders are turned off. One at a time: an
     overlapping meeting's reminder waits until this one is answered or closes.
     Waits while Hex records; a recording that starts closes it.
Detected or manual recording with no calendar event already attached
  -> the one matching active meeting names it: a link to the call's own
     service first, else the only meeting in progress, then the only one
     starting within 15 min. Overlapping meetings with nothing to tell them
     apart leave it unnamed; a title the user typed or a named call's own
     title stays. Works with reminders off while a calendar is connected.
Detected call during a calendar meeting on the same service
  -> recording takes the calendar title and attendees
```

Settings persist as `meetings.calendar` (`connected`, `excluded_calendars`,
`remind`, `lead_minutes`) in `settings.json`; missing means not connected, so
files from older builds stay off. Every calendar is included unless excluded.
Hex never asks for calendar access at launch: only Connect calendar calls
`requestFullAccessToEvents` (`NSCalendarsFullAccessUsageDescription`). With
Meetings off there is no Calendar card, no EventKit read, and no reminder.

Labs › Select all calendars (`calendar-select-all`, macOS, off by default) adds
one small secondary button beside the Calendars select. While any calendar is
left out it reads "Select all" and clears `excluded_calendars`, so every
calendar is included; while every calendar is included it reads "Deselect all"
and sets `excluded_calendars` to the IDs shown now. Because the setting stores
exclusions, a calendar added later is still included. The button hides while
there are no calendars, and each calendar's own switch in the menu stays as it
is. Off, the Calendars row is exactly as before.

The controller thread reads EventKit (one bounded query, 48 hours ahead, at most
200 events) when the store's change notification bumps its counter or once a
minute by the wall clock, so a wake rereads; each loop is then a cheap
scheduler pass. Reminders key each occurrence by event ID and start, so a moved
meeting reminds again and each occurrence reminds once. Settings reads its own
snapshot on a reader thread while the window shows, rereading when the
settings, access, or (once connected) the store change, and every 30 s; the
window's thread never calls EventKit. No network, never on the audio or UI
thread. Recording from a reminder (or dismissing it) snoozes detected calls
from the link's service until the meeting ends; without a link it covers only
the next detected call, and only until 5 min after the start (or the end, if
sooner). The manifest's `calendar` field and the
Markdown's Attendees line carry the calendar title and attendees, and the notes
prompt gets them as context. The same read titles and fills detected and
manual recordings whose start carries no calendar event yet, so a call
answers by name even when reminders are off; matching uses the meetings
already read for reminders, never a fresh EventKit query at the start.

Checks: `meetings_need_other_people_or_a_call_link`,
`all_day_declined_free_and_cancelled_events_are_skipped`,
`excluded_calendars_are_left_out_and_meetings_sort_by_start`,
`call_links_are_found_in_the_url_location_or_notes`,
`other_links_and_lookalikes_are_not_calls`,
`a_link_after_a_bare_http_in_the_same_word_is_found`,
`the_url_field_wins_over_the_notes`,
`an_overlapping_meeting_waits_for_the_showing_reminder`,
`a_late_reminder_stays_up_at_least_half_a_minute`,
`a_reminder_shows_once_at_the_lead_time`, `at_start_reminds_when_the_meeting_begins`,
`waking_shortly_after_the_start_still_reminds_but_not_much_later`,
`a_showing_reminder_closes_when_its_meeting_is_cancelled_or_long_started`,
`a_moved_meeting_is_reminded_at_its_new_time`, `back_to_back_meetings_each_remind`,
`reminded_occurrences_are_forgotten_after_they_end`,
`turning_reminders_off_withdraws_the_showing_one`,
`a_call_matches_the_one_meeting_its_link_names`,
`a_link_wins_even_when_another_meeting_is_already_under_way`,
`one_active_or_starting_meeting_matches_without_a_provider`,
`a_meeting_linked_to_another_service_never_matches`,
`a_linkless_meeting_matches_a_call_only_when_nothing_contradicts_it`,
`two_overlapping_meetings_leave_an_unlinked_call_unmatched`,
`a_meeting_in_progress_wins_over_one_starting_soon`, and
`excluded_calendars_never_match_a_call` in
[calendar.rs](../../src/calendar.rs);
`a_call_answered_from_its_calendar_reminder_is_not_offered_again` and
`a_reminder_without_a_call_link_covers_only_the_next_call` in
[meeting/detection.rs](../../src/meeting/detection.rs);
`no_reminder_shows_over_a_recording`,
`a_dismissed_reminder_without_a_link_snoozes_only_around_its_start`,
`a_manual_recording_takes_the_one_active_meetings_title_and_attendees`,
`a_detected_call_takes_the_title_of_the_meeting_its_service_names`,
`a_call_never_takes_a_meeting_linked_to_another_service`,
`two_overlapping_meetings_leave_a_recording_unnamed_by_the_calendar`,
`a_title_the_user_gave_is_kept_beside_the_calendar_context`,
`a_named_call_keeps_its_title_and_still_takes_the_attendees`, and
`a_connected_calendar_is_read_for_matching_with_reminders_off` in
[meeting/watcher.rs](../../src/meeting/watcher.rs);
`calendar_reminders_stay_off_until_connected_and_survive_older_files` in
[app_settings.rs](../../src/app_settings.rs);
`a_calendar_meeting_gives_its_title_and_attendees_as_context` and
`markdown_lists_the_calendar_attendees`; the reminder capsule checks in
[meeting_capsules.rs](../../src/rune_ui/meeting_capsules.rs)
(`a_reminder_with_a_link_joins_and_records_on_one_click`,
`a_reminder_without_a_link_only_records`,
`dismissing_a_reminder_tells_the_controller`,
`an_always_record_reminder_says_so_and_never_offers_record`,
`the_reminder_counts_down_to_the_start`); and the Linux pane tests
`the_calendar_asks_for_access_only_when_connect_is_pressed`,
`a_connected_calendar_saves_reminders_and_lists_meetings`,
`the_select_all_calendars_lab_saves_every_calendar_at_once`, and
`denied_calendar_access_links_to_privacy_settings`; the answer checks
`a_grant_is_full_access_even_while_the_status_is_stale` and
`a_refusal_is_a_denial_unless_the_request_failed` in
[calendar.rs](../../src/calendar.rs), and
`a_granted_calendar_is_saved_connected_and_stays_connected`,
`a_failed_save_shows_its_error`, `a_denied_calendar_is_not_saved_and_stays_blocked`,
and `a_failed_request_keeps_connect_and_shows_the_error` in
[macos_host.rs](../../src/rune_ui/macos_host.rs). Each step of Connect calendar
logs a `calendar:` line to `process.log`. Scenes:
`meetings-settings` (disconnected), `meetings-calendar`, and
`meetings-calendar-denied`.

Not yet observed: the EventKit bridge against a real calendar, the macOS
permission prompt, and a reminder on screen. The controller loop that turns a
reminder click into a recording has no automated test; it shares the manual
Record path. Sources: [calendar.rs](../../src/calendar.rs),
[calendar.swift](../../src/calendar.swift), `Reminders` in
[meeting/watcher.rs](../../src/meeting/watcher.rs), `CalendarFeed` in
[macos_host.rs](../../src/rune_ui/macos_host.rs), and
[platform_settings.rs](../../src/rune_ui/platform_settings.rs).

### Upcoming meetings in the menu bar

```ts
Labs › Upcoming meetings in menu bar          // labs.calendar_menu (macOS, off by default)
├── Prerequisites: Meetings on, a calendar connected with full access
├── The status menu starts with an Upcoming section
│   ├── "Upcoming" (disabled header)
│   ├── Up to 5 rows, soonest first: "10:30–11:00  Design sync",
│   │   "Now · " in progress, "Tomorrow " or the short weekday on a later day
│   │   ├── With a call link -> the menu's own join path:
│   │   │   opens it, records the occurrence so no reminder pops (closes a
│   │   │   showing one), records nothing
│   │   │   (an Always-record provider may still record once the call starts)
│   │   └── Without one -> informational, disabled
│   ├── "No upcoming meetings" (disabled) when none are left
│   └── separator
└── Off, Meetings off, or not connected -> no section; the menu is as before
```

The rows are the reminder poll's own filtered list — the same `is_meeting`
rule and excluded calendars, one bounded EventKit read each minute or on a
store change, on the controller thread. The controller publishes that list
(`calendar_menu::publish` in [calendar_menu.rs](../../src/calendar_menu.rs))
and the status item only formats it on the main thread
(`status_item::update_calendar_menu`), so EventKit is never read there. While
the lab is on, a connected calendar is also read with Reminders switched off,
since the section does not depend on them; that menu-only read never becomes
the controller's titling and reminder list, so a detected call is not named
from the calendar while reminders are off. Turning the lab on, or turning
reminders back on after a menu-only read, reads at once. With no calendar
connected nothing is read for the menu, and with the lab off the poll is
unchanged. Times are the computer's local wall-clock times, and a meeting that
has ended is left out on the next 500 ms refresh. The snapshot keeps at most
32 meetings and hides when it is more than 10 minutes old, when Meetings are
off, or when no calendar is connected; a failed read (no access) clears it,
and clearing an already empty snapshot takes no write lock.

Checks: `an_in_progress_meeting_reads_now`,
`meetings_on_later_days_read_tomorrow_or_their_weekday`,
`ended_meetings_are_left_out`, `at_most_five_meetings_show_soonest_first`,
`an_empty_section_has_no_rows`, `a_stale_snapshot_never_shows`,
`publishing_keeps_at_most_32_and_none_clears`,
`the_section_hides_until_visible_and_fresh`,
`the_menu_read_wants_a_connected_calendar`, and
`a_local_date_parses_the_iso_date_part` in
[calendar_menu.rs](../../src/calendar_menu.rs);
`joining_elsewhere_before_the_lead_time_never_reminds` and
`joining_elsewhere_while_showing_withdraws_it_for_good` in
[calendar.rs](../../src/calendar.rs);
`joining_from_the_menu_withdraws_its_reminder_and_starts_nothing`,
`the_menu_alone_never_keeps_the_titling_and_reminder_list`, and
`a_menu_only_read_and_a_new_lab_both_force_an_immediate_read` in
[meeting/watcher.rs](../../src/meeting/watcher.rs);
`calendar_menu_is_its_own_switch_and_macos_only` in
[labs.rs](../../src/labs.rs); and
`the_menu_reads_upcoming_then_meetings_then_actions_then_the_app` in
[macos_rune/status_item.rs](../../src/macos_rune/status_item.rs) (macOS only).
Not yet observed: the section in a real Mac's menu bar, a real EventKit read
reaching it, a click opening a real Zoom or Meet link, and the menu with
calendar access denied. The rows render only in macOS builds, so no golden
changes.

### Record

```ts
Record (offer, menu bar "Record Meeting", Meetings pane, or voice command)
  -> Title: named meeting OR "<App> call — 2:30 PM" OR "Meeting — 2:30 PM"
     (times are 12-hour in English and 24-hour, "14:30", elsewhere)
  -> system.wav + microphone.wav, owner-only, Application Support/meetings/<id>
  -> No idle sleep; no dictation mute or media pause // meetings.record
  -> Menu bar: record symbol + elapsed time
     ├── "Recording · <title> · 12:34" -> Meetings pane
     │   └── title follows the provisional title (see Titles And Summary)
     ├── Stop & Transcribe
     │   └── asked -> the tray, the menu bar, and `hex status` read
     │      "stopping" until capture ends and "transcribing" takes over
     │      (a stop asked while it is still starting reads so too);
     │      the tray's Record and the menu bar's Record Meeting stay
     │      disabled, and `hex meetings record` answers busy (exit 1), never
     │      "Already recording": the recorder finishes this meeting before
     │      it takes another (checks: meeting::runtime::tests,
     │      control::meetings::tests)
     └── Mute Microphone / Unmute Microphone (Labs › Mute the microphone
         while recording; see Mute Microphone (Labs))
     (Idle menu bar: "Record Meeting"; "Copy Last Meeting Transcript" sits
      under Paste Last Dictation; there is no Meetings… item, Settings… opens
      the same window)
  -> Floating recording indicator (when Show recording indicator is on) // meetings.indicator
     ├── Rune interactive overlay: a non-activating panel that never becomes key
     ├── Left out of screen shares and screen recordings, like the panel
     │   capsules: both capsule windows set OverlayOptions::exclude_from_capture,
     │   since they show the call's words (the open pill's transcript lines,
     │   the finished meeting's summary). Rune applies it while a capsule
     │   shows; it is the OS's best effort, not a security boundary (not
     │   observed in a real screen share)
     ├── Only the drawn pill takes the pointer (OverlayInput::Regions, the
     │   pill `.hit()`); the window is as wide as the open pill, and clicks
     │   in its transparent rest reach the app beneath (#1305; not observed
     │   on a real Mac)
     ├── Windows: each capsule's window is only as large as what it draws,
     │   so the area around it stays clickable. The drawn pill opens the
     │   recording and grows its window to the open panel; the whole window
     │   then keeps it open while the panel springs out and shrinking it
     │   waits for the closing surface to land, back to the pill. A pointer
     │   that outran the opening pill used to collapse it and pull the
     │   window out from under itself, and a window that shrank first cut
     │   the closing panel. Entering the window where a closed panel was
     │   opens nothing; only the pill does
     │   // checks: the WindowFit tests in meeting_capsules/panel.rs; NOT
     │   // verified on a real Windows machine
     ├── Windows: Rune waits for a swap-chain slot before each frame (Rune
     │   #985), so the pill's and panel's frames in flight stay bounded
     │   through a long recording (#1833; not measured on Windows)
     ├── In the saved recording_indicator_corner, on the primary display, or
     │   on the display it was dragged to with Labs › Indicator on any
     │   display (macOS and Windows; `screen::target` pins the window there)
     ├── Ranks first in the overlay dock: it never moves for another surface,
     │   and Annotate's capsule and the dictation HUD sitting on its edge of
     │   its display move past what it draws (the pill, the open panel, the
     │   finished panel, an offer), 8 pt clear (capture.md#overlay-dock;
     │   meeting_capsules/dock.rs)
     ├── Follows the setting mid-recording: turning it off hides the pill and
     │   on shows it, keeping the recording's start time, within a second
     │   (the_recording_capsule_follows_the_indicator_setting_mid_recording;
     │   not observed on a real Mac)
     ├── Always dark in either host appearance, including the open Stop and copy rows
     ├── At rest: Dot scope and elapsed time, with no separate recording dot;
     │   the accessible status names the recording and its title
     │   ├── The dictation HUD's listening field follows the louder fresh RMS
     │   │   from microphone or system audio (not individual speakers). Missing
     │   │   buffers and those over 300 ms old read as zero. When speech pauses
     │   │   the beam narrows and dims into a still dotted line; a returning
     │   │   voice opens it from its current height. The timer keeps ticking.
     │   │   Reduce Motion holds the braid still
     │   │   and fades its light without squeezing the rows. Checks:
     │   │   `a_pause_gathers_the_light_before_extinguishing_it`,
     │   │   `either_track_can_interrupt_the_release_in_place` (synthetic levels)
     │   ├── Its corners are the capsules' 14 pt at rest and open, so opening
     │   │   changes its size and never its silhouette
     │   ├── The pill is 150 × 36 pt: its field 78 pt wide (31 columns) and
     │   │   the time, with the rows' inset on both sides and no recording dot
     │   │   (`the_header_keeps_the_rows_inset_at_rest_open_and_finished`)
     │   └── "Microphone is silent" (warning), "Microphone muted" (Labs ›
     │       Mute the microphone while recording, in its place), or, for its
     │       first 10 s, "Started automatically" shows beside the meter
     ├── Hover -> the pill reveals three full-width actions beside the header:
     │   Stop nearest the meter, Copy agent prompt, Copy transcript; pointer
     │   leaving -> eases back to rest (a held press keeps it open). A bottom
     │   corner opens upward, its header nearest the screen edge. No row is
     │   filled at rest; each fills under the pointer
     │   ├── A foot link under the copies, on the panel's free edge -> opens
     │   │   this recording in Meetings (the live transcript there). Until the
     │   │   call has words it reads "Open in Hex ↗" (36 pt); then it shows
     │   │   the transcript's last 3 lines, anchored to the newest with the
     │   │   oldest fading out, and the panel grows 28 pt for them
     │   │   (panel/peek.rs; `the_open_recordings_foot_opens_the_live_meeting`;
     │   │   not observed on a real call)
     │   ├── No bare ✕ sits in the open header: Discard waits behind Stop's
     │   │   confirmation -> "Discard recording?" / "Deletes its audio and
     │   │   transcript" over Keep and Discard (Danger), equal width; the panel
     │   │   hugs it (126 pt) and takes no other input while asked. Discard
     │   │   stops capture, skips the final pass, and moves the recording
     │   │   folder to the Trash; no finished panel. Leaving the pill answers
     │   │   Keep
     │   │   (`a_discarded_recording_dismisses_the_pill_and_shows_no_finished_panel`)
     │   ├── The field widens with the wall, from its resting 12 pt tuck to the
     │   │   time: 180 pt, 70 columns at the same 2.6 pt pitch, 8 pt fewer for
     │   │   each further digit on the time. It is one field: its free end
     │   │   is the wall's motion every frame, in whole columns counted from
     │   │   the held end, no dot is drawn outside its place, the dots that
     │   │   stay keep their light, and a column that arrives is lit from the
     │   │   voice's history. In a right corner it is held beside the time,
     │   │   which stays put; in a left corner it is held at the wall and the
     │   │   time rides the moving wall inside it. A
     │   │   notice in the header keeps its place and its cut while the
     │   │   field's end, or on the left the time, wipes over it, and has gone
     │   │   by the time the field is halfway.
     │   │   Checks: `the_field_widens_with_the_wall_one_whole_column_at_a_time`,
     │   │   `a_left_corners_field_fills_the_header_and_the_time_rides_the_wall`,
     │   │   `the_field_keeps_its_light_through_the_opening`,
     │   │   `the_field_wipes_the_headers_notice_and_never_draws_over_it`
     │   │   (offscreen Rune; the dots themselves only in
     │   │   `hud_replay_frames` renders, not on a real Mac)
     │   ├── Stop and the copies are 2 pt apart, as the raised copy is from
     │   │   the next, so no two hover fills touch
     │   │   (`rows_that_can_both_be_filled_are_one_gap_apart`)
     │   ├── The width leads the height; the actions follow in order, each
     │   │   only as far as the outline has uncovered it, and leave together.
     │   │   A pointer that comes and goes mid-way turns the surface round
     │   │   from where it is: its speed bends over a few frames, never
     │   │   dropping in one. Stop takes a press only once at least half of
     │   │   it shows
     │   └── Checks: stage.rs unit tests; the replays in replay_fixture.rs
     │       (`the_panel_opens_width_first_and_its_rows_follow_in_order`,
     │       `an_interrupted_panel_turns_round_without_a_stop_or_a_jump`,
     │       `reduced_motion_lands_the_surface_and_only_fades`). Offscreen
     │       Rune with a synthetic pointer; not seen in a native window
     ├── Stop -> the icon, label and whitespace use the same 240 × 32 pt row
     │   and hover/focus bounds as the copies. An enabled row shows the
     │   pointer, a row with nothing to do keeps the arrow, and the meter
     │   band shows the grab hand. Dragging the band repositions the
     │   capsule, dragging a row does not
     │   (`the_meter_band_grabs_and_a_row_with_nothing_to_do_keeps_the_arrow`;
     │   the offer's and reminder's buttons and body,
     │   `the_offers_buttons_take_the_pointer_while_its_body_grabs` and
     │   `a_reminders_buttons_take_the_pointer_while_its_body_grabs`).
     │   A click queues one stop immediately. The pill stays open and the
     │   same row says “Stopping…” in place, its icon and first letters
     │   unmoved, with the waveform and elapsed time until capture ends.
     │   The worker closing its sources, not the click, replaces that row
     │   with “Transcribing…” and lets the waveform release and fade. That
     │   title sits on the rows' icon line, 24 pt left of “Stopping…” on one
     │   baseline, so it waits until Stop's row has all but gone: neither
     │   moves and the two are never read together
     │   (`stops_row_has_gone_before_the_heading_arrives_and_neither_moves`).
     │   Publication brings back the copies and Close on the
     │   same surface; it does not wait for notes or a minimum animation time.
     │   Short titles keep the open recording header's height. Longer ones
     │   wrap at their final width (up to three lines). The timer keeps its
     │   baseline. Notes grow from the outer edge, past the copy rows, without
     │   moving a copy button away from the pointer.
     │   A recorder failure yields to the Meetings error instead of showing a
     │   finished transcript. Checks: `stop_says_stopping_in_place_and_the_field_cools` and
     │   `HEX_HUD_REPLAY=<dir> cargo test --bin hex hud_replay_frames` for
     │   every frame of the whole path (offscreen Rune).
     │   ├── A title or summary whose words change lets the old words fade
     │   │   out before the new ones fade in, in the same line. Titles that
     │   │   arrive while the old words are still going are skipped: only
     │   │   the last is drawn, never two at once. Check:
     │   │   `several_titles_in_quick_succession_show_one_at_a_time`
     │   ├── Once capture has ended the time holds and the field only cools,
     │   │   whatever the meters read. Check:
     │   │   `after_capture_ends_the_time_holds_and_the_field_only_cools`
     │   └── Not done: the length can change by a second, in one frame, when
     │       the finished meeting's own length replaces the recording's. The
     │       notes' summary is not drawn, so their arrival moves nothing.
     ├── Closing any capsule (✕, Not now, the offer's timeout, a refused
     │   start, a withdrawn reminder or call-ended notice, the indicator
     │   turned off) -> it is closed at once: nothing in it takes input and
     │   no command can come from it. What it showed fades, softens and
     │   shrinks 4% toward its saved corner over about a quarter of a second,
     │   and its window hides only then. A surface refused mid-contraction
     │   carries on contracting as it goes and never says “Starting…” on
     │   the way out. A capsule shown from hidden arrives the same way in
     │   reverse; one shown while the last is still leaving carries on from
     │   the strength the surface has, with the new contents (it is not a
     │   crossfade of two surfaces). Notes that arrive for a closed meeting
     │   change nothing. Reduce Motion fades without shrinking or softening.
     │   Checks: exits_tests.rs
     │   (`not_now_and_a_timeout_let_the_offer_go_over_several_frames`,
     │   `a_refused_start_goes_where_it_is_without_saying_starting`,
     │   `closing_before_the_notes_arrive_keeps_what_it_showed_until_it_has_gone`,
     │   `an_exit_interrupted_by_another_offer_turns_round_and_stays_shown`,
     │   `what_is_leaving_takes_no_input`,
     │   `the_other_capsules_arrive_and_leave_the_same_way` for the
     │   reminder, the call-ended notice and the automatic-start notice,
     │   `a_capsule_leaves_toward_whichever_corner_it_is_saved_in` at all
     │   four corners). Offscreen Rune; the deferred
     │   window hide, and click-through while a capsule leaves, are not
     │   verified in a native window. On Windows the window keeps the size
     │   it had while the capsule leaves.
     ├── Drag -> follows the pointer; release -> snaps to the corner nearest
     │   its centre and saves recording_indicator_corner (window settings too;
     │   macOS, Windows, Linux X11, and XWayland when GNOME floats it there,
     │   though Windows and X11 have not been tried on a real machine; only a
     │   native Wayland capsule returns to the corner it started in)
     ├── Labs › Indicator on any display (off by default; macOS and Windows;
     │   labs.meeting_indicator_display) -> a release lands in the nearest
     │   corner of the display under the pointer, measured by that display's
     │   own size, and saves that display with the corner
     │   (meetings.recording_indicator_display): a capsule dragged onto a
     │   second display jumps there instead of gliding, and every capsule
     │   shows on the saved display from then on. A display that is no longer
     │   connected places the capsule on the primary display and keeps the
     │   saved name, and a pointer on no display at all keeps the one it was
     │   dragged on. Off, every show is put back on the primary display
     │   explicitly (a pinned capsule returns when the lab goes off), and the
     │   saved display has no effect
     │   // checks: the tests in meeting_capsules/screen.rs (a release on its
     │   // own display, a throw onto another, a pointer on no display, a saved
     │   // display that is gone, which display holds a pointer, a saved id's
     │   // target, and the lab off putting a capsule back on the primary);
     │   // the_display_lab_lands_a_release_on_the_pointer_s_display and
     │   // without_the_display_lab_a_release_keeps_the_primary_display
     │   // (meeting_capsules.rs); NOT verified on real multi-monitor hardware
     │   // on either OS (see Labs)
     ├── Copy agent prompt (first, in the lead action's ink) -> a prompt telling a coding agent
     │   to read this meeting with `hex meetings show <id> --md`, catch up with
     │   `--from <mm:ss>` from the last turn copied into it, and search with
     │   `hex meetings search --meeting <id>` (agent_prompt; the hex path is this executable)
     ├── Copy transcript -> the in-call transcript so far as speaker-turn Markdown;
     │   disabled until there is text
     │   └── It reads the Parakeet in-call transcript (TranscriptReader) once a
     │       second on the ticker thread, never on the main thread
     ├── Either copy shows "✓ Copied" for 1.5 s
     └── Stop -> Stop & Transcribe
  -> Settings window may stay closed

Detected app leaves the microphone for about 3 s     // meetings.call-ended
  -> "Zoom call ended" capsule (rune_ui/meeting_capsules/call_ended.rs):
     the call app's icon (or rounded-rect provider tile), "Hex is still
     recording.", Keep recording / Stop & transcribe
     ├── It stands in for the recording pill while it shows
     └── Keep recording (or another capsule replacing it) -> the recording
         pill returns with its start time and title
         (keep_recording_brings_back_the_recording_capsule_as_it_was; not
         observed on a real Mac)
  -> No timeout without an automatic stop; nothing stops automatically

Panel capsules move like the recording capsule (#1093, graduated from Labs; only a native Wayland capsule still returns to its corner) // meetings.panel-drag
  The panel capsules: offer, reminder, left the call, the finished meeting,
  Recording automatically
  -> Each opens in the saved recording_indicator_corner (read as it shows),
     on the saved display with Labs › Indicator on any display (or the
     primary display when that display is gone)
     ├── Drag its body (or the recording pill) -> follows the pointer one to one
     ├── Release -> the corner nearest where the throw would coast to rest
     │   (release velocity over the last 80 ms, capped at 6000 pt/s, coasting
     │   with UIScrollView's 0.998 deceleration); the window glides from
     │   where it was let go into that corner on the GLIDE spring (0.32 s, no
     │   bounce), carrying the throw's speed, and the corner is saved, so the
     │   recording capsule moves there too. A press mid-glide catches it
     │   where it is. Reduce Motion -> it jumps into the new corner; with no
     │   screen to measure (a native Wayland capsule) -> it returns to the
     │   corner it started in. Labs › Indicator on any display: the corner is
     │   measured on the display under the pointer, and a release over
     │   another display jumps there, saving that display for the corner
     ├── Press on a button -> the button, as before
     └── Escape mid-drag -> back where it was, nothing saved
  -> The finished meeting opens in the corner its recording ended in
  Checks: a_released_panel_snaps_by_its_own_size,
  each_corner_places_the_panel_at_its_edges,
  a_panel_drags_like_the_recording_capsule (rune_ui/meeting_capsules.rs);
  the throw tests in rune_ui/meeting_capsules/throw.rs (velocity, corner,
  landing offset, glide, catch); not observed on a real Mac. Every panel
  capsule takes the pointer only on its body, never the window's margin
  around it (#1305); a click on the body outside its buttons still stops
  there

Meetings › Settings › Calls › Stop when the call ends (off by default; #835;
meetings.stop_when_call_ends) // meetings.auto-stop
  Only a recording Hex started on its own (Always record); manual, offered,
  and calendar recordings are never stopped by this switch. Labs › Stop every
  call recording when the call ends (labs.stop_any_call_recording, off by
  default) is what stops those, with the same 3 s absence, 30 s grace, Keep
  recording, and call-comes-back logic below, once it has seen the call app
  on the microphone at least once; the two switches are separate, and Always
  record keeps answering to its own
  ([Stop Other Call Recordings](#stop-other-call-recordings-labs))
  -> The call app counts as present while it holds the microphone OR any of
     its processes plays output (WhatsApp keeps the microphone while muted;
     its output stays open until hang-up): Core Audio's running-output
     processes on macOS, an active render session on any output in
     IAudioSessionManager2 on Windows, and a running Stream/Output/Audio
     node in PipeWire's graph on Linux
     ├── A browser seems to keep its output open after its call while the
     │   Mac is locked (#2685), so only a browser's playback stops counting
     │   then: it counts for nothing while the session is locked or the Mac
     │   is asleep (audio/system_idle.rs), never for a dimmed display, while
     │   the microphone still counts. A native call app keeps its playback
     │   (#835), and a muted browser call that drops the microphone while
     │   locked ends after the 3 s absence and grace like any other call.
     │   Each locked browser recording logs "the Mac is locked; the
     │   browser's playback no longer keeps its call present" once. Check:
     │   `a_locked_mac_stops_only_a_browser_s_playback_counting`
     └── A failed read counts as playing, so it never stops a recording.
         Windows and macOS skip an individual output, session, or process
         that can't be read. On Linux the graph is briefly empty right after
         its monitor (re)starts, which reads as not playing, harmless because
         the microphone read is empty too and an absence only counts after 3 s
  -> Both off for about 3 s -> "<App> call ended" capsule counts down
     "Recording stops in 30 s", with a concentric rounded-rect ring around
     the app icon that drains smoothly on the frame clock and fades over its
     last 0.18 s (under Reduce Motion it steps once a second with no head;
     ControllerEvent::CallEnded carries the stop's Instant)
     ├── CallPresence (meeting/detection.rs) counts the absence from the
     │   first pass that saw it: a gap between passes (a stalled loop or
     │   sleep) never restarts its 3 s. Check:
     │   `a_gap_between_observations_never_restarts_a_call_ended_absence`
     ├── App back on the microphone or output within 30 s -> its stop is
     │   dropped; once no other automatic stop counts the notice is withdrawn
     │   and the recording capsule returns (CallEndedWithdrawn)
     ├── Keep recording -> nothing stops for this absence; leaving again re-arms
     ├── Stop now -> Stop & Transcribe now
     └── 30 s pass -> Stop & Transcribe, as the menu bar's; logged
         "meeting recording stopped automatically after its call ended";
         its call's snooze ends as after a hand stop, so the app retaking the
         microphone (a mute or an audio restart that outlasted the grace) is
         a new call Always record records again rather than the call staying
         snoozed for the rest of it. Check:
         `an_automatic_call_ended_stop_offers_the_call_again_when_it_returns`
  -> A browser that never releases the microphone between calls (Arc, #1775):
     the microphone and output stay open after leaving one call and joining
     the next, so the absence above never comes
     ├── A call whose page named its code (Google Meet today) keeps that
     │   browser's page being read about every 2 s for the recording; a page
     │   that names no call (mail, another site) never ends it
     ├── The page naming a different code for 4 s (CALL_CHANGED_AFTER,
     │   CallSwitch in meeting/detection.rs) is a different call: the same
     │   "left the call" capsule, with the 30 s grace, then Stop & Transcribe;
     │   logged "the page named a different call; the recording stops after
     │   its grace unless kept" and "meeting recording stopped automatically
     │   after its page named another call"
     ├── That page naming the recorded code again within the 30 s drops this
     │   stop; with no other automatic stop counting the notice is withdrawn,
     │   once, and the recording capsule returns (CallEndedWithdrawn)
     ├── That grace puts roughly the next call's first half-minute in the
     │   previous recording; the next one starts once this one finishes
     │   transcribing
     ├── Keep recording -> nothing stops for that code, however long it shows;
     │   a third code still ends the recording
     ├── The next call is detected normally once the recording finishes: the
     │   new code is not snoozed by the old one (#1113)
     ├── The call the page named is remembered when the stop comes: the
     │   browser never left the microphone, so a read that still names the
     │   ended call, or none, is taken as that new call, and it starts once
     │   the recording finishes. Going back to the old call in that window is
     │   recorded under the new call's name
     ├── The new recording keeps the ended code: its page naming it never
     │   ends it; a third code still does
     ├── The memory clears on a detection, a read naming another call, the
     │   call app leaving the microphone, Keep recording, the page returning
     │   to the recorded call during the grace (a hand stop keeps it), while
     │   Meetings is off, and two minutes after the page named the new call
     └── Only calls whose page names a code (Google Meet today): a browser
         Hex can't read (no Automation, no web area) names one only from a
         code-only tab title, and a named title names none, so it keeps the
         absence rule
  -> Off -> exactly as above: microphone only, nothing stops

### Stop Other Call Recordings (Labs)

```ts
Labs › Stop every call recording when the call ends (off by default; every OS)
labs.stop_any_call_recording // meetings.auto-stop-any
  Off -> exactly as above: this switch is the only one that stops a
     recording Hex did not start, and Always record keeps its own
  On -> an offered recording (Ask each time -> Record), a calendar reminder's
     recording (macOS; Zoom, Teams, or Slack links only), and a by-hand
     recording that found a call app stop on their own exactly as Always record's
     does: the app absent for 3 s, then 30 s of grace under the "Hex stops
     recording in 30 s unless you keep recording" capsule, with Keep
     recording and the call coming back dropping the stop
  ├── Needs nothing else: Stop when the call ends may be off, and Always
  │   record still answers to that switch alone (each switch covers its own
  │   recordings; neither stands in for the other)
  ├── A by-hand recording (Meetings' Start recording, the menu bar, hex
  │   meetings record) takes its call app from the microphone when it starts:
  │   the one native call app holding it then (Zoom, Slack, Teams, ... by the
  │   same canonical bundle detection uses, helpers folded; Windows and Linux
  │   map the executable name, such as ms-teams.exe, teams-for-linux, or
  │   zoom), browsers left out so no page is read; none or several leaves the
  │   recording unwatched, exactly as before
  │   -> its title, app, and capture stay the recording's own: only the stop
  │      is associated
  ├── A calendar reminder's recording watches the app its link names: Zoom,
  │   Teams, or Slack (CallProvider::application, calendar.rs). A Google Meet
  │   or Webex link, or a meeting with no call link, has nothing to watch
  ├── A recording Hex started on request counts an absence only after a
  │   successful microphone read has found its app on the input at least once
  │   (CallWatch in meeting/watcher/call_end.rs): playback, such as a
  │   notification sound or a call window still joining, and a read that
  │   failed never count as seen, so a calendar recording started before the
  │   call is answered, or while a waiting room or a slow launch holds, never
  │   arms a stop for an absence it never sat through. Always record counts
  │   from its first pass, and with the lab off the "left the call" notice
  │   shows exactly as before
  ├── The absence rule only: a browser that never releases the microphone
  │   between calls (Arc, #1775) is still ended only for a recording Hex
  │   started itself (the page-switch rule above), so an offered or by-hand
  │   recording of one keeps running until Stop
  ├── Turning the lab off while a stop counts drops it, once
  │   (CallEndedWithdrawn)
  └── Checks: `the_lab_stops_on_request_recordings_and_the_setting_keeps_always_record`,
      `a_calendar_recording_counts_no_absence_until_its_app_joins`,
      `a_recording_kind_knows_whether_it_watches_a_call_app`,
      `one_native_call_app_is_watched_and_a_browser_or_two_are_not`,
      `windows_and_linux_executables_link_to_their_canonical_call_app`
      (meeting/watcher/call_end.rs);
      `only_an_automatic_browser_call_with_a_code_keeps_reading_its_page`
      (meeting/watcher.rs); not observed on a real Mac, Windows, or Linux
      call, or a real Slack huddle
```

### Mute Microphone (Labs)

```ts
Mute microphone (macOS; Labs › Mute the microphone while recording, off by default)
├── Shown only while a meeting records with the lab on
│   ├── Meetings pane: a Secondary button beside Stop & transcribe
│   ├── Menu bar: a row under Stop & Transcribe; the status line adds
│   │   "Microphone muted" while it is on
│   └── Recording capsule: "Microphone muted" beside the meter, in place
│       of the silence warning and the automatic-recording notice
├── Choosing it sends MeetingRequest::SetMicrophoneMuted to the controller
│   ├── It acts only while a recording runs and the lab is on; anything
│   │   else is ignored
│   └── The switch is cleared when a recording starts, when the finished
│       worker's recording is taken, and on the controller's next pass
│       after the lab goes off, so every recording begins with the
│       microphone in and a lab turned back on does not re-mute
├── On: the microphone's packets carry exact zeros at the length they
│   arrived at (PacketSink::send_samples), so microphone.wav keeps the
│   timeline it shares with system.wav and every position stays put
│   ├── The microphone source still sees what the device carries, so its
│   │   digital-silence watch neither warns nor reopens for the mute
│   └── No "You" line is produced while it is on; the call's audio keeps
│       recording, transcribing, and timing out as it always does
├── Unmute microphone puts the microphone back in the same recording
├── Turning the lab off mid-recording restores audio at once: the sink
│   reads the lab with each packet, and the controller clears its switch on
│   its next pass so turning the lab back on does not re-mute. The pane,
│   menu bar, and capsule read the same gate, so their controls go with it
└── Checks: `a_muted_microphone_goes_silent_in_place_and_the_call_does_not`,
    `a_microphone_mute_needs_a_recording_and_its_lab`, and
    `a_lab_turned_off_clears_the_microphone_mute` (meeting/capture.rs, a
    synthetic mute; the lab is macOS-only); no Mac call ran with the switch,
    and the menu-bar, capsule, and pane controls are macOS-only code this
    Linux build never compiled
```

### Import Audio (Labs)

```ts
Meetings > Import audio… (macOS; Labs › Import audio, off by default) // meetings.import
├── Only while the lab is on and no recording runs
│   ├── While an import runs the button stays visible; another choice is
│   │   refused (Audio could not be imported) until it finishes
│   └── Labs off -> the button hides; the watcher also refuses an import
│       before spawning a worker
├── Pick a WAV, M4A, MP3, AIFF, AIF, or CAF file
├── AVFoundation downmixes and streams it to 16 kHz mono 32-bit float WAV in
│   bounded blocks (src/meeting_import.swift; no whole file in memory)
├── New owner-only Application Support/meetings/<created_ms>-<pid> folder,
│   active.lock held
│   ├── import.pending written under the lock before decode; removed only
│   │   once final.pending is on disk
│   ├── system.wav = the decoded audio; microphone.wav = an empty 16 kHz track
│   ├── manifest: Transcribing, title = file name, samples/sample_rate/
│   │   duration/created_at/ended_at, retention_applies, imported: true
│   └── final.pending, then the same final pass a recording uses:
│       transcript.ndjson + transcript.md, the user Markdown export, the
│       finished event, and Complete
├── Turns say "Speaker" in the pane and the user Markdown export, never You/Them
│   └── CLI/MCP query output, chapter prompts, notes input, the internal
│       transcript.md, and Copy Last Transcript still say You/Them
├── Notes/summary follow exactly as after a recording (the meetings Summaries
│   setting; Apple Intelligence or OpenCode)
├── No speech at all -> the import is moved to the Trash with its Markdown,
│   no notes run, no finished event is sent, and Meetings says
│   "No speech was found in <file name>."
│   (check: an_empty_finished_meeting_is_moved_to_the_trash)
├── A request while recording or importing is refused; the failure shows in
│   Meetings as Audio could not be imported
└── Quitting mid-import
    ├── Before final.pending -> a normal quit cancels decode and removes the
    │   folder; a crash or a quit past the 5 s drain leaves import.pending and
    │   no manifest, and the next launch's sweep removes that folder once its
    │   lock is free
    ├── After final.pending -> next launch finishes it (the pending-finals
    │   thread), exactly like a recording Hex quit during
    └── During the final pass -> Interrupted with final.pending kept, so the
        next launch finishes it
```

Proof limits: the decoder now has macOS-only unit tests through
`hex_meeting_import_decode` (stereo 44.1 kHz float and 16-bit PCM in, mono
16 kHz float out), but no automated end-to-end run on a real Mac: the native
picker is not exercised headlessly, and quitting at each mid-import moment is
reasoned from the shared cleanup scope and `final.pending` rather than observed.

### Delete Transcript Lines (Labs)

```ts
Meetings > a finished meeting > Select lines (Labs › Delete transcript lines, off by default) // labs.transcript_edits
├── The pane shows Select lines only for a Complete meeting with turns and no notes running
│   └── Labs off -> no Select lines, checkboxes, bar, or request; the controller refuses too;
│       the selection is dropped when the meeting changes, the lab goes off, the meeting leaves
│       Complete, or its notes start
├── Selecting a turn selects every published line under it (a coalesced turn can cover several);
│   the request carries each line's (source, start_ms, end_ms), never its text. Counts are turns
│   (what was clicked), with singular strings for one
├── Delete lines… arms; Delete {n} lines is the one confirmation (Return), Escape cancels
│   └── The bar says its summary and chapters will be removed only when it has either
├── Controller (meeting::edit::delete_entries) / one path on every OS:
│   ├── Meetings off, or the lab off -> refused before touching the folder
│   ├── Recording, Transcribing, final.pending, not Complete, or no final transcript -> refused
│   │   (src/meeting/delete.rs's refusal codes, plus NotFinished)
│   ├── Takes the notes claim (notes::InProgress) before reading the manifest, so a summary that
│   │   finished meanwhile is not overwritten by the cleared one; Notes while one runs, and Trash
│   │   sees the same claim
│   ├── Reads transcript.ndjson and drops exactly the requested lines
│   ├── Writes the cleared manifest first, so a crash before the transcript rewrite leaves notes
│   │   that mention nothing the transcript no longer has
│   ├── Replaces transcript.ndjson and transcript.md atomically through the same
│   │   meeting::publish_transcript_files that final publication uses (tmp + fsync + rename,
│   │   owner-only)
│   ├── Drops transcript.rolling.ndjson entries whose key matches a deleted line, keeping its
│   │   coverage line; the draft chunks the audio differently, so words inside an entry it kept can
│   │   remain, and no reader shows the draft while the final transcript exists
│   ├── Clears notes, notes_error, provisional_title, chapters, and chapters_refined: their stored
│   │   text came from the edited lines and would otherwise reach the shown title, chapters, search,
│   │   MCP, and the Markdown copy. Regenerate summary reads the edited transcript through
│   │   notes::summary_entries only
│   ├── Rewrites the user Markdown copy from the edited manifest only while its bytes still match
│   │   export_sha256; a copy the user edited (or one with no recorded hash) is left alone
│   ├── Refreshes a tracked separate notes file under its own hash guard
│   └── Never opens, rewrites, or deletes system.wav or microphone.wav
└── Opening the meeting, Copy transcript, Copy section, search, MCP transcripts/notes, and the CLI
    read the edited files; the query library's fingerprint sees the rewrite

Checks: deleting_turns_rewrites_the_transcript_and_reopens_without_them,
an_edit_waits_for_the_notes_claim,
the_summary_prompt_reads_the_edited_transcript_from_disk (through
notes::summary_entries), and
the_export_and_rolling_draft_lose_the_lines_but_a_user_edit_stays (meeting/edit.rs);
turns_carry_exactly_their_own_published_lines (rune_ui/meetings_host.rs);
deleting_transcript_lines_needs_the_lab_a_selection_and_a_confirmation and
the_selection_bar_only_warns_about_notes_that_exist (tests/panes.rs);
scenes meetings-select and meetings-select-confirm. Not observed on a real Mac or Linux
meeting; the confirmation and hash-guarded export are reasoned from the shared pane and
write paths.
```
The manifest flag, the empty microphone track, the Speaker label, and the lab
default are unit-checked on every OS that can run them.

Capture sources (meeting/capture.rs)                // meetings.capture
├── Microphone -> dictation's input (saved device, else System default) via cpal, resampled to 16 kHz
│   ├── Detected call app (macOS 14+) -> the input that app records from, by
│   │   device UID, ahead of the saved device and the default (#1086)
│   │   ├── App switches input mid-call -> followed within 1 s, same track
│   │   ├── App reports no input (muted) -> keeps the one it followed
│   │   ├── App lists an output-only device (MacBook Pro Speakers) -> never
│   │   │   followed: only devices with input channels are chosen, so the
│   │   │   saved device, else System default, stands in; the app's reported
│   │   │   devices and channels are logged at debug
│   │   └── Not reported, not listed, Hex Microphone, or won't open -> as below
│   │      // a_meeting_follows_the_input_its_call_app_records_from,
│   │      // a_meeting_never_follows_a_device_without_input_channels,
│   │      // a_meeting_finds_the_input_its_call_uses_by_uid; unverified on a real call
│   ├── System default changes, the Settings microphone changes, or a missing
│   │   saved device returns, mid-meeting
│   │   -> New input opens before the old drops; same track, no retry gap
│   │      // macOS only (meetings are macOS); a failed open keeps the old input
│   │      -> a release and a pending renegotiation from the old input are
│   │         forgotten, not carried over
│   ├── Saved device listed but would not open -> System default stands in
│   │   -> tried again after 1, 2, 4, 8, 16, 30, 30, 30 s, then only on a change
│   └── Stream delivers only exact zeros for 3 s (#1518)
│       -> checked only while the call app records from the same input, by
│          device UID, looked at once a second; a manual recording never
│          reopens or warns, and neither does an app that reports no input
│       -> a gated or noise-suppressed microphone the call app also uses
│          still counts as held, so it can trigger the reopens and warning
│       -> Reopened like a failed source, at most twice in one recording
│          (the call app holding the input and 3 s of exact zeros), the
│          budget shared by every stream it reopens; audio coming back does
│          not restore it, because each reopen changes the device's rate
│       -> macOS: every silence reopen makes the device renegotiate its
│          sample rate first, like dictation's silence recovery (#1575),
│          briefly interrupting every other stream on that mic, the call
│          app's and a warm dictation's
│       -> a renegotiating open spends that attempt when it runs, so a
│          failed open retries plainly instead of flipping the rate again;
│          only a deferral for dictation leaves it for a later open
│       ├── Still silent -> keep recording; the capsule says
│       │   "Microphone is silent · 12:34" and the menu bar "Microphone is
│       │   silent"; manifest.microphone.warning is written as soon as it is
│       │   raised, so a crash keeps it
│       ├── Still silent after the warning -> only a release runs a
│       │   renegotiating retry: another process stopped recording from the
│       │   opened input, read once a second from Core Audio process
│       │   metadata (device lists only, never samples)
│       │   -> at most 3 retries per silent episode; silence alone never
│       │      retries; a release seen before the warning still counts,
│       │      and one seen before a reopen and gone after it counts too
│       │   -> a shrinking set of recorders, the call app included, is the
│       │      change that can let one work
│       │   -> the release is recorded where it is seen, so a stream that
│       │      fails before its next chunk cannot lose it; the last set is
│       │      shared across reopens; the comparison made by our own
│       │      renegotiating open, and by any reopen within a second of it,
│       │      ignores a disappearing pid: the driver is restarting, not an
│       │      app
│       │   -> needs macOS 14+ process audio metadata, as call-app input
│       │      detection does; older macOS warns without retrying
│       ├── A dictation captures or infers -> the quick reopens and the
│       │   retries wait until it is idle, so a rate change never cuts a
│       │   dictation; a release stays pending meanwhile, and an open
│       │   already decided under dictation opens without renegotiating:
│       │   the still-silent stream reopens once dictation is idle, without
│       │   spending another reopen or retry
│       ├── Nonzero audio returns -> the live warning clears, including in a
│       │   stream reopened after a supervisor restart; the episode's
│       │   retries start over, but the recording's two reopens stay spent,
│       │   and a pending renegotiation is cleared; the persisted warning
│       │   stays
│       ├── The call app leaves the input before a warning -> no further
│       │   quick reopens or warnings until it reports the input again
│       ├── Another episode after audio returns -> warns at once (the two
│       │   reopens are spent), then gets its own retries
│       └── Finished meeting -> its panel says the microphone was silent for
│           part of the call; the manifest means "silent at some point", not
│           the last moment
│          // checks: a_silence_budget_is_shared_across_reopened_streams,
│          // audible_audio_clears_a_warning_a_reopened_stream_inherited,
│          // a_microphone_the_call_app_does_not_hold_is_never_reopened_or_warned,
│          // a_warned_microphone_never_retries_without_a_release,
│          // a_release_seen_before_the_warning_retries_once_it_shows,
│          // a_release_seen_before_a_reopen_still_retries_after_it,
│          // a_release_noted_before_a_failed_source_still_retries_after_its_reopen,
│          // a_release_triggers_a_warned_retry,
│          // a_silent_episode_gets_three_release_triggered_retries,
│          // a_rebuilt_policy_keeps_the_silent_episodes_retries,
│          // a_warned_microphone_retries_after_the_call_app_lets_go,
│          // audible_audio_resets_the_episodes_retries,
│          // a_reopen_waits_while_dictation_is_active,
│          // a_spent_recording_warns_even_while_dictation_is_active,
│          // a_release_triggered_retry_waits_while_dictation_is_active,
│          // a_pending_renegotiation_reopens_once_dictation_is_idle,
│          // audible_audio_clears_a_pending_renegotiation,
│          // a_renegotiation_is_taken_once_and_dictation_defers_it,
│          // a_process_that_stops_recording_between_reopens_is_a_release,
│          // a_release_just_after_our_own_rate_change_is_not_another_apps,
│          // a_release_belongs_only_to_the_input_that_saw_it,
│          // a_sticky_warning_survives_its_live_one_clearing,
│          // a_dropped_warning_update_is_not_committed_and_is_retried,
│          // only_an_input_the_call_app_reports_counts_as_held;
│          // not verified on a live device or call app
└── System audio -> Core Audio process tap (global, excluding Hex) on a private
    aggregate device; no display dependency
    -> the aggregate names no output device, so the tap hears the one that was
       default when it was created; the source remembers that UID
       // not verified on a live device: no mid-call output change was
       // observed with the tap open
    -> every 2 s it re-reads the default output's UID; a baseline that could
       not be read adopts the first one that can, rather than never checking
       -> a different, readable UID -> reopen with the from/to in its error,
          which rebuilds the tap and its aggregate (a failed read never reopens)
    -> a system track that carried sound then delivers only exact zeros for
       15 s -> reopen, logged once by the supervisor with the reason; the
       reopened stream starts unarmed, so it takes new sound plus another
       15 s of zeros to fire again
       // checks: a_system_source_reopens_only_for_a_different_readable_output,
       // system_silence_never_fires_before_the_track_carried_sound,
       // system_silence_fires_after_fifteen_seconds_of_exact_zeros,
       // an_audible_sample_restarts_the_system_zero_count,
       // a_reopened_system_source_starts_unarmed, and
       // only_the_system_sink_watches_digital_silence (meeting/capture.rs)
    └── Tap not authorized + Screen Recording granted -> ScreenCaptureKit fallback

A source fails (display sleep ends SCStream, device unplugged, the default
output changed, tap stalls 3 s without a buffer, or the system track went
digitally silent after carrying sound)
  -> Only that source stops; the other keeps recording
  -> Retried every 0.5-5 s until it reopens or the meeting stops
  -> Resumes into the same track; silence fills the gap (>= 1 s) on the
     shared capture clock, recorded in the manifest as track `gaps`
  -> Microphone chunks are placed by their capture time, so audio that
     queued while the source's loop was busy (opening an input, asking
     Core Audio for the call app's input) is not padded as a gap; padding
     it put the microphone behind the system track and out of echo
     suppression's reach (#3106; checks in meeting/capture/clock.rs)
  -> Rolling transcription restarts that source after the gap; the padded WAV
     keeps the final pass on the same timeline
  -> The digital-silence check runs on every OS through the shared source
     supervisor, so Linux's and Windows' system tracks get it too
``````

Starting a recording no longer opens the Settings window; failures still do.
A failure shows "Meeting could not be recorded." above the recordings until
its close button dismisses it ([#562](https://github.com/anomalyco/hex/issues/562);
check `a_meeting_recording_error_can_be_dismissed`).
Checks: `call_end_is_reported_once_per_sustained_absence`,
`an_ended_call_stops_after_the_grace_unless_it_comes_back_or_is_kept` in
[meeting/detection.rs](../../src/meeting/detection.rs),
`only_automatic_recordings_stop_when_the_call_ends_and_only_with_the_lab_on` and
`keep_recording_disarms_a_pending_automatic_stop` in
[meeting/watcher.rs](../../src/meeting/watcher.rs),
`an_automatic_stop_says_so_and_keep_recording_cancels_it` in
[meeting_capsules.rs](../../src/rune_ui/meeting_capsules.rs) (auto-stop).
The auto-stop and the output read behind it
(`microphone_activity::application_running_output`) have not yet been
observed on a real Mac: not against a live WhatsApp call, a muted call, or
Zoom or Teams helpers, and not on a real muted call on Windows or Linux.
Other checks: `running_output_streams_say_whether_an_app_still_plays` in
[microphone_activity/linux.rs](../../src/microphone_activity/linux.rs),
`paste_cursor_counts_coalesced_turns_and_advances_only_on_success` in
[meeting/tests.rs](../../src/meeting/tests.rs),
`meeting_delta_coalesces_turns_in_time_order` in
[parakeet.rs](../../src/parakeet.rs),
`paste_cursor_neither_repeats_nor_drops_text_when_the_transcript_is_rewritten`, and
`meeting_menu_offers_one_action_per_state` in
[macos_rune/status_item.rs](../../src/macos_rune/status_item.rs), and
`mid_meeting_capture_loss_proceeds_to_transcription_when_audio_was_recorded`,
`writer_fills_a_capture_gap_with_silence_and_records_it`,
`a_source_that_resumes_after_an_outage_is_padded_back_onto_the_timeline`, and
`a_meeting_manifest_round_trips_a_microphone_warning_and_old_ones_have_none` in
[meeting/tests.rs](../../src/meeting/tests.rs);
`a_meeting_follows_the_input_its_call_app_records_from`,
`a_meeting_never_follows_a_device_without_input_channels`,
`a_microphone_that_would_not_open_is_tried_a_bounded_number_of_times`, and
`only_an_input_the_call_app_reports_counts_as_held` in
[meeting/capture.rs](../../src/meeting/capture.rs); and
`a_silence_budget_is_shared_across_reopened_streams`,
`audible_audio_clears_a_warning_a_reopened_stream_inherited`,
`a_microphone_the_call_app_does_not_hold_is_never_reopened_or_warned`,
`a_sticky_warning_survives_its_live_one_clearing`,
`a_dropped_warning_update_is_not_committed_and_is_retried`,
`a_warning_is_written_to_the_manifest_as_soon_as_it_is_raised`, and
`a_device_switch_restarts_the_zero_count_without_clearing_the_warning` in
[meeting/warning.rs](../../src/meeting/warning.rs). Menu-bar Record Meeting and
Stop & Transcribe, and the recording and ready capsule buttons, were clicked
on a real Mac on 2026-10-22; no automated test covers them. The digital
silence watch is not verified on a live device or call app that holds the
microphone with voice processing.

The capsules are Rune overlays in [meeting_capsules.rs](../../src/rune_ui/meeting_capsules.rs):
interactive, non-activating `NSPanel`s at status level on every Space,
fed by the controller events the menu-bar pump receives
([macos_rune.rs](../../src/macos_rune.rs)). The offer (20 s), "left the
call", the finished meeting panel (15 s, title, summary, Copy agent prompt,
Copy transcript, notes refresh) and a recording pill (voice bars and elapsed time at
rest; Stop, Copy agent prompt, Copy transcript under the pointer; in the configured
corner, dragged between corners) are ported. The copies are checked by
`the_recording_capsule_copies_the_in_call_transcript`,
`the_agent_prompt_names_real_commands`, and
`the_ready_panel_copies_the_finished_meeting`, and rendered by
`capsule_snapshots` (`recording-rest`, `-hover`, `-copied`,
`-empty`, `-silent`, `-hover-bottom-left`, `ready-finished`); the minimal
panel (2026-11-12) has not been clicked on a real Mac. Hover and the corner snap
are checked by `the_recording_capsule_rests_compact_and_opens_under_the_pointer`,
`dragging_the_recording_capsule_moves_it_and_snaps_to_a_corner`, and
`a_released_capsule_snaps_to_the_corner_nearest_its_centre`; neither has been
tried with a real pointer. A "Don't offer" or "Always record" answer is saved and
also written into the window's live settings. On 2026-10-22 a signed build on a MacBook Pro
showed the recording capsule (Open opened the meeting while it kept
recording; Stop transcribed) and the ready capsule (Copy copied the
Markdown). Before that day's fix the recording capsule never appeared: it
closed and reopened in one overlay batch, and the hide ran last. The offer,
"left the call", "…" choices, and automatic-recording capsules remain unseen
on screen. The ready and automatic-recording capsules' ✕ (#996) is checked by
`dismissing_a_ready_transcript_only_closes_it` and
`dismissing_an_automatic_recording_never_stops_it`, and drawn by
`panel_goldens` (`meeting-capsule-ready-*`, `-auto-started-*`); it has not
been clicked on a real Mac.

### Transcribe

```ts
While recording                                      // meetings.rolling
  -> Each track -> one-second blocks -> bounded queue (about 10 minutes)
  -> 16 kHz streaming resampler -> chunker + echo envelope
     ├── First pause after 6 s (pause segmenter; never under 3 s) -> boundary
     ├── No pause by 10 s -> hard cut; next chunk repeats its last 2 s
     │   (so a chunk is at most 12 s of audio)
     ├── Quiet microphone track (loud level, the 2nd-loudest 20 ms frame of a
     │   second over the last minute, under -35 dBFS throughout) -> chunks
     │   raised so that level reaches -20 dBFS, at most 30 dB, each chunk's
     │   peak under -1 dBFS; the recording, the system track and the echo
     │   envelope keep their audio, and a chunk the -60 dB silence gate would
     │   skip is left as captured, so the gate's decision does not change (the
     │   raise is for the speech detector and the model). Within a minute of
     │   the track's own normal-level speech nothing is raised; before its
     │   first word, or after a quiet minute, background and speaker leakage
     │   can be raised too
     │   // checks: chunk_level.rs a_normal_track_is_left_alone,
     │   // background_after_a_normal_word_stays_alone,
     │   // a_loud_word_leaves_the_window_after_a_minute,
     │   // a_quiet_track_is_raised_to_the_target,
     │   // a_near_silent_track_is_left_bit_identical,
     │   // the_raise_stops_at_thirty_db,
     │   // a_single_click_does_not_make_a_quiet_track_normal,
     │   // a_chunk_peak_stays_under_minus_one_dbfs,
     │   // an_already_loud_chunk_is_not_attenuated, and in transcript.rs
     │   // a_normal_microphone_track_is_left_bit_identical,
     │   // a_finished_chunker_starts_its_pause_cuts_over,
     │   // a_quiet_tracks_silent_chunk_is_left_for_the_silence_gate,
     │   // a_quiet_microphone_chunk_reaches_the_transcriber_raised_and_a_system_chunk_unchanged;
     │   // not yet observed on a real call where another app holds the mic
     │   // with voice processing; the echo replay needs such a recording
     └── Silent chunk (no 20 ms frame ≥ -60 dB) -> skipped, no inference
  -> Each chunk runs on dictation's loaded model, only while dictation is idle
     ├── No speech detected (Silero, once installed) -> empty transcript, no
     │   inference; coverage still advances
     └── A dictation request or live stream came first -> retried once idle
  -> Timed words joined word by word at a shared word near each overlap's middle
     -> sentences (punctuation or a 600 ms pause)
  -> transcript.rolling.ndjson: per-track coverage line, then entries
     ├── Only settled sentences: wholly before the next seam, so a later chunk
     │   never rewrites or retracts a published line
     ├── You entries publish only once the system track is transcribed past them,
     │   or once system capture is over 5 s behind the microphone (stalled)
     ├── Capture gap -> the track restarts after the gap; nothing is dropped
     ├── Backlog over 120 s of audio -> oldest chunks skipped, track marked
     │   incomplete; rebuilt from its WAV after Stop
     └── Model failure -> transcript.rolling.error.txt -> "Live transcript unavailable."
  -> Every in-call view reads it: Meetings pane, `hex meetings show`, MCP,
     provisional titles (TranscriptReader)

Stop & Transcribe
  -> The recording reads "stopping" (tray, menu bar, hex status); another
     recording waits for it: hex meetings record answers busy until the
     meeting is fully done (idle)
  -> Flush tails -> finish pending chunks           // usually seconds
  -> Any track that fell behind or failed -> stream its WAV in 1 s blocks
  -> Join on one timeline -> Echo suppression -> Final publication

Hex quits while recording                           // meetings.quit
  -> The drain installs any staged update, then joins the meeting controller;
     capture stops, no chunk starts
  -> WAVs and manifest finalized; Interrupted with its rolling draft and
     final.pending beside the manifest
Hex quits during Stop & Transcribe's final pass (#1284)
  -> Same: Interrupted + final.pending, never Failed with "Hex is quitting"
Hex or Hex's process dies mid-recording (no final.pending)   // meetings.recovery
  -> Next launch selects every unlocked folder whose manifest is Starting,
     Recording, or Transcribing, or Interrupted with no error and no published
     final transcript; a final.pending or recovery.attempt marker is finished
     even beside a published transcript. Failed meetings are never touched
  -> Each track whose data size is unset with audio behind it or overlong is
     repaired from its file length (whole blocks, synced, no trailing chunk
     absorbed); an empty finalised track is left as it is. The manifest's
     sample counts, duration, and ended_at come from the audio and replace
     list_all's relabel, which stamps the relaunch time
  -> recovery.attempt counts the attempts, written durably before the pass.
     A process that dies during it leaves the count: the next launch retries
     once, and after the second death marks the meeting Interrupted
     ("recovery did not finish") and never retries that audio
  -> The pass holds the same in-flight flag as a recording, so a quit gives it
     the meeting bound and Restart to update waits for it
  -> final.pending -> the same next-launch final pass as a quit
Any of the above, next launch, Meetings on, no recording, engine up (or 30 s)
  -> A pass stops between meetings if a recording starts, and is offered
     again when Hex is next idle
  -> Full-WAV final pass -> Complete + Markdown export + notes
  ├── No speech -> the recording and its Markdown go to the Trash, no notes
  │   (checks: an_empty_finished_meeting_is_moved_to_the_trash,
  │   a_meeting_with_speech_or_a_failure_is_never_discarded)
  ├── Quit again or model not installed -> stays pending
  └── Other failure -> stays Interrupted with the error and its draft
```

Quitting gives its workers 5 s before `_exit`, extended up to 30 s from the
quit's start while a recording or recovery is in flight
(`meeting::recording`), and the final pass of a long meeting can take longer,
or load a model once the dictation engine is gone. Retention waits for a
`final.pending` draft, and for a stranded meeting only while Meetings is on
and its model is installed (`recovery::can_recover`, which a CLI or MCP
reader answers from `settings.json`); with Meetings off, stranded meetings
expire like any other, as the expiry pass already documents.
Sources: `record` in [meeting.rs](../../src/meeting.rs), `recording` in
[meeting/recording.rs](../../src/meeting/recording.rs), and `PendingFinals`,
`recover`, `repair_wav` in [meeting/recovery.rs](../../src/meeting/recovery.rs).
Checks: `quitting_mid_meeting_loads_no_model_and_finishes_in_time`,
`a_zeroed_wav_header_is_repaired_from_its_file_length`,
`an_empty_finalised_track_is_finished_not_unfinalised`,
`a_trailing_chunk_is_not_absorbed_into_the_audio`,
`a_stranded_recording_is_selected_for_recovery`,
`a_published_transcript_with_a_pending_marker_is_still_selected`,
`a_recovery_that_died_twice_is_marked_and_never_retried`,
`a_relabelled_meeting_takes_its_duration_from_the_audio`,
`recovery_fills_the_manifest_from_the_repaired_audio`, and
`restart_to_update_waits_while_a_meeting_records`. No repeatable driver quits a
real recording and relaunches.

Design choice: chunks are background jobs on the dictation transcription engine
(`TranscriptionEngine::background`), using whatever model dictation has loaded,
rather than a second copy of the model (about 0.7 GB). Before each chunk the
meeting waits (up to 20 s per chunk) while `parakeet::dictation_busy()` reports
a capture, counted from the shortcut press until its clip is submitted, or
dictation inference; the engine thread checks again before running the job. A
job never interrupts a live stream: one that arrives during a stream, or after
a newer dictation request was sent, is turned away and retried 250 ms later,
once dictation is idle. A chunk already running cannot be aborted
(transcribe.cpp ignores its cancel callback on Metal), but it can only have
started before the press, so it finishes during the 300 ms hold threshold and
200 ms release tail (a chunk of at most 12 s takes well under 0.2 s on the
Pro). Gating at
the intentional hold instead let a chunk start just before the threshold; with
the shortest hold that added about 85 ms at p95 on the Pro. The job runs at utility QoS on
the engine thread, which returns to user-interactive afterwards. Apple Speech runs outside the process, so with
Apple Speech selected, and in a process without the engine (the CLI), the
meeting loads its own transcriber as before.

Seams: the two chunks are spliced at a word both heard within 300 ms of the
middle of the overlap (the same word's timing can shift between chunks);
without one, words starting before the middle belong to the earlier chunk.
Repeated words (two to twelve) at the join are removed, and Stop publishes the
words still waiting on a seam. Joining
words rather than sentences keeps a sentence that runs across a hard cut whole;
joining sentences lost its words on one side (10% word error on `You` lines).

Speechless chunks: models invent text for silence and noise ("Thank you",
"Grazie a tutti", or the vocabulary prompt), and room or keyboard noise passes
the -60 dB silent-chunk check, so every chunk that passes it also goes through
the Silero speech detector used by dictation (see
[dictation](dictation.md#ongoing-jobs-and-output)). A chunk with no speech of at
least 160 ms becomes an empty transcript without inference, in rolling
transcription, the Stop & Transcribe fallback, and `meeting echo`. In a probe
outside the tree, run on each microphone entry of one 63-minute Italian call,
the detector found speech in 1 of 152 invented entries (a "Grazie a tutti.")
and in 32 of 33 real ones (the miss: a 40 ms "Certo." at a chunk boundary), and
scanned the call in 1.6 s on the CPU. Invented text inside a
chunk that also holds speech is not addressed. Without the detector only the
-60 dB check applies, as before. A Whisper or Qwen3-ASR chunk that returns only
the vocabulary prompt is emptied too ([models](README.md#get-ready)).

In-call text was a Moonshine draft until 2026-10-22: the pane showed Parakeet
only for time rolling had covered, and the meeting paste shortcut
(Option-Control-V, since removed) and the GPUI capsule's Copy new pasted the
Moonshine draft alone, which garbled names and jargon. The
meeting now loads no Moonshine; short Parakeet chunks replace it. Always-on
streaming Parakeet was rejected because one loaded model cannot serve it:
transcribe-cpp (0.2.4, and still 0.4.1) allows one active stream per model
across all sessions, and refuses any other run or stream with `Busy` while it is open
(`Session::stream`). Two tracks would need a mixed track (losing You/Them and
echo suppression) or a model copy per track (about 0.7 GB each), and every
dictation would have to close the meeting stream and lose its 5.6 s left
context. The buffered stream also re-encodes a 7.7 s window (5.6 s left,
1.04 s chunk, 1.04 s right) per 1.04 s step, where chunks encode each second
about once: Studio's 1,619 dictation streams of 3 s or longer (3.2 h of audio,
2026-10-23 log) spent 44 ms of feed time per second of audio, which for two
tracks would hold the engine about 9% of the time.

Cost: observed 2026-10-22 on the Pro with `meeting_live_replay`: 10 minutes of
a recorded speaker-mode call fed at real time to the production recorder beside
the warm dictation engine (Parakeet unified English), with a 4 s dictation every
30 s. It feeds packets directly, not through capture. Word error is against the
final transcript the earlier 30 s chunks produced.

```ts
                            Moonshine draft +      Parakeet only,
                            30 s Parakeet chunks   3-12 s chunks
Meeting CPU                 105% of a core         4.4%
Footprint, idle ~830 MB     mean 1345, peak 1438   mean 854, peak 869 MB
Dictation release -> text   p50 80, p95 93 ms      p50 84, p95 89 ms
Speech end -> copyable      p50 16.5, p95 28.7 s   p50 6.3, p95 11.4 s
  (Parakeet; the draft showed in about 1 s)
Option-Control-V text       Moonshine, 17% WER     Parakeet, 5.6% mid-call
Pasted vs final, Them/You   16.7% / 14.9%          0.0% / 0.0%, no repeats
Final transcript            after flush            181 ms after Stop, 3.7% WER
```

Dictation latency stays within run-to-run spread (earlier Parakeet-only runs
measured p50 87-92 ms, p95 103-104 ms).

### Echo Suppression

```ts
Call on speakers -> the microphone hears the remote side tens of ms later
Each microphone segment                              // meetings.echo
├── Signal (meeting/echo): 20 ms energy of both tracks on one timeline
│   ├── Lag (-300..+600 ms) and coupling from envelope correlation over ±60 s,
│   │   cached per 10 s block once its audio is complete
│   │   └── Correlation < 0.2 (headphones) -> every sound is local
│   ├── Bleed gain = 35th percentile of mic − delayed system, before or after
│   └── Frame is local when mic > predicted bleed (decaying reverb) + 9 dB
│       ├── ≥ 50% local -> Local -> kept, even with matching words (double-talk)
│       ├── ≤ 20% local and no 0.5 s of local sound within 1 s -> Bleed -> dropped
│       └── otherwise   -> decided by words
└── Words: ≥ 60% match Them speech within ±1.5 s (60% edit similarity) -> echo

Rolling and final: segments are sentences, grouped into utterances
└── An echo utterance keeps its sentences of 3+ words that the signal shows local
Applied in: rolling snapshot (so every in-call view) and the final transcript
```

Dropped counts are saved as `echo_suppressed_utterances` in the manifest.

Root causes of `You` twins in Kit's 2026-10-16 call (laptop speakers, built-in
microphone, Pro under load):

- The live worker's bounded queue dropped 10 ms microphone packets under CPU
  load, and gaps under 20 ms of arrival time were not counted. The draft's
  microphone timeline drifted up to 6 s ahead of the system track over 18
  minutes, so the echo envelope compared unrelated audio and bleed read as
  `Local` (84 lines) or undecided (70). The echoed `You` line appeared before
  its `Them` twin. Packets now carry their WAV sample position.
- The rolling snapshot had no coverage, so the draft took over after the last
  kept `You` entry (616 s) even though rolling had judged that audio as echo.
- A rolling `You` entry could be published before the system chunk that
  explained it.

Observed with an opt-in replay of that recording through every layer
(`meeting_echo_replay`, Mac Studio), before the Moonshine draft was removed
(the draft rows no longer apply). Echo-like = at least 60% of the words occur
in remote speech within 6 s. Six utterances where Kit really spoke were
labeled by hand.

```ts
Pane as recorded (old code)          77 You entries, 49 echo-like
Draft only (rolling unavailable)     11 You, 2 echo-like, 2 of 6 local lost*
Pane, rolling caught up              10 You, 1 echo-like, 0 of 6 lost
Pane while recording, rolling 25-300 s behind: 25 ever shown, 3 echo-like
Final transcript                     10 You, 1 echo-like, 0 of 6 lost
* Moonshine lines that mix bleed with Kit's sentence stay hidden until
  rolling, which splits them into sentences, covers that time.
```

Acoustic echo cancellation (Voice Processing IO) was evaluated, not adopted:
it replaces ScreenCaptureKit's raw microphone with an AVAudioEngine/VPIO input,
ducks other audio, moves Bluetooth headsets to the call profile, adds gain and
noise processing to the transcribed track, runs beside the call app's own voice
processor, and loses ScreenCaptureKit's shared clock. See ROADMAP.md.

Sources: [meeting/transcript.rs](../../src/meeting/transcript.rs),
[meeting/echo.rs](../../src/meeting/echo.rs),
`StreamingResampler` in [dictation.rs](../../src/dictation.rs). Echo checks:
`speaker_bleed_is_classified_as_bleed`, `talking_over_the_remote_side_is_local`,
`speech_during_remote_silence_is_local`, `headphones_make_every_microphone_sound_local`,
`late_muffled_bleed_is_bleed_and_speech_over_it_is_local`,
`a_short_phrase_inside_a_long_bleed_segment_is_not_bleed`,
`the_signal_overrides_word_matching_both_ways`,
`synthetic_speaker_bleed_is_dropped_and_double_talk_kept`,
`a_local_sentence_inside_an_echo_utterance_is_kept`,
`microphone_entries_wait_until_the_system_track_covers_them`, and
`timed_words_become_sentences_at_punctuation_and_pauses` (synthetic signals).
Other checks:
`continuous_speech_is_hard_cut_with_overlap_and_covers_every_sample`,
`chunks_end_at_the_first_pause_after_the_target_length`,
`short_recordings_become_one_chunk_and_silence_tails_are_dropped`,
`overlapping_chunks_join_at_the_middle_of_the_overlap`, `seam_drops_repeated_words`,
`speechless_chunks_skip_the_model_and_still_advance_coverage`,
`a_speechless_chunk_after_an_overlap_keeps_earlier_entries`,
`a_sentence_across_a_hard_cut_keeps_every_word`,
`rolling_publishes_only_entries_a_later_seam_cannot_replace`,
`a_capture_gap_restarts_the_track_after_it_instead_of_dropping_it`,
`a_copy_includes_speech_up_to_the_click`,
`repeated_copies_neither_repeat_nor_drop_words_as_later_chunks_overlap_them`,
`repeated_copies_cut_tracks_that_start_at_different_capture_times`,
`a_copy_just_after_a_hard_cut_keeps_you_while_them_is_silent`,
`a_copy_cut_holds_when_a_later_chunk_moves_the_words_slightly`,
`a_track_rebuilt_from_its_wav_after_stop_keeps_the_copies_cuts`,
`a_copy_waiting_when_capture_ends_is_still_answered`,
`a_copy_stops_waiting_when_hex_quits`,
`a_copy_that_runs_out_of_time_gets_no_reply`,
`a_copy_waits_out_dictation_and_a_preempted_chunk`,
`a_copy_reaches_only_the_recording_this_process_runs`,
`the_feed_forwards_a_copy_after_the_audio_before_it`,
`a_backlog_skips_the_oldest_audio_and_marks_the_track_for_rebuilding`,
`silent_chunks_are_not_transcribed`,
`speaker_echo_of_remote_speech_is_dropped`, `word_level_echo_is_dropped_as_one_utterance`,
`distinct_or_distant_local_speech_is_kept`,
`discontinuous_packets_are_placed_on_the_timeline`, and
`streaming_resampler_matches_whole_buffer_conversion`. They use synthetic audio
and transcripts, not model inference or real speaker echo.

Opt-in measurements (ignored tests; they need a private recording and are never
part of CI): `meeting_echo_replay` (every layer, cached transcripts, hand
labels), `moonshine_command_update_latency`, and `dictation_latency` in
[meeting/echo_replay_tests.rs](../../src/meeting/echo_replay_tests.rs), and
`meeting_live_replay` in
[meeting/live_replay_tests.rs](../../src/meeting/live_replay_tests.rs): the
production recorder fed a recording at real time beside the warm dictation
engine, with a dictation every 30 s, reporting CPU, footprint, dictation
latency, speech-to-copyable lag, and mid-call Copy all text against the final
transcript.

### Save And Reuse

```ts
Final publication                                   // meetings.output
├── Internal: transcript.ndjson + transcript.md (atomic, owner-only)
├── No speech at all (Complete, zero transcript entries) -> the recording
│   folder and its exported Markdown go to the Trash through the pane's
│   delete path; no finished panel, no notes, and no meeting.finished stream
│   event for a meeting that is gone. Failed, Interrupted, final.pending, and
│   echo-suppressed meetings are never discarded, and existing meetings are
│   not swept when the list loads
│   // checks: an_empty_finished_meeting_is_moved_to_the_trash,
│   // a_meeting_with_speech_or_a_failure_is_never_discarded,
│   // a_meeting_that_dropped_echo_is_kept_even_with_no_entries
└── Markdown copy -> <folder>/<YYYY-MM-DD HHMM> <title>.md
    ├── Title, date, duration, app, You / Them turns (a named remote
    │   speaker's turn carries the name; see [Speaker names](#speaker-names))
    ├── Never overwrites; adds " (2)"
    ├── Export › Descriptive meeting file names on (off by default;
    │   meetings.export.descriptive_filenames) -> applying notes, refining chapters, or a rename renames it in place to
    │   the new title, keeping the date and time prefix; a taken name adds
    │   " (2)" without overwriting (manifest export_path follows; Reveal,
    │   Trash, and retention read it)
    ├── Export › Separate notes file on (off by default;
    │   meetings.export.notes_file) -> exports
    │   <stem>.transcript.md, then writes <stem>.notes.md beside it when the
    │   notes are applied; the chosen stem is free of both files, a taken
    │   pair adds " (2)" to both, and notes_export_path/notes_export_sha256
    │   follow
    └── Failure -> Meeting still Complete; "Markdown not saved: …"

Finished meeting panel (15 s, kept open while the pointer is over it; it
    closes when the pointer leaves after that; never shown for a recording
    with no speech, which is trashed instead) -> a title band (title, its
    length 2 pt under it, a quiet ↗ beside the title, whole on hover) that
    opens the meeting in Hex, the
    summary while notes are on (or "Writing a title and summary with Apple
    Intelligence…" when it writes, "…with OpenCode…" otherwise, or
    "Markdown not saved: …"), then the recording's copies
    ├── Dark in either appearance, at the recording pill’s last outer corner
    │   (the saved corner if there was no pill for this meeting)
    ├── × (Close) inside a ring that drains over the stay; the stay holds
    │   while the pointer is inside and runs on from there when it leaves.
    │   × hides at once, even under the pointer. Late notes do not reopen it;
    │   the saved meeting and transcript remain in Meetings
    ├── Copy transcript -> Markdown, or speaker turns as a fallback
    └── Copy agent prompt -> `hex meetings show <id> --md` and search
    (the_ready_panel_copies_the_finished_meeting,
    a_ready_panels_stay_holds_under_the_pointer_and_runs_out_after_it_leaves)
Meetings pane -> Copy icon on a completed row's hover, the card's Copy
    transcript icon, Reveal files (opens the recording folder), and Reveal
    Markdown (selects the exported .md) while the export exists
Menu bar (idle) -> Copy Last Meeting Transcript
```

### Meetings Pane

```ts
Header: Start recording (the pane's one Primary button) / red dot, elapsed
        time, Mute microphone or Unmute microphone (Secondary, Labs › Mute the
        microphone while recording only), and Stop & transcribe (Secondary),
        grouped at the right
List (on the title's edge, no divider; grouped Today / Yesterday / date)
├── Search meetings (title, app, notes, final transcript) above the rows
└── Row: title (generated when present), time on the right; meta line
    "Recording · Zoom" / "Failed · 2 min" / "Zoom · 38 min" (red while
    recording or failed); no hover fill; a completed row shows a Copy
    icon in the time's place on hover (pointer only; "Copied" as a check)
Detail (a raised card beside the list)
├── 18 pt semibold title, status chip (not when Ready), meta line
│   date · time · duration · app
├── Labelled Copy transcript and Copy agent prompt, then "…", above a hairline
│   └── Rename (finished only), Copy summary (stays open to show "Copied"), Reveal Markdown (Finder
│       selects the exported .md, when there is one), Reveal files (opens
│       the recording folder), Summarize / Regenerate summary ("Summarizing…"
│       disabled while writing or regenerating), separator, Delete…
│       (finished meetings only for the last three)
├── Errors at the top of the scroll area
├── Summary: one paragraph, at most two sentences; while one is written or
│   regenerated, a spinner and the writer's line above the summary already
│   shown, and the row's meta line begins "Summarizing…"
│   (check: regenerating_a_summary_shows_progress_above_the_old_summary)
├── Chapters (when present): start, name, line, and a Copy section icon
└── Transcript: stacked turns, no bubbles; "You" in text colour, "Them"
    faint, each with its clock; merged turns; 30 s+ pause lines;
    "Listening…" while recording; "No speech was transcribed." for an older
    empty Complete meeting, or one whose automatic Trash move failed (a lock
    race or a Trash error leaves it listed)
Under "Summary" and "Transcript" headings; the list's icons keep one column
Empty: "No meetings yet" with a hint from the default answer (Ask each time
offers to record, Record automatically starts, Don't offer asks for a call),
Start recording, and a note that transcripts stay on this Mac (or on this
computer on Windows and Linux) for 7 days before moving to the Trash while
exported Markdown stays; "No meetings match." while searching
System Audio Recording not allowed -> a warning above the list ("Hex can't
hear the other participants") with Open System Settings
Meetings off (macOS, Windows, and Linux) -> the sidebar lists Meetings
(unless DisableMeetings locks it); its pane is one setup screen: "Transcribe
your meetings", "Records your mic and call audio locally. No bots join your
calls.", Turn on Meetings, and where transcripts are kept
├── System audio -> Allow where the OS asks for it; Allowed once granted
│   (macOS only, where the tour asks for the permission)
├── When a call starts -> the same Ask each time / Record automatically /
│   Don't offer answer Settings › Calls edits // meetings.default_policy
├── Calendar -> Connect / Connected, then Remind me before meetings; each
│   acts in place, so nothing waits for a second screen (macOS) // meetings.calendar
└── A policy that locks Meetings shows the managed switch card instead

Rename -> inline field; Enter or Save          // meetings.rename
  -> manifest title; Markdown heading only while it reads the old title
  -> file name unchanged by default; with Export › Descriptive meeting file
     names on it follows a changed title only when the heading did too,
     keeping the date and time prefix
  -> empty title refused
  -> busy refusal while notes or transcript edits hold the process-local
     writer slot; rename claims before reading and holds through export and
     manifest publication. Active-recording rename remains available.
Delete… (overflow menu) -> "Trash recording & Markdown" (or "Trash recording")
  / Cancel, under the title in place of the icons until answered
  -> exported Markdown, then its tracked notes file, then
     Application Support/meetings/<id>, to the Trash
  -> refused while recording, transcribing, writing notes, or waiting
     for its final transcript (final.pending)      // meetings.delete
  // checks: deleting_trashes_the_markdown_then_the_recording_and_refuses_while_recording,
  // deleting_refuses_a_transcribing_meeting_and_one_still_awaiting_its_final_transcript,
  // deleting_refuses_ids_that_are_not_one_meeting_folder

Agents -> hex meetings delete <id>                 // exact `meetings list --json` id
  -> the same delete_meeting path the pane uses, through the running Hex
     (control host; docs/cli.md), so both refuse and trash identically
  -> unknown id -> not-found; recording/transcribing/notes/final.pending ->
     meeting-recording/meeting-transcribing/meeting-notes/meeting-final-pending,
     exit 1, nothing moved
  -> no interactive confirmation in the CLI; the companion asks first
  -> done -> "Deleted “<title>”; moved to the Trash"; an open pane drops the
     row at its next 1 s rescan
  // checks: deleting_a_meeting_answers_its_refusal_code; JSON shape
  // {"version":5,"command":"meeting-delete","id":"…"} (control.rs)
```

Choice: Delete trashes the Markdown copy too, since it holds the transcript;
a separate notes file Hex tracks goes with it, and all stay recoverable from
the Trash. A recording that finished Complete with no speech takes this same
path automatically and never appears in the pane (check:
`an_empty_finished_meeting_is_moved_to_the_trash`). Sources:
[rune_ui/meetings.rs](../../src/rune_ui/meetings.rs), the requests in
[rune_ui/macos_host.rs](../../src/rune_ui/macos_host.rs), and `RevealTarget` /
`rename` in [meeting.rs](../../src/meeting.rs) with `delete` / `trash` in
[meeting/delete.rs](../../src/meeting/delete.rs) (the pane's Delete and
`hex meetings delete` share it). Checks:
`deleting_trashes_the_markdown_then_the_recording_and_refuses_while_recording`,
`deleting_trashes_a_tracked_notes_file_after_the_transcript`,
`renaming_updates_the_manifest_and_an_unedited_markdown_heading`,
`a_rename_follows_the_title_when_descriptive_file_names_are_on`,
`a_rename_without_descriptive_names_still_retitles_the_notes_file`,
`rename_and_notes_refuse_both_publication_windows_then_preserve_all_metadata`,
`rename_claims_before_read_and_releases_after_read_failure`,
`active_recording_rename_still_saves_the_user_title`,
`notes_rename_the_export_only_with_descriptive_file_names`,
`retitling_replaces_only_a_matching_first_heading`,
`the_exported_markdown_is_the_reveal_target_only_while_it_exists`,
`explorer_selects_the_meeting_file_with_the_switch_outside_the_quotes`, and the
Rune pane tests `meetings_select_search_and_copy_a_transcript`,
`meetings_rename_from_the_title_field`,
`deleting_a_meeting_takes_the_menu_then_a_confirmation`,
`the_overflow_menu_copies_the_summary_and_asks_for_new_notes`, and
`reveal_markdown_asks_for_the_exported_file_and_reveal_files_for_the_recording`.

Scenes: `meetings`, `meetings-recording`, `meetings-actions`,
`meetings-delete`, `meetings-rename`, `meetings-failed`, `meetings-empty`.

Checks: `markdown_lists_metadata_and_labeled_turns` and
`export_never_overwrites_and_uses_safe_names`; the rename helper in
[meeting/export_name.rs](../../src/meeting/export_name.rs) is covered by
`the_file_name_follows_the_title_and_keeps_the_date_and_time`,
`a_taken_name_gets_the_next_number_without_overwriting`,
`a_missing_or_unchanged_name_renames_nothing`, and
`the_lab_gate_off_leaves_the_file_alone`.

### Retention

Meeting data is a liability, so new meetings are kept 7 days by default.

```ts
Meetings › Settings -> Keep meetings: 24 hours / 7 days / 30 days / Forever
│   `meetings.retention` day|week|month|forever, or none (unchosen)
├── Unchosen (default) -> meetings recorded since the default began
│   (manifest `retention_applies`) are kept 7 days; older ones stay
│   until the user chooses (the `meeting-retention-default` migration
│   unsets the `forever` that #604 saved as its default)
└── Chosen -> applies to every finished meeting, older ones included
The empty pane says where meetings are kept and when they move to the Trash;
a finished meeting's detail no longer repeats it
Meeting controller, Meetings on or off           // meetings.retention
├── At launch, hourly, and soon after the setting changes
├── Age from ended_at_ms, else created_at_ms; older than its retention
│   -> the recording folder (audio, transcripts, notes and summary, live
│      drafts) to the Trash, never removed outright
│   -> never the exported Markdown or a tracked notes file in the
│      meetings folder (`~/Documents/Hex Meetings`): those are the
│      person's copies, and only an explicit Delete moves them
├── Skips recording, transcribing, writing-notes, and final.pending
│   meetings; a later pass retries them
└── Nothing expires while Hex is not running
Queries (`hex meetings`, `hex mcp`, the pane) -> leave out expired meetings
    at once, before a pass moves them; a process that never loaded settings
    reads `meetings.retention` from settings.json without writing it
```

Meetings › Settings › After a meeting › Keep audio (`meetings.audio_retention`,
every OS with Meetings; once Labs › Expire meeting audio separately) gives the
WAVs a separate window:

```ts
Meetings › Settings -> Keep audio, right under Keep meetings
│   Same as meetings / 24 hours / 7 days / 30 days / Forever
│   `meetings.audio_retention` day|week|month|forever, or omitted
│   ├── Same as meetings (default) -> audio follows `meetings.retention`
│   └── Chosen -> only that window applies to the WAVs; at or beyond Keep
│       meetings it has no effect, since the whole meeting expires first
│   (the meeting-labs-settings migration keeps a window saved before only
│   where Labs › Expire meeting audio separately was on)
Meeting controller, an audio retention chosen       // meetings.audio_retention
├── Runs after the whole-meeting pass, at launch, hourly, and soon after
│   either retention changes
├── Only a Complete meeting (final transcript published) with no
│   final.pending, no recorder lock, and no notes being written
│   -> system.wav and microphone.wav move to the Trash (never `rm`);
│      the transcript, rolling drafts, notes, summary, and exported
│      Markdown stay; the manifest records `audio_removed_at_ms`
├── Interrupted, failed, starting, recording, transcribing, and pending
│   meetings keep their audio; a later pass retries them
├── Forever or omitted -> nothing moves
└── Nothing expires while Hex is not running
Audio gone -> the meeting still lists, opens, searches, exports, and copies
    its text; transcribing it again (debug `hex meeting transcribe` or
    `hex meeting echo`) fails saying its audio was deleted, without
    changing the meeting's status
```

Sources: `retention_for`, `expired`, `expire`, `trash_expired`,
`audio_expired`, `expire_audio`, and `trash_audio_tracks` in
[meeting/retention.rs](../../src/meeting/retention.rs), `MeetingExpiry` in
[meeting/watcher.rs](../../src/meeting/watcher.rs), `Library::scan` in
[meeting/query.rs](../../src/meeting/query.rs), `meeting_audio_retention` in
[app_settings/meetings.rs](../../src/app_settings/meetings.rs), the rows in
[rune_ui/platform_settings.rs](../../src/rune_ui/platform_settings.rs).
Checks: `retention_expires_meetings_by_when_they_ended_and_skips_active_ones`,
`until_one_is_chosen_only_meetings_recorded_since_the_default_expire`,
`expiry_leaves_a_markdown_copy_the_user_edited`,
`expiry_trashes_a_notes_file_only_while_its_digest_matches`,
`hex_rewriting_its_markdown_keeps_it_hexs_and_a_user_edit_does_not`,
`separate_audio_expiry_covers_only_finished_meetings_older_than_it`,
`audio_expiry_moves_only_the_wavs_and_records_it`, and
`audio_expiry_leaves_unfinished_pending_locked_or_annotated_meetings`;
`keep_audio_shows_with_meetings_and_saves_its_window` in
[tests/panes.rs](../../src/rune_ui/tests/panes.rs);
`an_unmigrated_file_keeps_audio_retention_only_with_its_lab` and
`retired_meeting_labs_become_meeting_settings_once` in
[app_settings/meetings.rs](../../src/app_settings/meetings.rs), and
`an_unreadable_setting_keeps_its_default_and_the_rest_loads` in
[app_settings.rs](../../src/app_settings.rs). No live run of an expiry pass
against a real Trash has been observed.

### Titles And Summary (Apple Intelligence)

```ts
While recording, setting on, model available           // meetings.title.provisional
  -> meeting-title thread, utility QoS; checks the transcript every 10 s
     (rolling chunks, echo-filtered)
  -> ≥ 90 s of speech (or ≥ 600 words; ≥ 60 words either way)
     -> waits (≤30 s) while dictation is busy
     -> ONE title-only call over the transcript so far (≤5,000 chars, 30 s
        timeout); asks for the title in the language spoken in the transcript
  -> Recorder stores provisional_title in the manifest
     -> menu bar "Recording · <title>", Meetings pane list and detail
  -> Refreshed once when speech reaches 10 minutes; a failure retries a minute
     later; at most 3 calls per meeting; Stop discards a call in flight
  -> The exported Markdown file name and heading use it when it arrived first;
     a later final notes title renames the file only with Export › Descriptive
     meeting file names on

Final publication complete                               // meetings.notes
  -> meeting-notes thread, utility QoS; waits (≤30 s) while dictation is busy
  -> No speech in the transcript (no entries, or only blank text) -> no call,
     no notes written; the manifest is rewritten only to clear a stale
     notes_error. Nothing to summarize is not a notes failure, including a
     manual Summarize on an older empty meeting (check:
     a_transcript_with_no_speech_clears_notes_error_without_asking_the_writer)
  -> ONE call over a bounded excerpt, no map-reduce
     ├── Language -> the transcript's own; the instructions say "You MUST
     │   write the title and summary in the language spoken in the transcript
     │   … never translate them", and never name a language
     ├── Vocabulary (#1154; graduated from Labs) -> "Names and terms that
     │   may appear: …" (≤30 vocabulary terms, read at each generation,
     │   Regenerate included) ahead of the calendar context; its length comes
     │   out of the budget. No vocabulary -> no line
     ├── Lines "[mm:ss] You|Them: text" (long turns split at 600 chars); a
     │   named remote speaker's lines carry the name instead of Them
     ├── Whole transcript when it fits; otherwise opening 30 %, up to six
     │   evenly spaced middle passages, ending 20 %, "[…]" between them
     ├── Budget = min(12,000 chars, (context − 1,000 tokens) × 3 chars)
     └── Context exceeded -> retried once with half the excerpt
  -> 90 s total deadline; the call ≤60 s
  -> Manifest: notes { title ≤8 words, summary ≤2 sentences / 400 chars,
     excerpt_chars, transcript_chars, written_by }
     └── written_by: {"writer": "apple_intelligence"} or {"writer": "opencode",
         "model": "provider/model"} (no model when OpenCode's default answered);
         absent on notes written before #1125
  -> Markdown copy, same file name by default, atomic replace
     ├── Export › Descriptive meeting file names on (off by default) -> after
     │   the block is written, the file is renamed to the final title,
     │   keeping its date and time prefix; a taken name adds " (2)"
     ├── Heading -> final title, only while it still reads Hex's last title
     ├── <!-- hex:notes --> ## Summary (one paragraph) above ## Transcript
     │   └── Footer names the writer: "Written on this Mac by Apple
     │       Intelligence", "Written by <provider/model> through OpenCode",
     │       "Written by OpenCode's default model", or, for older notes
     │       without written_by, no writer at all (#1125;
     │       check: the_notes_footer_names_the_writer_that_wrote_them)
     ├── Export › Separate notes file on (off by default) -> <base>.notes.md
     │   beside the transcript: title, date, duration, app, a relative
     │   percent-encoded transcript link (its text Markdown-escaped), summary,
     │   chapters, and its own footer saying the transcript has the details;
     │   rewritten only while its SHA-256 is still Hex's copy, never recreated
     │   once deleted
     ├── Text outside the block is preserved; changed mid-write -> not written
     └── Missing file -> manifest only
  -> Failure / timeout -> notes_error; Markdown untouched; recording stays Complete
  -> OpenCode without a chosen model: every generation asks OpenCode's own
     default model, with no model field, so the transcript never reaches
     another provider; the ranked fast models stay for dictation rewrites and
     voice prompts. With a chosen model, a failure is the notes error
     (check: a_meeting_generation_posts_one_request_naming_no_model)

Unavailable (not eligible / Apple Intelligence off / model not ready / macOS < 26)
  -> Settings row says why; nothing runs
Meetings pane -> title in list and detail; Summary paragraph above the transcript,
  a spinner and the writer's line ("Writing a title and summary with OpenCode…",
  or "…with Apple Intelligence…") above it while one is written or regenerated;
  the list row and the disabled overflow item both say "Summarizing…"
  (check: regenerating_a_summary_shows_progress_above_the_old_summary)
Finished meeting panel -> the shown title; "Writing a title and summary with
  Apple Intelligence…" under it, then the summary (at most three lines)
```

Language rule: the final notes instructions (`NOTES_INSTRUCTIONS` in
[meeting/notes.rs](../../src/meeting/notes.rs)) and the provisional-title
instructions (`TITLE_INSTRUCTIONS`) require the title and summary in the
language spoken in the transcript, and say those instructions are in English,
so an English prompt never pulls another language's meeting into English. The
live chapter instructions carry the same rule, and the boundary pass is told
the transcript's language never changes which L numbers it lists
(checks: `prompts_keep_the_transcripts_language` and
`chapter_prompts_keep_the_transcripts_language`).

Title rule: the shown title is the user's title unless it is still the default
`<App> call — 2:30 PM` / `Meeting — 2:30 PM` (12-hour in English, 24-hour such
as `14:30` elsewhere; an old 12-hour default still reads as one in any
language); then the final notes title, else the provisional title, else the
default. Named or renamed meetings keep their name. By default the exported
file keeps its name when the title changes, so
links, open editors, and Reveal keep working. With Export › Descriptive meeting
file names on (off by default), applying notes, refining chapters that change
the title, or renaming the meeting renames the file in place to
`<YYYY-MM-DD HHMM> <new title>.md`, keeping the original date and time prefix;
its own file is never a collision, a taken name gets `" (2)"`, no copy is made,
and Reveal, Trash, and retention follow the manifest's new `export_path`. A
failed rename leaves the old path and never fails the notes or the rename. If
Hex stops between the file rename and the manifest write, the manifest keeps
the old path: Reveal falls back to the recording folder and the Markdown stays
in the folder untouched. With Export › Separate notes file on, the export is
`<stem>.transcript.md` and its notes are `<stem>.notes.md`; export chooses a
stem free of both, a descriptive rename moves the pair together (keeping a
`.transcript` suffix) and rolls the transcript back if its notes file cannot
move, and an unedited tracked notes file is re-rendered so its heading and
transcript link follow notes, a rename, or chapter retitles
([meeting/notes_file.rs](../../src/meeting/notes_file.rs)). The transcript
keeps its own `<!-- hex:notes -->` summary block and footer throughout. A notes
file the user deletes stops being tracked and is never written back, even by a
later regeneration.

Markdown updates share an observed-bytes recheck after the temporary file is
synced. A separate notes file is replaced whole only while its ownership hash
matches; transcript heading/notes merges preserve other sections even in an
edited file, without advancing its ownership hash. A detected editor save
leaves the external bytes and ownership hash untouched and removes the
temporary. This is best-effort protection: the final read and rename are not
a filesystem compare-and-swap. The meeting writer claim is process-local,
not cross-process locking. Deterministic checks inject saves during rendering
and after temporary-file sync:
`notes_file_refresh_preserves_an_editor_save_during_temporary_write`,
`merge_preserves_an_editor_save_during_temporary_write_and_its_ownership`,
`a_save_during_render_preserves_the_external_bytes_and_hash`, and
`a_new_notes_file_does_not_replace_an_editor_save_at_the_selected_path`.
`merge_keeps_user_sections_without_acquiring_their_ownership` covers the
distinct merge policy. These are filesystem fixtures, not a physical-editor
or multi-process proof.

Action items and decisions are gone: other agents read the transcript for
details (MCP). Older manifests still decode: a list summary is joined into one
paragraph, and action items, decisions, and chunk counts are ignored (and
dropped when that manifest is next written). Their Markdown copies keep their
old notes block until regenerated.

Sources: [meeting/notes.rs](../../src/meeting/notes.rs),
[apple_intelligence.rs](../../src/apple_intelligence.rs), and the
FoundationModels bridge [apple_intelligence.swift](../../src/apple_intelligence.swift)
(`GeneratedNotes` title + summary, `GeneratedTitle` title only), weak-linked from
[build.rs](../../build.rs); the recorder loop in `record` in
[meeting.rs](../../src/meeting.rs). Checks in `meeting::notes::tests` (fake
model): `a_short_transcript_is_sent_whole_in_one_call`,
`prompts_keep_the_transcripts_language`,
`long_meetings_are_excerpted_from_the_opening_middle_and_ending`,
`context_overflow_halves_the_excerpt_once_and_failures_stop`,
`vocabulary_terms_lead_the_notes_prompt_and_share_its_budget`,
`titles_are_requested_after_the_opening_then_once_at_ten_minutes`,
`provisional_titles_use_the_title_prompt_over_the_transcript_so_far`,
`generated_and_provisional_titles_replace_only_default_titles`,
`older_notes_with_points_action_items_and_decisions_still_read`,
`notes_are_inserted_above_the_transcript_and_regenerate_idempotently`, and
`user_edits_outside_the_notes_block_are_preserved`; chapter prompts in
`meeting::chapters::tests`' `chapter_prompts_keep_the_transcripts_language`;
menu text in `meeting_menu_offers_one_action_per_state`. The recorder thread,
manifest write, and menu/pane refresh during a real recording are unexercised.

Real model (debug CLI): `hex meeting summarize <file.md> [--excerpt-chars N]`
times the provisional title at the point a recording would ask for it, then the
final title and summary, without saving; `hex meeting summarize <id>` writes
them like Regenerate.

Observed (2026-10-15, Mac Studio M2 Max, macOS 27.0.1, context 8,192 tokens,
debug build) on a synthetic 50-minute, 7,700-word transcript (206 turns,
46,000 chars):

```ts
Provisional title at 01:41 (261 words, 101 s of speech)  0.7 s (1.0 s first call)
Final title + summary, one call, 11,151-char excerpt     3.4–3.5 s (3 runs)
  └── budget 9,000 -> 2.6–3.4 s; 18,000 -> 5.7 s
Before: map-reduce over 8 chunks, 9 calls, 51-minute call  96 s
```

### Live Chapters (Labs)

A [Labs](labs.md) toggle, off by default: Live chapters
(`labs.live_chapters`, read when a recording starts). Off, nothing below starts, and meetings behave as without it.

```ts
Recording starts, toggle on                           // meetings.chapters.live
  -> meeting-chapters thread, utility QoS; checks the rolling transcript every 5 s
     (nothing read while Apple Intelligence is unavailable or titles are off)
  -> ≥ 3 min of new meeting time and ≥ 40 new words -> waits (≤30 s) for dictation
  -> ONE call over only the new lines (≤3,600 chars, newest kept, "[…]" before)
     ├── Prompt: vocabulary terms (≤30, vocabulary experiment) -> new lines ->
     │   "Current chapter: X"
     └── Answer: a 2–5 word name, one line, and "same topic or not"
  -> Rust decides, not the model's flag alone
     ├── First name -> chapter 1 at 00:00
     ├── Name sharing > half its words with this chapter's last 3 names, or any
     │   word when the model says "same" -> stays (clears a pending departure)
     ├── Otherwise a departure; it opens a chapter, dated at its window's first
     │   line, only when the next pass departs too and the current chapter has
     │   lasted ≥ 90 s. A second departure naming yet another topic waits for
     │   its own confirmation
     └── Refused passage -> counted as read; failure -> retry after 1, 2 … 5 min
  -> Recorder stores chapters in the manifest -> title, menu bar, pane
Stop
  -> A departure still waiting for its second pass opens (≥ 90 s rule applies)
  -> A pass finishing after Stop is discarded
After final publication, inside the notes thread       // meetings.chapters.refine
  -> One call per boundary, all within 30 s: lines (not merged turns) within
     3 min of the live boundary, "Chapter before/after: name (line)"
  -> Model lists the L numbers about the chapter after; Rust moves the boundary
     to the split that disagrees with the fewest labels, only if the labels
     cover at least half the lines after the live boundary and the new start
     stays after the previous chapter's
  -> chapters_refined = true; a failed call keeps its boundary
  -> Each call first waits (≤30 s) for dictation; a stop or quit ends the pass
     with nothing saved, so the next notes run redoes it
Copy section (pane, per chapter; menu bar "Copy Section" while recording;
`hex meetings show --chapter N`)
  -> "## <name>\n\n<line>\n\n" + the transcript lines that start inside the
     chapter, joined into turns only within it (one shared function)
```

Titles: with Live chapters on, the manifest records `title_source` (`default`,
`call`, `calendar`, `user`); off, it is written only to a manifest that already
has it or has chapters. Unless it is `user`, the shown title is the base title
plus up to three of the longest chapters in meeting order, once there are two:
"Team sync: image storage, motion lint, chat app name" (≤100 chars; a name that
would pass that is left out). While recording, the last chapter runs until now.
A title the user typed, including a rename while recording or transcribing, is
never extended. Manifests without the field read as `user` when their title is
not the default. A boundary pass that changes the title also renames the
exported Markdown with Export › Descriptive meeting file names on, under the
same date and time prefix and collision rules as notes.

Read surfaces: `hex meetings chapters <id> [--json]`, `hex meetings show <id>
--chapter N`, a `## Chapters` list in `show`, `chapters` in `show --json`
(JSON stays version 1), and MCP `get_chapters`.

Sources: [meeting/chapters.rs](../../src/meeting/chapters.rs) (worker, decisions,
boundary pass, title), `GeneratedChapter` / `GeneratedChapterLines` in
[apple_intelligence.swift](../../src/apple_intelligence.swift), the record loop
and `TitleSource` in [meeting.rs](../../src/meeting.rs). Checks in
`meeting::chapters::tests` (fake model): pass plan and back-off, first chapter,
two-passes-away, minimum length, name overlap and the model's flag, refusals,
prompt order, pass window, confirming on another topic, Stop opening a waiting
departure, the boundary pass (one call per boundary, unsupported answers kept,
partial failures, a stopped pass saving nothing), title building and the
recording title, section Markdown, and the worker;
`meeting::tests::chapters_extend_every_title_but_one_the_user_typed`;
`copy_section_matches_the_menu_bar_and_the_cli` (macOS host: pane, menu bar,
and CLI give the same section when one speaker's turn crosses a boundary);
`copy_section_copies_one_chapter` (Linux-only Rune tests). The menu bar
submenu, the recorder writing chapters during a real recording, and the
`meetings-chapters` scene on a Mac screen are unexercised.

Real model (debug CLI): `hex meeting chapters <file.md>` runs the live passes
as a recording would, then the boundary pass, without saving.

Observed (2026-10-23, Mac mini, debug build) on a synthetic 15-minute, three
topic transcript (true changes at 05:32 and 11:02), 5 runs: passes 1.0–2.4 s;
boundary pass 1.8–3.4 s (2–3 calls, ~1,500 prompt chars each). All runs found
all three topics; 2 of 5 added a spurious "cdn cache headers" chapter at 03:42.
The second change landed at 11:02 in 3 runs and one line late (11:24) in 2; the
first at 05:32 in 2 runs and stayed at the live 06:38 in 3. The model's
same-topic flag was close to random ("same" for unrelated names, "new" for the
current one), which is why Rust's name overlap decides.

### Speaker Names

Implemented on macOS behind Labs › Speaker names
(`labs.meeting_speaker_names`, off by default): while a Slack huddle in
Slack's desktop app records, a reader notes who Slack marks as speaking, and
a remote line said while one person held the floor takes that person's name,
in the in-call transcript and the final one
([Working out names](#working-out-names)).
With the lab off, in any other call app or a browser, and on Windows and
Linux, nothing writes a `speaker` or a `speakers` table: every remote line
is `Them` and every saved file, prompt, and JSON response is what it was
before. Not implemented: an adapter for any other call app, the pane's
corrections, any voice model.

```ts
manifest.json -> speakers?: [{ id, name, from }]     // omitted when empty
├── id: per meeting, short and opaque ("s1", "s2"); a call app's own user id
│   is never an id and never reaches the disk
├── name: the display name, cleaned (below)
└── from: "call_app" | "calendar" | "user"
transcript.ndjson, transcript.rolling.ndjson -> speaker?: "s1"
└── An id in that table; omitted when Hex is not sure. The schema versions
    stay 1: both fields are additive
What a line is called -> one rule (src/meeting/speakers.rs, Labels::of)
├── A remote line whose speaker the table knows -> the name
├── Otherwise exactly as before: You, Them, or Speaker where an imported
│   file's one track already said Speaker
├── A microphone line is always You, whatever its speaker field says
├── An id the table does not know -> the track's label
└── A saved speaker that is not an id Hex could have minted (`s` and a
    number), or a table row whose id, name or origin does not parse -> read
    as absent; the line is called by its track and the meeting still opens
Turns -> adjacent lines join only on the same track and the same speaker; a
         named line never merges into an unnamed one
Readers that show the name
├── Exported Markdown, Copy transcript, Copy section, the folder's own
│   transcript.md
├── Notes prompt lines "[mm:ss] Priya Nair: …"
├── hex meetings show (Markdown; --json meeting.speakers and
│   entries[].speaker; --srt and --vtt cues), list --json (meeting.speakers)
├── MCP: get_transcript turns, search_transcripts speakers and context
│   lines, list_meetings participants "You, Them, Priya Nair (Zoom)"
└── Meetings pane turns (a name is shown as is, never translated)
Readers that stay You / Them
├── Chapter prompts: where a topic changes does not depend on who speaks,
│   so no name goes to that model
├── The provisional-title prompt and the recording capsule: they read the
│   tracks, not the table
└── get_transcript's speaker filter (you | them | all)
Names are untrusted: other people choose them, and models and agents read them
├── A name exists in the code only as a cleaned value (SpeakerName), made
│   from call-app text or from a manifest the same way:
│   one line, single spaces, no control characters, zero-width spaces,
│   direction overrides or Unicode tags, none of * ` [ ] < > \, 64 characters
├── Refused: nothing left, or You / Them / Speaker / Notes in any case, so
│   nobody on a call can make their words read as You. The line stays Them
└── Never logged: a table prints its ids and origins, not its names
Debug Markdown parser (hex meeting summarize|chapters <path>) -> any turn
    heading is a turn; You is the microphone, a name or Speaker is remote
```

Checks: `an_old_manifest_and_transcript_round_trip_byte_for_byte`,
`speakers_are_saved_as_a_table_and_an_id_on_each_named_line`,
`a_hostile_name_comes_out_clean`,
`a_name_can_never_be_one_of_hexs_own_labels_or_nothing`,
`a_table_read_from_disk_is_cleaned_like_one_built_here`,
`a_saved_line_whose_speaker_is_not_an_id_reads_as_unnamed`,
`printing_a_table_for_a_log_never_prints_a_name`,
`a_line_is_called_by_its_speakers_name_or_else_what_it_always_was`,
`a_turn_splits_where_the_speaker_changes`,
`markdown_shows_the_name_in_the_export_a_section_and_the_folders_own_file`,
`the_notes_prompt_gives_each_line_its_speaker`,
`agents_and_the_cli_read_the_name_in_transcripts_search_and_the_list`,
`a_named_speaker_shows_in_meeting_json_and_subtitles`,
`a_named_speaker_gets_their_own_turn_under_their_name`, and
`meeting_json_contract_snapshot` (unnamed JSON is unchanged). All run on
hand-built tables.

#### Working Out Names

`src/meeting/speakers/`: the evidence a reader saves, a calibration, the
resolver, the step that turns its answer into the table and ids above, and
on macOS the reader, its adapter for Slack huddles, and the wiring that runs
them beside a recording and names its transcripts, all behind Labs › Speaker
names. Does not exist: an adapter for any other call app (each is written
against a live read of that app), the pane's corrections (a correction line
is read and obeyed, and nothing writes one), any voice model.

```ts
When it runs (macOS, Labs › Speaker names on; off, none of it starts)
├── A recording starts -> one "meeting-speakers" thread beside it when its
│   call app is one Hex has an adapter for. A recording that names no call
│   app (started by hand) -> the thread checks every 5 s for such an app
│   holding the microphone. Any other call app, or a browser -> no thread
├── The thread shares nothing with audio capture: a slow or hung look costs
│   that look (4,000 nodes, 80 deep, 0.4 s at most), never a packet
├── Needs the Accessibility permission dictation context uses; without it
│   every look is empty. Slack is asked for its web accessibility tree once
│   each time it is found running; nothing else is written to it, and it is
│   never clicked, focused, raised or typed into
├── Times are the transcript's: both count from the recording's first
│   audio, and no look is made before it
├── Recording stops, or the lab is turned off -> the thread ends at its next
│   wait and is joined before the final transcript is worked out
├── In-call transcript -> each time it is written, the whole transcript so
│   far is named again from the file so far, and the table goes to
│   manifest.json when it changed
├── Final transcript (wherever one is made: after Stop, when a stranded
│   meeting is finished, when a meeting is transcribed again) -> named the
│   same way from the whole file, with the lab on and a
│   speakers.ndjson in the folder; otherwise unnamed and the table emptied
├── Ids hold for the meeting: s1 is whoever was first given it, however
│   often names are worked out, and an id is never handed to someone else.
│   A reader that catches the table and the lines between their two writes
│   sees Them, never another person's name
├── Early in a call -> names start with the first remote line, on the
│   assumed timing below, until the user's own tile has lit 5 times. A line
│   can change its name as more is seen, in the in-call transcript; the
│   final pass decides
└── Word times -> a line keeps its start and end, not its words', so its
    time is shared among its words by their length before the resolver runs
Slack huddles (com.tinyspeck.slackmacgap; a pure function of one snapshot)
├── A person -> an AXCell with the class p-huddle_peer_tile, in the gallery
│   or the compact view. Who: the Slack user id that ends the tile's DOM id
│   (in memory only). The user's own tile's id starts
│   huddle-grid-gridcell-self_
├── Name -> the text in the tile's name overlay, else the name in the tile's
│   label ("View Alice's profile"); cleaned like every name
├── Speaking -> a descendant with the class
│   p-huddle_peer_tile__overlay--active_speaker
├── Floor -> the lone remote person marked (even while the user's own tile
│   is also marked, since the microphone is its own track), or the user when
│   only they are marked. Nobody, two or more remote people, or a mark on a
│   tile with no id -> nobody holds it; `local_speaking` still records the
│   user's own tile for calibration
└── Windows with tiles: none -> no call window; one -> the call; two or
    more -> untrusted two_windows
speakers.ndjson (meeting folder, owner-only, to the Trash with the folder)
├── The one record of who spoke. The manifest's table and each line's
│   speaker are rebuilt whole from it and are never edited themselves
├── participant: key ("p1", "p2": opaque, per meeting, never a call app's
│   user id), cleaned name or none, whether they are the user, first seen
├── floor: one look at the call app -> who it marked as speaking, or nobody
│   (plus optional `local_speaking` when the user's own tile is marked
│   independently alongside remote tiles)
├── untrusted: one look that counts as no look -> cut_short | window_hidden
│   | two_windows | failed_health_check
├── correction: the user says these words were this person's, or "not
│   sure", or this person goes by this name here. Rewritten atomically; a
│   later correction replaces the ones it covers
└── Times are ms from the start of the recording. A line this build cannot
    read is skipped and kept
Calibration (pure) -> the user's own tile against the user's own microphone
├── Fewer than 5 lit stretches -> unproven: names still worked out, on an
│   assumed 0.5 s to come on and 1.5 s to go off
├── 4 in 5 lit stretches have the user's speech under them -> healthy,
│   with the middle lag and a long tail measured on this call
└── Fewer, or 8 turns of 2 s with the tile never lit -> unhealthy: nobody
    is named from what the reader saw
Resolver (pure) -> (remote words' times, evidence, calibration, strictness)
    -> spans of remote speech, each one person's or nobody's, with a reason
├── 1. A correction stands, whatever else is true
├── 2. An unhealthy call names nobody
├── 3. One remote person on the whole call -> every remote word is theirs
├── 4. Otherwise the floor decides. Looks become stretches (held, lingering,
│      coming on, passing over, nobody, unknown), moved back by the lag; two
│      looks more than 0.75 s apart leave the time between them unknown
│   ├── as seen: each word takes the holder at its own moment
│   ├── steady window (default): a span between pauses of 0.3 s is one
│   │   person's when they alone show across it; where the floor changes
│   │   inside continuous speech the words within 0.75 s go unnamed, and so
│   │   do words under a mark that is only lingering
│   └── whole segment: a stretch between pauses of 0.6 s (10 s at most) is
│       named whole when one person holds 4 words in 5, else not at all
└── 5. Everything else is nobody's (Them), with why: no evidence, untrusted
       look, nobody held the floor, the user held it, floor changed, mixed
Lines -> a remote line takes a speaker only when everything it overlaps was
    said by one person the call app showed, with a usable name; ids s1, s2
    in the order people first speak; a name the user gave is from "user"
Reader (macOS only: it reads accessibility::tree snapshots) -> speakers.ndjson
├── Adapter, one per call app (pure) -> a snapshot of the app's windows ->
│   active { roster, floor, local_speaking } | no call window |
│   untrusted(reason). Found by
│   canonical bundle id or by the call page's host. Listed: Slack's
│   desktop app; no page host yet
├── Before any adapter is asked: a snapshot a budget cut short -> untrusted
│   cut_short; an app with no window -> no call window
├── Poll state (pure) -> one look in, the lines it adds out
│   ├── The app's own id for a person never leaves memory: each gets the
│   │   next key (p1, p2) when first seen, after any the meeting holds
│   ├── participant: when first seen, and again when the app shows them
│   │   differently (cleaned name, whether they are the user). Two tiles
│   │   of one person are one person
│   ├── floor: every look at a call read whole -> the one marked, or nobody
│   ├── untrusted: the adapter's reason, or cut_short
│   └── Nothing for no call window, or for a mark on someone never shown
├── Loop -> a look every 0.5 s on the recording's clock, stamped when it
│   starts; a look that overran -> a 0.25 s rest and one look, not the ones
│   missed; ends with the recording, with nothing read or written after
├── A write that fails -> those lines are lost and counted, and everyone
│   is written again at their next look
└── Logs -> what a look came to when that changes (debug), one warning for
    a run of failed writes, counts at the end. Never a name or an app id
```

When the app shows someone differently the reader writes a second
participant line, and the latest line with a usable name is who they are, so
a name that arrives after the tile does is still used.

A call is judged by the user's own tile against the user's own microphone,
so a user who talks with their Slack microphone muted (dictating during a
huddle, say) for 8 stretches of 2 s with the tile never lit makes the call
unhealthy, and nobody on it is named.

Not observed: a huddle window that is hidden or minimised (the Slack adapter
never reports `window_hidden`; a window with no tiles in its tree reads as
no call window, and the time it covers as no evidence), and a huddle too
large for one look's budget (a look cut short names nobody).

The accepted limit: a call app marks one speaker at a time, so words said
over the person holding the floor take that person's name, at every
strictness. A reply within half a second of someone stopping can too.

Measured (research simulation, not this code and not a live call):
`measurements-indicator-sim.md` ran this kind of rule over word timings from
16 recorded in-room meetings with a modelled call app. Where one person
talks at a time, its steady-window rule named 90.5% of words right and 0.1%
wrong; on words spoken over someone else it was wrong on 27.2%. Over all
words its rules ranged from 79.8% right / 11.9% wrong (as seen) to 61.3% /
4.5% (whole segments). `measurements-voice-hybrid.md` added a per-meeting
voice check on real audio: 85.1% right / 10.3% wrong against 80.8% / 8.5%,
with 95.6% of its wrong names on overlapped words, so no voice model is
planned here. The resolver's own constants have not been run against that
corpus, and nothing has been measured on a real call: no accuracy figure
exists for a Slack huddle.

Checks: `people_taking_turns_are_each_named_for_every_word`,
`a_change_of_floor_in_a_pause_keeps_the_words_on_both_sides`,
`a_change_of_floor_inside_continuous_speech_leaves_the_words_beside_it_unnamed`,
`words_said_over_the_person_holding_the_floor_take_that_persons_name` (the
limit, as a test), `a_reply_under_a_lingering_mark_is_not_named_unless_read_as_seen`,
`looks_that_could_not_be_trusted_count_as_no_look`,
`a_reader_watching_the_wrong_tile_names_nobody`, and four properties over
random calls: `with_no_evidence_nobody_is_named`,
`taking_evidence_away_never_adds_a_name` (at the reader's pace of a look
every half second), `an_unhealthy_calibration_names_nobody`,
`a_correction_always_wins`. The call app in them is a port of the
simulation's model, not a real one. File handling:
`the_file_is_readable_by_its_owner_only_before_and_after_a_correction`,
`a_line_cut_short_by_a_crash_spoils_only_itself`,
`a_line_from_a_newer_build_is_skipped_and_survives_a_correction`.

Reader checks (macOS; an invented call app read from hand-written snapshots,
a clock that moves only when waited on, no real app):
`people_are_written_once_under_keys_in_the_order_they_are_first_seen`,
`someone_the_app_comes_to_show_differently_is_written_again_under_their_key`,
`the_floor_is_written_at_every_look_as_it_passes_from_one_to_another`,
`a_snapshot_cut_short_is_an_untrusted_look_and_names_nobody_new`,
`two_call_windows_are_an_untrusted_look`,
`a_hidden_call_window_is_an_untrusted_look_for_as_long_as_it_is_hidden`,
`the_file_holds_keys_and_names_and_never_an_app_id` (the real file),
`the_log_holds_counts_and_reasons_and_never_a_name_or_an_app_id` (everything
logged at every level), `lines_that_were_not_saved_are_counted_and_everyone_is_written_again`,
`a_slow_look_is_followed_by_a_rest_and_one_look_not_by_the_ones_it_missed`,
`stopping_ends_the_reader_with_nothing_read_or_written_afterwards`, and one
property over random looks:
`whatever_an_app_shows_every_key_is_introduced_before_it_is_used_and_no_id_is_written`.
Seam: `a_snapshot_cut_short_is_never_shown_to_an_adapter`,
`an_app_is_read_by_the_adapter_listed_under_its_key`, `no_app_is_listed_twice`.

Slack adapter checks (macOS; hand-written trees in the shape a live read
of Slack's huddle gave, with invented people):
`a_huddle_is_read_as_everyone_on_it_and_the_one_person_speaking`,
`nobody_holds_the_floor_when_nobody_or_several_remote_people_are_marked`,
`the_sole_remote_speaker_holds_the_floor_when_the_user_speaks_too`,
`the_mark_counts_on_either_overlay_and_only_inside_a_tile`,
`someone_who_reconnects_is_still_the_same_person`,
`a_tile_is_told_apart_by_whatever_its_id_gives`,
`a_name_is_the_overlays_text_or_else_the_one_in_the_tiles_label`,
`only_a_grid_cell_with_the_tile_class_is_a_tile`,
`slack_with_no_huddle_on_screen_has_no_call_window`,
`the_huddle_is_read_wherever_its_one_window_is_and_however_deep`,
`two_windows_with_tiles_are_not_believed`,
`slack_is_read_by_this_adapter_under_its_bundle_id`,
`what_the_reader_saves_of_a_huddle_holds_names_and_never_a_slack_id`, and
`someone_written_again_keeps_the_latest_usable_name`.

Naming checks (every OS; evidence and transcripts written by hand):
`a_call_is_named_from_its_first_remote_line_on_the_assumed_timing`,
`once_the_users_own_tile_has_lit_enough_the_call_is_judged_by_it`,
`a_line_said_across_a_change_of_floor_stays_them`,
`a_meeting_with_nothing_seen_names_nobody`,
`the_words_of_a_line_share_its_time_by_their_length`,
`microphone_lines_that_run_on_are_one_stretch_of_talking`,
`nothing_is_named_with_the_lab_off_or_without_evidence`,
`the_final_transcript_and_the_manifests_table_are_named_together`,
`the_final_pass_keeps_the_ids_the_recording_saved`,
`the_in_call_transcript_is_named_as_it_grows_and_its_table_handed_on_when_it_changes`,
and `a_meeting_worked_out_again_keeps_the_ids_it_gave`.

Thread checks (macOS; an invented call app and a hand-built window, no real
app): `the_clock_counts_from_the_first_audio_and_waits_for_it`,
`the_clock_stops_with_the_recording_or_the_lab`,
`only_a_call_app_hex_can_read_gets_a_reader`,
`a_reader_saves_what_it_sees_and_dropping_it_stops_and_joins_it` (the real
thread and the real owner-only file), `an_app_that_is_not_running_reads_as_no_windows`.

No automated check reads a real Slack huddle or records one end to end.

### Agent Access (MCP)

The release CLI also supports `hex meetings list`, `show <id|latest>` (with
`--from`/`--to` offsets or `--chapter N`), `chapters <id>`, and `search <query>`
through this query layer. See the [transcript CLI map](transcript-cli.md)
and [versioned JSON contract](../transcript-cli.md).

```ts
hex mcp [--meetings-dir <path>]                     // meetings.mcp; release builds
├── MCP over stdio; independent of the Meetings opt-in (read-only)
├── Dispatches before process logging, the instance lock, GUI, and permissions
│   └── Safe beside the running app; logs only to stderr (HEX_MCP_LOG)
├── Default folder: Application Support/hex/meetings (hex on older builds)
│   └── --meetings-dir -> any mirrored copy (rsync of that folder)
├── A copy named hex-meetings-mcp -> always `hex mcp` with the same flags
│   (no subcommand never falls back to listening)
└── Tools (all readOnlyHint)
    ├── list_meetings(since?, until?, query?, limit?, include_in_progress?)
    │   └── id · title (generated when present) · ISO start · mm:ss · status ·
    │       transcript kind · participants "You, Them (<app>)" · notes yes/no
    ├── search_transcripts(query, since?, until?, meeting_id?, limit?, fuzzy?)
    │   └── per-meeting counts + ranked passages: id, title, speaker,
    │       mm:ss @ ISO time, snippet with **matches**, before/after lines
    ├── get_transcript(meeting_id, start?, end?, speaker?, max_chars?, cursor?)
    │   ├── merged You/Them turns "[mm:ss · HH:MM:SS] Them: …" + next_cursor
    │   └── start/end, or the same as from/to (own schema fields; not both):
    │       entries overlapping the range; a start not before the end (an
    │       omitted start is 0) or past the meeting's end is an error
    ├── get_meeting_notes(meeting_id)
    │   └── stored title + two-sentence summary + "read the transcript for
    │       details, decisions, and action items", or an explicit
    │       "No Apple Intelligence notes are stored" + get_transcript hint
    └── get_chapters(meeting_id)                      // Labs
        └── "N. mm:ss–mm:ss · name" + line each, whether boundaries were
            corrected, a get_transcript start/end hint; or "No chapters are
            stored" ("No chapters yet" while recording); never generates any
Resources: hex-meeting://<id> -> Markdown (metadata, notes, transcript)
```

Read-only and private: the server opens files for reading only, never writes,
repairs, or recovers anything in the meetings folder (unlike `meeting::list`,
which persists recovered statuses), creates no index or cache on disk, runs no
model, and makes no network request. It never reads the exported Markdown in
`~/Documents`, so SSH sessions need no Documents access. Transcripts leave the
Mac only through whatever transport the MCP client uses (stdio, or SSH).

Concurrency: a recorder holds `active.lock`; the server probes it with a
read-only, non-blocking shared `flock` and releases it immediately. Held ->
`recording (in progress)` with the rolling transcript (echo-filtered), labeled
provisional. Not held ->
the app's recovery rules apply without writing: published `transcript.ndjson`
is final, an unfinished draft is `interrupted`. Stale lock files from finished
recordings read as not held. A mirror cannot see the Pro's lock, so a meeting
still recording there appears `interrupted` with its rolling transcript so far. Unreadable
manifests are listed as skipped folders; unreadable NDJSON lines are skipped and
counted; an unterminated last line is treated as a write in progress.

Search: in-memory, rebuilt per meeting when its files' sizes or times change.
Passages are same-speaker runs of up to 60 words (3 s turn gap) plus one per
stored notes block. Text is NFKD-folded (case and diacritics), tokenized, and
lightly stemmed (`scheduled`/`scheduling` -> `schedul`). BM25 (k1 1.2, b 0.75)
over expanded terms: exact 1.0, prefix 0.5, edit distance 1 (2 from 8 letters)
0.35, Soundex 0.2 for 3-5 letter words (`Dacks` -> `Dax`); partial-term
coverage weighted the same way, and adjacent-term bonuses. Passages matching
every term exactly rank above all others. Edit and Soundex fallbacks apply only
to a term with fewer than three exact passages, and skip words in more than
0.5% of the passages searched (at least five) unless the term has no exact hit
and the word is exactly one edit away. This keeps `made`, `blog`, `Bob`, and
`believe` out of a `media`/`blob` search once those words appear exactly in
three passages, while a typo of a rare word still finds it. A term's match in a
passage is its exact stem when present, then the best score, kind, and
alphabetically first stem, so ties are deterministic. `"Quoted words"` are
required exact (stemmed) phrases; `fuzzy: false` keeps only exact stems.
`hex history --search` shares this ranker, counting an entry's raw and final
text as one document.

Semantic search is not shipped. On-device candidates are Apple NaturalLanguage
`NLContextualEmbedding` (asset download, macOS 14+) or the older static
`NLEmbedding` sentence model, through a Swift bridge like `apple_speech`, with a
cache under `~/Library/Caches/hex/meeting-index` keyed by meeting
fingerprints. Full-text with stemming and fuzzy matching answered the real
queries below; embeddings wait until a query fails for lack of paraphrase.

Sources: [meeting/query.rs](../../src/meeting/query.rs) (`meeting::query`,
queries and rendering) and [meeting/mcp.rs](../../src/meeting/mcp.rs) (`rmcp`
3.5 adapter); `run_mcp` in [main.rs](../../src/main.rs). Checks (synthetic
fixtures in `tests/fixtures/meetings` and `tests/fixtures/meetings-ranking`):
`meeting::query::tests::*` (listing and skipped folders, filters, misspelling
tolerance and ranking, stemming, accents, required phrases, context, drafts,
cursor paging, notes, held lock, `queries_never_write_to_the_meetings_folder`,
time and strict offset parsing, offset ranges on final, rolling, and
in-progress transcripts (including the "so far" error),
`exact_stems_outrank_loose_matches_to_common_words`,
`passages_matching_every_term_exactly_rank_first`,
`an_all_exact_passage_outranks_a_higher_scoring_partial_one`,
`a_term_found_in_fewer_passages_still_reaches_its_neighbours`,
`a_misspelled_rare_word_still_finds_its_passage`, and
`spelling_fallbacks_need_rare_terms_and_uncommon_candidates`) and
`tests/meetings_mcp.rs` (initialize with protocol 2025-06-18, tools/list with
schemas (including `from`/`to`) and read-only annotations, tools/call including
`from`/`to` ranges beside null `start`/`end` and their errors, resources/read,
stdout carries only JSON-RPC, no Application Support state created).

Observed (2026-10-23, Mac Studio, debug build, live meetings folder, read-only):
`hex meetings search "images database blob storage media"` dropped from 315 to
140 matching passages, with no fuzzy-only hit in the top 25 (before: four,
through `blog`, `blow`, `believe`, `made`, and `motto`); the top hit remains the
in-progress meeting's 115:02 passage, and 6 of the top 10 fall in its
113:03–120:43 storage discussion. `show <id> --from 113:03 --to 120:43` returned
that section's 168 rolling entries as Markdown and JSON.

Observed (2026-10-15, Mac Studio, release build, read-only copy of the Pro's 8
meetings without WAVs): first launch of a freshly signed binary 440 ms to
`initialize` (Gatekeeper), then 8 ms; `list_meetings` 4-7 ms cold; searches
0.5-1.2 ms; a 51-minute `get_transcript` 0.5 ms; `resources/read` 0.6 ms.

#### Another Mac's Meetings (Mirror)

```ts
Don't: MCP client config runs `ssh pro hex mcp`         // one SSH per client
  -> 41 OpenCode instances = 41 SSH sessions -> the Pro's sshd reset connections

Do: one periodic pull, then local servers               // meetings.mcp.mirror
scripts/sync-meetings-mirror.sh (LaunchAgent template, every 120 s,
  ProcessType Background, Nice 10, LowPriorityIO)
├── ONE rsync over ssh (BatchMode, ConnectTimeout 5, --timeout 60)
│   pro:Library/Application Support/hex/meetings/
│   -> ~/Library/Caches/hex-meetings-mirror/ (0700)
├── Skips *.wav, *.lock, *.tmp; --delay-updates (files land together at the
│   end); --delete-delay (meetings trashed on the Pro disappear)
└── Pro asleep / unreachable -> exit 0 silently; next run retries
Each MCP client -> local `hex mcp --meetings-dir <mirror>` (no SSH, no lock)
└── No lock in the mirror -> a meeting still recording on the Pro reads as
    `interrupted` with its rolling transcript so far; final once published
```

Template: [hex-meetings-mirror.plist](../../scripts/launchd/hex-meetings-mirror.plist)
(placeholders for the checkout and home; not installed automatically).

Observed (2026-10-15, Studio pulling from the Pro): one sync 0.44 s, 8 meetings,
1.0 MB, no WAVs or locks; unreachable host exits 0 at once, unanswered address
exits 0 after the 5 s connect timeout. `hex-meetings-mcp --meetings-dir` (release
build in `~/.local/bin`) over stdio: first launch of the new binary 378 ms to
`initialize` (Gatekeeper), then 7 ms; `list_meetings` 3.5–11 ms cold, 0.5 ms
warm; searches 0.6–1.5 ms; a 48,000-char `get_transcript` 0.6 ms;
`get_meeting_notes` ≤0.3 ms, including an older manifest with action items;
`resources/read` 0.5 ms. 40 parallel instances: all initialized (median 13 ms,
max 22 ms), listed, and exited 0 in 76 ms wall. The LaunchAgent is not loaded,
so ssh-agent access from launchd is unverified.

## Gaps

- End-to-end macOS recordings (process tap, rolling transcript, final
  publication, and Apple Intelligence titles/summaries) have run on real calls
  in daily use (37 recorded meetings, 54.7 h as of 2026-11-25), including
  `hex meetings show <id> --md` mid-call. Windows and Linux still have no
  recorded end-to-end call.
- Display-sleep recovery on the process tap and a denied System Audio
  Recording prompt remain unverified in a live call. TCC status comes from
  the private `TCCAccessPreflight`; a denied tap would otherwise record
  silence. The 15 s system digital-silence watchdog now refreshes Core Audio
  taps in place (and reopens other backends without retry sleep), but has not
  yet been re-measured on a live call app.
- Microphone and system audio run on separate device clocks aligned by
  arrival time; drift below the 1 s gap threshold is uncorrected and echo
  thresholds were tuned on ScreenCaptureKit's shared clock.
- In-call text trails speech by one chunk plus its settling (seconds, see the
  replay numbers); nothing shows a partial sentence before then. A track that
  falls more than 120 s behind skips audio until Stop rebuilds it.
- The recording capsule's Copy agent prompt / Copy transcript are unverified
  on a real Mac screen; Copy transcript can trail the live transcript by up
  to a second while recording.
- The Meetings pane and five capsule states (recording rest and open,
  auto-started, call-ended, and ready) are verified by Rune goldens rendered
  offscreen on Linux, not on a Mac screen; the offer, finalizing, and
  calendar-reminder capsules have no golden yet.
- Echo thresholds are tuned on two speaker-mode calls (2026-10-15 and
  2026-10-16), with six hand-labeled local utterances; other rooms, external
  speakers, and Bluetooth are unmeasured. The 2026-10-16 replay audio was lost
  with Studio's temporary directory, so those numbers cannot be re-run. Real
  NSFileManager trashing and the native rename field are unexercised in the app.
- CPU, memory, and latency numbers come from the replay harness, not a
  recording in the app with real capture and hotkey dictations.
- Why the rolling worker stalled for over a minute in earlier replay testing
  is unknown; slow chunks (> 5 s) are now logged.
- The transcript-language rule in the notes and chapter prompts is prompt-level
  only: it has not run on a real Mac against a non-English meeting, so whether
  Apple Intelligence and a given OpenCode model honour it, and how they word a
  title or summary whose script has no spaces or `.`/`!`/`?` sentence ends
  (`clean_title`, `clean_summary`), are unmeasured.
- Live chapters (Labs) have not run in a real recording: the worker,
  manifest writes, title updates, menu bar Copy Section, and the boundary pass
  after publication ran only in unit tests and the debug CLI over one synthetic
  transcript. The thresholds (3 min passes, 90 s minimum, name overlap) are
  tuned on that transcript; the model's same-topic flag is unreliable, and a
  short detour can still become its own chapter. The boundary pass runs only
  when meeting notes run, after publication.
