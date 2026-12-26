//! Who said a transcript line, and what a reader sees it called.
//!
//! A meeting keeps a small table of the remote speakers it could name or
//! separate by voice, and a transcript entry may point at one of them.
//! [`Labels::of`] is the one place that turns an entry into the word shown
//! beside its text: the speaker's name or voice cluster (`Speaker 1`, …)
//! when the table knows the entry's speaker, and otherwise `You`, `Them` or
//! `Speaker`, exactly as before speakers existed.
//!
//! Names are untrusted. Other people on a call choose them, and they end up
//! in Markdown, in prompts and in what agents read. So the only way to hold
//! a name is a [`SpeakerName`], which exists only once the text has been
//! cleaned, whether it was typed, seen in a call app or read from disk. It
//! never reaches a log: a [`SpeakerName`] prints without its text.
//!
//! The file formats, the shape of an id and the cleaning are this module's
//! business. Everything else holds a [`SpeakerId`], [`SpeakerName`], or
//! [`VoiceCluster`] and asks [`Labels`].
//!
//! Speakers come from two places: what a call app showed while the meeting
//! recorded (`meetings.speaker_names` on macOS and Windows), and pure-audio
//! voice clustering on `<meeting>/system.wav` (`Labs › Speaker diarization`
//! on macOS, Windows, and Linux) when no call-app adapter already named them.
//! `Labs › Name voices from call apps` runs both and lets a voice cluster
//! whose call-app-named lines agree name the rest of its lines.

use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Deserializer, Serialize};

use super::{MeetingManifest, MeetingSource, TranscriptEntry};

// Naming speakers from what a call app shows, or clustering voices on audio.
//
// The reader and what it reads through are macOS and Windows only: they
// take the snapshot Hex's Accessibility client (macOS) or UI Automation
// reader (Windows) makes, and Linux Hex has no such client yet. The rules
// that name or diarize a transcript from saved evidence and audio are every
// OS's.
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod adapter;
mod calibrate;
mod campplus;
pub(super) mod diarize;
mod evidence;
mod fbank;
mod floor;
mod handoff;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod meet;
mod model;
mod names;
mod naming;
mod prepared;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod reader;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod registry;
mod resolve;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod slack;
mod voiceprints;
mod watch;

pub(super) use naming::{
    LiveCarryover, LiveNames, LiveTable, kick_diarization_model_if_enabled, name_transcript_timed,
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) use watch::SpeakerReader;
pub(super) use watch::floor_transitions;

/// The longest name the table keeps, in characters.
const NAME_CHARS: usize = 64;

/// The characters that give Markdown and markup their structure. A name
/// sits inside `**…**` headings, `<v …>` subtitle tags and prompt lines.
const MARKUP: [char; 7] = ['*', '`', '[', ']', '<', '>', '\\'];

/// The table of a meeting nobody has been named in.
static NOBODY: Speakers = Speakers(Vec::new());

/// A speaker's id inside one meeting: short and opaque (`s1`, `s2`), minted
/// by that meeting's table and meaningless outside it. A call app's own user
/// id is never one: text of any other shape does not read as an id at all.
#[derive(Clone, Eq, Hash, PartialEq, Serialize)]
#[serde(into = "String")]
pub struct SpeakerId(NonZeroU32);

impl SpeakerId {
    pub(super) fn numbered(number: u32) -> Option<Self> {
        NonZeroU32::new(number).map(Self)
    }

    /// Reads an id as it is saved: `s` and a number, written the one way
    /// Hex writes it.
    pub(super) fn parse(saved: &str) -> Option<Self> {
        let id = Self::numbered(saved.strip_prefix('s')?.parse().ok()?)?;
        (id.to_string() == saved).then_some(id)
    }

    /// A saved line's `speaker`. Anything that is not an id Hex could have
    /// minted reads as no speaker, so the line is called by its track and
    /// the transcript still opens.
    pub(super) fn saved<'de, D: Deserializer<'de>>(saved: D) -> Result<Option<Self>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Text(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Saved::deserialize(saved)? {
            Saved::Text(text) => Self::parse(&text),
            Saved::Other(_) => None,
        })
    }
}

impl fmt::Display for SpeakerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "s{}", self.0)
    }
}

impl fmt::Debug for SpeakerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self}")
    }
}

impl From<SpeakerId> for String {
    fn from(id: SpeakerId) -> Self {
        id.to_string()
    }
}

/// An anonymous voice cluster's 1-based number inside one meeting
/// (`Speaker 1`, `Speaker 2`, …), carrying its preformatted English heading
/// so [`Label`] stays `Copy` and borrows `&'a str` without allocating.
#[derive(Clone, Eq, Hash, PartialEq)]
pub struct VoiceCluster {
    number: NonZeroU32,
    heading: Box<str>,
}

impl VoiceCluster {
    pub fn numbered(number: u32) -> Option<Self> {
        NonZeroU32::new(number).map(|n| Self {
            number: n,
            heading: format!("Speaker {n}").into_boxed_str(),
        })
    }

    pub fn number(&self) -> u32 {
        self.number.get()
    }

    pub fn as_str(&self) -> &str {
        &self.heading
    }

    fn parse_heading(saved: &str) -> Option<Self> {
        let trimmed = saved.trim();
        let (prefix, rest) = trimmed.split_once(' ')?;
        if !prefix.eq_ignore_ascii_case("speaker")
            || rest.is_empty()
            || !rest.chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let num: u32 = rest.parse().ok()?;
        let cluster = Self::numbered(num)?;
        (rest == num.to_string()).then_some(cluster)
    }
}

impl fmt::Debug for VoiceCluster {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "VoiceCluster({})", self.number)
    }
}

/// A speaker's display name, cleaned: one line, single spaces, nothing
/// invisible, no [`MARKUP`], at most [`NAME_CHARS`] characters, and never
/// one of Hex's own labels (`You`, `Them`, `Speaker`, `Notes`, or
/// `Speaker <digits>`), so that nobody on a call can make their words read
/// as `You` or impersonate an anonymous voice cluster. Holding one is the
/// proof; nothing downstream checks again.
#[derive(Clone, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct SpeakerName(String);

impl SpeakerName {
    /// Cleans text someone else chose. `None` when nothing usable is left.
    pub fn parse(shown: &str) -> Option<Self> {
        let visible = shown
            .chars()
            .map(|character| {
                if character.is_whitespace() {
                    ' '
                } else {
                    character
                }
            })
            .filter(|character| !character.is_control() && !is_invisible(*character))
            .filter(|character| !MARKUP.contains(character))
            .collect::<String>();
        let spaced = visible.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = spaced.chars().take(NAME_CHARS).collect::<String>();
        let name = name.trim_end();
        (!name.is_empty() && !draws_nothing(name) && !is_reserved_speaker_label(name))
            .then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_reserved_speaker_label(name: &str) -> bool {
    let own = ["You", "Them", "Speaker", "Notes"];
    if own.iter().any(|label| name.eq_ignore_ascii_case(label)) {
        return true;
    }
    if let Some((prefix, rest)) = name.split_once(' ')
        && prefix.eq_ignore_ascii_case("speaker")
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

/// Whether `text` draws nothing on the line: only spaces, control
/// characters, invisible formatting characters, the joiners emoji sequences
/// need, and variation selectors. A name like that is no name.
fn draws_nothing(text: &str) -> bool {
    text.chars().all(|character| {
        character.is_whitespace()
            || character.is_control()
            || is_invisible(character)
            || matches!(character, '\u{200C}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}')
    })
}

impl fmt::Debug for SpeakerName {
    /// Without the text, so that no log line or panic message can carry it.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SpeakerName(..)")
    }
}

impl TryFrom<String> for SpeakerName {
    type Error = &'static str;

    /// A saved name is cleaned like any other, and is no name when nothing
    /// usable is left.
    fn try_from(saved: String) -> Result<Self, Self::Error> {
        Self::parse(&saved).ok_or("not a usable name")
    }
}

impl From<SpeakerName> for String {
    fn from(name: SpeakerName) -> Self {
        name.0
    }
}

/// Where a speaker's name or voice cluster came from.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameSource {
    /// What the call app showed for the participant.
    CallApp,
    /// The calendar event's guest list.
    Calendar,
    /// Typed or chosen by the user.
    User,
    /// Clustered by voice on `system.wav` without a participant name.
    Voice,
}

/// One remote speaker a meeting could name or separate by voice.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Speaker {
    pub(super) key: Option<evidence::ParticipantKey>,
    pub(super) voice: Option<VoiceCluster>,
    pub(super) id: SpeakerId,
    pub(super) name: Option<SpeakerName>,
    pub(super) from: NameSource,
}

impl Speaker {
    pub(super) fn display_str(&self) -> &str {
        if let Some(ref name) = self.name {
            name.as_str()
        } else if let Some(ref voice) = self.voice {
            voice.as_str()
        } else {
            "Them"
        }
    }
}

impl Serialize for Speaker {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let fields = 3 + usize::from(self.key.is_some()) + usize::from(self.voice.is_some());
        let mut out = serializer.serialize_struct("Speaker", fields)?;
        if let Some(ref key) = self.key {
            out.serialize_field("key", key)?;
        }
        out.serialize_field("id", &self.id)?;
        out.serialize_field("name", self.display_str())?;
        if let Some(ref voice) = self.voice {
            out.serialize_field("voice", &voice.number())?;
        }
        out.serialize_field("from", &self.from)?;
        out.end()
    }
}

/// A meeting's speaker table. No two speakers share an id.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "Vec<serde_json::Value>")]
pub struct Speakers(pub(super) Vec<Speaker>);

impl Speakers {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn find(&self, id: &SpeakerId) -> Option<&Speaker> {
        self.0.iter().find(|speaker| speaker.id == *id)
    }

    pub(super) fn next_free_id(&self) -> SpeakerId {
        (1..)
            .filter_map(SpeakerId::numbered)
            .find(|id| self.find(id).is_none())
            .expect("a meeting has fewer speakers than there are ids")
    }

    /// Names a new speaker and returns the id their lines carry: the
    /// lowest number nobody in this meeting holds.
    pub fn add(&mut self, name: SpeakerName, from: NameSource) -> SpeakerId {
        let id = self.next_free_id();
        self.0.push(Speaker {
            key: None,
            voice: None,
            id: id.clone(),
            name: Some(name),
            from,
        });
        id
    }

    /// Adds an anonymous voice cluster (`Speaker 1`, …) under the lowest
    /// unused id in this meeting.
    pub fn add_voice(&mut self, voice: VoiceCluster) -> SpeakerId {
        let id = self.next_free_id();
        self.0.push(Speaker {
            key: None,
            voice: Some(voice),
            id: id.clone(),
            name: None,
            from: NameSource::Voice,
        });
        id
    }

    /// Adds an anonymous voice cluster under an explicit `id` (used by
    /// temporal-overlap aliasing across live diarization passes).
    pub(super) fn add_voice_with_id(&mut self, id: SpeakerId, voice: VoiceCluster) -> SpeakerId {
        let chosen = if self.find(&id).is_none() {
            id
        } else {
            self.next_free_id()
        };
        self.0.push(Speaker {
            key: None,
            voice: Some(voice),
            id: chosen.clone(),
            name: None,
            from: NameSource::Voice,
        });
        chosen
    }

    /// The verified display name `id` goes by in this meeting, if named.
    #[cfg(test)]
    pub fn name(&self, id: &SpeakerId) -> Option<&SpeakerName> {
        self.find(id).and_then(|speaker| speaker.name.as_ref())
    }

    /// The display label `id` goes by in this meeting (`"Alice"` or `"Speaker 1"`).
    pub fn display(&self, id: &SpeakerId) -> Option<&str> {
        self.find(id).map(Speaker::display_str)
    }

    /// Every speaker label, in the order the speakers were added.
    fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(Speaker::display_str)
    }
}

impl From<Vec<serde_json::Value>> for Speakers {
    /// A table read from disk is parsed row by row into the same types as
    /// one built here: the file may have been edited, or written by
    /// something else. A row whose id, name or origin does not parse, or
    /// whose id is taken, is dropped, and its lines fall back to `Them`;
    /// the manifest still opens.
    fn from(saved: Vec<serde_json::Value>) -> Self {
        #[derive(Deserialize)]
        struct Saved {
            #[serde(default)]
            key: Option<evidence::ParticipantKey>,
            #[serde(default)]
            voice: Option<u32>,
            id: String,
            #[serde(default)]
            name: Option<String>,
            from: NameSource,
        }
        let mut speakers = Self::default();
        for row in saved {
            let Ok(row) = serde_json::from_value::<Saved>(row) else {
                continue;
            };
            let Some(id) = SpeakerId::parse(&row.id).filter(|id| speakers.find(id).is_none())
            else {
                continue;
            };
            let (name, voice) = match row.from {
                NameSource::Voice => {
                    let vc = match row.voice {
                        Some(n) => {
                            let Some(vc) = VoiceCluster::numbered(n) else {
                                continue;
                            };
                            if let Some(ref shown) = row.name
                                && !shown.trim().is_empty()
                                && VoiceCluster::parse_heading(shown).as_ref() != Some(&vc)
                            {
                                continue;
                            }
                            vc
                        }
                        None => {
                            let Some(vc) =
                                row.name.as_deref().and_then(VoiceCluster::parse_heading)
                            else {
                                continue;
                            };
                            vc
                        }
                    };
                    (None, Some(vc))
                }
                NameSource::CallApp | NameSource::Calendar | NameSource::User => {
                    let Some(name) = row.name.as_deref().and_then(SpeakerName::parse) else {
                        continue;
                    };
                    let voice = match row.voice {
                        Some(n) => {
                            let Some(vc) = VoiceCluster::numbered(n) else {
                                continue;
                            };
                            Some(vc)
                        }
                        None => None,
                    };
                    (Some(name), voice)
                }
            };
            speakers.0.push(Speaker {
                key: row.key,
                voice,
                id,
                name,
                from: row.from,
            });
        }
        speakers
    }
}

/// How a recording's tracks are called when nobody is named: a call has
/// `You` and `Them`, and an imported audio file has one track, `Speaker`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tracks {
    Call,
    Imported,
}

/// Characters that draw nothing but can hide or reorder text: zero-width
/// spaces, direction marks and overrides, and the Unicode tag block. The
/// joiners that emoji and some scripts need are kept.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{061C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// What one transcript line is called. It has no `Debug`: a label may be a
/// person's name, and names stay out of logs.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Label<'a> {
    /// The local microphone.
    You,
    /// Remote speech nobody has been named for.
    Them,
    /// The single track of an imported audio file.
    Speaker,
    /// A remote speaker, by a name from the meeting's table.
    Named(&'a SpeakerName),
    /// A remote speaker cluster separated by voice (`Speaker 1`, …).
    Voice(&'a VoiceCluster),
}

impl<'a> Label<'a> {
    /// The rule. Remote speech takes the name or voice cluster of its speaker
    /// when there is one; everything else is called what its track is called,
    /// and an imported file's one track is `Speaker`. The microphone is always
    /// the local user, whatever a line claims.
    pub fn of(source: MeetingSource, name: Option<&'a SpeakerName>, tracks: Tracks) -> Self {
        Self::of_speaker(source, name, None, tracks)
    }

    pub fn of_speaker(
        source: MeetingSource,
        name: Option<&'a SpeakerName>,
        voice: Option<&'a VoiceCluster>,
        tracks: Tracks,
    ) -> Self {
        match (source, name, voice, tracks) {
            (MeetingSource::System, Some(name), _, _) => Self::Named(name),
            (MeetingSource::System, None, Some(voice), _) => Self::Voice(voice),
            (_, _, _, Tracks::Imported) => Self::Speaker,
            (MeetingSource::Microphone, _, _, Tracks::Call) => Self::You,
            (MeetingSource::System, None, None, Tracks::Call) => Self::Them,
        }
    }

    /// The track a rendered label, such as a Markdown turn heading, was
    /// heard on: `You` is the microphone, and everything else, a name
    /// included, is remote speech.
    #[cfg(any(debug_assertions, test))]
    pub fn heard_on(rendered: &str) -> MeetingSource {
        if rendered == Self::You.as_str() {
            MeetingSource::Microphone
        } else {
            MeetingSource::System
        }
    }

    /// What a transcript heading shows. A name that draws nothing (a row
    /// from an older or hand-edited file) falls back to the track it was
    /// heard on, so a heading is never a bare `**`.
    pub fn heading(self) -> &'a str {
        match self {
            Self::Named(name) if draws_nothing(name.as_str()) => Self::Them.as_str(),
            label => label.as_str(),
        }
    }

    pub fn as_str(self) -> &'a str {
        match self {
            Self::You => "You",
            Self::Them => "Them",
            Self::Speaker => "Speaker",
            Self::Named(name) => name.as_str(),
            Self::Voice(voice) => voice.as_str(),
        }
    }

    /// The speaker's name, when the line has one.
    pub fn name(self) -> Option<&'a SpeakerName> {
        match self {
            Self::Named(name) => Some(name),
            Self::You | Self::Them | Self::Speaker | Self::Voice(_) => None,
        }
    }

    /// The anonymous voice cluster, when the line was separated by voice.
    pub fn voice(self) -> Option<&'a VoiceCluster> {
        match self {
            Self::Voice(voice) => Some(voice),
            Self::You | Self::Them | Self::Speaker | Self::Named(_) => None,
        }
    }
}

impl fmt::Display for Label<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.heading())
    }
}

/// What the lines of one meeting are called. Everything that prints a
/// transcript asks here.
#[derive(Clone, Copy, Debug)]
pub struct Labels<'a> {
    speakers: &'a Speakers,
    tracks: Tracks,
}

impl<'a> Labels<'a> {
    /// `You` and `Them` by track, with the names `speakers` knows, even for
    /// an imported file: what prompts, subtitles and the meeting folder's own
    /// `transcript.md` have always said.
    pub fn by_track(speakers: &'a Speakers) -> Self {
        Self {
            speakers,
            tracks: Tracks::Call,
        }
    }

    /// An imported audio file's labels: its one track is `Speaker`.
    pub fn imported(speakers: &'a Speakers) -> Self {
        Self {
            speakers,
            tracks: Tracks::Imported,
        }
    }

    pub fn of(self, entry: &TranscriptEntry) -> Label<'a> {
        let speaker = entry.speaker.as_ref().and_then(|id| self.speakers.find(id));
        Label::of_speaker(
            entry.source,
            speaker.and_then(|s| s.name.as_ref()),
            speaker.and_then(|s| s.voice.as_ref()),
            self.tracks,
        )
    }

    /// What a track's lines are called when nobody is named for them.
    pub fn track(self, source: MeetingSource) -> Label<'a> {
        Label::of(source, None, self.tracks)
    }

    /// Every label a reader of this meeting can meet: the tracks', then each
    /// named or voice-separated speaker.
    pub fn everyone(self) -> impl Iterator<Item = &'a str> {
        let tracks: &[Label<'a>] = match self.tracks {
            Tracks::Imported => &[Label::Speaker],
            Tracks::Call => &[Label::You, Label::Them],
        };
        let tracks = tracks.iter().map(|label| label.as_str());
        tracks.chain(self.speakers.names())
    }
}

impl Default for Labels<'static> {
    /// By track, with nobody named: a recording still under way, and the
    /// chapter prompts, where a name would tell the model nothing about
    /// where a topic changes.
    fn default() -> Self {
        Self::by_track(&NOBODY)
    }
}

impl MeetingManifest {
    /// What this meeting's lines are called where the user reads them: its
    /// speakers by name or voice cluster, and `Speaker` for an imported
    /// file's one track.
    pub fn labels(&self) -> Labels<'_> {
        if self.imported {
            Labels::imported(&self.speakers)
        } else {
            Labels::by_track(&self.speakers)
        }
    }
}

#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
mod tests;
