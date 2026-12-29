// SPDX-License-Identifier: GPL-2.0-or-later
//! What a person reads when a server does not give what somebody has asked for.
//!
//! Every connector says the same sentence for the same trouble. What the server itself writes about
//! it never comes on the screen.
use crate::wire::Denial;
use std::io::{Error, ErrorKind};

pub(crate) const BAD: &str = "The server sent an unreadable reply.";
pub(crate) const GONE: &str = "This item is no longer available.";
pub(crate) const EXPIRED: &str = "Sign in again to see this library.";
pub(crate) const FORBIDDEN: &str = "This account cannot access that item.";
pub(crate) const OFFLINE: &str = "The server is not answering. Check the connection and try again.";
pub(crate) const ADDRESS: &str = "Use a local name or IP, or enter the full HTTPS address.";
pub(crate) const SAVE: &str = "Could not save the sign-in on this TV.";

/// The sentence for a request that has failed. Only an answer of the server can end a sign-in, never
/// a missing permission on the TV.
pub(crate) fn error(e: Error) -> &'static str {
    match Denial::of(&e) {
        Some(Denial::Unauthorized) => return EXPIRED,
        Some(Denial::Forbidden) => return FORBIDDEN,
        Some(Denial::Rejected) => return BAD,
        None => {}
    }
    match e.kind() {
        ErrorKind::NotFound => GONE,
        ErrorKind::InvalidData => BAD,
        _ => OFFLINE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_permissions_never_revoke_the_login() {
        assert_ne!(error(ErrorKind::PermissionDenied.into()), EXPIRED);
        assert_ne!(error(Error::from_raw_os_error(libc::EACCES)), EXPIRED);
    }
}
