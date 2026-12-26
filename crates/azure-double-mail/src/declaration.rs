//! How the mail service registers itself: it needs the service clock and offers the one
//! [`Mailbox`], which the services that send mail integrate with.

use azure_double_provider::registry::{Built, CLOCK, Category, Declaration, Handle};

use crate::{Mail, Mailbox};

/// The instance's one [`Mailbox`], offered by the `mail` service. A service that sends mail
/// declares it with `integrates`, so it sends mail when `mail` runs and never starts it.
pub const MAILBOX: Handle<Mailbox> = Handle::new("mail.mailbox");

/// The mail service's declaration: the service `mail`, which needs the service clock and offers
/// [`MAILBOX`]. It serves the mail management operations and no routes.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("mail", "The fake mail system.", |handles| {
        let clock = handles.require(&CLOCK)?;
        let mailbox = Mailbox::with_clock(clock);
        Ok(Built::new()
            .offer(&MAILBOX, mailbox.clone())
            .provider(Box::new(Mail::new(mailbox))))
    })
    .listed("Mail", Category::Other)
    .needs(&CLOCK)
    .offers(&MAILBOX)
    .management(&["mail"])
}
