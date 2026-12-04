//! Background worker loop driving `Session`, `AapHandshake`, `ArmingWalk`,
//! `DecoderSession`, and the two `SOCK_SEQPACKET` `Channel`s.

#![deny(unsafe_code)]

use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use crate::audio::hex_microphone::CaptureFeed;
use crate::audio::{CaptureInstant, StreamError};

use super::aap::{AapHandshake, AapProgress};
use super::att::{ArmProgress, ArmingWalk, unsolicited_reply};
use super::bluez::BluezEvent;
use super::decode::DecoderSession;
use super::doap::{DoapEvent, DoapHandles, DoapNotification, parse_notification};
use super::l2cap::{BT_SECURITY_MEDIUM, Channel, MAX_SDU_BYTES, Recv, poll_channels};
use super::service::{Command, Dialer, ServiceSnapshot};
use super::session::{Session, SessionAction, SessionEvent};

struct ActiveConsumer {
    id: u64,
    chunks: Sender<(Vec<f32>, CaptureInstant)>,
    errors: SyncSender<StreamError>,
    feed: CaptureFeed,
}

struct WorkerState {
    session: Session,
    decoder: DecoderSession,
    aap: Option<Channel>,
    att: Option<Channel>,
    aap_hs: Option<AapHandshake>,
    att_walk: Option<ArmingWalk>,
    handles: Option<DoapHandles>,
    dial_gen: u64,
    active: Option<ActiveConsumer>,
    cmd_tx: Sender<Command>,
    wake_tx: Arc<Channel>,
    dialer: Dialer,
    snapshot: Arc<Mutex<ServiceSnapshot>>,
}

pub(super) fn run_worker(
    cmd_rx: Receiver<Command>,
    cmd_tx: Sender<Command>,
    wake_rx: Channel,
    wake_tx: Arc<Channel>,
    dialer: Dialer,
    snapshot: Arc<Mutex<ServiceSnapshot>>,
) {
    let mut w = WorkerState {
        session: Session::new(),
        decoder: DecoderSession::new(),
        aap: None,
        att: None,
        aap_hs: None,
        att_walk: None,
        handles: None,
        dial_gen: 0,
        active: None,
        cmd_tx,
        wake_tx,
        dialer,
        snapshot,
    };
    let mut sdu = [0_u8; MAX_SDU_BYTES];

    loop {
        let now = Instant::now();
        let deadline = earliest(
            w.session.next_deadline(),
            earliest(
                w.aap_hs.as_ref().and_then(AapHandshake::deadline),
                w.att_walk.as_ref().and_then(ArmingWalk::deadline),
            ),
        );
        let timeout = deadline.map(|d| d.saturating_duration_since(now));
        let polled = poll_channels(w.aap.as_ref(), w.att.as_ref(), &wake_rx, timeout);

        while matches!(
            wake_rx.recv(&mut sdu, polled.wake),
            Recv::Pdu(_) | Recv::EmptySdu | Recv::Truncated(_)
        ) {}

        while let Ok(cmd) = cmd_rx.try_recv() {
            if w.handle_command(Instant::now(), cmd) {
                return;
            }
        }

        w.drain_aap(&mut sdu, polled.aap);
        w.drain_att(&mut sdu, polled.att);
        w.check_arm_timeouts(Instant::now());
        w.apply_event(Instant::now(), SessionEvent::Tick);
    }
}

impl WorkerState {
    fn handle_command(&mut self, now: Instant, cmd: Command) -> bool {
        match cmd {
            Command::Bluez(BluezEvent::TargetChanged(t)) => {
                self.apply_event(now, SessionEvent::BluezTarget(t));
            }
            Command::Bluez(BluezEvent::Sleep(s)) => {
                self.apply_event(now, SessionEvent::Sleep(s));
            }
            Command::DialDone { generation, result } if generation == self.dial_gen => match result
            {
                Ok((aap_ch, att_ch)) => {
                    let (hs, hs_pdu) = AapHandshake::start(now);
                    let (walk, walk_pdu) = ArmingWalk::start(now);
                    if aap_ch.send(hs_pdu).is_ok() && att_ch.send(&walk_pdu).is_ok() {
                        self.aap = Some(aap_ch);
                        self.att = Some(att_ch);
                        self.aap_hs = Some(hs);
                        self.att_walk = Some(walk);
                        self.apply_event(now, SessionEvent::DialSucceeded);
                    } else {
                        self.apply_event(now, SessionEvent::DialFailed(false));
                    }
                }
                Err(err) => {
                    tracing::debug!(%err, "AirPods L2CAP dial failed");
                    self.apply_event(now, SessionEvent::DialFailed(err.is_unsupported()));
                }
            },
            Command::DialDone { .. } => {}
            Command::OpenStream {
                id,
                chunks,
                errors,
                feed,
            } => {
                self.active = Some(ActiveConsumer {
                    id,
                    chunks,
                    errors,
                    feed,
                });
                self.apply_event(now, SessionEvent::OpenStream);
            }
            Command::CloseStream { id } => {
                if self.active.as_ref().is_some_and(|a| a.id == id) {
                    self.active = None;
                    self.apply_event(now, SessionEvent::CloseStream);
                }
            }
            Command::Shutdown => {
                self.apply_event(now, SessionEvent::Shutdown);
                return true;
            }
        }
        false
    }

    fn drain_aap(&mut self, buf: &mut [u8; MAX_SDU_BYTES], revents: i16) {
        if revents == 0 {
            return;
        }
        loop {
            let Some(ch) = self.aap.as_ref() else { return };
            let recv = ch.recv(buf, revents);
            let now = Instant::now();
            match recv {
                Recv::Pdu(n) => {
                    if let Some(hs) = self.aap_hs.as_mut() {
                        match hs.on_pdu(now, &buf[..n]) {
                            AapProgress::Waiting => {}
                            AapProgress::Send(out) => self.send_aap(out),
                            AapProgress::SendAndReady(out) => {
                                self.aap_hs = None;
                                self.send_aap(out);
                                self.apply_event(now, SessionEvent::AapArmed);
                            }
                        }
                    }
                }
                Recv::EmptySdu | Recv::Truncated(_) => {}
                Recv::WouldBlock => break,
                Recv::Closed | Recv::Error(_) => {
                    self.apply_event(now, SessionEvent::ChannelClosed);
                    break;
                }
            }
        }
    }

    fn drain_att(&mut self, buf: &mut [u8; MAX_SDU_BYTES], revents: i16) {
        if revents == 0 {
            return;
        }
        loop {
            let Some(ch) = self.att.as_ref() else { return };
            let recv = ch.recv(buf, revents);
            let now = Instant::now();
            match recv {
                Recv::Pdu(n) => self.on_att_pdu(now, &buf[..n]),
                Recv::EmptySdu | Recv::Truncated(_) => {}
                Recv::WouldBlock => break,
                Recv::Closed | Recv::Error(_) => {
                    self.apply_event(now, SessionEvent::ChannelClosed);
                    break;
                }
            }
        }
    }

    fn on_att_pdu(&mut self, now: Instant, pdu: &[u8]) {
        if let Some(reply) = unsolicited_reply(pdu) {
            self.send_att(reply.as_slice());
            return;
        }
        if let Some(mut walk) = self.att_walk.take() {
            match walk.on_pdu(now, pdu) {
                Ok(ArmProgress::Waiting) => self.att_walk = Some(walk),
                Ok(ArmProgress::Send(req)) => {
                    self.att_walk = Some(walk);
                    self.send_att(&req);
                }
                Ok(ArmProgress::EscalateSecurityAndSend(req)) => {
                    if let Some(att) = self.att.as_ref() {
                        let _ = att.escalate_security(BT_SECURITY_MEDIUM);
                    }
                    self.att_walk = Some(walk);
                    self.send_att(&req);
                }
                Ok(ArmProgress::Armed {
                    select_codec_cmd,
                    handles,
                }) => {
                    self.handles = Some(handles);
                    self.send_att(&select_codec_cmd);
                    self.apply_event(now, SessionEvent::AttArmed(handles));
                }
                Err(err) => {
                    tracing::debug!(?err, "AirPods ATT arming failed");
                    self.apply_event(now, SessionEvent::ArmFailed);
                }
            }
            return;
        }
        let Some(ntf) = self.handles.and_then(|h| parse_notification(h, pdu)) else {
            return;
        };
        match ntf {
            DoapNotification::Audio(audio) => {
                let was_active = self.session.is_streaming_or_starting();
                self.apply_event(now, SessionEvent::AudioArrived);
                if (was_active || self.session.is_streaming_or_starting())
                    && let Some((pcm, stamp)) = self.decoder.ingest_notification(
                        audio.iter(),
                        audio.len(),
                        now,
                        CaptureInstant::now(),
                    )
                {
                    self.deliver_pcm(pcm, stamp);
                }
            }
            DoapNotification::Event(DoapEvent::Started) => {
                self.apply_event(now, SessionEvent::DoapStarted);
            }
            DoapNotification::Event(DoapEvent::StreamingEnd | DoapEvent::SiriCancel) => {
                self.apply_event(now, SessionEvent::RemoteEnded);
            }
            DoapNotification::Event(DoapEvent::Button(b)) => {
                self.apply_event(now, SessionEvent::StemButton(b));
            }
            DoapNotification::Event(DoapEvent::Other(_)) => {}
            DoapNotification::Stopped { reason: 0x06 } => {
                self.apply_event(now, SessionEvent::StartRefused);
            }
            DoapNotification::Stopped { .. } => {
                self.apply_event(now, SessionEvent::RemoteEnded);
            }
        }
    }

    fn check_arm_timeouts(&mut self, now: Instant) {
        if let Some(mut hs) = self.aap_hs.take() {
            match hs.on_timeout(now) {
                Ok(AapProgress::Waiting) => self.aap_hs = Some(hs),
                Ok(AapProgress::Send(p)) => {
                    self.aap_hs = Some(hs);
                    self.send_aap(p);
                }
                Ok(AapProgress::SendAndReady(p)) => {
                    self.send_aap(p);
                    self.apply_event(now, SessionEvent::AapArmed);
                }
                Err(_) => self.apply_event(now, SessionEvent::ArmFailed),
            }
        }
        if let Some(walk) = self.att_walk.as_ref()
            && walk.on_timeout(now).is_err()
        {
            self.att_walk = None;
            self.apply_event(now, SessionEvent::ArmFailed);
        }
    }

    fn apply_event(&mut self, now: Instant, event: SessionEvent) {
        for action in self.session.step(now, event) {
            match action {
                SessionAction::StartDial(target) => {
                    self.dial_gen = self.dial_gen.wrapping_add(1);
                    let (generation, dialer) = (self.dial_gen, self.dialer.clone());
                    let (tx, wake) = (self.cmd_tx.clone(), self.wake_tx.clone());
                    let _ = thread::Builder::new()
                        .name("airpods-dial".into())
                        .spawn(move || {
                            let result = dialer(target);
                            if tx.send(Command::DialDone { generation, result }).is_ok() {
                                let _ = wake.send(&[1]);
                            }
                        });
                }
                SessionAction::CloseChannels => {
                    self.dial_gen = self.dial_gen.wrapping_add(1);
                    self.aap = None;
                    self.att = None;
                    self.aap_hs = None;
                    self.att_walk = None;
                    self.handles = None;
                }
                SessionAction::SendAap(pdu) => self.send_aap(pdu),
                SessionAction::SendAttStart(h) => self.send_att(&h.encode_start()),
                SessionAction::SendAttStop(handles, reason) => {
                    self.send_att(&handles.encode_stop(reason));
                }
                SessionAction::BeginDecoderBurst => self.decoder.begin_session(),
                SessionAction::FlushDecoderOnStop => {
                    if let Some((pcm, stamp)) = self.decoder.flush_on_stop(CaptureInstant::now()) {
                        self.deliver_pcm(pcm, stamp);
                    }
                }
                SessionAction::ResetDecoderAll => self.decoder.reset_all(),
                SessionAction::FailActiveStream(msg) => {
                    if let Some(consumer) = self.active.take() {
                        let _ = consumer
                            .errors
                            .try_send(StreamError::Failed(msg.to_owned()));
                    }
                }
                SessionAction::PublishState(connected, armed) => {
                    let changed = {
                        let mut guard = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
                        let next = ServiceSnapshot { connected, armed };
                        let diff = *guard != next;
                        *guard = next;
                        diff
                    };
                    if changed {
                        crate::audio::notify_input_route_changed();
                    }
                }
            }
        }
    }

    fn deliver_pcm(&mut self, pcm: Vec<f32>, stamp: CaptureInstant) {
        if let Some(consumer) = self.active.as_mut() {
            consumer.feed.push(&pcm);
            if consumer.chunks.send((pcm, stamp)).is_err() {
                self.active = None;
            }
        }
    }

    fn send_aap(&mut self, pdu: &[u8]) {
        if let Some(ch) = self.aap.as_ref() {
            let _ = ch.send(pdu);
        }
    }

    fn send_att(&mut self, pdu: &[u8]) {
        if let Some(ch) = self.att.as_ref() {
            let _ = ch.send(pdu);
        }
    }
}

fn earliest(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}
