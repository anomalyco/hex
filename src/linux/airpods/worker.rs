//! Single-thread non-blocking worker driving `Session`, `AapHandshake`,
//! `ArmingWalk`, `DecoderSession`, non-blocking L2CAP `connect()`, and the two
//! `SOCK_SEQPACKET` `Channel`s.

#![deny(unsafe_code)]

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::audio::hex_microphone::CaptureFeed;
use crate::audio::{CaptureInstant, StreamError};

use super::aap::{AapHandshake, AapProgress};
use super::att::{ArmProgress, ArmingWalk, unsolicited_reply};
use super::bluez::BluezEvent;
use super::decode::DecoderSession;
use super::doap::{DoapEvent, DoapNotification, parse_notification};
use super::l2cap::{
    AAP_IMTU, ATT_IMTU, BT_SECURITY_MEDIUM, Channel, ChannelError, ConnectingChannel, DialError,
    DialStart, MAX_SDU_BYTES, PSM_AAP, PSM_ATT, Recv, poll_channels,
};
use super::service::{Command, Connector, ServiceSnapshot};
use super::session::{Session, SessionAction, SessionEvent};
use super::{BdAddr, TargetDevice};

const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TX_QUEUE: usize = 32;

struct ActiveConsumer {
    id: u64,
    chunks: Sender<(Vec<f32>, CaptureInstant)>,
    errors: SyncSender<StreamError>,
    feed: CaptureFeed,
}

enum PendingDial {
    InitialAap {
        addr: BdAddr,
        connecting: ConnectingChannel,
        deadline: Instant,
    },
    InitialAtt {
        addr: BdAddr,
        aap: Channel,
        connecting: ConnectingChannel,
        deadline: Instant,
    },
    EscalatingAtt {
        connecting: ConnectingChannel,
        retry_req: Vec<u8>,
        deadline: Instant,
    },
}

impl PendingDial {
    fn raw_fd(&self) -> i32 {
        match self {
            Self::InitialAap { connecting, .. }
            | Self::InitialAtt { connecting, .. }
            | Self::EscalatingAtt { connecting, .. } => connecting.raw_fd(),
        }
    }

    fn deadline(&self) -> Instant {
        match *self {
            Self::InitialAap { deadline, .. }
            | Self::InitialAtt { deadline, .. }
            | Self::EscalatingAtt { deadline, .. } => deadline,
        }
    }
}

struct WorkerState {
    session: Session,
    decoder: DecoderSession,
    connector: Connector,
    dial: Option<PendingDial>,
    active_addr: Option<BdAddr>,
    aap: Option<Channel>,
    att: Option<Channel>,
    aap_tx: VecDeque<Vec<u8>>,
    att_tx: VecDeque<Vec<u8>>,
    aap_hs: Option<AapHandshake>,
    att_walk: Option<ArmingWalk>,
    channels_epoch: u64,
    consumers: Vec<ActiveConsumer>,
    pending_events: VecDeque<SessionEvent>,
    snapshot: Arc<RwLock<ServiceSnapshot>>,
}

pub(super) fn run_worker(
    cmd_rx: Receiver<Command>,
    wake_rx: Channel,
    connector: Connector,
    snapshot: Arc<RwLock<ServiceSnapshot>>,
) {
    let mut w = WorkerState {
        session: Session::new(),
        decoder: DecoderSession::new(),
        connector,
        dial: None,
        active_addr: None,
        aap: None,
        att: None,
        aap_tx: VecDeque::new(),
        att_tx: VecDeque::new(),
        aap_hs: None,
        att_walk: None,
        channels_epoch: 0,
        consumers: Vec::new(),
        pending_events: VecDeque::new(),
        snapshot,
    };
    let mut sdu = [0_u8; MAX_SDU_BYTES];

    loop {
        let now = Instant::now();
        let deadline = [
            w.session.next_deadline(),
            w.dial.as_ref().map(PendingDial::deadline),
            w.aap_hs.as_ref().and_then(AapHandshake::deadline),
            w.att_walk.as_ref().and_then(ArmingWalk::deadline),
            w.decoder.deadline(),
        ]
        .into_iter()
        .flatten()
        .min();
        let timeout = deadline.map(|d| d.saturating_duration_since(now));
        let mut polled = poll_channels(
            w.dial.as_ref().map(PendingDial::raw_fd),
            w.aap.as_ref().map(|c| (c, !w.aap_tx.is_empty())),
            w.att.as_ref().map(|c| (c, !w.att_tx.is_empty())),
            &wake_rx,
            timeout,
        );

        if polled.wake != 0 {
            while matches!(
                wake_rx.recv(&mut sdu),
                Recv::Pdu(_) | Recv::EmptySdu | Recv::Truncated(_)
            ) {}
        }

        let epoch_before = w.channels_epoch;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if w.handle_command(Instant::now(), cmd) {
                return;
            }
        }
        if w.channels_epoch != epoch_before {
            polled.dial = 0;
            polled.aap = 0;
            polled.att = 0;
        }

        w.advance_dial(Instant::now(), polled.dial);
        w.flush_tx(Instant::now(), polled.aap, polled.att);
        w.drain_aap(&mut sdu, polled.aap);
        w.drain_att(&mut sdu, polled.att);
        if let Some((pcm, stamp)) = w
            .decoder
            .flush_expired_burst(Instant::now(), CaptureInstant::now())
        {
            w.deliver_pcm(Instant::now(), pcm, stamp);
        }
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
            Command::OpenStream {
                id,
                chunks,
                errors,
                feed,
            } => {
                let was_empty = self.consumers.is_empty();
                self.consumers.push(ActiveConsumer {
                    id,
                    chunks,
                    errors,
                    feed,
                });
                if was_empty {
                    self.apply_event(now, SessionEvent::OpenStream);
                }
            }
            Command::CloseStream { id } => {
                let was_empty = self.consumers.is_empty();
                self.consumers.retain(|c| c.id != id);
                if !was_empty && self.consumers.is_empty() {
                    self.apply_event(now, SessionEvent::CloseStream);
                }
            }
            Command::KickDial => {
                self.apply_event(now, SessionEvent::KickDial);
            }
            Command::Shutdown => {
                self.apply_event(now, SessionEvent::Shutdown);
                return true;
            }
        }
        false
    }

    fn start_dial(&mut self, now: Instant, target: TargetDevice) {
        self.channels_epoch = self.channels_epoch.wrapping_add(1);
        self.dial = None;
        self.active_addr = Some(target.address);
        match &self.connector {
            Connector::Live => {
                match Channel::begin_dial(target.address, PSM_AAP, AAP_IMTU, BT_SECURITY_MEDIUM) {
                    Ok(DialStart::Connected(aap)) => {
                        self.start_initial_att(now, target.address, aap);
                    }
                    Ok(DialStart::Connecting(connecting)) => {
                        self.dial = Some(PendingDial::InitialAap {
                            addr: target.address,
                            connecting,
                            deadline: now + DIAL_TIMEOUT,
                        });
                    }
                    Err(err) => self.on_dial_error(err),
                }
            }
            #[cfg(test)]
            Connector::Mock(dialer) => match dialer(target) {
                Ok((aap, att)) => self.install_channels(now, aap, att),
                Err(err) => self.on_dial_error(err),
            },
        }
    }

    fn start_initial_att(&mut self, now: Instant, addr: BdAddr, aap: Channel) {
        match Channel::begin_dial(addr, PSM_ATT, ATT_IMTU, BT_SECURITY_MEDIUM) {
            Ok(DialStart::Connected(att)) => self.install_channels(now, aap, att),
            Ok(DialStart::Connecting(connecting)) => {
                self.dial = Some(PendingDial::InitialAtt {
                    addr,
                    aap,
                    connecting,
                    deadline: now + DIAL_TIMEOUT,
                });
            }
            Err(err) => self.on_dial_error(err),
        }
    }

    fn install_channels(&mut self, now: Instant, aap: Channel, att: Channel) {
        self.channels_epoch = self.channels_epoch.wrapping_add(1);
        let (hs, hs_pdu) = AapHandshake::start(now);
        let (walk, walk_pdu) = ArmingWalk::start(now);
        self.aap = Some(aap);
        self.att = Some(att);
        self.aap_tx.clear();
        self.att_tx.clear();
        self.aap_hs = Some(hs);
        self.att_walk = Some(walk);
        self.pending_events.push_back(SessionEvent::DialSucceeded);
        self.send_aap(hs_pdu);
        self.send_att(&walk_pdu);
    }

    fn on_dial_error(&mut self, err: DialError) {
        tracing::debug!(%err, "AirPods L2CAP dial failed");
        self.pending_events
            .push_back(SessionEvent::DialFailed(err.is_unsupported()));
    }

    fn advance_dial(&mut self, now: Instant, revents: i16) {
        let Some(dial) = self.dial.take() else {
            return;
        };
        if revents == 0 {
            if now >= dial.deadline() {
                self.channels_epoch = self.channels_epoch.wrapping_add(1);
                let ev = match dial {
                    PendingDial::EscalatingAtt { .. } => SessionEvent::ArmFailed(false),
                    _ => SessionEvent::DialFailed(false),
                };
                self.apply_event(now, ev);
            } else {
                self.dial = Some(dial);
            }
            return;
        }
        match dial {
            PendingDial::InitialAap {
                addr,
                connecting,
                deadline,
            } => match connecting.check_connected(revents) {
                Ok(DialStart::Connected(aap)) => {
                    self.start_initial_att(now, addr, aap);
                    self.drain_pending_events(now);
                }
                Ok(DialStart::Connecting(connecting)) => {
                    self.dial = Some(PendingDial::InitialAap {
                        addr,
                        connecting,
                        deadline,
                    });
                }
                Err(err) => {
                    self.channels_epoch = self.channels_epoch.wrapping_add(1);
                    self.on_dial_error(err);
                    self.drain_pending_events(now);
                }
            },
            PendingDial::InitialAtt {
                addr,
                aap,
                connecting,
                deadline,
            } => match connecting.check_connected(revents) {
                Ok(DialStart::Connected(att)) => {
                    self.active_addr = Some(addr);
                    self.install_channels(now, aap, att);
                    self.drain_pending_events(now);
                }
                Ok(DialStart::Connecting(connecting)) => {
                    self.dial = Some(PendingDial::InitialAtt {
                        addr,
                        aap,
                        connecting,
                        deadline,
                    });
                }
                Err(err) => {
                    self.channels_epoch = self.channels_epoch.wrapping_add(1);
                    self.on_dial_error(err);
                    self.drain_pending_events(now);
                }
            },
            PendingDial::EscalatingAtt {
                connecting,
                retry_req,
                deadline,
            } => match connecting.check_connected(revents) {
                Ok(DialStart::Connected(att)) => {
                    self.channels_epoch = self.channels_epoch.wrapping_add(1);
                    self.att = Some(att);
                    self.att_tx.clear();
                    self.send_att(&retry_req);
                    self.drain_pending_events(now);
                }
                Ok(DialStart::Connecting(connecting)) => {
                    self.dial = Some(PendingDial::EscalatingAtt {
                        connecting,
                        retry_req,
                        deadline,
                    });
                }
                Err(err) => {
                    tracing::debug!(%err, "AirPods ATT security reconnect failed");
                    self.channels_epoch = self.channels_epoch.wrapping_add(1);
                    self.apply_event(now, SessionEvent::ArmFailed(false));
                }
            },
        }
    }

    fn reconnect_att_authenticated(&mut self, now: Instant, retry_req: Vec<u8>) {
        self.channels_epoch = self.channels_epoch.wrapping_add(1);
        self.att = None;
        self.att_tx.clear();
        let Some(addr) = self.active_addr else {
            self.pending_events
                .push_back(SessionEvent::ArmFailed(false));
            return;
        };
        match &self.connector {
            Connector::Live => {
                match Channel::begin_dial(addr, PSM_ATT, ATT_IMTU, BT_SECURITY_MEDIUM) {
                    Ok(DialStart::Connected(att)) => {
                        self.att = Some(att);
                        self.send_att(&retry_req);
                    }
                    Ok(DialStart::Connecting(connecting)) => {
                        self.dial = Some(PendingDial::EscalatingAtt {
                            connecting,
                            retry_req,
                            deadline: now + DIAL_TIMEOUT,
                        });
                    }
                    Err(err) => {
                        tracing::debug!(%err, "AirPods ATT security reconnect failed");
                        self.pending_events
                            .push_back(SessionEvent::ArmFailed(false));
                    }
                }
            }
            #[cfg(test)]
            Connector::Mock(_) => {
                self.pending_events
                    .push_back(SessionEvent::ArmFailed(false));
            }
        }
    }

    fn flush_tx(&mut self, now: Instant, aap_revents: i16, att_revents: i16) {
        if (aap_revents & libc::POLLOUT) != 0
            && let Some(ch) = self.aap.as_ref()
            && !flush_queue(ch, &mut self.aap_tx)
        {
            self.pending_events.push_back(SessionEvent::ChannelClosed);
        }
        if (att_revents & libc::POLLOUT) != 0
            && let Some(ch) = self.att.as_ref()
            && !flush_queue(ch, &mut self.att_tx)
        {
            self.pending_events.push_back(SessionEvent::ChannelClosed);
        }
        self.drain_pending_events(now);
    }

    fn drain_aap(&mut self, buf: &mut [u8; MAX_SDU_BYTES], revents: i16) {
        if revents == 0 {
            return;
        }
        loop {
            let Some(ch) = self.aap.as_ref() else { return };
            let recv = ch.recv(buf);
            let now = Instant::now();
            match recv {
                Recv::Pdu(n) => {
                    if let Some(hs) = self.aap_hs.as_mut() {
                        match hs.on_pdu(now, &buf[..n]) {
                            AapProgress::Waiting => {}
                            AapProgress::Send(out) => {
                                self.send_aap(out);
                                self.drain_pending_events(now);
                            }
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
            let recv = ch.recv(buf);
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
            self.drain_pending_events(now);
            return;
        }
        if let Some(mut walk) = self.att_walk.take() {
            match walk.on_pdu(now, pdu) {
                Ok(ArmProgress::Waiting) => self.att_walk = Some(walk),
                Ok(ArmProgress::Send(req)) => {
                    self.att_walk = Some(walk);
                    self.send_att(&req);
                    self.drain_pending_events(now);
                }
                Ok(ArmProgress::ReconnectAuthenticated(req)) => {
                    self.att_walk = Some(walk);
                    self.reconnect_att_authenticated(now, req);
                    self.drain_pending_events(now);
                }
                Ok(ArmProgress::Armed {
                    select_codec_cmd,
                    handles,
                }) => {
                    self.send_att(&select_codec_cmd);
                    self.apply_event(now, SessionEvent::AttArmed(handles));
                }
                Err(err) => {
                    tracing::debug!(?err, "AirPods ATT arming failed");
                    self.apply_event(now, SessionEvent::ArmFailed(err.is_unsupported()));
                }
            }
            return;
        }
        let Some(ntf) = self
            .session
            .handles()
            .and_then(|h| parse_notification(h, pdu))
        else {
            return;
        };
        match ntf {
            DoapNotification::Audio(audio) => {
                if audio.dropped_frames > 0 || audio.malformed_frames > 0 {
                    tracing::debug!(
                        pkt_seq = audio.pkt_seq,
                        dropped = audio.dropped_frames,
                        malformed = audio.malformed_frames,
                        "AirPods DoAP notification had dropped or malformed frames"
                    );
                }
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
                    self.deliver_pcm(now, pcm, stamp);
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
                tracing::debug!(reason = 0x06, "AirPods refused DoAP microphone start");
                self.apply_event(now, SessionEvent::StartRefused);
            }
            DoapNotification::Stopped { reason } => {
                tracing::debug!(reason, "AirPods stopped DoAP microphone stream");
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
                    self.drain_pending_events(now);
                }
                Ok(AapProgress::SendAndReady(p)) => {
                    self.send_aap(p);
                    self.apply_event(now, SessionEvent::AapArmed);
                }
                Err(_) => self.apply_event(now, SessionEvent::ArmFailed(false)),
            }
        }
        if let Some(walk) = self.att_walk.as_ref()
            && walk.on_timeout(now).is_err()
        {
            self.att_walk = None;
            self.apply_event(now, SessionEvent::ArmFailed(false));
        }
    }

    fn apply_event(&mut self, now: Instant, event: SessionEvent) {
        self.pending_events.push_back(event);
        self.drain_pending_events(now);
    }

    fn drain_pending_events(&mut self, now: Instant) {
        while let Some(event) = self.pending_events.pop_front() {
            for action in self.session.step(now, event) {
                match action {
                    SessionAction::StartDial(target) => self.start_dial(now, target),
                    SessionAction::CloseChannels => {
                        self.channels_epoch = self.channels_epoch.wrapping_add(1);
                        self.dial = None;
                        self.aap = None;
                        self.att = None;
                        self.aap_tx.clear();
                        self.att_tx.clear();
                        self.aap_hs = None;
                        self.att_walk = None;
                    }
                    SessionAction::SendAap(pdu) => self.send_aap(pdu),
                    SessionAction::SendAttStart(h) => self.send_att(&h.encode_start()),
                    SessionAction::SendAttStop(handles, reason) => {
                        self.send_att(&handles.encode_stop(reason));
                    }
                    SessionAction::BeginDecoderBurst => self.decoder.begin_session(),
                    SessionAction::ResetDecoderAll => self.decoder.reset_all(),
                    SessionAction::FailActiveStream(msg) => {
                        for consumer in self.consumers.drain(..) {
                            let _ = consumer
                                .errors
                                .try_send(StreamError::Failed(msg.to_owned()));
                        }
                    }
                    SessionAction::PublishState(next) => {
                        let changed = {
                            let mut guard =
                                self.snapshot.write().unwrap_or_else(|e| e.into_inner());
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
    }

    fn deliver_pcm(&mut self, now: Instant, pcm: Vec<f32>, stamp: CaptureInstant) {
        if self.consumers.is_empty() {
            return;
        }
        let mut idx = 0;
        while idx + 1 < self.consumers.len() {
            self.consumers[idx].feed.push(&pcm);
            if self.consumers[idx]
                .chunks
                .send((pcm.clone(), stamp))
                .is_ok()
            {
                idx += 1;
            } else {
                self.consumers.swap_remove(idx);
            }
        }
        if let Some(last) = self.consumers.get_mut(idx) {
            last.feed.push(&pcm);
            if last.chunks.send((pcm, stamp)).is_err() {
                self.consumers.swap_remove(idx);
            }
        }
        if self.consumers.is_empty() {
            self.apply_event(now, SessionEvent::CloseStream);
        }
    }

    fn send_aap(&mut self, pdu: &[u8]) {
        let Some(ch) = self.aap.as_ref() else { return };
        if !enqueue_or_send(ch, &mut self.aap_tx, pdu) {
            self.pending_events.push_back(SessionEvent::ChannelClosed);
        }
    }

    fn send_att(&mut self, pdu: &[u8]) {
        let Some(ch) = self.att.as_ref() else { return };
        if !enqueue_or_send(ch, &mut self.att_tx, pdu) {
            self.pending_events.push_back(SessionEvent::ChannelClosed);
        }
    }
}

fn enqueue_or_send(ch: &Channel, queue: &mut VecDeque<Vec<u8>>, pdu: &[u8]) -> bool {
    if !queue.is_empty() {
        if queue.len() >= MAX_TX_QUEUE {
            return false;
        }
        queue.push_back(pdu.to_vec());
        return flush_queue(ch, queue);
    }
    match ch.send(pdu) {
        Ok(()) => true,
        Err(ChannelError::WouldBlock) => {
            queue.push_back(pdu.to_vec());
            true
        }
        Err(ChannelError::Closed | ChannelError::Io(_)) => false,
    }
}

fn flush_queue(ch: &Channel, queue: &mut VecDeque<Vec<u8>>) -> bool {
    while let Some(front) = queue.front() {
        match ch.send(front) {
            Ok(()) => {
                queue.pop_front();
            }
            Err(ChannelError::WouldBlock) => return true,
            Err(ChannelError::Closed | ChannelError::Io(_)) => return false,
        }
    }
    true
}
