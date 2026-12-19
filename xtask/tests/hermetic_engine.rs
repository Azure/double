//! Explicit real-engine acceptance lane, separate from workspace tests.

mod support;

use std::env;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpStream};
use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

fn checked(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("UTF-8 engine output")
        .trim()
        .to_owned()
}

struct Fixture {
    runtime: String,
    id: String,
    resources: Vec<(&'static str, String)>,
}

impl Fixture {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new() -> Self {
        let runtime = env::var("DOUBLE_TEST_RUNTIME")
            .expect("set DOUBLE_TEST_RUNTIME=podman for the real engine lane");
        assert_eq!(
            runtime, "podman",
            "this lane uses Podman existence exit codes"
        );
        checked(
            Command::new(&runtime)
                .arg("info")
                .output()
                .expect("start requested Podman engine"),
        );
        let id = checked(support::call(&["--runtime", &runtime, "start"]));
        Self {
            runtime,
            id,
            resources: vec![],
        }
    }

    fn task(&self, args: &[&str]) -> Output {
        support::call(&[&["--runtime", self.runtime.as_str()], args].concat())
    }

    fn engine(&self, args: &[&str]) -> Output {
        Command::new(&self.runtime)
            .args(args)
            .output()
            .expect("launch selected runtime")
    }

    fn track(&mut self, kind: &'static str, role: &str) -> String {
        let name = if kind == "image" {
            format!("localhost/double-{role}:{}", self.id)
        } else {
            format!("double-{}-{role}", self.id)
        };
        assert_eq!(
            self.engine(&[kind, "exists", &name]).status.code(),
            Some(1),
            "fixture name must be absent: {name}"
        );
        self.resources.push((kind, name.clone()));
        name
    }

    fn inspect(&self, kind: &str, name: &str) -> Value {
        serde_json::from_str::<Value>(&checked(self.engine(&[kind, "inspect", name])))
            .expect("engine inspect JSON")[0]
            .clone()
    }

    fn absent(&self, kind: &str, name: &str) -> bool {
        self.engine(&[kind, "exists", name]).status.code() == Some(1)
    }

    /// Waits for a container's log to equal `expected` and returns the last log read.
    fn logs(&self, name: &str, expected: &str) -> String {
        let mut text = String::new();
        for _ in 0..50 {
            text = checked(self.engine(&["logs", name]));
            if text == expected {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        text
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Containers use the other resources, and a newer image can be built
        // from an older one, so remove containers first and then newest first.
        let mut order: Vec<_> = self.resources.iter().rev().collect();
        order.sort_by_key(|(kind, _)| *kind != "container");
        let mut failures = Vec::new();
        for (kind, name) in order {
            let exists = self.engine(&[kind, "exists", name]);
            match exists.status.code() {
                Some(1) => continue,
                Some(0) => (),
                _ => {
                    failures.push(format!(
                        "{kind} exists {name}: {}",
                        String::from_utf8_lossy(&exists.stderr).trim()
                    ));
                    continue;
                }
            }
            let mut args = vec![*kind, "rm"];
            if *kind == "container" {
                args.push("--force");
            }
            args.push(name);
            let removed = self.engine(&args);
            if !removed.status.success() {
                failures.push(format!(
                    "{kind} rm {name}: {}",
                    String::from_utf8_lossy(&removed.stderr).trim()
                ));
            }
        }
        let dir = support::run_dir(&self.id);
        if failures.is_empty() {
            match fs::remove_dir_all(&dir) {
                Ok(()) => return,
                Err(e) => failures.push(format!("remove {}: {e}", dir.display())),
            }
        }
        let report = format!(
            "teardown failed, so {} stays for recovery:\n{}",
            dir.display(),
            failures.join("\n")
        );
        if thread::panicking() {
            let _ = writeln!(io::stderr(), "{report}");
        } else {
            panic!("{report}");
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn image() -> String {
    let image = env::var("DOUBLE_TEST_IMAGE")
        .expect("set DOUBLE_TEST_IMAGE to a local digest-pinned image with sh, sleep, and python3");
    assert!(image.contains("@sha256:"));
    image
}

/// Sends one HTTP request to a loopback port, retrying while the listener starts.
fn get(port: u16) -> String {
    for _ in 0..50 {
        let mut response = String::new();
        if let Ok(mut stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            && stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .is_ok()
            && stream.write_all(b"GET / HTTP/1.0\r\n\r\n").is_ok()
            && stream.read_to_string(&mut response).is_ok()
            && !response.is_empty()
        {
            return response;
        }
        thread::sleep(Duration::from_millis(200));
    }
    panic!("no response from 127.0.0.1:{port}");
}

#[test]
fn cleanup_removes_only_recorded_resources() {
    let mut f = Fixture::new();
    let network = f.track("network", "services");
    let volume = f.track("volume", "data");
    let decoy = f.track("network", "decoy");
    let label = format!("org.azure.double.run={}", f.id);
    checked(f.engine(&["network", "create", "--label", &label, &decoy]));
    let before = f.inspect("network", &decoy);
    assert!(before["id"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(before["created"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(
        checked(f.task(&["create", &f.id, "network", "services"])),
        network
    );
    assert_eq!(
        checked(f.task(&["create", &f.id, "volume", "data"])),
        volume
    );
    checked(f.task(&["cleanup", &f.id]));
    for (kind, name) in [("network", network), ("volume", volume)] {
        assert!(f.absent(kind, &name), "{kind} {name} remains");
    }
    let after = f.inspect("network", &decoy);
    assert_eq!(
        (&after["id"], &after["created"]),
        (&before["id"], &before["created"])
    );
}

#[test]
fn cleanup_refuses_unlabeled_container_with_recorded_name() {
    let mut f = Fixture::new();
    let name = f.track("container", "client");
    assert_eq!(
        checked(f.task(&["reserve", &f.id, "container", "client"])),
        name
    );
    checked(f.engine(&[
        "create",
        "--pull=never",
        "--network",
        "none",
        "--name",
        &name,
        &image(),
        "sleep",
        "60",
    ]));
    let before = f.inspect("container", &name);
    let out = f.task(&["cleanup", &f.id]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("ownership label mismatch"));
    assert!(before["Id"].as_str().is_some_and(|id| !id.is_empty()));
    assert_eq!(f.inspect("container", &name)["Id"], before["Id"]);
}

#[test]
fn published_port_matches_live_loopback_binding() {
    let mut f = Fixture::new();
    let mut listeners = Vec::new();
    for role in ["listener", "peer"] {
        let name = f.track("container", role);
        f.track("network", role);
        let port = checked(f.task(&[
            "publish",
            &f.id,
            role,
            "8080",
            &image(),
            "--",
            "sleep",
            "600",
        ]))
        .parse::<u16>()
        .unwrap();
        assert_ne!(port, 0);
        assert_eq!(
            checked(f.engine(&["port", &name, "8080/tcp"])),
            format!("127.0.0.1:{port}")
        );
        listeners.push((name, port));
    }
    assert_ne!(listeners[0].1, listeners[1].1);
    let doc = support::manifest(&f.id);
    checked(f.task(&["cleanup", &f.id]));
    for (name, port) in listeners {
        let r = doc["resources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "container" && r["name"] == name)
            .unwrap();
        assert_eq!(r["state"], "created");
        assert_eq!(
            r["port"],
            json!({"address": "127.0.0.1", "container": 8080, "host": port})
        );
        assert!(f.absent("container", &name));
    }
}

#[test]
fn published_listener_answers_the_host_and_cannot_reach_outside() {
    let mut f = Fixture::new();
    let name = f.track("container", "listener");
    let network = f.track("network", "listener");
    let port = checked(f.task(&[
        "publish",
        &f.id,
        "listener",
        "8080",
        &image(),
        "--",
        "python3",
        "-m",
        "http.server",
        "8080",
    ]))
    .parse::<u16>()
    .unwrap();
    let response = get(port);
    assert!(response.starts_with("HTTP/1.0 200"), "{response}");
    // 192.0.2.1 is reserved for documentation, so no real host answers it.
    let probe = "import socket\n\
        try:\n    socket.create_connection(('192.0.2.1', 80), 5)\n    print('connected')\n\
        except OSError as e:\n    print(e.errno)\n";
    let errno = checked(f.engine(&["exec", &name, "python3", "-c", probe]));
    assert_eq!(errno, "101", "expected ENETUNREACH from inside {name}");
    assert_eq!(f.inspect("network", &network)["internal"], true);
    checked(f.task(&["cleanup", &f.id]));
    assert!(f.absent("container", &name));
    assert!(f.absent("network", &network));
}

#[test]
fn arguments_after_the_separator_reach_the_container_unchanged() {
    let mut f = Fixture::new();
    let name = f.track("container", "echo");
    f.track("network", "echo");
    checked(f.task(&[
        "publish",
        &f.id,
        "echo",
        "8080",
        &image(),
        "--",
        "sh",
        "-c",
        "printf '[%s]\\n' \"$@\"; exec sleep 600",
        "sh",
        "--runtime",
        "docker",
        "--",
        "two words",
    ]));
    let expected = "[--runtime]\n[docker]\n[--]\n[two words]";
    assert_eq!(f.logs(&name, expected), expected);

    let other = f.track("network", "other");
    let dir = support::run_dir(&f.id);
    let before = support::snapshot(&dir);
    let out = f.task(&["create", &f.id, "network", "other", "--", "extra"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(support::snapshot(&dir), before);
    assert!(f.absent("network", &other));
    checked(f.task(&["cleanup", &f.id]));
}

#[test]
fn cleanup_removes_built_images_and_keeps_their_base() {
    let mut f = Fixture::new();
    let base = image();
    let parent = f.track("image", "parent");
    let child = f.track("image", "child");
    for (role, tag) in [("parent", &parent), ("child", &child)] {
        assert_eq!(&checked(f.task(&["reserve", &f.id, "image", role])), tag);
    }
    let context = support::run_dir(&f.id).join("context");
    fs::create_dir(&context).unwrap();
    fs::write(context.join("marker"), "layer\n").unwrap();
    let label = format!("org.azure.double.run={}", f.id);
    for (role, tag, from) in [("parent", &parent, &base), ("child", &child, &parent)] {
        fs::write(
            context.join("Containerfile"),
            format!("FROM {from}\nCOPY marker /{role}\n"),
        )
        .unwrap();
        checked(f.engine(&[
            "build",
            "--pull=never",
            "--layers=false",
            "--network",
            "none",
            "--label",
            &label,
            "--tag",
            tag,
            context.to_str().unwrap(),
        ]));
    }
    let base_id = f.inspect("image", &base)["Id"].clone();
    assert!(base_id.as_str().is_some_and(|id| !id.is_empty()));
    checked(f.task(&["cleanup", &f.id]));
    assert!(f.absent("image", &child), "{child} remains");
    assert!(f.absent("image", &parent), "{parent} remains");
    assert_eq!(f.inspect("image", &base)["Id"], base_id);
}

#[test]
fn cleanup_removes_a_container_before_the_network_and_volume_it_uses() {
    let mut f = Fixture::new();
    let name = f.track("container", "app");
    let network = f.track("network", "app-net");
    let volume = f.track("volume", "app-data");
    assert_eq!(
        checked(f.task(&["reserve", &f.id, "container", "app"])),
        name
    );
    checked(f.task(&["create", &f.id, "network", "app-net"]));
    checked(f.task(&["create", &f.id, "volume", "app-data"]));
    checked(f.engine(&[
        "run",
        "--detach",
        "--pull=never",
        "--label",
        &format!("org.azure.double.run={}", f.id),
        "--name",
        &name,
        "--network",
        &network,
        "--volume",
        &format!("{volume}:/data"),
        &image(),
        "sleep",
        "600",
    ]));
    checked(f.task(&["cleanup", &f.id]));
    for (kind, resource) in [
        ("container", &name),
        ("network", &network),
        ("volume", &volume),
    ] {
        assert!(f.absent(kind, resource), "{kind} {resource} remains");
    }
}

#[test]
fn failed_publish_leaves_the_container_pending_and_cleanup_succeeds() {
    let mut f = Fixture::new();
    let name = f.track("container", "missing");
    let network = f.track("network", "missing");
    let absent = f.track("image", "absent");
    let out = f.task(&["publish", &f.id, "missing", "8080", &absent]);
    assert_eq!(out.status.code(), Some(1));
    assert!(f.absent("container", &name));
    let doc = support::manifest(&f.id);
    let state = |kind: &str, name: &str| {
        doc["resources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == kind && r["name"] == name)
            .map(|r| r["state"].clone())
    };
    assert_eq!(state("container", &name), Some(json!("pending")));
    assert_eq!(state("network", &network), Some(json!("created")));
    checked(f.task(&["cleanup", &f.id]));
    assert!(f.absent("network", &network));
}
