# Ambient conditions

An **ambient condition** is an input that a service reads from its surroundings instead of from a request, such as the current time, the caller's location, or the outcome of a sign-in policy. A failure that depends on an input a test can't control can't be reproduced, so [Tests control every input](principles.md#p7-tests-control-every-input) requires tests to control each ambient condition.

Each condition follows [the shared rule](#the-shared-rule). The [conditions table](#conditions) lists them, and each condition's own section defines its default, controls, limits, and checks. This page describes the intended design and links to the code for each part that's built. [Ambient sources](../ambient-sources.md) shows how to use and test the sources that are built.

## The shared rule

Each named environment has its own source for each condition.

### Defaults and overrides

The rule has these parts:

- **Host by default.** A condition follows the host where the host has a value. For example, the clock is running and follows the host system clock, and the location follows the host's configured location. A condition the host has no value for uses the environment's own value.
- **Environment override.** An explicit **override** desynchronizes one condition for one named environment until an operation rejoins the host value. Each operation applies to one environment.
- **Per-request setting.** A **per-request setting**, such as a setting for a single sign-in attempt, overrides the environment value for that request without changing the environment or the host.
- **Shared controls.** The CLI and portal use the same condition names and actions to set, override, and rejoin a value. Both update the same environment state, and service handlers read that value when producing responses. For example, setting an environment's location in the CLI changes the location shown in the portal and used in service responses.
- **Save and restore.** A snapshot records each condition's setting and value with service state and pending work. For example, a clock set to follow the host resumes from the host's current time after restore. A stopped, overridden clock returns to its saved instant, and an overridden location returns to its saved location. An environment saved with no injected faults restores with none applied. Restore reports these settings before a scenario starts.
- **Repeatable scenarios.** A scenario that needs repeatable results sets each condition it depends on. A scenario that uses system-synchronized defaults records the system values from its run.
- **Isolation.** Environments are isolated from each other and from parallel test runs, and [testing is hermetic](../factory/README.md#acceptance-environment).
- **Evidence.** The factory adds a condition for a service only when evidence shows that it changes a claim, an error, a response field, or other output a client sees. Inputs that change nothing a client sees stay out.

### Which value applies

For each request, a service uses the first of these values that applies:

1. A per-request setting
2. The environment's override
3. The host value, while the condition is system-synchronized
4. The environment's own value, when the host has no value

For a condition that has a host value, the environment's source changes as this diagram shows. A per-request setting applies in either state and changes neither.

```mermaid
stateDiagram-v2
    state "System-synchronized" as Synchronized
    [*] --> Synchronized: New environment
    Synchronized --> Overridden: Explicit override
    Overridden --> Overridden: Another explicit override
    Overridden --> Synchronized: Rejoin the host value
```

### Scope

Overrides and per-request settings change **modeled service behavior only**. They never change:

- Host settings, such as the clock, location, time zone, locale, or network
- Browsers or released clients
- Application token validators
- Certificate-validity checks
- Network timeouts
- The factory's execution budget

## Conditions

The table lists each condition, its default source, the levels where a test can override it, and what reads it.

| Condition | Examples | Default source | Override level | Read by |
|---|---|---|---|---|
| [Time](#time) | Current instant, running or stopped clock | The host system clock | Environment | Expiry, retention, scheduled work, and metric-evaluation windows |
| [Space](#space) | Location, Azure region, caller's network address | The host's configured location, the environment's own region, and the source address of the caller's connection | Environment, plus sign-in attempt or user default for the network address | Sign-in network claims and the instance metadata region |
| [Time zone and locale](#time-zone-and-locale) | Time zone, language, number and date formats | The host's configured time zone and locale | Environment | Outputs that evidence ties to them |
| [Randomness](#randomness) | Seeds for generated identifiers and random delays | The environment's own seed | Environment | Generated identifiers, random latency, and fault rates |
| [Latency](#latency) | Static or random delay, modeled profile, long-running operation duration | No added latency | Environment, targeted at one service, one plane, or one operation | Azure Double's own responses and long-running operations |
| [Faults](#faults) | Error responses, timeouts, dropped or reset connections, failed long-running operations | No faults | Environment, targeted at one service, one plane, or one operation | Azure Double's own control-plane and data-plane responses |
| [Identity and sign-in conditions](#identity-and-sign-in-conditions) | Tenants, principals, account standing, guest status, group count, authentication method, session lifetime, multifactor and Conditional Access outcomes | The environment's own identities | Environment, plus sign-in attempt or user default | [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) tokens and errors, and [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) group reads |
| [Device state](#device-state) | Enrollment and compliance | The environment's own device records | Environment, plus sign-in attempt or user default for the Conditional Access outcome | [Conditional Access](https://learn.microsoft.com/en-us/entra/identity/conditional-access/overview) outcomes |
| [Injected signals](#injected-signals) | Timestamped metric samples | No samples | Environment, through the test-control API | Monitoring rule evaluations, such as metric alert rules |

## Time

The **clock** supplies time to Azure Double's service behavior. Tests control it to reproduce expiry, retention, scheduled work, and metric-evaluation windows without changing the host clock. By default, the **clock is running and follows the host system clock**.

### Clock modes

A clock is in one of these modes.

| Mode | Time |
|---|---|
| **System-synchronized** (default) | The host system's current UTC time. The clock runs and follows system-clock adjustments. |
| **Overridden, running** | Advances from an explicit UTC instant. A monotonic elapsed-time source sets the rate, so host-clock adjustments don't change it. |
| **Overridden, stopped** | Stays at the selected UTC instant until Set changes it or Run resumes it. |

### Clock operations

A clock **override** explicitly desynchronizes the clock from the host until **Synchronize** rejoins the host value. The clock has these operations.

| Operation | Effect | Resulting source |
|---|---|---|
| **Read** | Returns the current instant and mode. | Unchanged |
| **Set** | Sets the clock to any UTC instant, forward or backward, and keeps its current running or stopped mode. | Clock override |
| **Stop** | Records the current instant and stops advancement. | Clock override |
| **Run** | Resumes the current source: system time when synchronized, or advancement from the recorded instant when overridden. | Unchanged |
| **Synchronize** | Follows the host system clock and resumes running. | System time |

When Set changes a running clock, its monotonic anchor starts at the selected instant.

### Scheduled evaluations

Service code reads the clock when it evaluates time-dependent rules. When time moves forward, each newly due scheduled evaluation runs in order at its scheduled instant, and the operation completes those evaluations before it returns. Time moves forward through:

- **Set** to a later instant, including one beyond several evaluation boundaries
- A forward system-clock jump
- **Synchronize**
- Restore of a system-synchronized clock

**Moving time backward** keeps scheduler progress and completed effects. It doesn't reverse resource mutations or retract notifications, and crossing a completed evaluation's instant again doesn't repeat that evaluation.

**Restoring an earlier snapshot** restores that snapshot's service state, clock, and scheduler progress, including its pending work.

### Saving and restoring time

A snapshot stores the clock's source as this table shows.

| Source when saved | Saved value | After restore |
|---|---|---|
| System-synchronized clock | The setting to follow the host; no saved timestamp | Follows the host's current time. |
| Overridden, running clock | The current UTC instant | Runs from the saved instant with a fresh monotonic anchor. |
| Overridden, stopped clock | The selected UTC instant | Stays stopped at the saved instant. |

### Released clients

**Released clients use their own clocks** for token expiry and refresh. A released client is an unmodified SDK, browser, or application. Certificate-validity checks also use time outside Azure Double's control, so advancing issuer time can't show expiry or refresh in those components.

- **Successful authentication** scenarios use system-synchronized time unless they require an override. An overridden starting instant stays compatible with current client time.
- **Client-expiry** tests use short-lived tokens and bounded real waits that account for the client's refresh margins. They keep the validation that [Work with the clients customers ship](principles.md#p4-work-with-the-clients-customers-ship) requires enabled.
- **Environment restore** doesn't include a client token cache, browser session, or external clock, so the client can treat a saved token as expired.
- **Exact replay** of time-dependent service behavior uses stopped time and sets the clock to each required instant. The scenario controls its client state separately.

### Time checks

Tests cover each rule in this section. **Clock-component tests** inject a system-time source and never change host settings. **Released-client tests** leave client clocks and security checks unchanged. The tests include these cases:

- A new environment follows changes to host system time. Changing one environment's time leaves other environments and the host clock unchanged.
- Boundary tests cover the instants immediately before, at, and after each modeled deadline.
- Setting the clock once to an instant beyond several scheduled evaluations produces the same service-state transitions as setting it to each boundary in order.
- Backward time movement is tested through both Set and the system clock.
- Forward time movement is tested through each path in [Scheduled evaluations](#scheduled-evaluations), including synchronized restore of work saved as pending.
- Each source in the [Saving and restoring time](#saving-and-restoring-time) table round-trips with service state and pending work.
- Restoring stopped time and service state reproduces the scenario's time-dependent service outcomes when client inputs and state are controlled.
- A released-client authentication test distinguishes issuer expiry from the client's own expiry and refresh, including tokens that expire between save and restore.

## Space

Space covers where the environment and its callers are: the **location**, the **Azure region**, and the caller's **network address**. Each part has its own default.

### Location

The **location follows the host's configured system location**. Azure Double reads the configured value and performs **no external location lookup**. When no location is configured, the environment **reports no system location** and doesn't infer one.

A location **override** explicitly desynchronizes the location from the host until **Use system location** rejoins the host value. The location has these operations.

| Operation | Effect | Resulting source |
|---|---|---|
| **Set location** | Selects an explicit location for the environment. | Location override |
| **Use system location** | Follows the host's configured location. | System location |

A snapshot stores the location's source as this table shows.

| Source when saved | Saved value | After restore |
|---|---|---|
| System-synchronized location | The setting to follow the host; no saved location | Follows the host's current location. |
| Overridden location | The selected location | Uses the saved location. |

Which service outputs read the location is an open point, and the factory adds each one only with evidence.

### Region

Azure Double reads no Azure region from the host, so the region uses the environment's own value, and a test can set it for the environment. The [Azure Instance Metadata Service](https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service?tabs=linux) reports the region as `compute.location`, which Microsoft documents as the Azure region the VM runs in, alongside machine identity such as `name`.

A resource's own `location`, which a request sets, is request data and stays outside this condition.

The region a new environment reports before a test sets one is an open point.

### Network address

By default, the network address is the **source address of the caller's connection** as Azure Double receives it from the host network. For a client on the same machine, that address is a loopback or container-network address.

Microsoft Entra ID carries the sign-in address in the `ipaddr` claim, and `in_corp` signals a sign-in from the tenant's multifactor authentication trusted IPs, as the [optional claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/optional-claims-reference) documents. A test can set the address for the environment, for one sign-in attempt, or as a default for a user, and the per-attempt setting wins.

Conditional Access determines a user's location from the public IP address or from GPS coordinates that the [Microsoft Authenticator](https://learn.microsoft.com/en-us/entra/identity/authentication/concept-authentication-authenticator-app) app provides, as the [network conditions reference](https://learn.microsoft.com/en-us/entra/identity/conditional-access/concept-assignment-network) documents. A test sets the Conditional Access location outcome directly as a [sign-in condition](#identity-and-sign-in-conditions).

Whether a test sets `in_corp` directly or through the tenant's trusted IPs, and whether Azure Double evaluates Conditional Access named locations against the address, are open points.

### Space checks

**Location-component tests** inject a system-location source and never change host settings. The tests include these cases:

- A new environment follows changes to the host's configured location. Changing one environment's location leaves other environments and the host's location unchanged.
- With no configured location, the environment reports no system location and makes no external lookup.
- Each source in the [location](#location) save table round-trips with service state and pending work.
- An instance metadata request returns the environment's region in `compute.location`.
- Two sign-ins that differ only in network address produce the documented `ipaddr` and `in_corp` difference when the app registration requests those claims.

## Time zone and locale

The **time zone** and **locale**, including language and number and date formats, follow the host's configured values by default. A test can override each one for an environment, and an operation rejoins the host value. Save and restore follow [the shared rule](#defaults-and-overrides).

The time zone never changes the clock's UTC instant. A value that a request carries, such as an `Accept-Language` header, is request data and stays outside this condition.

Which service outputs read the time zone or locale is an open point, and the factory adds each one only with evidence.

**Checks.** Tests cover these cases:

- A new environment follows changes to the host's time zone and locale, and an override leaves the host settings and other environments unchanged.
- Changing an environment's time zone leaves the clock's UTC instant unchanged.

## Randomness

Generated identifiers, random latency draws, and fault-rate draws come from the environment's **seed**. A new environment draws its own seed and reports it, and a test can set the seed for an environment.

A scenario that uses the environment's own seed records the reported seed from its run. A rerun that sets the recorded seed and sends the same requests in the same order reproduces the generated values. Concurrent requests can arrive in a different order, so a scenario that depends on generated values sends those requests in a fixed order.

A snapshot stores the seed and the position in its sequence. A restored environment continues from that position, so it never repeats an identifier that its saved state holds.

The seeds that the factory's generated tests record are separate, as [reference models and generated tests](../factory/README.md#reference-models-and-generated-tests) describes.

**Checks.** Tests cover these cases:

- Two environments with the same seed that receive the same requests in the same order generate the same identifiers and random delays.
- A rerun with a recorded seed reproduces the generated values from the original run.
- A restored environment generates no identifier that its saved state already holds.

## Latency

By default, Azure Double adds no latency. A test sets latency for an environment, and it applies only to **Azure Double's own responses**.

A [delay fault rule](../management.md#slow-requests-down), in [faults.rs](../../crates/azure-double/src/faults.rs), holds a set number of matching requests for a static time. The rest of this section isn't built: targets, percentile and random delays, modeled profiles, long-running operations, and saving latency settings with the environment.

**Targets.** A latency setting applies to a bucket: the whole environment, one service, the **control plane** or the **data plane** of one service, or one operation. When settings overlap, the **narrower setting wins**.

**Set values.** A setting is a static or random delay, set as a target P50, P75, and P90, or as a minimum and maximum. The portal and CLI check that related entries are consistent: the percentiles rise from P50 through P75 to P90, and the minimum stays at or below the maximum. When entries aren't consistent, the portal and CLI adjust them and show what changed, as [values](values.md) requires. A random delay draws from the environment's [seed](#randomness). Added latency passes in real time, so it advances service time only while the clock runs.

**Modeled latency.** In place of its own values, a test can select a **modeled profile** for an operation. A modeled profile comes from measurements of the real service, and Azure Double records the source of each profile.

**Long-running operations.** The time an asynchronous operation takes to reach its final state counts as latency. For example, an [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) resource's `provisioningState` stays at an in-progress value, such as `Accepted` or a storage account's `Creating`, for the modeled duration, and a client that polls the operation sees that value until the operation finishes. The [asynchronous operations reference](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations) documents polling and the in-progress and final values, and the [storage account reference](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/get-properties) lists `Creating`. Reaching the final state is a time-dependent rule, so it follows service time, as [scheduled evaluations](#scheduled-evaluations) describes.

**Thresholds.** Injected latency doesn't count toward the 500 ms and 5000 ms response thresholds in [values](values.md#values), which apply to Azure Double's own processing.

Latency never changes the host network, other traffic, or a client's own timeouts. A delay longer than a client's timeout produces that client's own timeout behavior. Latency settings save and restore with the environment, as [the shared rule](#defaults-and-overrides) describes.

**Checks.** Tests cover these cases:

- Measured response times over a sample of requests follow the latency profile that a scenario sets.
- Measured response times for an operation follow the modeled profile that a test selects for it.
- A long-running operation stays in progress for its modeled duration, and a client that polls it sees the in-progress value until it reaches its final state.
- An entry where P90 is below P50 is corrected to a consistent set, and both the portal and the CLI show what changed.
- Traffic that doesn't go to Azure Double keeps its normal timing.

## Faults

A **fault** makes a request fail the way the real service can fail. The category is broad: it covers the **control plane**, meaning Azure Resource Manager requests, and the **data plane** of every service. By default, Azure Double injects no faults.

A fault takes one of these kinds.

| Kind | What the client sees |
|---|---|
| **Error response** | A status that the service's contract defines, such as `503 Service Unavailable`, `429 Too Many Requests` with `Retry-After`, or `500 Internal Server Error`, with a body in that service's documented error format. For Azure Resource Manager, the body is an `error` object with `code` and `message`. |
| **Timeout** | No response arrives within the client's own time limit. |
| **Dropped or reset connection** | The connection closes or resets before a complete response arrives. |
| **Failed asynchronous operation** | A long-running operation ends in `Failed` or `Canceled` with the documented `error` object. |

The [throttling reference](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/request-limits-and-throttling) documents `429` with a `Retry-After` value in seconds. The [asynchronous operations reference](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations) documents the `Failed` and `Canceled` final states and their `error` object, and the [storage account reference](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/get-properties) shows a provider's error body with `code` and `message`.

**Targets.** A fault setting uses the same targets as [latency](#latency): the whole environment, one service, one plane, or one operation. The narrower setting wins.

**Frequency.** A fault applies to every matching request, to the next N matching requests, or at a rate between 0 and 1. A rate draws from the environment's [seed](#randomness), so a rerun with the same seed and the same requests in the same order fails the same requests.

**State.** A fault leaves service state unchanged unless the service's contract says a failed request can partly apply. A test that injects a `503` on a create sees no resource afterward.

**Combined with latency.** A request can wait for its added latency and then fail.

Faults apply only to Azure Double's own responses and never change the host network. Fault settings save and restore with the environment, as [the shared rule](#defaults-and-overrides) describes, including how many of the next N matching requests remain.

Which partial-application cases each service's contract allows is an open point. Whether a fault can target one request by a client-supplied header or request identifier is an open point.

**Checks.** Tests cover these cases:

- An injected `503` reaches a released Azure SDK client as the documented error, on both the control plane and the data plane.
- A released Azure SDK client's own retry policy honors the `Retry-After` value of an injected `429`.
- A fault rate with a fixed seed fails the same requests in two runs.
- A create that fails with an injected fault leaves no resource.
- An injected timeout and an injected reset connection surface in the client as its documented transport errors.

## Identity and sign-in conditions

Tenants and their principals are emulated, so the host has no value for them. They're environment state that a test creates or imports.

Each sign-in condition in this table changes what a client sees, as Microsoft documents.

| Condition | What the client sees | Source |
|---|---|---|
| **Account standing**, such as a disabled account | A sign-in error, such as `AADSTS50057` for a disabled account | [AADSTS50057](https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/app-integration/error-code-aadsts50057-user-account-is-disabled) |
| **Guest status** | `acct` is `1` for a guest and `0` for a member | [Optional claims](https://learn.microsoft.com/en-us/entra/identity-platform/optional-claims-reference) |
| **Group count** | `groups`, or past 200 groups in a JWT, `_claim_names` and `_claim_sources` in its place, so the app reads membership from Microsoft Graph | [Groups overage](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference#groups-overage-claim) |
| **Authentication method** | `amr` lists the methods and includes `mfa` only after the user completes multifactor authentication. `acrs` lists the authentication context IDs the bearer satisfies. `auth_time` gives the time of authentication. | [Optional claims](https://learn.microsoft.com/en-us/entra/identity-platform/optional-claims-reference) |
| **Session lifetime** | `sid`, and expiry that the token lifetime policy sets. Access tokens last 60 to 90 minutes by default. | [ID token claims](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference), [token lifetimes](https://learn.microsoft.com/en-us/entra/identity-platform/configurable-token-lifetimes) |
| **Sign-in network** | `ipaddr` and `in_corp`, as [network address](#network-address) describes | [Optional claims](https://learn.microsoft.com/en-us/entra/identity-platform/optional-claims-reference) |
| **Multifactor and Conditional Access outcome**, including outcomes for device state, location, and risk | `interaction_required`, an `AADSTS` diagnostic error, or a claims challenge: HTTP 401 with `error="insufficient_claims"` and a `claims` value that the client sends in its next authorization request | [Error codes](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes), [claims challenge](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge) |

A test sets each sign-in condition for **one sign-in attempt** or as a **default for a user**, and the **per-attempt setting wins**. A user default is environment state, so it saves and restores. A per-attempt setting changes neither the user default nor the environment. With no setting, a sign-in uses the environment's records for the user and applies no Conditional Access outcome.

**Optional claims** appear only when the app registration requests them. Claims that Microsoft documents as always present in v1.0 tokens, such as `amr` and `ipaddr`, appear in v2.0 tokens only on request.

Token lifetimes use service time. Released clients judge expiry with their own clocks, as [released clients](#released-clients) describes.

The default authentication method, and how a test aims a setting at one attempt from an unmodified client, are open points.

**Checks.** Tests cover these cases:

- For each condition, two sign-ins that differ only in that condition produce the documented difference, set once through the portal and once through the CLI with the same names.
- A per-attempt setting overrides the user's default and leaves the default unchanged.
- A user in more groups than a token can carry receives the overage claims in place of `groups`, and a released web app reads that user's membership from Azure Double's Microsoft Graph and authorizes correctly.
- A v2.0 token carries an optional claim only when the app registration requests it.
- A claims challenge's `claims` value reaches the client's next authorization request.

## Device state

**Enrollment** and **compliance** live in the environment's device records. Device records belong to the environment's emulated tenants, so the host has no value for them, and Azure Double never reads the host's own enrollment or compliance. Device records are service state, so they save and restore with the environment.

Microsoft Entra ID evaluates device claims from the [Primary Refresh Token](https://learn.microsoft.com/en-us/entra/identity/devices/concept-primary-refresh-token) to enforce Conditional Access. In Azure Double, device state reaches a client as a Conditional Access outcome: an error or an interaction request. A test sets that outcome for one sign-in attempt or as a user default, as [identity and sign-in conditions](#identity-and-sign-in-conditions) describes.

Whether Azure Double derives the Conditional Access outcome from device records is an open point, and no Microsoft source documents when an app token carries `deviceid`.

**Checks.** Tests cover these cases:

- Two sign-ins that differ only in the device outcome produce the documented error or interaction request.
- Device records round-trip with the environment's service state.
- The host's own enrollment and compliance never change an outcome.

## Injected signals

An **injected signal** is a timestamped sample, such as a metric value, that a service evaluates. A test supplies samples through the test-control API. By default, an environment has no samples.

A service evaluates samples at each [scheduled evaluation](#scheduled-evaluations), using service time. Samples are service state, so they save and restore with the environment.

The [monitoring example](../factory/README.md#state-ambient-conditions-and-asynchronous-behavior) shows an [Azure Monitor metric alert rule](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/alerts-overview) that evaluates supplied samples.

**Checks.** The monitoring example's scenarios, including suppression and stateful recovery, are the checks for injected signals. Samples also round-trip with save and restore.

## Required checks

Each condition's section lists its own checks. These checks apply to all conditions:

- **Host settings never change.** Component tests inject host-value sources, and no test changes a host setting.
- **Isolation.** Changing a condition in one environment leaves other environments, parallel test runs, and the host unchanged.
- **Precedence.** A per-request setting applies to its request only, overrides the environment value, and leaves the environment unchanged. For latency and faults, a setting for a narrower target wins over a broader one.
- **Save and restore.** A host-following clock uses the host's current time after restore; an overridden clock and location use their saved values. Service state and pending work restore with these settings.
- **Shared controls.** Setting an environment's location in the CLI updates the location shown in the portal, and service responses use that location.
- **Coverage.** Each factory run's coverage matrix lists each condition a service reads, the response field, claim, or error it changes, with a source, and the scenarios that exercise it.
