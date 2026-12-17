//! Fetches signing metadata only from explicitly configured loopback endpoints.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use azure_double_provider::Origins;
use azure_double_provider::http::Uri;
use azure_double_state::{Precondition, Store};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;

/// How long a cached answer (an OIDC discovery document or its JWKS) stays valid, in shared
/// service clock seconds, before `fetch` goes back to the network. Short enough that a rotated
/// signing key is picked up within minutes of every validating vault's cache expiring, long
/// enough that a burst of token validations does not refetch authority metadata on every single
/// request.
const DEFAULT_TTL_SECONDS: i64 = 300;

/// Picks the first resolved address that is both IPv4 and a loopback address, so a hostname
/// string that merely *says* `localhost` (checked by [`local_uri`]) can never cause an actual
/// connection to a non-loopback destination if the host's name resolution (a stale `/etc/hosts`
/// entry, a misconfigured resolver, or any other DNS answer for that literal string) ever maps it
/// elsewhere. The string check and this post-resolution check are deliberately separate layers:
/// one constrains what a caller may configure, the other constrains where the socket may land.
pub(crate) fn pick_loopback_address(
    mut addrs: impl Iterator<Item = std::net::SocketAddr>,
) -> Option<std::net::SocketAddr> {
    addrs.find(|address| address.is_ipv4() && address.ip().is_loopback())
}

pub(crate) fn local_uri(url: &str) -> Option<Uri> {
    let uri: Uri = url.parse().ok()?;
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || !matches!(uri.host(), Some("localhost" | "127.0.0.1"))
        || uri.authority()?.as_str().contains('@')
    {
        return None;
    }
    Some(uri)
}

/// Returns the metadata at `url`, from `cache` when a prior fetch there is still within
/// [`DEFAULT_TTL_SECONDS`] of `now`, the shared service clock in seconds. Using the shared clock
/// lets tests control when cached metadata expires.
pub(crate) fn fetch(
    cache: &Store<(Value, i64)>,
    url: &str,
    certificate: Option<&str>,
    now: i64,
) -> Result<Value, String> {
    fetch_with_ttl(cache, url, certificate, now, DEFAULT_TTL_SECONDS)
}

/// Same as [`fetch`], but lets callers choose the cache TTL, so tests can exercise cache expiry
/// (and the resulting key rotation refetch) without waiting on [`DEFAULT_TTL_SECONDS`].
pub(crate) fn fetch_with_ttl(
    cache: &Store<(Value, i64)>,
    url: &str,
    certificate: Option<&str>,
    now: i64,
    ttl_seconds: i64,
) -> Result<Value, String> {
    if let Some(entry) = cache.get(url) {
        let (value, expires_at) = &*entry.value;
        if *expires_at > now {
            return Ok(value.clone());
        }
    }
    let value = fetch_uncached(url, certificate)?;
    // A lost race against a concurrent fetch for the same URL just overwrites with an equally
    // fresh value; the store's own compare-and-swap loop handles the race without a lock.
    let _ = cache.put(url, (value.clone(), now + ttl_seconds), Precondition::None);
    Ok(value)
}

/// Returns the metadata at `url` on one of Azure Double's own listeners, cached as [`fetch`]
/// caches. A vault created through the Resource Manager checks tokens this way: it trusts the
/// sign-in authority Azure Double runs, over the TLS trust Azure Double recorded for it.
pub(crate) fn fetch_own(
    cache: &Store<(Value, i64)>,
    origins: &Origins,
    url: &str,
    now: i64,
) -> Result<Value, String> {
    if let Some(entry) = cache.get(url) {
        let (value, expires_at) = &*entry.value;
        if *expires_at > now {
            return Ok(value.clone());
        }
    }
    let response = origins.fetch(url).map_err(|error| error.to_string())?;
    if response.status() != 200 {
        return Err("Authority metadata request did not return 200.".to_owned());
    }
    let value: Value =
        serde_json::from_slice(response.body()).map_err(|error| error.to_string())?;
    let _ = cache.put(
        url,
        (value.clone(), now + DEFAULT_TTL_SECONDS),
        Precondition::None,
    );
    Ok(value)
}

fn fetch_uncached(url: &str, certificate: Option<&str>) -> Result<Value, String> {
    let uri = local_uri(url).ok_or("Authority metadata must use a loopback origin.")?;
    let host = uri.host().ok_or("Missing authority host.")?;
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("https") {
            443
        } else {
            80
        });
    let address = pick_loopback_address(
        (host.trim_matches(['[', ']']), port)
            .to_socket_addrs()
            .map_err(|error| error.to_string())?,
    )
    .ok_or("Authority host did not resolve to a loopback address.")?;
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| error.to_string())?;
    if uri.scheme_str() == Some("https") {
        let mut roots = RootCertStore::empty();
        let certificate = certificate.ok_or("HTTPS authority requires authorityCertificate.")?;
        for certificate in CertificateDer::pem_slice_iter(certificate.as_bytes()) {
            roots
                .add(certificate.map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        }
        #[expect(
            deprecated,
            reason = "The ring provider is sufficient for loopback TLS in the emulator."
        )]
        let provider = rustls::crypto::ring::default_provider();
        let config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|error| error.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = host
            .to_owned()
            .try_into()
            .map_err(|_error| "Invalid TLS name.")?;
        let connection =
            ClientConnection::new(Arc::new(config), name).map_err(|error| error.to_string())?;
        exchange(StreamOwned::new(connection, stream), &uri)
    } else {
        exchange(stream, &uri)
    }
}

fn exchange(mut stream: impl Read + Write, uri: &Uri) -> Result<Value, String> {
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        uri.path_and_query().map_or("/", |path| path.as_str()),
        uri.authority().ok_or("Missing authority.")?
    )
    .map_err(|error| error.to_string())?;
    stream.flush().map_err(|error| error.to_string())?;
    let mut answer = Vec::new();
    stream
        .take(1_048_577)
        .read_to_end(&mut answer)
        .map_err(|error| error.to_string())?;
    if answer.len() > 1_048_576 {
        return Err("Authority response exceeds 1 MiB.".to_owned());
    }
    let end = answer
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .ok_or("Invalid authority HTTP response.")?;
    let head = std::str::from_utf8(&answer[..end]).map_err(|error| error.to_string())?;
    if head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        != Some("200")
    {
        return Err("Authority metadata request did not return 200.".to_owned());
    }
    let mut body = answer[end + 4..].to_vec();
    if head.lines().any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.trim().eq_ignore_ascii_case("chunked")
        })
    }) {
        body = dechunk(&body).ok_or("Invalid authority chunk framing.")?;
    }
    serde_json::from_slice(&body).map_err(|error| error.to_string())
}

fn dechunk(mut bytes: &[u8]) -> Option<Vec<u8>> {
    let mut result = Vec::new();
    loop {
        let end = bytes.windows(2).position(|bytes| bytes == b"\r\n")?;
        let size = std::str::from_utf8(&bytes[..end]).ok()?.split(';').next()?;
        let size = usize::from_str_radix(size, 16).ok()?;
        bytes = bytes.get(end + 2..)?;
        if size == 0 {
            return Some(result);
        }
        result.extend_from_slice(bytes.get(..size)?);
        if bytes.get(size..size + 2)? != b"\r\n" {
            return None;
        }
        bytes = bytes.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use azure_double_state::Store;
    use serde_json::Value;

    use super::{fetch_with_ttl, pick_loopback_address};

    /// Simulates what the old `.find(SocketAddr::is_ipv4)` selection did: it is IPv4-only with no
    /// loopback check, so a resolver answer list with a non-loopback address ordered first (the
    /// shape a poisoned `/etc/hosts` entry or a misbehaving resolver would produce for the literal
    /// string `localhost`) would make the old code connect there instead of refusing. Before the
    /// `pick_loopback_address` fix landed, this assertion failed: the old selection returned the
    /// public address, not the loopback one.
    #[test]
    fn pick_loopback_address_skips_a_resolved_non_loopback_answer() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        let spoofed_public = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443);
        let genuine_loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 443);
        let resolved = vec![spoofed_public, genuine_loopback].into_iter();
        assert_eq!(pick_loopback_address(resolved), Some(genuine_loopback));
    }

    #[test]
    fn pick_loopback_address_refuses_when_nothing_resolved_is_loopback() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        let spoofed_public = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443);
        let resolved = vec![spoofed_public].into_iter();
        assert_eq!(pick_loopback_address(resolved), None);
    }

    /// Starts a minimal HTTP/1.1 server on loopback that always answers the same JSON body and
    /// counts how many requests it fully answered, so a test can observe whether `fetch` talks to
    /// the network on every call or answers a cached call without it. Counts only completed
    /// exchanges (not bare accepted sockets), so a transient reset on a half-open connection,
    /// which this sandboxed host occasionally raises independently of this cache's own logic,
    /// does not inflate the count past what `fetch` actually read an answer from.
    fn serve(body: &'static str) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
        let address = listener.local_addr().expect("listener local address");
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&hits);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut discard = [0_u8; 1024];
                if std::io::Read::read(&mut stream, &mut discard).is_err() {
                    continue;
                }
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                if std::io::Write::write_all(&mut stream, answer.as_bytes()).is_ok() {
                    counted.fetch_add(1, Ordering::SeqCst);
                }
                // Shut down the write half and drain any trailing bytes before the socket drops,
                // instead of letting the OS tear down a socket that still has unread data: on
                // this host that produces a client-visible connection reset instead of a clean
                // end-of-file, even though the response was already written in full.
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let mut drain = [0_u8; 256];
                while matches!(std::io::Read::read(&mut stream, &mut drain), Ok(read) if read > 0) {
                }
            }
        });
        (format!("http://{address}/metadata"), hits)
    }

    /// Retries a transient loopback connection reset, which this sandboxed host occasionally
    /// raises on a freshly accepted socket regardless of this cache's own logic. This is the real
    /// elapsed time P7 allows for a network wait; the cache's own TTL expiry still runs entirely
    /// on the explicit `now` callers pass in.
    fn fetch_retrying(cache: &Store<(Value, i64)>, url: &str, now: i64, ttl_seconds: i64) -> Value {
        let mut last_error = String::new();
        for attempt in 0..5 {
            match fetch_with_ttl(cache, url, None, now, ttl_seconds) {
                Ok(value) => return value,
                Err(error) => last_error = error,
            }
            std::thread::sleep(std::time::Duration::from_millis(20 * (attempt + 1)));
        }
        panic!("fetch did not succeed after retries: {last_error}");
    }

    #[test]
    fn caches_authority_metadata_within_the_ttl() {
        let (url, hits) = serve(r#"{"issuer":"https://localhost/"}"#);
        let cache: Store<(Value, i64)> = Store::new();
        // Every call reuses the same fixed instant, exercising "5 requests within one TTL
        // window" without reading any real clock, per this codebase's rule that tests control
        // every input, including time.
        for _ in 0..5 {
            let value = fetch_retrying(&cache, &url, 1_000, 300);
            assert_eq!(value["issuer"], "https://localhost/");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "cached authority metadata must not cause a second connection"
        );
    }

    #[test]
    fn refetches_authority_metadata_once_the_ttl_expires() {
        let (url, hits) = serve(r#"{"issuer":"https://localhost/"}"#);
        let cache: Store<(Value, i64)> = Store::new();
        fetch_retrying(&cache, &url, 1_000, 20);
        // Advancing which instant counts as "now" is what makes the cache expire; it does not
        // rely on any real elapsed time.
        fetch_retrying(&cache, &url, 1_000 + 21, 20);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "an expired cache entry must be refetched, so a rotated signing key is picked up"
        );
    }
}
