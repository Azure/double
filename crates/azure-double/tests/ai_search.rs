//! The HTTP tests of the `ai-search` service. `ai_search_access.rs` tests its Microsoft Entra
//! tokens and roles.
//!
//! Each test starts `azure-double start --ai-search-port 0`, creates the search service through
//! the management API, reads its keys from the reply, and sends the requests a released client
//! sends at API version `2026-10-01`.

use crate::support::instance;
use instance::{Answer, Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const VERSION: &str = "api-version=2026-10-01";

/// Starts an instance with the AI Search listener, creates the search service, and returns the
/// instance and the service's keys.
fn start() -> (Instance, Value) {
    let server = Instance::start(BIN, &["--ai-search-port", "0"]);
    let created = server.call(
        "POST",
        "/api/management/ai-search/service",
        None,
        Some("{}"),
    );
    assert_eq!(created.status, 200, "{}", created.text());
    let keys = created.json();
    for name in ["primaryKey", "secondaryKey", "queryKey"] {
        assert!(
            keys[name].as_str().is_some_and(|key| key.len() >= 32),
            "{keys}"
        );
    }
    assert_ne!(keys["primaryKey"], keys["queryKey"]);
    (server, keys)
}

/// Sends `method` to `path` on the AI Search listener with `credential`, a header name and value,
/// and a JSON `body`.
fn search(
    server: &Instance,
    method: &str,
    path: &str,
    credential: Option<(&str, &str)>,
    body: Option<&Value>,
) -> Answer {
    let mut headers = vec![("Content-Type", "application/json")];
    headers.extend(credential);
    let separator = if path.contains('?') { '&' } else { '?' };
    let body = body.map(Value::to_string).unwrap_or_default();
    send(
        server.port("aiSearch"),
        method,
        &format!("{path}{separator}{VERSION}"),
        &headers,
        body.as_bytes(),
    )
}

fn admin(keys: &Value) -> (&str, &str) {
    ("api-key", keys["primaryKey"].as_str().expect("a key"))
}

fn hotels(name: &str) -> Value {
    json!({"name": name, "fields": [
        {"name": "HotelId", "type": "Edm.String", "key": true, "retrievable": true, "searchable": false, "filterable": true, "sortable": false, "facetable": false},
        {"name": "Description", "type": "Edm.String", "key": false, "retrievable": true, "searchable": true, "filterable": false, "sortable": false, "facetable": false},
        {"name": "Rating", "type": "Edm.Double", "key": false, "retrievable": true, "searchable": false, "filterable": true, "sortable": true, "facetable": true},
        {"name": "ParkingIncluded", "type": "Edm.Boolean", "key": false, "retrievable": true, "searchable": false, "filterable": true, "sortable": false, "facetable": true},
        {"name": "LastRenovationDate", "type": "Edm.DateTimeOffset", "key": false, "retrievable": true, "searchable": false, "filterable": true, "sortable": true, "facetable": false},
        {"name": "Tags", "type": "Collection(Edm.String)", "key": false, "retrievable": true, "searchable": true, "filterable": true, "sortable": false, "facetable": true}
    ]})
}

/// Creates the index `hotels` and uploads five documents to it.
fn seed(server: &Instance, keys: &Value) {
    let created = search(
        server,
        "POST",
        "/indexes",
        Some(admin(keys)),
        Some(&hotels("hotels")),
    );
    assert_eq!(created.status, 201, "{}", created.text());
    let documents = [
        (
            "1",
            "Quiet hotel near the lake",
            4.5,
            true,
            "2020-01-01T00:00:00Z",
            json!(["pool", "wifi"]),
        ),
        (
            "2",
            "Budget motel by the highway",
            3.0,
            false,
            "2015-06-01T00:00:00Z",
            json!(["wifi"]),
        ),
        (
            "3",
            "Resort with a lake view and spa",
            4.0,
            false,
            "2022-03-15T00:00:00Z",
            json!(["spa", "pool"]),
        ),
        (
            "4",
            "Downtown business hotel",
            2.0,
            true,
            "2018-09-01T00:00:00Z",
            json!(["wifi", "gym"]),
        ),
        (
            "5",
            "Old roadside inn",
            1.5,
            true,
            "2010-04-01T00:00:00Z",
            json!([]),
        ),
    ];
    let value: Vec<Value> = documents
        .iter()
        .map(|(id, description, rating, parking, renovated, tags)| {
            json!({"@search.action": "upload", "HotelId": id, "Description": description,
                "Rating": rating, "ParkingIncluded": parking, "LastRenovationDate": renovated,
                "Tags": tags})
        })
        .collect();
    let indexed = search(
        server,
        "POST",
        "/indexes('hotels')/docs/search.index",
        Some(admin(keys)),
        Some(&json!({ "value": value })),
    );
    assert_eq!(indexed.status, 200, "{}", indexed.text());
}

/// The keys of the documents a search answered, in order.
fn keys_of(answer: &Answer) -> Vec<String> {
    answer.json()["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .map(|document| document["HotelId"].as_str().expect("a key").to_owned())
        .collect()
}

fn sorted(mut keys: Vec<String>) -> Vec<String> {
    keys.sort();
    keys
}

/// An admin key creates an index, reads its definition back, lists the indexes in full and by
/// name, and deletes one; a missing index is `404`.
// covers: ai-search Indexes_Create
// covers: ai-search Indexes_Get
// covers: ai-search Indexes_List
// covers: ai-search Indexes_Delete
#[test]
fn an_admin_key_creates_reads_lists_and_deletes_indexes() {
    let (server, keys) = start();
    for name in ["hotels-a", "hotels-b"] {
        let created = search(
            &server,
            "POST",
            "/indexes",
            Some(admin(&keys)),
            Some(&hotels(name)),
        );
        assert_eq!(created.status, 201, "{}", created.text());
    }
    let again = search(
        &server,
        "POST",
        "/indexes",
        Some(admin(&keys)),
        Some(&hotels("hotels-a")),
    );
    assert_eq!(again.status, 409, "{}", again.text());

    let read = search(
        &server,
        "GET",
        "/indexes('hotels-a')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.json(), hotels("hotels-a"));

    let listed = search(&server, "GET", "/indexes", Some(admin(&keys)), None);
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!(
        listed.json()["value"],
        json!([hotels("hotels-a"), hotels("hotels-b")])
    );
    let names = search(
        &server,
        "GET",
        "/indexes?$select=name",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(
        names.json()["value"],
        json!([{"name": "hotels-a"}, {"name": "hotels-b"}])
    );

    let deleted = search(
        &server,
        "DELETE",
        "/indexes('hotels-b')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(deleted.status, 204, "{}", deleted.text());
    let names = search(
        &server,
        "GET",
        "/indexes?$select=name",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(names.json()["value"], json!([{"name": "hotels-a"}]));
    for method in ["GET", "DELETE"] {
        let missing = search(
            &server,
            method,
            "/indexes('hotels-b')",
            Some(admin(&keys)),
            None,
        );
        assert_eq!(missing.status, 404, "{method}: {}", missing.text());
    }
}

/// A batch uploads, merges, and deletes documents with one result per action; a document reads
/// back with the fields it stored; the count follows the batch; and a missing document is `404`
/// with no body.
// covers: ai-search Documents_Index
// covers: ai-search Documents_Get
// covers: ai-search Documents_Count
#[test]
fn documents_are_indexed_read_and_counted() {
    let (server, keys) = start();
    seed(&server, &keys);
    let batch = json!({"value": [
        {"@search.action": "merge", "HotelId": "1", "Rating": 5.0},
        {"@search.action": "delete", "HotelId": "3"},
        {"@search.action": "merge", "HotelId": "9", "Rating": 1.0}
    ]});
    let indexed = search(
        &server,
        "POST",
        "/indexes('hotels')/docs/search.index",
        Some(admin(&keys)),
        Some(&batch),
    );
    assert_eq!(indexed.status, 207, "{}", indexed.text());
    assert_eq!(
        indexed.json()["value"],
        json!([
            {"key": "1", "status": true, "errorMessage": null, "statusCode": 200},
            {"key": "3", "status": true, "errorMessage": null, "statusCode": 200},
            {"key": "9", "status": false, "errorMessage": "Document not found.", "statusCode": 404}
        ])
    );

    let read = search(
        &server,
        "GET",
        "/indexes('hotels')/docs('1')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(
        read.json(),
        json!({"HotelId": "1", "Description": "Quiet hotel near the lake", "Rating": 5.0,
            "ParkingIncluded": true, "LastRenovationDate": "2020-01-01T00:00:00Z",
            "Tags": ["pool", "wifi"]})
    );
    let selected = search(
        &server,
        "GET",
        "/indexes('hotels')/docs('1')?$select=HotelId,Rating",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(selected.json(), json!({"HotelId": "1", "Rating": 5.0}));

    let count = search(
        &server,
        "GET",
        "/indexes('hotels')/docs/$count",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(count.status, 200, "{}", count.text());
    assert_eq!(String::from_utf8_lossy(&count.body), "4");

    let missing = search(
        &server,
        "GET",
        "/indexes('hotels')/docs('3')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(missing.status, 404, "{}", missing.text());
    assert!(missing.body.is_empty(), "{}", missing.text());

    let keyless = search(
        &server,
        "POST",
        "/indexes('hotels')/docs/search.index",
        Some(admin(&keys)),
        Some(&json!({"value": [{"@search.action": "upload", "Rating": 1.0}]})),
    );
    assert_eq!(keyless.status, 400, "{}", keyless.text());
    assert_eq!(keyless.json()["error"]["code"], "OperationNotAllowed");
}

/// A search returns every document for `*`, applies `orderby`, `skip`, `top`, and `select`,
/// filters with comparisons, `and`, `or`, and `search.in`, matches one term in the searchable
/// fields, and returns the total count when asked.
// covers: ai-search Documents_SearchPost
#[test]
fn searches_filter_order_page_select_and_count() {
    let (server, keys) = start();
    seed(&server, &keys);
    let post = |body: Value| {
        search(
            &server,
            "POST",
            "/indexes('hotels')/docs/search.post.search",
            Some(admin(&keys)),
            Some(&body),
        )
    };

    let every = post(json!({"search": "*"}));
    assert_eq!(every.status, 200, "{}", every.text());
    assert_eq!(sorted(keys_of(&every)), ["1", "2", "3", "4", "5"]);

    let paged = post(
        json!({"search": "*", "top": 2, "skip": 1, "select": "HotelId,Rating", "orderby": "Rating desc"}),
    );
    assert_eq!(keys_of(&paged), ["3", "2"]);
    for result in paged.json()["value"].as_array().expect("results") {
        let mut names: Vec<&str> = result
            .as_object()
            .expect("a result")
            .keys()
            .map(String::as_str)
            .filter(|name| !name.starts_with('@'))
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["HotelId", "Rating"]);
    }

    for (filter, expected) in [
        ("Rating gt 3 and ParkingIncluded eq true", vec!["1"]),
        ("Rating lt 2 or HotelId eq '2'", vec!["2", "5"]),
        ("search.in(HotelId, '1,3')", vec!["1", "3"]),
        ("Rating ge 2 and Rating le 4", vec!["2", "3", "4"]),
    ] {
        let filtered = post(json!({"search": "*", "filter": filter}));
        assert_eq!(filtered.status, 200, "{filter}: {}", filtered.text());
        assert_eq!(sorted(keys_of(&filtered)), expected, "{filter}");
    }

    let term = post(json!({"search": "lake"}));
    assert_eq!(sorted(keys_of(&term)), ["1", "3"]);

    let counted =
        post(json!({"search": "*", "filter": "ParkingIncluded eq true", "top": 1, "count": true}));
    assert_eq!(counted.json()["@odata.count"], 3);
    assert_eq!(keys_of(&counted).len(), 1);

    let malformed = post(json!({"search": "*", "filter": "Rating eq"}));
    assert_eq!(malformed.status, 400, "{}", malformed.text());
    assert!(
        malformed.json()["error"]["message"]
            .as_str()
            .is_some_and(|message| message.starts_with("Invalid expression")),
        "{}",
        malformed.text()
    );
}

/// A query key reads and searches documents but can't create an index or upload documents, which
/// get `403` and change nothing; no key, a wrong key, or an invalid token gets `401` or `403`.
#[test]
fn a_query_key_reads_and_searches_but_changes_nothing() {
    let (server, keys) = start();
    seed(&server, &keys);
    let query = Some(("api-key", keys["queryKey"].as_str().expect("a key")));

    let read = search(&server, "GET", "/indexes('hotels')/docs('1')", query, None);
    assert_eq!(read.status, 200, "{}", read.text());
    let searched = search(
        &server,
        "POST",
        "/indexes('hotels')/docs/search.post.search",
        query,
        Some(&json!({"search": "*"})),
    );
    assert_eq!(sorted(keys_of(&searched)), ["1", "2", "3", "4", "5"]);

    let create = search(
        &server,
        "POST",
        "/indexes",
        query,
        Some(&hotels("hotels-denied")),
    );
    assert_eq!(create.status, 403, "{}", create.text());
    let upload = search(
        &server,
        "POST",
        "/indexes('hotels')/docs/search.index",
        query,
        Some(&json!({"value": [{"@search.action": "upload", "HotelId": "9"}]})),
    );
    assert_eq!(upload.status, 403, "{}", upload.text());
    let absent = search(
        &server,
        "GET",
        "/indexes('hotels-denied')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(absent.status, 404);
    let unchanged = search(
        &server,
        "GET",
        "/indexes('hotels')/docs('9')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(unchanged.status, 404);

    assert_eq!(search(&server, "GET", "/indexes", None, None).status, 401);
    assert_eq!(
        search(&server, "GET", "/indexes", Some(("api-key", "wrong")), None).status,
        403
    );
    assert_eq!(
        search(
            &server,
            "GET",
            "/indexes",
            Some(("Authorization", "Bearer a.b.c")),
            None
        )
        .status,
        401
    );
}

/// The search service is created once, and the management API shows its keys.
#[test]
fn the_search_service_is_created_once() {
    let (server, keys) = start();
    let again = server.call(
        "POST",
        "/api/management/ai-search/service",
        None,
        Some("{}"),
    );
    assert_eq!(again.status, 409, "{}", again.text());
    let shown = server.call("GET", "/api/management/ai-search/service", None, None);
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json()["primaryKey"], keys["primaryKey"]);
    let port = format!(":{}/", server.port("aiSearch"));
    assert!(
        shown.json()["endpoint"]
            .as_str()
            .is_some_and(|endpoint| endpoint.ends_with(&port)),
        "{}",
        shown.text()
    );
}

/// A search without `top` answers pages of 50 until every match is out, and `top` bounds the total.
/// Each page names the next one's request, and the last page names none.
#[test]
fn a_search_continues_over_pages() {
    let (server, keys) = start();
    search(
        &server,
        "POST",
        "/indexes",
        Some(admin(&keys)),
        Some(&hotels("hotels")),
    );
    let value: Vec<Value> = (0..120)
        .map(|id| json!({"HotelId": format!("{id:03}"), "Rating": id}))
        .collect();
    let indexed = search(
        &server,
        "POST",
        "/indexes('hotels')/docs/search.index",
        Some(admin(&keys)),
        Some(&json!({ "value": value })),
    );
    assert_eq!(indexed.status, 200, "{}", indexed.text());

    for (request, sizes) in [
        (
            json!({"search": "*", "orderby": "Rating desc", "count": true}),
            vec![50, 50, 20],
        ),
        (
            json!({"search": "*", "orderby": "Rating desc", "skip": 100}),
            vec![20],
        ),
        (
            json!({"search": "*", "orderby": "Rating desc", "top": 60}),
            vec![60],
        ),
        (json!({"search": "*", "top": 0}), vec![0]),
    ] {
        let mut body = request.clone();
        let mut pages = Vec::new();
        let mut found = Vec::new();
        loop {
            let page = search(
                &server,
                "POST",
                "/indexes('hotels')/docs/search.post.search",
                Some(admin(&keys)),
                Some(&body),
            );
            assert_eq!(page.status, 200, "{}", page.text());
            pages.push(keys_of(&page).len());
            found.extend(keys_of(&page));
            let page = page.json();
            let Some(next) = page.get("@search.nextPageParameters") else {
                assert_eq!(page.get("@odata.nextLink"), None);
                break;
            };
            let link = format!(
                ":{}/indexes('hotels')/docs/search.post.search?{VERSION}",
                server.port("aiSearch")
            );
            assert!(
                page["@odata.nextLink"]
                    .as_str()
                    .is_some_and(|next| next.ends_with(&link)),
                "{page}"
            );
            body = next.clone();
        }
        assert_eq!(pages, sizes, "{request}");
        let mut expected = found.clone();
        expected.sort_unstable_by(|first, second| second.cmp(first));
        expected.dedup();
        assert_eq!(found, expected, "{request}");
    }
}

/// A batch holds up to 1,000 actions. A larger one is `413`, and none of its actions applies.
#[test]
fn a_batch_holds_up_to_1000_actions() {
    let (server, keys) = start();
    let created = search(
        &server,
        "POST",
        "/indexes",
        Some(admin(&keys)),
        Some(&hotels("hotels")),
    );
    assert_eq!(created.status, 201, "{}", created.text());
    let batch = |keys: std::ops::Range<usize>| {
        let value: Vec<Value> = keys
            .map(|key| json!({"@search.action": "upload", "HotelId": key.to_string()}))
            .collect();
        json!({ "value": value })
    };
    let batches = "/indexes('hotels')/docs/search.index";

    let full = search(
        &server,
        "POST",
        batches,
        Some(admin(&keys)),
        Some(&batch(0..1000)),
    );
    assert_eq!(full.status, 200, "{}", full.text());
    assert_eq!(full.json()["value"].as_array().map(Vec::len), Some(1000));

    let over = search(
        &server,
        "POST",
        batches,
        Some(admin(&keys)),
        Some(&batch(1000..2001)),
    );
    assert_eq!(over.status, 413, "{}", over.text());
    assert!(
        over.json()["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("1,000")),
        "{}",
        over.text()
    );

    let count = search(
        &server,
        "GET",
        "/indexes('hotels')/docs/$count",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(String::from_utf8_lossy(&count.body), "1000");
    let refused = search(
        &server,
        "GET",
        "/indexes('hotels')/docs('1000')",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(refused.status, 404, "{}", refused.text());
}

/// An `Edm.DateTimeOffset` value keeps whole milliseconds, in UTC.
#[test]
fn an_instant_keeps_whole_milliseconds() {
    let (server, keys) = start();
    seed(&server, &keys);
    let batch = json!({"value": [
        {"@search.action": "merge", "HotelId": "1", "LastRenovationDate": "2024-04-15T10:30:09.7552052Z"}
    ]});
    let indexed = search(
        &server,
        "POST",
        "/indexes('hotels')/docs/search.index",
        Some(admin(&keys)),
        Some(&batch),
    );
    assert_eq!(indexed.status, 200, "{}", indexed.text());
    let read = search(
        &server,
        "GET",
        "/indexes('hotels')/docs('1')?$select=LastRenovationDate",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(
        read.json(),
        json!({"LastRenovationDate": "2024-04-15T10:30:09.755Z"})
    );
}

/// What Azure Double doesn't emulate is `501` with its name, and a request that breaks a rule is
/// `400`. Neither changes anything.
#[test]
fn a_request_it_cant_answer_as_azure_does_is_refused() {
    let (server, keys) = start();
    seed(&server, &keys);
    let searches = "/indexes('hotels')/docs/search.post.search";
    let batches = "/indexes('hotels')/docs/search.index";
    let upload = |document: Value| json!({"value": [{"HotelId": "8"}, document]});
    for (path, body, status, text) in [
        (
            "/indexes",
            json!({"name": "other", "fields": [], "semantic": {"configurations": []}}),
            501,
            "semantic",
        ),
        (
            "/indexes",
            json!({"name": "Other", "fields": []}),
            400,
            "'Other'",
        ),
        (searches, json!({"search": "lake*"}), 501, "lake*"),
        (
            searches,
            json!({"search": "lake", "queryType": "full"}),
            501,
            "full",
        ),
        (
            searches,
            json!({"search": "lake", "facets": ["Rating"]}),
            501,
            "facets",
        ),
        (
            searches,
            json!({"filter": "Tags/any(t: t eq 'spa')"}),
            501,
            "Tags/any",
        ),
        (
            searches,
            json!({"filter": "Description eq 'a'"}),
            400,
            "filterable",
        ),
        (searches, json!({"orderby": "Tags"}), 400, "sortable"),
        (searches, json!({"select": "Missing"}), 400, "Missing"),
        (searches, json!({"skip": 100_001}), 400, "skip"),
        (searches, json!({"top": -1}), 400, "top"),
        (
            batches,
            upload(json!({"HotelId": "9", "Missing": 1})),
            400,
            "Missing",
        ),
        (
            batches,
            upload(json!({"HotelId": "9", "Rating": "high"})),
            400,
            "Rating",
        ),
        (batches, upload(json!({"HotelId": "a b"})), 400, "a b"),
        (
            batches,
            upload(json!({"HotelId": "9", "@search.action": "replace"})),
            400,
            "@search.action",
        ),
        (
            batches,
            json!({"value": [{"HotelId": "9"}], "extra": 5}),
            501,
            "extra",
        ),
    ] {
        let refused = search(&server, "POST", path, Some(admin(&keys)), Some(&body));
        assert_eq!(refused.status, status, "{body}: {}", refused.text());
        let message = refused.json()["error"]["message"].to_string();
        assert!(message.contains(text), "{body}: {message}");
    }
    let count = search(
        &server,
        "GET",
        "/indexes('hotels')/docs/$count",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(String::from_utf8_lossy(&count.body), "5");
}

/// A query that names a property, a parameter, or a version Azure Double doesn't serve is refused.
#[test]
fn a_query_it_cant_answer_as_azure_does_is_refused() {
    let (server, keys) = start();
    let property = search(
        &server,
        "GET",
        "/indexes?$select=name,bogus",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(property.status, 501, "{}", property.text());
    assert!(property.text().contains("bogus"), "{}", property.text());
    let parameter = search(
        &server,
        "GET",
        "/indexes?search=hotels",
        Some(admin(&keys)),
        None,
    );
    assert_eq!(parameter.status, 501, "{}", parameter.text());
    let version = send(
        server.port("aiSearch"),
        "GET",
        "/indexes?api-version=2020-06-30",
        &[admin(&keys)],
        &[],
    );
    assert_eq!(version.status, 400, "{}", version.text());
}
