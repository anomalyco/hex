//! The timeline edits the original movie clock. The legacy Clip mirrors it in
//! milliseconds for poster lookup, contact sheets and transcript filtering.

use super::super::{Clip, Editor, PLAY_STEP};
use super::Recording;
use super::shell::Action;
use super::timeline::{Event, Target};
use crate::desktop::i18n::tr;
use rune::{Phase, PlayerState, Tx};
use std::time::Duration;

impl Editor {
    pub(super) fn transport_action(&mut self, action: Action, tx: &mut Tx) {
        if let Action::Zoom(zoom) = action {
            let width = self.layout().strip[2];
            if let Some(r) = &mut self.recording {
                r.hover = None;
                r.edit.set_zoom(zoom);
                r.pan_us = r.geometry(width).centered(r.edit.time_us());
            }
            return;
        }
        let (Some(r), Some(clip)) = (&mut self.recording, &mut self.clip) else {
            return;
        };
        match action {
            Action::Rename(stem) => r.edit.set_file_stem(stem),
            Action::Loop => r.edit.toggle_loop(),
            Action::Rate => {
                r.edit.cycle_speed();
                if let Some(player) = &clip.player {
                    player.set_rate(r.rate());
                }
                r.apply_audio(clip);
            }
            Action::PlayPause if clip.playing => {
                r.sync_playhead(clip);
                clip.pause();
                r.mirror(clip);
                r.follow();
            }
            Action::PlayPause => {
                r.hover = None;
                let last = r.edit.frame_at_us(r.edit.trim_end_us().saturating_sub(1));
                if r.edit.current_frame() >= last {
                    r.edit.seek_us(r.edit.trim_start_us());
                    r.follow();
                }
                r.play(clip);
                tx.wake_after(Duration::ZERO);
            }
            Action::Reset => {
                if r.edit.layers.changed() {
                    r.invalidate_picture(tx);
                }
                r.edit.reset();
                r.pan_us = 0;
                r.hover = None;
                r.keyboard = false;
                r.seek(clip);
                if let Some(player) = &clip.player {
                    player.set_rate(1.0);
                }
                r.apply_audio(clip);
                self.failed = None;
                self.note = None;
            }
            _ => {}
        }
    }

    pub(in super::super) fn poll_recording(&mut self, tx: &mut Tx) -> bool {
        if !self.on {
            return false;
        }
        #[cfg(target_os = "macos")]
        let picture_changed = self.poll_picture();
        let overlay = self.overlay.clone();
        let width = self.layout().strip[2];
        let (Some(r), Some(clip)) = (&mut self.recording, &mut self.clip) else {
            return false;
        };
        let mut moved = r.refresh_media(clip, tx);
        #[cfg(target_os = "macos")]
        {
            moved |= picture_changed;
        }
        moved |= r.poll_frames(clip, width, overlay.as_ref());
        if !clip.playing {
            return moved;
        }
        let Some(player) = &clip.player else {
            return moved;
        };
        let at = match player.state() {
            PlayerState::Failed(_) => {
                clip.live = false;
                clip.pause();
                self.note(tr("Couldn't play recording").to_owned(), tx);
                return true;
            }
            _ if player.is_seeking() => {
                tx.wake_after(PLAY_STEP);
                return moved;
            }
            PlayerState::Ended => r.edit.trim_end_us(),
            _ => (player.time() * 1_000_000.0).round() as u64,
        };
        let [start, end] = r.edit.trim();
        let old = r.edit.time_us();
        if at >= end {
            if r.edit.looping() {
                r.set(Target::Playhead, start);
                r.play(clip);
            } else {
                r.set(Target::Playhead, end.saturating_sub(1));
                r.seek(clip);
            }
            moved = true;
        } else {
            r.set(Target::Playhead, at);
            r.mirror(clip);
        }
        r.follow();
        if clip.playing {
            tx.wake_after(PLAY_STEP)
        }
        moved || old != r.edit.time_us()
    }

    pub(super) fn recording_timeline(&mut self, event: Event, tx: &mut Tx) {
        if matches!(
            event,
            Event::Drag {
                phase: Phase::Down,
                ..
            }
        ) {
            self.keys();
        }
        let (Some(r), Some(clip)) = (&mut self.recording, &mut self.clip) else {
            return;
        };
        if !self.on || r.open.is_some() || self.saving.is_some() {
            return;
        }
        tx.instant();
        match event {
            Event::Hover(at) => {
                r.keyboard = false;
                if r.drag.is_none() {
                    r.hover = at;
                }
                return;
            }
            Event::Pan(left) => {
                r.hover = None;
                r.pan_us = left;
                return;
            }
            Event::Set(target, at) => {
                r.keyboard = true;
                r.set(target, at);
                r.follow();
            }
            Event::Drag {
                target,
                at_us,
                phase,
                cancelled,
            } => {
                r.keyboard = false;
                if phase == Phase::Down {
                    r.sync_playhead(clip);
                    r.drag = Some((r.edit.clone(), clip.playing));
                }
                if r.drag.is_none() {
                    return;
                }
                if phase == Phase::Up
                    && let Some((before, playing)) = r.drag.take()
                    && cancelled
                {
                    r.edit = before;
                    r.seek(clip);
                    if playing {
                        r.play(clip);
                        tx.wake_after(Duration::ZERO);
                    }
                    return;
                }
                r.set(target, at_us);
            }
        }
        r.hover = None;
        r.seek(clip);
    }

    pub(super) fn recording_step(
        &mut self,
        target: Target,
        forward: bool,
        second: bool,
        tx: &mut Tx,
    ) {
        let (Some(r), Some(clip)) = (&mut self.recording, &self.clip) else {
            return;
        };
        r.sync_playhead(clip);
        let [start, end] = r.edit.trim();
        let at = match target {
            Target::Playhead => {
                let delta = if forward { 1 } else { -1 };
                if second {
                    r.edit.step_seconds(delta);
                } else {
                    r.edit.step_frames(delta);
                }
                return self.finish_recording_step(tx);
            }
            Target::Start => start,
            Target::End => end,
        };
        let next = if second {
            if forward {
                at.saturating_add(1_000_000)
            } else {
                at.saturating_sub(1_000_000)
            }
        } else if forward {
            r.edit.frame_span_us(r.edit.frame_at_us(at))[1]
        } else {
            r.edit
                .frame_time_us(r.edit.frame_at_us(at.saturating_sub(1)))
        };
        self.recording_timeline(Event::Set(target, next), tx);
    }

    pub(super) fn mark_boundary(&mut self, start: bool, tx: &mut Tx) {
        let (Some(r), Some(clip)) = (&mut self.recording, &self.clip) else {
            return;
        };
        r.sync_playhead(clip);
        if start {
            r.edit.mark_in();
        } else {
            r.edit.mark_out();
        }
        self.finish_recording_step(tx);
    }

    fn finish_recording_step(&mut self, tx: &mut Tx) {
        let (Some(r), Some(clip)) = (&mut self.recording, &mut self.clip) else {
            return;
        };
        r.keyboard = true;
        r.hover = None;
        r.follow();
        r.seek(clip);
        tx.instant();
    }
}

impl Recording {
    pub(super) fn invalidate_picture(&mut self, tx: &mut Tx) {
        // Dropping Frames cancels outstanding strip, hover and precision batches.
        self.frames = None;
        self.hover = None;
        #[cfg(target_os = "macos")]
        self.picture.invalidate();
        tx.instant();
        tx.request_poll();
    }

    /// Input can arrive between polls. An outstanding seek already has a
    /// newer target in EditState than the frame the player is displaying.
    pub(super) fn sync_playhead(&mut self, clip: &Clip) {
        if clip.playing
            && let Some(player) = &clip.player
            && !player.is_seeking()
        {
            match player.state() {
                PlayerState::Playing => self.sync_time(player.time()),
                PlayerState::Ended => self.edit.seek_us(self.edit.trim_end_us().saturating_sub(1)),
                _ => {}
            }
        }
    }

    pub(super) fn sync_time(&mut self, seconds: f64) {
        if seconds.is_finite() {
            let at = (seconds * 1_000_000.0).round() as u64;
            // seek_us permits the exclusive out point; a live sample must
            // stay inside the kept span.
            self.edit
                .seek_us(at.min(self.edit.trim_end_us().saturating_sub(1)));
        }
    }

    fn set(&mut self, target: Target, at: u64) {
        match target {
            Target::Playhead => self.edit.seek_us(at),
            Target::Start => self.edit.set_trim_start_us(at),
            Target::End => self.edit.set_trim_end_us(at),
        }
    }

    fn span(&self) -> u64 {
        ((self.edit.duration_us() as f64 / f64::from(self.edit.zoom())).round() as u64).max(1)
    }

    fn follow(&mut self) {
        let span = self.span();
        if !(self.pan_us..=self.pan_us.saturating_add(span)).contains(&self.edit.time_us()) {
            self.pan_us = self
                .edit
                .time_us()
                .saturating_sub(span / 2)
                .min(self.edit.duration_us() - span);
        }
    }

    pub(super) fn mirror(&self, clip: &mut Clip) {
        let [start, end] = self.edit.trim();
        clip.trim = [start / 1000, end.div_ceil(1000)];
        clip.at_ms = self.edit.time_us() / 1000;
        clip.shown = clip.frame_at(clip.at_ms);
    }

    pub(super) fn seek(&self, clip: &mut Clip) {
        if clip.playing {
            clip.pause();
        }
        self.mirror(clip);
        clip.moved = true;
        if let Some(player) = &clip.player {
            #[cfg(target_os = "macos")]
            self.seek_audio();
            player.seek(self.edit.time_us().min(self.edit.trim_end_us() - 1) as f64 / 1_000_000.0);
        }
    }

    pub(super) fn play(&self, clip: &mut Clip) {
        self.mirror(clip);
        if let Some(player) = &clip.player {
            #[cfg(target_os = "macos")]
            self.seek_audio();
            clip.playing = true;
            clip.live = true;
            clip.moved = true;
            player.seek(self.edit.time_us() as f64 / 1_000_000.0);
            player.set_rate(self.rate());
            player.play();
        }
    }
}
