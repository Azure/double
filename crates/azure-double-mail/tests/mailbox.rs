//! Delivers mail to a mailbox and reads it back the way an emulator and a reader do: the inbox
//! appears on the first delivery, messages carry the service clock's time, ids grow per inbox and
//! are never reused, and every kind of bad input is refused with the error that names it.

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_mail::{AddressSummary, Attachment, Draft, MailError, Mailbox};

const ALEX: &str = "alex@contoso.example";
const BLAIR: &str = "blair@contoso.example";
const CASEY: &str = "casey@contoso.example";
const DREW: &str = "drew@contoso.example";
const SENDER: &str = "azure-noreply@contoso.example";

/// A mailbox whose clock is stopped at `seconds` after the Unix epoch, with the clock itself, so
/// a test moves time by setting it and never waits.
fn mailbox_at(seconds: u64) -> (Mailbox, ServiceClock) {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock
        .set(at(seconds), None)
        .expect("the clock is set without a version");
    (Mailbox::with_clock(clock.clone()), clock)
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn alert(to: &str) -> Draft {
    Draft::new(
        "monitor",
        SENDER,
        "Alert fired",
        "The alert 'high-cpu' fired.",
    )
    .to(to)
}

fn ids(mailbox: &Mailbox, address: &str, before: Option<u64>, limit: usize) -> Vec<u64> {
    mailbox
        .list(address, before, limit)
        .expect("the inbox lists")
        .messages
        .iter()
        .map(|message| message.id)
        .collect()
}

#[test]
fn an_inbox_appears_with_the_first_delivery_to_its_address() {
    let (mailbox, _) = mailbox_at(1_000);
    assert_eq!(mailbox.addresses(), []);

    let deliveries = mailbox
        .deliver(alert(ALEX))
        .expect("the draft is delivered");

    assert_eq!(deliveries.len(), 1);
    assert_eq!(
        (deliveries[0].address.as_str(), deliveries[0].id),
        (ALEX, 1)
    );
    assert_eq!(
        mailbox.addresses(),
        [AddressSummary {
            address: ALEX.to_owned(),
            messages: 1,
            unread: 1
        }]
    );
}

#[test]
fn a_delivered_message_keeps_every_field_of_its_draft() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = alert(ALEX)
        .cc(BLAIR)
        .html("<p>The alert fired.</p>")
        .related("alerts/high-cpu");

    mailbox.deliver(draft).expect("the draft is delivered");
    let message = mailbox.get(ALEX, 1).expect("the message is in the inbox");

    assert_eq!(message.id, 1);
    assert_eq!(message.from, SENDER);
    assert_eq!(message.to, [ALEX]);
    assert_eq!(message.cc, [BLAIR]);
    assert_eq!(message.subject, "Alert fired");
    assert_eq!(message.text, "The alert 'high-cpu' fired.");
    assert_eq!(message.html.as_deref(), Some("<p>The alert fired.</p>"));
    assert_eq!(message.source, "monitor");
    assert_eq!(message.related.as_deref(), Some("alerts/high-cpu"));
    assert!(!message.read);
}

#[test]
fn a_bcc_recipient_gets_a_copy_and_no_other_copy_lists_a_bcc_address() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = alert(ALEX).to(BLAIR).cc(CASEY).bcc(DREW);

    let delivered = mailbox.deliver(draft).expect("the draft is delivered");

    let reached: Vec<&str> = delivered
        .iter()
        .map(|delivery| delivery.address.as_str())
        .collect();
    assert_eq!(reached, [ALEX, BLAIR, CASEY, DREW]);
    for address in [ALEX, BLAIR, CASEY] {
        let copy = mailbox.get(address, 1).expect("the copy is in the inbox");
        assert_eq!(copy.to, [ALEX, BLAIR], "{address}");
        assert_eq!(copy.cc, [CASEY], "{address}");
        assert!(copy.bcc.is_empty(), "{address} sees {:?}", copy.bcc);
        assert!(
            !format!("{copy:?}").contains(DREW),
            "{address}'s copy names the bcc recipient: {copy:?}"
        );
    }
    let hidden = mailbox.get(DREW, 1).expect("the bcc recipient has a copy");
    assert_eq!(hidden.subject, "Alert fired");
    assert_eq!(hidden.to, [ALEX, BLAIR]);
    assert_eq!(hidden.cc, [CASEY]);
    assert_eq!(hidden.bcc, [DREW]);
}

#[test]
fn each_bcc_recipient_sees_its_own_address_and_no_other_bcc_address() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = alert(ALEX).bcc(" Casey@Contoso.Example ").bcc(DREW);

    mailbox.deliver(draft).expect("the draft is delivered");

    let casey = mailbox.get(CASEY, 1).expect("Casey has a copy");
    let drew = mailbox.get(DREW, 1).expect("Drew has a copy");
    assert_eq!(casey.bcc, ["Casey@Contoso.Example"]);
    assert_eq!(drew.bcc, [DREW]);
}

#[test]
fn a_draft_with_only_bcc_recipients_is_delivered_to_each() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = Draft::new("monitor", SENDER, "Alert fired", "t")
        .bcc(ALEX)
        .bcc(BLAIR);

    let delivered = mailbox.deliver(draft).expect("the draft is delivered");

    assert_eq!(delivered.len(), 2);
    let copy = mailbox.get(BLAIR, 1).expect("Blair has a copy");
    assert!(copy.to.is_empty() && copy.cc.is_empty());
    assert_eq!(copy.bcc, [BLAIR]);
}

#[test]
fn an_address_in_to_and_bcc_gets_one_copy() {
    let (mailbox, _) = mailbox_at(1_000);

    let delivered = mailbox
        .deliver(alert(ALEX).bcc("ALEX@contoso.example"))
        .expect("the draft is delivered");

    assert_eq!(delivered.len(), 1);
    assert_eq!(ids(&mailbox, ALEX, None, 10), [1]);
    let copy = mailbox.get(ALEX, 1).expect("Alex has a copy");
    assert_eq!(copy.to, [ALEX]);
    assert_eq!(copy.bcc, ["ALEX@contoso.example"]);
}

#[test]
fn a_message_keeps_its_reply_to_addresses_and_they_get_no_copy() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = alert(ALEX)
        .reply_to(" Support@Contoso.Example ")
        .reply_to(BLAIR);

    mailbox.deliver(draft).expect("the draft is delivered");

    let message = mailbox.get(ALEX, 1).expect("the message is in the inbox");
    assert_eq!(message.reply_to, ["Support@Contoso.Example", BLAIR]);
    assert_eq!(
        mailbox.addresses(),
        [AddressSummary {
            address: ALEX.to_owned(),
            messages: 1,
            unread: 1
        }]
    );
}

#[test]
fn a_message_keeps_its_headers_in_the_order_the_sender_added_them() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = alert(ALEX)
        .header("x-order-id", "1001")
        .header("X-Priority", "")
        .header("x-order-id", "1002");

    mailbox.deliver(draft).expect("the draft is delivered");

    let message = mailbox.get(ALEX, 1).expect("the message is in the inbox");
    assert_eq!(
        message.headers,
        [
            ("x-order-id".to_owned(), "1001".to_owned()),
            ("X-Priority".to_owned(), String::new()),
            ("x-order-id".to_owned(), "1002".to_owned()),
        ]
    );
}

#[test]
fn every_recipient_gets_the_attachments_with_their_bytes() {
    let (mailbox, _) = mailbox_at(1_000);
    let invoice = Attachment::new("invoice.txt", "text/plain", "Invoice 1001");
    let image = Attachment::new("pixel.bin", "application/octet-stream", vec![0, 159, 255]);
    let draft = alert(ALEX)
        .cc(BLAIR)
        .bcc(DREW)
        .attach(invoice.clone())
        .attach(image.clone());

    mailbox.deliver(draft).expect("the draft is delivered");

    for address in [ALEX, BLAIR, DREW] {
        let copy = mailbox.get(address, 1).expect("the copy is in the inbox");
        assert_eq!(
            copy.attachments,
            [invoice.clone(), image.clone()],
            "{address}"
        );
    }
    let first = &mailbox.get(ALEX, 1).expect("the copy").attachments[0];
    assert_eq!(first.name, "invoice.txt");
    assert_eq!(first.content_type, "text/plain");
    assert_eq!(first.content, b"Invoice 1001");
}

#[test]
fn a_message_without_the_optional_fields_has_none_of_them() {
    let (mailbox, _) = mailbox_at(1_000);

    mailbox
        .deliver(alert(ALEX))
        .expect("the draft is delivered");

    let message = mailbox.get(ALEX, 1).expect("the message is in the inbox");
    assert_eq!(message.bcc, Vec::<String>::new());
    assert_eq!(message.reply_to, Vec::<String>::new());
    assert_eq!(message.headers, []);
    assert_eq!(message.attachments, []);
}

#[test]
fn reading_a_message_keeps_its_headers_and_attachments() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = alert(ALEX)
        .bcc(ALEX)
        .reply_to(BLAIR)
        .header("x-order-id", "1001")
        .attach(Attachment::new("invoice.txt", "text/plain", "Invoice 1001"));
    mailbox.deliver(draft).expect("the draft is delivered");
    let unread = mailbox.get(ALEX, 1).expect("the message is in the inbox");

    let read = mailbox.mark_read(ALEX, 1).expect("the message is read");

    assert!(read.read);
    assert_eq!(read.bcc, unread.bcc);
    assert_eq!(read.reply_to, unread.reply_to);
    assert_eq!(read.headers, unread.headers);
    assert_eq!(read.attachments, unread.attachments);
}

#[test]
fn a_bad_bcc_or_reply_to_address_is_refused_with_its_field_and_reaches_no_inbox() {
    let (mailbox, _) = mailbox_at(1_000);

    assert_eq!(
        mailbox.deliver(alert(ALEX).bcc("drew")).map(|_| ()),
        Err(MailError::InvalidAddress {
            field: "bcc",
            address: "drew".to_owned(),
            reason: "it has no '@'"
        })
    );
    let refused = mailbox
        .deliver(alert(ALEX).reply_to("Support <support@contoso.example>"))
        .expect_err("the draft is refused");
    assert_eq!(
        refused,
        MailError::InvalidAddress {
            field: "reply-to",
            address: "Support <support@contoso.example>".to_owned(),
            reason: "it has a character that an address can't have"
        }
    );
    assert_eq!(
        refused.to_string(),
        "The reply-to address 'Support <support@contoso.example>' isn't an email address: it has a character that an address can't have. Use an address such as name@contoso.example."
    );
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn a_header_or_an_attachment_without_a_name_is_refused_and_reaches_no_inbox() {
    let (mailbox, _) = mailbox_at(1_000);

    let header = mailbox
        .deliver(alert(ALEX).header(" ", "1001"))
        .expect_err("the header has no name");
    let attachment = mailbox
        .deliver(alert(ALEX).attach(Attachment::new("", "text/plain", "Invoice 1001")))
        .expect_err("the attachment has no name");

    assert_eq!(header, MailError::UnnamedHeader);
    assert!(
        header.to_string().contains("Give each header a name"),
        "{header}"
    );
    assert_eq!(attachment, MailError::UnnamedAttachment);
    assert!(
        attachment
            .to_string()
            .contains("Give each attachment a file name"),
        "{attachment}"
    );
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn a_message_is_stamped_with_the_service_clock_and_never_waits_for_real_time() {
    let (mailbox, clock) = mailbox_at(1_000);
    mailbox
        .deliver(alert(ALEX))
        .expect("the first is delivered");
    clock
        .set(at(1_000 + 3_600), None)
        .expect("the clock moves an hour");
    mailbox
        .deliver(alert(ALEX))
        .expect("the second is delivered");

    assert_eq!(
        mailbox.get(ALEX, 1).expect("the first").received_at,
        at(1_000)
    );
    assert_eq!(
        mailbox.get(ALEX, 2).expect("the second").received_at,
        at(4_600)
    );
}

#[test]
fn a_message_to_several_addresses_reaches_each_inbox_with_an_id_of_its_own() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox.deliver(alert(BLAIR)).expect("a message for Blair");
    mailbox.deliver(alert(BLAIR)).expect("a message for Blair");

    let deliveries = mailbox
        .deliver(alert(ALEX).cc(BLAIR))
        .expect("the draft is delivered");

    let reached: Vec<(&str, u64)> = deliveries
        .iter()
        .map(|delivery| (delivery.address.as_str(), delivery.id))
        .collect();
    assert_eq!(reached, [(ALEX, 1), (BLAIR, 3)]);
    for (address, id) in reached {
        let message = mailbox.get(address, id).expect("the copy is in the inbox");
        assert_eq!(
            (message.to.as_slice(), message.cc.as_slice()),
            ([ALEX.to_owned()].as_slice(), [BLAIR.to_owned()].as_slice())
        );
    }
}

#[test]
fn an_address_named_twice_gets_one_copy_whatever_its_case() {
    let (mailbox, _) = mailbox_at(1_000);

    let deliveries = mailbox
        .deliver(
            alert(ALEX)
                .to("ALEX@Contoso.Example")
                .cc(" alex@contoso.example "),
        )
        .expect("the draft is delivered");

    assert_eq!(deliveries.len(), 1);
    assert_eq!(ids(&mailbox, ALEX, None, 10), [1]);
}

#[test]
fn an_address_names_one_inbox_whatever_its_case_or_surrounding_space() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox
        .deliver(alert("Alex@Contoso.Example"))
        .expect("delivered");

    assert_eq!(ids(&mailbox, "  ALEX@contoso.example", None, 10), [1]);
    assert_eq!(mailbox.get("alex@CONTOSO.example", 1).expect("found").id, 1);
    assert_eq!(mailbox.addresses().len(), 1);
    assert_eq!(mailbox.addresses()[0].address, ALEX);
}

#[test]
fn a_message_keeps_its_addresses_in_the_case_written_with_the_surrounding_space_removed() {
    let (mailbox, _) = mailbox_at(1_000);
    let draft = Draft::new("monitor", " Azure-NoReply@Contoso.Example ", "s", "t")
        .to("  Alex@Contoso.Example")
        .cc("Blair@Contoso.Example ");

    mailbox.deliver(draft).expect("delivered");

    let message = mailbox.get(ALEX, 1).expect("found under the key");
    assert_eq!(message.from, "Azure-NoReply@Contoso.Example");
    assert_eq!(message.to, ["Alex@Contoso.Example"]);
    assert_eq!(message.cc, ["Blair@Contoso.Example"]);
}

/// An address whose name is `pairs` copies of 'İ' (U+0130), which lowercases to two characters: an
/// 'i' and a combining dot above. The address is `pairs + 16` characters long as given and
/// `2 * pairs + 16` characters long in lowercase.
fn dotted(pairs: usize) -> String {
    format!("{}@contoso.example", "İ".repeat(pairs))
}

#[test]
fn an_address_that_is_exactly_the_longest_in_lowercase_finds_its_inbox() {
    let (mailbox, _) = mailbox_at(1_000);
    let address = dotted(119);

    let deliveries = mailbox
        .deliver(alert(&address))
        .expect("254 characters in lowercase is accepted");

    let returned = &deliveries[0].address;
    assert_eq!(returned.chars().count(), 254);
    assert_eq!(mailbox.get(returned, 1).expect("lookup by the key").id, 1);
    assert_eq!(ids(&mailbox, returned, None, 10), [1]);
    assert_eq!(ids(&mailbox, &address, None, 10), [1]);
    assert_eq!(mailbox.addresses()[0].address, *returned);
}

#[test]
fn an_address_that_is_longer_than_the_limit_only_in_lowercase_is_refused() {
    let (mailbox, _) = mailbox_at(1_000);
    let address = dotted(120);
    assert_eq!(address.chars().count(), 136, "short as given");

    let refused = mailbox.deliver(alert(&address));

    assert_eq!(
        refused.map(|_| ()),
        Err(MailError::InvalidAddress {
            field: "to",
            address,
            reason: "it is longer than 254 characters",
        })
    );
    assert_eq!(
        mailbox.addresses(),
        [],
        "no inbox under a key that can't be found"
    );
}

#[test]
fn ids_grow_in_each_inbox_and_are_never_used_again_after_a_delete() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..3 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }
    mailbox.deliver(alert(BLAIR)).expect("delivered");
    mailbox
        .delete(ALEX, 3)
        .expect("the newest message is deleted");

    let deliveries = mailbox.deliver(alert(ALEX)).expect("delivered");

    assert_eq!(deliveries[0].id, 4);
    assert_eq!(ids(&mailbox, ALEX, None, 10), [4, 2, 1]);
    assert_eq!(ids(&mailbox, BLAIR, None, 10), [1]);
}

#[test]
fn a_list_is_newest_first_and_pages_by_the_last_id_it_returned() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..5 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }

    let first = mailbox.list(ALEX, None, 2).expect("the first page");
    assert_eq!(
        first.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [5, 4]
    );
    assert!(first.more);

    assert_eq!(ids(&mailbox, ALEX, Some(4), 2), [3, 2]);

    let last = mailbox.list(ALEX, Some(2), 2).expect("the last page");
    assert_eq!(last.messages.iter().map(|m| m.id).collect::<Vec<_>>(), [1]);
    assert!(!last.more);
}

#[test]
fn a_list_of_zero_messages_is_refused_because_its_page_could_not_continue() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..3 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }

    for address in [ALEX, BLAIR] {
        let refused = mailbox
            .list(address, None, 0)
            .expect_err("no message is asked for");
        assert_eq!(refused, MailError::ZeroLimit, "{address}");
    }
    let one = mailbox
        .list(ALEX, None, 1)
        .expect("one message is asked for");
    assert_eq!((one.messages[0].id, one.more), (3, true));
    assert_eq!(ids(&mailbox, ALEX, Some(3), 1), [2], "the cursor continues");
}

#[test]
fn a_cursor_leaves_out_its_own_id_and_a_deleted_id_still_marks_its_place() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..5 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }
    mailbox
        .delete(ALEX, 3)
        .expect("the middle message is deleted");

    assert_eq!(ids(&mailbox, ALEX, None, 10), [5, 4, 2, 1]);
    assert_eq!(
        ids(&mailbox, ALEX, Some(6), 10),
        [5, 4, 2, 1],
        "past the newest"
    );
    assert_eq!(
        ids(&mailbox, ALEX, Some(5), 10),
        [4, 2, 1],
        "an existing id is left out"
    );
    assert_eq!(ids(&mailbox, ALEX, Some(4), 10), [2, 1]);
    assert_eq!(
        ids(&mailbox, ALEX, Some(3), 10),
        [2, 1],
        "a deleted id marks its place"
    );
    assert_eq!(
        ids(&mailbox, ALEX, Some(1), 10),
        Vec::<u64>::new(),
        "nothing is older than 1"
    );
    assert_eq!(
        ids(&mailbox, ALEX, Some(0), 10),
        Vec::<u64>::new(),
        "no id is below 0"
    );
    let end = mailbox.list(ALEX, Some(1), 10).expect("the page");
    assert!(!end.more);

    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let page = mailbox.list(ALEX, cursor, 1).expect("the page");
        let Some(last) = page.messages.last() else {
            break;
        };
        seen.push(last.id);
        cursor = Some(last.id);
        if page.more {
            continue;
        }
        break;
    }
    assert_eq!(
        seen,
        [5, 4, 2, 1],
        "a walk by the last id sees each message once"
    );
}

#[test]
fn a_list_is_newest_by_id_even_when_the_clock_moved_back_between_deliveries() {
    let (mailbox, clock) = mailbox_at(3_000);
    mailbox.deliver(alert(ALEX)).expect("delivered at 3000");
    clock.set(at(1_000), None).expect("the clock moves back");
    mailbox.deliver(alert(ALEX)).expect("delivered at 1000");
    clock.set(at(2_000), None).expect("the clock moves forward");
    mailbox.deliver(alert(ALEX)).expect("delivered at 2000");

    let page = mailbox.list(ALEX, None, 10).expect("the page");

    let listed: Vec<_> = page
        .messages
        .iter()
        .map(|message| (message.id, message.received_at))
        .collect();
    assert_eq!(listed, [(3, at(2_000)), (2, at(1_000)), (1, at(3_000))]);
}

#[test]
fn a_page_that_ends_exactly_at_the_oldest_message_says_there_is_no_more() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..4 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }

    let page = mailbox.list(ALEX, None, 4).expect("the page");

    assert_eq!(page.messages.len(), 4);
    assert!(!page.more);
}

#[test]
fn an_address_without_an_inbox_lists_nothing_and_stays_without_one() {
    let (mailbox, _) = mailbox_at(1_000);

    let page = mailbox.list(ALEX, None, 10).expect("an empty page");

    assert_eq!(page.messages.len(), 0);
    assert!(!page.more);
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn reading_a_message_marks_it_read_once_and_the_counts_follow() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox.deliver(alert(ALEX)).expect("delivered");
    mailbox.deliver(alert(ALEX)).expect("delivered");
    let before = mailbox.get(ALEX, 1).expect("the message");

    let read = mailbox.mark_read(ALEX, 1).expect("the message is read");
    let again = mailbox.mark_read(ALEX, 1).expect("reading again succeeds");

    assert!(read.read && again.read);
    assert!(mailbox.get(ALEX, 1).expect("the message").read);
    assert!(!mailbox.get(ALEX, 2).expect("the other message").read);
    assert!(!before.read, "a version already handed out doesn't change");
    let summary = &mailbox.addresses()[0];
    assert_eq!((summary.messages, summary.unread), (2, 1));
}

#[test]
fn deleting_a_message_removes_only_that_message() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..3 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }

    mailbox.delete(ALEX, 2).expect("the message is deleted");

    assert_eq!(ids(&mailbox, ALEX, None, 10), [3, 1]);
    assert_eq!(
        mailbox.get(ALEX, 2),
        Err(MailError::NoMessage {
            address: ALEX.to_owned(),
            id: 2
        })
    );
    assert_eq!(mailbox.addresses()[0].messages, 2);
}

#[test]
fn an_inbox_stays_listed_after_its_last_message_is_deleted() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox.deliver(alert(ALEX)).expect("delivered");

    mailbox.delete(ALEX, 1).expect("deleted");

    assert_eq!(
        mailbox.addresses(),
        [AddressSummary {
            address: ALEX.to_owned(),
            messages: 0,
            unread: 0
        }]
    );
}

#[test]
fn a_message_that_isnt_there_is_refused_by_every_operation_that_names_it() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox.deliver(alert(ALEX)).expect("delivered");
    let missing = |address: &str, id: u64| MailError::NoMessage {
        address: address.to_owned(),
        id,
    };

    assert_eq!(mailbox.get(ALEX, 9), Err(missing(ALEX, 9)));
    assert_eq!(
        mailbox.mark_read(ALEX, 9).map(|_| ()),
        Err(missing(ALEX, 9))
    );
    assert_eq!(mailbox.delete(ALEX, 9), Err(missing(ALEX, 9)));
    assert_eq!(mailbox.get(BLAIR, 1), Err(missing(BLAIR, 1)));
    assert_eq!(mailbox.delete(BLAIR, 1), Err(missing(BLAIR, 1)));
}

#[test]
fn a_bad_sender_or_recipient_is_refused_with_the_field_and_the_reason() {
    let (mailbox, _) = mailbox_at(1_000);
    let refused = |draft: Draft| mailbox.deliver(draft).expect_err("the draft is refused");

    assert_eq!(
        refused(Draft::new("monitor", "noreply", "s", "t").to(ALEX)),
        MailError::InvalidAddress {
            field: "from",
            address: "noreply".to_owned(),
            reason: "it has no '@'"
        }
    );
    assert_eq!(
        refused(alert("alex@")),
        MailError::InvalidAddress {
            field: "to",
            address: "alex@".to_owned(),
            reason: "nothing comes after the '@'"
        }
    );
    assert_eq!(
        refused(alert(ALEX).cc("Blair <blair@contoso.example>")),
        MailError::InvalidAddress {
            field: "cc",
            address: "Blair <blair@contoso.example>".to_owned(),
            reason: "it has a character that an address can't have"
        }
    );
}

#[test]
fn a_draft_without_recipients_or_a_source_is_refused() {
    let (mailbox, _) = mailbox_at(1_000);

    assert_eq!(
        mailbox.deliver(Draft::new("monitor", SENDER, "s", "t")),
        Err(MailError::NoRecipients)
    );
    assert_eq!(
        mailbox.deliver(Draft::new("  ", SENDER, "s", "t").to(ALEX)),
        Err(MailError::MissingSource)
    );
}

#[test]
fn a_refused_draft_reaches_no_inbox_even_when_some_recipients_are_fine() {
    let (mailbox, _) = mailbox_at(1_000);

    let refused = mailbox.deliver(alert(ALEX).to("blair").cc(BLAIR));

    assert_eq!(
        refused.map(|_| ()),
        Err(MailError::InvalidAddress {
            field: "to",
            address: "blair".to_owned(),
            reason: "it has no '@'"
        })
    );
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn a_bad_address_is_refused_by_every_operation_that_takes_one() {
    let (mailbox, _) = mailbox_at(1_000);
    let invalid = MailError::InvalidAddress {
        field: "address",
        address: "nobody".to_owned(),
        reason: "it has no '@'",
    };

    assert_eq!(
        mailbox.list("nobody", None, 10).map(|_| ()),
        Err(invalid.clone())
    );
    assert_eq!(mailbox.get("nobody", 1).map(|_| ()), Err(invalid.clone()));
    assert_eq!(
        mailbox.mark_read("nobody", 1).map(|_| ()),
        Err(invalid.clone())
    );
    assert_eq!(mailbox.delete("nobody", 1), Err(invalid));
}

#[test]
fn every_message_says_what_to_do_when_the_mailbox_refuses_it() {
    let message = MailError::NoRecipients.to_string();
    assert!(message.contains("Add at least one"), "{message}");
    let message = MailError::NoMessage {
        address: ALEX.to_owned(),
        id: 7,
    }
    .to_string();
    assert!(
        message.contains("no message 7") && message.contains("List the inbox"),
        "{message}"
    );
}

#[test]
fn the_message_for_a_bad_address_says_whose_address_it_is_once() {
    let inbox = MailError::InvalidAddress {
        field: "address",
        address: "nobody".to_owned(),
        reason: "it has no '@'",
    };
    let recipient = MailError::InvalidAddress {
        field: "cc",
        address: "nobody".to_owned(),
        reason: "it has no '@'",
    };

    assert_eq!(
        inbox.to_string(),
        "The address 'nobody' isn't an email address: it has no '@'. Use an address such as name@contoso.example."
    );
    assert_eq!(
        recipient.to_string(),
        "The cc address 'nobody' isn't an email address: it has no '@'. Use an address such as name@contoso.example."
    );
}

#[test]
fn clones_of_a_mailbox_share_its_inboxes() {
    let (mailbox, _) = mailbox_at(1_000);
    let producer = mailbox.clone();

    producer.deliver(alert(ALEX)).expect("delivered");

    assert_eq!(ids(&mailbox, ALEX, None, 10), [1]);
}

#[test]
fn reading_and_deleting_while_mail_arrives_loses_no_delivery_and_no_change() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..40 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }

    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..20 {
                    mailbox.deliver(alert(ALEX)).expect("delivered");
                }
            });
        }
        for _ in 0..2 {
            scope.spawn(|| {
                for id in 1..=20 {
                    mailbox.mark_read(ALEX, id).expect("a message is read");
                }
            });
        }
        scope.spawn(|| {
            for id in 21..=40 {
                mailbox.delete(ALEX, id).expect("a message is deleted");
            }
        });
    });

    let page = mailbox.list(ALEX, None, 1_000).expect("the inbox lists");
    let kept: Vec<u64> = page.messages.iter().map(|message| message.id).collect();
    let expected: Vec<u64> = (1..=20).chain(41..=120).rev().collect();
    assert_eq!(
        kept, expected,
        "every delivery is there once, in order, and every delete took its message"
    );
    for message in &page.messages {
        assert_eq!(
            message.read,
            message.id <= 20,
            "message {} lost or gained a read mark",
            message.id
        );
    }
}

#[test]
fn deliveries_from_many_threads_each_get_one_id_and_none_is_lost() {
    const THREADS: u64 = 8;
    const EACH: u64 = 25;
    let (mailbox, _) = mailbox_at(1_000);

    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                for _ in 0..EACH {
                    mailbox.deliver(alert(ALEX)).expect("delivered");
                }
            });
        }
    });

    let delivered = ids(&mailbox, ALEX, None, 1_000);
    assert_eq!(
        delivered,
        (1..=THREADS * EACH).rev().collect::<Vec<u64>>(),
        "every delivery has its own id, and there is no duplicate and no gap"
    );
}
