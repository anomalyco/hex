use super::*;

/// Latest sample offset (1 s at 16 kHz) at which an empty-vocabulary stream
/// may reopen once focused-window screen terms land, before any partial was
/// displayed (Parakeet's first buffered chunk needs ~1.6–2.08 s).
const EARLY_STREAM_REOPEN_SAMPLES: usize = 16_000;

impl LiveStream {
    /// Total samples handed to the stream so far.
    pub fn fed(&self) -> usize {
        self.fed
    }

    /// The model's text for the audio fed so far, when it changed since the
    /// last call. Always `None` without live text. It is provisional: the
    /// finish may replace it entirely, so it is only ever shown, never
    /// pasted or kept.
    pub fn take_partial(&mut self) -> Option<Partial> {
        let (partials, seen) = self.partials.as_mut()?;
        partials.newer_than(seen)
    }

    /// Whether the stream's latest text holds a word (a letter or digit, not
    /// just punctuation). Always `false` without live text, and after the
    /// engine clears the text for an interrupted stream.
    pub(crate) fn heard_words(&self) -> bool {
        self.partials
            .as_ref()
            .and_then(|(partials, _)| partials.latest())
            .is_some_and(|partial| {
                [&partial.stable, &partial.tentative]
                    .into_iter()
                    .any(|text| text.chars().any(char::is_alphanumeric))
            })
    }

    pub fn feed(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        self.fed += samples.len();
        let _ = self.commands.send(Command::Feed {
            stream: self.id,
            samples: samples.to_vec(),
        });
    }

    /// Raises the clip samples the opening check ignores for this stream. It
    /// only ever increases, and the engine applies the latest value before it
    /// finalizes; a value sent after the stream ended is ignored. An
    /// `IgnoreHead` sent before `finish` is handled before the `Finish` on the
    /// same channel, so it is seen; one sent after cannot be.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn raise_ignored_head(&self, head: usize) {
        let _ = self.commands.send(Command::IgnoreHead {
            stream: self.id,
            head,
        });
    }

    /// Marks whether a loaded downstream cleanup tagger will punctuate this
    /// dictation, allowing a bare-word ending to skip offline re-decode.
    pub(crate) fn set_punctuates_downstream(&mut self, punctuates: bool) {
        self.punctuates_downstream = punctuates;
    }

    /// Whether this stream opened empty before screen terms finished loading
    /// and is still early enough (with zero displayed partials) to reopen once
    /// with those terms from sample 0.
    pub(crate) fn needs_screen_terms(&self) -> bool {
        self.streams_terms
            && self.heard_screen_terms.is_empty()
            && self.fed <= EARLY_STREAM_REOPEN_SAMPLES
            && self.partials.as_ref().is_none_or(|(_, seen)| *seen == 0)
            && !crate::dictation::screen_vocabulary::live().is_empty()
    }

    /// Whether this stream's final text can be kept for a capture finishing
    /// with `screen_terms`. Models that ignore vocabulary always keep it;
    /// models that bias streams (`streams_terms`) keep it whenever the stream
    /// heard the exact same `screen_terms` at begin; prompt-only models keep
    /// it only when there are no `screen_terms`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn reusable_for(
        &self,
        screen_terms: &[String],
        uses_terms: bool,
        streams_terms: bool,
    ) -> bool {
        if !uses_terms {
            return true;
        }
        let usable = if streams_terms {
            self.heard_screen_terms == screen_terms
        } else {
            screen_terms.is_empty() && self.heard_screen_terms.is_empty()
        };
        if !usable {
            // Counts only: a term is never logged.
            tracing::info!(
                screen_terms = screen_terms.len(),
                heard_terms = self.heard_screen_terms.len(),
                streams_terms,
                "live stream heard other screen terms; transcribing the full clip"
            );
        }
        usable
    }

    #[cfg(test)]
    pub(crate) fn heard_screen_terms(&self) -> &[String] {
        &self.heard_screen_terms
    }
}

impl Drop for LiveStream {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.commands.send(Command::Cancel { stream: self.id });
        }
    }
}

/// Feeds whatever part of the clip the stream has not seen, then finalizes.
/// The clip is authoritative: a stream fed well past its trimmed end, or one
/// that produced nothing, is reported unusable so the caller falls back.
/// The live stream as the worker drives it.
pub(super) trait StreamFeed {
    fn feed(&mut self, samples: &[f32]) -> Result<(), String>;
    fn finalize(&mut self) -> Result<String, String>;
    fn partial(&self) -> Partial;
    /// Raises the clip samples the opening check ignores. Only ever increases.
    fn raise_ignored_head(&mut self, _head: usize) {}
    /// Where the stream's text starts in the audio it heard, in milliseconds,
    /// once it has finalized; `None` when the model gives no timing.
    fn text_start_ms(&self) -> Option<u64> {
        None
    }
    /// Where the stream's text ends in the audio it heard, in milliseconds,
    /// once it has finalized; `None` when the model gives no timing.
    fn text_end_ms(&self) -> Option<u64> {
        None
    }
    /// The distinct language tags the model's raw decode carries, in order of
    /// first appearance, once it has finalized; empty when it emits none.
    fn language_tags(&self) -> Vec<String> {
        Vec::new()
    }
}

impl StreamFeed for transcribe_cpp::Stream<'_> {
    fn feed(&mut self, samples: &[f32]) -> Result<(), String> {
        transcribe_cpp::Stream::feed(self, samples)
            .map(drop)
            .map_err(|error| error.to_string())
    }

    fn finalize(&mut self) -> Result<String, String> {
        transcribe_cpp::Stream::finalize(self).map_err(|error| error.to_string())?;
        let text = crate::transcription::cjk_spacing::tidy(self.text().full.trim());
        // A subtitle credit the model appended at the end (#1141).
        Ok(crate::transcription::subtitle_credits::strip(&text).map_or(text, |(kept, _)| kept))
    }

    fn partial(&self) -> Partial {
        let text = self.text();
        crate::transcription::cjk_spacing::tidy_partial(Partial {
            stable: text.committed.trim_start().to_string(),
            tentative: text.tentative,
        })
    }

    fn text_start_ms(&self) -> Option<u64> {
        let snapshot = self.snapshot();
        if snapshot.timestamp_kind != transcribe_cpp::TimestampKind::Token {
            return None;
        }
        spoken_text_start_ms(&snapshot.tokens)
    }

    fn text_end_ms(&self) -> Option<u64> {
        let snapshot = self.snapshot();
        if snapshot.timestamp_kind != transcribe_cpp::TimestampKind::Token {
            return None;
        }
        spoken_text_end_ms(&snapshot.tokens)
    }

    fn language_tags(&self) -> Vec<String> {
        language_tags(&self.snapshot().raw_text)
            .into_iter()
            .map(str::to_string)
            .collect()
    }
}

/// Where the first token with letters or digits starts. A punctuation-only
/// token carries no word to hold against the speech before it.
pub(super) fn spoken_text_start_ms(tokens: &[transcribe_cpp::Token]) -> Option<u64> {
    tokens
        .iter()
        .filter(|token| token.text.chars().any(char::is_alphanumeric))
        .map(|token| token.t0_ms.max(0) as u64)
        .min()
}

/// The distinct language tags in a model's raw decode, in order of first
/// appearance. Nemotron's multilingual models emit one `<ll-RR>` tag per
/// segment, so two different tags mean the stream changed language mid-clip.
pub(super) fn language_tags(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut tags: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match language_tag_len(&bytes[i..]) {
            Some(len) => {
                let tag = &raw[i..i + len];
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
                i += len;
            }
            None => i += 1,
        }
    }
    tags
}

/// The length of the `<ll-RR>` tag at `bytes`'s start, as transcribe.cpp's
/// `is_lang_tag_piece` reads it: 2 or 3 lowercase letters, '-', 2 to 4
/// letters, and '>'.
fn language_tag_len(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 7 || bytes[0] != b'<' {
        return None;
    }
    let mut i = 1;
    let lang_start = i;
    while i < bytes.len() && bytes[i].is_ascii_lowercase() {
        i += 1;
    }
    if !(2..=3).contains(&(i - lang_start)) || bytes.get(i) != Some(&b'-') {
        return None;
    }
    i += 1;
    let region_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if !(2..=4).contains(&(i - region_start)) || bytes.get(i) != Some(&b'>') {
        return None;
    }
    Some(i + 1)
}

/// Where the last token with letters or digits ends. Nemotron emits a
/// closing full stop at the clip's last frame, which would cover any phrase
/// the stream dropped before it.
pub(super) fn spoken_text_end_ms(tokens: &[transcribe_cpp::Token]) -> Option<u64> {
    tokens
        .iter()
        .filter(|token| token.text.chars().any(char::is_alphanumeric))
        .map(|token| token.t1_ms)
        .max()
        .filter(|&end| end > 0)
        .map(|end| end as u64)
}

/// Silence a dictation stream of `model` hears after the clip, before it
/// finalizes: the same trailing silence its whole-clip runs get, so a
/// streamed sentence keeps its closing punctuation (issue 657). Applies on
/// every OS.
pub(super) fn stream_trailing_silence(model: &Model) -> usize {
    model.stream_trailing_silence()
}

/// Whether a dictation stream of `model` must end its text with closing
/// sentence punctuation before it is trusted: Unified English's chunked
/// decode drops the full stop or question mark its whole-clip run keeps often
/// enough that the clip decides instead (issue 1933). Applies on every OS.
/// Only a dictation showing live words opens such a stream: without them the
/// stream's finalize is pure added latency before the whole clip runs.
pub(super) fn stream_requires_closing_mark(model: &Model) -> bool {
    model.stream_requires_closing_mark()
}

/// Speech a dictation stream of `model` may leave before its text starts and
/// still count as transcribed. A buffered Parakeet stream times its first word
/// later than its audio, in the whole-clip run too, so it gets the wider slack
/// measured to fit it; every other streaming model keeps the tighter slack.
pub(super) fn stream_opening_slack(model: &mut Model) -> usize {
    if model.streams_buffered_parakeet() {
        PARAKEET_OPENING_SLACK_SAMPLES
    } else {
        UNTRANSCRIBED_SLACK_SAMPLES
    }
}

const CLOSERS: [char; 8] = ['"', '\'', '”', '’', ')', ']', '}', '»'];

/// Refuses a stream's `text` when it must close a sentence and, past trailing
/// spaces and closing quotes or brackets, ends in something other than `.`,
/// `?`, `!`, or `…`, so the whole clip decides instead. Text with nothing left
/// by then is refused too: a stream that dropped its whole last words is no
/// more trustworthy than one that dropped the mark. [`finish_stream`] rejects
/// text that is empty outright.
///
/// When `punctuates_downstream` is true (a loaded cleanup tagger will run on
/// this English, non-verbatim, processed dictation), a bare-word ending
/// (letters or digits before any closers) is accepted because cleanup v3
/// restores missing `.`/`?` on unpunctuated Parakeet words. Closer-only text
/// and dangling clause marks (`,`, `;`, `:`, `—`, `–`, `-`, which cleanup v3
/// does not overwrite off a deletion seam) still fall back. Trailing dropped
/// words are checked separately by `PauseCap::finalize` via `text_end_ms`.
pub(super) fn check_closing_mark(
    text: String,
    required: bool,
    punctuates_downstream: bool,
) -> Result<String, String> {
    if !required
        || has_closing_mark(&text)
        || (punctuates_downstream && can_be_punctuated_by_cleanup(&text))
    {
        return Ok(text);
    }
    Err("the stream ended without closing sentence punctuation".into())
}

/// Whether `text` ends in a sentence mark once trailing spaces and closing
/// quotes or brackets are stripped. Text with nothing left by then has no mark
/// to judge and fails.
fn has_closing_mark(text: &str) -> bool {
    text.trim_end()
        .trim_end_matches(CLOSERS)
        .chars()
        .last()
        .is_some_and(|last| matches!(last, '.' | '?' | '!' | '…'))
}

/// Whether `text` ends in a bare word character (not empty, not closer-only,
/// and not dangling clause punctuation) that cleanup v3 is permitted to
/// punctuate for `Asr::Parakeet`.
fn can_be_punctuated_by_cleanup(text: &str) -> bool {
    text.trim_end()
        .trim_end_matches(CLOSERS)
        .chars()
        .last()
        .is_some_and(char::is_alphanumeric)
}

/// Pause audio a dictation stream still hears before its long pauses are
/// cut: longer than a chunk plus its lookahead (2.08 s for Unified English),
/// so the words before a pause decode during it.
pub(super) const PAUSE_HEAD_SAMPLES: usize = 40_000;
/// Pause audio kept just before speech resumes after a cut.
pub(super) const PAUSE_TAIL_SAMPLES: usize = 4_800;

/// Speech the stream heard may end this long after its text does and still
/// count as transcribed: a word's last token can be emitted before the word
/// fully ends. It is also the opening slack for every stream whose model does
/// not time its first word late.
pub(super) const UNTRANSCRIBED_SLACK_SAMPLES: usize = 6_400;
/// Speech a buffered Parakeet stream may leave before its text starts and
/// still count as transcribed (1.2 s at 16 kHz). Its first-word timestamp
/// lags its audio: offline on the real Unified English Q8_0 model, over clean
/// 16 kHz clips whose speech began at 0, 450 ms, and 1 s, the stream's first
/// token time matched the whole-clip run's first word within one 80 ms frame
/// while trailing the detected speech onset by about 100-1000 ms (most
/// 440-1000 ms), and the stream's opening words matched the whole-clip text
/// in every run. The trailing check's 400 ms refused 6 of those 20 runs;
/// 1.2 s refused none. Chunk and lookahead geometry was not varied.
pub(super) const PARAKEET_OPENING_SLACK_SAMPLES: usize = 19_200;
/// Speech heard after the text's end (and its slack) that makes the stream
/// unusable: a phrase the stream dropped (#1101). Longer than the stop
/// tone or key click the clip's 200 ms tail can carry.
pub(super) const UNTRANSCRIBED_SPEECH_SAMPLES: usize = 4_800;
/// Frames (300 ms) whose levels must all sit within [`STEADY_SPAN_DB`] of each
/// other, below [`STEADY_NOISE_MAX_DB`], for the opening check to read them as
/// steady room noise rather than speech (#3455). The noise floor sinks to
/// digital silence before a capture's audio arrives and then rises only
/// 0.06 dB a frame, so quiet hiss that starts after it reads as speech for
/// seconds. White noise varies about 0.3 dB between 20 ms frames; speech,
/// however quiet, rises and falls by syllable.
const STEADY_FRAMES: usize = 15;
const STEADY_SPAN_DB: f32 = 3.0;
/// Steady sound louder than this still counts as speech: a held tone or
/// vowel is not room noise.
const STEADY_NOISE_MAX_DB: f32 = -40.0;

/// A dictation stream that hears at most the head and tail of each pause.
/// Parakeet's buffered stream can drop the first word after a pause longer
/// than its 5.6 s left context (#324, #338); the clip, and with it any
/// offline fallback, keeps every sample.
///
/// It also checks the finalized text covers the speech the stream heard at
/// both ends: speech before its start that Hex did not itself play means the
/// stream lost its opening, speech well past its end means it dropped a
/// phrase (#1101), and the whole clip decides. A buffered Parakeet stream
/// times its first word later than its audio, in the whole-clip run too, so
/// the opening check gives it a wider slack than the trailing one. The
/// capture's own sounds (the pre-roll, the start tone) are ignored at the
/// head. A raw decode carrying two different language tags means it changed
/// language mid-clip, so the whole clip decides too.
pub(super) struct PauseCap<'a, S> {
    stream: &'a mut S,
    speech: crate::transcription::pause_segmenter::SpeechFrames,
    /// Samples not yet a whole 20 ms frame.
    frame: Vec<f32>,
    /// Samples passed to the stream so far.
    sent: usize,
    /// Where each speech frame the stream heard ends, in its samples.
    speech_ends: Vec<usize>,
    /// Whether each of `speech_ends` lies in a run of steady, quiet noise,
    /// which the opening check does not count as speech.
    steady: Vec<bool>,
    /// The newest frames' levels, each with its index in `speech_ends` when
    /// it was speech.
    recent: VecDeque<(f32, Option<usize>)>,
    /// Quiet samples since the last frame above the noise floor.
    pause: usize,
    /// The newest pause samples past the head, released if speech resumes.
    tail: VecDeque<f32>,
    pub(super) dropped: usize,
    /// Whether any frame rose above the noise floor.
    heard: bool,
    /// Silence fed after the clip, just before finalizing.
    trailing_silence: usize,
    /// Clip samples of Hex's own sounds at the capture's head: the pre-roll
    /// and the start tone. Speech there is never a lost opening.
    head_ignored: usize,
    /// Speech samples the stream may leave before its text starts, wider for
    /// a model whose first-word timestamp lags its audio.
    opening_slack: usize,
}

impl<'a, S: StreamFeed> PauseCap<'a, S> {
    pub(super) fn new(stream: &'a mut S, trailing_silence: usize) -> Self {
        Self {
            stream,
            speech: Default::default(),
            frame: Vec::with_capacity(crate::transcription::pause_segmenter::FRAME_SAMPLES),
            sent: 0,
            speech_ends: Vec::new(),
            steady: Vec::new(),
            recent: VecDeque::with_capacity(STEADY_FRAMES),
            pause: 0,
            tail: VecDeque::with_capacity(PAUSE_TAIL_SAMPLES),
            dropped: 0,
            heard: false,
            trailing_silence,
            head_ignored: 0,
            opening_slack: UNTRANSCRIBED_SLACK_SAMPLES,
        }
    }

    /// Widens the opening check to `slack` samples, as a model whose
    /// first-word timestamp lags its audio needs.
    pub(super) fn opening_slack(mut self, slack: usize) -> Self {
        self.opening_slack = slack;
        self
    }

    /// Ignores `head` clip samples when it judges a lost opening, as Hex's own
    /// sounds at the capture's head are not speech the stream lost.
    pub(super) fn ignoring_head(mut self, head: usize) -> Self {
        self.head_ignored = head;
        self
    }

    fn frame(&mut self, out: &mut Vec<f32>) {
        let level_db = crate::transcription::pause_segmenter::SpeechFrames::level_db(&self.frame);
        let speech = self.cap_frame(out);
        self.note_level(level_db, speech);
    }

    /// Records a frame's level, and marks the speech frames of a steady, quiet
    /// run as noise for the opening check.
    fn note_level(&mut self, level_db: f32, speech: Option<usize>) {
        if self.recent.len() == STEADY_FRAMES {
            self.recent.pop_front();
        }
        self.recent.push_back((level_db, speech));
        if self.recent.len() < STEADY_FRAMES {
            return;
        }
        let (low, high) = self
            .recent
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), &(level, _)| {
                (low.min(level), high.max(level))
            });
        if high <= STEADY_NOISE_MAX_DB && high - low <= STEADY_SPAN_DB {
            for index in self.recent.iter().filter_map(|&(_, index)| index) {
                self.steady[index] = true;
            }
        }
    }

    /// Passes or holds back one frame, returning its index in `speech_ends`
    /// when it was speech.
    fn cap_frame(&mut self, out: &mut Vec<f32>) -> Option<usize> {
        // Only audio at the noise floor counts as pause. Speech a few dB over
        // steady noise misses the meeting detector's speech margin, and
        // cutting it truncated the transcript (#458).
        let level = self.speech.classify(&self.frame);
        if !level.quiet {
            self.heard = true;
            out.extend(self.tail.drain(..));
            self.pause = 0;
            out.append(&mut self.frame);
            if level.speech {
                self.speech_ends.push(self.sent + out.len());
                self.steady.push(false);
                return Some(self.speech_ends.len() - 1);
            }
            return None;
        }
        self.pause += self.frame.len();
        if self.pause <= PAUSE_HEAD_SAMPLES {
            out.append(&mut self.frame);
            return None;
        }
        self.tail.extend(self.frame.drain(..));
        let overflow = self.tail.len().saturating_sub(PAUSE_TAIL_SAMPLES);
        self.tail.drain(..overflow);
        self.dropped += overflow;
        None
    }

    /// Speech frame ends the opening check counts: not Hex's own sounds at
    /// the capture's head, and not steady, quiet room noise.
    fn opening_speech_ends(&self) -> impl Iterator<Item = usize> + '_ {
        self.speech_ends
            .iter()
            .zip(&self.steady)
            .filter(|&(&end, &steady)| !steady && end > self.head_ignored)
            .map(|(&end, _)| end)
    }
}

impl<S: StreamFeed> StreamFeed for PauseCap<'_, S> {
    fn raise_ignored_head(&mut self, head: usize) {
        self.head_ignored = self.head_ignored.max(head);
    }

    fn feed(&mut self, mut samples: &[f32]) -> Result<(), String> {
        let mut out = Vec::with_capacity(samples.len() + self.tail.len());
        while !samples.is_empty() {
            let take = samples
                .len()
                .min(crate::transcription::pause_segmenter::FRAME_SAMPLES - self.frame.len());
            self.frame.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.frame.len() == crate::transcription::pause_segmenter::FRAME_SAMPLES {
                self.frame(&mut out);
            }
        }
        if out.is_empty() {
            return Ok(());
        }
        self.sent += out.len();
        self.stream.feed(&out)
    }

    /// A trailing pause keeps only its head; then the model's trailing
    /// silence follows.
    fn finalize(&mut self) -> Result<String, String> {
        if self.pause <= PAUSE_HEAD_SAMPLES && !self.frame.is_empty() {
            let rest = std::mem::take(&mut self.frame);
            self.stream.feed(&rest)?;
        } else {
            self.dropped += self.frame.len();
        }
        self.dropped += self.tail.len();
        self.tail.clear();
        // Everything after the first pause head was cut, yet the clip reached
        // the transcriber: the cap misjudged the microphone's level, so the
        // stream heard only the opening words (#841). The whole clip decides.
        if !self.heard && self.dropped > 0 {
            return Err(format!(
                "the stream heard only quiet audio and {} ms was cut as a pause",
                self.dropped / 16
            ));
        }
        if self.trailing_silence > 0 {
            self.stream.feed(&vec![0.0; self.trailing_silence])?;
        }
        let text = self.stream.finalize()?;
        if !text.is_empty()
            && let Some(start_ms) = self.stream.text_start_ms()
        {
            // The threshold is the trailing check's, on the speech that ends
            // before the text begins, without Hex's own sounds at the capture's
            // head. The wider Parakeet slack excuses only the 1.2 s before the
            // text, so a buffered stream also gets a span rule: at least
            // 100 ms of speech detected before the old 400 ms edge, and
            // speech starting 1.5 s or more before the text (300 ms before
            // the 1.2 s edge), means the stream lost its opening however
            // sparse those old frames are.
            // Dense speech inside the 1.2 s window counts toward the minimum,
            // so a few old frames cannot hide it. Models with real token times
            // keep the count alone, where a click inside the 400 ms slack was
            // never a lost opening.
            let covered = (start_ms as usize * 16).saturating_sub(self.opening_slack);
            let frame = crate::transcription::pause_segmenter::FRAME_SAMPLES;
            let (mut first, mut last, mut untranscribed) = (None, 0, 0);
            for end in self.opening_speech_ends().filter(|&end| end < covered) {
                first.get_or_insert(end);
                last = end;
                untranscribed += frame;
            }
            let buffered = self.opening_slack > UNTRANSCRIBED_SLACK_SAMPLES;
            let (mut early_first, mut early_count) = (None, 0);
            if buffered {
                let old_edge = (start_ms as usize * 16).saturating_sub(UNTRANSCRIBED_SLACK_SAMPLES);
                for end in self.opening_speech_ends().filter(|&end| end < old_edge) {
                    early_first.get_or_insert(end);
                    early_count += frame;
                }
            }
            let spanned = buffered
                && early_count >= 5 * frame
                && early_first.is_some_and(|first| {
                    covered.saturating_sub(first - frame) >= UNTRANSCRIBED_SPEECH_SAMPLES
                });
            // For a buffered stream the count rule implies the span rule: the
            // frames it counted also end before the old edge, and their first
            // one already opens the required span. So the count check only
            // chooses the message; every other stream has no span rule.
            if untranscribed >= UNTRANSCRIBED_SPEECH_SAMPLES
                && let Some(first) = first
            {
                return Err(format!(
                    "the stream's text starts at {start_ms} ms but {} ms of speech precedes it, \
                     from {} to {} ms",
                    untranscribed / 16,
                    (first - frame) / 16,
                    last / 16
                ));
            }
            if spanned && let Some(first) = early_first {
                let start = first - frame;
                return Err(format!(
                    "the stream's text starts at {start_ms} ms but speech from {} ms precedes \
                     it and spans {} ms before the stream's 1.2 s slack",
                    start / 16,
                    (covered - start) / 16
                ));
            }
        }
        if !text.is_empty()
            && let Some(end_ms) = self.stream.text_end_ms()
        {
            let covered = end_ms as usize * 16 + UNTRANSCRIBED_SLACK_SAMPLES;
            let untranscribed = self
                .speech_ends
                .iter()
                .filter(|&&end| end > covered)
                .count()
                * crate::transcription::pause_segmenter::FRAME_SAMPLES;
            if untranscribed >= UNTRANSCRIBED_SPEECH_SAMPLES {
                return Err(format!(
                    "the stream's text ends at {end_ms} ms but {} ms of speech follows",
                    untranscribed / 16
                ));
            }
        }
        if !text.is_empty()
            && let [from, to, ..] = self.stream.language_tags().as_slice()
        {
            return Err(format!("the stream switched language from {from} to {to}"));
        }
        Ok(text)
    }

    fn partial(&self) -> Partial {
        self.stream.partial()
    }
}

/// Collects what a [`PauseCap`] lets through, for a whole clip.
#[derive(Default)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
struct Kept(Vec<f32>);

impl StreamFeed for Kept {
    fn feed(&mut self, samples: &[f32]) -> Result<(), String> {
        self.0.extend_from_slice(samples);
        Ok(())
    }

    fn finalize(&mut self) -> Result<String, String> {
        Ok(String::new())
    }

    fn partial(&self) -> Partial {
        Partial::default()
    }
}

/// A whole 16 kHz clip with each long pause cut to its head and tail, as a
/// dictation stream hears it, and the samples dropped. `None` keeps the
/// clip whole: nothing was long enough to cut, or no frame rose above the
/// noise floor yet audio would have been cut (#841).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn skip_long_pauses(clip: &[f32]) -> Option<(Vec<f32>, usize)> {
    let mut kept = Kept::default();
    let mut capped = PauseCap::new(&mut kept, 0);
    capped.feed(clip).ok()?;
    capped.finalize().ok()?;
    let dropped = capped.dropped;
    (dropped > 0).then_some((kept.0, dropped))
}

/// The clip a whole-clip dictation run transcribes: with Labs › Skip long
/// pauses (`skip_pauses`), its long pauses cut; otherwise exactly `clip`.
/// Job deadlines, History, and the silence gate keep the full clip.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn whole_clip(clip: Vec<f32>, skip_pauses: bool) -> Vec<f32> {
    if !skip_pauses {
        return clip;
    }
    match skip_long_pauses(&clip) {
        Some((kept, dropped)) => {
            tracing::info!(
                audio_ms = clip.len() / 16,
                pauses_dropped_ms = dropped / 16,
                "skipped long pauses before whole-clip transcription"
            );
            kept
        }
        None => clip,
    }
}

#[derive(Default)]
pub(super) struct FeedStats {
    pub(super) feed_ms: u128,
    pub(super) feeds: u32,
    /// Changes of text published for live text.
    pub(super) partials: u32,
    /// Pause audio the stream never heard.
    pub(super) pauses_dropped_ms: usize,
}

/// Handles commands while stream `id` is open, publishing its text to
/// `partials` after each feed when live text is on. Foreground work waits in
/// `deferred` until the stream ends; background work is skipped; any other
/// command interrupts the stream.
pub(super) fn drive_stream(
    id: u64,
    stream: &mut impl StreamFeed,
    commands: &Receiver<Command>,
    stalled: &AtomicBool,
    partials: Option<&Partials>,
    deferred: &mut VecDeque<Command>,
    stats: &mut FeedStats,
) -> StreamEnd {
    let mut failure: Option<String> = None;
    let mut fed = 0_usize;
    loop {
        let Ok(command) = commands.recv() else {
            return StreamEnd::Disconnected;
        };
        match command {
            Command::Feed { stream: s, samples } if s == id => {
                fed += samples.len();
                if failure.is_none() {
                    let started = Instant::now();
                    match stream.feed(&samples) {
                        Ok(()) => {
                            if partials.is_some_and(|partials| partials.publish(stream.partial())) {
                                stats.partials += 1;
                            }
                        }
                        Err(error) => {
                            failure = Some(format!("stream feed failed: {error}"));
                            // The text stops here; the plate hides rather
                            // than freeze on it while the capture goes on.
                            if let Some(partials) = partials {
                                partials.publish(Partial::default());
                            }
                        }
                    }
                    stats.feed_ms += started.elapsed().as_millis();
                    stats.feeds += 1;
                }
            }
            Command::Feed { .. } => {}
            // The capture learned that Hex's own output suppression took
            // effect after the stream began; ignore the audio it covered.
            Command::IgnoreHead { stream: s, head } if s == id => {
                stream.raise_ignored_head(head);
            }
            Command::IgnoreHead { .. } => {}
            // A running stream keeps the model warm.
            Command::Prewarm => {}
            // Background work never interrupts a capture.
            Command::Background { work, .. } => work(None),
            // Nor does foreground work; it runs once the stream ends.
            foreground @ Command::Foreground { .. } => deferred.push_back(foreground),
            // Nor does a stream that gives way to dictation; it is refused.
            Command::BeginYielding { yielding, .. } => yielding.close(),
            Command::FinishYielding { reply, .. } => {
                let _ = reply.send(Err(PREEMPTED.into()));
            }
            Command::Cancel { stream: s } if s == id => return StreamEnd::Cancelled,
            Command::Cancel { .. } | Command::CancelChunks { .. } => {}
            Command::Finish {
                stream: Some(s),
                pause_chunks: _,
                clip,
                offline,
                job,
                punctuates_downstream,
                // The stream already hears with its capture's terms.
                mode_terms: _,
            } if s == id => {
                let started = Instant::now();
                stalled.store(false, Ordering::Release);
                job.start();
                let result = match failure {
                    Some(failure) => Err(failure),
                    None => finish_stream(stream, &clip, fed),
                };
                return StreamEnd::Finished {
                    result,
                    clip,
                    offline,
                    job,
                    started,
                    punctuates_downstream,
                };
            }
            other => return StreamEnd::Interrupted(other),
        }
    }
}

/// Handles commands while yielding stream `id` is open, publishing its
/// partial text after each feed. Background work is skipped and foreground
/// work deferred, as in a dictation stream; any other command (a dictation
/// begin or finish, model work, shutdown) closes it and is returned.
pub(super) fn drive_yielding(
    id: u64,
    stream: &mut impl StreamFeed,
    commands: &Receiver<Command>,
    yielding: Yielding,
    deferred: &mut VecDeque<Command>,
) -> Option<Command> {
    // `yielding` is owned here so every exit path — feed error, cancel,
    // finish, preemption, disconnect, or panic — drops it and marks the stream
    // closed.
    loop {
        let Ok(command) = commands.recv() else {
            return None;
        };
        match command {
            Command::Feed { stream: s, samples } if s == id => match stream.feed(&samples) {
                Ok(()) => yielding.record_consumed(samples.len(), stream.partial()),
                Err(error) => {
                    tracing::warn!(%error, "yielding stream feed failed");
                    return None;
                }
            },
            Command::Feed { .. } => {}
            // Only a dictation stream reads an ignored head.
            Command::IgnoreHead { .. } => {}
            Command::Background { work, .. } => work(None),
            foreground @ Command::Foreground { .. } => deferred.push_back(foreground),
            Command::Cancel { stream: s } if s == id => return None,
            Command::Cancel { .. } | Command::CancelChunks { .. } => {}
            Command::FinishYielding { stream: s, reply } if s == id => {
                let _ = reply.send(stream.finalize());
                return None;
            }
            Command::FinishYielding { reply, .. } => {
                let _ = reply.send(Err(PREEMPTED.into()));
            }
            Command::BeginYielding { yielding, .. } => yielding.close(),
            other => {
                yielding.close();
                return Some(other);
            }
        }
    }
}

pub(super) fn finish_stream(
    stream: &mut impl StreamFeed,
    clip: &[f32],
    fed: usize,
) -> Result<String, String> {
    if fed > clip.len() + MAX_OVERFED_SAMPLES {
        return Err(format!(
            "the stream received {} ms past the clip's end",
            (fed - clip.len()) / 16
        ));
    }
    if clip.len() > fed {
        stream
            .feed(&clip[fed..])
            .map_err(|error| format!("stream feed failed: {error}"))?;
    }
    let text = stream
        .finalize()
        .map_err(|error| format!("stream finalize failed: {error}"))?;
    if text.is_empty() {
        return Err("the stream returned no text".into());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

    #[test]
    fn a_sentence_mark_ends_every_accepted_stream() {
        for text in ["Done.", "Done?", "Done!", "Wait…"] {
            assert_eq!(
                check_closing_mark(text.into(), true, false),
                Ok(text.into())
            );
            assert_eq!(check_closing_mark(text.into(), true, true), Ok(text.into()));
        }
    }

    #[test]
    fn closing_quotes_and_brackets_do_not_hide_the_mark() {
        for text in ["He said \"stop.\"", "(done.)", "«fini.»", "“Quoi ?”"] {
            assert_eq!(
                check_closing_mark(text.into(), true, false),
                Ok(text.into())
            );
        }
    }

    #[test]
    fn a_stream_that_must_close_a_sentence_without_a_mark_falls_back() {
        assert_eq!(
            check_closing_mark("Done".into(), true, false),
            Err("the stream ended without closing sentence punctuation".into())
        );
        assert_eq!(
            check_closing_mark("He said \"stop\"".into(), true, false),
            Err("the stream ended without closing sentence punctuation".into())
        );
    }

    #[test]
    fn downstream_cleanup_accepts_bare_word_endings_without_redecode() {
        for text in [
            "Done",
            "He said \"stop\"",
            "Ship v2",
            "(ready)",
            "the kids'",
        ] {
            assert_eq!(check_closing_mark(text.into(), true, true), Ok(text.into()));
        }
    }

    #[test]
    fn downstream_cleanup_still_rejects_dangling_clause_punctuation_and_closers() {
        for text in [
            "",
            "\")",
            "I think,",
            "we should;",
            "look:",
            "wait—",
            "wait–",
            "wait-",
            "open (",
        ] {
            assert_eq!(
                check_closing_mark(text.into(), true, true),
                Err("the stream ended without closing sentence punctuation".into()),
                "expected fallback for {text:?}"
            );
        }
    }

    #[test]
    fn a_missing_mark_is_accepted_when_the_model_does_not_require_one() {
        assert_eq!(
            check_closing_mark("Done".into(), false, false),
            Ok("Done".into())
        );
    }

    #[test]
    fn text_with_nothing_before_the_closers_fails_the_mark_check() {
        for text in ["", "\")"] {
            assert_eq!(
                check_closing_mark(text.into(), true, false),
                Err("the stream ended without closing sentence punctuation".into())
            );
            assert_eq!(
                check_closing_mark(text.into(), true, true),
                Err("the stream ended without closing sentence punctuation".into())
            );
            assert_eq!(
                check_closing_mark(text.into(), false, false),
                Ok(text.into())
            );
        }
    }

    #[test]
    fn live_stream_reusable_for_matching_screen_terms_and_rejects_mismatch() {
        let qdrant = vec!["Qdrant".to_string(), "OpenCode".to_string()];
        crate::dictation::screen_vocabulary::set_live_for_test(&["Qdrant", "OpenCode"]);
        let (engine, commands) = TranscriptionEngine::for_test_with_selection(
            TranscriptionSelection {
                model: TranscriptionModelId::ParakeetUnifiedEnglish,
                language: "en".into(),
            },
            true,
        );
        let engine = engine.with_live_text();
        let stream = engine.begin().expect("stream opens with live text");
        assert_eq!(stream.heard_screen_terms(), qdrant.as_slice());
        assert!(matches!(
            commands.try_recv(),
            Ok(Command::Begin { screen_terms, .. }) if screen_terms == qdrant
        ));
        // Parakeet (Bias) stream heard the exact screen terms: kept!
        assert!(stream.reusable_for(&qdrant, true, true));
        // Different or missing screen terms at key-up: falls back offline.
        assert!(!stream.reusable_for(&[], true, true));
        assert!(!stream.reusable_for(&["Rune".into()], true, true));
        // Prompt-only model (streams_terms = false) does not forward terms to stream.
        assert!(!stream.reusable_for(&qdrant, true, false));
        // Model ignoring vocabulary (uses_terms = false) always keeps its stream.
        assert!(stream.reusable_for(&["Other".into()], false, false));
        drop(stream);
        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
    }

    #[test]
    fn prompt_model_stream_keeps_only_when_screen_terms_are_empty() {
        crate::dictation::screen_vocabulary::set_live_for_test(&["Qdrant"]);
        let (engine, commands) = TranscriptionEngine::for_test_with_selection(
            TranscriptionSelection {
                model: TranscriptionModelId::Qwen3Asr17B,
                language: "en".into(),
            },
            true,
        );
        let stream = engine.begin().expect("stream opens");
        assert!(stream.heard_screen_terms().is_empty());
        assert!(matches!(
            commands.try_recv(),
            Ok(Command::Begin { screen_terms, .. }) if screen_terms.is_empty()
        ));
        assert!(stream.reusable_for(&[], true, false));
        assert!(!stream.reusable_for(&["Qdrant".into()], true, false));
        assert!(!stream.needs_screen_terms());
        drop(stream);
        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
    }

    #[test]
    fn early_empty_parakeet_stream_reopens_only_before_cutoff_and_partials() {
        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
        let (engine, commands) = TranscriptionEngine::for_test_with_selection(
            TranscriptionSelection {
                model: TranscriptionModelId::ParakeetUnifiedEnglish,
                language: "en".into(),
            },
            true,
        );
        let engine = engine.with_live_text();
        let mut stream = engine.begin().expect("stream opens");
        let partials = match commands.try_recv() {
            Ok(Command::Begin { partials, .. }) => partials.expect("live text partials"),
            _ => panic!("expected Begin"),
        };
        assert!(!stream.needs_screen_terms(), "no live terms yet");

        crate::dictation::screen_vocabulary::set_live_for_test(&["Qdrant"]);
        assert!(
            stream.needs_screen_terms(),
            "empty stream within 1 s reopens when terms land"
        );

        // Once a partial has been shown, never flash text backwards.
        partials.publish(Partial {
            stable: "hello".into(),
            tentative: String::new(),
        });
        assert!(stream.take_partial().is_some());
        assert!(!stream.needs_screen_terms());

        // Past EARLY_STREAM_REOPEN_SAMPLES, do not reopen even with no partials.
        drop(stream);
        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
        let mut late = engine.begin().expect("second stream");
        late.feed(&vec![0.0; EARLY_STREAM_REOPEN_SAMPLES + 1]);
        crate::dictation::screen_vocabulary::set_live_for_test(&["Qdrant"]);
        assert!(!late.needs_screen_terms());
        drop(late);
        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
    }

    #[test]
    fn finish_forwards_punctuates_downstream_flag_through_drive_stream() {
        #[derive(Default)]
        struct BareWordStream;
        impl StreamFeed for BareWordStream {
            fn feed(&mut self, _: &[f32]) -> Result<(), String> {
                Ok(())
            }
            fn finalize(&mut self) -> Result<String, String> {
                Ok("Ship it".into())
            }
            fn partial(&self) -> Partial {
                Partial::default()
            }
        }

        for flag in [false, true] {
            let (engine, commands) = TranscriptionEngine::for_test();
            let mut stream = engine.begin().expect("stream opens");
            stream.set_punctuates_downstream(flag);
            let _pending = engine
                .finish_with(
                    Some(stream),
                    vec![0.1; 160],
                    Box::new(|_, _| Ok(String::new().into())),
                )
                .expect("finish queued");
            let id = match commands.try_recv() {
                Ok(Command::Begin { stream, .. }) => stream,
                _ => panic!("expected Begin"),
            };
            let mut fake = BareWordStream;
            let mut deferred = VecDeque::new();
            let mut stats = FeedStats::default();
            let stalled = AtomicBool::new(false);
            let ended = drive_stream(
                id,
                &mut fake,
                &commands,
                &stalled,
                None,
                &mut deferred,
                &mut stats,
            );
            match ended {
                StreamEnd::Finished {
                    result,
                    punctuates_downstream,
                    ..
                } => {
                    assert_eq!(punctuates_downstream, flag);
                    let checked = result
                        .and_then(|text| check_closing_mark(text, true, punctuates_downstream));
                    if flag {
                        assert_eq!(checked, Ok("Ship it".into()));
                    } else {
                        assert!(checked.is_err());
                    }
                }
                _ => panic!("expected Finished"),
            }
        }
    }
}
