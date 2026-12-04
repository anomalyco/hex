//! Public `AirPodsService` handle and `AirPodsDoapStream` RAII guard backing
//! `linux::airpods`.

#![deny(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use color_eyre::eyre::{Result, eyre};

use crate::audio::hex_microphone::{CaptureFeed, CaptureFeedSwitch, capture_feed};
use crate::audio::{CaptureInstant, StreamError};

use super::TargetDevice;
use super::bluez::{BluezEvent, spawn_watcher};
use super::decode::SAMPLE_RATE;
use super::l2cap::{
    AAP_IMTU, ATT_IMTU, BT_SECURITY_LOW, BT_SECURITY_MEDIUM, Channel, DialError, PSM_AAP, PSM_ATT,
};
use super::worker::run_worker;

const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct ServiceSnapshot {
    pub connected: Option<TargetDevice>,
    pub armed: bool,
}

pub(crate) struct StartedDoapStream {
    pub stream: AirPodsDoapStream,
    pub chunks: Receiver<(Vec<f32>, CaptureInstant)>,
    pub stream_errors: Receiver<StreamError>,
    pub hex_microphone: CaptureFeedSwitch,
}

pub(crate) struct AirPodsDoapStream {
    id: u64,
    commands: Sender<Command>,
    wake: Arc<Channel>,
}

impl Drop for AirPodsDoapStream {
    fn drop(&mut self) {
        if self
            .commands
            .send(Command::CloseStream { id: self.id })
            .is_ok()
        {
            let _ = self.wake.send(&[1]);
        }
    }
}

pub(super) enum Command {
    Bluez(BluezEvent),
    DialDone {
        generation: u64,
        result: std::result::Result<(Channel, Channel), DialError>,
    },
    OpenStream {
        id: u64,
        chunks: Sender<(Vec<f32>, CaptureInstant)>,
        errors: SyncSender<StreamError>,
        feed: CaptureFeed,
    },
    CloseStream {
        id: u64,
    },
    Shutdown,
}

pub(super) type Dialer =
    Arc<dyn Fn(TargetDevice) -> std::result::Result<(Channel, Channel), DialError> + Send + Sync>;

pub(super) struct AirPodsService {
    commands: Sender<Command>,
    wake: Arc<Channel>,
    stop: Arc<AtomicBool>,
    next_stream_id: AtomicU64,
    snapshot: Arc<Mutex<ServiceSnapshot>>,
    worker: Option<JoinHandle<()>>,
    watcher: Option<JoinHandle<()>>,
}

impl AirPodsService {
    pub fn start_live() -> Result<Self> {
        let dialer: Dialer = Arc::new(|dev: TargetDevice| {
            let aap = Channel::dial(
                dev.address,
                PSM_AAP,
                AAP_IMTU,
                BT_SECURITY_MEDIUM,
                DIAL_TIMEOUT,
            )?;
            let att = Channel::dial(
                dev.address,
                PSM_ATT,
                ATT_IMTU,
                BT_SECURITY_LOW,
                DIAL_TIMEOUT,
            )?;
            Ok((aap, att))
        });
        Self::start_with(dialer, true)
    }

    #[cfg(test)]
    pub fn start_for_test(dialer: Dialer) -> Result<(Self, Sender<BluezEvent>)> {
        let mut svc = Self::start_with(dialer, false)?;
        let (tx, rx) = mpsc::channel();
        let (cmds, wake, stop) = (svc.commands.clone(), svc.wake.clone(), svc.stop.clone());
        svc.watcher = Some(
            thread::Builder::new()
                .name("airpods-test-events".into())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        match rx.recv_timeout(Duration::from_millis(20)) {
                            Ok(ev) => {
                                if cmds.send(Command::Bluez(ev)).is_err() {
                                    break;
                                }
                                let _ = wake.send(&[1]);
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                })?,
        );
        Ok((svc, tx))
    }

    fn start_with(dialer: Dialer, spawn_live_bluez: bool) -> Result<Self> {
        let (wake_tx, wake_rx) =
            Channel::pair().map_err(|e| eyre!("wake socketpair failed: {e}"))?;
        let wake = Arc::new(wake_tx);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let snapshot = Arc::new(Mutex::new(ServiceSnapshot::default()));

        let worker_cmds = cmd_tx.clone();
        let worker_wake = wake.clone();
        let worker_snap = snapshot.clone();
        let worker = thread::Builder::new()
            .name("airpods-doap".into())
            .spawn(move || {
                run_worker(
                    cmd_rx,
                    worker_cmds,
                    wake_rx,
                    worker_wake,
                    dialer,
                    worker_snap,
                );
            })?;

        let watcher = if spawn_live_bluez {
            let (b_cmds, b_wake, b_stop) = (cmd_tx.clone(), wake.clone(), stop.clone());
            Some(spawn_watcher(b_stop, None, move |ev| {
                if b_cmds.send(Command::Bluez(ev)).is_ok() {
                    let _ = b_wake.send(&[1]);
                }
            })?)
        } else {
            None
        };

        Ok(Self {
            commands: cmd_tx,
            wake,
            stop,
            next_stream_id: AtomicU64::new(1),
            snapshot,
            worker: Some(worker),
            watcher,
        })
    }

    pub fn snapshot(&self) -> ServiceSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn open_stream(&self) -> Result<StartedDoapStream> {
        let id = self.next_stream_id.fetch_add(1, Ordering::Relaxed);
        let (chunk_tx, chunks) = mpsc::channel();
        let (err_tx, stream_errors) = mpsc::sync_channel(1);
        let (feed, hex_microphone) = capture_feed(SAMPLE_RATE);
        self.commands
            .send(Command::OpenStream {
                id,
                chunks: chunk_tx,
                errors: err_tx,
                feed,
            })
            .map_err(|_| eyre!("AirPods direct capture worker stopped"))?;
        let _ = self.wake.send(&[1]);
        Ok(StartedDoapStream {
            stream: AirPodsDoapStream {
                id,
                commands: self.commands.clone(),
                wake: self.wake.clone(),
            },
            chunks,
            stream_errors,
            hex_microphone,
        })
    }

    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.commands.send(Command::Shutdown);
        let _ = self.wake.send(&[1]);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        if let Some(b) = self.watcher.take() {
            let _ = b.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictation::DictationCapture;
    use crate::linux::airpods::BdAddr;
    use crate::linux::airpods::aap::{
        DOAP_MODE_OFF, DOAP_MODE_ON, HANDSHAKE, SET_SPECIFIC_FEATURES,
    };
    use crate::linux::airpods::att::DOAP_UUIDS;
    use crate::linux::airpods::l2cap::{MAX_SDU_BYTES, Recv, poll_channels};
    use std::time::Instant;

    const SPEECH_0B8: [u8; 80] = [
        184, 178, 142, 42, 94, 233, 168, 120, 163, 55, 85, 111, 22, 172, 159, 108, 22, 114, 215,
        192, 53, 123, 157, 96, 34, 72, 91, 54, 61, 231, 176, 161, 180, 185, 65, 57, 98, 140, 140,
        202, 88, 225, 105, 219, 2, 176, 245, 183, 201, 78, 128, 28, 173, 17, 188, 68, 109, 139,
        154, 85, 251, 253, 147, 178, 226, 39, 130, 176, 141, 55, 182, 253, 115, 152, 186, 121, 55,
        247, 185, 173,
    ];

    fn recv_blocking(ch: &Channel) -> Vec<u8> {
        let (_w_tx, w_rx) = Channel::pair().unwrap();
        let mut buf = [0_u8; MAX_SDU_BYTES];
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let p = poll_channels(Some(ch), None, &w_rx, Some(Duration::from_millis(50)));
            match ch.recv(&mut buf, p.aap) {
                Recv::Pdu(n) => return buf[..n].to_vec(),
                Recv::WouldBlock if Instant::now() < deadline => continue,
                other => panic!("unexpected mock recv: {other:?}"),
            }
        }
    }

    fn build_send_data_ntf(pkt_seq: u8, start_frame: u16, count: u16) -> Vec<u8> {
        let mut pdu = vec![0x1b, 0x0d, 0x00, 0x01, 0x00, pkt_seq, 0x00, 0x00];
        for i in 0..count {
            let [lo, hi] = (start_frame + i).to_le_bytes();
            pdu.extend_from_slice(&[0x80, 0xc0, lo, hi, SPEECH_0B8.len() as u8]);
            pdu.extend_from_slice(&SPEECH_0B8);
        }
        let decl_len = (pdu.len() - 8) as u16;
        pdu[6..8].copy_from_slice(&decl_len.to_le_bytes());
        pdu
    }

    #[test]
    fn end_to_end_mock_airpods_arms_delivers_63_frame_preroll_burst_and_stops_cleanly() {
        let (aap_host, aap_bud) = Channel::pair().unwrap();
        let (att_host, att_bud) = Channel::pair().unwrap();
        let pair_slot = Arc::new(Mutex::new(Some((aap_host, att_host))));
        let slot_for_dial = pair_slot.clone();
        let dialer: Dialer = Arc::new(move |_| {
            slot_for_dial
                .lock()
                .unwrap()
                .take()
                .ok_or(DialError::Refused)
        });

        let (svc, bluez_tx) = AirPodsService::start_for_test(dialer).unwrap();

        let bud_thread = thread::spawn(move || {
            assert_eq!(recv_blocking(&aap_bud), HANDSHAKE);
            aap_bud.send(&[0x01, 0x00, 0x04, 0x00, 0x00, 0x00]).unwrap();
            assert_eq!(recv_blocking(&aap_bud), SET_SPECIFIC_FEATURES);
            aap_bud
                .send(&[0x04, 0x00, 0x04, 0x00, 0x2b, 0x00, 0xd7, 0x00])
                .unwrap();
            let _req_ntf = recv_blocking(&aap_bud);

            assert_eq!(
                recv_blocking(&att_bud),
                [0x08, 0x01, 0x00, 0xff, 0xff, 0x03, 0x28]
            );
            // Unsolicited peer ATT_EXCHANGE_MTU_REQ (23) mid-walk is refused with 0x06!
            att_bud.send(&[0x02, 0x17, 0x00]).unwrap();
            assert_eq!(recv_blocking(&att_bud), [0x01, 0x02, 0x00, 0x00, 0x06]);
            let handles = [
                (0x0002_u16, 0x02_u8, 0x0003_u16, DOAP_UUIDS[0]),
                (0x0004, 0x04, 0x0005, DOAP_UUIDS[1]),
                (0x0006, 0x14, 0x0007, DOAP_UUIDS[2]),
                (0x0009, 0x14, 0x000a, DOAP_UUIDS[3]),
                (0x000c, 0x10, 0x000d, DOAP_UUIDS[4]),
                (0x000f, 0x14, 0x0010, DOAP_UUIDS[5]),
            ];
            let mut rsp = vec![0x09, 21];
            for (d, p, v, u) in handles {
                rsp.extend_from_slice(&d.to_le_bytes());
                rsp.push(p);
                rsp.extend_from_slice(&v.to_le_bytes());
                rsp.extend_from_slice(&u);
            }
            att_bud.send(&rsp).unwrap();
            assert_eq!(
                recv_blocking(&att_bud),
                [0x08, 0x10, 0x00, 0xff, 0xff, 0x03, 0x28]
            );
            att_bud.send(&[0x01, 0x08, 0x10, 0x00, 0x0a]).unwrap();

            let _find = recv_blocking(&att_bud);
            att_bud
                .send(&[
                    0x05, 0x01, 0x08, 0x00, 0x02, 0x29, 0x0b, 0x00, 0x02, 0x29, 0x0e, 0x00, 0x02,
                    0x29, 0x11, 0x00, 0x02, 0x29,
                ])
                .unwrap();
            for cccd in [0x0008_u16, 0x000b, 0x000e, 0x0011] {
                let [lo, hi] = cccd.to_le_bytes();
                assert_eq!(recv_blocking(&att_bud), [0x12, lo, hi, 0x01, 0x00]);
                att_bud.send(&[0x13]).unwrap();
            }

            assert_eq!(recv_blocking(&att_bud), [0x0a, 0x03, 0x00]);
            att_bud
                .send(&[0x0b, 0x01, 0x01, 0x00, 0x04, 0x07, 0x02, 0x01, 0x01])
                .unwrap();
            assert_eq!(
                recv_blocking(&att_bud),
                [0x52, 0x05, 0x00, 0x01, 0x01, 0x00, 0x07]
            );
            assert_eq!(recv_blocking(&aap_bud), DOAP_MODE_OFF);

            assert_eq!(recv_blocking(&aap_bud), DOAP_MODE_ON);
            let mode_on_at = Instant::now();
            assert_eq!(recv_blocking(&att_bud), [0x52, 0x07, 0x00, 0x01, 0x00]);
            assert!(mode_on_at.elapsed() >= Duration::from_millis(80));

            att_bud
                .send(&[
                    0x1b, 0x10, 0x00, 0x01, 0x00, 0x02, 0x08, 0, 0, 0x80, 0xbf, 0, 0, 0, 0,
                ])
                .unwrap();
            let (mut pkt, mut fseq) = (0_u8, 0_u16);
            for _ in 0..12 {
                att_bud.send(&build_send_data_ntf(pkt, fseq, 5)).unwrap();
                pkt += 1;
                fseq += 5;
            }
            att_bud.send(&build_send_data_ntf(pkt, fseq, 2)).unwrap();
            pkt += 1;
            fseq += 2;
            att_bud.send(&build_send_data_ntf(pkt, fseq, 1)).unwrap();
            pkt += 1;
            fseq += 1;
            att_bud
                .send(&[0x1b, 0x10, 0x00, 0x01, 0x00, 0x06, 0x01, 0x02])
                .unwrap();
            att_bud.send(&build_send_data_ntf(pkt, fseq, 1)).unwrap();

            assert_eq!(
                recv_blocking(&att_bud),
                [0x52, 0x0a, 0x00, 0x01, 0x00, 0x00]
            );
            att_bud
                .send(&[0x1b, 0x10, 0x00, 0x01, 0x00, 0x03, 0x00])
                .unwrap();
            assert_eq!(recv_blocking(&aap_bud), DOAP_MODE_OFF);
        });

        let target = TargetDevice::new(BdAddr::parse("AA:BB:CC:DD:EE:FF").unwrap(), "AirPods Pro");
        bluez_tx
            .send(BluezEvent::TargetChanged(Some(target)))
            .unwrap();

        let wait_deadline = Instant::now() + Duration::from_secs(3);
        while !svc.snapshot().armed {
            assert!(
                Instant::now() < wait_deadline,
                "timed out waiting for Armed"
            );
            thread::sleep(Duration::from_millis(5));
        }

        let pressed_at = CaptureInstant::now();
        let started = svc.open_stream().unwrap();
        let (burst_pcm, burst_through) =
            started.chunks.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(burst_pcm.len(), 63 * 320);

        let mut capture = DictationCapture::new(SAMPLE_RATE);
        capture.ingest(&burst_pcm, burst_through);
        capture.start_at_press(pressed_at, Duration::from_millis(450));
        let delayed = burst_through.duration_since(pressed_at);
        let expected_kept = ((0.450 + delayed.as_secs_f64()) * 16_000.0).round() as usize;
        assert!(
            capture.recorded_from(0).len().abs_diff(expected_kept) <= 2,
            "kept={} expected={expected_kept}",
            capture.recorded_from(0).len()
        );

        let (live_pcm, _) = started.chunks.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(live_pcm.len(), 320);

        drop(started);
        bud_thread.join().unwrap();
        svc.shutdown();
    }
}
