//! Unprivileged Linux BR/EDR L2CAP `SOCK_SEQPACKET` channels (`0x1001` AAP and
//! `0x001F` ATT) and an `AF_UNIX` `SOCK_SEQPACKET` pair for deterministic tests
//! and worker wakeups. This is the only module in `linux::airpods` that uses
//! `unsafe`.

#![allow(unsafe_code)]

use std::fmt;
use std::io;
use std::mem::{align_of, offset_of, size_of};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use super::BdAddr;

pub(super) const AF_BLUETOOTH: i32 = libc::AF_BLUETOOTH;
pub(super) const BTPROTO_L2CAP: i32 = 0;
pub(super) const SOL_L2CAP: i32 = 6;
pub(super) const L2CAP_OPTIONS: i32 = 0x01;
pub(super) const L2CAP_MODE_BASIC: u8 = 0x00;
pub(super) const SOL_BLUETOOTH: i32 = libc::SOL_BLUETOOTH;
pub(super) const BT_SECURITY: i32 = 4;
pub(super) const BT_SECURITY_LOW: u8 = 1;
pub(super) const BT_SECURITY_MEDIUM: u8 = 2;
pub(super) const BDADDR_BREDR: u8 = 0;
pub(super) const PSM_AAP: u16 = 0x1001;
pub(super) const PSM_ATT: u16 = 0x001F;
pub(super) const AAP_IMTU: u16 = 2582;
pub(super) const ATT_IMTU: u16 = 672;
pub(super) const MAX_SDU_BYTES: usize = 4096;

const HUP_ERR_MASK: i16 = libc::POLLHUP | libc::POLLRDHUP | libc::POLLERR | libc::POLLNVAL;

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SockaddrL2 {
    pub l2_family: u16,
    pub l2_psm: u16,
    pub l2_bdaddr: [u8; 6],
    pub l2_cid: u16,
    pub l2_bdaddr_type: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct L2capOptions {
    pub omtu: u16,
    pub imtu: u16,
    pub flush_to: u16,
    pub mode: u8,
    pub fcs: u8,
    pub max_tx: u8,
    pub _pad: u8,
    pub txwin_size: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct BtSecurity {
    pub level: u8,
    pub key_size: u8,
}

const _: () = {
    assert!(size_of::<SockaddrL2>() == 14 && align_of::<SockaddrL2>() == 2);
    assert!(offset_of!(SockaddrL2, l2_family) == 0 && offset_of!(SockaddrL2, l2_psm) == 2);
    assert!(offset_of!(SockaddrL2, l2_bdaddr) == 4 && offset_of!(SockaddrL2, l2_cid) == 10);
    assert!(offset_of!(SockaddrL2, l2_bdaddr_type) == 12);
    assert!(size_of::<L2capOptions>() == 12 && align_of::<L2capOptions>() == 2);
    assert!(offset_of!(L2capOptions, omtu) == 0 && offset_of!(L2capOptions, imtu) == 2);
    assert!(offset_of!(L2capOptions, flush_to) == 4 && offset_of!(L2capOptions, mode) == 6);
    assert!(offset_of!(L2capOptions, fcs) == 7 && offset_of!(L2capOptions, max_tx) == 8);
    assert!(offset_of!(L2capOptions, txwin_size) == 10);
    assert!(size_of::<BtSecurity>() == 2 && align_of::<BtSecurity>() == 1);
    assert!(offset_of!(BtSecurity, level) == 0 && offset_of!(BtSecurity, key_size) == 1);
};

#[derive(Debug)]
pub(super) enum DialError {
    Unsupported,
    Timeout,
    Refused,
    Busy,
    Unreachable,
    Io(io::Error),
}

impl DialError {
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported)
    }
}

impl fmt::Display for DialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("Bluetooth L2CAP unsupported on this host"),
            Self::Timeout => f.write_str("L2CAP connect timed out"),
            Self::Refused => f.write_str("AirPods refused L2CAP connection"),
            Self::Busy => f.write_str("L2CAP channel busy"),
            Self::Unreachable => f.write_str("Bluetooth adapter or AirPods unreachable"),
            Self::Io(err) => write!(f, "L2CAP connect failed: {err}"),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum ChannelError {
    Closed,
    WouldBlock,
    Io(i32),
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Recv {
    Pdu(usize),
    EmptySdu,
    Truncated(usize),
    WouldBlock,
    Closed,
    Error(i32),
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PollOutcome {
    pub wake: i16,
    pub aap: i16,
    pub att: i16,
}

pub(super) struct Channel(OwnedFd);

impl Channel {
    pub fn dial(
        addr: BdAddr,
        psm: u16,
        imtu: u16,
        sec_level: u8,
        timeout: Duration,
    ) -> Result<Self, DialError> {
        let flags = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
        // SAFETY: Valid Linux `socket` syscall with `SOCK_CLOEXEC`; negative return checked below.
        let raw = unsafe { libc::socket(AF_BLUETOOTH, flags, BTPROTO_L2CAP) };
        if raw < 0 {
            return Err(map_dial_errno(io::Error::last_os_error()));
        }
        // SAFETY: `raw` is a fresh owned file descriptor returned by `libc::socket`.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        configure_l2cap_options(&fd, imtu).map_err(DialError::Io)?;
        let sec = BtSecurity {
            level: sec_level,
            key_size: 0,
        };
        setsockopt_pod(&fd, SOL_BLUETOOTH, BT_SECURITY, &sec).map_err(DialError::Io)?;
        let _ = setsockopt_pod(&fd, libc::SOL_SOCKET, libc::SO_RCVBUF, &262_144_i32);
        set_sndtimeo(&fd, timeout).map_err(DialError::Io)?;

        let sa = SockaddrL2 {
            l2_family: AF_BLUETOOTH as u16,
            l2_psm: psm.to_le(),
            l2_bdaddr: addr.to_hci_le(),
            l2_cid: 0,
            l2_bdaddr_type: BDADDR_BREDR,
        };
        let deadline = Instant::now() + timeout;
        loop {
            let len = size_of::<SockaddrL2>() as libc::socklen_t;
            // SAFETY: `sa` is a 14-byte `#[repr(C)]` `sockaddr_l2` matching `AF_BLUETOOTH`.
            if unsafe { libc::connect(fd.as_raw_fd(), (&raw const sa).cast(), len) } == 0 {
                break;
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                let rem = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or(DialError::Timeout)?;
                set_sndtimeo(&fd, rem).map_err(DialError::Io)?;
                continue;
            }
            return Err(map_dial_errno(err));
        }
        set_nonblocking(&fd).map_err(DialError::Io)?;
        Ok(Self(fd))
    }

    pub fn pair() -> io::Result<(Self, Self)> {
        let mut fds = [-1_i32; 2];
        let flags = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
        // SAFETY: `fds` holds 2 valid `c_int` slots; `CLOEXEC | NONBLOCK` set atomically.
        if unsafe { libc::socketpair(libc::AF_UNIX, flags, 0, fds.as_mut_ptr()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `socketpair` succeeded and initialized two owned descriptors.
        unsafe {
            Ok((
                Self(OwnedFd::from_raw_fd(fds[0])),
                Self(OwnedFd::from_raw_fd(fds[1])),
            ))
        }
    }

    pub fn escalate_security(&self, level: u8) -> io::Result<()> {
        setsockopt_pod(
            &self.0,
            SOL_BLUETOOTH,
            BT_SECURITY,
            &BtSecurity { level, key_size: 0 },
        )
    }

    pub fn send(&self, pdu: &[u8]) -> Result<(), ChannelError> {
        loop {
            // SAFETY: `pdu` is valid for `pdu.len()` bytes; `MSG_NOSIGNAL` suppresses `SIGPIPE`.
            let rc = unsafe {
                libc::send(
                    self.0.as_raw_fd(),
                    pdu.as_ptr().cast(),
                    pdu.len(),
                    libc::MSG_NOSIGNAL,
                )
            };
            if rc >= 0 {
                return Ok(());
            }
            match io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO)
            {
                libc::EINTR => continue,
                libc::EAGAIN => return Err(ChannelError::WouldBlock),
                libc::ECONNRESET | libc::ENOTCONN | libc::EPIPE | libc::EBADF => {
                    return Err(ChannelError::Closed);
                }
                other => return Err(ChannelError::Io(other)),
            }
        }
    }

    pub fn recv(&self, buf: &mut [u8; MAX_SDU_BYTES], last_revents: i16) -> Recv {
        loop {
            let flags = libc::MSG_TRUNC | libc::MSG_DONTWAIT;
            // SAFETY: `buf` is valid writable memory of `MAX_SDU_BYTES` bytes.
            let rc = unsafe {
                libc::recv(
                    self.0.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    flags,
                )
            };
            if rc > buf.len() as isize {
                return Recv::Truncated(rc as usize);
            }
            if rc > 0 {
                return Recv::Pdu(rc as usize);
            }
            if rc == 0 {
                let revents = last_revents | poll_one(self.0.as_raw_fd(), 0);
                return if (revents & HUP_ERR_MASK) != 0 {
                    Recv::Closed
                } else {
                    Recv::EmptySdu
                };
            }
            match io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO)
            {
                libc::EINTR => continue,
                libc::EAGAIN if (last_revents & HUP_ERR_MASK) != 0 => return Recv::Closed,
                libc::EAGAIN => return Recv::WouldBlock,
                libc::ECONNRESET | libc::ENOTCONN | libc::EPIPE | libc::EBADF => {
                    return Recv::Closed;
                }
                other => return Recv::Error(other),
            }
        }
    }
}

pub(super) fn poll_channels(
    aap: Option<&Channel>,
    att: Option<&Channel>,
    wake: &Channel,
    timeout: Option<Duration>,
) -> PollOutcome {
    let pfd = |ch: Option<&Channel>| libc::pollfd {
        fd: ch.map_or(-1, |c| c.0.as_raw_fd()),
        events: libc::POLLIN | libc::POLLRDHUP,
        revents: 0,
    };
    let mut pfds = [pfd(Some(wake)), pfd(aap), pfd(att)];
    let ms = timeout.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i32);
    // SAFETY: `pfds` has 3 valid `pollfd` entries (`fd = -1` entries are ignored by `poll`).
    let _ = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, ms) };
    PollOutcome {
        wake: pfds[0].revents,
        aap: pfds[1].revents,
        att: pfds[2].revents,
    }
}

fn poll_one(fd: i32, timeout_ms: i32) -> i16 {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN | libc::POLLRDHUP,
        revents: 0,
    };
    // SAFETY: Single valid `pollfd` on stack.
    let _ = unsafe { libc::poll(&raw mut pfd, 1, timeout_ms) };
    pfd.revents
}

fn map_dial_errno(err: io::Error) -> DialError {
    match err.raw_os_error() {
        Some(libc::EAFNOSUPPORT | libc::EPROTONOSUPPORT | libc::ESOCKTNOSUPPORT) => {
            DialError::Unsupported
        }
        Some(libc::EINPROGRESS | libc::ETIMEDOUT | libc::EAGAIN) => DialError::Timeout,
        Some(libc::ECONNREFUSED) => DialError::Refused,
        Some(libc::EADDRINUSE | libc::EBUSY) => DialError::Busy,
        Some(libc::EHOSTUNREACH | libc::ENETUNREACH | libc::ENODEV | libc::ENETDOWN) => {
            DialError::Unreachable
        }
        _ => DialError::Io(err),
    }
}

fn setsockopt_pod<T>(fd: &OwnedFd, level: i32, name: i32, val: &T) -> io::Result<()> {
    let len = size_of::<T>() as libc::socklen_t;
    // SAFETY: `val` is an initialized `#[repr(C)]`/primitive value of `size_of::<T>()` bytes.
    let rc =
        unsafe { libc::setsockopt(fd.as_raw_fd(), level, name, (&raw const *val).cast(), len) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn configure_l2cap_options(fd: &OwnedFd, imtu: u16) -> io::Result<()> {
    let mut opts = L2capOptions::default();
    let mut len = size_of::<L2capOptions>() as libc::socklen_t;
    // SAFETY: `opts` is a 12-byte `L2capOptions` buffer matching `SOL_L2CAP`/`L2CAP_OPTIONS`.
    if unsafe {
        libc::getsockopt(
            fd.as_raw_fd(),
            SOL_L2CAP,
            L2CAP_OPTIONS,
            (&raw mut opts).cast(),
            &raw mut len,
        )
    } < 0
    {
        return Err(io::Error::last_os_error());
    }
    opts.omtu = 0;
    opts.imtu = imtu;
    opts.flush_to = 0xFFFF;
    opts.mode = L2CAP_MODE_BASIC;
    opts.fcs = 1;
    opts.max_tx = 3;
    opts.txwin_size = 63;
    setsockopt_pod(fd, SOL_L2CAP, L2CAP_OPTIONS, &opts)
}

fn set_sndtimeo(fd: &OwnedFd, timeout: Duration) -> io::Result<()> {
    let tv = libc::timeval {
        tv_sec: timeout.as_secs() as libc::time_t,
        tv_usec: timeout.subsec_micros() as libc::suseconds_t,
    };
    setsockopt_pod(fd, libc::SOL_SOCKET, libc::SO_SNDTIMEO, &tv)
}

fn set_nonblocking(fd: &OwnedFd) -> io::Result<()> {
    // SAFETY: Standard `F_GETFL` / `F_SETFL` on owned fd.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Setting `O_NONBLOCK` on owned fd.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sockaddr_l2_and_bdaddr_match_linux_kernel_hci_byte_order() {
        let addr = BdAddr::parse("11:22:33:44:55:66").unwrap();
        assert_eq!(addr.to_string(), "11:22:33:44:55:66");
        assert_eq!(addr.underscore_id(), "11_22_33_44_55_66");
        assert_eq!(addr.to_hci_le(), [0x66, 0x55, 0x44, 0x33, 0x22, 0x11]);

        let mut sa: SockaddrL2 = unsafe { std::mem::zeroed() };
        sa.l2_family = AF_BLUETOOTH as u16;
        sa.l2_psm = PSM_AAP.to_le();
        sa.l2_bdaddr = addr.to_hci_le();
        sa.l2_cid = 0;
        sa.l2_bdaddr_type = BDADDR_BREDR;

        let raw: [u8; 14] = unsafe { std::mem::transmute(sa) };
        assert_eq!(
            raw,
            [
                0x1f, 0x00, 0x01, 0x10, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0x00, 0x00, 0x00, 0x00
            ]
        );
    }

    #[test]
    fn seqpacket_pair_preserves_sdu_boundaries_truncation_drain_and_zero_byte_sdu() {
        let (tx, rx) = Channel::pair().unwrap();
        let (_wake_tx, wake_rx) = Channel::pair().unwrap();
        let mut buf = [0_u8; MAX_SDU_BYTES];

        tx.send(&[0xAA]).unwrap();
        tx.send(&[0xBB; 100]).unwrap();
        tx.send(&[]).unwrap();
        tx.send(&[0xCC; 3]).unwrap();

        let p = poll_channels(Some(&rx), None, &wake_rx, Some(Duration::from_millis(50)));
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::Pdu(1));
        assert_eq!(buf[0], 0xAA);
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::Pdu(100));
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::EmptySdu);
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::Pdu(3));
        assert_eq!(rx.recv(&mut buf, 0), Recv::WouldBlock);

        let big = vec![0x5A_u8; 5_000];
        tx.send(&big).unwrap();
        assert_eq!(rx.recv(&mut buf, libc::POLLIN), Recv::Truncated(5_000));
        assert_eq!(rx.recv(&mut buf, 0), Recv::WouldBlock);

        tx.send(&[1, 2, 3, 4]).unwrap();
        tx.send(&[5, 6]).unwrap();
        drop(tx);

        let p = poll_channels(Some(&rx), None, &wake_rx, Some(Duration::from_millis(50)));
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::Pdu(4));
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::Pdu(2));
        assert_eq!(rx.recv(&mut buf, p.aap), Recv::Closed);
    }

    #[test]
    fn einprogress_on_blocking_connect_maps_to_timeout() {
        assert!(matches!(
            map_dial_errno(io::Error::from_raw_os_error(libc::EINPROGRESS)),
            DialError::Timeout
        ));
        assert!(map_dial_errno(io::Error::from_raw_os_error(libc::EAFNOSUPPORT)).is_unsupported());
        assert!(matches!(
            map_dial_errno(io::Error::from_raw_os_error(libc::ECONNREFUSED)),
            DialError::Refused
        ));
        assert!(matches!(
            map_dial_errno(io::Error::from_raw_os_error(libc::EBUSY)),
            DialError::Busy
        ));
    }
}
