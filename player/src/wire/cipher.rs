// SPDX-License-Identifier: GPL-2.0-or-later
//! Which encryption Player prefers, and how fast a film comes with it.
//!
//! The processor of the TV, a Cortex-A9 with 800 MHz, has no instructions for AES. So the ciphers
//! with ChaCha20 are offered first, and most servers choose the first one that they know. All others
//! stay in the offer. Player opens no connection here, `wire` does.
//!
//! `Speed` counts the data of one film connection, and `wire` writes its one line into the log. The
//! line has no address and no title.
use rustls::{CipherSuite, crypto::CryptoProvider};
use std::sync::Arc;
use std::time::Duration;

/// A film comes to this in a few seconds, because the reader keeps more than that ready. Lists,
/// posters and most songs never do.
const ENOUGH: u64 = 32_000_000;

/// The same ARMv7 provider as in the phone service.
pub(super) fn provider() -> Arc<CryptoProvider> {
    #[expect(deprecated, reason = "ring is the provider available on this TV")]
    let mut selected = rustls::crypto::ring::default_provider();
    // Measured on December 30, 2026 with the ARM build of ring 0.17.14 under QEMU: 36 ns for a byte
    // with AES-256-GCM, 8.6 ns with ChaCha20-Poly1305. The tables of its authors for this processor
    // say about the same. A film with 80 Mbit/s would keep half a core busy with AES alone.
    selected
        .cipher_suites
        .sort_by_key(|suite| !is_chacha(suite.suite()));
    Arc::new(selected)
}

fn is_chacha(suite: CipherSuite) -> bool {
    matches!(
        suite,
        CipherSuite::TLS13_CHACHA20_POLY1305_SHA256
            | CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256
            | CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256
    )
}

/// What came through one connection, and the time that reading it took. That includes the wait for
/// the server and taking the encryption off, but not the time in which nobody asked.
#[derive(Default)]
pub(super) struct Speed {
    bytes: u64,
    spent: Duration,
}

impl Speed {
    /// Counts one read. Returns the Mbit/s when there is enough to tell.
    pub fn count(&mut self, bytes: usize, spent: Duration) -> Option<u64> {
        self.bytes += bytes as u64;
        self.spent += spent;
        let micros = u64::try_from(self.spent.as_micros()).ok()?.max(1);
        (self.bytes >= ENOUGH).then(|| self.bytes * 8 / micros)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chacha_comes_first_and_nothing_is_lost() {
        #[expect(deprecated, reason = "the same provider as above")]
        let usual = rustls::crypto::ring::default_provider().cipher_suites;
        let ours = provider().cipher_suites.clone();
        let first = ours.iter().take_while(|s| is_chacha(s.suite())).count();
        assert_eq!(first, 3);
        assert_eq!(ours[0].suite(), CipherSuite::TLS13_CHACHA20_POLY1305_SHA256);
        assert!(usual.len() == ours.len() && usual.iter().all(|suite| ours.contains(suite)));
    }

    #[test]
    fn the_rate_is_that_of_the_reads_alone() {
        let mut speed = Speed::default();
        // 16 KiB in 1.6384 ms are 80 Mbit/s.
        let one = Duration::from_nanos(1_638_400);
        let mut reads = 0;
        let rate = loop {
            reads += 1;
            if let Some(rate) = speed.count(16 * 1024, one) {
                break rate;
            }
        };
        assert_eq!((rate, reads), (80, ENOUGH.div_ceil(16 * 1024)));
    }
}
