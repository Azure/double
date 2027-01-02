//! Calls the provider without a server, for what the HTTP tests can't see or would take long to
//! reach.

use azure_double_provider::resources::Scopes;
use azure_double_provider::{Gate, http};

use super::*;

/// Sends `body` to `route` with the segments `params`, and returns the answer.
fn call(
    dns: &Dns,
    route: &'static str,
    params: &[(&'static str, String)],
    body: &Value,
) -> Response {
    let request = request(body);
    let (origins, gate) = (Origins::default(), Gate::standard());
    dns.handle(&Call::new(route, params, &request, &origins, &gate))
}

fn request(body: &Value) -> Request {
    http::Request::builder()
        .method(Method::PUT)
        .uri("/?api-version=2018-05-01")
        .body(Bytes::from(body.to_string()))
        .expect("a request")
}

fn params(record_type: &str, name: &str) -> [(&'static str, String); 5] {
    [
        ("subscriptionId", "sub".to_owned()),
        ("resourceGroupName", "group".to_owned()),
        ("zoneName", "contoso.example".to_owned()),
        ("recordType", record_type.to_owned()),
        ("relativeRecordSetName", name.to_owned()),
    ]
}

#[test]
fn a_record_set_action_names_its_type() {
    let dns = Dns::new(Resources::default());
    let (origins, gate, request) = (Origins::default(), Gate::standard(), request(&json!({})));
    for (route, segment, action) in [
        (
            "dns-record-set-create-or-update",
            "a",
            "Microsoft.Network/dnszones/A/write",
        ),
        (
            "dns-record-set-update",
            "AAAA",
            "Microsoft.Network/dnszones/AAAA/write",
        ),
        (
            "dns-record-set-get",
            "TXT",
            "Microsoft.Network/dnszones/TXT/read",
        ),
        (
            "dns-record-set-delete",
            "CNAME",
            "Microsoft.Network/dnszones/CNAME/delete",
        ),
        (
            "dns-record-sets-list-by-type",
            "MX",
            "Microsoft.Network/dnszones/MX/read",
        ),
        (
            "dns-record-sets-list-by-type",
            "all",
            "Microsoft.Network/dnszones/recordsets/read",
        ),
        (
            "dns-record-sets-list-by-zone",
            "",
            "Microsoft.Network/dnszones/recordsets/read",
        ),
        (
            "dns-record-sets-list-all-by-zone",
            "",
            "Microsoft.Network/dnszones/all/read",
        ),
        ("dns-zone-update", "", "Microsoft.Network/dnszones/write"),
        (
            "dns-resource-reference-get-by-target-resources",
            "",
            "Microsoft.Network/getDnsResourceReference/action",
        ),
    ] {
        let params = params(segment, "www");
        let call = Call::new(route, &params, &request, &origins, &gate);
        assert_eq!(dns.access(&call).expect("access").action, action, "{route}");
    }
}

#[test]
fn a_full_zone_takes_no_new_record_set() {
    let dns = Dns::new(Resources::default());
    let zone = call(
        &dns,
        "dns-zone-create-or-update",
        &params("", "")[..3],
        &json!({"location": "global"}),
    );
    assert_eq!(zone.status(), StatusCode::CREATED);
    let key = "sub/group/contoso.example";
    let entry = dns.zones.get(key).expect("the zone");
    let mut full = Zone::clone(&entry.value);
    while full.records.len() < MAX_RECORD_SETS {
        let name = format!("filler{}", full.records.len());
        let set = RecordSet {
            kind: Kind::Txt,
            name: name.clone(),
            etag: String::new(),
            ttl: 60,
            metadata: None,
            records: json!([]),
            alias: None,
        };
        full.records.insert(records::key(Kind::Txt, &name), set);
    }
    dns.zones
        .put(key, full, Precondition::Matches(entry.version))
        .expect("the full zone");

    let body = json!({"properties": {"TTL": 60}});
    let put = |name| {
        call(
            &dns,
            "dns-record-set-create-or-update",
            &params("TXT", name),
            &body,
        )
    };
    assert_eq!(put("one-more").status(), StatusCode::NOT_IMPLEMENTED);
    assert_eq!(put("filler2").status(), StatusCode::OK);
    let count = dns.zones.get(key).expect("the zone").value.records.len();
    assert_eq!(count, MAX_RECORD_SETS);
}

/// A resource group at its first incarnation that, at the first question of the first write, runs
/// `during` before it answers, and then refuses that write if `gone`.
struct Interrupted {
    during: Box<dyn Fn() + Send + Sync>,
    gone: bool,
    questions: AtomicU64,
}

impl Scopes for Interrupted {
    fn refuse_write(&self, _: &str, _: &Resources) -> Option<Response> {
        None
    }

    fn enter(&self, _: &str, _: &Resources) -> Result<Option<u64>, Response> {
        Ok(Some(1))
    }

    fn confirm(&self, _: &str, _: &Admission, _: &Resources) -> Result<(), Response> {
        if self.questions.fetch_add(1, Ordering::Relaxed) > 0 {
            return Ok(());
        }
        (self.during)();
        if self.gone {
            return Err(response::error(StatusCode::NOT_FOUND, "Gone", "Gone."));
        }
        Ok(())
    }

    fn reachable(&self, _: &str, admission: &Admission, _: &Resources) -> bool {
        admission.confirmed && admission.incarnation == Some(1)
    }

    fn admits(&self, _: &str, admission: &Admission, _: &Resources) -> bool {
        admission.incarnation == Some(1)
    }
}

/// Creates the zone `name`, only if it doesn't exist when `new`.
fn create(dns: &Dns, name: &str, new: bool) -> Response {
    let mut params = params("", "");
    params[2].1 = name.to_owned();
    let mut request = request(&json!({"location": "global", "tags": {"new": new.to_string()}}));
    if new {
        request
            .headers_mut()
            .insert("if-none-match", HeaderValue::from_static("*"));
    }
    let (origins, gate) = (Origins::default(), Gate::standard());
    let route = "dns-zone-create-or-update";
    dns.handle(&Call::new(route, &params[..3], &request, &origins, &gate))
}

/// Creates the zone `first` and, between its publish and its confirmation, runs `second`. Returns
/// the provider and both answers.
fn interrupted(
    dns: &Arc<Dns>,
    first: &str,
    gone: bool,
    second: impl Fn(&Dns) -> Response + Send + Sync + 'static,
) -> (Response, Response) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let inner = Arc::downgrade(dns);
    let group = Interrupted {
        during: Box::new(move || {
            let dns = inner.upgrade().expect("the provider");
            sender.send(second(&dns)).expect("the second answer");
        }),
        gone,
        questions: AtomicU64::new(0),
    };
    dns.resources.govern("arm", Arc::new(group));
    let answer = create(dns, first, true);
    (answer, receiver.recv().expect("the second answer"))
}

/// The key of the zone `name`, in the group every test uses.
fn zone_key(name: &str) -> String {
    format!("sub/group/{name}")
}

#[test]
fn one_of_two_overlapping_creates_of_a_zone_succeeds() {
    for new in [true, false] {
        let dns = Arc::new(Dns::new(Resources::default()));
        let (first, second) = interrupted(&dns, "contoso.example", false, move |dns| {
            create(dns, "contoso.example", new)
        });
        assert_eq!(first.status(), StatusCode::CREATED);
        assert_eq!(second.status(), StatusCode::CONFLICT, "{new}");
        let stored = dns.find(&zone_key("contoso.example")).expect("the zone");
        let answered: Value = serde_json::from_slice(first.body()).expect("JSON");
        assert_eq!(answered["etag"], stored.value.etag);
        assert_eq!(stored.value.tags, json!({"new": "true"}));
        let third = create(&dns, "contoso.example", true);
        assert_eq!(third.status(), StatusCode::PRECONDITION_FAILED);
    }
}

#[test]
fn a_zone_its_group_refuses_leaves_its_name_free() {
    let dns = Arc::new(Dns::new(Resources::default()));
    let (first, second) = interrupted(&dns, "contoso.example", true, |dns| {
        create(dns, "contoso.example", true)
    });
    assert_eq!(first.status(), StatusCode::NOT_FOUND);
    assert_eq!(second.status(), StatusCode::CONFLICT);
    assert!(dns.zones.get(&zone_key("contoso.example")).is_none());
    let third = create(&dns, "contoso.example", true);
    assert_eq!(third.status(), StatusCode::CREATED);
}

/// Stores `count` zones that a write under `incarnation` confirmed.
fn fill(dns: &Dns, count: usize, incarnation: u64) {
    create(dns, "template.example", true);
    let key = zone_key("template.example");
    let template = dns.zones.get(&key).expect("the template");
    for index in 0..count {
        let name = format!("zone{index}.example");
        let mut zone = Zone::clone(&template.value);
        zone.id = zone.id.replace("template.example", &name);
        zone.admission = Admission {
            incarnation: Some(incarnation),
            write: 0,
            confirmed: true,
        };
        let stored = dns.zones.put(&zone_key(&name), zone, Precondition::Absent);
        stored.expect("a stored zone");
    }
    dns.zones
        .delete(&key, Precondition::Matches(template.version))
        .expect("the template's delete");
}

#[test]
fn overlapping_creates_stay_within_the_quota() {
    for gone in [false, true] {
        let dns = Arc::new(Dns::new(Resources::default()));
        fill(&dns, MAX_ZONES - 1, 1);
        let (first, second) = interrupted(&dns, "first.example", gone, |dns| {
            create(dns, "second.example", true)
        });
        assert_eq!(second.status(), StatusCode::NOT_IMPLEMENTED);
        let (answer, last) = if gone {
            (StatusCode::NOT_FOUND, StatusCode::CREATED)
        } else {
            (StatusCode::CREATED, StatusCode::NOT_IMPLEMENTED)
        };
        assert_eq!(first.status(), answer);
        // A create that its group refused gives its place back.
        assert_eq!(create(&dns, "last.example", true).status(), last);
        let zones = dns.zones.snapshot();
        let held = zones.iter().filter(|(_, entry)| dns.held(&entry.value));
        assert_eq!(held.count(), MAX_ZONES);
    }
}

#[test]
fn zones_a_deleted_group_left_take_no_place_in_the_quota() {
    let dns = Arc::new(Dns::new(Resources::default()));
    fill(&dns, MAX_ZONES, 0);
    let (first, second) = interrupted(&dns, "first.example", false, |dns| {
        create(dns, "second.example", true)
    });
    assert_eq!(first.status(), StatusCode::CREATED);
    assert_eq!(second.status(), StatusCode::CREATED);
}
