//! Windows: Hex's HTTPS stops at TLS 1.2 (#3593).
//!
//! Through some managed proxies, Schannel's TLS 1.3 connections fail
//! partway through a response with `SEC_E_INVALID_TOKEN` or a reset: the
//! server's post-handshake messages (session tickets, key updates) reach
//! Schannel as a "renegotiation" that the Rust binding doesn't get through
//! there. TLS 1.2 has none of those messages, and the same requests then
//! succeed, as they do with `curl --tls-max 1.2`. ureq's own native-tls
//! connector can't cap the version, so this one wraps the connection the
//! same way with a connector that does: platform roots, SNI, and hostname
//! checks as before.

use std::fmt;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use native_tls::{HandshakeError, Protocol, TlsConnector, TlsStream};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, TcpConnector,
    Transport, TransportAdapter,
};

/// The newest TLS version Hex's HTTPS asks Schannel for.
pub const MAX: Protocol = Protocol::Tlsv12;

/// An agent with `config` whose HTTPS connections stop at [`MAX`]: an HTTP
/// CONNECT proxy when configured (signing in with Windows when it asks and
/// the lab is on), else TCP, then TLS.
pub fn agent(config: ureq::config::Config) -> ureq::Agent {
    let connector =
        ().chain(super::proxy_sign_in::SignInProxy::windows())
            .chain(TcpConnector::default())
            .chain(Tls12);
    ureq::Agent::with_parts(config, connector, super::families::Interleaved)
}

/// The Schannel settings Hex connects with.
pub fn connector() -> Result<TlsConnector, native_tls::Error> {
    TlsConnector::builder()
        .min_protocol_version(Some(Protocol::Tlsv12))
        .max_protocol_version(Some(MAX))
        .build()
}

/// Wraps an `https` connection in TLS through [`connector`].
#[derive(Debug)]
struct Tls12;

impl<In: Transport> Connector<In> for Tls12 {
    type Out = Either<In, Tls12Transport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details.uri.host().unwrap_or_default();
        let host = host
            .strip_prefix('[')
            .and_then(|bare| bare.strip_suffix(']'))
            .unwrap_or(host);
        let mut adapter = TransportAdapter::new(transport.boxed());
        adapter.set_timeout(details.timeout);
        let captured = Captured::new(adapter);
        let first = captured.first.clone();
        let stream = match connector()?.connect(host, captured) {
            Ok(stream) => stream,
            Err(error) => {
                // A transport failure (a timeout, a reset) says more than
                // the TLS error it caused.
                if let Some(first) = take(&first) {
                    return Err(first);
                }
                return Err(match error {
                    HandshakeError::Failure(error) => error.into(),
                    HandshakeError::WouldBlock(_) => {
                        io::Error::from(io::ErrorKind::WouldBlock).into()
                    }
                });
            }
        };
        let buffers = LazyBuffers::new(
            details.config.input_buffer_size(),
            details.config.output_buffer_size(),
        );
        Ok(Some(Either::B(Tls12Transport { buffers, stream })))
    }
}

struct Tls12Transport {
    buffers: LazyBuffers,
    stream: TlsStream<Captured>,
}

impl fmt::Debug for Tls12Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tls12Transport").finish()
    }
}

impl Tls12Transport {
    fn failure(&self) -> Option<ureq::Error> {
        take(&self.stream.get_ref().first)
    }
}

impl Transport for Tls12Transport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().inner.set_timeout(timeout);
        let written = self.stream.write_all(&self.buffers.output()[..amount]);
        if let Some(failure) = self.failure() {
            return Err(failure);
        }
        Ok(written?)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().inner.set_timeout(timeout);
        let read = self.stream.read(self.buffers.input_append_buf());
        if let Some(failure) = self.failure() {
            return Err(failure);
        }
        let read = read?;
        self.buffers.input_appended(read);
        Ok(read > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().inner.get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

/// The connection under TLS, keeping its first failure: Schannel only
/// passes on an I/O error's text, which loses a timeout's kind.
struct Captured {
    inner: TransportAdapter,
    first: Arc<Mutex<Option<ureq::Error>>>,
}

impl fmt::Debug for Captured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Captured").finish()
    }
}

impl Captured {
    fn new(inner: TransportAdapter) -> Self {
        Self {
            inner,
            first: Arc::default(),
        }
    }

    fn keep(&self, error: io::Error) -> io::Error {
        let kind = error.kind();
        let text = error.to_string();
        let mut first = self.first.lock().unwrap_or_else(|error| error.into_inner());
        if first.is_none() {
            *first = Some(error.into());
        }
        io::Error::new(kind, text)
    }
}

fn take(first: &Mutex<Option<ureq::Error>>) -> Option<ureq::Error> {
    first
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
}

impl Read for Captured {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf).map_err(|error| self.keep(error))
    }
}

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf).map_err(|error| self.keep(error))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush().map_err(|error| self.keep(error))
    }
}
