//! The mailbox: one inbox for each address.

use std::sync::Arc;
use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_state::{Precondition, Snapshot, Store, Versioned};

use crate::message::{HIGHEST_ID, can_hold};
use crate::{Draft, MailError, Message, address};

#[cfg(test)]
pub(crate) mod race;

/// One address's inbox at one version: its messages in the order they arrived, which is the
/// order of their ids.
#[derive(Clone, Debug)]
pub(crate) struct Inbox {
    /// Identifies this inbox across edits. An import constructs a fresh inbox, since it can
    /// assign a visible id to a different message.
    generation: Arc<()>,
    /// The id the next message gets: one more than the highest id the inbox has used.
    pub(crate) next_id: u64,
    pub(crate) messages: Vec<Arc<Message>>,
}

impl Inbox {
    /// An inbox with no messages, whose first message gets id 1.
    pub(crate) fn new() -> Self {
        Self {
            generation: Arc::new(()),
            next_id: 1,
            messages: Vec::new(),
        }
    }
}

/// The fake email system: one inbox for each address.
///
/// A mailbox is a handle. Every clone delivers to and reads the same inboxes, so one mailbox
/// reaches each provider that was constructed with a clone of it.
#[derive(Clone, Debug)]
pub struct Mailbox {
    inboxes: Arc<Store<Inbox>>,
    clock: ServiceClock,
}

/// Where a delivery put one copy of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// The inbox's key: the recipient's address in lowercase.
    pub address: String,
    /// The copy's id in that inbox.
    pub id: u64,
}

/// One page of an inbox, newest message first.
#[derive(Clone, Debug)]
pub struct Page {
    /// The messages on this page.
    pub messages: Vec<Arc<Message>>,
    /// Whether the inbox has older messages than this page holds. It is true only for a page that
    /// holds at least one message, and the last message's id, passed as `before`, asks for the
    /// next page.
    pub more: bool,
}

/// An inbox's address and how many messages it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressSummary {
    /// The inbox's key: the address in lowercase.
    pub address: String,
    /// How many messages the inbox holds.
    pub messages: usize,
    /// How many of them are unread.
    pub unread: usize,
}

impl Mailbox {
    /// Creates an empty mailbox that stamps each message with the time of `clock`.
    #[must_use]
    pub fn with_clock(clock: ServiceClock) -> Self {
        Self {
            inboxes: Arc::new(Store::new()),
            clock,
        }
    }

    /// Delivers a copy of `draft` to the inbox of each `to`, `cc`, and `bcc` address, creating the
    /// inbox if the address has none, and returns where each copy went, in recipient order: `to`,
    /// then `cc`, then `bcc`.
    ///
    /// An address that appears twice, in any case, gets one copy. Every copy has the time of the
    /// clock when the call started. Each copy lists every `to` and `cc` address. A copy's `bcc`
    /// lists only its own inbox's address, as the draft wrote it in `bcc`, so it never
    /// lists another `bcc` recipient. An address that the draft also names elsewhere, such as in
    /// `to` or `reply_to`, still shows there.
    ///
    /// The checks come before the first write. The writes then go inbox by inbox, each against the
    /// version of the inbox it read, and a write that finds the inbox changed reads it again and
    /// retries with the inbox's next id. A delivery to several inboxes is not one transaction:
    /// while it runs, a reader can see the copy in one inbox before the copy in another, and an
    /// [`Mailbox::import`] that lists one of the inboxes can replace the inbox, and the copy with
    /// it. An id that an inbox gave never moves back, whichever write publishes first.
    ///
    /// # Errors
    ///
    /// Returns [`MailError`] if the draft has no source or no recipient, if any address isn't an
    /// email address, if a header or an attachment has no name, if the service clock is before
    /// 1970 or after 9999 and so gives no received time a message can hold, or if a recipient's
    /// inbox has used every message id up to 9,007,199,254,740,991. No inbox keeps a copy of a
    /// refused delivery: the checks come before the first write, and a copy that a delivery wrote
    /// before it lost the last id of another inbox to a concurrent delivery is deleted again, even
    /// if marked read, though its id stays used. A replacement installed by an import is not
    /// deleted by rollback.
    pub fn deliver(&self, draft: Draft) -> Result<Vec<Delivery>, MailError> {
        if draft.source.trim().is_empty() {
            return Err(MailError::MissingSource);
        }
        address::key("from", &draft.from)?;
        let mut recipients: Vec<String> = Vec::new();
        let mut hidden: Vec<(String, String)> = Vec::new();
        for (field, addresses) in [("to", &draft.to), ("cc", &draft.cc), ("bcc", &draft.bcc)] {
            for text in addresses {
                let key = address::key(field, text)?;
                if field == "bcc" {
                    hidden.push((key.clone(), text.trim().to_owned()));
                }
                if !recipients.contains(&key) {
                    recipients.push(key);
                }
            }
        }
        if recipients.is_empty() {
            return Err(MailError::NoRecipients);
        }
        for text in &draft.reply_to {
            address::key("reply-to", text)?;
        }
        if draft.headers.iter().any(|(name, _)| name.trim().is_empty()) {
            return Err(MailError::UnnamedHeader);
        }
        if draft
            .attachments
            .iter()
            .any(|attachment| attachment.name.trim().is_empty())
        {
            return Err(MailError::UnnamedAttachment);
        }
        let received_at = self.clock.now();
        if !can_hold(received_at) {
            return Err(MailError::ClockOutOfRange);
        }
        let trimmed = |addresses: &[String]| -> Vec<String> {
            addresses
                .iter()
                .map(|address| address.trim().to_owned())
                .collect()
        };
        let copy = Message {
            id: 0,
            from: draft.from.trim().to_owned(),
            to: trimmed(&draft.to),
            cc: trimmed(&draft.cc),
            bcc: Vec::new(),
            reply_to: trimmed(&draft.reply_to),
            subject: draft.subject,
            text: draft.text,
            html: draft.html,
            headers: draft.headers,
            attachments: draft.attachments,
            received_at,
            read: false,
            source: draft.source.trim().to_owned(),
            related: draft.related,
        };
        let exhausted = recipients.iter().find(|key| self.next_id(key) > HIGHEST_ID);
        if let Some(key) = exhausted {
            return Err(MailError::NoIdLeft {
                address: key.clone(),
            });
        }
        let mut deliveries = Vec::new();
        for address in recipients {
            let own: Vec<String> = hidden
                .iter()
                .filter(|(key, _)| *key == address)
                .map(|(_, written)| written.clone())
                .collect();
            match self.append(&address, &copy, &own) {
                Ok((id, generation)) => deliveries.push((Delivery { address, id }, generation)),
                Err(refused) => {
                    for (Delivery { address, id }, generation) in deliveries {
                        let _ = self.remove(&address, id, Some(&generation));
                    }
                    return Err(refused);
                }
            }
        }
        Ok(deliveries
            .into_iter()
            .map(|(delivery, _)| delivery)
            .collect())
    }

    /// The id the inbox under `key` gives its next message, which is 1 for an inbox that doesn't
    /// exist.
    fn next_id(&self, key: &str) -> u64 {
        self.inboxes.get(key).map_or(1, |inbox| inbox.value.next_id)
    }

    /// Adds a copy of `message` to the inbox under `key`, with the inbox's next id and with `bcc`
    /// as its `bcc` addresses, and returns the id and the inbox generation that assigned it.
    ///
    /// The write takes no lock. It names the inbox version it read, and when another delivery
    /// published first, it reads the inbox again and retries, so each delivery gets its own id.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::NoIdLeft`] if the inbox has used every id up to [`HIGHEST_ID`]. The
    /// inbox is then unchanged.
    fn append(
        &self,
        key: &str,
        message: &Message,
        bcc: &[String],
    ) -> Result<(u64, Arc<()>), MailError> {
        loop {
            let (precondition, mut inbox) = match self.inboxes.get(key) {
                Some(current) => (
                    Precondition::Matches(current.version),
                    Inbox::clone(&current.value),
                ),
                None => (Precondition::Absent, Inbox::new()),
            };
            let id = inbox.next_id;
            if id > HIGHEST_ID {
                return Err(MailError::NoIdLeft {
                    address: key.to_owned(),
                });
            }
            inbox.next_id += 1;
            inbox.messages.push(Arc::new(Message {
                id,
                bcc: bcc.to_vec(),
                ..message.clone()
            }));
            let generation = Arc::clone(&inbox.generation);
            if self.inboxes.put(key, inbox, precondition).is_ok() {
                return Ok((id, generation));
            }
        }
    }

    /// Returns up to `limit` messages of the inbox `address`, newest first, whose id is less than
    /// `before`, or the newest messages if `before` is `None`.
    ///
    /// The order is by id, which is the order of delivery, not by received time: a clock that
    /// moves back between two deliveries gives the later delivery the earlier time and the
    /// higher id, and it lists first. `before` leaves out its own id and every higher id, whether
    /// or not a message still has that id, so a reader that holds the id of a deleted message
    /// continues from that place. An id of 0 or 1 leaves nothing older, and an id above the
    /// highest one leaves out nothing. To read the next page, pass the id of the last message of
    /// this page, which is why `limit` is at least 1.
    ///
    /// An address that has no inbox has no messages.
    ///
    /// A page scans from the newest message down to `before`, so a page deep in a large inbox
    /// takes longer than the first page. `tests/measure.rs` measures it, and no time budget for it
    /// exists.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::InvalidAddress`] if `address` isn't an email address, and
    /// [`MailError::ZeroLimit`] if `limit` is 0.
    pub fn list(
        &self,
        address: &str,
        before: Option<u64>,
        limit: usize,
    ) -> Result<Page, MailError> {
        let key = address::key("address", address)?;
        if limit == 0 {
            return Err(MailError::ZeroLimit);
        }
        let Some(inbox) = self.inboxes.get(&key) else {
            return Ok(Page {
                messages: Vec::new(),
                more: false,
            });
        };
        let mut older = inbox
            .value
            .messages
            .iter()
            .rev()
            .filter(|message| before.is_none_or(|before| message.id < before));
        let messages = older.by_ref().take(limit).map(Arc::clone).collect();
        Ok(Page {
            messages,
            more: older.next().is_some(),
        })
    }

    /// Returns message `id` of the inbox `address`.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::NoMessage`] if the inbox has no such message, and
    /// [`MailError::InvalidAddress`] if `address` isn't an email address.
    pub fn get(&self, address: &str, id: u64) -> Result<Arc<Message>, MailError> {
        let key = address::key("address", address)?;
        self.inboxes
            .get(&key)
            .and_then(|inbox| {
                let index = position(&inbox.value, id)?;
                Some(Arc::clone(&inbox.value.messages[index]))
            })
            .ok_or(MailError::NoMessage { address: key, id })
    }

    /// Marks message `id` of the inbox `address` as read, and returns it. Reading a message that
    /// is already read changes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::NoMessage`] if the inbox has no such message, and
    /// [`MailError::InvalidAddress`] if `address` isn't an email address.
    pub fn mark_read(&self, address: &str, id: u64) -> Result<Arc<Message>, MailError> {
        let key = address::key("address", address)?;
        loop {
            let (current, index) = self.find(&key, id)?;
            let message = &current.value.messages[index];
            if message.read {
                return Ok(Arc::clone(message));
            }
            let read = Arc::new(Message {
                read: true,
                ..Message::clone(message)
            });
            let mut inbox = Inbox::clone(&current.value);
            inbox.messages[index] = Arc::clone(&read);
            if self
                .inboxes
                .put(&key, inbox, Precondition::Matches(current.version))
                .is_ok()
            {
                return Ok(read);
            }
        }
    }

    /// Reads the inbox under `key` and the position of message `id` in it.
    fn find(&self, key: &str, id: u64) -> Result<(Versioned<Inbox>, usize), MailError> {
        let missing = || MailError::NoMessage {
            address: key.to_owned(),
            id,
        };
        let current = self.inboxes.get(key).ok_or_else(missing)?;
        let index = position(&current.value, id).ok_or_else(missing)?;
        Ok((current, index))
    }

    /// Deletes message `id` from the inbox `address`. The inbox keeps its other messages and
    /// never gives the id to another message.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::NoMessage`] if the inbox has no such message, and
    /// [`MailError::InvalidAddress`] if `address` isn't an email address.
    pub fn delete(&self, address: &str, id: u64) -> Result<(), MailError> {
        let key = address::key("address", address)?;
        self.remove(&key, id, None)
    }

    /// Deletes message `id` from the inbox under `key` if it still belongs to the supplied
    /// generation. Without a generation, deletes by visible id.
    fn remove(&self, key: &str, id: u64, generation: Option<&Arc<()>>) -> Result<(), MailError> {
        loop {
            let (current, index) = self.find(key, id)?;
            if generation.is_some_and(|expected| !Arc::ptr_eq(expected, &current.value.generation))
            {
                return Ok(());
            }
            let mut inbox = Inbox::clone(&current.value);
            inbox.messages.remove(index);
            if self
                .inboxes
                .put(key, inbox, Precondition::Matches(current.version))
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    /// Returns every address that has an inbox, in address order, with its message counts.
    #[must_use]
    pub fn addresses(&self) -> Vec<AddressSummary> {
        self.snapshot()
            .iter()
            .map(|(address, entry)| AddressSummary {
                address: address.to_owned(),
                messages: entry.value.messages.len(),
                unread: entry
                    .value
                    .messages
                    .iter()
                    .filter(|message| !message.read)
                    .count(),
            })
            .collect()
    }

    /// The current service time.
    pub(crate) fn now(&self) -> SystemTime {
        self.clock.now()
    }

    /// Every inbox as it is now, in address order.
    pub(crate) fn snapshot(&self) -> Snapshot<Inbox> {
        self.inboxes.snapshot()
    }

    /// Stores `inbox` under `key` in place of the inbox there, if any.
    ///
    /// The stored inbox's next id is the higher of its own and the replaced inbox's, so an id
    /// that the address has used never goes to a message that arrives later. Like a delivery,
    /// the write names the version it read and retries when another write published first.
    pub(crate) fn replace(&self, key: &str, mut inbox: Inbox) {
        loop {
            let precondition = match self.inboxes.get(key) {
                Some(current) => {
                    inbox.next_id = inbox.next_id.max(current.value.next_id);
                    Precondition::Matches(current.version)
                }
                None => Precondition::Absent,
            };
            if self.inboxes.put(key, inbox.clone(), precondition).is_ok() {
                return;
            }
        }
    }
}

/// Where message `id` is in the inbox, which holds its messages in id order.
fn position(inbox: &Inbox, id: u64) -> Option<usize> {
    inbox
        .messages
        .binary_search_by_key(&id, |message| message.id)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::Mailbox;
    use super::race::{
        BEFORE_PUBLISH, BEFORE_READ, POINTS, inbox, inbox_count, inbox_that_next_gives, note,
        race_at, racing_mailbox,
    };
    use crate::{Draft, MailError};

    /// The highest message id, written out so that the tests check the number and not the
    /// constant that holds it.
    const CEILING: u64 = 9_007_199_254_740_991;
    const ALEX: &str = "alex@contoso.example";
    const BLAIR: &str = "blair@contoso.example";

    fn mail(to: &str) -> Draft {
        note(to, "Alert fired")
    }

    fn ids(mailbox: &Mailbox, key: &str) -> Vec<u64> {
        inbox(mailbox, key).iter().map(|(id, ..)| *id).collect()
    }

    #[test]
    fn an_inbox_gives_the_highest_id_once_and_then_refuses_a_delivery() {
        let mailbox = racing_mailbox();
        inbox_that_next_gives(&mailbox, ALEX, CEILING);

        let last = mailbox.deliver(mail(ALEX)).expect("the highest id is free");
        let refused = mailbox.deliver(mail(ALEX));

        assert_eq!(last[0].id, CEILING);
        assert_eq!(
            refused,
            Err(MailError::NoIdLeft {
                address: ALEX.to_owned()
            })
        );
        assert_eq!(ids(&mailbox, ALEX), [CEILING]);
    }

    #[test]
    fn a_delivery_that_one_inbox_cannot_take_reaches_no_inbox() {
        for to_first in [ALEX, BLAIR] {
            let mailbox = racing_mailbox();
            inbox_that_next_gives(&mailbox, BLAIR, CEILING + 1);
            let to_second = if to_first == ALEX { BLAIR } else { ALEX };

            let refused = mailbox.deliver(mail(to_first).cc(to_second));

            assert_eq!(
                refused.map(|_| ()),
                Err(MailError::NoIdLeft {
                    address: BLAIR.to_owned()
                }),
                "recipients in the order {to_first}, {to_second}"
            );
            assert_eq!(ids(&mailbox, ALEX), Vec::<u64>::new(), "{to_first} first");
            assert_eq!(ids(&mailbox, BLAIR), Vec::<u64>::new(), "{to_first} first");
            assert_eq!(
                inbox_count(&mailbox),
                1,
                "{to_first} first: no inbox for the address that could have taken it"
            );
        }
    }

    #[test]
    fn a_delivery_that_loses_the_last_id_of_an_inbox_to_another_takes_its_copies_back() {
        let mailbox = racing_mailbox();
        inbox_that_next_gives(&mailbox, BLAIR, CEILING);
        let rival = mailbox.clone();
        // The first append has two scheduling points; start at the second append.
        let ran = race_at(2 + BEFORE_READ, move || {
            let read = rival.mark_read(ALEX, 1).expect("the first copy arrived");
            assert!(read.read);
            rival
                .deliver(mail(BLAIR))
                .expect("the rival takes the last id of Blair's inbox");
        });

        let refused = mailbox.deliver(mail(ALEX).cc(BLAIR));

        assert!(
            ran.get(),
            "the rival read and delivered during the second write"
        );
        assert_eq!(
            refused.map(|_| ()),
            Err(MailError::NoIdLeft {
                address: BLAIR.to_owned()
            })
        );
        assert_eq!(
            ids(&mailbox, ALEX),
            Vec::<u64>::new(),
            "Alex's copy is gone even though it was marked read"
        );
        assert_eq!(ids(&mailbox, BLAIR), [CEILING], "only the rival's message");
        assert_eq!(
            mailbox
                .deliver(mail(ALEX))
                .expect("Alex can still be sent to")[0]
                .id,
            2,
            "the id the removed copy had isn't used again"
        );
    }

    #[test]
    fn rollback_keeps_an_imported_replacement_with_the_same_id() {
        let seed = racing_mailbox();
        seed.deliver(note(ALEX, "Welcome")).expect("seed mail");
        let document = seed.document();
        let mailbox = racing_mailbox();
        inbox_that_next_gives(&mailbox, BLAIR, CEILING);
        let rival = mailbox.clone();
        let ran = race_at(2 + BEFORE_READ, move || {
            rival.deliver(mail(BLAIR)).expect("last id");
            // The stale append fails its precondition; the next write is rollback.
            race_at(BEFORE_PUBLISH, move || {
                rival.import(&document).expect("seed document imports");
            });
        });

        assert_eq!(
            mailbox.deliver(mail(ALEX).cc(BLAIR)),
            Err(MailError::NoIdLeft {
                address: BLAIR.to_owned()
            })
        );
        assert!(ran.get(), "the rival took the last id during delivery");
        assert_eq!(
            mailbox.get(ALEX, 1).expect("imported mail remains").subject,
            "Welcome"
        );
    }

    /// An inbox of `ALEX` that holds the messages with these subjects, delivered in order.
    fn alex_with(mailbox: &Mailbox, subjects: &[&str]) {
        for subject in subjects {
            mailbox.deliver(note(ALEX, subject)).expect("delivered");
        }
    }

    /// What `inbox` returns for a list of (id, subject, read).
    fn expect(messages: &[(u64, &str, bool)]) -> Vec<(u64, String, bool)> {
        messages
            .iter()
            .map(|(id, subject, read)| (*id, (*subject).to_owned(), *read))
            .collect()
    }

    #[test]
    fn a_delivery_that_loses_a_write_to_another_delivery_retries_and_keeps_both_messages() {
        for existing in [false, true] {
            for point in POINTS {
                let context = format!("inbox exists: {existing}, race at point {point}");
                let mailbox = racing_mailbox();
                if existing {
                    alex_with(&mailbox, &["Before"]);
                }
                let rival = mailbox.clone();
                let ran = race_at(point, move || {
                    rival
                        .deliver(note(ALEX, "Rival"))
                        .expect("the rival delivers");
                });

                let ours = mailbox
                    .deliver(note(ALEX, "Ours"))
                    .expect("the delivery retries and succeeds");

                assert!(ran.get(), "{context}: the rival wrote first");
                let expected = if existing {
                    expect(&[
                        (3, "Ours", false),
                        (2, "Rival", false),
                        (1, "Before", false),
                    ])
                } else {
                    expect(&[(2, "Ours", false), (1, "Rival", false)])
                };
                assert_eq!(inbox(&mailbox, ALEX), expected, "{context}");
                assert_eq!(ours[0].id, expected[0].0, "{context}");
            }
        }
    }

    #[test]
    fn a_read_mark_that_loses_a_write_to_another_write_retries_and_keeps_both() {
        for point in POINTS {
            let mailbox = racing_mailbox();
            alex_with(&mailbox, &["First", "Second"]);
            let rival = mailbox.clone();
            let ran = race_at(point, move || {
                rival.deliver(note(ALEX, "Third")).expect("delivered");
            });
            mailbox.mark_read(ALEX, 1).expect("the message is read");
            assert!(ran.get(), "point {point}: the rival wrote first");
            assert_eq!(
                inbox(&mailbox, ALEX),
                expect(&[
                    (3, "Third", false),
                    (2, "Second", false),
                    (1, "First", true)
                ]),
                "a delivery during a read, at point {point}"
            );

            let mailbox = racing_mailbox();
            alex_with(&mailbox, &["First", "Second"]);
            let rival = mailbox.clone();
            let ran = race_at(point, move || {
                rival.mark_read(ALEX, 2).expect("the rival reads");
            });
            mailbox.mark_read(ALEX, 1).expect("the message is read");
            assert!(ran.get(), "point {point}: the rival wrote first");
            assert_eq!(
                inbox(&mailbox, ALEX),
                expect(&[(2, "Second", true), (1, "First", true)]),
                "a read during a read, at point {point}"
            );
        }
    }

    #[test]
    fn a_delete_that_loses_a_write_to_another_write_retries_and_keeps_both() {
        for point in POINTS {
            let mailbox = racing_mailbox();
            alex_with(&mailbox, &["First", "Second", "Third"]);
            let rival = mailbox.clone();
            let ran = race_at(point, move || {
                rival.mark_read(ALEX, 3).expect("the rival reads");
            });
            mailbox.delete(ALEX, 1).expect("the message is deleted");
            assert!(ran.get(), "point {point}: the rival wrote first");
            assert_eq!(
                inbox(&mailbox, ALEX),
                expect(&[(3, "Third", true), (2, "Second", false)]),
                "a read during a delete, at point {point}"
            );

            let mailbox = racing_mailbox();
            alex_with(&mailbox, &["First", "Second", "Third"]);
            let rival = mailbox.clone();
            let ran = race_at(point, move || {
                rival.delete(ALEX, 1).expect("the rival deletes");
            });
            let lost = mailbox.delete(ALEX, 1);
            assert!(ran.get(), "point {point}: the rival wrote first");
            assert_eq!(
                lost,
                Err(MailError::NoMessage {
                    address: ALEX.to_owned(),
                    id: 1
                }),
                "the message the rival deleted first isn't there to delete again"
            );
            assert_eq!(
                inbox(&mailbox, ALEX),
                expect(&[(3, "Third", false), (2, "Second", false)]),
                "a delete during a delete, at point {point}: no other message went"
            );
        }
    }
}
