//! Zero-trust DoAP notification & command codec on PSM `0x001F`: `DoapHandles`,
//! `Send Data` (`0x01 0x00` slice walker with zero heap allocations), `Event`
//! (`Started`, `StreamingEnd`, `SiriCancel`, stem `Button`), `Stop` (`0x06`),
//! and `supported_codecs` Opus (`0x07`) check.

#![deny(unsafe_code)]

pub(super) const MAX_FRAMES_PER_NTF: usize = 8;
pub(super) const MAX_OPUS_FRAME_BYTES: usize = 94;

const ATT_HANDLE_VALUE_NTF: u8 = 0x1B;
const ATT_WRITE_CMD: u8 = 0x52;
const STREAM_MARKER: [u8; 2] = [0x01, 0x00];
const STARTED_SCORE_LE: [u8; 4] = [0x00, 0x00, 0x80, 0xbf]; // -1.0f32
const STREAM_ID: u16 = 0x0001;
const OPUS_CODEC_ID: u8 = 0x07;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DoapHandles {
    pub start: u16,
    pub stop: u16,
    pub send_data: u16,
    pub event: u16,
}

impl DoapHandles {
    pub fn encode_start(self) -> [u8; 5] {
        let [lo, hi] = self.start.to_le_bytes();
        [ATT_WRITE_CMD, lo, hi, 0x01, 0x00]
    }

    pub fn encode_stop(self, reason: u8) -> [u8; 6] {
        let [lo, hi] = self.stop.to_le_bytes();
        [ATT_WRITE_CMD, lo, hi, 0x01, 0x00, reason]
    }
}

pub(super) fn supports_opus_stream_1(rest: &[u8]) -> bool {
    let Some((&streams, mut rest)) = rest.split_first() else {
        return false;
    };
    for _ in 0..streams {
        let Some(([s_lo, s_hi, list_len], after_hdr)) = rest.split_first_chunk::<3>() else {
            return false;
        };
        let stream_id = u16::from_le_bytes([*s_lo, *s_hi]);
        let Some((mut list, tail)) = after_hdr.split_at_checked(usize::from(*list_len)) else {
            return false;
        };
        rest = tail;
        while let Some(([codec, attr_len], after_codec)) = list.split_first_chunk::<2>() {
            let Some((_, next_list)) = after_codec.split_at_checked(usize::from(*attr_len)) else {
                return false;
            };
            if stream_id == STREAM_ID && *codec == OPUS_CODEC_ID {
                return true;
            }
            list = next_list;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct OpusFrame<'a> {
    pub frame_seq: u16,
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AudioNotification<'a> {
    pub pkt_seq: u8,
    frames: [Option<OpusFrame<'a>>; MAX_FRAMES_PER_NTF],
    count: usize,
    pub dropped_frames: usize,
    pub malformed_frames: usize,
}

impl<'a> AudioNotification<'a> {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn iter(&self) -> impl Iterator<Item = OpusFrame<'a>> + '_ {
        self.frames[..self.count].iter().filter_map(|slot| *slot)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DoapEvent {
    Started,
    StreamingEnd,
    SiriCancel,
    Button(u8),
    Other(u8),
}

// Deliberately stack-resident (8 slice slots = 224 B) so 50 Hz Send Data
// notifications parse with zero heap allocations.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DoapNotification<'a> {
    Audio(AudioNotification<'a>),
    Event(DoapEvent),
    Stopped { reason: u8 },
}

pub(super) fn parse_notification<'a>(
    handles: DoapHandles,
    pdu: &'a [u8],
) -> Option<DoapNotification<'a>> {
    if pdu.first().copied() != Some(ATT_HANDLE_VALUE_NTF) || pdu.len() < 3 {
        return None;
    }
    let handle = u16::from_le_bytes([pdu[1], pdu[2]]);
    let value = &pdu[3..];
    if handle == handles.send_data {
        parse_send_data(value).map(DoapNotification::Audio)
    } else if handle == handles.event {
        parse_event(value).map(DoapNotification::Event)
    } else if handle == handles.stop {
        parse_stop(value).map(|reason| DoapNotification::Stopped { reason })
    } else {
        None
    }
}

fn parse_send_data(value: &[u8]) -> Option<AudioNotification<'_>> {
    let ([m0, m1, pkt_seq, _len_lo, _len_hi], mut rest) = value.split_first_chunk::<5>()?;
    if [*m0, *m1] != STREAM_MARKER {
        return None;
    }
    let mut frames = [None; MAX_FRAMES_PER_NTF];
    let (mut count, mut dropped_frames, mut malformed_frames) = (0, 0, 0);

    while !rest.is_empty() {
        let Some(([_flag, _level, seq_lo, seq_hi, opus_len], after_hdr)) =
            rest.split_first_chunk::<5>()
        else {
            malformed_frames += 1;
            break;
        };
        let len = usize::from(*opus_len);
        let Some((data, next_rest)) = after_hdr.split_at_checked(len) else {
            malformed_frames += 1;
            break;
        };
        rest = next_rest;
        if !(1..=MAX_OPUS_FRAME_BYTES).contains(&len) {
            malformed_frames += 1;
            continue;
        }
        if count >= MAX_FRAMES_PER_NTF {
            dropped_frames += 1;
            continue;
        }
        frames[count] = Some(OpusFrame {
            frame_seq: u16::from_le_bytes([*seq_lo, *seq_hi]),
            data,
        });
        count += 1;
    }

    Some(AudioNotification {
        pkt_seq: *pkt_seq,
        frames,
        count,
        dropped_frames,
        malformed_frames,
    })
}

fn parse_event(value: &[u8]) -> Option<DoapEvent> {
    let ([m0, m1, code, len], after_hdr) = value.split_first_chunk::<4>()?;
    if [*m0, *m1] != STREAM_MARKER {
        return None;
    }
    let payload = after_hdr.get(..usize::from(*len))?;
    Some(match *code {
        0x02 if payload.len() >= 4 && payload[..4] == STARTED_SCORE_LE => DoapEvent::Started,
        0x03 => DoapEvent::StreamingEnd,
        0x05 => DoapEvent::SiriCancel,
        0x06 => DoapEvent::Button(payload.first().copied().unwrap_or(0)),
        other => DoapEvent::Other(other),
    })
}

fn parse_stop(value: &[u8]) -> Option<u8> {
    let ([m0, m1, reason], _) = value.split_first_chunk::<3>()?;
    ([*m0, *m1] == STREAM_MARKER).then_some(*reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDLES: DoapHandles = DoapHandles {
        start: 0x0007,
        stop: 0x000A,
        send_data: 0x000D,
        event: 0x0010,
    };

    #[test]
    fn send_data_ignores_spoofed_declared_len_and_enforces_frame_bounds() {
        let mut pdu = vec![0x1b, 0x0d, 0x00, 0x01, 0x00, 0x2a, 0xff, 0xff];
        pdu.extend_from_slice(&[0x80, 0xd5, 0x04, 0x01, 0x03, 0xb8, 0x10, 0x11]);
        pdu.extend_from_slice(&[0x00, 0x00, 0x05, 0x01, 0x00]);
        pdu.extend_from_slice(&[0x00, 0x00, 0x06, 0x01, 95]);
        pdu.extend_from_slice(&[0xb8; 95]);
        for i in 0..8_u16 {
            let [lo, hi] = (0x0107 + i).to_le_bytes();
            pdu.extend_from_slice(&[0x80, 0xc0, lo, hi, 0x03, 0xb8, 0xff, 0xfe]);
        }
        pdu.extend_from_slice(&[0x80, 0x00]);

        let Some(DoapNotification::Audio(audio)) = parse_notification(HANDLES, &pdu) else {
            panic!("expected audio notification");
        };
        assert_eq!(audio.pkt_seq, 0x2a);
        assert_eq!(audio.len(), 8);
        assert_eq!(audio.dropped_frames, 1);
        assert_eq!(audio.malformed_frames, 3);
        let first = audio.iter().next().unwrap();
        assert_eq!(first.frame_seq, 0x0104);
        assert_eq!(first.data, &[0xb8, 0x10, 0x11]);
    }

    #[test]
    fn parses_started_end_cancel_stem_button_and_stop_refusal() {
        assert_eq!(
            parse_notification(
                HANDLES,
                &[
                    0x1b, 0x10, 0x00, 0x01, 0x00, 0x02, 0x08, 0x00, 0x00, 0x80, 0xbf, 0, 0, 0, 0
                ]
            ),
            Some(DoapNotification::Event(DoapEvent::Started))
        );
        assert_eq!(
            parse_notification(HANDLES, &[0x1b, 0x10, 0x00, 0x01, 0x00, 0x03, 0x00]),
            Some(DoapNotification::Event(DoapEvent::StreamingEnd))
        );
        assert_eq!(
            parse_notification(HANDLES, &[0x1b, 0x10, 0x00, 0x01, 0x00, 0x05, 0x00]),
            Some(DoapNotification::Event(DoapEvent::SiriCancel))
        );
        assert_eq!(
            parse_notification(HANDLES, &[0x1b, 0x10, 0x00, 0x01, 0x00, 0x06, 0x01, 0x02]),
            Some(DoapNotification::Event(DoapEvent::Button(0x02)))
        );
        assert_eq!(
            parse_notification(HANDLES, &[0x1b, 0x0a, 0x00, 0x01, 0x00, 0x06]),
            Some(DoapNotification::Stopped { reason: 0x06 })
        );
    }
}
