//! Chooses a tenant from an unverified hint: the tenant the hint names, else the directory's only
//! tenant, else none. A sign-in service reads the hint from a token it has not verified, so the
//! choice only ever picks among the tenants an operator imported.

use azure_double_directory::Directory;
use serde_json::{Map, Value, json};

const FIRST: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const SECOND: &str = "784a16c7-f35a-4302-aea4-6f8c3619f42c";
const ABSENT: &str = "0b7d5e4f-3a6e-4c1d-9f2a-6c3b8e1d2f40";

fn document(id: &str) -> Map<String, Value> {
    let Value::Object(document) = json!({"organization": {"id": id, "displayName": id}}) else {
        unreachable!("the document is an object");
    };
    document
}

fn directory(ids: &[&str]) -> Directory {
    let directory = Directory::new();
    for id in ids {
        directory
            .import(&document(id), None)
            .expect("the document imports");
    }
    directory
}

fn chosen(directory: &Directory, hint: Option<&str>) -> Option<String> {
    directory
        .tenant_or_only(hint)
        .map(|tenant| tenant.id().to_owned())
}

#[test]
fn a_hint_that_names_a_tenant_chooses_it_whatever_case_it_is_in() {
    let directory = directory(&[FIRST, SECOND]);

    assert_eq!(chosen(&directory, Some(SECOND)).as_deref(), Some(SECOND));
    assert_eq!(
        chosen(&directory, Some(&SECOND.to_ascii_uppercase())).as_deref(),
        Some(SECOND)
    );
}

#[test]
fn the_only_tenant_is_chosen_when_the_hint_is_missing_or_names_no_tenant() {
    let directory = directory(&[FIRST]);

    assert_eq!(chosen(&directory, None).as_deref(), Some(FIRST));
    assert_eq!(chosen(&directory, Some(ABSENT)).as_deref(), Some(FIRST));
    assert_eq!(chosen(&directory, Some("")).as_deref(), Some(FIRST));
}

#[test]
fn no_tenant_is_chosen_when_several_exist_and_the_hint_names_none_of_them() {
    let directory = directory(&[FIRST, SECOND]);

    assert_eq!(chosen(&directory, None), None);
    assert_eq!(chosen(&directory, Some(ABSENT)), None);
}

#[test]
fn no_tenant_is_chosen_from_an_empty_directory() {
    let directory = Directory::new();

    assert_eq!(chosen(&directory, None), None);
    assert_eq!(chosen(&directory, Some(FIRST)), None);
}
