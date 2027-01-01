# Ambient sources

The `azure-double-ambient` crate in [`crates/azure-double-ambient`](../crates/azure-double-ambient) holds the sources that Azure Double services read for ambient conditions: the current time, the location and network address, and generated identifiers. Contributors use these sources when they write service behavior that depends on an ambient condition, and when they test that behavior. [Ambient conditions](design/ambient-conditions.md) defines each condition, its default, and its operations.

## Environments and sources

Each named environment holds one value of each source. By default, the clock and the location follow the host, and the network address follows the caller's connection. The region has no host value, so it starts unset, and each environment draws its own seed. An override in one environment changes neither the host nor another environment. The sources hold no global state and no locks, as [No locks](design/principles.md#p9-no-locks) requires. The code that creates an environment holds its sources and passes them, or the values they produce, to the code that reads them.

The crate has one module for each source.

| Source | Types | Supplies |
|---|---|---|
| [Time](#time) | `Clock`, `SystemClock`, `HostTime`, `ClockMode`, `ClockReading`, `Deadline` | The current instant, and the deadlines it's compared with |
| [Space](#space) | `Space`, `Location`, `Region` | The location, the Azure region, and the caller's network address |
| [Randomness](#randomness) | `Randomness` | Generated identifiers, such as object, tenant, and client identifiers |

## Time

Service code reads time only from an environment's `Clock`. The workspace's [Clippy configuration](../clippy.toml) rejects `SystemTime::now` and `Instant::now`, so a test controls every instant that a service sees, as [Tests control every input](design/principles.md#p7-tests-control-every-input) requires.

These types make up the time source.

| Type | Purpose |
|---|---|
| `SystemClock` | Reads the host system clock and the host monotonic clock. Service code reads the host clocks only through it. A process creates one `SystemClock` and passes copies, which share one monotonic origin. |
| `HostTime` | One reading of the host clocks: the system time and the monotonic time elapsed since the reader's origin. |
| `Clock` | One environment's clock. A new clock is system-synchronized. Each operation takes a `HostTime` value instead of reading the host. |
| `ClockReading` | The instant and the `ClockMode` that `Clock::read` returns. |
| `Deadline` | An instant, such as a token's `exp` or `nbf`, that's reached at that instant and stays reached afterward. |
| `ServiceClock` | The one clock an instance shares with every provider and the `azure-double time` commands. Each clone reads and changes the same `Clock`, which a versioned `Store` holds, so a change never takes a lock. |

The `Clock` methods implement the [clock operations](design/ambient-conditions.md#clock-operations) in the design.

| Method | Clock operation |
|---|---|
| `read(host)` | Read |
| `set(instant, host)` | Set |
| `stop(host)` | Stop |
| `run(host)` | Run |
| `synchronize()` | Synchronize |

A running override advances at the rate of the host monotonic clock, so a host system-clock adjustment changes only system-synchronized clocks. A stopped clock returns the same instant on every read, so a test that needs an exact instant stops the clock and sets it.

A deadline is reached at its instant. That matches [RFC 7519](https://www.rfc-editor.org/rfc/rfc7519#section-4.1.4), which rejects a token on or after its `exp` instant and before its `nbf` instant. Service code that checks a token's lifetime reads the environment's clock once, with a fresh host reading, and compares that instant with both deadlines.

```rust
use azure_double_ambient::{Clock, Deadline, SystemClock};

fn is_within_lifetime(clock: &Clock, host_clock: SystemClock, nbf: Deadline, exp: Deadline) -> bool {
    let now = clock.read(host_clock.now()).instant;
    nbf.is_reached(now) && !exp.is_reached(now)
}
```

A running instance's service code reads a `ServiceClock` instead of holding a `Clock`. `ServiceClock::now` reads the clock with a fresh host reading, and `set`, `stop`, `run`, and `synchronize` apply the clock operations to the shared clock and return its reading and version. A change that names the version it read applies only at that version, and answers `StaleClock` otherwise; a change that names none retries against the latest version until it applies. [Service time](management.md#service-time) describes the commands and routes that call them, and [Read the service time](providers.md#read-the-service-time) how a provider takes the clock.

### Test time-dependent behavior

Tests construct `HostTime` values instead of reading the host. A test moves host time forward or backward, or advances the monotonic clock alone, without changing the host clock.

1. Create the environment's `Clock` with `Clock::default()`, and set or stop it when the scenario needs an override.
2. Pass a constructed `HostTime` to each operation. To follow the host, change its `system` field. To advance a running override, change its `monotonic` field.
3. Express each expiry as a `Deadline`, and check the instants one nanosecond before the deadline, at the deadline, and one nanosecond after it.
4. Check each deadline in each clock mode that the behavior supports. `Clock::read` returns the mode with the instant.

The tests in [`crates/azure-double-ambient/tests`](../crates/azure-double-ambient/tests) follow these steps.

### Real waits

Code that bounds a real wait, such as a test's limit on how long a child process runs, measures elapsed host time. Overrides never change [network timeouts or the execution budget](design/ambient-conditions.md#scope). That code reads the host clock directly under a narrowly scoped `#[expect(clippy::disallowed_methods, reason = "...")]` attribute whose reason names the wait.

## Space

Service code reads where the environment and its callers are from the environment's `Space`: the location, the Azure region, and the caller's network address, as [Space](design/ambient-conditions.md#space) in the design describes. `Space` reads only the values passed to it. It reads nothing from the host and makes no external location lookup.

| Part | Default | Override | Rejoin |
|---|---|---|---|
| Location | `location(host)` returns `host`, the host's configured location, or `None` when the host has no configured location. | `set_location(location)` | `use_system_location()` |
| Region | `region()` returns `None` until a test sets a region. | `set_region(region)` | The region has no host value to rejoin. |
| Network address | `network_address(connection, request)` returns `connection`, the source address of the caller's connection. | `set_network_address(address)` | `use_connection_address()` |

The caller of `location(host)` passes the host's configured location each time it reads, so the location follows changes on the host.

For one request, such as a sign-in attempt, the caller passes the address set for that request as `request`. The request's address wins over the environment's override, and the override wins over the connection's address. Reading the address doesn't change the environment. Service code that reports a caller's address, such as in a token's `ipaddr` claim, reads it from `network_address`.

The running server offers its one `Space` to services as the `SPACE` platform handle, defined in [registry.rs](../crates/azure-double-provider/src/registry.rs). `azure-double start` reads the environment's address from [`AZURE_DOUBLE_NETWORK_ADDRESS`](start-azure-double.md#choose-the-callers-address-that-services-report). [Key Vault's declaration](../crates/azure-double-keyvault/src/declaration.rs) requires the handle and reports the address in `x-ms-keyvault-network-info`.

These steps test location-dependent behavior without changing host settings.

1. Create the environment's `Space` with `Space::default()`.
2. Pass a constructed `Location` as the host's configured location, or `None` for a host with no configured location. To follow a change on the host, pass the changed value.
3. Override the location in one environment, and check that other environments still report the host's value.

## Randomness

Generated values, such as object identifiers, come from the environment's `Randomness`. A new environment draws its own seed and reports it, and a test sets the seed so that a rerun reproduces the generated values, as [Randomness](design/ambient-conditions.md#randomness) in the design describes.

| Method | Purpose |
|---|---|
| `Randomness::new()` | Creates the source for a new environment, with a seed derived from the standard library's randomly keyed hasher. |
| `Randomness::from_seed(seed)` | Creates a source that starts the sequence for `seed`. |
| `seed()` | Returns the seed, so a scenario can record it. |
| `set_seed(seed)` | Restarts the environment's sequence from `seed`. |
| `stream(name)` | Returns the source for the sequence that `name` names under the seed, so each service draws its own identifiers and one service's requests don't change another's. |
| `next_guid()` | Returns the next generated identifier as a `Guid`. |
| `Randomness::guid_at(seed, position)` | Returns the identifier at `position` for `seed` without a source to step. The seed and the position stay separate inputs to a 128-bit permutation, so different pairs give different values before the version and variant bits are set. Setting those bits drops six bits, so different pairs can still give the same identifier. Graph's request identifiers use it. |

A generated `Guid` carries the version and variant bits of a random UUID, as [RFC 9562](https://www.rfc-editor.org/rfc/rfc9562#name-uuid-version-4) defines them. The `Guid` type and its text, 32 lowercase hexadecimal digits in groups of 8, 4, 4, 4, and 12, separated by hyphens, live in [azure-double-guid](../crates/azure-double-guid/src/lib.rs), the one place where the shipped crates parse and format GUIDs, so generating one stays separate from reading and writing one.

A `Sequence` holds a seed and a position, and many threads draw `Randomness::guid_at` identifiers from it, each at the next position.

The running server offers the environment's `Randomness` to services as the `RANDOMNESS` platform handle, defined in [registry.rs](../crates/azure-double-provider/src/registry.rs). Each service's declaration requires the handle and takes its own `stream`, so a running server draws no identifiers from the host. [`azure-double start` reads the seed from `AZURE_DOUBLE_RANDOM_SEED`](start-azure-double.md#reproduce-generated-identifiers), draws one without it, and reports it as `seed` with `--output json`.

The sequence comes from the SplitMix64 algorithm. The same seed gives the same values in the same order, and anyone who knows the seed can predict every value. Keys, secrets, and any other value that must be unpredictable never come from `Randomness`. Code that generates them reads the operating system's random source through `ring::rand::SystemRandom`, under a narrowly scoped `#[expect(clippy::disallowed_methods, reason = "...")]` attribute whose reason names the key or secret. Identifiers, such as a response's request identifier, aren't secrets, so they come from a seed.

The [Clippy configuration](../clippy.toml) rejects calls to the unseeded sources it lists: `RandomState::new`, the `rand` crate's thread and operating-system generators, `getrandom`, and the `uuid` crate's `new_v4` and time-based constructors. Clippy can't reject a source that the configuration doesn't list, and an `#[expect]` attribute on a function covers every call in that function that the same lint flags. Scope each exception to the smallest item that needs the host source. Review all banned calls inside it. `Randomness::new` is the one function that draws a seed from the host.

A test in [`seeded_randomness.rs`](../crates/azure-double-ambient/tests/seeded_randomness.rs) compares the identifiers for one seed with reference values computed outside Azure Double, so a change to the algorithm fails the build.

These steps reproduce the generated identifiers of a scenario.

1. Run the scenario and record the environment's `seed()`.
2. Rerun the scenario with `Randomness::from_seed` or `set_seed` and the recorded seed, and send the same requests in the same order.
3. Check that the rerun generates the same identifiers as the first run.

## Configuration and the environment

Service code reads configuration only from what the instance declares, and the executable reads it once, when it starts, and passes the values to the code that uses them. It comes from two entry points:

- The library's code reads the command-line arguments that `azure-double start` parses, and the process environment variables that the `Environment` type in [`crates/azure-double/src/environment.rs`](../crates/azure-double/src/environment.rs) names. A test passes its own `Environment` and arguments instead of changing the test process's environment, so two tests never share a variable.
- Microsoft Graph still lives in the executable rather than the library, so `graph_settings` in [`crates/azure-double/src/main.rs`](../crates/azure-double/src/main.rs) reads its two settings, `AZURE_DOUBLE_GRAPH_AUTHORITY` and `AZURE_DOUBLE_GRAPH_SEED`, and passes them to Graph's declaration. The [Graph settings table](services/graph/routes.md#local-authentication) describes them. A test passes Graph its own settings.

The Clippy configuration rejects calls to `std::env::var`, `var_os`, `vars`, `args`, `temp_dir`, `home_dir`, and `current_dir`, except in the functions that hold an exception. The two entry points above hold one each. Code outside the services reads them under an `#[expect]` attribute, scoped to the smallest item that needs the source, whose reason names the source:

- A build script reads the configuration Cargo declares in its environment variables, in one function such as `cargo_directory` in [`crates/azure-double/build.rs`](../crates/azure-double/build.rs).
- A test's scratch directory lives in the system's temporary directory, which the test harness owns. An `xtask` test, or a factory test that includes the same file, makes its directory with `Scratch` in [`xtask/tests/support/scratch.rs`](../xtask/tests/support/scratch.rs), which holds the exception, so the test needs none of its own. Dropping the `Scratch` removes the directory, also when an assertion fails, and discards a failure to remove it. A test that must fail when it leaves its directory behind ends with `Scratch::remove`, which returns that failure.
- Contributor tooling, such as `xtask`, reads its own command line and environment, which are its configuration interface.

To add an environment variable for the library's code, add a `Variable` to `environment.rs` and read it with `Environment::get`. To add a setting for Microsoft Graph, read it in `graph_settings`, add it to Graph's `Settings`, and list it in the Graph settings table. Graph's settings move to `environment.rs` when Graph becomes its own crate.

## Test the sources

The crate's integration tests in [`tests`](../crates/azure-double-ambient/tests) check that each source follows the host by default, that an override stays in one environment, and that a seed reproduces its identifiers. The doc examples in the crate's source run as tests too.

1. Open a terminal at the repository root.
2. Run the crate's tests:

   ```shell
   cargo test --locked -p azure-double-ambient
   ```

3. Check that every test target reports `test result: ok` and that the command exits with status 0.

The output of a passing run, shortened at the `...` line, ends with the seeded-randomness tests and the doc examples:

```console
$ cargo test --locked -p azure-double-ambient
   Compiling azure-double-ambient v0.1.0 (/tmp/work/crates/azure-double-ambient)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.40s
...
     Running tests/seeded_randomness.rs (target/debug/build/azure-double-ambient/b8f2da52262b1088/out/seeded_randomness-b8f2da52262b1088)

running 6 tests
test different_seeds_give_different_identifiers ... ok
test identifiers_match_reference_values ... ok
test new_environments_draw_different_seeds ... ok
test recorded_seed_reproduces_identifiers ... ok
test same_seed_gives_same_identifiers ... ok
test identifiers_are_version_4_guids ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests azure_double_ambient

running 4 tests
test crates/azure-double-ambient/src/space.rs - space::Space (line 52) ... ok
test crates/azure-double-ambient/src/randomness.rs - randomness::Randomness (line 13) ... ok
test crates/azure-double-ambient/src/time.rs - time::Clock (line 69) ... ok
test crates/azure-double-ambient/src/time.rs - time::Deadline (line 185) ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

all doctests ran in 0.22s; merged doctests compilation took 0.21s
$ echo "exit $?"
exit 0
```
