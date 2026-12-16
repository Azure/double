//! Delivers mail to a mailbox and reads it back the way an emulator and a reader do: the inbox
//! appears on the first delivery, messages carry the service clock's time, ids grow per inbox, and
//! every kind of bad input is refused with the error that names it.

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_mail::{Draft, MailError, Mailbox};

const ALEX: &str = "alex@contoso.example";
const BLAIR: &str = "blair@contoso.example";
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

/// The ids of the messages in the inbox, newest first. A delivery gives ids from 1 with no gap, so
/// the inbox holds every id from 1 up to the first one `get` doesn't find.
fn ids(mailbox: &Mailbox, address: &str) -> Vec<u64> {
    let mut found: Vec<u64> = (1..)
        .map_while(|id| mailbox.get(address, id).ok().map(|message| message.id))
        .collect();
    found.reverse();
    found
}

fn missing(address: &str, id: u64) -> MailError {
    MailError::NoMessage {
        address: address.to_owned(),
        id,
    }
}

#[test]
fn an_inbox_appears_with_the_first_delivery_to_its_address() {
    let (mailbox, _) = mailbox_at(1_000);
    assert_eq!(mailbox.get(ALEX, 1), Err(missing(ALEX, 1)));

    let deliveries = mailbox
        .deliver(alert(ALEX))
        .expect("the draft is delivered");

    assert_eq!(deliveries.len(), 1);
    assert_eq!(
        (deliveries[0].address.as_str(), deliveries[0].id),
        (ALEX, 1)
    );
    assert!(!mailbox.get(ALEX, 1).expect("the message is there").read);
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
fn ids_grow_in_each_inbox_with_each_delivery_to_it() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..3 {
        mailbox.deliver(alert(ALEX)).expect("delivered");
    }
    mailbox.deliver(alert(BLAIR)).expect("delivered");

    let deliveries = mailbox.deliver(alert(ALEX)).expect("delivered");

    assert_eq!(deliveries[0].id, 4);
    assert_eq!(ids(&mailbox, ALEX), [4, 3, 2, 1]);
    assert_eq!(ids(&mailbox, BLAIR), [1]);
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
    assert_eq!(ids(&mailbox, ALEX), [1]);
}

#[test]
fn an_address_names_one_inbox_whatever_its_case_or_surrounding_space() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox
        .deliver(alert("Alex@Contoso.Example"))
        .expect("delivered");

    assert_eq!(ids(&mailbox, "  ALEX@contoso.example"), [1]);
    assert_eq!(mailbox.get("alex@CONTOSO.example", 1).expect("found").id, 1);
    assert_eq!(ids(&mailbox, ALEX), [1]);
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
    assert_eq!(ids(&mailbox, returned), [1]);
    assert_eq!(ids(&mailbox, &address), [1]);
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
}

#[test]
fn a_message_that_isnt_there_is_refused_with_its_inbox_and_id() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox.deliver(alert(ALEX)).expect("delivered");

    assert_eq!(mailbox.get(ALEX, 9), Err(missing(ALEX, 9)));
    assert_eq!(mailbox.get(BLAIR, 1), Err(missing(BLAIR, 1)));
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
    assert_eq!(mailbox.get(ALEX, 1), Err(missing(ALEX, 1)));
    assert_eq!(mailbox.get(BLAIR, 1), Err(missing(BLAIR, 1)));
}

#[test]
fn a_bad_address_is_refused_when_reading_a_message() {
    let (mailbox, _) = mailbox_at(1_000);

    assert_eq!(
        mailbox.get("nobody", 1).map(|_| ()),
        Err(MailError::InvalidAddress {
            field: "address",
            address: "nobody".to_owned(),
            reason: "it has no '@'",
        })
    );
}

#[test]
fn every_message_says_what_to_do_when_the_mailbox_refuses_it() {
    let message = MailError::NoRecipients.to_string();
    assert!(message.contains("Add at least one"), "{message}");
    let message = missing(ALEX, 7).to_string();
    assert!(
        message.contains("no message 7") && message.contains("Use an ID that a delivery returned"),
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

    assert_eq!(ids(&mailbox, ALEX), [1]);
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

    assert_eq!(
        ids(&mailbox, ALEX),
        (1..=THREADS * EACH).rev().collect::<Vec<u64>>(),
        "every delivery has its own id, and there is no duplicate and no gap"
    );
}
