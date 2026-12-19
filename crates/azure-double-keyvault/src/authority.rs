//! Reads signing metadata only from loopback endpoints, through the transport every provider
//! shares, with the trust of the Azure Double instance.

use azure_double_provider::Origins;
use azure_double_provider::http::Uri;
use azure_double_state::{Precondition, Store};
use serde_json::Value;

/// How long a cached answer (an OIDC discovery document or its JWKS) stays valid, in shared
/// service clock seconds, before `fetch` goes back to the network. Short enough that a rotated
/// signing key is picked up within minutes of every validating vault's cache expiring, long
/// enough that a burst of token validations does not refetch authority metadata on every single
/// request.
const DEFAULT_TTL_SECONDS: i64 = 300;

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
/// lets tests control when cached metadata expires. A fetch goes through
/// [`Origins::fetch_metadata`], so over HTTPS it trusts what the instance trusts and nothing
/// else.
pub(crate) fn fetch(
    cache: &Store<(Value, i64)>,
    origins: &Origins,
    url: &str,
    now: i64,
) -> Result<Value, String> {
    fetch_with_ttl(cache, origins, url, now, DEFAULT_TTL_SECONDS)
}

/// Same as [`fetch`], but lets callers choose the cache TTL, so tests can exercise cache expiry
/// (and the resulting key rotation refetch) without waiting on [`DEFAULT_TTL_SECONDS`].
pub(crate) fn fetch_with_ttl(
    cache: &Store<(Value, i64)>,
    origins: &Origins,
    url: &str,
    now: i64,
    ttl_seconds: i64,
) -> Result<Value, String> {
    if let Some(entry) = cache.get(url) {
        let (value, expires_at) = &*entry.value;
        if *expires_at > now {
            return Ok(value.clone());
        }
    }
    local_uri(url).ok_or("Authority metadata must use a loopback origin.")?;
    let value = origins
        .fetch_metadata(url)
        .map_err(|error| error.to_string())?;
    // A lost race against a concurrent fetch for the same URL just overwrites with an equally
    // fresh value; the store's own compare-and-swap loop handles the race without a lock.
    let _ = cache.put(url, (value.clone(), now + ttl_seconds), Precondition::None);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use azure_double_provider::Origins;
    use azure_double_state::Store;
    use serde_json::Value;

    use super::fetch_with_ttl;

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
                // Count the connection before answering: the client returns once it has read
                // Content-Length bytes, which can be before a count made after the write.
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = std::io::Write::write_all(&mut stream, answer.as_bytes());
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
            match fetch_with_ttl(cache, &Origins::default(), url, now, ttl_seconds) {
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
