# Mail

Azure Double has a fake email system. Code that has something to tell a person, such as an alert that fired, sends a message to the *mailbox*, and the message lands in the *inbox* of each recipient's email address. A test or a provider reads the inboxes through the Rust `Mailbox`: it lists an inbox in pages and reads, marks, and deletes messages the way a mail client does. Nothing leaves the machine: the mailbox speaks no Simple Mail Transfer Protocol (SMTP), opens no connection, and sends no real mail.

This page describes the Rust contract of the [`azure-double-mail` crate](../crates/azure-double-mail), which is a library. The `azure-double` program doesn't create a mailbox yet, and no emulator sends mail through one yet, so every example here is Rust code that creates its own mailbox.

A test that checks a notification reads the inbox instead of waiting for a delivery. The message is there when `deliver` returns, with the instant of the [service clock](management.md#service-time) as its received time, so a test that moves the clock gets the time it chose.

## How mail moves

A `Mailbox` is a handle on one set of inboxes, and it stamps each message with the time of the `ServiceClock` it was created with. A provider that sends mail takes a clone of the same `Mailbox` in its constructor, as a provider can take a clone of the clock. There is no global mailbox, and no provider's code changes to let another provider send mail.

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

The mailbox keeps what a test checks: the sender, the recipients, the subject, the text, and the time. It leaves out how a message travels. This follows [Fake only what tests need](design/principles.md#p8-fake-only-what-tests-need) and [Tests control every input](design/principles.md#p7-tests-control-every-input): the sender is a provider in the same process that calls a Rust function, the received time comes from the service clock, and the reader asks the mailbox for the inbox.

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

An inbox appears when a message is delivered to its address, and a mailbox starts with no inboxes.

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

## Messages and inboxes

An email address identifies one inbox, whatever its letter case or the space around it, and the inbox appears under the address in lowercase. The mailbox checks the address as it reads in lowercase with the surrounding space removed, because lowercasing can make an address longer: some characters, such as `İ`, become two. An address is at most 254 characters in lowercase and has one `@` with a name before it and a domain after it, with no empty label in the domain. The limit counts Unicode characters. It is the mailbox's own limit, not the octet length that SMTP allows a path. An address has no space, control character, or any of `( ) < > [ ] : ; , \ "`. The address that a delivery returns and that `addresses` lists is the inbox's key, and the key finds its inbox again. A message keeps its `from`, `to`, and `cc` addresses in the letter case the sender wrote them, with the space around each address removed, so the inbox's key is lowercase and the message's own addresses are not.

A message to several recipients puts one copy in each recipient's inbox, with an `id` of that inbox's own. A recipient in both `to` and `cc`, or listed twice in any letter case, gets one copy. A message ID is a whole number that starts at 1 in each inbox and grows with each message, up to 9007199254740991, the highest whole number that every JSON reader reads exactly. A delivery to an inbox that has used every ID returns `MailError::NoIdLeft`, and a delivery to several recipients that includes such an inbox reaches none of them. Within one mailbox, a later delivery to an inbox never gets an ID that an earlier delivery gave it, even after that message is deleted, so a reader that holds an ID from a delivery never finds a different message under it.

Reading a message marks that copy read and no other: the same message in another recipient's inbox stays unread.

The mailbox keeps every message in memory until a test deletes it or the process stops, so a new mailbox starts with no mail, as [State store design](design/state-store.md) describes for every environment's state.

### Writes to several inboxes

The mailbox checks a delivery in full before it writes, so a refused one changes no inbox. The writes that follow go one inbox at a time, and each inbox is published against the version that the write read: a write that finds the inbox changed reads it again and tries once more, so two deliveries to one inbox each get their own ID and neither is lost, and a read mark or a delete keeps the delivery that came between its read and its write. A delivery to several recipients isn't one transaction across inboxes: a reader can see the new message in one inbox before the others. An inbox's next ID never moves back. The mailbox offers no cross-inbox transaction, because nothing in its contract needs one.

### Time

A message's received time is the service clock's instant when its provider delivers it, and every copy of one message has the same instant. A test that sets the service clock before a delivery gives the message the time the test chose, and a stopped clock gives every message sent while it is stopped the same time.

A received time is from 1970-01-01T00:00:00Z through the end of 9999 in UTC, the years that an RFC 3339 time with a four-digit year holds. A delivery while the service clock is outside those years returns `MailError::ClockOutOfRange` and changes nothing.

### Size and speed

The mailbox sets no cap on the number of messages, the number of inboxes, or the size of a message, and no time budget or production scale exists for it, so no duration is a pass or a fail. What the mailbox does as the numbers grow follows from how it stores mail:

- A delivery or a change to a message copies the list of references to the messages in that inbox, so the time of one write grows with the size of its inbox.
- Every write also copies the shared state store's map of inboxes, so the time of one write grows with the number of inboxes.
- A page scans the inbox from its newest message down to the cursor, so a page deep in a large inbox takes more time than the first page.

These costs come from reading the storage code. This page doesn't measure them.

## Send mail from an emulator

A provider sends mail through the `Mailbox` it was constructed with. This takes three steps:

1. Add `azure-double-mail` to the crate's dependencies.
2. Keep a `Mailbox` in the provider and take it in its constructor.
3. Call `Mailbox::deliver` with a `Draft` where the provider has something to tell a person.

The code that creates the provider decides which `Mailbox` to pass. No `azure-double` code does that yet.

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

`Draft::new` takes the sender's emulator name, which becomes the message's `source`, the `from` address, the subject, and the text. `to`, `cc`, `html`, and `related` add the rest. `deliver` returns the inbox address and message ID of each copy in recipient order.

`deliver` checks everything before it changes anything. It returns a `MailError` and delivers nothing when the draft has no `source`, has no `to` or `cc` address, or has an address that isn't an email address, even when other recipients are fine. Each error message says what failed and what to do. What the provider does with the error is its own decision, such as answering its caller with a `400`.

## What the mail system emulates

Azure Double states what each feature covers on five surfaces: the control plane, the data plane, observable side effects, simulated external triggers, and cross-cutting interactions. The mail system is the side-effect surface for the other emulators: a provider can send the message that a real service would have emailed, and the mailbox keeps it for review. No emulator sends mail through the mailbox yet. The concrete Azure scenario it is built for is the Azure Monitor action group email receiver, which emails a person when an alert fires ([Create and manage action groups](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/action-groups)), and the Azure Monitor emulator doesn't produce that message yet. This page therefore claims the Rust contract of the mailbox and the results of the built crate, and no Azure behavior. Each surface below says what is emulated, what the sources describe that Azure Double doesn't cover, and what doesn't apply.

### Control plane

The mailbox isn't an Azure resource, so this surface doesn't apply to it. No Azure Resource Manager request creates, reads, changes, or deletes a mailbox or an inbox, and the mail system adds no resource type to a subscription. An inbox exists because a message was delivered to its address.

Azure Communication Services email has a control plane that Azure Double doesn't cover. It needs an Email Communication resource in the subscription, separate from the Communication Services resource, with a sending domain and sender authentication settings ([Overview of Azure Communication Services email](https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-overview)). No provider emulates those resources.

### Data plane

The data-plane operations on an inbox are Azure Double's own, and they are fully emulated in Rust: deliver, list with paging, get, mark read, delete, and list addresses, all through the `Mailbox`. No Azure data-plane request reaches the mailbox.

The Azure operations that send or read mail aren't covered. Microsoft Graph [`sendMail`](https://learn.microsoft.com/en-us/graph/api/user-sendmail?view=graph-rest-1.0) takes `POST /me/sendMail` or `POST /users/{id | userPrincipalName}/sendMail`, answers `202 Accepted`, and saves the message in the sender's Sent Items. The Graph emulator has no `sendMail` operation, and the Azure Communication Services email SDK and its SMTP interface reach nothing, because the mailbox speaks neither. A provider that emulates one of these APIs delivers to the mailbox through its own `Mailbox` handle, and the mailbox needs no change for it.

### Observable side effects

This is the surface the mail system exists for, and it is emulated for each message: one copy in each recipient's inbox with the sender, `to`, `cc`, subject, text body, optional HTML body, the received time from the service clock, the `source` emulator, and the `related` resource. The sending provider decides the wording, the sender address, and the recipients, and `deliver` refuses a draft with a bad address before it changes anything.

What a real service does after it accepts a message isn't covered. The [Azure Communication Services email overview](https://learn.microsoft.com/en-us/azure/communication-services/concepts/email/email-overview) describes delivery status, bounce, block, open, and click tracking, spam and malware filtering, SPF and DKIM sender authentication, and opt-out lists. The Graph reference says that `202 Accepted` doesn't mean delivery finished, because Exchange Online limits and throttles it ([`sendMail`](https://learn.microsoft.com/en-us/graph/api/user-sendmail?view=graph-rest-1.0)). The mailbox delivers every valid message at once and never bounces, filters, throttles, or tracks one. It keeps no attachments and no message headers.

An action group's email receiver has to be verified with a one-time passcode within 30 minutes of saving the action group ([Create and manage action groups](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/action-groups)). The mailbox doesn't check that: it delivers to any valid address, and the provider that sends the message decides whether a receiver counts as verified.

### Simulated external triggers

A test plays the outside world by delivering a message from a sender of its choice: the `source`, `from`, and recipients are the test's, and the received time is the service clock's, so a test moves the clock before a delivery to give the message the time it wants. The mailbox opens no listener of its own: mail enters through a provider in the same process.

What a person does with a real message isn't covered: replying, forwarding, or following a link. The mailbox doesn't act on a message. A test that reads a message asking for an action, such as a passcode, calls the emulator that asked.

### Cross-cutting interactions

A provider that is created with a clone of the `Mailbox` can deliver an alert's email to each recipient with `source` and `related` set. No alerting emulator does yet. Email is the only action-group notification the mailbox can hold. SMS, voice, push notification, and the automated action types have no mailbox counterpart ([action groups](https://learn.microsoft.com/en-us/azure/azure-monitor/alerts/action-groups)).

The mailbox has no access control and doesn't read the directory or Azure role assignments. An address isn't looked up in the directory, and any code that holds a clone of the `Mailbox` reads and changes every inbox. The action group's *Email Azure Resource Manager role* notification, which emails the subscription members that hold a role, needs the role assignments and each user's email address. The sending provider resolves them and puts the addresses in the draft.
