//! ATT over BR/EDR L2CAP PSM `0x001F`: unsolicited peer PDU handling, dynamic
//! DoAP UUID/CCCD handle discovery, CCCD subscription, and Opus (`0x07`)
//! codec verification & selection.

#![deny(unsafe_code)]

use std::time::{Duration, Instant};

use super::doap::{DoapHandles, supports_opus_stream_1};

pub(super) const ARM_MAX_REQUESTS: usize = 128;
pub(super) const ARM_STEP_TIMEOUT: Duration = Duration::from_millis(2_000);

const ATT_ERROR_RSP: u8 = 0x01;
const ATT_FIND_INFO_REQ: u8 = 0x04;
const ATT_FIND_INFO_RSP: u8 = 0x05;
const ATT_READ_BY_TYPE_REQ: u8 = 0x08;
const ATT_READ_BY_TYPE_RSP: u8 = 0x09;
const ATT_READ_REQ: u8 = 0x0A;
const ATT_READ_RSP: u8 = 0x0B;
const ATT_WRITE_REQ: u8 = 0x12;
const ATT_WRITE_RSP: u8 = 0x13;
const ATT_HANDLE_VALUE_IND: u8 = 0x1D;
const ATT_HANDLE_VALUE_CFM: u8 = 0x1E;
const ATT_WRITE_CMD: u8 = 0x52;

const ERR_INSUFFICIENT_AUTH: u8 = 0x05;
const ERR_REQ_NOT_SUPPORTED: u8 = 0x06;
const ERR_ATTR_NOT_FOUND: u8 = 0x0A;
const ERR_INSUFFICIENT_ENC: u8 = 0x0F;
const OPUS_CODEC_ID: u8 = 0x07;

/// Little-endian wire bytes for `[supported_codecs, select_codec, start, stop, send_data, event]`.
pub(super) const DOAP_UUIDS: [[u8; 16]; 6] = [
    u128::to_le_bytes(0xf195_b8fb_a9e2_4401_858b_2f87_a069_28a8),
    u128::to_le_bytes(0xe1f9_b835_7e47_413d_af94_c68e_574b_8f7e),
    u128::to_le_bytes(0xa08c_e5ef_698a_42a2_b980_7f3a_c00b_3845),
    u128::to_le_bytes(0x6288_ea2d_7b89_47ad_890b_9fa6_bf3c_fc58),
    u128::to_le_bytes(0x3f1c_161d_6473_4746_91f5_6d27_6107_80c6),
    u128::to_le_bytes(0xc7c6_947d_3165_4bcb_8eaf_b328_896c_b531),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum UnsolicitedReply {
    ErrorNotSupported([u8; 5]),
    Confirm([u8; 1]),
}

impl UnsolicitedReply {
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::ErrorNotSupported(b) => b,
            Self::Confirm(b) => b,
        }
    }
}

/// Refuses unsolicited peer ATT requests (`02 17 00` MTU=23 keeps the 672 B
/// BR/EDR L2CAP MTU) and confirms peer indications (`0x1D` -> `0x1E`).
pub(super) fn unsolicited_reply(pdu: &[u8]) -> Option<UnsolicitedReply> {
    let &op = pdu.first()?;
    if op == ATT_HANDLE_VALUE_IND && pdu.len() >= 3 {
        return Some(UnsolicitedReply::Confirm([ATT_HANDLE_VALUE_CFM]));
    }
    matches!(
        op,
        0x02 | 0x04 | 0x06 | 0x08 | 0x0A | 0x0C | 0x0E | 0x10 | 0x12 | 0x16 | 0x18 | 0x20
    )
    .then_some(UnsolicitedReply::ErrorNotSupported([
        ATT_ERROR_RSP,
        op,
        0x00,
        0x00,
        ERR_REQ_NOT_SUPPORTED,
    ]))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ArmProgress {
    Waiting,
    Send(Vec<u8>),
    /// Reconnects PSM `0x001F` with `BT_SECURITY_MEDIUM` set prior to
    /// `connect()` and replays the rejected request once authenticated.
    ReconnectAuthenticated(Vec<u8>),
    Armed {
        select_codec_cmd: [u8; 7],
        handles: DoapHandles,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ArmError {
    TooManyRequests,
    Timeout,
    MissingCharacteristics,
    MissingCccd,
    OpusUnsupported,
    Protocol(&'static str),
}

impl ArmError {
    pub fn is_unsupported(self) -> bool {
        matches!(self, Self::OpusUnsupported)
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    ReadDecls { start: u16 },
    FindCccds { from: u16, to: u16 },
    WriteCccd { idx: usize },
    ReadSupportedCodecs,
    Done,
}

pub(super) struct ArmingWalk {
    step: Step,
    decls: Vec<(u16, u16, Option<usize>)>,
    found_vals: [Option<u16>; 6],
    notify_ranges: [(u16, u16); 4],
    cccds: [Option<u16>; 4],
    requests_sent: usize,
    last_request: Vec<u8>,
    auth_escalated: bool,
    deadline: Instant,
}

impl ArmingWalk {
    pub fn start(now: Instant) -> (Self, Vec<u8>) {
        let req = encode_read_decls(0x0001).to_vec();
        let walk = Self {
            step: Step::ReadDecls { start: 0x0001 },
            decls: Vec::new(),
            found_vals: [None; 6],
            notify_ranges: [(0, 0); 4],
            cccds: [None; 4],
            requests_sent: 1,
            last_request: req.clone(),
            auth_escalated: false,
            deadline: now + ARM_STEP_TIMEOUT,
        };
        (walk, req)
    }

    pub fn deadline(&self) -> Option<Instant> {
        (!matches!(self.step, Step::Done)).then_some(self.deadline)
    }

    pub fn on_timeout(&self, now: Instant) -> Result<(), ArmError> {
        if !matches!(self.step, Step::Done) && now >= self.deadline {
            Err(ArmError::Timeout)
        } else {
            Ok(())
        }
    }

    pub fn on_pdu(&mut self, now: Instant, pdu: &[u8]) -> Result<ArmProgress, ArmError> {
        if pdu.len() >= 5
            && pdu[0] == ATT_ERROR_RSP
            && matches!(pdu[4], ERR_INSUFFICIENT_AUTH | ERR_INSUFFICIENT_ENC)
            && !self.auth_escalated
        {
            self.auth_escalated = true;
            self.deadline = now + ARM_STEP_TIMEOUT;
            return Ok(ArmProgress::ReconnectAuthenticated(
                self.last_request.clone(),
            ));
        }
        match self.step {
            Step::ReadDecls { start } => self.handle_read_decls(now, pdu, start),
            Step::FindCccds { from, to } => self.handle_find_cccds(now, pdu, from, to),
            Step::WriteCccd { idx } => self.handle_write_cccd(now, pdu, idx),
            Step::ReadSupportedCodecs => self.handle_supported_codecs(pdu),
            Step::Done => Ok(ArmProgress::Waiting),
        }
    }

    fn issue(&mut self, now: Instant, req: Vec<u8>) -> Result<ArmProgress, ArmError> {
        if self.requests_sent >= ARM_MAX_REQUESTS {
            return Err(ArmError::TooManyRequests);
        }
        self.requests_sent += 1;
        self.last_request.clone_from(&req);
        self.deadline = now + ARM_STEP_TIMEOUT;
        Ok(ArmProgress::Send(req))
    }

    fn handle_read_decls(
        &mut self,
        now: Instant,
        pdu: &[u8],
        start: u16,
    ) -> Result<ArmProgress, ArmError> {
        if is_err_for(pdu, ATT_READ_BY_TYPE_REQ, Some(ERR_ATTR_NOT_FOUND)) {
            return self.finish_decls(now);
        }
        if is_err_for(pdu, ATT_READ_BY_TYPE_REQ, None) {
            return Err(ArmError::Protocol("ReadByType failed"));
        }
        if pdu.first().copied() != Some(ATT_READ_BY_TYPE_RSP) {
            return Ok(ArmProgress::Waiting);
        }
        let item_len = usize::from(*pdu.get(1).ok_or(ArmError::Protocol("short 0x09"))?);
        let body = &pdu[2..];
        if !matches!(item_len, 7 | 21) || body.is_empty() || !body.len().is_multiple_of(item_len) {
            return Err(ArmError::Protocol("invalid 0x2803 entry length"));
        }
        let mut prev_decl: Option<u16> = None;
        for item in body.chunks_exact(item_len) {
            let decl = u16::from_le_bytes([item[0], item[1]]);
            let val = u16::from_le_bytes([item[3], item[4]]);
            if decl < start || prev_decl.is_some_and(|p| decl <= p) || val <= decl {
                return Err(ArmError::Protocol("non-monotonic declaration handle"));
            }
            prev_decl = Some(decl);
            let role = (item_len == 21)
                .then(|| DOAP_UUIDS.iter().position(|u| u.as_slice() == &item[5..21]))
                .flatten();
            if let Some(r) = role
                && self.found_vals[r].is_none()
            {
                self.found_vals[r] = Some(val);
            }
            self.decls.push((decl, val, role));
        }
        let last_decl = prev_decl.expect("body is non-empty");
        if last_decl == u16::MAX {
            self.finish_decls(now)
        } else {
            let next_start = last_decl + 1;
            self.step = Step::ReadDecls { start: next_start };
            self.issue(now, encode_read_decls(next_start).to_vec())
        }
    }

    fn finish_decls(&mut self, now: Instant) -> Result<ArmProgress, ArmError> {
        if self.found_vals.iter().any(Option::is_none) {
            return Err(ArmError::MissingCharacteristics);
        }
        for notify_idx in 0..4 {
            let pos = self
                .decls
                .iter()
                .position(|&(_, _, role)| role == Some(notify_idx + 2))
                .ok_or(ArmError::MissingCharacteristics)?;
            let from = self.decls[pos]
                .1
                .checked_add(1)
                .ok_or(ArmError::MissingCccd)?;
            let end = self
                .decls
                .get(pos + 1)
                .map_or(u16::MAX, |&(d, _, _)| d.saturating_sub(1));
            if from > end {
                return Err(ArmError::MissingCccd);
            }
            self.notify_ranges[notify_idx] = (from, end);
        }
        let min_from = self
            .notify_ranges
            .iter()
            .map(|&(f, _)| f)
            .min()
            .unwrap_or(1);
        let max_to = self
            .notify_ranges
            .iter()
            .map(|&(_, t)| t)
            .max()
            .unwrap_or(1);
        self.step = Step::FindCccds {
            from: min_from,
            to: max_to,
        };
        self.issue(now, encode_find_info(min_from, max_to).to_vec())
    }

    fn handle_find_cccds(
        &mut self,
        now: Instant,
        pdu: &[u8],
        from: u16,
        to: u16,
    ) -> Result<ArmProgress, ArmError> {
        if is_err_for(pdu, ATT_FIND_INFO_REQ, Some(ERR_ATTR_NOT_FOUND)) {
            return self.start_cccd_writes(now);
        }
        if is_err_for(pdu, ATT_FIND_INFO_REQ, None) {
            return Err(ArmError::MissingCccd);
        }
        if pdu.first().copied() != Some(ATT_FIND_INFO_RSP) {
            return Ok(ArmProgress::Waiting);
        }
        let (entry_len, is_u16) = match pdu.get(1).copied() {
            Some(0x01) => (4_usize, true),
            Some(0x02) => (18_usize, false),
            _ => return Err(ArmError::Protocol("unknown FindInformation format")),
        };
        let body = &pdu[2..];
        if body.is_empty() || !body.len().is_multiple_of(entry_len) {
            return Err(ArmError::Protocol("malformed FindInformationRsp"));
        }
        let mut prev_h: Option<u16> = None;
        for item in body.chunks_exact(entry_len) {
            let h = u16::from_le_bytes([item[0], item[1]]);
            if h < from || prev_h.is_some_and(|p| h <= p) {
                return Err(ArmError::Protocol("non-monotonic FindInformation handle"));
            }
            prev_h = Some(h);
            if is_u16 && item[2..4] == [0x02, 0x29] {
                for (idx, &(rf, rt)) in self.notify_ranges.iter().enumerate() {
                    if self.cccds[idx].is_none() && (rf..=rt).contains(&h) {
                        self.cccds[idx] = Some(h);
                    }
                }
            }
        }
        let last = prev_h.expect("body is non-empty");
        if self.cccds.iter().all(Option::is_some) || last >= to {
            self.start_cccd_writes(now)
        } else {
            let next_from = last + 1;
            self.step = Step::FindCccds {
                from: next_from,
                to,
            };
            self.issue(now, encode_find_info(next_from, to).to_vec())
        }
    }

    fn start_cccd_writes(&mut self, now: Instant) -> Result<ArmProgress, ArmError> {
        let h = self
            .cccds
            .iter()
            .all(Option::is_some)
            .then(|| self.cccds[0])
            .flatten()
            .ok_or(ArmError::MissingCccd)?;
        self.step = Step::WriteCccd { idx: 0 };
        self.issue(now, encode_write_cccd(h).to_vec())
    }

    fn handle_write_cccd(
        &mut self,
        now: Instant,
        pdu: &[u8],
        idx: usize,
    ) -> Result<ArmProgress, ArmError> {
        if is_err_for(pdu, ATT_WRITE_REQ, None) {
            return Err(ArmError::Protocol("CCCD WriteReq rejected"));
        }
        if pdu.first().copied() != Some(ATT_WRITE_RSP) {
            return Ok(ArmProgress::Waiting);
        }
        if idx + 1 < 4 {
            let h = self.cccds[idx + 1].ok_or(ArmError::MissingCccd)?;
            self.step = Step::WriteCccd { idx: idx + 1 };
            self.issue(now, encode_write_cccd(h).to_vec())
        } else {
            let [lo, hi] = self.found_vals[0]
                .ok_or(ArmError::MissingCharacteristics)?
                .to_le_bytes();
            self.step = Step::ReadSupportedCodecs;
            self.issue(now, vec![ATT_READ_REQ, lo, hi])
        }
    }

    fn handle_supported_codecs(&mut self, pdu: &[u8]) -> Result<ArmProgress, ArmError> {
        if is_err_for(pdu, ATT_READ_REQ, None) {
            return Err(ArmError::OpusUnsupported);
        }
        if pdu.first().copied() != Some(ATT_READ_RSP) {
            return Ok(ArmProgress::Waiting);
        }
        if !supports_opus_stream_1(&pdu[1..]) {
            return Err(ArmError::OpusUnsupported);
        }
        let [lo, hi] = self.found_vals[1]
            .ok_or(ArmError::MissingCharacteristics)?
            .to_le_bytes();
        let handles = DoapHandles {
            start: self.found_vals[2].ok_or(ArmError::MissingCharacteristics)?,
            stop: self.found_vals[3].ok_or(ArmError::MissingCharacteristics)?,
            send_data: self.found_vals[4].ok_or(ArmError::MissingCharacteristics)?,
            event: self.found_vals[5].ok_or(ArmError::MissingCharacteristics)?,
        };
        self.step = Step::Done;
        Ok(ArmProgress::Armed {
            select_codec_cmd: [ATT_WRITE_CMD, lo, hi, 0x01, 0x01, 0x00, OPUS_CODEC_ID],
            handles,
        })
    }
}

fn is_err_for(pdu: &[u8], req_op: u8, code: Option<u8>) -> bool {
    pdu.len() >= 5
        && pdu[0] == ATT_ERROR_RSP
        && pdu[1] == req_op
        && code.is_none_or(|c| pdu[4] == c)
}

fn encode_read_decls(start: u16) -> [u8; 7] {
    let [lo, hi] = start.to_le_bytes();
    [ATT_READ_BY_TYPE_REQ, lo, hi, 0xff, 0xff, 0x03, 0x28]
}

fn encode_find_info(from: u16, to: u16) -> [u8; 5] {
    let ([f_lo, f_hi], [t_lo, t_hi]) = (from.to_le_bytes(), to.to_le_bytes());
    [ATT_FIND_INFO_REQ, f_lo, f_hi, t_lo, t_hi]
}

fn encode_write_cccd(cccd: u16) -> [u8; 5] {
    let [lo, hi] = cccd.to_le_bytes();
    [ATT_WRITE_REQ, lo, hi, 0x01, 0x00]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl_21(decl: u16, props: u8, val: u16, uuid: [u8; 16]) -> [u8; 21] {
        let mut out = [0_u8; 21];
        out[0..2].copy_from_slice(&decl.to_le_bytes());
        out[2] = props;
        out[3..5].copy_from_slice(&val.to_le_bytes());
        out[5..21].copy_from_slice(&uuid);
        out
    }

    #[test]
    fn uuid_wire_bytes_and_shuffled_arming_walk_match_spec() {
        assert_eq!(
            DOAP_UUIDS[0],
            [
                0xa8, 0x28, 0x69, 0xa0, 0x87, 0x2f, 0x8b, 0x85, 0x01, 0x44, 0xe2, 0xa9, 0xfb, 0xb8,
                0x95, 0xf1
            ]
        );
        assert_eq!(
            DOAP_UUIDS[4],
            [
                0xc6, 0x80, 0x07, 0x61, 0x27, 0x6d, 0xf5, 0x91, 0x46, 0x47, 0x73, 0x64, 0x1d, 0x16,
                0x1c, 0x3f
            ]
        );
        let t0 = Instant::now();
        assert_eq!(
            unsolicited_reply(&[0x02, 0x17, 0x00]).unwrap().as_slice(),
            &[0x01, 0x02, 0x00, 0x00, 0x06]
        );
        assert_eq!(
            unsolicited_reply(&[0x1d, 0x10, 0x00, 0x99])
                .unwrap()
                .as_slice(),
            &[0x1e]
        );

        let (mut walk, req0) = ArmingWalk::start(t0);
        assert_eq!(req0, [0x08, 0x01, 0x00, 0xff, 0xff, 0x03, 0x28]);

        let mut p1 = vec![0x09, 21];
        p1.extend_from_slice(&decl_21(0x0020, 0x14, 0x0021, DOAP_UUIDS[5]));
        p1.extend_from_slice(&decl_21(0x0030, 0x10, 0x0031, DOAP_UUIDS[4]));
        p1.extend_from_slice(&decl_21(0x0040, 0x14, 0x0041, DOAP_UUIDS[3]));
        assert_eq!(
            walk.on_pdu(t0, &p1),
            Ok(ArmProgress::Send(vec![
                0x08, 0x41, 0x00, 0xff, 0xff, 0x03, 0x28
            ]))
        );
        assert_eq!(
            walk.on_pdu(t0, &[0x01, 0x08, 0x41, 0x00, 0x0f]),
            Ok(ArmProgress::ReconnectAuthenticated(vec![
                0x08, 0x41, 0x00, 0xff, 0xff, 0x03, 0x28
            ]))
        );

        let mut p2 = vec![0x09, 21];
        p2.extend_from_slice(&decl_21(0x0050, 0x14, 0x0051, DOAP_UUIDS[2]));
        p2.extend_from_slice(&decl_21(0x0060, 0x04, 0x0061, DOAP_UUIDS[1]));
        p2.extend_from_slice(&decl_21(0x0070, 0x02, 0x0071, DOAP_UUIDS[0]));
        assert_eq!(
            walk.on_pdu(t0, &p2),
            Ok(ArmProgress::Send(vec![
                0x08, 0x71, 0x00, 0xff, 0xff, 0x03, 0x28
            ]))
        );
        assert_eq!(
            walk.on_pdu(t0, &[0x01, 0x08, 0x71, 0x00, 0x0a]),
            Ok(ArmProgress::Send(vec![0x04, 0x22, 0x00, 0x5f, 0x00]))
        );

        let info = [
            0x05, 0x01, 0x22, 0x00, 0x02, 0x29, 0x33, 0x00, 0x02, 0x29, 0x42, 0x00, 0x02, 0x29,
            0x52, 0x00, 0x02, 0x29,
        ];
        assert_eq!(
            walk.on_pdu(t0, &info),
            Ok(ArmProgress::Send(vec![0x12, 0x52, 0x00, 0x01, 0x00]))
        );
        assert_eq!(
            walk.on_pdu(t0, &[0x13]),
            Ok(ArmProgress::Send(vec![0x12, 0x42, 0x00, 0x01, 0x00]))
        );
        assert_eq!(
            walk.on_pdu(t0, &[0x13]),
            Ok(ArmProgress::Send(vec![0x12, 0x33, 0x00, 0x01, 0x00]))
        );
        assert_eq!(
            walk.on_pdu(t0, &[0x13]),
            Ok(ArmProgress::Send(vec![0x12, 0x22, 0x00, 0x01, 0x00]))
        );
        assert_eq!(
            walk.on_pdu(t0, &[0x13]),
            Ok(ArmProgress::Send(vec![0x0a, 0x71, 0x00]))
        );

        let armed = walk
            .on_pdu(t0, &[0x0b, 0x01, 0x01, 0x00, 0x04, 0x07, 0x02, 0x01, 0x01])
            .unwrap();
        assert_eq!(
            armed,
            ArmProgress::Armed {
                select_codec_cmd: [0x52, 0x61, 0x00, 0x01, 0x01, 0x00, 0x07],
                handles: DoapHandles {
                    start: 0x0051,
                    stop: 0x0041,
                    send_data: 0x0031,
                    event: 0x0021
                },
            }
        );
    }

    #[test]
    fn cross_page_non_monotonic_handles_are_rejected_in_decls_and_find_info() {
        let t0 = Instant::now();
        let (mut walk, _) = ArmingWalk::start(t0);

        let mut p1 = vec![0x09, 21];
        p1.extend_from_slice(&decl_21(0x0020, 0x14, 0x0021, DOAP_UUIDS[5]));
        let _ = walk.on_pdu(t0, &p1).unwrap();

        // Page 2 requested `start = 0x0021`; returning `0x0015` violates monotonicity across pages!
        let mut p2_bad = vec![0x09, 21];
        p2_bad.extend_from_slice(&decl_21(0x0015, 0x10, 0x0016, DOAP_UUIDS[4]));
        assert_eq!(
            walk.on_pdu(t0, &p2_bad),
            Err(ArmError::Protocol("non-monotonic declaration handle"))
        );

        // Now verify FindInformation cross-page monotonicity.
        let (mut walk, _) = ArmingWalk::start(t0);
        let mut all_decls = vec![0x09, 21];
        for (i, uuid) in DOAP_UUIDS.iter().copied().enumerate() {
            let base = ((i + 1) as u16) * 0x0010;
            all_decls.extend_from_slice(&decl_21(base, 0x14, base + 1, uuid));
        }
        let _ = walk.on_pdu(t0, &all_decls).unwrap();
        let _ = walk.on_pdu(t0, &[0x01, 0x08, 0x61, 0x00, 0x0a]).unwrap();

        // Page 1 of FindInformation returns handle `0x0035`, so page 2 requests `from = 0x0036`.
        let _ = walk
            .on_pdu(t0, &[0x05, 0x01, 0x35, 0x00, 0x02, 0x29])
            .unwrap();
        // Page 2 returning `0x0032` (< `0x0036`) is rejected.
        assert_eq!(
            walk.on_pdu(t0, &[0x05, 0x01, 0x32, 0x00, 0x02, 0x29]),
            Err(ArmError::Protocol("non-monotonic FindInformation handle"))
        );
    }
}
