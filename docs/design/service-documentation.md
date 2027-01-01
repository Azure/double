# Service documentation design

This page describes the intended design for finding a service, connecting a client, and checking what a local test can rely on. The [services page](../services.md) is the entry point. The [service registry](../services/services.yaml) defines service short names, and [`cargo xtask coverage`](../../xtask/src/coverage.rs) generates operation tables from pinned specifications. The design separates three kinds of page: the directory of services, the reference pages that every service has, and the how-to guides for each service's tasks.

## Principles for people and agents

People read these pages to decide whether to test locally, get a client working, or explain a failure. Coding agents read them to make the same decisions while writing, running, or reviewing a test. They use the same pages. An agent should be able to follow a documented procedure without reconstructing missing steps from the implementation, and a person should be able to see what the procedure establishes.

| Principle | Test of the design |
|---|---|
| Put the decision before the detail. | Can a reader tell from the directory and the top of the service page whether their scenario fits, before reading an operation table? Does each list start with what most readers need, and each long page with a summary a reader can stop at? |
| Give each question one predictable page. | Does every service have the same pages, with the same names and sections, in the same order? Does a reader who wants a fact find it without following steps, and a reader following steps find them without reading the reference? Can a reader who lands on any page get back to the root? |
| Write briefly, in the reader's terms. | Does each page outside **Operations** describe what an application sees through its client, such as a lock or a delivery count, rather than request fields or frames? Does each statement say one thing, within the [length limits](#keep-pages-short)? |
| Show working code first. | Does each procedure start from a stated point and end in a result the reader can observe? Does each sample open with a link to a test that runs and the command that runs it, before the text that explains it? |
| State the boundary and the evidence. | Can a reader tell an unsupported operation, a request check that doesn't carry out the operation, a passing released-client test, and a result compared with Azure apart? Does each difference from Azure cite its source? |
| Keep one source, and point machines at the data. | If a setting, pin, or result changes, is there one place to update it? Does the page summarize for a person and link the structured file, such as `suite.toml`, `pack.json`, or the registry, for every case, version, or run? Can an agent or a check read each exact value from data instead of Markdown? |

These are documentation tests for [Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people), [Support only proven behavior](principles.md#p3-support-only-proven-behavior), [Work with the clients customers ship](principles.md#p4-work-with-the-clients-customers-ship), [Least astonishment](principles.md#p15-least-astonishment), and [Don't repeat yourself (DRY)](principles.md#p14-dont-repeat-yourself-dry).

## Find a service

The [services page](../services.md) lists each service once by name, with a link to its root page and a short description of the local test scenarios it serves. Its tables have four columns: the status icon, the service, what a test can do in one sentence, and the listener that serves it. A service with a row on the [API coverage](../api-coverage.md) page shows the same icon. A service without a row shows 🟡 or ❌. Group entries that only check requests separately from emulators that carry out service operations. The **Not Emulated** section is separate from both groups and identifies its examples as a selection, so absence from that list says nothing about support.

The directory links to shared listener settings and to [API coverage](../api-coverage.md), the summary of the operation counts for each interface. It leaves service-specific startup and client settings to each service's **Connect a client** guide, and each service's operation count to its **Coverage** page.

## Use a service

Every service folder, `docs/services/<short>/`, where `<short>` is the service's name in the registry, has a root page, the same set of reference pages, and how-to guides for that service's tasks. Each page answers one question. A reader who has used one service's documentation knows where to look in the next one, and an agent can open the page it needs without reading the others.

The root page, `README.md`, has the service's name as its title and answers "Can I use this for my test?" It opens with what a test can do and the limits that rule a scenario out, then links the how-to guides, summarizes the emulated scenarios, and ends with the reference pages. [Page layouts](#page-layouts) gives its sections. Each list is ordered from the entry most readers need to the one fewest need.

### How-to guides

A how-to guide is a procedure for one task, from a stated starting point to a result the reader can observe. Every service has **Connect a client**, `connect.md`, first: the startup options, endpoints, and certificates every client needs, then the settings for each released client and version that the evidence covers, and the smallest procedure with an observable result. A request checker's guide instead says what it checks and what the client receives.

Add a guide for each further task a reader performs, such as **Seed test data**, `seed.md`, which creates or imports fictional state and reads it back, or the separate Git, pipeline, and agent tasks of Azure DevOps. Name the file and title after the task. The root page lists the guides after **Connect a client** in the order readers need them. A guide links to the reference pages for details and doesn't repeat them.

### Reference pages

Every service has these pages, with these file names, titles, and order, even when a page is short, so the layout never changes from one service to the next. They describe the service and change when the service changes.

| Page | Title | Question it answers | What it contains |
|---|---|---|---|
| `operations.md` | Operations | What can my test call, and what exactly does each request do? | One section for each interface, such as Resource Manager, the data plane, or a protocol, in tables rather than paragraphs. It links to **API** for the full inventory. |
| `coverage.md` | Coverage | Which operations of each interface does Azure Double implement? | One table for each interface, with one sentence on what it leaves out. Nothing else, so the full inventory never sits between a reader and the hand-written reference. |
| `differences.md` | Differences from Azure | Where can a test that passes locally fail in Azure? | One table row for each difference that an application can see: the feature, what Azure Double does, what Azure does, and the source behind it. |
| `clients.md` | Tested clients | Which clients are tested, and how do I check again? | One row for each released client language, with the client versions, links to the suite's `suite.toml` and case file, and the command that runs it. Then how to run the same cases against Azure. Then the generated coverage matrix. |

The matrix of cases by client sits on `clients.md` because the factory's documentation step and the [Portal catalog](../../portal/extensions/catalog/generate.mjs) read it from a page. It comes last, after the summary a person reads, for readers and checks that want every case. `clients.md` doesn't count cases or copy versions beyond the client table: `suite.toml` and the case file hold them.

Notes for contributors, such as how the code handles protocol frames and annotations, and answers that no run has compared with Azure, go in the `README.md` of the service's crate, next to the code, or of the service's code folder when it has no crate. Each answer not compared with Azure is a candidate for a case in the suite.

### Operation inventories

Each interface has its own table on **Coverage**, whatever carries it: HTTP APIs such as Resource Manager or Key Vault, Advanced Message Queuing Protocol (AMQP) 1.0 for Service Bus and Event Hubs, Git over HTTP and agent sessions for Azure DevOps, and the OAuth 2.0 and OpenID Connect endpoints of Microsoft Entra ID.

- An interface with a specification pinned in the registry gets the table that `cargo xtask coverage` generates from it.
- An interface without one gets a table with the columns Operation, Status, and Source, kept in `coverage.yaml` beside the page and rendered by `cargo xtask pages`. Each row names one operation as its client sees it, such as an AMQP management operation, a Git service, or a token request, and links the standard or Microsoft documentation that defines it.
- Each table lists every operation its source defines, including those Azure Double doesn't implement, so a reader sees the gaps as well as the support.
### Page layouts

Each page has these sections, in this order. A section whose table would be empty stays out, except on the reference pages, which every service keeps.

| Page | Sections | Tables and their columns |
|---|---|---|
| `README.md` | Opening paragraph<br>**How-to guides**<br>**Emulated scenarios**<br>**Reference** | Guide \| Task<br>Scenario \| What your test sees \| Tests \| (empty)<br>Page \| Answers |
| `connect.md` | Shared setup<br>**Connect a released client**, one subheading for each language | None; each language opens with **Sample:**, then **Configure the client**, then **What the sample does** as numbered steps |
| Other how-to guides | Steps from a stated starting point to an observable result | None required |
| `operations.md` | One section for each interface | For a resource-style interface:<br>Resource \| Create and update \| Read, list, and delete<br>Entity \| Setting \| Default \| Accepted<br>Field \| Value<br>Request \| Answer |
| `coverage.md` | One section for each interface, in the order of **Operations** | Generated from a pinned specification<br>Operation \| Status \| Source, for an interface without one |
| `differences.md` | One table | Feature \| Azure Double \| Azure \| Source |
| `clients.md` | **Languages**<br>Runs against Azure<br>**Cases by client**, the generated matrix | Language \| Clients \| Data \| Run<br>Generated |

The root page has no section of notes before its guides. Each fact that rules a local scenario out goes on the page that holds its kind: setup on **Connect a client**, limits and defaults in the **Settings** table on **Operations**, Azure's answers on **Differences from Azure**, and implementation notes in the service crate's `README.md`.

In **Emulated scenarios**, each row says in a few words what an application observes through its client, within the cell limit. The **Tests** cell links each test that runs the scenario, one per line. Each link's text is the test function's name with its file's extension, such as `test_peek.cs`, `test_topic.py`, or `topics_are_listed.rs`. A test that a title names instead of a function, such as a JavaScript `test("tags a build")`, uses the title with the extension, such as `tags a build.js`. The last column has an empty header, and its cell links the matching row of **Differences from Azure** with ⚠️ when Azure can differ.

In **Operations**, a resource-style interface has tables of its resources, its settings with their defaults and accepted values, its read-only fields, and its refused requests with their status codes. Other interfaces, such as a token endpoint, a query language, or a protocol, use the columns that fit them. A protocol's table leaves out a column whose value is the same on every row, such as the protocol or an API version of None, and says in a few words what the client does with each operation. Group refusals with the same answer into one row.

### Order languages

Wherever a page groups material or tests by client, use this order: .NET, Python, JavaScript, Java, Azure CLI, Rust, shell. This applies to the subheadings of `connect.md`, the links in a cell of the **Emulated scenarios** Tests column, and the rows of the **Languages** table on `clients.md`.

### Keep pages short

- A paragraph has at most 60 words. A longer one becomes a list or a table.
- A table cell shows at most 80 characters on each line, as the [cell length rule](../../xtask/src/content/cell_length.rs) checks. Say it in fewer words, or move the detail into a section below the table or into the crate's notes.
- Leave out what a test author doesn't act on: exact error texts that an application doesn't read, links to recordings in other repositories, and how the code handles escapes or frames. Those go in the crate's notes.
- When the standard pages make a small service longer than its source, keep each reference page to its table and cut the prose around it.

### Every page

Every page other than the root starts with a link back to the root and a sentence that says what it covers.

In a table cell that holds a list, such as client packages with their versions or links to data files, put each item on its own line with `<br>` instead of separating them with commas.

Put what applies to every client first, such as listener options, endpoints, and certificates. Then group material for a specific language under one shared heading, with a subheading for each language in the [language order](#order-languages). Give each language its own configuration, first procedure, and test mapping under its subheading, so a reader can follow one language without skipping past another. Open each language subheading with a link to a working sample, such as a test in an acceptance suite, and the command that runs it. Then explain the configuration and walk through what the sample does, step by step. A page with material for only one language still uses the shared heading and the language subheading, so a second language fits in without moving the first.

If Azure Double integrates an official emulator as well as providing its own, the root page says which implementation each scenario uses and links to [how to choose one](official-emulators.md#choose-the-implementation-at-start). Follow the [documentation instructions](../../.github/instructions/documentation.instructions.md#organize-pages-around-entities) for shared writing and organization rules.

## Count API coverage

Each service's tables sit in its `coverage.md`, as [Operation inventories](#operation-inventories) describes. The cross-service summary goes in [API coverage](../api-coverage.md) and explains what the numbers count. It has one row for each service with a pinned specification, which links the service's root page. The row counts the operations of the service's pinned specifications, and breaks that count down by pinned API, each linking its specification. A count covers only operations that satisfy the [coverage check](../xtask.md#cargo-xtask-coverage). It does not measure the whole service, assert compatibility with a released client, or show that a response matches Azure. Keep the specification version separate from the versions that the emulator accepts. Keep APIs without a pin outside the counts, and name the ones each row omits. A service without a pinned specification has no row. Each service's Coverage page holds the operation inventories of its APIs without a pin.

## Example: Azure Service Bus

The Service Bus root page opens with what a test can do:

> Test applications that send and receive [Azure Service Bus](https://learn.microsoft.com/en-us/azure/service-bus-messaging/service-bus-messaging-overview) messages locally. Create a namespace and a queue or topic through Azure Resource Manager, then use a released client to send to a queue or topic and receive from a queue or subscription.

The **How-to guides** section links Connect a client and Seed test data. Ten rows of **Emulated scenarios** follow, each linking its .NET and Python tests in one column, and the **Reference** section links Operations, Coverage, Differences from Azure, and Tested clients.

The rest of its material sits on these pages:

| Material | Page |
|---|---|
| Locks, redelivery, scheduling, dead-lettering, topic routing, and rules, in a few words each, in the client's terms | **Emulated scenarios** on the root page, each scenario linking to the tests in [Program.cs](../../tests/acceptance/service-bus/Program.cs) and [run.py](../../tests/acceptance/service-bus/python/run.py); each case's expected result is in [pack.json](../../tests/acceptance/service-bus/pack.json) for checks and agents |
| The listener's startup options and the .NET and Python client settings | `connect.md` |
| Creating and reading back fictional namespaces, queues, and messages | `seed.md`, a how-to guide |
| Namespace and queue responses, settings with their defaults, refused settings, and what a client does with each AMQP operation | `operations.md`, in one section for Resource Manager and one for AMQP |
| The generated Resource Manager table, and an AMQP table of sending, receiving, settlement, claims-based authorization, and each management operation, against the Service Bus AMQP documentation | `coverage.md` |
| One row for each difference from Azure that an application can see, such as messaging only over Advanced Message Queuing Protocol (AMQP) with shared access signatures, and sessions, transactions, and Microsoft Entra authentication for messaging outside the emulation | `differences.md` |
| The released clients, with links to [suite.toml](../../tests/acceptance/service-bus/suite.toml) and `pack.json`, then the generated matrix | `clients.md` |
| The AMQP fields of delivery and settlement, and the answers that no run has compared with Azure | `crates/azure-double-service-bus/README.md` |

Each table has its own count, so the Resource Manager count makes no claim about messaging, and the AMQP count none about namespaces.

## Record Azure's answers

Each row of **Differences from Azure** cites its source. A suite whose clients speak HTTP commits `azure-exchanges.json`, as the Storage and Key Vault suites do, and a row cites the case in it. A suite whose client sends and receives over AMQP, such as Service Bus or Event Hubs, can't, because a recording holds HTTP requests, and [Compared suites](../run-suites-against-azure.md#compared-suites) lists it as an exception. Its rows cite an issue or Microsoft documentation.

A later change can let such a suite commit its Azure report, `azure-report.json`, beside its `suite.toml`, so that its rows cite cases too. The report holds the commit, the region, the date, the client versions, and each case's outcome, and by design no subscription, tenant, namespace, or key. That change needs the [acceptance suite task](../../xtask/src/acceptance_suite.rs) to copy the report into the suite's folder after a complete run, to check it for names, keys, and encoded values as it checks a recording, and to fail when a committed report names a case the suite doesn't have.

## Generate and check the pages

The coverage task is the only writer of the tables generated from specifications, `cargo xtask pages` renders the other interfaces' tables from `coverage.yaml`, and the [registry](../services/services.yaml), [snapshot](../services/specs.json), route declarations, and test markers supply the data. It writes each service's table to `coverage.md` and the summary to [API coverage](../api-coverage.md). `cargo xtask pages` also runs the coverage task, so the one command writes every table of a coverage page, and `cargo xtask pages --check` fails on any stale one. The generated coverage matrix sits at the end of `clients.md`. The [coverage task](../../xtask/src/coverage.rs), the [factory coverage check](../../factory/checks/prompts/src/operations.rs), the [documentation check](../../factory/checks/prompts/src/docs.rs), and the factory prompts that tell agents where to put the tables, [build-the-fake](../../factory/prompts/service-build/build-the-fake.md) and [write-service-docs](../../factory/prompts/service-build/write-service-docs.md), follow the same layout.

The factory's documentation step writes a whole service folder, and its check reads every page in it: each operation in scope has its link on any page, each pinned client has its setting on `connect.md`, the screenshots appear on any page, and the demonstrations run in the order of the pages on the root page's **How-to guides** table. Keep the services page and service root URLs stable, and update every link to a heading that moves.

`cargo xtask service-docs <short>` writes a service folder from the [page templates](../../xtask/templates/service-docs) in [service_docs.rs](../../xtask/src/service_docs.rs), the full `cargo xtask lint-content` check runs the [service page rule](../../xtask/src/content/service_pages.rs) and the [test link rule](../../xtask/src/content/test_links.rs) on each registered service folder, and `cargo xtask test-links` rewrites a test link's stale line number, which the pre-commit hook asks for when a commit changes a file that a test link names.
