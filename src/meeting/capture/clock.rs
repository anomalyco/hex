//! Places microphone chunks on the meeting's shared capture clock by when
//! they were captured, not when the source's loop got to them.
//!
//! The track writer pads a source back onto the timeline when a packet
//! arrives over a second later than the samples it already holds explain.
//! A loop held up (opening another input, asking Core Audio which inputs the
//! call app records from) receives the chunks that queued meanwhile all at
//! once; stamped as they are received, they looked like an outage, the
//! writer padded silence that was never missing, and every later microphone
//! sample sat that far behind the system track, out of reach of echo
//! suppression (#3106).

use crate::audio::CaptureInstant;

/// One input stream's capture times mapped onto the meeting clock. Only
/// differences between one stream's own timestamps are used, so it holds
/// whatever clock that stream reports; a reopened or switched input starts a
/// new one.
#[derive(Debug, Default)]
pub(super) struct CaptureClock {
    /// The smallest delivery delay seen: meeting-clock receipt less capture
    /// time, in nanoseconds.
    offset_ns: Option<i128>,
    /// Whether this stream delivered its first packet; a new clock is a new
    /// stream, and its first packet follows a break on the track.
    started: bool,
}

impl CaptureClock {
    /// Whether the packet about to be delivered is this stream's first: the
    /// writer pads the break before it however short (#3926). True once.
    pub(super) fn starts_stream(&mut self) -> bool {
        !std::mem::replace(&mut self.started, true)
    }

    /// The meeting-clock time, in microseconds, of a chunk captured through
    /// `captured` and received at `received_us`. Never later than its receipt;
    /// a chunk that waited in the stream's queue keeps its capture time.
    pub(super) fn arrival_us(&mut self, captured: CaptureInstant, received_us: u64) -> u64 {
        if captured == CaptureInstant::ZERO {
            return received_us;
        }
        let captured = i128::from(captured.as_nanos());
        let received = i128::from(received_us) * 1_000;
        let delay = received - captured;
        let offset = self.offset_ns.map_or(delay, |offset| offset.min(delay));
        self.offset_ns = Some(offset);
        ((captured + offset) / 1_000).clamp(0, i128::from(received_us)) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_ms(ms: u64) -> CaptureInstant {
        CaptureInstant::from_nanos(5_000_000_000 + ms * 1_000_000)
    }

    #[test]
    fn chunks_that_queued_behind_a_stalled_loop_keep_their_capture_times() {
        let mut clock = CaptureClock::default();
        // 100 ms chunks, each received 10 ms after it was captured.
        assert_eq!(clock.arrival_us(at_ms(100), 110_000), 110_000);
        assert_eq!(clock.arrival_us(at_ms(200), 210_000), 210_000);
        // The loop stalls 1.3 s; the chunks captured meanwhile come at once.
        for (index, captured) in (300..=1_500).step_by(100).enumerate() {
            let received = 1_510_000 + index as u64 * 50;
            assert_eq!(
                clock.arrival_us(at_ms(captured), received),
                (captured + 10) * 1_000
            );
        }
    }

    #[test]
    fn a_late_first_chunk_is_corrected_by_a_faster_later_one() {
        let mut clock = CaptureClock::default();
        assert_eq!(clock.arrival_us(at_ms(100), 400_000), 400_000);
        assert_eq!(clock.arrival_us(at_ms(200), 205_000), 205_000);
        assert_eq!(clock.arrival_us(at_ms(300), 900_000), 305_000);
    }

    #[test]
    fn only_a_new_streams_first_packet_follows_a_break() {
        let mut clock = CaptureClock::default();
        assert!(clock.starts_stream());
        assert!(!clock.starts_stream());
        // A switched or reopened input starts a new clock, and a new stream.
        clock = CaptureClock::default();
        assert!(clock.starts_stream());
    }

    #[test]
    fn a_stream_without_timestamps_never_stamps_ahead_of_receipt() {
        let mut clock = CaptureClock::default();
        assert_eq!(clock.arrival_us(CaptureInstant::ZERO, 50_000), 50_000);
        assert_eq!(clock.arrival_us(CaptureInstant::ZERO, 150_000), 150_000);
        // A clock that jumps ahead is never placed past its receipt.
        assert_eq!(clock.arrival_us(at_ms(10_000), 250_000), 250_000);
    }
}
