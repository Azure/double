//! What a person's portal is told about, and given, for the providers that are installed.

use azure_double_portal_extension::{
    AppliesTo, Blade, ExtensionError, File, HeaderAction, Page, PortalExtension, PortalExtensions,
    ResourceView, SearchProvider,
};
use serde_json::Value;

const GOLDEN: &str = include_str!("descriptor.golden.json");

static SAMPLE_FILES: [File; 5] = [
    File::new("inbox.js", b"export function mount() {}"),
    File::new("tags.js", b"export function mount() {}"),
    File::new("rules.js", b"export function mount() {}"),
    File::new("board.js", b"export function mount() {}"),
    File::new(
        "search.js",
        b"export async function search() { return []; }",
    ),
];
static OTHER_FILES: [File; 2] = [
    File::new("access.js", b"export function mount() {}"),
    File::new(
        "people.js",
        b"export async function search() { return []; }",
    ),
];

fn sample() -> PortalExtension {
    PortalExtension {
        title: "Sample",
        summary: "A provider the tests install.",
        resource_views: &[
            ResourceView {
                applies_to: AppliesTo::AllResourceTypes,
                blades: &[Blade {
                    id: "tags",
                    title: "Tags",
                    summary: "Labels on the resource.",
                    module: "tags.js",
                }],
            },
            ResourceView {
                applies_to: AppliesTo::Types(&["Microsoft.KeyVault/vaults"]),
                blades: &[Blade {
                    id: "rules",
                    title: "Rules",
                    summary: "Access rules for key vaults.",
                    module: "rules.js",
                }],
            },
        ],
        header: Some(HeaderAction {
            id: "inbox",
            label: "Inbox",
            module: "inbox.js",
        }),
        pages: &[Page {
            id: "board",
            title: "Board",
            summary: "Every task on the board, in one list, with the controls that filter it.",
            module: "board.js",
        }],
        search: &[SearchProvider {
            id: "names",
            scope: "Resources",
            label: "Resource names",
            module: "search.js",
        }],
        files: &SAMPLE_FILES,
    }
}

fn other() -> PortalExtension {
    PortalExtension {
        title: "Other",
        summary: "A second provider the tests install.",
        resource_views: &[ResourceView {
            applies_to: AppliesTo::AllResourceTypes,
            blades: &[Blade {
                id: "access",
                title: "Access",
                summary: "Who can use the resource.",
                module: "access.js",
            }],
        }],
        header: None,
        pages: &[],
        search: &[SearchProvider {
            id: "people",
            scope: "Users",
            label: "Users",
            module: "people.js",
        }],
        files: &OTHER_FILES,
    }
}

#[test]
fn a_portal_with_no_provider_lists_nothing() {
    let portal = PortalExtensions::new([]).unwrap();
    assert_eq!(
        portal.descriptor(),
        serde_json::json!({ "extensions": [], "refused": [] })
    );
    assert_eq!(portal.providers().count(), 0);
}

#[test]
fn the_descriptor_lists_the_installed_providers_in_order_and_matches_what_the_portal_reads() {
    let portal = PortalExtensions::new([("sample", sample()), ("other", other())]).unwrap();
    let golden: Value = serde_json::from_str(GOLDEN).unwrap();
    assert_eq!(portal.descriptor(), golden);
}

#[test]
fn a_provider_that_is_not_installed_is_not_listed_and_its_files_are_not_served() {
    let portal = PortalExtensions::new([("other", other())]).unwrap();
    let listed = portal.descriptor();
    let providers: Vec<&str> = listed["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["provider"].as_str().unwrap())
        .collect();
    assert_eq!(providers, ["other"]);
    assert!(portal.file("other/access.js").is_some());
    assert!(portal.file("sample/inbox.js").is_none());
    assert!(portal.file("sample/tags.js").is_none());
}

#[test]
fn an_installed_providers_file_is_served_with_its_bytes_and_content_type() {
    let portal = PortalExtensions::new([("sample", sample())]).unwrap();
    let file = portal.file("sample/search.js").unwrap();
    assert_eq!(file.bytes, b"export async function search() { return []; }");
    assert_eq!(file.content_type(), "text/javascript; charset=utf-8");
    assert_eq!(
        File::new("host.css", b"").content_type(),
        "text/css; charset=utf-8"
    );
    assert_eq!(
        File::new("data.bin", b"").content_type(),
        "application/octet-stream"
    );
}

#[test]
fn a_path_that_climbs_out_of_a_providers_folder_serves_nothing() {
    let portal = PortalExtensions::new([("sample", sample()), ("other", other())]).unwrap();
    for path in [
        "sample/../other/access.js",
        "../Cargo.toml",
        "sample//inbox.js",
        "/sample/inbox.js",
        "sample/inbox.js/",
        "sample\\inbox.js",
        "sample/%2e%2e/other/access.js",
        "sample",
        "",
    ] {
        assert!(portal.file(path).is_none(), "{path:?} must serve nothing");
    }
}

#[test]
fn a_provider_name_must_be_a_lowercase_word_so_it_can_name_a_folder() {
    for name in [
        "",
        "Sample",
        "has space",
        "a/b",
        "..",
        "9lives",
        "under_score",
    ] {
        let error = PortalExtensions::new([(name, other())]).unwrap_err();
        assert!(
            matches!(error, ExtensionError::InvalidProvider(_)),
            "{name:?}: {error}"
        );
    }
}

#[test]
fn two_providers_cannot_share_a_name() {
    let error = PortalExtensions::new([("sample", sample()), ("sample", other())]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::DuplicateProvider(ref name) if name == "sample"),
        "{error}"
    );
}

#[test]
fn a_module_must_be_one_of_the_providers_own_files() {
    let mut extension = other();
    extension.search = &[SearchProvider {
        id: "people",
        scope: "Users",
        label: "Users",
        module: "absent.js",
    }];
    let error = PortalExtensions::new([("other", extension)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::MissingFile { ref provider, ref module } if provider == "other" && module == "absent.js"),
        "{error}"
    );
}

#[test]
fn a_provider_cannot_serve_a_file_whose_path_climbs_or_is_not_plain() {
    for path in ["../host.js", "a//b.js", "/abs.js", "a\\b.js", "", "./x.js"] {
        let files: &'static [File] = Box::leak(Box::new([File::new(path, b"")]));
        let mut extension = other();
        extension.resource_views = &[];
        extension.search = &[];
        extension.files = files;
        let error = PortalExtensions::new([("other", extension)]).unwrap_err();
        assert!(
            matches!(error, ExtensionError::InvalidFilePath { .. }),
            "{path:?}: {error}"
        );
    }
}

#[test]
fn a_file_segment_must_start_with_a_letter_or_digit_so_the_portal_will_load_it() {
    for path in ["_shared.js", "a/.hidden.js", "-x.js", "a/_b.js"] {
        let files: &'static [File] = Box::leak(Box::new([File::new(path, b"")]));
        let mut extension = other();
        extension.resource_views = &[];
        extension.search = &[];
        extension.files = files;
        let error = PortalExtensions::new([("other", extension)]).unwrap_err();
        assert!(
            matches!(error, ExtensionError::InvalidFilePath { .. }),
            "{path:?}: {error}"
        );
    }
}

#[test]
fn a_view_must_apply_to_at_least_one_named_resource_type() {
    for types in [&[][..], &[""][..], &["Microsoft.KeyVault/vaults", "  "][..]] {
        let types: &'static [&'static str] = Box::leak(types.to_vec().into_boxed_slice());
        let views: &'static [ResourceView] = Box::leak(Box::new([ResourceView {
            applies_to: AppliesTo::Types(types),
            blades: &[Blade {
                id: "rules",
                title: "Rules",
                summary: "Access rules for key vaults.",
                module: "rules.js",
            }],
        }]));
        let mut extension = sample();
        extension.resource_views = views;
        let error = PortalExtensions::new([("sample", extension)]).unwrap_err();
        assert!(
            matches!(error, ExtensionError::NoResourceTypes { ref provider } if provider == "sample"),
            "{types:?}: {error}"
        );
    }
}

#[test]
fn an_id_cannot_repeat_within_one_provider() {
    let mut extension = sample();
    extension.resource_views = &[ResourceView {
        applies_to: AppliesTo::AllResourceTypes,
        blades: &[
            Blade {
                id: "tags",
                title: "Tags",
                summary: "One.",
                module: "tags.js",
            },
            Blade {
                id: "tags",
                title: "Tags again",
                summary: "Two.",
                module: "rules.js",
            },
        ],
    }];
    let error = PortalExtensions::new([("sample", extension)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::DuplicateId { ref provider, ref id } if provider == "sample" && id == "tags"),
        "{error}"
    );
}

#[test]
fn an_id_is_a_lowercase_word_the_portal_can_use_in_an_address() {
    let mut extension = other();
    extension.header = Some(HeaderAction {
        id: "Bad Id",
        label: "Bad",
        module: "access.js",
    });
    let error = PortalExtensions::new([("other", extension)]).unwrap_err();
    assert!(matches!(error, ExtensionError::InvalidId { .. }), "{error}");
}

#[test]
fn a_part_with_no_words_to_explain_it_is_refused() {
    let mut no_summary = other();
    no_summary.resource_views = &[ResourceView {
        applies_to: AppliesTo::AllResourceTypes,
        blades: &[Blade {
            id: "access",
            title: "Access",
            summary: "  ",
            module: "access.js",
        }],
    }];
    let error = PortalExtensions::new([("other", no_summary)]).unwrap_err();
    assert!(
        matches!(
            error,
            ExtensionError::MissingText {
                field: "summary",
                ..
            }
        ),
        "{error}"
    );

    let mut no_label = other();
    no_label.header = Some(HeaderAction {
        id: "inbox",
        label: "",
        module: "access.js",
    });
    let error = PortalExtensions::new([("other", no_label)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::MissingText { field: "label", .. }),
        "{error}"
    );
}

#[test]
fn a_file_listed_twice_is_refused() {
    static TWICE: [File; 2] = [
        File::new("access.js", b"one"),
        File::new("access.js", b"two"),
    ];
    let mut extension = other();
    extension.resource_views = &[];
    extension.search = &[];
    extension.files = &TWICE;
    let error = PortalExtensions::new([("other", extension)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::DuplicateFile { .. }),
        "{error}"
    );
}

/// A module the portal imports must be JavaScript: the portal's browser refuses to run a module
/// the server does not answer with a JavaScript type, so a declaration that names a stylesheet
/// or a data file as a module could never work.
#[test]
fn a_module_that_is_not_a_script_is_refused_wherever_it_is_declared() {
    for module in [
        "styles.css",
        "data.json",
        "icon.svg",
        "notes.txt",
        "tags",
        "Tags.JS",
        "tags.js.map",
    ] {
        let files: &'static [File] = Box::leak(Box::new([File::new(module, b"")]));
        let (blade, header, search) = (
            Blade {
                id: "tags",
                title: "Tags",
                summary: "Labels.",
                module,
            },
            HeaderAction {
                id: "inbox",
                label: "Inbox",
                module,
            },
            SearchProvider {
                id: "names",
                scope: "Resources",
                label: "Names",
                module,
            },
        );
        let views: &'static [ResourceView] = Box::leak(Box::new([ResourceView {
            applies_to: AppliesTo::AllResourceTypes,
            blades: Box::leak(Box::new([blade])),
        }]));
        let searches: &'static [SearchProvider] = Box::leak(Box::new([search]));

        let mut as_blade = other();
        as_blade.resource_views = views;
        as_blade.search = &[];
        as_blade.files = files;
        let mut as_header = other();
        as_header.resource_views = &[];
        as_header.search = &[];
        as_header.header = Some(header);
        as_header.files = files;
        let mut as_search = other();
        as_search.resource_views = &[];
        as_search.search = searches;
        as_search.files = files;

        for extension in [as_blade, as_header, as_search] {
            let error = PortalExtensions::new([("other", extension)]).unwrap_err();
            assert!(
                matches!(error, ExtensionError::NotAScript { ref provider, module: ref name } if provider == "other" && name == module),
                "{module:?}: {error}"
            );
        }
    }
}

#[test]
fn a_file_that_is_not_a_script_is_still_served_as_a_supporting_asset() {
    static FILES: [File; 6] = [
        File::new("inbox.js", b"export function mount() {}"),
        File::new("shared/util.mjs", b"export const x = 1;"),
        File::new("inbox.css", b".inbox {}"),
        File::new("shared/data.json", b"{}"),
        File::new("icon.svg", b"<svg/>"),
        File::new("notes.txt", b"notes"),
    ];
    let mut extension = other();
    extension.resource_views = &[];
    extension.search = &[];
    extension.header = Some(HeaderAction {
        id: "inbox",
        label: "Inbox",
        module: "inbox.js",
    });
    extension.files = &FILES;
    let portal = PortalExtensions::new([("other", extension)]).unwrap();
    for (path, content_type) in [
        ("inbox.js", "text/javascript; charset=utf-8"),
        ("shared/util.mjs", "text/javascript; charset=utf-8"),
        ("inbox.css", "text/css; charset=utf-8"),
        ("shared/data.json", "application/json; charset=utf-8"),
        ("icon.svg", "image/svg+xml"),
        ("notes.txt", "text/plain; charset=utf-8"),
    ] {
        let file = portal
            .file(&format!("other/{path}"))
            .unwrap_or_else(|| panic!("other/{path} is not served"));
        assert_eq!(file.content_type(), content_type, "{path}");
    }
    let module = portal.descriptor()["extensions"][0]["headerAction"]["module"].clone();
    assert_eq!(module, "./extensions/other/inbox.js");
}

#[test]
fn gathering_keeps_the_providers_that_are_valid_and_reports_each_one_that_is_not() {
    let mut broken = other();
    broken.search = &[SearchProvider {
        id: "people",
        scope: "Users",
        label: "Users",
        module: "absent.js",
    }];
    let portal = PortalExtensions::gather([
        ("sample", sample()),
        ("broken", broken),
        ("Bad Name", other()),
        ("other", other()),
    ]);

    assert_eq!(portal.providers().collect::<Vec<_>>(), ["sample", "other"]);
    let refused: Vec<(&str, String)> = portal
        .refused()
        .map(|(provider, error)| (provider, error.to_string()))
        .collect();
    assert_eq!(
        refused,
        [
            (
                "broken",
                "broken: the module \"absent.js\" is not one of its files".to_owned()
            ),
            (
                "Bad Name",
                "the portal extension's provider name \"Bad Name\" must be a lowercase word"
                    .to_owned()
            ),
        ]
    );

    let descriptor = portal.descriptor();
    let listed: Vec<&str> = descriptor["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["provider"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["sample", "other"]);
    assert_eq!(
        descriptor["refused"],
        serde_json::json!([
            { "provider": "broken", "problem": "broken: the module \"absent.js\" is not one of its files" },
            { "provider": "Bad Name", "problem": "the portal extension's provider name \"Bad Name\" must be a lowercase word" },
        ])
    );

    assert!(portal.file("sample/inbox.js").is_some());
    assert!(portal.file("other/access.js").is_some());
    assert!(
        portal.file("broken/access.js").is_none(),
        "a refused provider serves nothing"
    );
    assert!(portal.file("Bad Name/access.js").is_none());
}

#[test]
fn gathering_keeps_the_first_of_two_providers_with_one_name() {
    let portal = PortalExtensions::gather([("sample", sample()), ("sample", other())]);
    let descriptor = portal.descriptor();
    assert_eq!(descriptor["extensions"].as_array().unwrap().len(), 1);
    assert_eq!(descriptor["extensions"][0]["title"], "Sample");
    assert_eq!(descriptor["refused"].as_array().unwrap().len(), 1);
    assert_eq!(descriptor["refused"][0]["provider"], "sample");
    assert_eq!(
        descriptor["refused"][0]["problem"],
        "two providers are named \"sample\""
    );
    assert!(
        portal.file("sample/access.js").is_none(),
        "the refused copy's files are not served"
    );
    assert!(portal.file("sample/inbox.js").is_some());
}

#[test]
fn gathering_providers_that_are_all_valid_refuses_none_and_lists_what_the_portal_reads() {
    let portal = PortalExtensions::gather([("sample", sample()), ("other", other())]);
    assert_eq!(portal.refused().count(), 0);
    let golden: Value = serde_json::from_str(GOLDEN).unwrap();
    assert_eq!(portal.descriptor(), golden);
}

/// A page is one entry in the portal's navigation and the view it opens, so a person who follows
/// the entry must reach a module that runs and a view that explains itself.
#[test]
fn a_page_is_listed_with_its_title_summary_and_module_address() {
    let portal = PortalExtensions::new([("sample", sample())]).unwrap();
    let listed = portal.descriptor();
    assert_eq!(
        listed["extensions"][0]["pages"],
        serde_json::json!([{
            "id": "board",
            "title": "Board",
            "summary": "Every task on the board, in one list, with the controls that filter it.",
            "module": "./extensions/sample/board.js",
        }])
    );
    assert!(portal.file("sample/board.js").is_some());
}

#[test]
fn a_page_that_names_no_script_of_its_own_is_refused() {
    let mut not_a_script = sample();
    not_a_script.pages = &[Page {
        id: "board",
        title: "Board",
        summary: "Every task.",
        module: "board.css",
    }];
    let error = PortalExtensions::new([("sample", not_a_script)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::NotAScript { ref module, .. } if module == "board.css"),
        "{error}"
    );

    let mut missing = sample();
    missing.pages = &[Page {
        id: "board",
        title: "Board",
        summary: "Every task.",
        module: "elsewhere.js",
    }];
    let error = PortalExtensions::new([("sample", missing)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::MissingFile { ref module, .. } if module == "elsewhere.js"),
        "{error}"
    );
}

#[test]
fn a_page_needs_a_title_and_a_summary_so_the_navigation_and_the_view_explain_themselves() {
    for (title, summary, field) in [("", "Every task.", "title"), ("Board", " ", "summary")] {
        let mut extension = sample();
        extension.pages = Box::leak(Box::new([Page {
            id: "board",
            title,
            summary,
            module: "board.js",
        }]));
        let error = PortalExtensions::new([("sample", extension)]).unwrap_err();
        assert!(
            matches!(error, ExtensionError::MissingText { field: refused, .. } if refused == field),
            "{error}"
        );
    }
}

#[test]
fn a_page_id_is_a_lowercase_word_and_is_unique_among_the_providers_pages() {
    let mut bad = sample();
    bad.pages = &[Page {
        id: "Board 1",
        title: "Board",
        summary: "Every task.",
        module: "board.js",
    }];
    let error = PortalExtensions::new([("sample", bad)]).unwrap_err();
    assert!(matches!(error, ExtensionError::InvalidId { .. }), "{error}");

    let mut twice = sample();
    twice.pages = &[
        Page {
            id: "board",
            title: "Board",
            summary: "Every task.",
            module: "board.js",
        },
        Page {
            id: "board",
            title: "Board again",
            summary: "Every task, twice.",
            module: "tags.js",
        },
    ];
    let error = PortalExtensions::new([("sample", twice)]).unwrap_err();
    assert!(
        matches!(error, ExtensionError::DuplicateId { ref id, .. } if id == "board"),
        "{error}"
    );
}

#[test]
fn a_page_may_share_an_id_with_a_tab_or_a_search_provider_because_each_kind_has_its_own_ids() {
    let mut extension = sample();
    extension.pages = &[Page {
        id: "tags",
        title: "Tags",
        summary: "Every label in use.",
        module: "tags.js",
    }];
    PortalExtensions::new([("sample", extension)]).unwrap();
}

#[test]
fn gathering_leaves_out_the_provider_whose_page_is_refused_and_keeps_the_others() {
    let mut broken = sample();
    broken.pages = &[Page {
        id: "board",
        title: "Board",
        summary: "",
        module: "board.js",
    }];
    let portal = PortalExtensions::gather([("sample", broken), ("other", other())]);
    assert_eq!(portal.providers().collect::<Vec<_>>(), ["other"]);
    let descriptor = portal.descriptor();
    assert_eq!(descriptor["refused"][0]["provider"], "sample");
    assert!(
        descriptor["refused"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("summary"),
        "the problem says which field to correct"
    );
    assert!(portal.file("sample/board.js").is_none());
    assert!(portal.file("other/access.js").is_some());
}

static NOT_PLAIN_FILES: [File; 1] = [File::new("../escape.js", b"")];
static REPEATED_FILES: [File; 2] = [File::new("a.js", b""), File::new("a.js", b"")];
static STYLE_FILES: [File; 1] = [File::new("host.css", b"")];

/// Every way a declaration can be refused, with the provider name it is offered under, the
/// declaration, and the refusal `gather` records.
fn every_refusal() -> Vec<(&'static str, PortalExtension, ExtensionError)> {
    let mut refusals = refused_names();
    refusals.extend(refused_declarations());
    refusals.extend(refused_files());
    refusals
}

/// The refusals that come from the name a provider is offered under.
fn refused_names() -> Vec<(&'static str, PortalExtension, ExtensionError)> {
    vec![
        (
            "Bad Name",
            other(),
            ExtensionError::InvalidProvider("Bad Name".into()),
        ),
        (
            "../up",
            other(),
            ExtensionError::InvalidProvider("../up".into()),
        ),
        ("", other(), ExtensionError::InvalidProvider(String::new())),
        (
            "sample",
            other(),
            ExtensionError::DuplicateProvider("sample".into()),
        ),
    ]
}

/// The refusals that come from what a provider declares.
fn refused_declarations() -> Vec<(&'static str, PortalExtension, ExtensionError)> {
    let mut no_title = other();
    no_title.title = "";
    let mut bad_id = other();
    bad_id.header = Some(HeaderAction {
        id: "Not A Word",
        label: "Go",
        module: "access.js",
    });
    let mut repeated_id = other();
    repeated_id.pages = &[
        Page {
            id: "board",
            title: "Board",
            summary: "One.",
            module: "access.js",
        },
        Page {
            id: "board",
            title: "Board again",
            summary: "Two.",
            module: "access.js",
        },
    ];
    let mut no_types = other();
    no_types.resource_views = &[ResourceView {
        applies_to: AppliesTo::Types(&[]),
        blades: &[],
    }];
    let text = |provider: &str, id: &str, field| ExtensionError::MissingText {
        provider: provider.into(),
        id: id.into(),
        field,
    };
    vec![
        ("notitle", no_title, text("notitle", "notitle", "title")),
        (
            "badid",
            bad_id,
            ExtensionError::InvalidId {
                provider: "badid".into(),
                id: "Not A Word".into(),
            },
        ),
        (
            "twice",
            repeated_id,
            ExtensionError::DuplicateId {
                provider: "twice".into(),
                id: "board".into(),
            },
        ),
        (
            "notypes",
            no_types,
            ExtensionError::NoResourceTypes {
                provider: "notypes".into(),
            },
        ),
    ]
}

/// The refusals that come from a provider's files and the modules that name them.
fn refused_files() -> Vec<(&'static str, PortalExtension, ExtensionError)> {
    let mut bad_path = other();
    bad_path.files = &NOT_PLAIN_FILES;
    bad_path.resource_views = &[];
    bad_path.search = &[];
    let mut repeated_path = other();
    repeated_path.files = &REPEATED_FILES;
    repeated_path.resource_views = &[];
    repeated_path.search = &[];
    let mut missing = other();
    missing.header = Some(HeaderAction {
        id: "go",
        label: "Go",
        module: "gone.js",
    });
    let mut style = other();
    style.files = &STYLE_FILES;
    style.resource_views = &[];
    style.search = &[];
    style.header = Some(HeaderAction {
        id: "go",
        label: "Go",
        module: "host.css",
    });
    vec![
        (
            "badpath",
            bad_path,
            ExtensionError::InvalidFilePath {
                provider: "badpath".into(),
                path: "../escape.js".into(),
            },
        ),
        (
            "repeatpath",
            repeated_path,
            ExtensionError::DuplicateFile {
                provider: "repeatpath".into(),
                path: "a.js".into(),
            },
        ),
        (
            "missing",
            missing,
            ExtensionError::MissingFile {
                provider: "missing".into(),
                module: "gone.js".into(),
            },
        ),
        (
            "style",
            style,
            ExtensionError::NotAScript {
                provider: "style".into(),
                module: "host.css".into(),
            },
        ),
    ]
}

#[test]
fn a_refused_declaration_of_any_kind_degrades_the_portal_and_never_stops_it() {
    for (name, broken, expected) in every_refusal() {
        let portal =
            PortalExtensions::gather([("sample", sample()), (name, broken), ("other", other())]);

        assert_eq!(
            portal.providers().collect::<Vec<_>>(),
            ["sample", "other"],
            "{name:?}: the providers around the refused one stay installed"
        );
        let refused: Vec<_> = portal.refused().collect();
        assert_eq!(refused, [(name, &expected)], "{name:?}: one refusal, named");
        assert!(
            portal.file("sample/inbox.js").is_some() && portal.file("other/access.js").is_some(),
            "{name:?}: the neighbors still serve their files"
        );
        if name != "sample" {
            assert!(
                portal.file(&format!("{name}/access.js")).is_none(),
                "{name:?}: a refused provider serves nothing"
            );
        }

        let descriptor = portal.descriptor();
        assert_eq!(descriptor["extensions"].as_array().unwrap().len(), 2);
        assert_eq!(descriptor["refused"][0]["provider"], name);
        assert_eq!(
            descriptor["refused"][0]["problem"],
            expected.to_string().as_str(),
            "{name:?}: the portal is told why"
        );
    }
}

#[test]
fn a_refusal_does_not_depend_on_where_the_provider_is_offered() {
    for (name, broken, expected) in every_refusal() {
        if name == "sample" {
            continue;
        }
        let portal = PortalExtensions::gather([(name, broken), ("sample", sample())]);
        assert_eq!(
            portal.providers().collect::<Vec<_>>(),
            ["sample"],
            "{name:?}"
        );
        assert_eq!(
            portal.refused().collect::<Vec<_>>(),
            [(name, &expected)],
            "{name:?}"
        );
    }
}

#[test]
fn the_strict_constructor_returns_the_first_refusal_of_any_kind() {
    for (name, broken, expected) in every_refusal() {
        let error =
            PortalExtensions::new([("sample", sample()), (name, broken), ("other", other())])
                .unwrap_err();
        assert_eq!(error, expected, "{name:?}");
    }
}
