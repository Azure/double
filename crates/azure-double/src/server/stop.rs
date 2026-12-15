//! The requests that stop the server: Ctrl+C on every platform, plus SIGTERM on Unix and
//! Ctrl+Break or closing the console on Windows.

use std::io;
use std::task::{Context, Poll};

#[cfg(unix)]
use tokio::signal::unix::{Signal, SignalKind, signal};
#[cfg(windows)]
use tokio::signal::windows::{CtrlBreak, CtrlC, CtrlClose, ctrl_break, ctrl_c, ctrl_close};

/// The stop requests, registered when the value is created so that none arriving after
/// readiness is reported can be missed.
#[cfg(unix)]
pub(super) struct Stop {
    interrupt: Signal,
    terminate: Signal,
}

#[cfg(unix)]
impl Stop {
    pub(super) fn register() -> io::Result<Self> {
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    /// Ready once any stop request has arrived.
    pub(super) fn poll(&mut self, context: &mut Context<'_>) -> Poll<()> {
        if self.interrupt.poll_recv(context).is_ready()
            || self.terminate.poll_recv(context).is_ready()
        {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// The stop requests, registered when the value is created so that none arriving after
/// readiness is reported can be missed.
#[cfg(windows)]
pub(super) struct Stop {
    interrupt: CtrlC,
    interrupt_break: CtrlBreak,
    close: CtrlClose,
}

#[cfg(windows)]
impl Stop {
    pub(super) fn register() -> io::Result<Self> {
        Ok(Self {
            interrupt: ctrl_c()?,
            interrupt_break: ctrl_break()?,
            close: ctrl_close()?,
        })
    }

    /// Ready once any stop request has arrived.
    pub(super) fn poll(&mut self, context: &mut Context<'_>) -> Poll<()> {
        if self.interrupt.poll_recv(context).is_ready()
            || self.interrupt_break.poll_recv(context).is_ready()
            || self.close.poll_recv(context).is_ready()
        {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
