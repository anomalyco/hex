//! AAP control protocol framing on BR/EDR L2CAP PSM `0x1001` (`SOCK_SEQPACKET`):
//! opening handshake, `SET_SPECIFIC_FEATURES` (`0x004D` + `1.5 s` firmware
//! fallback), `REQUEST_NOTIFICATIONS` (`0x000F`), and `DOAP_MODE` ON/OFF.

#![deny(unsafe_code)]

use std::time::{Duration, Instant};

pub(super) const AAP_STEP_TIMEOUT: Duration = Duration::from_millis(2_000);
pub(super) const FEATURES_ACK_FALLBACK: Duration = Duration::from_millis(1_500);

pub(super) const HANDSHAKE: [u8; 16] = [
    0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
pub(super) const HANDSHAKE_ACK_PREFIX: [u8; 4] = [0x01, 0x00, 0x04, 0x00];

pub(super) const SET_SPECIFIC_FEATURES: [u8; 14] = [
    0x04, 0x00, 0x04, 0x00, 0x4d, 0x00, 0xd7, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
pub(super) const FEATURES_ACK_PREFIX: [u8; 6] = [0x04, 0x00, 0x04, 0x00, 0x2b, 0x00];

pub(super) const REQUEST_NOTIFICATIONS: [u8; 11] = [
    0x04, 0x00, 0x04, 0x00, 0x0f, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff,
];

pub(super) const DOAP_MODE_ON: [u8; 11] = [
    0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x13, 0x01, 0x00, 0x00, 0x00,
];
pub(super) const DOAP_MODE_OFF: [u8; 11] = [
    0x04, 0x00, 0x04, 0x00, 0x09, 0x00, 0x13, 0x02, 0x00, 0x00, 0x00,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AapProgress {
    Waiting,
    Send(&'static [u8]),
    SendAndReady(&'static [u8]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AapError {
    HandshakeTimeout,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    WaitingHandshakeAck { deadline: Instant },
    WaitingFeaturesAck { deadline: Instant },
    Ready,
}

/// Pure step machine for the AAP control channel handshake on PSM `0x1001`.
#[derive(Clone, Debug)]
pub(super) struct AapHandshake {
    phase: Phase,
}

impl AapHandshake {
    pub fn start(now: Instant) -> (Self, &'static [u8]) {
        (
            Self {
                phase: Phase::WaitingHandshakeAck {
                    deadline: now + AAP_STEP_TIMEOUT,
                },
            },
            &HANDSHAKE,
        )
    }

    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        matches!(self.phase, Phase::Ready)
    }

    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::WaitingHandshakeAck { deadline } | Phase::WaitingFeaturesAck { deadline } => {
                Some(deadline)
            }
            Phase::Ready => None,
        }
    }

    pub fn on_pdu(&mut self, now: Instant, pdu: &[u8]) -> AapProgress {
        match self.phase {
            Phase::WaitingHandshakeAck { .. } => {
                if pdu.starts_with(&HANDSHAKE_ACK_PREFIX) {
                    self.phase = Phase::WaitingFeaturesAck {
                        deadline: now + FEATURES_ACK_FALLBACK,
                    };
                    AapProgress::Send(&SET_SPECIFIC_FEATURES)
                } else {
                    AapProgress::Waiting
                }
            }
            Phase::WaitingFeaturesAck { .. } => {
                if pdu.starts_with(&FEATURES_ACK_PREFIX) {
                    self.phase = Phase::Ready;
                    AapProgress::SendAndReady(&REQUEST_NOTIFICATIONS)
                } else {
                    // Unrelated battery/ANC/ear-detection reports are ignored cleanly.
                    AapProgress::Waiting
                }
            }
            Phase::Ready => AapProgress::Waiting,
        }
    }

    pub fn on_timeout(&mut self, now: Instant) -> Result<AapProgress, AapError> {
        match self.phase {
            Phase::WaitingHandshakeAck { deadline } if now >= deadline => {
                Err(AapError::HandshakeTimeout)
            }
            Phase::WaitingFeaturesAck { deadline } if now >= deadline => {
                // Older AirPods firmware omits `0x002B` feature ack; proceed after 1,500 ms.
                self.phase = Phase::Ready;
                Ok(AapProgress::SendAndReady(&REQUEST_NOTIFICATIONS))
            }
            _ => Ok(AapProgress::Waiting),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_handshake_ignores_interleaved_sensor_packets_and_arms() {
        let t0 = Instant::now();
        let (mut hs, first) = AapHandshake::start(t0);
        assert_eq!(first, &HANDSHAKE);

        // Interleaved 1,200 B battery/ear packet before handshake ack is ignored.
        let mut battery = vec![0x04, 0x00, 0x04, 0x00, 0x04, 0x00];
        battery.resize(1_200, 0xAA);
        assert_eq!(hs.on_pdu(t0, &battery), AapProgress::Waiting);

        assert_eq!(
            hs.on_pdu(t0, &[0x01, 0x00, 0x04, 0x00, 0x00, 0x00]),
            AapProgress::Send(&SET_SPECIFIC_FEATURES)
        );
        assert_eq!(hs.on_pdu(t0, &battery), AapProgress::Waiting);
        assert_eq!(
            hs.on_pdu(t0, &[0x04, 0x00, 0x04, 0x00, 0x2b, 0x00, 0xd7, 0x00]),
            AapProgress::SendAndReady(&REQUEST_NOTIFICATIONS)
        );
        assert!(hs.is_ready());
        assert_eq!(hs.deadline(), None);
    }

    #[test]
    fn missing_features_ack_falls_back_after_1500ms_and_missing_handshake_fails() {
        let t0 = Instant::now();
        let (mut hs, _) = AapHandshake::start(t0);
        assert_eq!(
            hs.on_timeout(t0 + AAP_STEP_TIMEOUT),
            Err(AapError::HandshakeTimeout)
        );

        let (mut hs, _) = AapHandshake::start(t0);
        assert_eq!(
            hs.on_pdu(t0, &[0x01, 0x00, 0x04, 0x00]),
            AapProgress::Send(&SET_SPECIFIC_FEATURES)
        );
        assert_eq!(
            hs.on_timeout(t0 + Duration::from_millis(1_499)),
            Ok(AapProgress::Waiting)
        );
        assert_eq!(
            hs.on_timeout(t0 + FEATURES_ACK_FALLBACK),
            Ok(AapProgress::SendAndReady(&REQUEST_NOTIFICATIONS))
        );
        assert!(hs.is_ready());
    }
}
