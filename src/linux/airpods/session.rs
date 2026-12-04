//! Pure clock-driven AirPods DoAP session state machine: warm-armed idle
//! (`DOAP_MODE` OFF), `90 ms` mode settle, `500 ms` start/stop deadlines, 1×
//! refusal/cancel retry, `[750, 1500, 3000] ms -> Parked` multipoint backoff,
//! and suspend/resume teardown.

#![deny(unsafe_code)]

use std::time::{Duration, Instant};

use super::TargetDevice;
use super::aap::{DOAP_MODE_OFF, DOAP_MODE_ON};
use super::doap::DoapHandles;

pub(super) const MODE_SETTLE: Duration = Duration::from_millis(90);
pub(super) const START_TIMEOUT: Duration = Duration::from_millis(500);
pub(super) const STOP_TIMEOUT: Duration = Duration::from_millis(500);
pub(super) const UNSOLICITED_COOLDOWN: Duration = Duration::from_millis(500);
pub(super) const RESUME_SETTLE: Duration = Duration::from_millis(2_000);
const BACKOFF_MS: [u64; 3] = [750, 1_500, 3_000];

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum SessionEvent {
    BluezTarget(Option<TargetDevice>),
    DialSucceeded,
    DialFailed(bool),
    AapArmed,
    AttArmed(DoapHandles),
    ArmFailed,
    ChannelClosed,
    OpenStream,
    CloseStream,
    DoapStarted,
    AudioArrived,
    StartRefused,
    RemoteEnded,
    StemButton(u8),
    Sleep(bool),
    Tick,
    Shutdown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum SessionAction {
    StartDial(TargetDevice),
    CloseChannels,
    SendAap(&'static [u8]),
    SendAttStart(DoapHandles),
    SendAttStop(DoapHandles, u8),
    BeginDecoderBurst,
    FlushDecoderOnStop,
    ResetDecoderAll,
    FailActiveStream(&'static str),
    PublishState(Option<TargetDevice>, bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Offline,
    Dialing(u8),
    Backoff(u8, Instant),
    Parked,
    Arming(u8, bool),
    Armed(Option<Instant>),
    Settling(Instant, u8),
    Starting(Instant, u8),
    Streaming,
    Stopping(Instant),
    Sleeping(Option<Instant>),
}

pub(super) struct Session {
    state: State,
    known_target: Option<TargetDevice>,
    handles: Option<DoapHandles>,
    want_stream: bool,
    pub stem_presses: u64,
}

impl Session {
    pub fn new() -> Self {
        Self {
            state: State::Offline,
            known_target: None,
            handles: None,
            want_stream: false,
            stem_presses: 0,
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        match self.state {
            State::Backoff(_, t)
            | State::Settling(t, _)
            | State::Starting(t, _)
            | State::Stopping(t) => Some(t),
            State::Sleeping(t) => t,
            _ => None,
        }
    }

    pub fn is_streaming_or_starting(&self) -> bool {
        matches!(self.state, State::Starting(_, _) | State::Streaming)
    }

    pub fn step(&mut self, now: Instant, event: SessionEvent) -> Vec<SessionAction> {
        let mut out = Vec::new();
        match event {
            SessionEvent::BluezTarget(next) => self.on_bluez_target(next, &mut out),
            SessionEvent::OpenStream => self.on_open_stream(now, &mut out),
            SessionEvent::CloseStream => self.on_close_stream(now, &mut out),
            SessionEvent::DialSucceeded => {
                if let State::Dialing(a) = self.state {
                    self.handles = None;
                    self.state = State::Arming(a, false);
                }
            }
            SessionEvent::AapArmed => self.on_arm_piece(now, true, None, &mut out),
            SessionEvent::AttArmed(h) => self.on_arm_piece(now, false, Some(h), &mut out),
            SessionEvent::DialFailed(u) => {
                self.on_link_loss(now, u, "AirPods L2CAP connection failed", &mut out);
            }
            SessionEvent::ArmFailed => {
                self.on_link_loss(now, false, "AirPods DoAP arming failed", &mut out);
            }
            SessionEvent::ChannelClosed => {
                self.on_link_loss(now, false, "AirPods L2CAP channel closed", &mut out);
            }
            SessionEvent::DoapStarted if matches!(self.state, State::Starting(_, _)) => {
                self.state = State::Streaming;
            }
            SessionEvent::AudioArrived => self.on_audio_arrived(now, &mut out),
            SessionEvent::StartRefused => {
                self.on_start_failure(now, "AirPods refused microphone start", &mut out);
            }
            SessionEvent::RemoteEnded => self.on_remote_ended(now, &mut out),
            SessionEvent::StemButton(_) if matches!(self.state, State::Streaming) => {
                self.stem_presses += 1;
            }
            SessionEvent::Sleep(true) => self.teardown(true, &mut out),
            SessionEvent::Sleep(false) => self.state = State::Sleeping(Some(now + RESUME_SETTLE)),
            SessionEvent::Shutdown => self.teardown(false, &mut out),
            SessionEvent::Tick => self.on_tick(now, &mut out),
            SessionEvent::DoapStarted | SessionEvent::StemButton(_) => {}
        }
        out
    }

    fn on_bluez_target(&mut self, next: Option<TargetDevice>, out: &mut Vec<SessionAction>) {
        let Some(dev) = next else {
            self.known_target = None;
            if !matches!(self.state, State::Offline) {
                self.reset_channels(out);
                if std::mem::take(&mut self.want_stream) {
                    out.push(SessionAction::FailActiveStream("AirPods disconnected"));
                }
                if !matches!(self.state, State::Sleeping(_)) {
                    self.state = State::Offline;
                }
                out.push(SessionAction::PublishState(None, false));
            }
            return;
        };
        let changed = self.known_target.as_ref().map(|d| d.address) != Some(dev.address);
        let redial = matches!(self.state, State::Offline | State::Parked);
        self.known_target = Some(dev.clone());
        if !matches!(self.state, State::Sleeping(_)) && (changed || redial) {
            if !redial {
                self.reset_channels(out);
            }
            self.state = State::Dialing(0);
            out.push(SessionAction::PublishState(Some(dev.clone()), false));
            out.push(SessionAction::StartDial(dev));
        }
    }

    fn on_open_stream(&mut self, now: Instant, out: &mut Vec<SessionAction>) {
        self.want_stream = true;
        match self.state {
            State::Armed(_) | State::Stopping(_) => self.enter_settling(now, 1, out),
            State::Parked => self.dial_known(0, out),
            State::Backoff(a, _) => self.dial_known(a, out),
            State::Offline | State::Sleeping(_) => {
                self.want_stream = false;
                out.push(SessionAction::FailActiveStream("AirPods unavailable"));
            }
            _ => {}
        }
    }

    fn on_close_stream(&mut self, now: Instant, out: &mut Vec<SessionAction>) {
        self.want_stream = false;
        match self.state {
            State::Settling(_, _) => self.enter_armed(out),
            State::Starting(_, _) | State::Streaming => {
                if let Some(h) = self.handles {
                    self.state = State::Stopping(now + STOP_TIMEOUT);
                    out.push(SessionAction::FlushDecoderOnStop);
                    out.push(SessionAction::SendAttStop(h, 0x00));
                }
            }
            _ => {}
        }
    }

    fn on_arm_piece(
        &mut self,
        now: Instant,
        aap_done: bool,
        att_h: Option<DoapHandles>,
        out: &mut Vec<SessionAction>,
    ) {
        let State::Arming(a, mut aap_ready) = self.state else {
            return;
        };
        aap_ready |= aap_done;
        self.handles = att_h.or(self.handles);
        if aap_ready && self.handles.is_some() {
            out.push(SessionAction::PublishState(self.known_target.clone(), true));
            self.finish_stopping(now, out);
        } else {
            self.state = State::Arming(a, aap_ready);
        }
    }

    fn on_link_loss(
        &mut self,
        now: Instant,
        unsupported: bool,
        reason: &'static str,
        out: &mut Vec<SessionAction>,
    ) {
        let attempt = match self.state {
            State::Dialing(a) | State::Arming(a, _) => a,
            State::Offline | State::Backoff(_, _) | State::Parked | State::Sleeping(_) => return,
            _ => 0,
        };
        self.handles = None;
        out.extend([SessionAction::CloseChannels, SessionAction::ResetDecoderAll]);
        if std::mem::take(&mut self.want_stream) {
            out.push(SessionAction::FailActiveStream(reason));
        }
        self.state = match (!unsupported)
            .then(|| BACKOFF_MS.get(usize::from(attempt)))
            .flatten()
        {
            Some(&ms) => State::Backoff(attempt + 1, now + Duration::from_millis(ms)),
            None => State::Parked,
        };
        out.push(SessionAction::PublishState(
            self.known_target.clone(),
            false,
        ));
    }

    fn on_audio_arrived(&mut self, now: Instant, out: &mut Vec<SessionAction>) {
        if matches!(self.state, State::Starting(_, _)) {
            self.state = State::Streaming;
        } else if let (State::Armed(last), Some(h)) = (self.state, self.handles)
            && last.is_none_or(|t| now.saturating_duration_since(t) >= UNSOLICITED_COOLDOWN)
        {
            self.state = State::Armed(Some(now));
            out.push(SessionAction::SendAttStop(h, 0x06));
            out.push(SessionAction::SendAap(&DOAP_MODE_OFF));
        }
    }

    fn on_start_failure(&mut self, now: Instant, msg: &'static str, out: &mut Vec<SessionAction>) {
        let (State::Settling(_, tries) | State::Starting(_, tries)) = self.state else {
            return;
        };
        if tries < 2 {
            out.push(SessionAction::BeginDecoderBurst);
            self.enter_settling(now, tries + 1, out);
        } else {
            self.want_stream = false;
            self.enter_armed(out);
            out.push(SessionAction::FailActiveStream(msg));
        }
    }

    fn on_remote_ended(&mut self, now: Instant, out: &mut Vec<SessionAction>) {
        match self.state {
            State::Settling(_, _) | State::Starting(_, _) => {
                self.on_start_failure(now, "AirPods cancelled microphone start", out);
            }
            State::Streaming => {
                self.want_stream = false;
                self.enter_armed(out);
                out.push(SessionAction::FailActiveStream("AirPods ended stream"));
            }
            State::Stopping(_) => self.finish_stopping(now, out),
            _ => {}
        }
    }

    fn on_tick(&mut self, now: Instant, out: &mut Vec<SessionAction>) {
        match self.state {
            State::Backoff(a, at) if now >= at => self.dial_known(a, out),
            State::Settling(at, tries) if now >= at => {
                if let Some(h) = self.handles {
                    self.state = State::Starting(now + START_TIMEOUT, tries);
                    out.push(SessionAction::BeginDecoderBurst);
                    out.push(SessionAction::SendAttStart(h));
                }
            }
            State::Starting(at, _) if now >= at => {
                self.on_start_failure(now, "AirPods microphone start timed out", out);
            }
            State::Stopping(at) if now >= at => self.finish_stopping(now, out),
            State::Sleeping(Some(at)) if now >= at => match self.known_target.clone() {
                Some(dev) => {
                    self.state = State::Dialing(0);
                    out.push(SessionAction::PublishState(Some(dev.clone()), false));
                    out.push(SessionAction::StartDial(dev));
                }
                None => self.state = State::Offline,
            },
            _ => {}
        }
    }

    fn enter_settling(&mut self, now: Instant, tries: u8, out: &mut Vec<SessionAction>) {
        self.state = State::Settling(now + MODE_SETTLE, tries);
        out.push(SessionAction::SendAap(&DOAP_MODE_ON));
    }

    fn enter_armed(&mut self, out: &mut Vec<SessionAction>) {
        self.state = State::Armed(None);
        out.push(SessionAction::SendAap(&DOAP_MODE_OFF));
    }

    fn dial_known(&mut self, attempt: u8, out: &mut Vec<SessionAction>) {
        if let Some(dev) = self.known_target.clone() {
            self.state = State::Dialing(attempt);
            out.push(SessionAction::StartDial(dev));
        }
    }

    fn finish_stopping(&mut self, now: Instant, out: &mut Vec<SessionAction>) {
        if self.want_stream {
            self.enter_settling(now, 1, out);
        } else {
            self.enter_armed(out);
        }
    }

    fn reset_channels(&mut self, out: &mut Vec<SessionAction>) {
        match self.state {
            State::Starting(_, _) | State::Streaming | State::Stopping(_) => {
                if let Some(h) = self.handles.take() {
                    out.push(SessionAction::SendAttStop(h, 0x00));
                }
                out.push(SessionAction::SendAap(&DOAP_MODE_OFF));
            }
            State::Settling(_, _) | State::Armed(_) => {
                out.push(SessionAction::SendAap(&DOAP_MODE_OFF));
            }
            _ => {}
        }
        self.handles = None;
        out.extend([SessionAction::CloseChannels, SessionAction::ResetDecoderAll]);
    }

    fn teardown(&mut self, sleeping: bool, out: &mut Vec<SessionAction>) {
        self.reset_channels(out);
        if std::mem::take(&mut self.want_stream) {
            let why = if sleeping {
                "system suspending"
            } else {
                "AirPods direct capture disabled"
            };
            out.push(SessionAction::FailActiveStream(why));
        }
        out.push(SessionAction::PublishState(None, false));
        self.state = if sleeping {
            State::Sleeping(None)
        } else {
            State::Offline
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::airpods::BdAddr;

    const HANDLES: DoapHandles = DoapHandles {
        start: 7,
        stop: 10,
        send_data: 13,
        event: 16,
    };

    fn dev() -> TargetDevice {
        TargetDevice::new(BdAddr::parse("AA:BB:CC:DD:EE:FF").unwrap(), "AirPods Pro")
    }

    #[test]
    fn happy_path_retry_on_refusal_stem_non_abort_multipoint_park_and_sleep() {
        let t0 = Instant::now();
        let mut s = Session::new();

        assert!(
            s.step(t0, SessionEvent::BluezTarget(Some(dev())))
                .contains(&SessionAction::StartDial(dev()))
        );
        s.step(t0, SessionEvent::DialSucceeded);
        s.step(t0, SessionEvent::AapArmed);
        assert!(
            s.step(t0, SessionEvent::AttArmed(HANDLES))
                .contains(&SessionAction::SendAap(&DOAP_MODE_OFF))
        );

        assert_eq!(
            s.step(t0, SessionEvent::OpenStream),
            vec![SessionAction::SendAap(&DOAP_MODE_ON)]
        );
        let t1 = t0 + MODE_SETTLE;
        assert!(
            s.step(t1, SessionEvent::Tick)
                .contains(&SessionAction::SendAttStart(HANDLES))
        );

        assert!(
            s.step(t1 + Duration::from_millis(20), SessionEvent::StartRefused)
                .contains(&SessionAction::SendAap(&DOAP_MODE_ON))
        );
        let t2 = t1 + Duration::from_millis(20) + MODE_SETTLE;
        assert!(
            s.step(t2, SessionEvent::Tick)
                .contains(&SessionAction::SendAttStart(HANDLES))
        );

        s.step(t2 + Duration::from_millis(10), SessionEvent::DoapStarted);
        assert!(s.is_streaming_or_starting());
        assert!(
            s.step(t2 + Duration::from_millis(30), SessionEvent::StemButton(2))
                .is_empty()
        );
        assert_eq!(s.stem_presses, 1);

        assert!(
            s.step(t2 + Duration::from_millis(400), SessionEvent::CloseStream)
                .contains(&SessionAction::SendAttStop(HANDLES, 0x00))
        );
        assert_eq!(
            s.step(t2 + Duration::from_millis(430), SessionEvent::RemoteEnded),
            vec![SessionAction::SendAap(&DOAP_MODE_OFF)]
        );

        let mut now = t2 + Duration::from_secs(1);
        s.step(now, SessionEvent::ChannelClosed);
        for wait_ms in [750, 1_500, 3_000] {
            now += Duration::from_millis(wait_ms);
            assert!(
                s.step(now, SessionEvent::Tick)
                    .contains(&SessionAction::StartDial(dev()))
            );
            s.step(now, SessionEvent::DialFailed(false));
        }
        assert_eq!(s.next_deadline(), None);
        assert_eq!(
            s.step(now + Duration::from_secs(10), SessionEvent::OpenStream),
            vec![SessionAction::StartDial(dev())]
        );

        let sleep_at = now + Duration::from_secs(20);
        assert!(
            s.step(sleep_at, SessionEvent::Sleep(true))
                .contains(&SessionAction::CloseChannels)
        );
        s.step(
            sleep_at + Duration::from_secs(5),
            SessionEvent::Sleep(false),
        );
        assert!(
            s.step(sleep_at + Duration::from_secs(6), SessionEvent::Tick)
                .is_empty()
        );
        assert!(
            s.step(sleep_at + Duration::from_secs(7), SessionEvent::Tick)
                .contains(&SessionAction::StartDial(dev()))
        );
    }
}
