use serde_json::Value;

/// The port of a literal loopback or localhost HTTP endpoint.
pub fn port_of(endpoint: &Value) -> u16 {
    endpoint
        .as_str()
        .and_then(|url| {
            url.strip_prefix("http://127.0.0.1:")
                .or_else(|| url.strip_prefix("http://localhost:"))
        })
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{endpoint} is a local HTTP endpoint with a port"))
}
