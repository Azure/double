//! Check proof inputs and command arguments without installing Verus.

#[path = "support/verus.rs"]
mod pilot;

use pilot::{PINS, SAMPLE, SAMPLE_LIST, SAMPLE_PROOF, SAMPLE_TARGET, SOURCE, Scratch};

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
