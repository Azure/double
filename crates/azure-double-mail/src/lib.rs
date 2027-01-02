//! The fake email system that Azure Double's emulators can send mail to.
//!
//! A [`Mailbox`] holds one inbox for each email address. Code that has something to tell a
//! person, such as an alert that fired, calls [`Mailbox::deliver`] with a [`Draft`], and the
//! message lands in the inbox of every recipient. This crate speaks no Simple Mail Transfer
//! Protocol (SMTP) and opens no connection, so a test that checks a notification reads the inbox
//! instead of waiting for a real delivery.
//!
//! A provider can take a [`Mailbox`] in its constructor, the way it can take a
//! [`ServiceClock`](azure_double_ambient::ServiceClock). This crate holds no global mailbox, and
//! it doesn't create or wire one into a running instance: whoever constructs the provider passes
//! the handle. A [`Mailbox`] is a handle: every clone delivers to and reads the same inboxes.
//!
//! The [fake email system](https://github.com/Azure/double/blob/main/docs/mail.md) keeps the inboxes in the state engine and stamps each
//! message with the service clock. The `Mail` provider declares the
//! [management operations](https://github.com/Azure/double/blob/main/docs/mail.md#the-mail-provider) that list, read, and delete messages
//! and import and export inboxes through the same handle.
//!
//! # Examples
//!
//! The example is a stand-in. `Monitor` is defined in the example to show how a sender holds a
//! [`Mailbox`]: it isn't the Azure Monitor emulator and it implements no Azure operation. The
//! Azure Monitor action group's email receiver is the scenario it follows, and the Azure
//! Monitor emulator doesn't send that mail yet.
//!
//! ```
//! use azure_double_ambient::ServiceClock;
//! use azure_double_mail::{Draft, Mailbox};
//!
//! /// A stand-in for an emulator that tells a person when one of its resources needs attention.
//! struct Monitor {
//!     mailbox: Mailbox,
//! }
//!
//! impl Monitor {
//!     fn new(mailbox: Mailbox) -> Self {
//!         Self { mailbox }
//!     }
//!
//!     fn fire(&self, rule: &str, notify: &str) {
//!         let draft = Draft::new(
//!             "monitor",
//!             "azure-noreply@contoso.example",
//!             format!("Alert fired: {rule}"),
//!             format!("The alert rule {rule} fired."),
//!         )
//!         .to(notify);
//!         self.mailbox.deliver(draft).expect("the recipient is an email address");
//!     }
//! }
//!
//! let mailbox = Mailbox::with_clock(ServiceClock::new());
//! let monitor = Monitor::new(mailbox.clone());
//!
//! monitor.fire("high-cpu", "alex.lee@contoso.example");
//!
//! let page = mailbox
//!     .list("alex.lee@contoso.example", None, 10)
//!     .expect("the address is valid");
//! assert_eq!(page.messages[0].subject, "Alert fired: high-cpu");
//! assert!(!page.messages[0].read);
//! ```

mod address;
mod declaration;
mod document;
mod error;
mod mailbox;
mod manage;
mod message;

pub use declaration::{MAILBOX, declaration};
pub use document::{Imported, Problem};
pub use error::MailError;
pub use mailbox::{AddressSummary, Delivery, Mailbox, Page};
pub use manage::Mail;
pub use message::{Attachment, Draft, Message};
