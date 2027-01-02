//! The message a mailbox stores and the draft an emulator sends.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The highest message id: 2^53 - 1, the highest whole number that every JSON reader reads
/// exactly. A message id is at least 1 and at most this, whether a delivery gave it, a document
/// does, or an export writes it.
pub(crate) const HIGHEST_ID: u64 = 9_007_199_254_740_991;

/// The last instant a message's received time can be, 9999-12-31T23:59:59.999999999Z, as the time
/// after the Unix epoch. The first is the epoch, 1970-01-01T00:00:00Z. The range is the years
/// that an RFC 3339 time with a four-digit year holds, at the resolution of the platform's
/// clock, and a delivery, an import, and an export all use it.
pub(crate) const LAST_RECEIVED: Duration = Duration::new(253_402_300_799, 999_999_999);

/// Whether a message can have `instant` as its received time.
pub(crate) fn can_hold(instant: SystemTime) -> bool {
    instant
        .duration_since(UNIX_EPOCH)
        .is_ok_and(|elapsed| elapsed <= LAST_RECEIVED)
}

/// A file that a message carries.
///
/// # Examples
///
/// ```
/// use azure_double_mail::Attachment;
///
/// let invoice = Attachment::new("invoice.txt", "text/plain", "Invoice 1001");
///
/// assert_eq!(invoice.content, b"Invoice 1001");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// The file's name, such as `invoice.txt`.
    pub name: String,
    /// The file's media type, such as `text/plain`.
    pub content_type: String,
    /// The file's bytes.
    pub content: Vec<u8>,
}

impl Attachment {
    /// An attachment named `name` whose bytes are `content`, of the media type `content_type`.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        content_type: impl Into<String>,
        content: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            name: name.into(),
            content_type: content_type.into(),
            content: content.into(),
        }
    }
}

/// A message to deliver: what an emulator hands to [`Mailbox::deliver`](crate::Mailbox::deliver).
///
/// The mailbox adds the message's id, its received time, and its unread state when it delivers
/// the draft.
///
/// # Examples
///
/// ```
/// use azure_double_mail::Draft;
///
/// let draft = Draft::new(
///     "monitor",
///     "azure-noreply@contoso.example",
///     "Alert fired",
///     "The alert 'high-cpu' fired.",
/// )
/// .to("alex@contoso.example")
/// .related("alerts/high-cpu");
///
/// assert_eq!(draft.to, ["alex@contoso.example"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The name of the emulator that sends the message, such as `monitor`.
    pub source: String,
    /// The sender's address.
    pub from: String,
    /// The addresses the message is to. Each one's inbox receives a copy.
    pub to: Vec<String>,
    /// The addresses the message is copied to. Each one's inbox receives a copy.
    pub cc: Vec<String>,
    /// The addresses the message is copied to without telling the other recipients. Each one's
    /// inbox receives a copy, and the `bcc` of another recipient's copy leaves the address out.
    pub bcc: Vec<String>,
    /// The addresses a reply goes to. They receive no copy.
    pub reply_to: Vec<String>,
    /// The subject line.
    pub subject: String,
    /// The plain-text body.
    pub text: String,
    /// The HTML body, if the message has one besides the plain text.
    pub html: Option<String>,
    /// The sender's own headers, each a name and a value, in the order the sender added them.
    pub headers: Vec<(String, String)>,
    /// The files the message carries.
    pub attachments: Vec<Attachment>,
    /// The resource the message is about, such as an alert rule's resource ID, for a reader who
    /// wants to find the resource.
    pub related: Option<String>,
}

impl Draft {
    /// Starts a draft from `from` with a subject and a plain-text body. Add its recipients with
    /// [`Draft::to`], [`Draft::cc`], and [`Draft::bcc`].
    #[must_use]
    pub fn new(
        source: impl Into<String>,
        from: impl Into<String>,
        subject: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            source: source.into(),
            from: from.into(),
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            reply_to: Vec::new(),
            subject: subject.into(),
            text: text.into(),
            html: None,
            headers: Vec::new(),
            attachments: Vec::new(),
            related: None,
        }
    }

    /// Adds a `to` recipient.
    #[must_use]
    pub fn to(mut self, address: impl Into<String>) -> Self {
        self.to.push(address.into());
        self
    }

    /// Adds a `cc` recipient.
    #[must_use]
    pub fn cc(mut self, address: impl Into<String>) -> Self {
        self.cc.push(address.into());
        self
    }

    /// Adds a `bcc` recipient: one that gets a copy and that the `bcc` of no other copy lists.
    #[must_use]
    pub fn bcc(mut self, address: impl Into<String>) -> Self {
        self.bcc.push(address.into());
        self
    }

    /// Adds an address that a reply goes to.
    #[must_use]
    pub fn reply_to(mut self, address: impl Into<String>) -> Self {
        self.reply_to.push(address.into());
        self
    }

    /// Adds a header of the sender's own, such as `x-order-id` with the value `1001`.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Adds a file the message carries.
    #[must_use]
    pub fn attach(mut self, attachment: Attachment) -> Self {
        self.attachments.push(attachment);
        self
    }

    /// Sets the HTML body.
    #[must_use]
    pub fn html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }

    /// Sets the resource the message is about.
    #[must_use]
    pub fn related(mut self, resource: impl Into<String>) -> Self {
        self.related = Some(resource.into());
        self
    }
}

/// One message in one inbox.
///
/// A message is immutable: reading it creates a new version with `read` set, and a reader that
/// holds an earlier version keeps seeing it as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The message's id in its inbox: a number that starts at 1 and grows with each delivery to
    /// the inbox. Within one mailbox, a delivery never gives an id that an earlier delivery or
    /// import gave the inbox, even after that message is deleted. The guarantee stops there: an
    /// import gives each message the id its document names, so it can give an id to a different
    /// message than the one that had it, and an export holds the messages that exist now and no
    /// ids that were deleted, so a new mailbox that imports an export can give a deleted id
    /// again.
    pub id: u64,
    /// The sender's address.
    pub from: String,
    /// The addresses the message is to, as sent.
    pub to: Vec<String>,
    /// The addresses the message is copied to, as sent.
    pub cc: Vec<String>,
    /// This inbox's own address as the sender wrote it in `bcc`, and no other `bcc` address. It
    /// is empty in the copy of a recipient the sender didn't write in `bcc`.
    /// An imported message has the addresses its document gives instead.
    pub bcc: Vec<String>,
    /// The addresses a reply goes to, as sent.
    pub reply_to: Vec<String>,
    /// The subject line.
    pub subject: String,
    /// The plain-text body.
    pub text: String,
    /// The HTML body, if the message has one.
    pub html: Option<String>,
    /// The sender's own headers, each a name and a value, in the order the sender added them.
    pub headers: Vec<(String, String)>,
    /// The files the message carries.
    pub attachments: Vec<Attachment>,
    /// When the inbox received the message, by the service clock: from 1970-01-01T00:00:00Z
    /// through the end of 9999. A delivery and an import refuse any other time.
    pub received_at: SystemTime,
    /// Whether the inbox's reader has read the message.
    pub read: bool,
    /// The name of the emulator that sent the message.
    pub source: String,
    /// The resource the message is about.
    pub related: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_holds_the_epoch_and_the_last_instant_of_9999_and_nothing_outside_it() {
        // 100 ns is the platform clock resolution on Windows; Linux holds 1 ns.
        let last = UNIX_EPOCH + Duration::new(253_402_300_799, 999_999_900);

        assert!(can_hold(UNIX_EPOCH));
        assert!(can_hold(last));
        assert!(!can_hold(UNIX_EPOCH + Duration::new(253_402_300_800, 0)));
        assert!(!can_hold(UNIX_EPOCH - Duration::from_secs(1)));
    }
}
