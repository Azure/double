//! The HTTP tests of topics, subscriptions and rules, and of deleting and listing namespaces, as
//! the pinned specification of `Microsoft.ServiceBus` at api-version 2026-01-01 describes them and
//! the acceptance scenarios of the service recorded Azure's answers.

use serde_json::{Value, json};

use super::{Arm, BIN, GROUP, SUBSCRIPTION, VERSION, create_namespace, path};
use crate::support::instance::Instance;

fn names(listed: &Value) -> Vec<String> {
    listed["value"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|item| item["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn error_of(body: &Value) -> (String, String) {
    (
        body["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    )
}

fn start() -> Instance {
    Instance::start(BIN, &["--service-bus-port", "0"])
}

// covers: service-bus Namespaces_Delete
// covers: service-bus Namespaces_ListByResourceGroup
#[test]
fn a_namespace_is_listed_and_deleted_by_a_long_running_operation() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let list = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.ServiceBus/namespaces?api-version={VERSION}"
    );
    let (status, listed) = arm.send("GET", &list, &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(names(&listed), ["fixturebus"]);
    assert!(listed.get("nextLink").is_none(), "{listed}");
    let (status, _) = arm.send("PUT", &path("/topics/events"), &json!({}));
    assert_eq!(status, 200);
    let (status, _, addresses) = arm.exchange("DELETE", &path(""), &Value::Null);
    assert_eq!(status, 202);
    let [polling, location] = addresses.map(|address| {
        let address = address.expect("an operation address");
        address[address.find("/subscriptions/").expect("a path")..].to_owned()
    });
    let (status, polled) = arm.send("GET", &polling, &Value::Null);
    assert_eq!(status, 200, "{polled}");
    assert_eq!(polled["status"], "Succeeded");
    let (status, _) = arm.send("GET", &location, &Value::Null);
    assert_eq!(status, 204);
    let (status, missing) = arm.send("GET", &path(""), &Value::Null);
    assert_eq!(status, 404, "{missing}");
    assert_eq!(error_of(&missing).0, "NamespaceNotFound");
    let (status, listed) = arm.send("GET", &list, &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert!(names(&listed).is_empty(), "{listed}");
    create_namespace(&arm);
    let (status, _) = arm.send("GET", &path("/topics/events"), &Value::Null);
    assert_eq!(
        status, 404,
        "a recreated namespace has no topic of the old one"
    );
}

// covers: service-bus Topics_CreateOrUpdate
// covers: service-bus Topics_Get
// covers: service-bus Topics_ListByNamespace
// covers: service-bus Topics_Delete
#[test]
fn topics_are_created_read_listed_and_deleted_with_azure_defaults() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for name in ["beta", "alpha"] {
        for _ in 0..2 {
            let (status, topic) = arm.send("PUT", &path(&format!("/topics/{name}")), &json!({}));
            assert_eq!(status, 200, "{topic}");
        }
    }
    let (status, topic) = arm.send("GET", &path("/topics/ALPHA"), &Value::Null);
    assert_eq!(status, 200, "{topic}");
    assert_eq!(topic["name"], "ALPHA");
    assert_eq!(topic["type"], "Microsoft.ServiceBus/namespaces/topics");
    assert_eq!(topic["location"], "westus");
    assert!(topic.get("eTag").is_none(), "{topic}");
    let properties = &topic["properties"];
    for (name, value) in [
        ("maxMessageSizeInKilobytes", json!(256)),
        (
            "defaultMessageTimeToLive",
            json!("P10675199DT2H48M5.4775807S"),
        ),
        ("maxSizeInMegabytes", json!(1024)),
        ("requiresDuplicateDetection", json!(false)),
        ("duplicateDetectionHistoryTimeWindow", json!("PT10M")),
        ("enableBatchedOperations", json!(true)),
        ("sizeInBytes", json!(0)),
        ("status", json!("Active")),
        ("supportOrdering", json!(true)),
        ("autoDeleteOnIdle", json!("P10675199DT2H48M5.4775807S")),
        ("enablePartitioning", json!(false)),
        ("enableExpress", json!(false)),
        ("accessedAt", json!("0001-01-01T00:00:00")),
        ("subscriptionCount", json!(0)),
    ] {
        assert_eq!(properties[name], value, "{name}");
    }
    let (status, updated) = arm.send(
        "PUT",
        &path("/topics/alpha"),
        &json!({"properties": {"defaultMessageTimeToLive": "P1D", "maxSizeInMegabytes": 2048,
            "enableBatchedOperations": false, "supportOrdering": false}}),
    );
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["properties"]["defaultMessageTimeToLive"], "P1D");
    assert_eq!(updated["properties"]["maxSizeInMegabytes"], 2048);
    let (status, _) = arm.send("PUT", &path("/topics/alpha/subscriptions/s"), &json!({}));
    assert_eq!(status, 200);
    let (_, topic) = arm.send("GET", &path("/topics/alpha"), &Value::Null);
    assert_eq!(topic["properties"]["subscriptionCount"], 1);
    let (status, listed) = arm.send("GET", &path("/topics"), &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(names(&listed), ["alpha", "beta"]);
    let (status, missing) = arm.send("GET", &path("/topics/missing"), &Value::Null);
    assert_eq!(status, 404);
    assert_eq!(
        error_of(&missing),
        (
            "EntityNotFound".to_owned(),
            "Topic does not exist".to_owned()
        )
    );
    let (status, _) = arm.send("DELETE", &path("/topics/alpha"), &Value::Null);
    assert_eq!(status, 200);
    let (status, _) = arm.send("DELETE", &path("/topics/alpha"), &Value::Null);
    assert_eq!(status, 204);
}

#[test]
fn a_topic_setting_azure_refuses_is_refused_with_its_message() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, _) = arm.send("PUT", &path("/topics/t"), &json!({}));
    assert_eq!(status, 200);
    for (body, code, message) in [
        (
            json!({"properties": {"requiresDuplicateDetection": true}}),
            "MessagingGatewayBadRequest",
            "SubCode=40000. The value for the requires duplicate detection property of an existing Topic cannot be changed.",
        ),
        (
            json!({"properties": {"maxSizeInMegabytes": 1500}}),
            "MessagingGatewayBadRequest",
            "SubCode=40000. The specified value 1500 is invalid. The property MaxSizeInMegabytes, must be one of the following values: 1024;2048;3072;4096;5120.",
        ),
        (
            json!({"properties": {"maxMessageSizeInKilobytes": 1024}}),
            "MessagingGatewayBadRequest",
            "SubCode=40000. Bad Request.",
        ),
        (
            json!({"properties": {"status": "ReceiveDisabled"}}),
            "MessagingGatewayBadRequest",
            "SubCode=40000. Entity 'Status' cannot be set to 'ReceiveDisabled' for 'fixturebus:Topic:t'. ExceptionDescription: Entity 'Status' cannot be set to 'ReceiveDisabled' for 'fixturebus:Topic:t'.",
        ),
    ] {
        let (status, refused) = arm.send("PUT", &path("/topics/t"), &body);
        assert_eq!(status, 400, "{body}: {refused}");
        assert_eq!(
            error_of(&refused),
            (code.to_owned(), message.to_owned()),
            "{body}"
        );
    }
    let (status, refused) = arm.send("PUT", &path("/topics/bad%20name!"), &json!({}));
    assert_eq!(status, 400, "{refused}");
    assert_eq!(error_of(&refused).0, "InvalidEntityName");
    let (status, _) = arm.send("PUT", &path("/queues/q"), &json!({}));
    assert_eq!(status, 200);
    for clash in ["/topics/q", "/queues/t"] {
        let (status, refused) = arm.send("PUT", &path(clash), &json!({}));
        assert_eq!(status, 400, "{refused}");
        assert_eq!(error_of(&refused).1, "SubCode=40000. Bad Request.");
    }
}

// covers: service-bus Subscriptions_CreateOrUpdate
// covers: service-bus Subscriptions_Get
// covers: service-bus Subscriptions_ListByTopic
// covers: service-bus Subscriptions_Delete
#[test]
fn subscriptions_are_created_read_listed_and_deleted_with_azure_defaults() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, _) = arm.send("PUT", &path("/topics/t"), &json!({}));
    assert_eq!(status, 200);
    for name in ["b", "A", "c"] {
        let (status, created) = arm.send(
            "PUT",
            &path(&format!("/topics/t/subscriptions/{name}")),
            &json!({}),
        );
        assert_eq!(status, 200, "{created}");
    }
    let (status, read) = arm.send("GET", &path("/topics/t/subscriptions/a"), &Value::Null);
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["name"], "a");
    let properties = &read["properties"];
    for (name, value) in [
        ("isClientAffine", json!(false)),
        ("lockDuration", json!("PT1M")),
        ("requiresSession", json!(false)),
        (
            "defaultMessageTimeToLive",
            json!("P10675199DT2H48M5.4775807S"),
        ),
        ("deadLetteringOnMessageExpiration", json!(false)),
        ("deadLetteringOnFilterEvaluationExceptions", json!(true)),
        ("messageCount", json!(0)),
        ("maxDeliveryCount", json!(10)),
        ("status", json!("Active")),
        ("enableBatchedOperations", json!(true)),
    ] {
        assert_eq!(properties[name], value, "{name}");
    }
    let (status, updated) = arm.send(
        "PUT",
        &path("/topics/t/subscriptions/b"),
        &json!({"properties": {"maxDeliveryCount": 3}}),
    );
    assert_eq!(status, 200, "{updated}");
    let (_, updated) = arm.send(
        "PUT",
        &path("/topics/t/subscriptions/b"),
        &json!({"properties": {"lockDuration": "PT30S"}}),
    );
    assert_eq!(
        updated["properties"]["maxDeliveryCount"], 10,
        "an update replaces every setting"
    );
    let (status, listed) = arm.send("GET", &path("/topics/t/subscriptions"), &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(names(&listed), ["A", "b", "c"]);
    let (status, missing) = arm.send("GET", &path("/topics/t/subscriptions/x"), &Value::Null);
    assert_eq!(status, 404);
    assert_eq!(
        error_of(&missing),
        (
            "SubscriptionNotFound".to_owned(),
            "Subscription does not exist".to_owned()
        )
    );
    let (status, _) = arm.send("DELETE", &path("/topics/t/subscriptions/c"), &Value::Null);
    assert_eq!(status, 200);
    let (status, _) = arm.send("DELETE", &path("/topics/t/subscriptions/c"), &Value::Null);
    assert_eq!(status, 204);
    let long = "s".repeat(50);
    let (status, _) = arm.send(
        "PUT",
        &path(&format!("/topics/t/subscriptions/{long}")),
        &json!({}),
    );
    assert_eq!(status, 200);
    let (status, refused) = arm.send(
        "PUT",
        &path(&format!("/topics/t/subscriptions/{long}x")),
        &json!({}),
    );
    assert_eq!(status, 400, "{refused}");
    let (status, listed) = arm.send("GET", &path("/topics/none/subscriptions"), &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(names(&listed), Vec::<String>::new());
    let (status, refused) = arm.send(
        "PUT",
        &path("/topics/t/subscriptions/b"),
        &json!({"properties": {"lockDuration": "PT6M"}}),
    );
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        error_of(&refused).1,
        "The supplied lock time exceeds the allowed maximum of '5' minutes."
    );
    let (status, refused) = arm.send("PUT", &path("/topics/none/subscriptions/s"), &json!({}));
    assert_eq!(status, 404, "{refused}");
    assert_eq!(error_of(&refused).0, "MessagingGatewayNotFoundStatusCode");
}

// covers: service-bus Subscriptions_CreateOrUpdate
#[test]
fn a_subscription_setting_azure_refuses_is_refused_with_its_message() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for entity in ["/topics/t", "/topics/t/subscriptions/s"] {
        let (status, created) = arm.send("PUT", &path(entity), &json!({}));
        assert_eq!(status, 200, "{created}");
    }
    for (setting, code, message) in [
        (
            json!({"requiresSession": true}),
            "MessagingGatewayBadRequest",
            "BR0012The value for the RequiresSession property of an existing Subscription cannot be changed.",
        ),
        (
            json!({"lockDuration": "PT6M"}),
            "MessagingGatewayBadRequest",
            "The supplied lock time exceeds the allowed maximum of '5' minutes.",
        ),
        (
            json!({"maxDeliveryCount": 0}),
            "InvalidResourceDefinitionBadRequest",
            "Error mapping types.",
        ),
        (
            json!({"isClientAffine": true}),
            "MessagingGatewayBadRequest",
            "Client-Affine subscriptions are not supported in the current tier. Parameter name: IsClientAffine.",
        ),
    ] {
        let body = json!({"properties": setting});
        let (status, refused) = arm.send("PUT", &path("/topics/t/subscriptions/s"), &body);
        assert_eq!(status, 400, "{body}: {refused}");
        let (found, text) = error_of(&refused);
        assert_eq!(found, code, "{body}");
        assert!(text.starts_with(message), "{body}: {text}");
    }
    let (status, refused) = arm.send(
        "GET",
        &path("/topics/t/subscriptions/missing"),
        &Value::Null,
    );
    assert_eq!(status, 404, "{refused}");
    assert_eq!(error_of(&refused).0, "SubscriptionNotFound");
}

// covers: service-bus Topics_CreateOrUpdate
// covers: service-bus Topics_Delete
#[test]
fn a_name_is_a_queues_or_a_topics_and_a_recreated_topic_is_empty() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for entity in ["/queues/q", "/topics/t", "/topics/t/subscriptions/s"] {
        let (status, created) = arm.send("PUT", &path(entity), &json!({}));
        assert_eq!(status, 200, "{created}");
    }
    for clash in ["/topics/Q", "/queues/T"] {
        let (status, refused) = arm.send("PUT", &path(clash), &json!({}));
        assert_eq!(status, 400, "{refused}");
        assert_eq!(error_of(&refused).1, "SubCode=40000. Bad Request.");
    }
    let (status, read) = arm.send("GET", &path("/topics/T"), &Value::Null);
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["name"], "T");
    let (status, _) = arm.send("DELETE", &path("/topics/t"), &Value::Null);
    assert_eq!(status, 200);
    let (status, created) = arm.send("PUT", &path("/topics/t"), &json!({}));
    assert_eq!(status, 200, "{created}");
    let (status, listed) = arm.send("GET", &path("/topics/t/subscriptions"), &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(names(&listed), Vec::<String>::new());
}

// covers: service-bus Rules_CreateOrUpdate
// covers: service-bus Rules_Get
// covers: service-bus Rules_ListBySubscriptions
// covers: service-bus Rules_Delete
#[test]
fn rules_replace_the_default_rule_and_are_read_listed_and_deleted() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, _) = arm.send("PUT", &path("/topics/t"), &json!({}));
    assert_eq!(status, 200);
    let (status, _) = arm.send("PUT", &path("/topics/t/subscriptions/s"), &json!({}));
    assert_eq!(status, 200);
    let rules = path("/topics/t/subscriptions/s/rules");
    let rule = |name: &str| path(&format!("/topics/t/subscriptions/s/rules/{name}"));
    let (status, default) = arm.send("GET", &rule("$Default"), &Value::Null);
    assert_eq!(status, 200, "{default}");
    assert_eq!(default["properties"]["sqlFilter"]["sqlExpression"], "1=1");
    assert_eq!(
        default["type"],
        "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules"
    );
    let (status, created) = arm.send(
        "PUT",
        &rule("sql"),
        &json!({"properties": {"filterType": "SqlFilter",
            "sqlFilter": {"sqlExpression": "color = 'red'"},
            "action": {"sqlExpression": "SET a = 1"}}}),
    );
    assert_eq!(status, 200, "{created}");
    let (status, created) = arm.send(
        "PUT",
        &rule("corr"),
        &json!({"properties": {"filterType": "CorrelationFilter",
            "correlationFilter": {"label": "s", "properties": {"n": "5"}}}}),
    );
    assert_eq!(status, 200, "{created}");
    let (status, refused) = arm.send(
        "PUT",
        &rule("empty-corr"),
        &json!({"properties": {"filterType": "CorrelationFilter", "correlationFilter": {}}}),
    );
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        error_of(&refused).1,
        "At least one system or user property must be set for a correlation filter."
    );
    let (status, refused) = arm.send(
        "PUT",
        &rule("bad"),
        &json!({"properties": {"filterType": "SqlFilter", "sqlFilter": {"sqlExpression": "a ="}}}),
    );
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        error_of(&refused).1,
        "There was an error parsing the SQL expression. [Token line=2, column=0, Token in error= , Additional details= syntax error, unexpected EOF]"
    );
    let (status, refused) = arm.send("PUT", &rule(&"r".repeat(51)), &json!({}));
    assert_eq!(status, 400, "{refused}");
    let (status, listed) = arm.send("GET", &rules, &Value::Null);
    assert_eq!(status, 200, "{listed}");
    assert_eq!(names(&listed), ["corr", "sql"], "a rule replaces $Default");
    let (_, read) = arm.send("GET", &rule("sql"), &Value::Null);
    assert_eq!(read["properties"]["sqlFilter"]["parameters"], json!({}));
    assert_eq!(read["properties"]["action"]["sqlExpression"], "SET a = 1");
    let (status, _) = arm.send("DELETE", &rule("sql"), &Value::Null);
    assert_eq!(status, 200);
    let (status, _) = arm.send("DELETE", &rule("sql"), &Value::Null);
    assert_eq!(status, 204);
    let (status, missing) = arm.send("GET", &rule("sql"), &Value::Null);
    assert_eq!(status, 404, "{missing}");
    assert_eq!(
        error_of(&missing),
        (
            "SubscriptionNotFound".to_owned(),
            "Rule does not exist".to_owned()
        )
    );
    let (status, _) = arm.send("PUT", &rule("$Default"), &json!({}));
    assert_eq!(status, 200);
    let (_, listed) = arm.send("GET", &rules, &Value::Null);
    assert_eq!(names(&listed), ["corr"], "a write of $Default leaves none");
    let (status, refused) = arm.send(
        "PUT",
        &path("/topics/t/subscriptions/gone/rules/r"),
        &json!({}),
    );
    assert_eq!(status, 404, "{refused}");
    assert_eq!(
        error_of(&refused).1,
        "The messaging entity 'fixturebus:Topic:t|gone|r' could not be found."
    );
}

/// A setting that would have no effect is refused, so a misspelled filter doesn't select every
/// message.
#[test]
fn a_setting_of_the_wrong_name_or_type_is_refused() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for entity in ["/topics/t", "/topics/t/subscriptions/s"] {
        let (status, created) = arm.send("PUT", &path(entity), &json!({}));
        assert_eq!(status, 200, "{created}");
        for (setting, expected) in [
            (json!({"status": 5}), 501),
            (json!({"autoDeleteOnIdle": 5}), 400),
        ] {
            let (status, refused) =
                arm.send("PUT", &path(entity), &json!({ "properties": setting }));
            assert_eq!(status, expected, "{entity} {setting}: {refused}");
        }
    }
    let sql = "color = 'red'";
    for (setting, expected) in [
        (json!({"sqlFilterr": {"sqlExpression": sql}}), 501),
        (json!({"filterType": 5}), 400),
        (json!({"sqlFilter": sql}), 400),
        (json!({"sqlFilter": {"sqlExpression": 5}}), 400),
        (
            json!({"sqlFilter": {"sqlExpression": sql, "compatibilityLevel": "20"}}),
            501,
        ),
        (
            json!({"sqlFilter": {"sqlExpression": sql, "parameters": {"@a": 1}}}),
            501,
        ),
        (json!({"correlationFilter": {"label": 5, "to": "x"}}), 400),
        (
            json!({"correlationFilter": {"subject": "s", "to": "x"}}),
            501,
        ),
        (
            json!({"correlationFilter": {"to": "x", "properties": "y"}}),
            400,
        ),
        (
            json!({"correlationFilter": {"to": "x", "properties": {"n": u64::MAX}}}),
            501,
        ),
        (json!({"action": {"sqlExpresion": "SET a = 1"}}), 501),
        (
            json!({"action": {"sqlExpression": "SET a = 1", "requiresPreprocessing": 1}}),
            400,
        ),
        (
            json!({"action": {"sqlExpression": "SET a = 1", "parameters": {"@a": 1}}}),
            501,
        ),
    ] {
        let (status, refused) = arm.send(
            "PUT",
            &path("/topics/t/subscriptions/s/rules/r"),
            &json!({ "properties": setting }),
        );
        assert_eq!(status, expected, "{setting}: {refused}");
    }
    let (_, listed) = arm.send(
        "GET",
        &path("/topics/t/subscriptions/s/rules"),
        &Value::Null,
    );
    assert_eq!(names(&listed), ["$Default"]);
}

/// The Azure CLI writes `requiresPreprocessing: true` in each filter and action by default.
#[test]
fn the_defaults_that_the_azure_cli_sends_with_a_rule_are_accepted() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for entity in ["/topics/t", "/topics/t/subscriptions/s"] {
        assert_eq!(arm.send("PUT", &path(entity), &json!({})).0, 200);
    }
    let defaults = json!({"requiresPreprocessing": true});
    for (kind, properties) in [
        (
            "SqlFilter",
            json!({
                "filterType": "SqlFilter",
                "sqlFilter": {"sqlExpression": "a = 1", "requiresPreprocessing": true},
                "correlationFilter": defaults,
                "action": {"sqlExpression": "SET a = 2", "requiresPreprocessing": true},
            }),
        ),
        (
            "CorrelationFilter",
            json!({
                "filterType": "CorrelationFilter",
                "sqlFilter": defaults,
                "correlationFilter": {"label": "x", "requiresPreprocessing": true},
                "action": defaults,
            }),
        ),
    ] {
        let (status, rule) = arm.send(
            "PUT",
            &path("/topics/t/subscriptions/s/rules/r"),
            &json!({ "properties": properties }),
        );
        assert_eq!(status, 200, "{rule}");
        assert_eq!(rule["properties"]["filterType"], kind, "{rule}");
    }
}

/// `az servicebus topic subscription rule update` reads a rule, changes it and writes all of it back,
/// so a rule that changes its kind carries the filter it had.
#[test]
fn a_rule_read_and_written_back_with_another_filter_type_changes_its_filter() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    for entity in ["/topics/t", "/topics/t/subscriptions/s"] {
        assert_eq!(arm.send("PUT", &path(entity), &json!({})).0, 200);
    }
    let rule = path("/topics/t/subscriptions/s/rules/r");
    let sql = json!({"sqlExpression": "color = 'red'"});
    let (status, created) = arm.send(
        "PUT",
        &rule,
        &json!({"properties": {"filterType": "SqlFilter", "sqlFilter": sql}}),
    );
    assert_eq!(status, 200, "{created}");
    for (kind, name, filter, dropped) in [
        (
            "CorrelationFilter",
            "correlationFilter",
            json!({"label": "x"}),
            "sqlFilter",
        ),
        ("SqlFilter", "sqlFilter", sql, "correlationFilter"),
    ] {
        let (_, mut read) = arm.send("GET", &rule, &Value::Null);
        read["properties"]["filterType"] = json!(kind);
        read["properties"][name] = filter;
        assert!(read["properties"][dropped].is_object(), "{read}");
        let (status, written) = arm.send("PUT", &rule, &read);
        assert_eq!(status, 200, "{written}");
        assert_eq!(written["properties"]["filterType"], kind, "{written}");
        assert!(written["properties"][name].is_object(), "{written}");
        assert!(written["properties"][dropped].is_null(), "{written}");
    }
    let ignored = json!({
        "filterType": "CorrelationFilter",
        "correlationFilter": {"label": "x"},
        "sqlFilter": {"sqlExpression": "color ==== 'red'"},
    });
    let (status, written) = arm.send("PUT", &rule, &json!({ "properties": ignored }));
    assert_eq!(status, 200, "{written}");
}

/// Azure.ResourceManager.ServiceBus escapes each name in the path, as it sends `$Default` as
/// `%24Default`, and the name is what the escape stands for.
#[test]
fn an_escaped_name_names_the_entity_it_escapes() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let (status, refused) = arm.send("PUT", &path("/topics/bad%20name%21"), &json!({}));
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        error_of(&refused),
        (
            "InvalidEntityName".to_owned(),
            "EntityName 'bad name!' is Invalid.".to_owned()
        )
    );
    let (status, _) = arm.send("PUT", &path("/topics/t"), &json!({}));
    assert_eq!(status, 200);
    let (status, refused) = arm.send(
        "PUT",
        &path("/topics/t/subscriptions/bad%20name%21"),
        &json!({}),
    );
    assert_eq!(status, 400, "{refused}");
    let message = error_of(&refused).1;
    assert!(
        message.contains("/t/subscriptions/bad%20name!?api-version=2024-05' contains character(s)"),
        "{message}"
    );
    let (status, _) = arm.send("PUT", &path("/topics/t/subscriptions/s"), &json!({}));
    assert_eq!(status, 200);
    let default = path("/topics/t/subscriptions/s/rules/%24Default");
    let (status, read) = arm.send("GET", &default, &Value::Null);
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["name"], "$Default");
    let (status, _) = arm.send("PUT", &default, &json!({}));
    assert_eq!(status, 200);
    let (_, listed) = arm.send(
        "GET",
        &path("/topics/t/subscriptions/s/rules"),
        &Value::Null,
    );
    assert!(names(&listed).is_empty(), "{listed}");
}

#[test]
fn a_basic_namespace_refuses_a_topic() {
    let server = start();
    let arm = Arm::new(&server);
    create_namespace(&arm);
    let basic = json!({"location": "westus", "sku": {"name": "Basic"}});
    let (status, _) = arm.send("PUT", &path(""), &basic);
    assert_eq!(status, 200);
    let (status, refused) = arm.send("PUT", &path("/topics/t"), &json!({}));
    assert_eq!(status, 400, "{refused}");
    assert_eq!(
        error_of(&refused).1,
        "SubCode=40000. Cannot operate on type Topic because the namespace 'fixturebus' is using 'Basic' tier. ExceptionDescription: Cannot operate on type Topic because the namespace 'fixturebus' is using 'Basic' tier."
    );
    let (status, listed) = arm.send("GET", &path("/topics"), &Value::Null);
    assert_eq!(status, 200);
    assert_eq!(names(&listed), Vec::<String>::new());
}
