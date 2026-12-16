//! Test support: a mailbox whose store lets a test run one write between another write's read of
//! an inbox and its publication, so a stale write happens when the test says and not when the
//! scheduler happens to allow it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use azure_double_ambient::ServiceClock;
use azure_double_state::{Precondition, Store};

use super::{Inbox, Mailbox};
use crate::Draft;

/// The point before a write reads the store, which is where a caller that already read an inbox
/// is stale.
pub(crate) const BEFORE_READ: u32 = 0;

/// The point after a write checked its precondition and before it publishes.
pub(crate) const BEFORE_PUBLISH: u32 = 1;

/// Both points a write can lose a race at.
pub(crate) const POINTS: [u32; 2] = [BEFORE_READ, BEFORE_PUBLISH];

/// A race that is waiting for its scheduling point.
struct Pending {
    /// How many scheduling points pass before the race runs.
    skip: u32,
    run: Box<dyn FnOnce()>,
}

thread_local! {
    /// What the next write on this thread runs at a scheduling point.
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// The scheduling point of the store in these tests: the pending race runs once, at the point it
/// waited for, and a write that the race makes starts its own points with nothing pending.
fn scheduling_point() {
    let due = PENDING.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(pending) = slot.as_mut()
            && pending.skip > 0
        {
            pending.skip -= 1;
            return None;
        }
        slot.take().map(|pending| pending.run)
    });
    if let Some(run) = due {
        run();
    }
}

/// A mailbox on a stopped clock whose store calls [`scheduling_point`], with no race pending.
pub(crate) fn racing_mailbox() -> Mailbox {
    PENDING.with(|slot| slot.borrow_mut().take());
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock.set(UNIX_EPOCH, None).expect("the clock is set");
    Mailbox {
        inboxes: Arc::new(Store::with_yield_point(scheduling_point)),
        clock,
    }
}

/// Runs `race` once at the `point` of the next write, which is [`BEFORE_READ`] or
/// [`BEFORE_PUBLISH`], and returns a flag that is set once it has run. A test asserts the flag,
/// because a race that didn't run proves nothing.
pub(crate) fn race_at(point: u32, race: impl FnOnce() + 'static) -> Rc<Cell<bool>> {
    let ran = Rc::new(Cell::new(false));
    let flag = Rc::clone(&ran);
    let run = Box::new(move || {
        race();
        flag.set(true);
    });
    PENDING.with(|slot| *slot.borrow_mut() = Some(Pending { skip: point, run }));
    ran
}

/// A draft from the monitor to `to` with the subject `subject`.
pub(crate) fn note(to: &str, subject: &str) -> Draft {
    Draft::new(
        "monitor",
        "azure-noreply@contoso.example",
        subject,
        "The alert fired.",
    )
    .to(to)
}

/// What the inbox under `key` holds, newest first, as (id, subject, read). It reads the store, so
/// it checks what a write left without relying on how a mailbox lists.
pub(crate) fn inbox(mailbox: &Mailbox, key: &str) -> Vec<(u64, String, bool)> {
    mailbox.inboxes.get(key).map_or_else(Vec::new, |current| {
        current
            .value
            .messages
            .iter()
            .rev()
            .map(|message| (message.id, message.subject.clone(), message.read))
            .collect()
    })
}

/// How many inboxes the mailbox has, empty ones included.
pub(crate) fn inbox_count(mailbox: &Mailbox) -> usize {
    mailbox.inboxes.snapshot().len()
}

/// Gives the address under `key` an empty inbox whose next message gets `next`, which is what an
/// address's inbox is after its messages up to `next - 1` were delivered and deleted.
pub(crate) fn inbox_that_next_gives(mailbox: &Mailbox, key: &str, next: u64) {
    let empty = Inbox {
        next_id: next,
        ..Inbox::new()
    };
    mailbox
        .inboxes
        .put(key, empty, Precondition::None)
        .expect("an unconditional write is accepted");
}
