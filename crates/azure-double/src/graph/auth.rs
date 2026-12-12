//! Emulator-only resource-server authentication using an authority's HTTP discovery and JWKS.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_ambient::{Clock, SystemClock};
use azure_double_directory::{Directory, Tenant};
use azure_double_provider::{Call, Host, Origins, Response, http};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use serde_json::Value;
use tokio_rustls::rustls::{ClientConnection, StreamOwned};

pub(super) struct Identity {
    pub tenant: Arc<Tenant>,
    pub oid: String,
    pub delegated: bool,
}

pub(super) fn authenticate(call: &Call<'_>, directory: &Directory) -> Result<Identity, Response> {
    validate(call, directory).ok_or_else(|| unauthorized(call))
}

fn validate(call: &Call<'_>, directory: &Directory) -> Option<Identity> {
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
    let authority = std::env::var("AZURE_DOUBLE_GRAPH_AUTHORITY")
        .ok()
        .or_else(|| call.origins.get(Host::Authority).map(str::to_owned))?;
    let authority: http::Uri = authority.parse().ok()?;
    let version = claims["ver"].as_str().unwrap_or("2.0");
    let discovery_path = match version {
        "1.0" => format!("{}/.well-known/openid-configuration", tenant.id()),
        "2.0" => format!("{}/v2.0/.well-known/openid-configuration", tenant.id()),
        _ => return None,
    };
    let discovery = authority_json(
        call.origins,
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
    let keys = authority_json(call.origins, keys_url)?;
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
    if claims["iss"].as_str()? != issuer
        || !matches!(
            claims["aud"].as_str()?,
            "https://graph.microsoft.com"
                | "https://graph.microsoft.com/"
                | "00000003-0000-0000-c000-000000000000"
        )
    {
        return None;
    }
    let now = instant()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    if claims["exp"].as_u64()? <= now || claims["nbf"].as_u64()? > now {
        return None;
    }
    let delegated = claims["scp"]
        .as_str()
        .is_some_and(|scope| !scope.is_empty());
    let oid = claims["oid"].as_str()?.to_owned();
    if delegated && tenant.user(&oid).is_none() {
        return None;
    }
    if !delegated && claims["roles"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    Some(Identity {
        tenant,
        oid,
        delegated,
    })
}

fn authority_json(origins: &Origins, url: &str) -> Option<Value> {
    match get_json(origins, url) {
        Ok(value) => Some(value),
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "Graph authority metadata request failed: {error}"
            );
            None
        }
    }
}

pub(super) fn instant() -> SystemTime {
    let host = SystemClock::new().now();
    let mut clock = Clock::default();
    if let Ok(value) = std::env::var("AZURE_DOUBLE_GRAPH_TIME") {
        let seconds = value
            .parse::<u64>()
            .expect("Graph validates its clock configuration at startup");
        clock.set(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds), host);
        clock.stop(host);
    }
    clock.read(host).instant
}

pub(super) fn unauthorized(call: &Call<'_>) -> Response {
    super::error(
        call,
        http::StatusCode::UNAUTHORIZED,
        "InvalidAuthenticationToken",
        "The bearer token is missing or invalid. Supply a valid token from the configured local authority.",
    )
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
