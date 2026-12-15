//! Measures the two candidate stores for the shared state engine: SQLite, and in-memory state
//! behind an atomic pointer with snapshots. The
//! [state store design](../../../docs/design/state-store.md) records the method and the results.
//!
//! Each line of output is `option<TAB>criterion<TAB>metric<TAB>value`.

use std::fmt::Display;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use std::{env, fs, process, thread};

#[cfg(feature = "memory")]
mod memory;
#[cfg(feature = "sqlite")]
mod sqlite;

/// One isolated environment's state.
trait Store: Sync + Sized {
    type Session: Session;
    const NAME: &'static str;
    fn create(dir: &Path, name: &str) -> Self;
    fn session(&self) -> Self::Session;
}

/// One thread's access to an environment.
trait Session: Send {
    type Snapshot: Send;
    fn load(&mut self, entries: &[(String, Vec<u8>)]);
    fn put(&mut self, key: &str, value: &[u8]);
    fn get(&mut self, key: &str) -> Option<usize>;
    fn transfer(&mut self, from: &str, to: &str, amount: i64);
    fn snapshot(&mut self) -> Self::Snapshot;
    fn snapshot_sum(snapshot: &Self::Snapshot) -> i64;
    fn key_by_key_sum(&mut self, keys: &[String]) -> i64;
    fn restore(&mut self, snapshot: &Self::Snapshot);
    fn reset(&mut self);
    fn keys(&mut self) -> Vec<String>;
}

fn decode(bytes: &[u8]) -> i64 {
    i64::from_le_bytes(bytes[..8].try_into().expect("balance has 8 bytes"))
}

fn report(option: &str, criterion: &str, metric: &str, value: impl Display) {
    println!("{option}\t{criterion}\t{metric}\t{value}");
}

fn micros(duration: Duration) -> String {
    format!("{:.1}", duration.as_secs_f64() * 1e6)
}

#[expect(
    clippy::disallowed_methods,
    reason = "The experiment measures elapsed wall-clock time."
)]
fn time<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let start = std::time::Instant::now();
    let result = work();
    (result, start.elapsed())
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn p99(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[(samples.len() * 99 / 100).min(samples.len() - 1)]
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % bound as u64).expect("index fits in usize")
    }
}

fn resource_id(index: usize) -> String {
    format!(
        "/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/group-{}\
         /providers/Microsoft.Storage/storageAccounts/account{index:06}",
        index % 100
    )
}

fn open_fds() -> usize {
    fs::read_dir("/proc/self/fd").map_or(0, Iterator::count)
}

fn resident_kib() -> u64 {
    let statm = fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: u64 = statm
        .split_whitespace()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    pages * 4
}

/// Writers move balance between accounts while a reader takes snapshots. Every consistent
/// snapshot sums to the starting total. Reading key by key is the negative control.
fn consistency<S: Store>(dir: &Path) {
    const ACCOUNTS: usize = 64;
    const WRITERS: u64 = 4;
    const RUN: Duration = Duration::from_secs(2);
    let store = S::create(dir, "consistency");
    let keys: Vec<String> = (0..ACCOUNTS).map(|i| format!("account-{i:03}")).collect();
    let entries: Vec<_> = keys
        .iter()
        .map(|k| (k.clone(), 1000_i64.to_le_bytes().to_vec()))
        .collect();
    store.session().load(&entries);
    let total = 1000 * i64::try_from(ACCOUNTS).expect("account count fits in i64");
    let stop = AtomicBool::new(false);
    let transfers = AtomicU64::new(0);
    let (latencies, torn, controls, torn_controls) = thread::scope(|scope| {
        for writer in 1..=WRITERS {
            let (store, keys, stop, transfers) = (&store, &keys, &stop, &transfers);
            scope.spawn(move || {
                let mut session = store.session();
                let mut rng = Rng(writer.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let mut count = 0;
                while !stop.load(Ordering::Relaxed) {
                    let from = rng.below(ACCOUNTS);
                    let to = (from + 1 + rng.below(ACCOUNTS - 1)) % ACCOUNTS;
                    session.transfer(&keys[from], &keys[to], 1);
                    count += 1;
                }
                transfers.fetch_add(count, Ordering::Relaxed);
            });
        }
        let mut session = store.session();
        let (mut latencies, mut torn, mut controls, mut torn_controls) = (Vec::new(), 0, 0, 0);
        let mut elapsed = Duration::ZERO;
        while elapsed < RUN {
            let ((), round) = time(|| {
                let (snapshot, latency) = time(|| session.snapshot());
                latencies.push(latency);
                torn += usize::from(S::Session::snapshot_sum(&snapshot) != total);
                controls += 1;
                torn_controls += usize::from(session.key_by_key_sum(&keys) != total);
            });
            elapsed += round;
        }
        stop.store(true, Ordering::Relaxed);
        (latencies, torn, controls, torn_controls)
    });
    let name = S::NAME;
    report(
        name,
        "consistency",
        "transfers",
        transfers.load(Ordering::Relaxed),
    );
    report(name, "consistency", "snapshots", latencies.len());
    report(name, "consistency", "torn_snapshots", torn);
    report(name, "consistency", "control_reads", controls);
    report(name, "consistency", "torn_control_reads", torn_controls);
    report(
        name,
        "consistency",
        "snapshot_p50_us",
        micros(median(latencies.clone())),
    );
    report(
        name,
        "consistency",
        "snapshot_p99_us",
        micros(p99(latencies)),
    );
}

/// Latency of each operation on an environment that holds `count` entries of 1 KiB.
fn scale<S: Store>(dir: &Path, count: usize, reps: usize) {
    let store = S::create(dir, &format!("scale-{count}"));
    let mut session = store.session();
    let entries: Vec<_> = (0..count)
        .map(|i| (resource_id(i), vec![b'x'; 1024]))
        .collect();
    let ((), load) = time(|| session.load(&entries));
    let value = vec![b'y'; 1024];
    let key = |rep: usize| entries[rep * 7919 % count].0.as_str();
    let put: Vec<_> = (0..reps)
        .map(|rep| time(|| session.put(key(rep), &value)).1)
        .collect();
    let get: Vec<_> = (0..reps)
        .map(|rep| time(|| session.get(key(rep))).1)
        .collect();
    let snapshot: Vec<_> = (0..reps).map(|_| time(|| session.snapshot()).1).collect();
    let saved = session.snapshot();
    let restore: Vec<_> = (0..reps)
        .map(|rep| {
            session.put(key(rep), &value);
            time(|| session.restore(&saved)).1
        })
        .collect();
    drop(saved);
    let reset: Vec<_> = (0..reps)
        .map(|_| {
            session.load(&entries);
            time(|| session.reset()).1
        })
        .collect();
    let criterion = format!("scale-{count}");
    report(S::NAME, &criterion, "load_us", micros(load));
    report(S::NAME, &criterion, "put_p50_us", micros(median(put)));
    report(S::NAME, &criterion, "get_p50_us", micros(median(get)));
    report(
        S::NAME,
        &criterion,
        "snapshot_p50_us",
        micros(median(snapshot)),
    );
    report(
        S::NAME,
        &criterion,
        "restore_p50_us",
        micros(median(restore)),
    );
    report(S::NAME, &criterion, "reset_p50_us", micros(median(reset)));
}

/// Parallel writers in separate environments, then a reset and restore of one environment.
fn isolation<S: Store>(dir: &Path) {
    const ENVIRONMENTS: usize = 8;
    const WRITERS: usize = 2;
    const KEYS: usize = 1000;
    let isolation_dir = dir.join("isolation");
    fs::create_dir_all(&isolation_dir).expect("create isolation directory");
    let (fds, rss) = (open_fds(), resident_kib());
    let stores: Vec<S> = (0..ENVIRONMENTS)
        .map(|e| S::create(&isolation_dir, &format!("environment-{e}")))
        .collect();
    let mut sessions: Vec<_> = stores.iter().map(Store::session).collect();
    thread::scope(|scope| {
        for (e, store) in stores.iter().enumerate() {
            for w in 0..WRITERS {
                scope.spawn(move || {
                    let mut session = store.session();
                    let value = vec![b'z'; 1024];
                    for i in (w..KEYS).step_by(WRITERS) {
                        session.put(&format!("environment-{e}/key-{i:04}"), &value);
                    }
                });
            }
        }
    });
    let files = fs::read_dir(&isolation_dir).map_or(0, Iterator::count);
    let (fds, rss) = (open_fds() - fds, resident_kib().saturating_sub(rss));
    let saved = sessions[0].snapshot();
    sessions[0].reset();
    let mut leaks = 0;
    let mut wrong_counts = 0;
    for (e, session) in sessions.iter_mut().enumerate() {
        let keys = session.keys();
        let prefix = format!("environment-{e}/");
        leaks += keys.iter().filter(|k| !k.starts_with(&prefix)).count();
        wrong_counts += usize::from(keys.len() != if e == 0 { 0 } else { KEYS });
    }
    sessions[0].restore(&saved);
    wrong_counts += usize::from(sessions[0].keys().len() != KEYS);
    report(S::NAME, "isolation", "environments", ENVIRONMENTS);
    report(S::NAME, "isolation", "leaked_keys", leaks);
    report(S::NAME, "isolation", "wrong_counts", wrong_counts);
    report(
        S::NAME,
        "isolation",
        "files_per_environment",
        files / ENVIRONMENTS,
    );
    report(
        S::NAME,
        "isolation",
        "fds_per_environment",
        fds / ENVIRONMENTS,
    );
    report(
        S::NAME,
        "isolation",
        "rss_kib_per_environment",
        rss / ENVIRONMENTS as u64,
    );
}

fn first_response<S: Store>(dir: &Path, name: &str) -> Option<usize> {
    let store = S::create(dir, name);
    let mut session = store.session();
    session.put("key", b"value");
    session.get("key")
}

/// Creates an environment and serves its first request, in process and in a new process.
fn startup<S: Store>(dir: &Path) {
    let startup_dir = dir.join("startup");
    fs::create_dir_all(&startup_dir).expect("create startup directory");
    let in_process: Vec<_> = (0..50)
        .map(|i| time(|| first_response::<S>(&startup_dir, &format!("in-process-{i}"))).1)
        .collect();
    let exe = env::current_exe().expect("locate the experiment binary");
    let child = |option: &str| -> Vec<Duration> {
        (0..20)
            .map(|_| {
                time(|| {
                    let mut child = Command::new(&exe)
                        .args(["child", option])
                        .arg(&startup_dir)
                        .stdout(Stdio::piped())
                        .spawn()
                        .expect("start child process");
                    let mut line = String::new();
                    let stdout = child.stdout.take().expect("child stdout");
                    BufReader::new(stdout)
                        .read_line(&mut line)
                        .expect("read child");
                    assert_eq!(line.trim(), "ready");
                    child.wait().expect("wait for child");
                })
                .1
            })
            .collect()
    };
    report(
        S::NAME,
        "startup",
        "in_process_p50_us",
        micros(median(in_process)),
    );
    report(
        S::NAME,
        "startup",
        "new_process_p50_us",
        micros(median(child(S::NAME))),
    );
    report(
        S::NAME,
        "startup",
        "empty_process_p50_us",
        micros(median(child("none"))),
    );
}

fn measure<S: Store>(root: &Path) {
    let dir = root.join(S::NAME);
    fs::create_dir_all(&dir).expect("create option directory");
    consistency::<S>(&dir);
    for (count, reps) in [(100, 201), (1_000, 201), (10_000, 51), (100_000, 11)] {
        scale::<S>(&dir, count, reps);
    }
    isolation::<S>(&dir);
    startup::<S>(&dir);
}

fn child(option: &str, dir: &Path) {
    let name = format!("child-{}", process::id());
    let mut served = Some(5);
    #[cfg(feature = "memory")]
    if option == memory::MemoryStore::NAME {
        served = first_response::<memory::MemoryStore>(dir, &name);
    }
    #[cfg(feature = "sqlite")]
    if option == sqlite::SqliteStore::NAME {
        served = first_response::<sqlite::SqliteStore>(dir, &name);
    }
    assert_eq!(served, Some(5));
    println!("ready");
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let [mode, option, dir] = args.as_slice()
        && mode == "child"
    {
        child(option, Path::new(dir));
        return;
    }
    let root = env::temp_dir().join(format!("state-store-experiment-{}", process::id()));
    fs::create_dir_all(&root).expect("create experiment directory");
    #[cfg(feature = "memory")]
    measure::<memory::MemoryStore>(&root);
    #[cfg(feature = "sqlite")]
    measure::<sqlite::SqliteStore>(&root);
    fs::remove_dir_all(&root).expect("remove experiment directory");
}
