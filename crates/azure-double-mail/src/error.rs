//! Why a mailbox call failed.

use std::error::Error;
use std::fmt;

/// Why a [`Mailbox`](crate::Mailbox) call failed. The mailbox is unchanged.
///
/// Each message says what failed, why, and what to do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailError {
    /// An address isn't an email address.
    InvalidAddress {
        /// Where the address was given: `from`, `to`, `cc`, `bcc`, `reply-to`, or `address`.
        field: &'static str,
        /// The address as given.
        address: String,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A draft has no `to`, `cc`, or `bcc` address, so no inbox would receive it.
    NoRecipients,
    /// A draft doesn't say which emulator sent it.
    MissingSource,
    /// A draft has a header whose name is empty.
    UnnamedHeader,
    /// A draft has an attachment whose name is empty.
    UnnamedAttachment,
    /// The inbox has used every message id up to the highest one, so it can't take another message.
    NoIdLeft {
        /// The inbox's address.
        address: String,
    },
    /// The service clock is before 1970 or after 9999, the years a message's received time can
    /// hold, so a delivery has no received time to give.
    ClockOutOfRange,
    /// A list asked for zero messages, so its page couldn't say where the next page starts.
    ZeroLimit,
    /// The inbox has no message with this id: it never had one, or the message was deleted.
    NoMessage {
        /// The inbox's address.
        address: String,
        /// The message id that isn't there.
        id: u64,
    },
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAddress {
                field,
                address,
                reason,
            } => {
                let which = if *field == "address" {
                    "address".to_owned()
                } else {
                    format!("{field} address")
                };
                write!(
                    f,
                    "The {which} '{address}' isn't an email address: {reason}. Use an address such as name@contoso.example."
                )
            }
            Self::NoRecipients => f.write_str(
                "The message has no recipients, so no inbox would receive it. Add at least one 'to', 'cc', or 'bcc' address.",
            ),
            Self::MissingSource => f.write_str(
                "The message doesn't say which emulator sent it. Give the emulator's name as the source, such as 'monitor'.",
            ),
            Self::UnnamedHeader => f.write_str(
                "The message has a header with no name. Give each header a name, such as 'x-order-id'.",
            ),
            Self::UnnamedAttachment => f.write_str(
                "The message has an attachment with no name. Give each attachment a file name, such as 'invoice.txt'.",
            ),
            Self::NoIdLeft { address } => write!(
                f,
                "The inbox '{address}' has used every message ID up to 9007199254740991, so it can't take another message. Deliver to a different address."
            ),
            Self::ClockOutOfRange => f.write_str(
                "The service clock is before 1970 or after 9999, the years a message's received time can hold, so the message can't be delivered. Set the service clock to a time from 1970 through 9999.",
            ),
            Self::ZeroLimit => f.write_str(
                "A list of 0 messages is empty, so it can't say where the next page starts. Ask for at least 1 message.",
            ),
            Self::NoMessage { address, id } => write!(
                f,
                "The inbox '{address}' has no message {id}: it was never delivered or was deleted. List the inbox to see its message ids."
            ),
        }
    }
}

impl Error for MailError {}
