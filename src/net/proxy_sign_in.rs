//! Labs › Sign in to proxies with Windows (#4131): an HTTP proxy that
//! answers CONNECT with 407 and offers `Negotiate` or `NTLM` gets the
//! signed-in Windows user's sign-in (`sspi`), as browsers and PowerShell's
//! `-ProxyUseDefaultCredentials` give it, and the CONNECT is retried until
//! the tunnel opens or the proxy refuses.
//!
//! - Credentials are offered only after the proxy asks, only to the
//!   configured proxy (never the destination or a redirect), and the tokens
//!   are neither kept nor logged.
//! - TLS to the destination is unchanged: this only opens the tunnel.
//! - With the lab off, an HTTPS proxy, a proxy URL carrying its own user
//!   name, or no proxy, this is ureq's own `ConnectProxyConnector`.

use std::io::{self, Write};

use ureq::unversioned::transport::{
    ConnectProxyConnector, ConnectionDetails, Connector, Either, NextTimeout, TcpConnector,
    Transport, TransportAdapter,
};
use ureq::{Error, Proxy, ProxyProtocol};

#[cfg(target_os = "windows")]
mod sspi;

/// The most CONNECTs one tunnel sends: Kerberos needs two, NTLM three.
const MAX_ROUNDS: usize = 5;
/// The largest proxy response head read, well under ureq's input buffer.
const MAX_HEAD: usize = 32 * 1024;
/// The largest 407 body read past to keep its connection for the next step.
const MAX_BODY: usize = 1024 * 1024;

/// A Windows sign-in a proxy offers, in the order Hex prefers them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scheme {
    /// SPNEGO: Windows picks Kerberos, else NTLM.
    Negotiate,
    Ntlm,
}

impl Scheme {
    const ALL: [Self; 2] = [Self::Negotiate, Self::Ntlm];

    /// Its name in `Proxy-Authenticate` and `Proxy-Authorization`.
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Negotiate => "Negotiate",
            Self::Ntlm => "NTLM",
        }
    }
}

/// One sign-in exchange with a proxy: each step takes the proxy's token
/// (none at first) and gives the next one to send.
pub(super) trait Handshake: Send {
    fn step(&mut self, challenge: Option<&[u8]>) -> io::Result<Vec<u8>>;
}

/// Starts a [`Handshake`] in `Scheme` with the proxy at the host named.
type Start = fn(Scheme, &str) -> io::Result<Box<dyn Handshake>>;

/// The connector that opens CONNECT tunnels, signing in when asked.
pub(super) struct SignInProxy {
    enabled: fn() -> bool,
    start: Start,
}

impl std::fmt::Debug for SignInProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInProxy").finish()
    }
}

impl SignInProxy {
    /// Signs in through SSPI while the lab is on.
    #[cfg(target_os = "windows")]
    pub(super) fn windows() -> Self {
        Self {
            enabled: crate::labs::windows_proxy_sign_in,
            start: sspi::start,
        }
    }

    /// The proxy this connection signs in to, or `None` to leave it to ureq.
    fn proxy<'a>(&self, details: &ConnectionDetails<'a>) -> Option<&'a Proxy> {
        let proxy = details.config.proxy()?;
        let ours = proxy.protocol() == ProxyProtocol::Http
            && proxy.username().is_none()
            && proxy.password().is_none()
            && !proxy.is_no_proxy(details.uri);
        (ours && (self.enabled)()).then_some(proxy)
    }

    fn tunnel(
        &self,
        details: &ConnectionDetails,
        proxy: &Proxy,
    ) -> Result<Box<dyn Transport>, Error> {
        let target = target(details, proxy)?;
        let mut connection = open(details, proxy)?;
        let mut exchange: Option<(Scheme, Box<dyn Handshake>)> = None;
        let mut authorization: Option<String> = None;
        for _ in 0..MAX_ROUNDS {
            connection = send(connection, details, &target, authorization.as_deref())?;
            let head = read_head(connection.as_mut(), details.timeout)?;
            match head.status {
                200 => return Ok(connection),
                407 => {}
                status => {
                    return Err(Error::ConnectProxyFailed(format!(
                        "proxy server responded {status}"
                    )));
                }
            }
            let offers = head.challenges();
            let signed_in_before = exchange.is_some();
            let (scheme, token) = match &mut exchange {
                None => {
                    let Some((scheme, _)) = Scheme::ALL
                        .into_iter()
                        .find_map(|scheme| offers.iter().find(|(offered, _)| *offered == scheme))
                    else {
                        return Err(refused("it doesn't offer a Windows sign-in"));
                    };
                    let mut handshake = (self.start)(*scheme, proxy.host()).map_err(windows)?;
                    let token = handshake.step(None).map_err(windows)?;
                    exchange = Some((*scheme, handshake));
                    (*scheme, token)
                }
                Some((scheme, handshake)) => {
                    let challenge = offers
                        .iter()
                        .find_map(|(offered, token)| (offered == scheme).then_some(token))
                        .and_then(Option::as_deref)
                        .ok_or_else(|| refused("it turned down this Windows account"))?;
                    (*scheme, handshake.step(Some(challenge)).map_err(windows)?)
                }
            };
            authorization = Some(format!("{} {}", scheme.name(), encode(&token)));
            if !skip_body(connection.as_mut(), &head, details.timeout)? {
                // NTLM signs in one connection: only a first answer may close.
                if signed_in_before {
                    return Err(refused("it closed the connection while signing in"));
                }
                connection = open(details, proxy)?;
            }
        }
        Err(refused("its sign-in didn't finish"))
    }
}

impl<In: Transport> Connector<In> for SignInProxy {
    type Out = Either<In, Box<dyn Transport>>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, Error> {
        match (&chained, self.proxy(details)) {
            (None, Some(proxy)) => Ok(Some(Either::B(self.tunnel(details, proxy)?))),
            _ => ConnectProxyConnector::default().connect(details, chained),
        }
    }
}

fn refused(why: &str) -> Error {
    Error::ConnectProxyFailed(format!("proxy server responded 407: {why}"))
}

fn windows(error: io::Error) -> Error {
    Error::ConnectProxyFailed(format!("Windows couldn't sign in to the proxy ({error})"))
}

/// The CONNECT target, `host:port`, as ureq names it.
fn target(details: &ConnectionDetails, proxy: &Proxy) -> Result<String, Error> {
    let uri = details.uri;
    let host = uri
        .host()
        .ok_or_else(|| Error::BadUri(format!("{uri} has no host")))?;
    let https = uri.scheme_str() == Some("https");
    let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
    if proxy.resolve_target()
        && let Some(address) = details.addrs.first()
    {
        return Ok(address.to_string());
    }
    Ok(format!("{host}:{port}"))
}

/// A new TCP connection to `proxy`, through the agent's resolver.
fn open(details: &ConnectionDetails, proxy: &Proxy) -> Result<Box<dyn Transport>, Error> {
    let uri = proxy.uri();
    let addrs = details
        .resolver
        .resolve(uri, details.config, details.timeout)?;
    let to_proxy = ConnectionDetails {
        uri,
        addrs,
        config: details.config,
        request_level: details.request_level,
        resolver: details.resolver,
        now: details.now,
        timeout: details.timeout,
        current_time: details.current_time.clone(),
        run_connector: details.run_connector.clone(),
    };
    match TcpConnector::default().connect(&to_proxy, None::<()>)? {
        Some(Either::B(tcp)) => Ok(tcp.boxed()),
        _ => Err(Error::ConnectionFailed),
    }
}

fn send(
    connection: Box<dyn Transport>,
    details: &ConnectionDetails,
    target: &str,
    authorization: Option<&str>,
) -> Result<Box<dyn Transport>, Error> {
    let mut writer = TransportAdapter::new(connection);
    writer.set_timeout(details.timeout);
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    match details.config.user_agent() {
        ureq::config::AutoHeaderValue::Provided(agent) => {
            request.push_str(&format!("User-Agent: {agent}\r\n"));
        }
        ureq::config::AutoHeaderValue::Default => {
            request.push_str(&format!("User-Agent: hex/{}\r\n", crate::VERSION));
        }
        ureq::config::AutoHeaderValue::None => {}
    }
    request.push_str("Proxy-Connection: Keep-Alive\r\n");
    if let Some(authorization) = authorization {
        request.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
    }
    request.push_str("\r\n");
    writer.write_all(request.as_bytes())?;
    writer.flush()?;
    Ok(writer.into_inner())
}

/// A proxy response's status line and headers.
#[derive(Debug)]
struct Head {
    status: u16,
    http10: bool,
    headers: Vec<(String, String)>,
}

impl Head {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.split("\r\n");
        let mut status = lines.next()?.split_ascii_whitespace();
        let version = status.next()?;
        if !version.starts_with("HTTP/1.") {
            return None;
        }
        let status = status.next()?.parse().ok()?;
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        Some(Self {
            status,
            http10: version == "HTTP/1.0",
            headers,
        })
    }

    fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    /// The Windows sign-ins `Proxy-Authenticate` offers, each with the
    /// token it carries.
    fn challenges(&self) -> Vec<(Scheme, Option<Vec<u8>>)> {
        self.values("proxy-authenticate")
            .flat_map(|value| value.split(','))
            .filter_map(|offer| {
                let mut words = offer.split_ascii_whitespace();
                let name = words.next()?;
                let scheme = Scheme::ALL
                    .into_iter()
                    .find(|scheme| scheme.name().eq_ignore_ascii_case(name))?;
                Some((scheme, words.next().and_then(decode)))
            })
            .collect()
    }

    /// Whether the proxy keeps this connection open after the response.
    fn keeps_alive(&self) -> bool {
        let says = |word: &str| {
            self.values("connection")
                .chain(self.values("proxy-connection"))
                .flat_map(|value| value.split(','))
                .any(|token| token.trim().eq_ignore_ascii_case(word))
        };
        !says("close") && (!self.http10 || says("keep-alive"))
    }
}

fn read_head(connection: &mut dyn Transport, timeout: NextTimeout) -> Result<Head, Error> {
    loop {
        let input = connection.buffers().input();
        if let Some(end) = input.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = Head::parse(&input[..end])
                .ok_or_else(|| Error::ConnectProxyFailed("proxy server answered oddly".into()))?;
            connection.buffers().input_consume(end + 4);
            return Ok(head);
        }
        if input.len() > MAX_HEAD {
            return Err(Error::ConnectProxyFailed(
                "proxy server's answer is too long".into(),
            ));
        }
        connection.buffers().input_consume(0);
        if !connection.await_input(timeout)? {
            return Err(Error::ConnectProxyFailed(
                "proxy server did not respond".into(),
            ));
        }
    }
}

/// Reads past a 407's body; `false` when the connection can't carry the
/// next step (the proxy closes it, or its body's length isn't given).
fn skip_body(
    connection: &mut dyn Transport,
    head: &Head,
    timeout: NextTimeout,
) -> Result<bool, Error> {
    if !head.keeps_alive() || head.values("transfer-encoding").next().is_some() {
        return Ok(false);
    }
    let Some(mut left) = head
        .values("content-length")
        .next()
        .and_then(|length| length.parse::<usize>().ok())
        .filter(|length| *length <= MAX_BODY)
    else {
        return Ok(false);
    };
    while left > 0 {
        let buffered = connection.buffers().input().len().min(left);
        connection.buffers().input_consume(buffered);
        left -= buffered;
        if left > 0 && !connection.await_input(timeout)? {
            return Ok(false);
        }
    }
    Ok(true)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from_be_bytes([
            0,
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ]);
        let digit = |shift: u32| char::from(BASE64[((n >> shift) & 63) as usize]);
        out.push(digit(18));
        out.push(digit(12));
        out.push(if chunk.len() > 1 { digit(6) } else { '=' });
        out.push(if chunk.len() > 2 { digit(0) } else { '=' });
    }
    out
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut bits = 0u32;
    let mut count = 0;
    for byte in text.bytes() {
        let value = BASE64.iter().position(|digit| *digit == byte)? as u32;
        bits = bits << 6 | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "proxy_sign_in_tests.rs"]
mod tests;
