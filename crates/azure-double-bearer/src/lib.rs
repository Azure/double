//! Emulator-only resource-server bearer check using an authority's HTTP discovery and JWKS.
//!
//! A provider names its authority and accepted audiences. The check selects only a tenant the
//! operator already loaded, verifies the RS256 signature with a key from the authority's
//! `jwks_uri` on the same origin, then the issuer, audience and lifetime on the service clock.
//! The provider then applies its own caller rules to the verified claims. Microsoft Graph and
//! Resource Manager share this check, so a change to the token rules changes one place.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_ambient::ServiceClock;
use azure_double_directory::{Directory, Tenant};
use azure_double_provider::{Call, Host, Origins, http};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use rustls::{ClientConnection, StreamOwned};
use serde_json::Value;

/// A bearer token that passed [`verify`]: its tenant and its claims.
#[derive(Debug)]
pub struct Verified {
    /// The loaded tenant that the token's `tid` names.
    pub tenant: Arc<Tenant>,
    /// The token's verified claims.
    pub claims: Value,
}

/// A token whose signature, issuer and audience [`check`] verified, sorted by its lifetime.
#[derive(Debug)]
pub enum Checked {
    /// The token is within its lifetime on the service clock.
    Current(Verified),
    /// The token's `exp` is earlier than the service clock's `now`, both in Unix seconds.
    Expired {
        /// The token's `exp` claim.
        exp: u64,
        /// The service clock's time.
        now: u64,
    },
}

/// The audiences a provider on `host` accepts: `public`, and `host`'s local origin.
///
/// The local origin counts with and without its final `/`. A client that registers that origin as
/// the resource asks for `<origin>/.default`, and the authority writes the resource into `aud`
/// with or without the final `/`, as the client sent it.
#[must_use]
pub fn audiences<'a>(public: &[&'a str], origins: &'a Origins, host: Host) -> Vec<&'a str> {
    let mut audiences = public.to_vec();
    if let Some(local) = origins.get(host) {
        audiences.extend([local, local.trim_end_matches('/')]);
    }
    audiences
}

/// Verifies `call`'s bearer token for one of `audiences` within its lifetime on `clock`.
///
/// The token must name a tenant already loaded in `directory` and verify against the discovery
/// document and signing keys of the authority that `authority` names. `service` names the
/// caller in a failed metadata request's log line. The caller applies its own rules to the
/// claims.
#[must_use]
pub fn verify(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
    authority: impl FnOnce() -> Option<String>,
    audiences: &[&str],
    service: &str,
) -> Option<Verified> {
    match check(call, directory, clock, authority, audiences, service)? {
        Checked::Current(verified) => Some(verified),
        Checked::Expired { .. } => None,
    }
}

/// Makes [`verify`]'s checks, but tells an expired token apart from one that fails.
///
/// An expired token is valid except that its `exp` is earlier than now. A token whose `exp` is
/// now, or whose `nbf` is later than now, fails.
#[must_use]
pub fn check(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
    authority: impl FnOnce() -> Option<String>,
    audiences: &[&str],
    service: &str,
) -> Option<Checked> {
    let authorization = call
        .request
        .headers()
        .get(http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = authorization.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return None;
    }
    let mut parts = token.split('.');
    let header = parts.next()?;
    let payload = parts.next()?;
    let signature = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
    if parts.next().is_some() {
        return None;
    }
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).ok()?).ok()?;
    if header["alg"] != "RS256" {
        return None;
    }
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let tid = claims["tid"].as_str()?;
    // Unverified claims can select only a tenant already loaded by the operator.
    let tenant = directory.tenant(tid)?;
    let authority = authority()?;
    let authority: http::Uri = authority.parse().ok()?;
    let version = claims["ver"].as_str().unwrap_or("2.0");
    let discovery_path = match version {
        "1.0" => format!("{}/.well-known/openid-configuration", tenant.id()),
        "2.0" => format!("{}/v2.0/.well-known/openid-configuration", tenant.id()),
        _ => return None,
    };
    let discovery = authority_json(
        call.origins,
        service,
        &format!(
            "{}/{}",
            authority.to_string().trim_end_matches('/'),
            discovery_path
        ),
    )?;
    let keys_url = discovery["jwks_uri"].as_str()?;
    let advertised: http::Uri = keys_url.parse().ok()?;
    if advertised.scheme() != authority.scheme() || advertised.authority() != authority.authority()
    {
        return None;
    }
    let keys = authority_json(call.origins, service, keys_url)?;
    let key = keys["keys"].as_array()?.iter().find(|key| {
        key["kid"].as_str().is_some()
            && key["kid"] == header["kid"]
            && key["kty"] == "RSA"
            && key.get("use").is_none_or(|value| value == "sig")
            && key.get("alg").is_none_or(|value| value == "RS256")
    })?;
    let n = URL_SAFE_NO_PAD.decode(key["n"].as_str()?).ok()?;
    let e = URL_SAFE_NO_PAD.decode(key["e"].as_str()?).ok()?;
    let signed = token.rsplit_once('.')?.0;
    RsaPublicKeyComponents { n: &n, e: &e }
        .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &signature)
        .ok()?;
    let issuer = discovery["issuer"]
        .as_str()?
        .replace("{tenantid}", tenant.id());
    if claims["iss"].as_str()? != issuer || !audiences.contains(&claims["aud"].as_str()?) {
        return None;
    }
    let now = clock
        .now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let exp = claims["exp"].as_u64()?;
    if exp == now || claims["nbf"].as_u64()? > now {
        return None;
    }
    if exp < now {
        return Some(Checked::Expired { exp, now });
    }
    Some(Checked::Current(Verified { tenant, claims }))
}

fn authority_json(origins: &Origins, service: &str, url: &str) -> Option<Value> {
    match get_json(origins, url) {
        Ok(value) => Some(value),
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "{service} authority metadata request failed: {error}"
            );
            None
        }
    }
}

trait Connection: Read + Write {}
impl<T: Read + Write> Connection for T {}

fn get_json(origins: &Origins, url: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let uri: http::Uri = url.parse()?;
    let host = uri.host().ok_or("The authority URL needs a host.")?;
    let tls = match uri.scheme_str() {
        Some("http") => None,
        // Trust what Azure Double trusts, before connecting: in plain-HTTP mode nothing is
        // trusted, so an HTTPS authority fails closed.
        Some("https") => Some(origins.tls_client_config()?),
        _ => return Err("The authority URL needs HTTP or HTTPS.".into()),
    };
    let port = uri
        .port_u16()
        .unwrap_or(if tls.is_some() { 443 } else { 80 });
    // Runtime listeners bind IPv4 loopback. Preserve the configured name for HTTP and TLS,
    // without letting a missing local name mapping send a DNS query to another machine.
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let socket = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut stream: Box<dyn Connection> = if let Some(config) = tls {
        let connection = ClientConnection::new(config, host.to_owned().try_into()?)?;
        Box::new(StreamOwned::new(connection, socket))
    } else {
        Box::new(socket)
    };
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        uri.path_and_query()
            .map_or("/", http::uri::PathAndQuery::as_str),
        uri.authority().ok_or("Missing authority.")?
    )
    .map_err(|error| format!("Authority request write: {error}"))?;
    stream
        .flush()
        .map_err(|error| format!("Authority request flush: {error}"))?;
    read_json(stream)
}

fn read_json(stream: Box<dyn Connection>) -> Result<Value, Box<dyn std::error::Error>> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|error| format!("Authority status line: {error}"))?;
    if !line.starts_with("HTTP/1.1 200 ") && !line.starts_with("HTTP/1.0 200 ") {
        return Err("The local authority did not return HTTP 200.".into());
    }
    let mut length = None;
    let mut chunked = false;
    let mut header_bytes = 0;
    loop {
        line.clear();
        header_bytes += reader
            .read_line(&mut line)
            .map_err(|error| format!("Authority headers: {error}"))?;
        if header_bytes > 16_384 || line.is_empty() {
            return Err("Invalid authority headers.".into());
        }
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').ok_or("Invalid authority header.")?;
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>()?);
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            if !value.trim().eq_ignore_ascii_case("chunked") {
                return Err("Unsupported authority transfer encoding.".into());
            }
            chunked = true;
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            line.clear();
            reader
                .read_line(&mut line)
                .map_err(|error| format!("Authority chunk size: {error}"))?;
            let size =
                usize::from_str_radix(line.trim().split(';').next().ok_or("Invalid chunk.")?, 16)?;
            if size == 0 {
                break;
            }
            read_body(&mut reader, &mut body, size)?;
            let mut end = [0; 2];
            reader.read_exact(&mut end)?;
            if end != *b"\r\n" {
                return Err("Invalid chunk terminator.".into());
            }
        }
    } else if let Some(size) = length {
        read_body(&mut reader, &mut body, size)?;
    } else {
        reader.take(1_048_577).read_to_end(&mut body)?;
        if body.len() > 1_048_576 {
            return Err("Authority response exceeds 1 MiB.".into());
        }
    }
    Ok(serde_json::from_slice(&body)?)
}

fn read_body(
    reader: &mut impl Read,
    body: &mut Vec<u8>,
    size: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let end = body
        .len()
        .checked_add(size)
        .filter(|end| *end <= 1_048_576)
        .ok_or("Authority response exceeds 1 MiB.")?;
    let start = body.len();
    body.resize(end, 0);
    reader
        .read_exact(&mut body[start..])
        .map_err(|error| format!("Authority response body: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use azure_double_provider::{Origins, TrustError};

    /// In plain-HTTP mode Azure Double records nothing to trust, so a token check against an
    /// HTTPS authority fails closed with `TrustError` before it connects.
    #[test]
    fn an_https_authority_fails_closed_in_plain_http_mode() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
        listener
            .set_nonblocking(true)
            .expect("a non-blocking listener");
        let port = listener
            .local_addr()
            .expect("the listener's address")
            .port();
        let origins = Origins::new(Vec::new());
        let url = format!("https://localhost:{port}/tenant/v2.0/.well-known/openid-configuration");
        let error = super::get_json(&origins, &url).expect_err("no trust, no metadata");
        assert!(error.downcast_ref::<TrustError>().is_some(), "{error}");
        assert!(
            listener.accept().is_err(),
            "the client connected before it checked trust"
        );
    }
}
