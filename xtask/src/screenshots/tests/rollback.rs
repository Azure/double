use super::*;

#[cfg(target_os = "linux")]
fn assert_missing_picture(path: &Path) {
    assert_eq!(
        fs::read(path).map_err(|error| error.kind()),
        Err(io::ErrorKind::NotFound),
        "{}",
        path.display()
    );
}

#[cfg(target_os = "linux")]
fn read_selected_records(root: &Path) -> [Vec<u8>; 2] {
    [OTHER_RECORD, RECORD].map(|path| fs::read(root.join(path)).expect("the record is readable"))
}

#[cfg(target_os = "linux")]
fn before_capture(root: &Path) -> ([Vec<u8>; 2], Vec<u8>) {
    let other = root.join(OTHER_PICTURE);
    fs::remove_file(&other).expect("the other picture is removed");
    assert_missing_picture(&other);
    (
        read_selected_records(root),
        fs::read(root.join(PICTURE)).expect("the local overview is readable"),
    )
}

#[cfg(target_os = "linux")]
fn assert_second_record_attempt(root: &Path, seen: &[Seen], fresh: &str) {
    let [first, second, ..] = seen else {
        panic!("expected two record write attempts: {seen:?}");
    };
    assert_eq!(first.record, root.join(OTHER_RECORD));
    assert_eq!(first.other_fingerprint.as_deref(), Some("stale"));
    assert_eq!(second.record, root.join(RECORD));
    assert_eq!(second.other_fingerprint.as_deref(), Some(fresh));
    let retaken = Some(b"retaken".to_vec());
    assert_eq!(second.pictures, [retaken.clone(), retaken]);
}

#[cfg(target_os = "linux")]
fn assert_no_wrote(out: &[u8]) {
    let out = std::str::from_utf8(out).expect("UTF-8");
    assert!(!out.contains("Wrote"), "{out}");
}

#[cfg(target_os = "linux")]
#[test]
fn record_rollback_restores_later_picture_after_delete_fails() {
    struct ProtectOther {
        fake: Fake,
        guard: Option<Box<dyn std::any::Any>>,
    }

    impl Generator for ProtectOther {
        fn prepare(&mut self) -> Result<(), String> {
            self.fake.prepare()
        }

        fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>> {
            self.fake.run(script)?;
            let other = self.fake.root.join(OTHER_PICTURE);
            self.guard = Some(undeletable(&other));
            assert_eq!(
                fs::remove_file(&other)
                    .expect_err("the regenerated other picture cannot be unlinked")
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                fs::read(other)
                    .expect("the other picture is readable")
                    .as_slice(),
                b"retaken"
            );
            Ok(())
        }
    }

    let (repository, fingerprints) = two_records(true);
    let root = repository.root();
    let (records, overview) = before_capture(root);
    let mut generator = ProtectOther {
        fake: repository.fake(false),
        guard: None,
    };
    let mut out = Vec::new();
    let (_injected, seen) = fail_second_record_write(root);

    let error = command(root, true, &mut generator, &mut out)
        .expect_err("the second record write fails")
        .to_string();
    drop(generator.guard.take());

    assert_eq!(generator.fake.ran, ["portal/scripts/shots.mjs"]);
    assert_second_record_attempt(root, &seen.borrow(), &fingerprints[OTHER_RECORD]);
    let (write, rollback) = error.split_once('\n').expect("a rollback diagnostic");
    assert_eq!(write, format!("can't write {RECORD}: {INJECTED}"));
    let delete = format!("can't delete {}: ", root.join(OTHER_PICTURE).display());
    assert!(
        rollback.lines().any(|line| line.starts_with(&delete)),
        "{error}"
    );
    assert_no_wrote(&out);
    assert_eq!(read_selected_records(root), records);
    assert_eq!(repository.read(OTHER_PICTURE), "retaken");
    assert_eq!(
        fs::read(root.join(PICTURE)).expect("the overview is restored"),
        overview
    );
}

#[cfg(target_os = "linux")]
struct ImageDirectoryPermissions {
    directory: PathBuf,
    original: fs::Permissions,
}

#[cfg(target_os = "linux")]
impl Drop for ImageDirectoryPermissions {
    fn drop(&mut self) {
        fs::set_permissions(&self.directory, self.original.clone())
            .expect("the original image directory permissions are restored");
    }
}

#[cfg(target_os = "linux")]
fn unlistable_images(root: &Path, overview: &[u8]) -> ImageDirectoryPermissions {
    use std::os::unix::fs::PermissionsExt;

    let directory = root.join("docs/images");
    let original = fs::metadata(&directory)
        .expect("image directory metadata")
        .permissions();
    let guard = ImageDirectoryPermissions {
        directory,
        original,
    };
    fs::set_permissions(&guard.directory, fs::Permissions::from_mode(0o300))
        .expect("the image directory is writable and searchable only");
    assert_eq!(
        fs::read_dir(&guard.directory)
            .expect_err("the image directory cannot be listed")
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    let picture = root.join(PICTURE);
    assert_eq!(
        fs::read(&picture).expect("the overview is readable by name"),
        overview
    );
    fs::remove_file(&picture).expect("the overview can be unlinked");
    assert_missing_picture(&picture);
    fs::File::create_new(&picture).expect("the overview can be recreated");
    fs::write(&picture, overview).expect("the overview can be overwritten");
    guard
}

#[cfg(target_os = "linux")]
#[test]
fn capture_failure_uses_only_enumerated_picture_snapshot() {
    let (repository, _) = two_records(true);
    let root = repository.root();
    let (records, overview) = before_capture(root);
    let _permissions = unlistable_images(root, &overview);
    let mut fake = repository.fake(false);
    fake.fails = true;
    let mut out = Vec::new();
    let (_injected, seen) = fail_second_record_write(root);

    let error = command(root, true, &mut fake, &mut out).expect_err("the capture fails");

    assert_eq!(fake.ran, ["portal/scripts/shots.mjs"]);
    assert_eq!(error.to_string(), "the capture failed");
    assert!(seen.borrow().is_empty(), "{seen:?}");
    assert_no_wrote(&out);
    assert_eq!(read_selected_records(root), records);
    assert_missing_picture(&root.join(OTHER_PICTURE));
    assert_missing_picture(&root.join(PICTURE));
}

#[cfg(target_os = "linux")]
#[test]
fn record_rollback_restores_picture_in_unlistable_directory() {
    let (repository, fingerprints) = two_records(true);
    let root = repository.root();
    let (records, overview) = before_capture(root);
    let _permissions = unlistable_images(root, &overview);
    let mut fake = repository.fake(false);
    let mut out = Vec::new();
    let (_injected, seen) = fail_second_record_write(root);

    let error =
        command(root, true, &mut fake, &mut out).expect_err("the second record write fails");

    assert_eq!(fake.ran, ["portal/scripts/shots.mjs"]);
    assert_second_record_attempt(root, &seen.borrow(), &fingerprints[OTHER_RECORD]);
    assert_eq!(
        error.to_string(),
        format!("can't write {RECORD}: {INJECTED}")
    );
    assert_no_wrote(&out);
    assert_eq!(read_selected_records(root), records);
    assert_eq!(
        fs::read(root.join(PICTURE)).expect("the overview is restored"),
        overview
    );
    assert_missing_picture(&root.join(OTHER_PICTURE));
}
