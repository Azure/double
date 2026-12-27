use super::super::Names;
use super::{Kind, Made, SEARCHES, create_application};

const GROUP: &str = "azure-double-acceptance-00000000000000ab";
/// The tags of an object that the run created, as a search returns them.
const TAGS: &str = r#"["acceptance-run=00000000000000cd"]"#;
const ONE: &str = "00000000-0000-0000-0000-000000000001";
const TWO: &str = "00000000-0000-0000-0000-000000000002";
/// Objects that the run didn't create.
const OTHER: &str = "00000000-0000-0000-0000-000000000003";
const ANOTHER: &str = "00000000-0000-0000-0000-000000000004";
/// Replies that aren't an object's ID.
const NOT_IDS: [&str; 4] = [
    "",
    "WARNING",
    "WARNING: try again",
    "00000000-0000-0000-0000",
];

/// Removes two planned applications, of which the run knows `known`, with an Azure CLI whose
/// searches find each of `found` in turn, and then nothing, and whose requests that contain
/// `broken` fail. Returns the result, the number of searches, and each successful deletion.
fn remove(
    known: &[&str],
    found: &[&str],
    broken: &str,
) -> (Result<(), String>, usize, Vec<String>) {
    let mut made = Made::default();
    made.plan(Kind::Application, 2);
    for id in known {
        made.add(Kind::Application, id).expect("an ID");
    }
    let (mut searches, mut deleted) = (0, Vec::new());
    let mut az = |args: &[&str]| {
        if args[2] == "get" {
            searches += 1;
            return Ok(found
                .get(searches - 1)
                .copied()
                .unwrap_or_default()
                .to_owned());
        }
        if args[4].contains(broken) {
            return Err("refused".to_owned());
        }
        deleted.push(args[4].replace("https://graph.microsoft.com/v1.0/", ""));
        Ok(String::new())
    };
    let result = made.remove(&mut az, &Names::new(0xab, 0xcd, 0xef));
    (result, searches, deleted)
}

/// The requests that delete an application for good.
fn both(id: &str) -> [String; 2] {
    [
        format!("applications/{id}"),
        format!("directory/deletedItems/{id}"),
    ]
}

#[test]
fn a_run_that_knows_every_object_deletes_them_without_a_search() {
    let (result, searches, deleted) = remove(&[ONE, TWO], &[], "none");
    assert_eq!(result, Ok(()));
    assert_eq!(searches, 0);
    assert_eq!(deleted, [both(ONE), both(TWO)].concat());
}

#[test]
fn a_run_that_misses_an_object_finds_it_and_deletes_each_once() {
    let found = format!("{ONE} {TAGS}\n{TWO} {TAGS}");
    let (result, searches, deleted) = remove(&[ONE], &[&found], "none");
    assert_eq!(result, Ok(()));
    assert_eq!(searches, 1);
    assert_eq!(deleted, [both(ONE), both(TWO)].concat());
}

#[test]
fn a_search_that_lacks_an_object_is_repeated() {
    let (one, two) = (format!("{ONE} {TAGS}"), format!("{TWO} {TAGS}"));
    for (known, found) in [
        (&[ONE][..], [&*one, &two]),
        (&[], [&one, &two]),
        (&[ONE], ["", &two]),
    ] {
        let (result, searches, deleted) = remove(known, &found, "none");
        assert_eq!(result, Ok(()));
        assert_eq!(searches, 2);
        assert_eq!(deleted, [both(ONE), both(TWO)].concat());
    }
}

/// Azure may never have created the missing object.
#[test]
fn a_search_for_an_object_that_never_shows_up_ends() {
    let (result, searches, deleted) = remove(&[ONE], &[], "none");
    assert_eq!(result, Ok(()));
    assert_eq!(searches, SEARCHES);
    assert_eq!(deleted, both(ONE));
}

#[test]
fn an_object_without_the_tag_is_left_alone_and_reported() {
    let found =
        format!("{ONE} {TAGS}\n{TWO} {TAGS}\n{OTHER} []\n{ANOTHER} [\"acceptance-run=ce\"]");
    let (result, _, deleted) = remove(&[ONE], &[&found], "none");
    let error = result.expect_err("objects of someone else");
    assert!(
        error.contains(&format!(
            "At least one application whose name starts with {GROUP} may still exist"
        )),
        "{error}"
    );
    assert_eq!(error.matches("doesn't have this run's tag").count(), 1);
    assert_eq!(deleted, [both(ONE), both(TWO)].concat());
}

/// The run's tag inside a longer text doesn't show that the run created the object.
#[test]
fn an_object_with_more_than_the_tag_in_its_text_is_left_alone() {
    let tag = "acceptance-run=00000000000000cd";
    for kind in [
        Kind::User,
        Kind::Group,
        Kind::Application,
        Kind::ServicePrincipal,
    ] {
        for text in [
            format!("Not {tag}"),
            format!("Not {tag} here"),
            format!("{tag} was deleted"),
            format!("{tag}\\nKeep this."),
            format!(" {tag}"),
        ] {
            let found = format!("{OTHER} [\"{text}\"]");
            let (result, deleted) = remove_one(kind, &found);
            let error = result.expect_err("an object of someone else");
            assert!(error.contains("doesn't have this run's tag"), "{error}");
            assert_eq!(deleted, [""; 0], "{kind:?} {text}");
        }
        let (result, deleted) = remove_one(kind, &format!("{ONE} {TAGS}"));
        assert_eq!(result, Ok(()));
        assert_eq!(deleted.len(), 2, "{kind:?}");
    }
}

/// Removes one planned object, of which the run doesn't know the ID, with an Azure CLI whose
/// searches find `found`. Returns the result and each deletion.
fn remove_one(kind: Kind, found: &str) -> (Result<(), String>, Vec<String>) {
    let mut made = Made::default();
    made.plan(kind, 1);
    let mut deleted = Vec::new();
    let mut az = |args: &[&str]| {
        if args[2] == "get" {
            return Ok(found.to_owned());
        }
        deleted.push(args[4].to_owned());
        Ok(String::new())
    };
    let result = made.remove(&mut az, &Names::new(0xab, 0xcd, 0xef));
    (result, deleted)
}

#[test]
fn a_failed_deletion_doesnt_keep_the_others_from_being_deleted() {
    let (result, _, deleted) = remove(&[ONE, TWO], &[], &format!("applications/{ONE}"));
    assert!(result.expect_err("a failure").contains("refused"));
    assert_eq!(deleted, both(TWO));
}

/// A search can also print something else.
#[test]
fn a_found_line_without_an_id_is_reported() {
    let found = format!("WARNING {TAGS}\n{TWO} {TAGS}");
    let (result, _, deleted) = remove(&[ONE], &[&found], "none");
    let error = result.expect_err("a line without an ID");
    assert!(error.contains("didn't return the ID"), "{error}");
    assert_eq!(deleted, [both(ONE), both(TWO)].concat());
}

/// Creates an application and its service principal with an Azure CLI that answers a creation with
/// `application` or `principal`, and whose search finds [`TWO`]. Then removes what the run made.
/// Returns why the creation failed, the number of creations, and each deletion.
fn create_and_remove(application: &str, principal: &str) -> (String, usize, Vec<String>) {
    let mut made = Made::default();
    made.plan(Kind::ServicePrincipal, 1);
    made.plan(Kind::Application, 1);
    let (mut created, mut deleted) = (0, Vec::new());
    let mut az = |args: &[&str]| {
        Ok(match args[2] {
            "post" => {
                created += 1;
                let new = args[4].ends_with("/applications");
                if new { application } else { principal }.to_owned()
            }
            "get" => format!("{TWO} {TAGS}"),
            _ => {
                deleted.push(args[4].replace("https://graph.microsoft.com/v1.0/", ""));
                String::new()
            }
        })
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let error = create_application(&mut az, &names, &mut made, GROUP)
        .err()
        .expect("no usable ID")
        .to_string();
    assert_eq!(made.remove(&mut az, &names), Ok(()));
    (error, created, deleted)
}

/// The requests that delete the service principal [`TWO`] for good.
fn principal() -> [String; 2] {
    both(TWO).map(|request| request.replace("applications", "servicePrincipals"))
}

#[test]
fn an_application_whose_id_isnt_returned_is_found_and_deleted() {
    for id in NOT_IDS {
        for answer in [id.to_owned(), format!("{id} client-id secret")] {
            let (error, created, deleted) = create_and_remove(&answer, ONE);
            assert!(
                error.contains("didn't return the application's ID"),
                "{error}"
            );
            assert_eq!(created, 1, "{answer}");
            assert_eq!(deleted, [principal(), both(TWO)].concat(), "{answer}");
        }
    }
}

#[test]
fn a_service_principal_whose_id_isnt_returned_is_found_and_deleted() {
    for answer in NOT_IDS {
        let (error, created, deleted) =
            create_and_remove(&format!("{ONE} client-id secret"), answer);
        assert!(
            error.contains("didn't return the service principal's ID"),
            "{error}"
        );
        assert_eq!(created, 2, "{answer}");
        assert_eq!(deleted, [principal(), both(ONE)].concat(), "{answer}");
    }
}

#[test]
fn errors_dont_show_the_ids_of_an_application() {
    let mut made = Made::default();
    made.plan(Kind::ServicePrincipal, 1);
    made.plan(Kind::Application, 1);
    let mut az = |args: &[&str]| {
        let new = args[4].ends_with("/applications");
        Ok(if new {
            format!("{ONE} {OTHER} secret")
        } else {
            TWO.to_owned()
        })
    };
    create_application(&mut az, &Names::new(0xab, 0xcd, 0xef), &mut made, GROUP)
        .expect("an application");
    assert_eq!(
        made.hide(&format!("The role of {TWO} for {OTHER} failed.")),
        "The role of <principal> for <client> failed."
    );
    assert_eq!(
        made.hide(&format!("{ONE} failed.")),
        "<application> failed."
    );
}

#[test]
fn a_failed_deletion_doesnt_show_the_id_of_the_object() {
    for known in [true, false] {
        let mut made = Made::default();
        made.plan(Kind::Application, 1);
        if known {
            made.add(Kind::Application, ONE).expect("an ID");
        }
        let mut az = |args: &[&str]| {
            if args[2] == "get" {
                Ok(format!("{ONE} {TAGS}"))
            } else {
                Err(format!("DELETE {} failed.", args[4]))
            }
        };
        let error = made
            .remove(&mut az, &Names::new(0xab, 0xcd, 0xef))
            .expect_err("a failed deletion");
        assert!(
            error.contains("/applications/<application> failed."),
            "{error}"
        );
        assert!(!error.contains(ONE), "{error}");
    }
}
