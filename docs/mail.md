# Mail

Azure Double has a fake email system. Code that has something to tell a person, such as an alert that fired, sends a message to the *mailbox*, and the message lands in the *inbox* of each recipient's email address. A test or a provider reads the inboxes through the Rust `Mailbox`: it lists an inbox in pages, reads, marks, and deletes messages the way a mail client does, and fills the inboxes from a JSON document and exports them as one. Nothing leaves the machine: the mailbox speaks no Simple Mail Transfer Protocol (SMTP), opens no connection, and sends no real mail.

This page describes the Rust contract of the [`azure-double-mail` crate](../crates/azure-double-mail), which is a library. The crate also has `Mail`, a [provider](providers.md) that declares the mailbox's management operations, which [The `Mail` provider](#the-mail-provider) lists. The `azure-double` program creates the mailbox and serves `Mail` through the crate's [declaration](registry.md), and [Azure Communication Services](services/communication-services/README.md) delivers the email it accepts to that mailbox. Every example here is Rust code that creates its own mailbox.

A test that checks a notification reads the inbox instead of waiting for a delivery. The message is there when `deliver` returns, with the instant of the [service clock](management.md#service-time) as its received time, so a test that moves the clock gets the time it chose.

## How mail moves

A `Mailbox` is a handle on one set of inboxes, and it stamps each message with the time of the `ServiceClock` it was created with. A provider that sends mail takes a clone of the same `Mailbox` in its constructor, as a provider can take a clone of the clock. Azure Double has no global mailbox, and no provider's code changes to let another provider send mail.

```mermaid
graph LR
    sender["Provider that sends mail"]
    reader["Test or code that reads mail"]
    mailbox["Mailbox<br/>one inbox for each address"]
    state["State engine"]
    clock["Service clock"]
    sender -- "delivers messages to" --> mailbox
    clock -- "gives each message its received time" --> mailbox
    reader -- "lists, reads, and deletes messages in" --> mailbox
    mailbox -- "keeps each inbox in" --> state
```

## Why there is no SMTP

A mail server in Azure Double would have to do one of two things with a message: relay it to a real mail system, or hold it for a client that speaks SMTP. Relaying breaks [Stay on the machine](design/principles.md#p1-stay-on-the-machine), because Azure Double makes no outbound network calls. Holding it for an SMTP client adds a listener, a protocol, and a client library to every test that only needs to see what an emulator would have sent.

The mailbox keeps what a test checks: the sender, the recipients, the reply-to addresses, the subject, the text, the sender's own headers, the attachments, and the time. It leaves out how a message travels. This follows [Fake only what tests need](design/principles.md#p8-fake-only-what-tests-need) and [Tests control every input](design/principles.md#p7-tests-control-every-input): the sender is a provider in the same process that calls a Rust function, the received time comes from the service clock, and the reader asks the mailbox for the inbox.

A side effect that can't happen on the machine, such as an email that a real service sends when an alert fires, gets a review surface instead of a delivery. The provider that emulates the service puts the message it would have sent into the inbox of each recipient, and the test reviews it there.

## Read an inbox

A `Mailbox` reads an inbox with `list`, `get`, and `addresses`. The examples create a mailbox on the service clock and deliver two messages to one address.

```rust
use azure_double_ambient::ServiceClock;
use azure_double_mail::{Draft, Mailbox};

let mailbox = Mailbox::with_clock(ServiceClock::new());
for subject in ["Welcome to Contoso", "Alert fired: high-cpu"] {
    let draft = Draft::new("monitor", "azure-noreply@contoso.example", subject, "See the portal.")
        .to("alex.lee@contoso.example");
    mailbox.deliver(draft).expect("the addresses are email addresses");
}
```

An inbox appears when a message is delivered to its address or when a mail document lists it, and a mailbox starts with no inboxes.

`addresses` returns every address that has an inbox, in address order, with how many messages it holds and how many of them are unread.

### Page through an inbox

`list(address, before, limit)` returns the newest messages first, by ID: the message delivered last has the highest ID and comes first, even when the service clock moved back before it, so a list isn't in the order of `received_at`. `limit` is how many, and it must be at least 1. The `before` ID is left out, and so is every higher ID, whether or not a message still has that ID, so a reader that holds the ID of a message that was deleted continues from the place it had. To read the next page, pass the smallest ID the last page returned as `before`. The `Page` has `messages` and `more`: `more` is true when the inbox holds older messages than the page does. A page has no count, so a reader stops at the first page whose `more` is false.

```rust
let first = mailbox.list("alex.lee@contoso.example", None, 1).expect("an email address");
assert_eq!(first.messages[0].subject, "Alert fired: high-cpu");
assert!(first.more);

let before = first.messages.last().map(|message| message.id);
let second = mailbox.list("alex.lee@contoso.example", before, 1).expect("an email address");
assert_eq!(second.messages[0].subject, "Welcome to Contoso");
assert!(!second.more);
```

A list for an address that has no inbox is empty. `list`, `get`, `mark_read`, and `delete` return `MailError::InvalidAddress` when the address isn't an email address, and `list` returns `MailError::ZeroLimit` when `limit` is 0.

### Read and delete a message

`get(address, id)` returns one message. `mark_read(address, id)` marks it read and returns it, and marking a message that is already read changes nothing. `delete(address, id)` removes it, and the inbox stays listed after its last message is deleted. A message that isn't in the inbox returns `MailError::NoMessage`: `get`, `mark_read`, and `delete` all answer the same way for an ID that was never delivered and for one that was deleted.

## Seed and export inboxes

A mail document is a JSON object that fills inboxes with messages. `Mailbox::import` takes the document as a `serde_json::Map`, and `Mailbox::document` returns every inbox as a document that `import` reads back unchanged.

```json
{
  "inboxes": [
    {
      "address": "alex.lee@contoso.example",
      "messages": [
        {
          "from": "azure-noreply@contoso.example",
          "subject": "Welcome to Contoso",
          "text": "Your account is ready.",
          "receivedAt": "2030-01-02T03:04:05Z",
          "source": "entra",
          "read": true
        },
        {
          "from": "azure-noreply@contoso.example",
          "cc": ["blair.ng@contoso.example"],
          "subject": "Alert fired: high-cpu",
          "text": "The alert rule high-cpu fired.",
          "html": "<p>The alert rule <b>high-cpu</b> fired.</p>",
          "receivedAt": "2030-01-02T03:10:00Z",
          "source": "monitor",
          "related": "/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/rg-web/providers/Microsoft.Insights/metricAlerts/high-cpu"
        }
      ]
    },
    {
      "address": "blair.ng@contoso.example"
    }
  ]
}
```

```rust
let document: serde_json::Value = serde_json::from_str(text).expect("the text is JSON");
let imported = mailbox
    .import(document.as_object().expect("the document is a JSON object"))
    .expect("the document has no problem");
assert_eq!((imported.inboxes, imported.messages), (2, 2));

let exported = mailbox.document();
```

An import replaces the inbox of each address the document lists, with all its messages, and leaves every other inbox as it is. An import never lowers an inbox's next ID, so a later delivery to the inbox in the same mailbox never gets an ID that the mailbox gave it before. The document names the ID of each message, so an import can give an ID to a different message than the one that had it, and an export holds the messages that exist now and no ID that was deleted: a new mailbox that imports an export can give a deleted ID again. An import either loads the whole document or, when any part is wrong, loads nothing: it returns the first `Problem`, whose `path` is the field to fix, such as `inboxes[0].colour`, and whose `message` says what to do.

### The mail document

A mail document is a JSON object whose only field is `inboxes`, an array. The import refuses a field this table doesn't list, and the refusal reports the field and says which fields exist.

| Field | Where | Required | Meaning |
|---|---|---|---|
| `address` | Inbox | Yes | The inbox's email address. The same address written twice, in any letter case, is refused at its second listing. |
| `messages` | Inbox | No | The inbox's messages, oldest first. An inbox without messages is empty. |
| `from` | Message | Yes | The sender's email address. |
| `subject` | Message | Yes | The subject line. |
| `text` | Message | Yes | The plain-text body. |
| `html` | Message | No | The HTML body, when the message has one besides the text. |
| `to` | Message | No | The recipients' email addresses. It defaults to the inbox's address. |
| `cc` | Message | No | The copied recipients' email addresses. It defaults to none. |
| `bcc` | Message | No | The inbox's own address when the sender copied it without telling the other recipients. It defaults to none. An export writes it only for a message that has one. |
| `replyTo` | Message | No | The email addresses a reply goes to. It defaults to none. An export writes it only for a message that has one. |
| `headers` | Message | No | The sender's own headers, in the sender's order, each an object with `name` and `value`. It defaults to none. An export writes it only for a message that has one. |
| `attachments` | Message | No | The files the message carries, each an object with `name`, `contentType`, and `content`. It defaults to none. An export writes it only for a message that has one. |
| `id` | Message | No | The message's number in its inbox, from 1 to 9007199254740991. It defaults to one more than the previous message's, starting at 1, and must be larger than the previous message's. A message that follows the message with the highest ID has no ID to default to and is refused. |
| `receivedAt` | Message | No | The time the message arrived, as an RFC 3339 time such as `2030-01-02T03:04:05Z`, from 1970-01-01T00:00:00Z through the end of 9999 in UTC. An offset such as `+02:00` is accepted and the time exports in UTC with `Z`. A fraction of a second is kept to the resolution of the machine's clock. It defaults to the service clock's instant at the import. |
| `read` | Message | No | Whether the message is read. It defaults to `false`. |
| `source` | Message | No | The name of the emulator that sent the message. It defaults to `seed`. |
| `related` | Message | No | The ID of the resource the message is about, such as an alert rule's resource ID. |
| `name` | Header | Yes | The header's name, such as `x-order-id`. An empty name is refused. |
| `value` | Header | Yes | The header's value. |
| `name` | Attachment | Yes | The file's name, such as `invoice.txt`. An empty name is refused. |
| `contentType` | Attachment | Yes | The file's media type, such as `text/plain`. |
| `content` | Attachment | Yes | The file's bytes in Base64 with padding and no line breaks. Text that isn't Base64 is refused. |

A message needs a recipient: an import refuses a message whose `to` is an empty array when `cc` and `bcc` add no address.

## Messages and inboxes

An email address identifies one inbox, whatever its letter case or the space around it, and the inbox appears under the address in lowercase. The mailbox checks the address as it reads in lowercase with the surrounding space removed, because lowercasing can make an address longer: some characters, such as `İ`, become two. An address is at most 254 characters in lowercase and has one `@` with a name before it and a domain after it, with no empty label in the domain. The limit counts Unicode characters. It is the mailbox's own limit, not the octet length that SMTP allows a path. An address has no space, control character, or any of `( ) < > [ ] : ; , \ "`. The address that a delivery returns and that `addresses` lists is the inbox's key, and the key finds its inbox again, exports, and imports back. A message keeps its `from`, `to`, `cc`, `bcc`, and `reply_to` addresses in the letter case the sender wrote them, with the space around each address removed, so the inbox's key is lowercase and the message's own addresses are not.

A message to several recipients puts one copy in each recipient's inbox, with an `id` of that inbox's own. A recipient in more than one of `to`, `cc`, and `bcc`, or listed twice in any letter case, gets one copy. A message ID is a whole number that starts at 1 in each inbox and grows with each message, up to 9007199254740991, the highest whole number that every JSON reader reads exactly. The same range holds for an ID that a delivery gives, an ID that a document gives or leaves out, and an ID that an export writes. A delivery to an inbox that has used every ID returns `MailError::NoIdLeft` and leaves no copy of that delivery in any recipient's inbox. Within one mailbox, a later delivery to an inbox never gets an ID that an earlier delivery or import gave it, even after that message is deleted, so a reader that holds an ID from a delivery never finds a different message under it. The guarantee covers deliveries only: an import gives each message the ID its document names, so it can give an ID to a different message than the one that had it, and an export holds the messages that exist now and no ID that was deleted, so a new mailbox that imports an export can give a deleted ID again.

Reading a message marks that copy read and no other: the same message in another recipient's inbox stays unread.

The mailbox keeps every message in memory until a test deletes it or the process stops, so a new mailbox starts with no mail, as [State store design](design/state-store.md) describes for every environment's state.

### Hidden recipients

A `bcc` address gets a copy that the other recipients can't see. Every copy lists all the `to` and `cc` addresses. A copy's `bcc` holds only the address of its own inbox, as the sender wrote it in `bcc`, and it is empty in the copy of a recipient that the sender didn't write in `bcc`. A copy's `bcc` never lists another recipient. An address that the sender also writes in `to`, `cc`, `reply_to`, or a header shows there in every copy. A draft whose only recipients are `bcc` addresses is delivered, and each copy has an empty `to` and `cc`.

An import stores the `bcc` that its document gives a message and doesn't compare it with the inbox's address.

### Reply-to addresses, headers, and attachments

A message keeps the addresses a reply goes to in `reply_to`. A reply-to address is checked as an email address and gets no copy of the message.

A message keeps the sender's own headers in `headers`, each a name and a value, in the order the sender added them. The mailbox adds no header of its own and treats a name as text: it keeps the letter case as written and keeps two headers with the same name.

A message keeps its files in `attachments`. Each `Attachment` has a `name`, a `content_type`, and the file's bytes in `content`, and every recipient's copy holds them. A mail document and the `mail show` reply write the bytes in Base64.

### Writes to several inboxes

The mailbox checks a delivery or an import before it writes. If a check fails, no inbox changes. Writes happen one inbox at a time. If an inbox changes between a read and a write, the mailbox reads it again before retrying, so concurrent deliveries to the same inbox get separate IDs. A reader can see the new message in one inbox before the others, or see an imported inbox before the rest of the import finishes. An import replaces each inbox it lists, including any message delivered there just before. The inbox's next ID never moves back.

If a recipient's inbox runs out of IDs after the checks, the delivery returns `MailError::NoIdLeft` and removes any copies it already wrote, even if a reader marked one read. Any IDs those copies used stay used, and a newly created inbox can remain empty. Messages an import puts in a replacement inbox stay in place.

### Time

A message's received time is the service clock's instant when its provider delivers it, and every copy of one message has the same instant. A test that sets the service clock before a delivery gives the message the time the test chose, and a stopped clock gives every message sent while it is stopped the same time. A seeded message takes its time from `receivedAt`, or from the clock when it has none.

A received time is from 1970-01-01T00:00:00Z through the end of 9999 in UTC, the years that an RFC 3339 time with a four-digit year holds, and an export writes it in UTC with its fraction of a second, to the resolution of the machine's clock: 1 nanosecond on Linux, and 100 nanoseconds on Windows. A delivery while the service clock is outside those years returns `MailError::ClockOutOfRange` and changes nothing, and an import that leaves out `receivedAt` is refused with the path of the message while the clock is outside them. An import that gives a time outside the range, including a time whose offset puts it before 1970 or after 9999 in UTC, is refused with the path of the field. No export holds a time that was changed to fit.

### Size and speed

The mailbox sets no cap on the number of messages, the number of inboxes, or the size of a message, and no time budget or production scale exists for it, so no duration is a pass or a fail. What the mailbox does as the numbers grow follows from how it stores mail:

- A delivery or a change to a message copies the list of references to the messages in that inbox, so the time of one write grows with the size of its inbox.
- Every write also copies the shared state store's map of inboxes, so the time of one write grows with the number of inboxes, and an import of many inboxes grows faster than the number of inboxes.
- A page scans the inbox from its newest message down to the cursor, so a page deep in a large inbox takes more time than the first page.
- An export holds every message in one JSON document in memory, and an import reads one.
- Each recipient's copy of a message holds its own copy of the attachments, so the memory one message takes grows with its attachments times its recipients. An export writes an attachment's bytes in Base64, which takes four characters for every three bytes.

An import request through the management API takes at most 16 MiB (16,777,216 bytes), the default [body limit](providers.md#body-limit). The `{"document":}` around the mail document takes 13 of them. `mail export` therefore refuses a document over 16,777,203 bytes with `413 TooLarge` and changes no inbox. `Mailbox::document` and `Mailbox::import` have no such limit.

`crates/azure-double-mail/tests/measure.rs` delivers, pages, exports, and imports at 1,000 and 10,000 messages in one inbox and at 1,000 inboxes, checks that the answers are right at those sizes, and prints how long each took. Run `cargo test -p azure-double-mail --test measure -- --nocapture --test-threads 1` to see the timings, and add `--include-ignored` to include 10,000 inboxes, which takes tens of seconds in a debug build. The sizes are the largest that a test suite is expected to send. They are an assumption about test suites and not a limit of the mailbox.

## Send mail from an emulator

A provider sends mail through the `Mailbox` it was constructed with. This takes three steps:

1. Add `azure-double-mail` to the crate's dependencies.
2. Keep a `Mailbox` in the provider and take it in its constructor.
3. Call `Mailbox::deliver` with a `Draft` where the provider has something to tell a person.

The code that creates the provider decides which `Mailbox` to pass. No `azure-double` code does that.

The example is a stand-in. `Monitor` is defined here to show how a sender holds a `Mailbox`: it isn't the Azure Monitor emulator and it implements no Azure operation.

```rust
use azure_double_mail::{Draft, MailError, Mailbox};

struct Monitor {
    mailbox: Mailbox,
}

impl Monitor {
    fn new(mailbox: Mailbox) -> Self {
        Self { mailbox }
    }

    fn fire(&self, rule: &str, notify: &str) -> Result<(), MailError> {
        let draft = Draft::new(
            "monitor",
            "azure-noreply@contoso.example",
            format!("Alert fired: {rule}"),
            format!("The alert rule {rule} fired."),
        )
        .to(notify);
        self.mailbox.deliver(draft)?;
        Ok(())
    }
}
```

`Draft::new` takes the sender's emulator name, which becomes the message's `source`, the `from` address, the subject, and the text. `to`, `cc`, `bcc`, `reply_to`, `header`, `attach`, `html`, and `related` add the rest. `deliver` returns the inbox address and message ID of each copy in recipient order: `to`, then `cc`, then `bcc`.

```rust
use azure_double_mail::{Attachment, Draft};

let draft = Draft::new("orders", "donotreply@contoso.example", "Invoice 1001", "See the file.")
    .to("alex.lee@contoso.example")
    .cc("casey.diaz@contoso.example")
    .bcc("drew.kim@contoso.example")
    .reply_to("support@contoso.example")
    .header("x-order-id", "1001")
    .attach(Attachment::new("invoice.txt", "text/plain", "Invoice 1001"));
```

`deliver` checks the draft before it changes an inbox. It returns a `MailError` and delivers nothing when the draft has no `source`, has no `to`, `cc`, or `bcc` address, has an address that isn't an email address, even when other recipients are fine, or has a header or an attachment with an empty name. Each error message says what failed and what to do. What the provider does with the error is its own decision, such as answering its caller with a `400`.

See [writes to several inboxes](#writes-to-several-inboxes) for what happens when delivery fails after writing some copies.

## The `Mail` provider

`Mail::new(mailbox)` is a [provider](providers.md) that serves one mailbox through the [management API](management.md). It has no route of its own and declares seven management operations, each of which reads or changes only the mailbox it was created with:

| Operation | Request | What it does |
| --- | --- | --- |
| mail list | `GET /api/management/mail/{address}/messages` | Lists an inbox newest first, without each message's bodies, `cc`, `bcc`, `replyTo`, `headers`, and `attachments`. `limit` (1 to 200, 50 when absent) and `before` (a message ID) page through it. |
| mail show | `GET /api/management/mail/{address}/messages/{id}` | Returns one message with every field a [mail document](#the-mail-document) gives a message. |
| mail read | `POST /api/management/mail/{address}/messages/{id}/read` | Marks a message read and returns it. Marking it again changes nothing. |
| mail delete | `DELETE /api/management/mail/{address}/messages/{id}` | Deletes a message. Deleting it again answers not found. |
| mail address list | `GET /api/management/mail/addresses` | Lists the addresses that have inboxes, with how many messages each holds and how many are unread. |
| mail import | `POST /api/management/mail` | Replaces the inbox of each address that a [mail document](#the-mail-document) lists and leaves the other inboxes as they are. A document with a bad field changes nothing. |
| mail export | `GET /api/management/mail` | Returns every inbox as a mail document. An export [too large to import back](#size-and-speed) answers `413 TooLarge`. |

A message keeps no version, so the provider names each write in `Provider::unversioned_operations`, a read needs no entry, and no operation takes an `If-Match`. An address or ID that isn't valid, or a `limit` or `before` out of range, answers an `InvalidInput` error that says which value to change, and a message that isn't in the inbox answers `NotFound`.

The tests in `crates/azure-double-mail/tests/manage.rs` call each operation through the provider contract and check the JSON it returns. `crates/azure-double/tests/mail.rs` starts `azure-double` and checks the largest export that imports back and the refusal of one a byte larger. A build serves these operations when it constructs `Mail` from a mailbox and lists it with its other providers. Start Azure Double with `azure-double start --service mail` to use these operations.

## What the mail system emulates

Azure Double states what each feature covers on five surfaces: the control plane, the data plane, observable side effects, simulated external triggers, and cross-cutting interactions. The mail system is the side-effect surface for the other emulators: a provider can send the message that a real service would have emailed, and the mailbox keeps it for review. [Azure Communication Services](services/communication-services/README.md) is the one emulator that sends mail through the mailbox. The mailbox was first built for the Azure Monitor action group email receiver, which emails a person when an alert fires ([Create and manage action groups](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/action-groups)), and the Azure Monitor emulator doesn't produce that message. This page therefore claims the Rust contract of the mailbox and the results of the built crate, and the Communication Services pages claim the Azure behavior of sending. Each surface below says what is emulated, what the sources describe that Azure Double doesn't cover, and what doesn't apply.

### Control plane

The mailbox isn't an Azure resource, so this surface doesn't apply to it. No Azure Resource Manager request creates, reads, changes, or deletes a mailbox or an inbox, and the mail system adds no resource type to a subscription. An inbox exists because a message was delivered to its address or a mail document listed it.

Azure Communication Services email has a control plane that Azure Double doesn't cover. It needs an Email Communication resource in the subscription, separate from the Communication Services resource, with a sending domain and sender authentication settings ([Overview of Azure Communication Services email](https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-overview)). No provider emulates those resources.

### Data plane

The data-plane operations on an inbox are Azure Double's own, and they are fully emulated in Rust: deliver, list with paging, get, mark read, delete, list addresses, import, and export, all through the `Mailbox`. No Azure data-plane request reaches the mailbox.

The Azure Communication Services email data plane is covered: its provider delivers each message that `POST /{resource}/emails:send` accepts to the mailbox, as [Azure Communication Services](services/communication-services/README.md) describes. The other Azure operations that send or read mail aren't covered. Microsoft Graph [`sendMail`](https://learn.microsoft.com/en-us/graph/api/user-sendmail?view=graph-rest-1.0) takes `POST /me/sendMail` or `POST /users/{id | userPrincipalName}/sendMail`, answers `202 Accepted`, and saves the message in the sender's Sent Items. The Graph emulator has no `sendMail` operation, and the SMTP interface of Azure Communication Services email reaches nothing, because the mailbox doesn't speak SMTP. A provider that emulates one of these APIs delivers to the mailbox through its own `Mailbox` handle, and the mailbox needs no change for it.

### Observable side effects

This is the surface the mail system exists for, and it is emulated for each message: one copy in each recipient's inbox with the sender, `to`, `cc`, the recipient's own `bcc` address, the reply-to addresses, subject, text body, optional HTML body, the sender's own headers, the attachments, the received time from the service clock, the `source` emulator, and the `related` resource. The sending provider decides the wording, the sender address, and the recipients, and `deliver` refuses a draft with a bad address before it changes anything.

What a real service does after it accepts a message isn't covered. The [Azure Communication Services email overview](https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-overview) describes delivery status, bounce, block, open, and click tracking, spam and malware filtering, SPF and DKIM sender authentication, and opt-out lists. The Graph reference says that `202 Accepted` doesn't mean delivery finished, because Exchange Online limits and throttles it ([`sendMail`](https://learn.microsoft.com/en-us/graph/api/user-sendmail?view=graph-rest-1.0)). The mailbox delivers every valid message at once and never bounces, filters, throttles, or tracks one. It keeps the headers the sender gives and adds none, such as `Message-ID` or `Date`, and it keeps an attachment's name, media type, and bytes and no content ID for an inline image.

An action group's email receiver has to be verified with a one-time passcode within 30 minutes of saving the action group ([Create and manage action groups](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/action-groups)). The mailbox doesn't check that: it delivers to any valid address, and the provider that sends the message decides whether a receiver counts as verified.

### Simulated external triggers

A test plays the outside world by putting mail in an inbox. `import` takes messages with any sender, `source`, received time, and `read` state, so a test seeds mail that arrived earlier and then moves the service clock. The mailbox opens no listener of its own: mail enters through `import` or through a provider in the same process.

What a person does with a real message isn't covered: replying, forwarding, or following a link. The mailbox doesn't act on a message. A test that reads a message asking for an action, such as a passcode, calls the emulator that asked.

### Cross-cutting interactions

A provider that is created with a clone of the `Mailbox` can deliver an alert's email to each recipient with `source` and `related` set. No alerting emulator does. Email is the only action-group notification the mailbox can hold. SMS, voice, push notification, and the automated action types have no mailbox counterpart ([action groups](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/action-groups)).

The mailbox has no access control and doesn't read the directory or Azure role assignments. An address isn't looked up in the directory, and any code that holds a clone of the `Mailbox` reads and changes every inbox. The action group's *Email Azure Resource Manager role* notification, which emails the subscription members that hold a role, needs the role assignments and each user's email address. The sending provider resolves them and puts the addresses in the draft.
