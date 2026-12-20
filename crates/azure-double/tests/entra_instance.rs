//! Exercises instance discovery on the real host with the requests MSAL for Python 1.39.0 sends.
//!
//! For an authority outside its well-known hosts, MSAL for Python validates the authority with
//! api-version 1.0 and fetches the `tenant_discovery_endpoint` it receives
//! (`Authority._initialize_entra_authority` in `msal/authority.py`). After a failed token request
//! it looks up the authority's aliases with api-version 1.1 and a v1.0 authorization endpoint on
//! `login.microsoftonline.com`, and raises on any status but success
//! (`ClientApplication._get_instance_metadata` in `msal/application.py`).

#[path = "support/authority.rs"]
#[expect(
    dead_code,
    reason = "instance discovery needs only the host and plain requests"
)]
mod authority;
#[path = "support/child_process.rs"]
#[expect(dead_code, reason = "these tests read only the first line")]
mod child_process;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{Host, form, send};
use serde_json::{Value, json};

const TENANT: &str = "11111111-1111-4111-8111-111111111111";

fn discover(host: &Host, fields: &[(&str, &str)]) -> Value {
    let path = format!("/common/discovery/instance?{}", form(fields));
    let answer = send(&host.authority, "GET", &path, "", &[]);
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()
}

#[test]
fn msal_for_python_validates_the_authority_and_looks_up_its_aliases() {
    let host = Host::start();
    host.import(&json!({"organization":{"id":TENANT}}));
    let origin = host.authority.trim_end_matches('/');
    let (scheme, address) = origin.split_once("://").expect("origin");
    let name = address.split(':').next().expect("host name");

    let validated = discover(
        &host,
        &[
            (
                "authorization_endpoint",
                &format!("{scheme}://{name}/{TENANT}/oauth2/v2.0/authorize"),
            ),
            ("api-version", "1.0"),
        ],
    );
    let metadata = validated["tenant_discovery_endpoint"]
        .as_str()
        .expect("tenant discovery endpoint");
    let path = format!(
        "/{}",
        metadata
            .strip_prefix(&host.authority)
            .expect("the configured origin, with its port")
    );
    let document = send(&host.authority, "GET", &path, "", &[]);
    assert_eq!(document.status, 200, "{}", document.body);
    assert_eq!(
        document.json()["issuer"],
        format!("{}{TENANT}/v2.0", host.authority)
    );

    let aliases = discover(
        &host,
        &[
            ("api-version", "1.1"),
            (
                "authorization_endpoint",
                "https://login.microsoftonline.com/common/oauth2/authorize",
            ),
        ],
    );
    assert_eq!(aliases["metadata"][0]["aliases"], json!([name]));
}
