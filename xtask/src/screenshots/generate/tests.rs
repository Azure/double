use std::fs;
use std::process::{Command, Stdio};

use super::run_args;
use crate::scratch::Scratch;

#[test]
fn container_capture_clears_every_record_picture_format() {
    let scratch = Scratch::new("xtask-screenshots", "container-cleanup");
    let root = scratch.path("repository");
    let portal = root.join("portal");
    let home = scratch.path("home");
    let bin = scratch.path("bin");
    for directory in [
        &portal,
        &home,
        &bin,
        &root.join("docs/images/nested"),
        &root.join("docs/services/demo/images"),
    ] {
        fs::create_dir_all(directory).expect("the folder is made");
    }
    let seeded = [
        "docs/images/stale.png",
        "docs/images/stale.jpg",
        "docs/images/stale.jpeg",
        "docs/images/stale.gif",
        "docs/images/stale.webp",
        "docs/services/demo/images/stale.webp",
        "docs/services/demo/images/notes.txt",
    ];
    for file in seeded {
        fs::write(root.join(file), "stale").expect("seeded");
    }
    let controls = [
        ("docs/images/notes.txt", "notes"),
        ("docs/images/keep.PNG", "upper-case extension"),
        ("docs/images/nested/keep.png", "nested"),
        ("docs/services/demo/keep.png", "outside the images folder"),
    ];
    for (file, bytes) in controls {
        fs::write(root.join(file), bytes).expect("written");
    }
    crate::executable::write_executable(&bin.join("npm"), "#!/bin/sh\nexit 0\n");
    crate::executable::write_executable(
        &bin.join("node"),
        "#!/bin/sh\n\
         if [ \"$1\" = -e ]; then echo stable; exit 0; fi\n\
         if [ \"$1\" = ./scripts/no-picture.mjs ]; then\n\
         printf '%s\\n' \"$AZURE_DOUBLE\" >> \"$AZURE_DOUBLE_STARTS\"; exit 0\n\
         fi\n\
         exit 1\n",
    );
    let executable = scratch.path("azure-double");
    let args = run_args("run", "name", "image", "portal/scripts/no-picture.mjs");
    let shell = args
        .windows(2)
        .position(|pair| pair[0] == "sh" && pair[1] == "-ec")
        .expect("the container runs a shell program");

    let output = Command::new(&args[shell])
        .args(&args[shell + 1..])
        .current_dir(&portal)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", &home)
        .env("AZURE_DOUBLE", &executable)
        .stdin(Stdio::null())
        .output()
        .expect("the shell runs");

    assert!(
        output.status.success(),
        "{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let starts = home.join("starts");
    assert_eq!(
        fs::read_to_string(&starts).expect("the marker exists"),
        format!("{}\n", executable.display())
    );
    let remaining: Vec<&str> = seeded
        .into_iter()
        .filter(|file| root.join(file).exists())
        .collect();
    assert_eq!(remaining, Vec::<&str>::new(), "stale pictures survived");
    for (file, bytes) in controls {
        assert_eq!(
            fs::read_to_string(root.join(file)).expect("kept"),
            bytes,
            "{file}"
        );
    }
}
