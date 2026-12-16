//! The shared harness reads worker counts apart from name filters, so changing only the worker
//! count never changes which tests run, and it runs the selected tests on that many threads.
use std::{
    cell::Cell,
    env,
    process::Command,
    sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use crate::harness::{self, Options, Test};

/// Test names to select from.
const NAMES: &[&str] = &[
    "run_completes_a_workflow",
    "resume_after_kill",
    "run_keeps_work",
];

fn parse(args: &[&str], env_threads: Option<&str>) -> Result<Options, String> {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    Options::parse(&args, env_threads)
}

fn selected(options: &Options) -> Vec<&'static str> {
    NAMES
        .iter()
        .copied()
        .filter(|name| options.selects(name))
        .collect()
}

pub(crate) fn worker_count_forms_select_the_same_tests() {
    let filtered = selected(&parse(&["run"], None).unwrap());
    assert_eq!(filtered, ["run_completes_a_workflow", "run_keeps_work"]);
    let forms: [(&[&str], Option<&str>); 5] = [
        (&["--test-threads", "3", "run"], None),
        (&["run", "--test-threads=3"], None),
        (&["run"], Some("3")),
        (&["--test-threads", "3", "run"], Some("5")),
        (&["--test-threads", "3", "run"], Some("many")),
    ];
    for (args, env_threads) in forms {
        let options = parse(args, env_threads).unwrap();
        assert_eq!(options.threads, Some(3), "{args:?} with {env_threads:?}");
        assert_eq!(
            selected(&options),
            filtered,
            "{args:?} with {env_threads:?}"
        );
    }
    for args in [&["--test-threads", "3"][..], &["--test-threads=3"]] {
        assert_eq!(selected(&parse(args, None).unwrap()), NAMES, "{args:?}");
    }
}

pub(crate) fn invalid_worker_count_fails() {
    let cases: [(&[&str], Option<&str>, &str); 4] = [
        (
            &["--test-threads", "0"],
            None,
            "`--test-threads` must be a positive whole number, not `0`",
        ),
        (
            &["--test-threads=many"],
            None,
            "`--test-threads` must be a positive whole number, not `many`",
        ),
        (
            &["run", "--test-threads"],
            None,
            "`--test-threads` needs a value",
        ),
        (
            &[],
            Some("0"),
            "`RUST_TEST_THREADS` must be a positive whole number, not `0`",
        ),
    ];
    for (args, env_threads, message) in cases {
        assert_eq!(
            parse(args, env_threads),
            Err(message.to_owned()),
            "{args:?} with {env_threads:?}"
        );
    }
}

pub(crate) fn skip_and_exact_narrow_the_selection() {
    let skipped = parse(&["--skip", "keeps", "run"], None).unwrap();
    assert_eq!(selected(&skipped), ["run_completes_a_workflow"]);
    let skipped_only = parse(&["--skip=keeps"], None).unwrap();
    assert_eq!(
        selected(&skipped_only),
        ["run_completes_a_workflow", "resume_after_kill"]
    );
    let none: [&str; 0] = [];
    assert_eq!(selected(&parse(&["--exact", "run"], None).unwrap()), none);
    let exact = parse(&["--exact", "resume_after_kill", "--nocapture"], None).unwrap();
    assert_eq!(selected(&exact), ["resume_after_kill"]);
    let seeded = parse(&["--shuffle", "--shuffle-seed", "42", "resume"], None).unwrap();
    assert_eq!(selected(&seeded), ["resume_after_kill"]);
}

/// Lists the tests that this binary selects for `args` when `RUST_TEST_THREADS` isn't set.
fn listed(args: &[&str]) -> Vec<String> {
    let output = Command::new(env::current_exe().unwrap())
        .args(args)
        .env_remove("RUST_TEST_THREADS")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

pub(crate) fn arguments_after_the_separator_are_name_filters() {
    let none: [&str; 0] = [];
    assert_eq!(listed(&["--list", "--", "--test-threads"]), none);
    assert_eq!(
        listed(&["--list", "--", "--skip", "worker_count_forms"]),
        ["worker_count_forms_select_the_same_tests: test"]
    );
    assert_eq!(
        listed(&["--list", "--test-threads", "2", "--", "worker_count_forms"]),
        ["worker_count_forms_select_the_same_tests: test"]
    );
    let options = parse(&["--exact", "--", "--list", "run_keeps_work"], None).unwrap();
    assert!(!options.list);
    assert_eq!(options.filters, ["--list", "run_keeps_work"]);
    assert_eq!(selected(&options), ["run_keeps_work"]);
}

/// Bounds the wait for a gated run, so a harness with too few workers fails the test instead of
/// stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);

/// Holds test bodies until as many run at once as the worker count a test expects, and counts
/// the threads that run them.
struct Gate {
    /// Lets a body through when this many bodies wait together.
    together: Barrier,
    /// How many bodies run now.
    running: AtomicUsize,
    /// The most bodies that ran at once.
    most: AtomicUsize,
    /// How many threads ran a body.
    threads: AtomicUsize,
}

impl Gate {
    const fn new(workers: usize) -> Self {
        Self {
            together: Barrier::new(workers),
            running: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            threads: AtomicUsize::new(0),
        }
    }

    /// A test body. It returns only when as many bodies as the gate expects run at once, so a
    /// harness with fewer workers never finishes its run.
    fn pass(&self) {
        thread_local! {
            static COUNTED: Cell<bool> = const { Cell::new(false) };
        }
        if !COUNTED.replace(true) {
            self.threads.fetch_add(1, Ordering::SeqCst);
        }
        let running = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(running, Ordering::SeqCst);
        self.together.wait();
        self.running.fetch_sub(1, Ordering::SeqCst);
    }

    /// The most bodies that ran at once, and how many threads ran them.
    fn seen(&self) -> (usize, usize) {
        (
            self.most.load(Ordering::SeqCst),
            self.threads.load(Ordering::SeqCst),
        )
    }
}

/// Runs 60 gated tests through the harness without printing their results, with
/// `default_threads` as the worker count that applies when `args` gives none. The harness runs
/// on a thread of its own, and the test fails when it doesn't finish within [`HANG_LIMIT`].
fn run_gated(body: fn(), args: &[&str], default_threads: usize) {
    let tests: Vec<Test> = vec![("gated", body); 60];
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let passed = harness::run(&tests, &args, None, default_threads, |_| {});
        sender.send(passed).unwrap();
    });
    let passed = receiver
        .recv_timeout(HANG_LIMIT)
        .expect("the harness starts as many workers as the gate waits for");
    assert_eq!(passed, Ok(true));
}

pub(crate) fn explicit_worker_count_limits_the_tests_that_run_at_once() {
    static GATE: Gate = Gate::new(2);
    run_gated(|| GATE.pass(), &["--test-threads", "2", "gated"], 5);
    assert_eq!(GATE.seen(), (2, 2));
}

pub(crate) fn default_worker_count_limits_the_tests_that_run_at_once() {
    static GATE: Gate = Gate::new(3);
    run_gated(|| GATE.pass(), &["gated"], 3);
    assert_eq!(GATE.seen(), (3, 3));
}
