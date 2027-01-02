//! Check proof inputs and command arguments without installing Verus.

#[path = "support/verus.rs"]
mod pilot;

use pilot::{PINS, SAMPLE, SAMPLE_LIST, SAMPLE_PROOF, SAMPLE_TARGET, SOURCE, Scratch};
use std::fmt::Write as _;

const PROOF: &str = "crates/azure-double-state/verus/Cargo.toml";

#[test]
fn checks_the_opt_in_and_production_target_before_starting_verus() {
    let pilot = Scratch::pilot("inventory");
    for setting in ["", "verify = false"] {
        pilot.rejects(
            PROOF,
            "verify = true",
            setting,
            "package.metadata.verus.verify",
        );
    }
    pilot.rejects(
        "xtask/Cargo.toml",
        "[features]",
        "[package.metadata.verus]\nverify = true\n[features]",
        "xtask/Cargo.toml",
    );
    pilot.rejects(PROOF, "default = [\"verus\"]", "default = []", "default");
    pilot.rejects(PROOF, "../src/lib.rs", "../build.rs", SOURCE);
    pilot.rejects(
        "crates/azure-double-state/Cargo.toml",
        "[dependencies]",
        "[lib]\npath = \"build.rs\"\n[dependencies]",
        SOURCE,
    );
    let missing = pilot
        .command()
        .env_remove("VERUS_Z3_PATH")
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("VERUS_Z3_PATH"));
    let extra = pilot.command().arg("--no-verify").output().unwrap();
    assert_eq!(extra.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&extra.stderr).contains("Usage: cargo xtask verus"));
}

#[test]
fn matches_each_listed_proof_to_its_opt_in_production_source_and_functions() {
    let pair = Scratch::pair("pair-inventory");
    // An opt-in that the list leaves out, and a listed proof that doesn't opt in.
    pair.rejects(PINS, SAMPLE_LIST, "", SAMPLE_PROOF);
    pair.rejects(
        SAMPLE_PROOF,
        "verify = true",
        "verify = false",
        SAMPLE_PROOF,
    );
    // A target in another package, a repeated target, and a root without targets.
    let functions = format!("functions = [\"{SAMPLE_TARGET}\"]");
    pair.rejects(
        PINS,
        &functions,
        "functions = [\"azure_double_state::Precondition::check\"]",
        "azure_double_state::Precondition::check is not in crates/proof-sample/src/lib.rs",
    );
    pair.rejects(
        PINS,
        &functions,
        &format!("functions = [\"{SAMPLE_TARGET}\", \"{SAMPLE_TARGET}\"]"),
        "more than once",
    );
    pair.rejects(PINS, &functions, "functions = []", "functions");
    pair.rejects(
        PINS,
        "production = \"proof-sample\"",
        "production = \"azure-double-state\"",
        SAMPLE,
    );
    pair.rejects(
        PINS,
        "package = \"proof-sample-proof\"",
        "package = \"azure-double-state-proof\"",
        "more than once",
    );
    pair.rejects(PINS, "\n[[proofs]]", "\n[[proof]]", "proofs");
}

#[test]
fn links_a_listed_source_only_through_a_declaration_production_compiles() {
    let pair = Scratch::pair("pair-declarations");
    // A copy that the production crate never compiles can't stand in for its source.
    pair.write("crates/proof-sample/src/copy.rs", &pair.read(SAMPLE));
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof-sample/src/lib.rs", "proof-sample/src/copy.rs"),
    );
    pair.rejects(
        SAMPLE_PROOF,
        "../src/lib.rs",
        "../src/copy.rs",
        "crates/proof-sample/src/copy.rs is not a module of proof-sample",
    );
    // A declaration that only a test build compiles doesn't link the copy, however it's written.
    let library = pair.read(SAMPLE);
    for test_only in [
        "#[cfg(test)]\n/// Only tests compile this.\nmod copy;\n",
        "#[cfg(\n    test\n)]\nmod copy;\n",
        "#[cfg(test)]\nmod tests {\n    mod copy;\n}\n",
        "#[cfg(all(test))]\nmod copy;\n",
        "/* mod copy; */\n",
    ] {
        pair.write(SAMPLE, &format!("{library}\n{test_only}"));
        pair.rejects(
            SAMPLE_PROOF,
            "../src/lib.rs",
            "../src/copy.rs",
            "crates/proof-sample/src/copy.rs is not a module of proof-sample",
        );
    }
    // A condition that a production build's configuration doesn't settle fails the check, naming
    // the declaration.
    pair.write(
        SAMPLE,
        &format!("{library}\n#[cfg(feature = \"copy\")]\nmod copy;\n"),
    );
    let line = library.lines().count() + 3;
    pair.rejects(
        SAMPLE_PROOF,
        "../src/lib.rs",
        "../src/copy.rs",
        &format!(
            "crates/proof-sample/src/lib.rs:{line}: mod copy; is behind cfg(feature = \"copy\")"
        ),
    );
    // Declaring the module links the copy to the production crate, under the module's path,
    // whether no condition or a condition that holds outside tests stands before it, and an
    // attribute whose text merely mentions a path doesn't hide the declaration.
    for production in [
        "#[doc(alias = \"xpath\")]\nmod copy;\n",
        "#[cfg(not(test))]\nmod copy;\n",
    ] {
        pair.write(SAMPLE, &format!("{library}\n{production}"));
        pair.rejects(
            SAMPLE_PROOF,
            "../src/lib.rs",
            "../src/copy.rs",
            "proof_sample::larger is not in crates/proof-sample/src/copy.rs",
        );
    }
    pair.write(
        SAMPLE,
        &format!("{library}\n#[doc(alias = \"xpath\")]\nmod copy;\n"),
    );
    pair.write(
        SAMPLE_PROOF,
        &pair
            .read(SAMPLE_PROOF)
            .replace("../src/lib.rs", "../src/copy.rs"),
    );
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace(SAMPLE_TARGET, "proof_sample::copy::larger"),
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

/// A pair whose pins list a copy of the sample's source, with the sample's library text.
fn listing_a_copy(name: &str) -> (Scratch, String) {
    let pair = Scratch::pair(name);
    pair.write("crates/proof-sample/src/copy.rs", &pair.read(SAMPLE));
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof-sample/src/lib.rs", "proof-sample/src/copy.rs"),
    );
    let library = pair.read(SAMPLE);
    (pair, library)
}

#[test]
fn a_cfg_attr_that_adds_a_false_condition_keeps_a_declaration_out_of_production() {
    let (pair, library) = listing_a_copy("pair-cfg-attr-test");
    pair.write(
        SAMPLE,
        &format!("{library}\n#[cfg_attr(not(test), cfg(test))]\nmod copy;\n"),
    );
    pair.rejects(
        SAMPLE_PROOF,
        "../src/lib.rs",
        "../src/copy.rs",
        "crates/proof-sample/src/copy.rs is not a module of proof-sample",
    );
}

#[test]
fn a_cfg_attr_whose_condition_is_unsettled_names_the_declaration() {
    let (pair, library) = listing_a_copy("pair-cfg-attr-unsettled");
    pair.write(
        SAMPLE,
        &format!("{library}\n#[cfg_attr(feature = \"copy\", cfg(test))]\nmod copy;\n"),
    );
    let line = library.lines().count() + 3;
    pair.rejects(
        SAMPLE_PROOF,
        "../src/lib.rs",
        "../src/copy.rs",
        &format!(
            "crates/proof-sample/src/lib.rs:{line}: mod copy; is behind cfg_attr(feature = \"copy\", cfg(test))"
        ),
    );
}

/// Lists `source`, a copy of the sample's library, as the proof source under `module` and runs
/// the input check. The check has passed once it asks for the solver.
fn check_copy(pair: &Scratch, library: &str, source: &str, module: &str) -> String {
    pair.write(&format!("crates/proof-sample/{source}"), library);
    pair.write(
        SAMPLE_PROOF,
        &pair
            .read(SAMPLE_PROOF)
            .replace("../src/lib.rs", &format!("../{source}")),
    );
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof-sample/src/lib.rs", &format!("proof-sample/{source}"))
            .replace(SAMPLE_TARGET, &format!("proof_sample::{module}::larger")),
    );
    let output = pair
        .command()
        .env_remove("VERUS_Z3_PATH")
        .output()
        .expect("xtask starts");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn follows_the_folder_that_an_inline_module_path_selects() {
    // Each case declares `copy` in an inline module, in the library or in a module file of it.
    for (name, declaring, text, selected, unselected, module) in [
        (
            "outer",
            "src/lib.rs",
            "#[path = \"other\"]\nmod outer {\n    mod copy;\n}\n",
            "src/other/copy.rs",
            "src/outer/copy.rs",
            "outer::copy",
        ),
        (
            "inner-attribute",
            "src/lib.rs",
            "mod outer {\n    #![path = \"other\"]\n    mod copy;\n}\n",
            "src/other/copy.rs",
            "src/outer/copy.rs",
            "outer::copy",
        ),
        // The outermost path starts at the declaring file's folder, not at `src/declaring`.
        (
            "module-file",
            "src/declaring.rs",
            "#[path = \"other\"]\nmod outer {\n    mod copy;\n}\n",
            "src/other/copy.rs",
            "src/declaring/other/copy.rs",
            "declaring::outer::copy",
        ),
        // A nested path starts at the folder of the inline module around it.
        (
            "nested",
            "src/declaring.rs",
            "mod outer {\n    #[path = \"../other\"]\n    mod inner {\n        mod copy;\n    }\n}\n",
            "src/declaring/other/copy.rs",
            "src/declaring/outer/inner/copy.rs",
            "declaring::outer::inner::copy",
        ),
    ] {
        for (source, accepted) in [(unselected, false), (selected, true)] {
            let pair = Scratch::pair(&format!("inline-path-{name}-{accepted}"));
            let library = pair.read(SAMPLE);
            if declaring == "src/lib.rs" {
                pair.write(SAMPLE, &format!("{library}\n{text}"));
            } else {
                pair.write(SAMPLE, &format!("{library}\nmod declaring;\n"));
                pair.write(&format!("crates/proof-sample/{declaring}"), text);
            }
            let stderr = check_copy(&pair, &library, source, module);
            let expected = if accepted {
                "VERUS_Z3_PATH".to_owned()
            } else {
                format!("crates/proof-sample/{source} is not a module of proof-sample")
            };
            assert!(stderr.contains(&expected), "{name}: {stderr}");
        }
    }
}

#[test]
fn reports_an_inline_module_path_that_it_cannot_settle() {
    let conditional = "is behind cfg_attr(feature = \"copy\", path = \"other\")";
    let unreadable = "can't tell which folder holds mod copy;";
    for (name, attribute, source, expected) in [
        // The check doesn't decode escapes, so it can't tell what this names.
        (
            "escaped",
            "path = \"oth\\x65r\"",
            "src/outer/copy.rs",
            unreadable,
        ),
        (
            "absolute",
            "path = \"/other\"",
            "src/outer/copy.rs",
            unreadable,
        ),
        (
            "two-paths",
            "path = \"outer\"] #[path = \"other\"",
            "src/outer/copy.rs",
            unreadable,
        ),
        (
            "conditional-default",
            "cfg_attr(feature = \"copy\", path = \"other\")",
            "src/outer/copy.rs",
            conditional,
        ),
        (
            "conditional-named",
            "cfg_attr(feature = \"copy\", path = \"other\")",
            "src/other/copy.rs",
            conditional,
        ),
    ] {
        let pair = Scratch::pair(&format!("inline-path-{name}"));
        let library = pair.read(SAMPLE);
        pair.write(
            SAMPLE,
            &format!("{library}\n#[{attribute}]\nmod outer {{\n    mod copy;\n}}\n"),
        );
        let stderr = check_copy(&pair, &library, source, "outer::copy");
        let line = library.lines().count() + 4;
        assert!(
            stderr.contains(&format!("crates/proof-sample/src/lib.rs:{line}: ")),
            "{name}: {stderr}"
        );
        assert!(stderr.contains(expected), "{name}: {stderr}");
    }
}

/// The declaration that only some builds compile reaches the source through a module file in
/// another folder, so the check can't settle it either.
#[test]
fn reports_an_unsettled_declaration_that_reaches_the_source_through_another_folder() {
    let pair = Scratch::pair("unsettled-hop");
    let library = pair.read(SAMPLE);
    pair.write(
        SAMPLE,
        &format!("{library}\n#[cfg(feature = \"copy\")]\nmod hop;\n"),
    );
    pair.write(
        "crates/proof-sample/src/hop.rs",
        "#[path = \"other\"]\nmod outer {\n    mod copy;\n}\n",
    );
    let stderr = check_copy(&pair, &library, "src/other/copy.rs", "hop::outer::copy");
    let line = library.lines().count() + 3;
    let expected = format!(
        "crates/proof-sample/src/lib.rs:{line}: mod hop; is behind cfg(feature = \"copy\")"
    );
    assert!(stderr.contains(&expected), "{stderr}");
}

/// Preparation reads the listed manifests one per line, so the pins can't give a manifest path a
/// line break. The listing and the check both refuse one and name its proof.
fn rejects_a_manifest_path_with_a_line_break(name: &str, args: &[&str]) {
    let pilot = Scratch::pilot(name);
    let pins = pilot.read(PINS);
    let entry = SAMPLE_LIST.replace("proof-sample/verus", "proof-sample\\nverus");
    pilot.write(PINS, &format!("{pins}{entry}"));
    let output = pilot.command().args(args).output().expect("xtask starts");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("proof-sample-proof")
            && stderr.contains("manifest paths can't contain line breaks"),
        "{stderr}"
    );
}

#[test]
fn the_manifest_listing_rejects_a_manifest_path_with_a_line_break() {
    rejects_a_manifest_path_with_a_line_break("listing-line-break", &["--list-manifests"]);
}

#[test]
fn the_check_rejects_a_manifest_path_with_a_line_break() {
    rejects_a_manifest_path_with_a_line_break("check-line-break", &[]);
}

#[test]
fn links_a_source_that_only_a_production_binary_compiles() {
    let pair = Scratch::pair("binary-inventory");
    pair.write("crates/proof-sample/src/copy.rs", &pair.read(SAMPLE));
    pair.write(
        "crates/proof-sample/src/main.rs",
        "//! Runs the sample.\n\nmod copy;\n\nfn main() {}\n",
    );
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof-sample/src/lib.rs", "proof-sample/src/copy.rs")
            .replace(SAMPLE_TARGET, "proof_sample::copy::larger"),
    );
    pair.write(
        SAMPLE_PROOF,
        &pair
            .read(SAMPLE_PROOF)
            .replace("../src/lib.rs", "../src/copy.rs"),
    );
    // The package's binary takes the package's name and declares the copy.
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");

    // A binary with its own name compiles the copy under that name.
    let manifest = "crates/proof-sample/Cargo.toml";
    pair.write(
        manifest,
        &format!(
            "{}\n[[bin]]\nname = \"sample-tool\"\npath = \"src/main.rs\"\n",
            pair.read(manifest)
        ),
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("proof_sample::copy::larger is not in crates/proof-sample/src/copy.rs"),
        "{stderr}"
    );
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof_sample::copy::larger", "sample_tool::copy::larger"),
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

/// A pair whose listed source is a copy that only the binary `sample-tool` declares. The
/// binary's required features are `required`, a TOML array.
fn listing_a_tool_copy(name: &str, required: &str) -> Scratch {
    let pair = Scratch::pair(name);
    pair.write("crates/proof-sample/src/copy.rs", &pair.read(SAMPLE));
    pair.write(
        "crates/proof-sample/src/main.rs",
        "//! Runs the sample.\n\nmod copy;\n\nfn main() {}\n",
    );
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("proof-sample/src/lib.rs", "proof-sample/src/copy.rs")
            .replace(SAMPLE_TARGET, "sample_tool::copy::larger"),
    );
    pair.write(
        SAMPLE_PROOF,
        &pair
            .read(SAMPLE_PROOF)
            .replace("../src/lib.rs", "../src/copy.rs"),
    );
    let manifest = "crates/proof-sample/Cargo.toml";
    pair.write(
        manifest,
        &format!(
            "{}\n[[bin]]\nname = \"sample-tool\"\npath = \"src/main.rs\"\nrequired-features = {required}\n",
            pair.read(manifest)
        ),
    );
    pair
}

#[test]
fn a_binary_that_a_default_build_skips_is_not_production() {
    let pair = listing_a_tool_copy("binary-required-features", "[\"tool\"]");
    // Cargo lists the binary, but a default build skips it: no default feature enables `tool`.
    let manifest = "crates/proof-sample/Cargo.toml";
    let features = "[features]\ntool = []\n";
    pair.write(manifest, &format!("{}\n{features}", pair.read(manifest)));
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(
            "crates/proof-sample/src/copy.rs is a module of proof-sample only through binary sample-tool, whose required-features [\"tool\"] a default build doesn't enable"
        ),
        "{stderr}"
    );

    // A default feature that enables `tool` through another feature makes it a production binary.
    pair.write(
        manifest,
        &pair.read(manifest).replace(
            features,
            "[features]\ndefault = [\"all\"]\nall = [\"tool\"]\ntool = []\n",
        ),
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

#[test]
fn a_binary_requiring_what_a_default_dependency_entry_enables_is_production() {
    let pair = listing_a_tool_copy("binary-dependency-features", "[\"support\"]");
    pair.write(
        "crates/proof-sample/support/Cargo.toml",
        "[package]\nname = \"support\"\nversion = \"0.1.0\"\nedition.workspace = true\n\
         license.workspace = true\npublish.workspace = true\n\n[features]\nextra = []\n",
    );
    pair.write("crates/proof-sample/support/src/lib.rs", "//! Support.\n");
    pair.write(
        "Cargo.lock",
        &format!(
            "{}\n[[package]]\nname = \"support\"\nversion = \"0.1.0\"\n",
            pair.read("Cargo.lock").replace(
                "name = \"proof-sample\"\nversion = \"0.1.0\"\n",
                "name = \"proof-sample\"\nversion = \"0.1.0\"\ndependencies = [\n \"support\",\n]\n",
            )
        ),
    );
    let manifest = "crates/proof-sample/Cargo.toml";
    let base = pair.read(manifest);
    let dependency = "[dependencies]\nsupport = { path = \"support\", optional = true }\n\
                      [features]\n";
    let renamed = "[dependencies]\nalias = { package = \"support\", path = \"support\", optional = true }\n\
                   [features]\n";
    for (required, added) in [
        (
            "support",
            format!("{dependency}default = [\"support/extra\"]\n"),
        ),
        (
            "support/extra",
            format!("{dependency}default = [\"support/extra\"]\n"),
        ),
        (
            "alias/extra",
            format!("{renamed}default = [\"alias/extra\"]\n"),
        ),
    ] {
        pair.write(
            manifest,
            &format!(
                "{}\n{added}",
                base.replace("[\"support\"]", &format!("[\"{required}\"]"))
            ),
        );
        let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("VERUS_Z3_PATH"), "{required}: {stderr}");
    }
    // A default build has the dependency without the feature that only its tests turn on.
    pair.write(
        manifest,
        &format!(
            "{}\n{dependency}default = [\"dep:support\"]\n\
             [dev-dependencies]\nsupport = {{ path = \"support\", features = [\"extra\"] }}\n",
            base.replace("[\"support\"]", "[\"support/extra\"]")
        ),
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("whose required-features [\"support/extra\"]"),
        "{stderr}"
    );
}

/// A pair whose sample depends on two versions of the package `support`, each with the feature
/// `extra`, and whose binary `sample-tool` requires `required`. `dependencies` is the rest of the
/// sample's manifest.
fn aliasing_two_supports(name: &str, required: &str, dependencies: &str) -> Scratch {
    let pair = listing_a_tool_copy(name, &format!("[\"{required}\"]"));
    write_support(&pair, "crates/proof-sample/support", "0.1.0");
    write_support(&pair, "crates/proof-sample/support-next", "0.2.0");
    // Cargo takes a path dependency inside the workspace as a member, and two members can't
    // share a name.
    pair.write(
        "Cargo.toml",
        &pair.read("Cargo.toml").replacen(
            "exclude = [",
            "exclude = [\"crates/proof-sample/support-next\", ",
            1,
        ),
    );
    lock_supports(&pair, &["0.1.0", "0.2.0"], "");
    add_to_sample_manifest(&pair, dependencies);
    pair
}

/// Writes a package `support` with the feature `extra` to `folder`.
fn write_support(pair: &Scratch, folder: &str, version: &str) {
    pair.write(
        &format!("{folder}/Cargo.toml"),
        &format!(
            "[package]\nname = \"support\"\nversion = \"{version}\"\nedition = \"2024\"\n\
             license = \"MIT\"\npublish = false\n\n[features]\nextra = []\n"
        ),
    );
    pair.write(&format!("{folder}/src/lib.rs"), "//! Support.\n");
}

/// Locks each of `versions` of `support` as a dependency of the sample. `origin` is what each
/// lockfile entry says after its version.
fn lock_supports(pair: &Scratch, versions: &[&str], origin: &str) {
    let mut dependencies = String::new();
    let mut packages = String::new();
    for version in versions {
        let version_if_ambiguous = if versions.len() > 1 {
            format!(" {version}")
        } else {
            String::new()
        };
        writeln!(dependencies, " \"support{version_if_ambiguous}\",").expect("write to a string");
        write!(
            packages,
            "\n[[package]]\nname = \"support\"\nversion = \"{version}\"\n{origin}"
        )
        .expect("write to a string");
    }
    let lock = pair.read("Cargo.lock").replace(
        "name = \"proof-sample\"\nversion = \"0.1.0\"\n",
        &format!(
            "name = \"proof-sample\"\nversion = \"0.1.0\"\ndependencies = [\n{dependencies}]\n"
        ),
    );
    pair.write("Cargo.lock", &format!("{lock}{packages}"));
}

fn add_to_sample_manifest(pair: &Scratch, text: &str) {
    let manifest = "crates/proof-sample/Cargo.toml";
    pair.write(manifest, &format!("{}\n{text}", pair.read(manifest)));
}

#[test]
fn a_required_dependency_feature_is_read_from_the_version_its_alias_names() {
    let pair = aliasing_two_supports(
        "binary-two-versions",
        "primary-support/extra",
        "[dependencies]\n\
         primary-support = { package = \"support\", path = \"support\" }\n\
         secondary = { package = \"support\", path = \"support-next\" }\n\
         [features]\ndefault = [\"primary-support/extra\"]\n",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

#[test]
fn an_inactive_alias_does_not_borrow_another_versions_features() {
    let pair = aliasing_two_supports(
        "binary-inactive-alias",
        "secondary/extra",
        "[dependencies]\n\
         primary = { package = \"support\", path = \"support\" }\n\
         secondary = { package = \"support\", path = \"support-next\", optional = true }\n\
         [features]\ndefault = [\"primary/extra\"]\n",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("whose required-features [\"secondary/extra\"] a default build"),
        "{stderr}"
    );
}

/// `aliasing_two_supports` with an active `support` whose library is named `secondary`, which is
/// also the inactive alias of the other version.
fn naming_a_library_like_an_alias(name: &str, required: &str) -> Scratch {
    let pair = aliasing_two_supports(
        name,
        required,
        "[dependencies]\n\
         support = { path = \"support\" }\n\
         secondary = { package = \"support\", path = \"support-next\", optional = true }\n\
         [features]\ndefault = [\"support/extra\"]\n",
    );
    name_library_secondary(&pair, "crates/proof-sample/support/Cargo.toml");
    pair
}

fn name_library_secondary(pair: &Scratch, manifest: &str) {
    pair.write(
        manifest,
        &format!("{}\n[lib]\nname = \"secondary\"\n", pair.read(manifest)),
    );
}

#[test]
fn a_dependency_is_named_by_its_package_when_its_library_has_another_name() {
    let pair = naming_a_library_like_an_alias("binary-renamed-library", "support/extra");
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

#[test]
fn a_library_name_is_not_an_alias() {
    let pair = naming_a_library_like_an_alias("binary-library-like-alias", "secondary/extra");
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("whose required-features [\"secondary/extra\"] a default build"),
        "{stderr}"
    );
}

/// Like `naming_a_library_like_an_alias`, with both versions of `support` from a registry. A
/// folder stands in for the registry, so Cargo reads it offline.
fn naming_a_registry_library_like_an_alias(name: &str, required: &str) -> Scratch {
    let pair = listing_a_tool_copy(name, &format!("[\"{required}\"]"));
    let checksum = "0".repeat(64);
    for version in ["0.1.0", "0.2.0"] {
        let folder = format!("registry/support-{version}");
        write_support(&pair, &folder, version);
        pair.write(
            &format!("{folder}/.cargo-checksum.json"),
            &format!("{{\"files\":{{}},\"package\":\"{checksum}\"}}"),
        );
    }
    name_library_secondary(&pair, "registry/support-0.1.0/Cargo.toml");
    pair.write(
        ".cargo/config.toml",
        &format!(
            "{}\n[registries.fixture]\nindex = \"sparse+https://fixture.invalid/\"\n\n\
             [source.fixture-index]\nregistry = \"sparse+https://fixture.invalid/\"\n\
             replace-with = \"fixture-folder\"\n\n\
             [source.fixture-folder]\ndirectory = \"registry\"\n",
            pair.read(".cargo/config.toml")
        ),
    );
    lock_supports(
        &pair,
        &["0.1.0", "0.2.0"],
        &format!("source = \"sparse+https://fixture.invalid/\"\nchecksum = \"{checksum}\"\n"),
    );
    add_to_sample_manifest(
        &pair,
        "[dependencies]\n\
         support = { version = \"=0.1.0\", registry = \"fixture\" }\n\
         secondary = { package = \"support\", version = \"=0.2.0\", registry = \"fixture\", optional = true }\n\
         [features]\ndefault = [\"support/extra\"]\n",
    );
    pair
}

#[test]
fn a_registry_dependency_is_found_when_its_library_has_another_name() {
    let pair = naming_a_registry_library_like_an_alias("binary-registry-library", "support/extra");
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

#[test]
fn an_inactive_registry_alias_does_not_borrow_another_versions_features() {
    let pair = naming_a_registry_library_like_an_alias("binary-registry-alias", "secondary/extra");
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("whose required-features [\"secondary/extra\"] a default build"),
        "{stderr}"
    );
}

/// A pair whose sample depends on `support` 0.1.0 from crates.io, which `[patch]` replaces with a
/// local package, and whose binary `sample-tool` requires `required`. `dependencies` is the rest
/// of the sample's manifest.
fn patching_support(name: &str, required: &str, dependencies: &str) -> Scratch {
    let pair = listing_a_tool_copy(name, &format!("[\"{required}\"]"));
    write_support(&pair, "crates/proof-sample/support", "0.1.0");
    pair.write(
        "Cargo.toml",
        &format!(
            "{}\n[patch.crates-io]\nsupport = {{ path = \"crates/proof-sample/support\" }}\n",
            pair.read("Cargo.toml")
        ),
    );
    lock_supports(&pair, &["0.1.0"], "");
    add_to_sample_manifest(&pair, dependencies);
    pair
}

#[test]
fn a_patched_dependency_is_read_from_the_package_that_replaces_it() {
    let pair = patching_support(
        "binary-patched-dependency",
        "support/extra",
        "[dependencies]\nsupport = \"=0.1.0\"\n[features]\ndefault = [\"support/extra\"]\n",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

/// Asserts that the check stops because it can't tell whether `support` or `secondary` is the
/// declaration that a default build enables.
fn assert_ambiguous(pair: &Scratch, required: &str) {
    let output = pair
        .command()
        .env_remove("VERUS_Z3_PATH")
        .output()
        .expect("run the check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!(
            "binary sample-tool requires \"{required}\": the declarations `secondary` and \
             `support` share one resolved dependency, so the check can't tell which one a \
             default build enables"
        )),
        "{stderr}"
    );
}

/// `patching_support` with a library named `secondary`, which is also the alias of a second
/// declaration of the same version. `support` is the first declaration's options.
fn patching_support_twice(name: &str, required: &str, support: &str, default: &str) -> Scratch {
    let pair = patching_support(
        name,
        required,
        &format!(
            "[dependencies]\n\
             support = {{ version = \"=0.1.0\"{support} }}\n\
             secondary = {{ package = \"support\", version = \"=0.1.0\", optional = true }}\n\
             [features]\ndefault = [{default}]\n"
        ),
    );
    name_library_secondary(&pair, "crates/proof-sample/support/Cargo.toml");
    pair
}

#[test]
fn an_inactive_alias_of_a_patched_dependency_is_not_counted() {
    let pair = patching_support_twice(
        "binary-patched-alias",
        "secondary/extra",
        "",
        "\"support/extra\"",
    );
    assert_ambiguous(&pair, "secondary/extra");
}

#[test]
fn a_non_optional_dependency_is_read_though_an_optional_alias_shares_it() {
    let pair = patching_support_twice(
        "binary-patched-shared",
        "support/extra",
        "",
        "\"support/extra\"",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

#[test]
fn a_dependency_for_an_inactive_target_does_not_borrow_an_aliass_features() {
    let pair = patching_support(
        "binary-patched-inactive-target",
        "support/extra",
        "[dependencies]\n\
         secondary = { package = \"support\", version = \"=0.1.0\", optional = true }\n\
         [target.'cfg(any())'.dependencies]\nsupport = \"=0.1.0\"\n\
         [features]\ndefault = [\"secondary/extra\"]\n",
    );
    name_library_secondary(&pair, "crates/proof-sample/support/Cargo.toml");
    assert_ambiguous(&pair, "support/extra");
}

#[test]
fn a_binary_with_ambiguous_features_does_not_rule_out_the_library() {
    let pair = patching_support_twice(
        "binary-patched-alias-library",
        "secondary/extra",
        "",
        "\"support/extra\"",
    );
    pair.write(SAMPLE, "//! The sample library.\n\nmod copy;\n");
    pair.write(
        PINS,
        &pair
            .read(PINS)
            .replace("sample_tool::copy::larger", "proof_sample::copy::larger"),
    );
    let manifest = "crates/proof-sample/Cargo.toml";
    let base = pair.read(manifest);
    for required in [r#"["secondary/extra"]"#, r#"["tool", "secondary/extra"]"#] {
        pair.write(
            manifest,
            &format!(
                "{}tool = []\n",
                base.replace(r#"["secondary/extra"]"#, required)
            ),
        );
        let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
    }
}

#[test]
fn a_disabled_requirement_takes_precedence_over_an_ambiguous_one() {
    let pair = patching_support_twice(
        "binary-patched-alias-disabled",
        "secondary/extra",
        "",
        "\"support/extra\"",
    );
    let manifest = "crates/proof-sample/Cargo.toml";
    let base = pair.read(manifest);
    for required in [
        r#"["secondary/extra", "tool"]"#,
        r#"["tool", "secondary/extra"]"#,
    ] {
        pair.write(
            manifest,
            &format!(
                "{}tool = []\n",
                base.replace(r#"["secondary/extra"]"#, required)
            ),
        );
        let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains(&format!(
                "only through binary sample-tool, whose required-features {required} a default build doesn't enable"
            )),
            "{stderr}"
        );
    }
}

#[test]
fn two_optional_declarations_of_a_patched_dependency_are_ambiguous() {
    let pair = patching_support_twice(
        "binary-patched-optional",
        "support/extra",
        ", optional = true",
        "\"dep:support\", \"support/extra\"",
    );
    assert_ambiguous(&pair, "support/extra");
}

#[test]
fn an_inactive_alias_of_the_same_path_is_not_counted() {
    let pair = listing_a_tool_copy("binary-same-path-alias", "[\"secondary/extra\"]");
    write_support(&pair, "crates/proof-sample/support", "0.1.0");
    name_library_secondary(&pair, "crates/proof-sample/support/Cargo.toml");
    lock_supports(&pair, &["0.1.0"], "");
    add_to_sample_manifest(
        &pair,
        "[dependencies]\nsupport = { path = \"support\" }\n\
         secondary = { package = \"support\", path = \"support\", optional = true }\n\
         [features]\ndefault = [\"support/extra\"]\n",
    );
    assert_ambiguous(&pair, "secondary/extra");
}

#[test]
fn a_normal_and_build_dependency_of_one_name_is_not_ambiguous() {
    let pair = patching_support(
        "binary-normal-and-build",
        "support/extra",
        "[dependencies]\nsupport = \"=0.1.0\"\n[build-dependencies]\nsupport = \"=0.1.0\"\n\
         [features]\ndefault = [\"support/extra\"]\n",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

fn listing_a_tool_with_support_roles(name: &str, dependencies: &str) -> Scratch {
    let pair = listing_a_tool_copy(name, r#"["support/extra"]"#);
    write_support(&pair, "crates/proof-sample/support", "0.1.0");
    lock_supports(&pair, &["0.1.0"], "");
    add_to_sample_manifest(&pair, dependencies);
    pair.write("crates/proof-sample/build.rs", "fn main() {}\n");
    pair
}

fn assert_support_role_features(pair: &Scratch, normal: (&str, bool), build: (&str, bool)) {
    let mut both = [normal, build];
    both.sort_unstable();
    for (edges, expected) in [
        ("normal,build", both.as_slice()),
        ("normal", std::slice::from_ref(&normal)),
        ("build", std::slice::from_ref(&build)),
    ] {
        let output = std::process::Command::new(env!("CARGO"))
            .current_dir(pair)
            .args([
                "tree",
                "--locked",
                "--offline",
                "--manifest-path",
                "Cargo.toml",
                "--package",
                "proof-sample",
                "--edges",
                edges,
                "--depth=1",
                "--prefix=depth",
                "--no-dedupe",
                "--format=|{p}|{f}",
            ])
            .output()
            .expect("run Cargo tree");
        let tree = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{edges}:\n{tree}{stderr}");
        let mut rows: Vec<_> = tree
            .lines()
            .filter_map(|line| line.strip_prefix("1|"))
            .map(|row| {
                let (package, features) = row
                    .rsplit_once('|')
                    .unwrap_or_else(|| panic!("missing feature column for {edges}:\n{tree}"));
                let (release, _) = package
                    .split_once(" (")
                    .unwrap_or_else(|| panic!("missing package path for {edges}:\n{tree}"));
                (
                    release,
                    features.split(',').any(|feature| feature == "extra"),
                )
            })
            .collect();
        rows.sort_unstable();
        assert_eq!(rows.as_slice(), expected, "{edges}:\n{tree}{stderr}");
    }
}

fn assert_role_binary_is_production(pair: &Scratch, production: bool) {
    let output = pair
        .command()
        .env("CARGO", env!("CARGO"))
        .env_remove("VERUS_Z3_PATH")
        .output()
        .expect("run the check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    if production {
        assert!(stderr.contains("set VERUS_Z3_PATH"), "{stderr}");
        assert!(!stderr.contains("only through binary"), "{stderr}");
    } else {
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains(
                "crates/proof-sample/src/copy.rs is a module of proof-sample only through binary \
                 sample-tool, whose required-features [\"support/extra\"] a default build doesn't enable"
            ),
            "{stderr}"
        );
        assert!(
            !stderr.contains("share one resolved dependency"),
            "{stderr}"
        );
    }
}

#[test]
fn a_feature_only_the_normal_role_enables_is_production() {
    let pair = listing_a_tool_with_support_roles(
        "binary-normal-role-extra",
        "[dependencies]\nsupport = { path = \"support\", features = [\"extra\"] }\n\
         [build-dependencies]\nsupport = { path = \"support\" }\n",
    );
    assert_support_role_features(&pair, ("support v0.1.0", true), ("support v0.1.0", false));
    assert_role_binary_is_production(&pair, true);
}

#[test]
fn a_feature_only_the_build_role_enables_is_production() {
    let pair = listing_a_tool_with_support_roles(
        "binary-build-role-extra",
        "[dependencies]\nsupport = { path = \"support\" }\n\
         [build-dependencies]\nsupport = { path = \"support\", features = [\"extra\"] }\n",
    );
    assert_support_role_features(&pair, ("support v0.1.0", false), ("support v0.1.0", true));
    assert_role_binary_is_production(&pair, true);
}

#[test]
fn a_feature_neither_role_enables_is_not_production() {
    let pair = listing_a_tool_with_support_roles(
        "binary-neither-role-extra",
        "[dependencies]\nsupport = { path = \"support\" }\n\
         [build-dependencies]\nsupport = { path = \"support\" }\n",
    );
    assert_support_role_features(&pair, ("support v0.1.0", false), ("support v0.1.0", false));
    assert_role_binary_is_production(&pair, false);
}

#[test]
fn a_build_role_alias_of_the_same_package_does_not_lend_its_features() {
    let pair = listing_a_tool_with_support_roles(
        "binary-build-role-alias",
        "[dependencies]\nsupport = { path = \"support\" }\n\
         [build-dependencies]\n\
         secondary = { package = \"support\", path = \"support\", features = [\"extra\"] }\n",
    );
    assert_support_role_features(&pair, ("support v0.1.0", false), ("support v0.1.0", true));
    let output = pair
        .command()
        .env("CARGO", env!("CARGO"))
        .env_remove("VERUS_Z3_PATH")
        .output()
        .expect("run the check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("multiple times with different names"),
        "{stderr}"
    );
    assert!(!stderr.contains("set VERUS_Z3_PATH"), "{stderr}");
    assert!(!stderr.contains("only through binary"), "{stderr}");
}

#[test]
fn a_build_role_alias_of_another_version_does_not_lend_its_features() {
    let pair = aliasing_two_supports(
        "binary-build-role-alias-other-version",
        "support/extra",
        "[dependencies]\nsupport = { path = \"support\" }\n\
         [build-dependencies]\n\
         secondary = { package = \"support\", path = \"support-next\", features = [\"extra\"] }\n",
    );
    pair.write("crates/proof-sample/build.rs", "fn main() {}\n");
    assert_support_role_features(&pair, ("support v0.1.0", false), ("support v0.2.0", true));
    assert_role_binary_is_production(&pair, false);
}

#[test]
fn a_pre_release_dependency_without_a_version_requirement_is_found() {
    let pair = listing_a_tool_copy("binary-pre-release", "[\"support/extra\"]");
    write_support(&pair, "crates/proof-sample/support", "0.1.0-alpha");
    lock_supports(&pair, &["0.1.0-alpha"], "");
    add_to_sample_manifest(
        &pair,
        "[dependencies]\nsupport = { path = \"support\" }\n\
         [features]\ndefault = [\"support/extra\"]\n",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("VERUS_Z3_PATH"), "{stderr}");
}

#[test]
fn a_skipped_binary_that_cannot_be_followed_does_not_count_as_reaching_the_source() {
    let pair = listing_a_tool_copy("binary-lookup-error", "[\"tool\"]");
    let manifest = "crates/proof-sample/Cargo.toml";
    pair.write(
        manifest,
        &format!("{}\n[features]\ntool = []\n", pair.read(manifest)),
    );
    pair.write(
        "crates/proof-sample/src/main.rs",
        "//! Runs the sample.\n\n#[cfg(feature = \"tool\")]\nmod copy;\n\nfn main() {}\n",
    );
    let output = pair.command().env_remove("VERUS_Z3_PATH").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("only through binary"), "{stderr}");
    assert!(
        stderr.contains("couldn't follow binary sample-tool")
            && stderr.contains("mod copy; is behind cfg(feature = \"tool\")"),
        "{stderr}"
    );
}

#[test]
fn a_normal_dependency_does_not_borrow_features_from_the_same_version_at_another_git_source() {
    use std::process::Command;

    let fixture = Scratch::new("xtask-verus", "git-sources");
    fixture.write(
        "gitconfig",
        "[user]\nname = Test\nemail = test@example.invalid\n",
    );
    let workspace = Scratch(fixture.path("workspace"));
    write_git_source_workspace(&workspace);
    git_source_git(
        &fixture,
        workspace.as_ref(),
        &["init", "--quiet", "--template="],
    );

    let (support_url, support_rev) = commit_git_support(&fixture, "primary");
    let (secondary_url, secondary_rev) = commit_git_support(&fixture, "secondary");
    workspace.write(
        "crates/proof-sample/Cargo.toml",
        &format!(
            "[package]\nname = \"proof-sample\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
             [[bin]]\nname = \"sample-tool\"\npath = \"src/main.rs\"\n\
             required-features = [\"support/extra\"]\n\
             [dependencies]\nsupport = {{ git = \"{support_url}\", rev = \"{support_rev}\" }}\n\
             secondary = {{ package = \"support\", git = \"{secondary_url}\", \
             rev = \"{secondary_rev}\", features = [\"extra\"] }}\n"
        ),
    );

    let cargo = || git_source_command(&fixture, Command::new(env!("CARGO")), workspace.as_ref());
    let version = git_source_stdout(cargo().arg("--version"));
    let pin: toml::Table = workspace
        .read("rust-toolchain.toml")
        .parse()
        .expect("the toolchain pin is TOML");
    let channel = pin["toolchain"]["channel"].as_str().expect("a channel");
    assert_eq!(version.split_whitespace().nth(1), Some(channel));
    git_source_stdout(
        cargo()
            .env("CARGO_NET_OFFLINE", "false")
            .arg("generate-lockfile"),
    );

    let probe = |subcommand: &str, args: &[&str]| {
        git_source_stdout(
            cargo()
                .arg(subcommand)
                .args(["--locked", "--offline", "--manifest-path", "Cargo.toml"])
                .args(args),
        )
    };
    assert_git_support_metadata(
        &probe("metadata", &["--format-version=1"]),
        [
            ("support", &support_url, &support_rev, false),
            ("secondary", &secondary_url, &secondary_rev, true),
        ],
    );
    let build = probe(
        "build",
        &["--package", "proof-sample", "--message-format=json"],
    );
    for line in build.lines() {
        let message: serde_json::Value = serde_json::from_str(line).expect("Cargo build JSON");
        assert!(
            !(message["reason"] == "compiler-artifact"
                && message["target"]["kind"] == serde_json::json!(["bin"])
                && message["target"]["name"] == "sample-tool"),
            "a default build compiled sample-tool: {line}"
        );
    }

    let output = git_source_command(&fixture, workspace.command(), workspace.as_ref())
        .env_remove("VERUS_Z3_PATH")
        .output()
        .expect("run the check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(
            "crates/proof-sample/src/copy.rs is a module of proof-sample only through binary \
             sample-tool, whose required-features [\"support/extra\"] a default build doesn't enable"
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("set VERUS_Z3_PATH"), "{stderr}");
}

fn write_git_source_workspace(workspace: &Scratch) {
    let copy = "crates/proof-sample/src/copy.rs";
    for (path, text) in [
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/proof-sample\"]\n",
        ),
        (SAMPLE, "//! Sample library.\n"),
        (
            "crates/proof-sample/src/main.rs",
            "mod copy;\nfn main() {}\n",
        ),
        (copy, "pub fn larger(a: u64, b: u64) -> u64 { a.max(b) }\n"),
        (
            SAMPLE_PROOF,
            "[package]\nname = \"proof-sample-proof\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
          [package.metadata.verus]\nverify = true\n[lib]\nname = \"proof_sample\"\npath = \"../src/copy.rs\"\n\
          [features]\ndefault = [\"verus\"]\nverus = [\"dep:vstd\"]\n\
          [dependencies]\nvstd = { path = \"vstd\", optional = true }\n\
          [workspace]\nexclude = [\"vstd\"]\n",
        ),
        (
            "crates/proof-sample/verus/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"proof-sample-proof\"\nversion = \"0.1.0\"\n\
          dependencies = [\"vstd\"]\n\n[[package]]\nname = \"vstd\"\nversion = \"0.1.0\"\n",
        ),
        (
            "crates/proof-sample/verus/vstd/Cargo.toml",
            "[package]\nname = \"vstd\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        (
            "crates/proof-sample/verus/vstd/src/lib.rs",
            "//! Local proof dependency stub.\n",
        ),
        (
            "rust-toolchain.toml",
            include_str!("../../rust-toolchain.toml"),
        ),
        ("deny.toml", include_str!("../../deny.toml")),
    ] {
        workspace.write(path, text);
    }
    let (pins, _) = include_str!("../ci/verus.toml")
        .split_once("[[proofs]]")
        .expect("the pins list proofs");
    let list = SAMPLE_LIST
        .replace(SAMPLE, copy)
        .replace(SAMPLE_TARGET, "sample_tool::copy::larger");
    workspace.write(PINS, &format!("{pins}{list}"));
}

fn commit_git_support(fixture: &Scratch, name: &str) -> (String, String) {
    let path = fixture.path(name);
    write_support(fixture, name, "0.1.0");
    let git = |args: &[&str]| git_source_git(fixture, &path, args);
    git(&["init", "--quiet", "--template="]);
    git(&["add", "Cargo.toml", "src/lib.rs"]);
    git(&["commit", "--quiet", "-m", name]);
    let rev = git(&["rev-parse", "HEAD"]);

    assert!(path.is_absolute(), "Git source path must be absolute");
    let path = path
        .to_str()
        .expect("Git source path is UTF-8")
        .replace(std::path::MAIN_SEPARATOR, "/");
    let mut url = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            write!(url, "%{byte:02X}").expect("write to a string");
        }
    }
    (url, rev.trim_end().to_owned())
}

fn git_source_git(fixture: &Scratch, dir: &std::path::Path, args: &[&str]) -> String {
    let git = std::process::Command::new("git");
    git_source_stdout(git_source_command(fixture, git, dir).args(args))
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness passes platform essentials to otherwise isolated children"
)]
fn git_source_command(
    fixture: &Scratch,
    mut command: std::process::Command,
    dir: &std::path::Path,
) -> std::process::Command {
    let cargo = env!("CARGO");
    let rustc = std::path::Path::new(cargo)
        .with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    command
        .current_dir(dir)
        .env_clear()
        .envs(
            ["PATH", "SystemRoot"]
                .into_iter()
                .filter_map(|key| std::env::var_os(key).map(|value| (key, value))),
        )
        .envs(["TMPDIR", "TEMP", "TMP"].map(|key| (key, fixture.as_ref())))
        .env("GIT_CONFIG_GLOBAL", fixture.path("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("CARGO", cargo)
        .env("CARGO_HOME", fixture.path("cargo-home"))
        .env("CARGO_TARGET_DIR", fixture.path("target"))
        .env("CARGO_BUILD_BUILD_DIR", fixture.path("build"))
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_NET_GIT_FETCH_WITH_CLI", "true")
        .env("RUSTC", rustc)
        .env("RUSTC_WRAPPER", "")
        .env("RUSTC_WORKSPACE_WRAPPER", "")
        .env("CARGO_ENCODED_RUSTFLAGS", "");
    command
}

fn git_source_stdout(command: &mut std::process::Command) -> String {
    let output = command.output().expect("start the fixture command");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{command:?}: {}\n{stderr}",
        output.status
    );
    String::from_utf8(output.stdout).expect("fixture command output is UTF-8")
}

fn assert_git_support_metadata(metadata: &str, expected: [(&str, &str, &str, bool); 2]) {
    use serde_json::{Value, json};

    let metadata: Value = serde_json::from_str(metadata).expect("Cargo metadata JSON");
    let packages = metadata["packages"].as_array().expect("metadata packages");
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes");
    let node = |id: &Value| {
        nodes
            .iter()
            .find(|node| node["id"] == *id)
            .expect("resolved package node")
    };
    let edges = node(&metadata["workspace_members"][0])["deps"]
        .as_array()
        .expect("sample dependency edges");
    assert_eq!(edges.len(), 2, "{edges:?}");
    let ids = expected.map(|(alias, url, rev, extra)| {
        let edge = edges
            .iter()
            .find(|edge| edge["name"] == alias)
            .expect(alias);
        assert_eq!(
            edge["dep_kinds"],
            json!([{ "kind": null, "target": null }]),
            "{edge}"
        );
        let id = &edge["pkg"];
        let package = packages
            .iter()
            .find(|package| package["id"] == *id)
            .expect(alias);
        let source = format!("git+{url}?rev={rev}#{rev}");
        assert_eq!(package["name"], "support", "{package}");
        assert_eq!(package["version"], "0.1.0", "{package}");
        assert_eq!(package["source"], source, "{package}");
        let features = node(id)["features"].as_array().expect("resolved features");
        assert_eq!(
            features.iter().any(|feature| feature == "extra"),
            extra,
            "{alias}: {features:?}"
        );
        id
    });
    assert_ne!(
        ids[0], ids[1],
        "the two Git sources must resolve separately"
    );
}
