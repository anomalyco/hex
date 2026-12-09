use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MEETING_REFRESH: Duration = Duration::from_secs(2);

use color_eyre::Result;
use crossterm::event::{self, Event as TerminalEvent, KeyCode};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};

use crate::desktop::events::{
    CommandOutcome, DictationPhase, EventReader, TranscriptPhase, VoiceEvent, VoiceState,
};
use crate::dictation::context::ContextSnapshot;
use crate::meeting::{self, MeetingManifest, MeetingStatus};

#[derive(Clone, Copy, Eq, PartialEq)]
enum View {
    Activity,
    Meetings,
}

enum RecentAction<'a> {
    Command(&'a str, &'a CommandOutcome, &'a str),
    Dictation(&'a DictationPhase, &'a str),
}

pub fn run(path: PathBuf) -> Result<()> {
    let mut terminal = ratatui::init();
    let result = run_loop(&mut terminal, path);
    ratatui::restore();
    result.map_err(Into::into)
}

#[derive(Default)]
struct DashboardMeetings {
    library: Option<meeting::query::Library>,
    scanned_at: Option<Instant>,
    scanned: Vec<Arc<meeting::query::Meeting>>,
    manifests: Vec<MeetingManifest>,
    transcript: Option<((String, usize), String)>,
}

impl DashboardMeetings {
    #[cfg(test)]
    fn with_root(root: impl Into<PathBuf>) -> Self {
        Self {
            library: Some(meeting::query::Library::new(root)),
            ..Self::default()
        }
    }

    fn refresh(&mut self, now: Instant) {
        if self
            .scanned_at
            .is_some_and(|at| now.saturating_duration_since(at) < MEETING_REFRESH)
        {
            return;
        }
        self.scanned_at = Some(now);
        let library = match &self.library {
            Some(library) => library,
            None => {
                let Ok(root) = meeting::root() else {
                    return;
                };
                self.library.insert(meeting::query::Library::new(root))
            }
        };
        let Ok(scan) = library.scan() else {
            return;
        };
        self.manifests = scan
            .meetings
            .iter()
            .map(|item| MeetingManifest {
                status: item.status,
                ..item.manifest.clone()
            })
            .collect();
        self.scanned = scan.meetings;
    }

    fn transcript_for(&mut self, selected: usize) -> &str {
        let Some(chosen) = self.scanned.get(selected) else {
            return "No transcript available";
        };
        let key = (chosen.id.clone(), Arc::as_ptr(chosen) as usize);
        if self
            .transcript
            .as_ref()
            .is_none_or(|(cached, _)| *cached != key)
        {
            let text = self
                .library
                .as_ref()
                .and_then(|lib| render_transcript(lib.root(), chosen))
                .unwrap_or_else(|| "No transcript available".into());
            self.transcript = Some((key, text));
        }
        self.transcript
            .as_ref()
            .map_or("No transcript available", |(_, text)| text.as_str())
    }
}

fn render_transcript(root: &Path, item: &meeting::query::Meeting) -> Option<String> {
    let md_path = root.join(&item.id).join("transcript.md");
    if item.source == meeting::query::TranscriptSource::Final
        && let Ok(markdown) = std::fs::read_to_string(md_path)
    {
        return Some(markdown);
    }
    let mut out = format!("# {}\n\n", item.manifest.title);
    out.push_str(&meeting::transcript_markdown(&item.manifest, &item.entries));
    Some(out)
}

fn run_loop(terminal: &mut ratatui::DefaultTerminal, path: PathBuf) -> io::Result<()> {
    let mut view = View::Activity;
    let mut selected_meeting = 0;
    let mut events = EventReader::open(&path);
    let mut meetings = DashboardMeetings::default();
    loop {
        events.refresh()?;
        if view == View::Meetings {
            meetings.refresh(Instant::now());
        }
        let count = meetings.manifests.len();
        selected_meeting = selected_meeting.min(count.saturating_sub(1));
        let transcript = if view == View::Meetings {
            meetings.transcript_for(selected_meeting).to_owned()
        } else {
            String::new()
        };
        let manifests = &meetings.manifests;
        terminal.draw(|frame| {
            draw(
                frame,
                events.events(),
                events.current_context().cloned().flatten(),
                view,
                &path,
                manifests,
                selected_meeting,
                &transcript,
            )
        })?;
        if event::poll(Duration::from_millis(100))?
            && let TerminalEvent::Key(key) = event::read()?
        {
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Char('1') => view = View::Activity,
                KeyCode::Char('2') => view = View::Meetings,
                KeyCode::Down | KeyCode::Char('j') if view == View::Meetings => {
                    selected_meeting = (selected_meeting + 1).min(count.saturating_sub(1));
                }
                KeyCode::Up | KeyCode::Char('k') if view == View::Meetings => {
                    selected_meeting = selected_meeting.saturating_sub(1);
                }
                KeyCode::Tab => {
                    view = match view {
                        View::Activity => View::Meetings,
                        View::Meetings => View::Activity,
                    }
                }
                _ => {}
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(
    frame: &mut ratatui::Frame,
    events: &VecDeque<VoiceEvent>,
    application: Option<String>,
    view: View,
    path: &Path,
    meetings: &[MeetingManifest],
    selected_meeting: usize,
    transcript: &str,
) {
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(6),
            Constraint::Length(5),
            Constraint::Min(8),
            Constraint::Length(1),
        ])
        .split(frame.area());
    let state = events.iter().rev().find_map(|event| match event {
        VoiceEvent::State { state, device, .. } => Some((*state, device.as_str())),
        _ => None,
    });
    let (state, device) = state.unwrap_or((VoiceState::Stopping, "waiting for listener"));
    let (state_label, state_color) = match state {
        VoiceState::Sleeping => ("SLEEPING", Color::Blue),
        VoiceState::Listening => ("LISTENING", Color::Green),
        VoiceState::Dictating => ("DICTATING", Color::Magenta),
        VoiceState::Transcribing => ("TRANSCRIBING", Color::Cyan),
        VoiceState::Stopping => ("OFFLINE", Color::DarkGray),
    };
    let latest = events.iter().rev().find_map(|event| match event {
        VoiceEvent::Transcript {
            phase,
            latency_ms,
            text,
            ..
        } => Some((*phase, *latency_ms, text.as_str())),
        _ => None,
    });
    let latest_action = events.iter().rev().find_map(|event| match event {
        VoiceEvent::Command {
            command,
            outcome,
            context,
            ..
        } => Some(RecentAction::Command(
            command.as_deref().unwrap_or("no match"),
            outcome,
            context,
        )),
        VoiceEvent::Dictation { phase, text, .. } => Some(RecentAction::Dictation(phase, text)),
        _ => None,
    });
    let context = ContextSnapshot {
        application,
        ..ContextSnapshot::default()
    };

    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled("● ", Style::default().fg(state_color)),
                Span::styled(
                    state_label,
                    Style::default()
                        .fg(state_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Input  ", Style::default().fg(Color::DarkGray)),
                Span::raw(device),
            ]),
            Line::from(vec![
                Span::styled("Option ", Style::default().fg(Color::DarkGray)),
                Span::raw("hold to dictate, release to transcribe and paste"),
            ]),
            Line::from(vec![
                Span::styled("Context ", Style::default().fg(Color::DarkGray)),
                Span::raw(context.label()),
            ]),
        ])
        .block(Block::default().title(" Voice ").borders(Borders::ALL)),
        areas[0],
    );

    let current_transcript = latest.map_or_else(
        || {
            Line::from(Span::styled(
                "No speech yet",
                Style::default().fg(Color::DarkGray),
            ))
        },
        |(phase, latency, text)| {
            Line::from(vec![
                Span::styled(
                    format!("{}  ", phase_label(phase)),
                    Style::default().fg(phase_color(phase)),
                ),
                Span::raw(text),
                Span::styled(
                    format!("  {latency}ms"),
                    Style::default().fg(Color::DarkGray),
                ),
            ])
        },
    );
    let current_action = match latest_action {
        Some(RecentAction::Command(command, outcome, context)) => Line::from(vec![
            Span::styled("command    ", Style::default().fg(Color::DarkGray)),
            Span::styled(command, Style::default().fg(command_color(outcome))),
            Span::styled(
                format!("  {}", outcome_display(outcome).1),
                Style::default().fg(command_color(outcome)),
            ),
            Span::styled(format!("  {context}"), Style::default().fg(Color::DarkGray)),
        ]),
        Some(RecentAction::Dictation(phase, text)) => Line::from(vec![
            Span::styled("dictation  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                dictation_label(phase),
                Style::default().fg(dictation_color(phase)),
            ),
            Span::raw(if text.is_empty() {
                String::new()
            } else {
                format!("  {text}")
            }),
        ]),
        None => Line::from(""),
    };
    frame.render_widget(
        Paragraph::new(vec![current_transcript, current_action])
            .wrap(Wrap { trim: false })
            .block(Block::default().title(" Current ").borders(Borders::ALL)),
        areas[1],
    );

    match view {
        View::Activity => draw_activity(frame, events, areas[2]),
        View::Meetings => draw_meetings(frame, meetings, selected_meeting, transcript, areas[2]),
    }

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("q/esc", Style::default().fg(Color::Cyan)),
            Span::raw(" quit  "),
            Span::styled("1", tab_style(matches!(view, View::Activity))),
            Span::raw(" log  "),
            Span::styled("2", tab_style(matches!(view, View::Meetings))),
            Span::raw(" meetings  "),
            Span::styled(
                path.display().to_string(),
                Style::default().fg(Color::DarkGray),
            ),
        ])),
        areas[3],
    );
}

fn draw_meetings(
    frame: &mut ratatui::Frame,
    meetings: &[MeetingManifest],
    selected: usize,
    transcript: &str,
    area: ratatui::layout::Rect,
) {
    let direction = if area.width >= 90 {
        Direction::Horizontal
    } else {
        Direction::Vertical
    };
    let panes = Layout::default()
        .direction(direction)
        .constraints([Constraint::Percentage(40), Constraint::Percentage(60)])
        .split(area);
    let rows: Vec<_> = meetings
        .iter()
        .enumerate()
        .map(|(index, meeting)| {
            let marker = if index == selected { "›" } else { " " };
            let (status, color) = match meeting.status {
                MeetingStatus::Starting => ("...", Color::Yellow),
                MeetingStatus::Recording => ("REC", Color::Red),
                MeetingStatus::Transcribing => ("ASR", Color::Cyan),
                MeetingStatus::Complete => ("OK ", Color::Green),
                MeetingStatus::Interrupted => ("INT", Color::Yellow),
                MeetingStatus::Failed => ("ERR", Color::Red),
            };
            ListItem::new(Line::from(vec![
                Span::styled(format!("{marker} {status} "), Style::default().fg(color)),
                Span::raw(&meeting.title),
                Span::styled(
                    format!(
                        "  {}",
                        meeting::format_duration(meeting.duration_ms.unwrap_or_default())
                    ),
                    Style::default().fg(Color::DarkGray),
                ),
            ]))
        })
        .collect();
    frame.render_widget(
        List::new(rows).block(Block::default().title(" Meetings ").borders(Borders::ALL)),
        panes[0],
    );

    frame.render_widget(
        Paragraph::new(transcript)
            .wrap(Wrap { trim: false })
            .block(Block::default().title(" Transcript ").borders(Borders::ALL)),
        panes[1],
    );
}

fn draw_activity(
    frame: &mut ratatui::Frame,
    events: &VecDeque<VoiceEvent>,
    area: ratatui::layout::Rect,
) {
    let activity: Vec<ListItem> = events
        .iter()
        .filter_map(|event| match event {
            VoiceEvent::Command {
                heard,
                command,
                outcome,
                context,
                ..
            } => {
                let (symbol, label) = outcome_display(outcome);
                let error = match outcome {
                    CommandOutcome::Failed(error) => format!("  {error}"),
                    _ => String::new(),
                };
                Some(Line::from(vec![
                    Span::styled(
                        format!("{symbol} {label:<12}"),
                        Style::default().fg(command_color(outcome)),
                    ),
                    Span::raw(heard),
                    Span::styled(
                        command
                            .as_deref()
                            .map_or_else(String::new, |id| format!("  {id}")),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!("  [{context}]{error}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]))
            }
            VoiceEvent::Dictation {
                phase,
                text,
                processing,
                ..
            } => {
                let detail = match phase {
                    DictationPhase::Failed(error) => error.as_str(),
                    _ => text.as_str(),
                };
                let processing = processing.as_ref().map_or_else(String::new, |processing| {
                    processing.fallback.as_ref().map_or_else(
                        || format!("  [{} · {} ms]", processing.profile, processing.latency_ms),
                        |error| {
                            format!(
                                "  [{} · {} ms · raw fallback: {}]",
                                processing.profile, processing.latency_ms, error
                            )
                        },
                    )
                });
                Some(Line::from(vec![
                    Span::styled(
                        format!("◆ {:<12}", dictation_label(phase)),
                        Style::default().fg(dictation_color(phase)),
                    ),
                    Span::styled("dictation", Style::default().fg(Color::DarkGray)),
                    Span::raw(if detail.is_empty() {
                        String::new()
                    } else {
                        format!("  {detail}")
                    }),
                    Span::styled(processing, Style::default().fg(Color::DarkGray)),
                ]))
            }
            VoiceEvent::SessionStarted { .. }
            | VoiceEvent::State { .. }
            | VoiceEvent::Transcript { .. }
            | VoiceEvent::Context { .. }
            | VoiceEvent::ApiServerStarted { .. }
            | VoiceEvent::ApiServerStopped { .. }
            | VoiceEvent::ApiAuthFailed { .. } => None,
        })
        .rev()
        .take(area.height.saturating_sub(2) as usize)
        .map(ListItem::new)
        .collect();
    frame.render_widget(
        List::new(activity).block(Block::default().title(" Log ").borders(Borders::ALL)),
        area,
    );
}

fn phase_label(phase: TranscriptPhase) -> &'static str {
    match phase {
        TranscriptPhase::Started => "started",
        TranscriptPhase::Updated => "updated",
        TranscriptPhase::Completed => "completed",
    }
}

fn phase_color(phase: TranscriptPhase) -> Color {
    match phase {
        TranscriptPhase::Started => Color::Cyan,
        TranscriptPhase::Updated => Color::Yellow,
        TranscriptPhase::Completed => Color::Green,
    }
}

fn outcome_display(outcome: &CommandOutcome) -> (&'static str, &'static str) {
    match outcome {
        CommandOutcome::Ignored => ("○", "ignored"),
        CommandOutcome::Woke => ("↑", "woke"),
        CommandOutcome::Slept => ("↓", "slept"),
        CommandOutcome::Submitted => ("…", "submitted"),
        CommandOutcome::Executed => ("✓", "executed"),
        CommandOutcome::Failed(_) => ("!", "failed"),
    }
}

fn command_color(outcome: &CommandOutcome) -> Color {
    match outcome {
        CommandOutcome::Executed | CommandOutcome::Woke | CommandOutcome::Slept => Color::Green,
        CommandOutcome::Submitted => Color::Cyan,
        CommandOutcome::Failed(_) => Color::Red,
        CommandOutcome::Ignored => Color::DarkGray,
    }
}

fn dictation_label(phase: &DictationPhase) -> &'static str {
    match phase {
        DictationPhase::Started => "recording",
        DictationPhase::Discarded => "discarded",
        DictationPhase::Cancelled => "cancelled",
        DictationPhase::Transcribing => "transcribing",
        DictationPhase::Pasted => "paste sent",
        DictationPhase::Copied => "copied",
        DictationPhase::Printed => "printed",
        DictationPhase::Edited => "edited",
        DictationPhase::VoiceAction => "voice action",
        DictationPhase::Logged => "logged",
        DictationPhase::Repasted => "repasted",
        DictationPhase::MeetingPasted => "meeting pasted",
        DictationPhase::Failed(_) => "failed",
    }
}

fn dictation_color(phase: &DictationPhase) -> Color {
    match phase {
        DictationPhase::Started => Color::Magenta,
        DictationPhase::Transcribing => Color::Cyan,
        DictationPhase::Pasted
        | DictationPhase::Copied
        | DictationPhase::Printed
        | DictationPhase::Edited
        | DictationPhase::VoiceAction
        | DictationPhase::Logged
        | DictationPhase::Repasted
        | DictationPhase::MeetingPasted => Color::Green,
        DictationPhase::Discarded => Color::DarkGray,
        DictationPhase::Cancelled => Color::Yellow,
        DictationPhase::Failed(_) => Color::Red,
    }
}

fn tab_style(active: bool) -> Style {
    if active {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Cyan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_meetings_caches_library_on_two_second_cadence() {
        let dir = std::env::temp_dir().join(format!(
            "hex-dashboard-cache-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/meetings/1790000500000-1002");
        let first = dir.join("1790000500000-1002");
        std::fs::create_dir_all(&first).unwrap();
        for name in ["manifest.json", "transcript.ndjson", "transcript.md"] {
            if fixture.join(name).exists() {
                std::fs::copy(fixture.join(name), first.join(name)).unwrap();
            }
        }

        let mut cache = DashboardMeetings::with_root(&dir);
        let t0 = Instant::now();
        cache.refresh(t0);
        assert_eq!(cache.manifests.len(), 1);
        assert!(cache.transcript_for(0).contains("Roadmap review"));

        // Add a second meeting folder; within 2 s cadence it does not rescan.
        let second = dir.join("1790000600000-1009");
        std::fs::create_dir_all(&second).unwrap();
        let manifest = std::fs::read_to_string(first.join("manifest.json"))
            .unwrap()
            .replace("1790000500000-1002", "1790000600000-1009")
            .replace("1790000500000", "1790000600000");
        std::fs::write(second.join("manifest.json"), manifest).unwrap();

        cache.refresh(t0 + Duration::from_millis(500));
        assert_eq!(
            cache.manifests.len(),
            1,
            "10 Hz redraws inside 2 s skip rescanning"
        );

        cache.refresh(t0 + MEETING_REFRESH);
        assert_eq!(cache.manifests.len(), 2, "rescans once 2 s cadence elapses");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
