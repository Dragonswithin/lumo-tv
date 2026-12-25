// SPDX-License-Identifier: GPL-2.0-or-later
//! The certificate by which a phone recognizes the TV.
//!
//! No authority has signed it. A phone remembers the certificate that it sees when it is
//! paired, and speaks with no other TV from then on. So the TV makes one at its first
//! start and keeps it for ever. It does not depend on the clock, which is wrong until the
//! TV has a network.
//!
//! If the file is damaged, there is a new certificate and all phones have to be paired
//! again. If it cannot be read at the moment, the TV gets one for this time only, and the
//! file stays.
use crate::store::Folder;
use lumo_line::json::{Value, hex, read, read_hex};
use rcgen::generate_simple_self_signed;
use rustls::ServerConfig;
use rustls::crypto::ring;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::io::{Error, Result};
use std::sync::Arc;

const FILE: &str = "certificate.json";
/// The name in the certificate. Phones look at the certificate and not at its name.
const NAME: &str = "lumo.local";

/// The certificate and its private key in their usual form, DER. It has no `Debug`,
/// because the key must never be printed.
pub struct Identity {
    certificate: Vec<u8>,
    key: Vec<u8>,
}

impl Identity {
    fn new() -> Result<Self> {
        let new = generate_simple_self_signed([NAME.to_owned()]).map_err(Error::other)?;
        Ok(Self {
            certificate: new.cert.der().to_vec(),
            key: new.signing_key.serialize_der(),
        })
    }

    fn read(text: &str) -> Option<Self> {
        let fields = read(text)?;
        let bytes = |name| match fields.iter().find(|(known, _)| known == name)? {
            (_, Value::Text(digits)) => read_hex(digits),
            _ => None,
        };
        Some(Self {
            certificate: bytes("certificate")?,
            key: bytes("key")?,
        })
    }

    fn text(&self) -> String {
        let fields = vec![
            ("certificate", hex(&self.certificate).into()),
            ("key", hex(&self.key).into()),
        ];
        Value::Object(fields).to_string()
    }

    pub fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    /// How the TV speaks with phones. It is an error if the two parts do not fit.
    pub fn config(&self) -> Result<Arc<ServerConfig>> {
        let certificate = CertificateDer::from(self.certificate.clone());
        let key = PrivatePkcs8KeyDer::from(self.key.clone());
        #[expect(
            deprecated,
            reason = "the other provider does not run on this processor"
        )]
        let provider = Arc::new(ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(Error::other)?
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key.into())
            .map_err(Error::other)?;
        Ok(Arc::new(config))
    }
}

/// Get the TV's certificate ready. `note` hears what the owner should know.
pub fn prepare(folder: &Folder, note: impl Fn(&str)) -> Result<Identity> {
    let text = folder.read(FILE);
    let known = match &text {
        Ok(Some(text)) => Identity::read(text).filter(|known| known.config().is_ok()),
        _ => None,
    };
    if let Some(known) = known {
        return Ok(known);
    }
    let new = Identity::new()?;
    match text {
        Ok(old) => {
            if old.is_some() {
                note("the certificate is damaged, so all phones have to be paired again");
            }
            if let Err(e) = folder.write(FILE, &new.text()) {
                note(&format!("cannot save the certificate: {e}"));
            }
        }
        Err(e) => note(&format!("cannot read the certificate: {e}")),
    }
    Ok(new)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::Scratch;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::{
        WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
    };
    use rustls::pki_types::{ServerName, UnixTime};
    use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct};
    use rustls::{ServerConnection, SignatureScheme};
    use std::cell::RefCell;

    /// The rule of Lumo Remote: exactly this certificate, whatever its name and its dates
    /// are.
    #[derive(Debug)]
    struct Pinned {
        certificate: CertificateDer<'static>,
        algorithms: WebPkiSupportedAlgorithms,
    }

    impl ServerCertVerifier for Pinned {
        fn verify_server_cert(
            &self,
            certificate: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            if *certificate != self.certificate {
                return Err(CertificateError::UnknownIssuer.into());
            }
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls12_signature(message, certificate, signature, &self.algorithms)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls13_signature(message, certificate, signature, &self.algorithms)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.algorithms.supported_schemes()
        }
    }

    /// A phone that knows this certificate.
    fn phone(identity: &Identity) -> Arc<ClientConfig> {
        #[expect(
            deprecated,
            reason = "the other provider does not run on this processor"
        )]
        let provider = Arc::new(ring::default_provider());
        let pinned = Pinned {
            certificate: identity.certificate.clone().into(),
            algorithms: provider.signature_verification_algorithms,
        };
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(pinned))
            .with_no_client_auth();
        Arc::new(config)
    }

    /// A TV for one test, and a phone that knows it.
    pub fn pair() -> (Arc<ServerConfig>, Arc<ClientConfig>) {
        let new = Identity::new().unwrap();
        let phone = phone(&new);
        (new.config().unwrap(), phone)
    }

    /// Whether the phone speaks with this TV.
    fn accepts(phone: &Arc<ClientConfig>, tv: Arc<ServerConfig>) -> bool {
        let name = ServerName::try_from("tv").unwrap();
        let mut phone = ClientConnection::new(phone.clone(), name).unwrap();
        let mut tv = ServerConnection::new(tv).unwrap();
        while phone.is_handshaking() || tv.is_handshaking() {
            let mut bytes = Vec::new();
            phone.write_tls(&mut bytes).unwrap();
            tv.read_tls(&mut bytes.as_slice()).unwrap();
            tv.process_new_packets().unwrap();
            let mut bytes = Vec::new();
            while tv.wants_write() {
                tv.write_tls(&mut bytes).unwrap();
            }
            let mut bytes = bytes.as_slice();
            while !bytes.is_empty() {
                phone.read_tls(&mut bytes).unwrap();
                if phone.process_new_packets().is_err() {
                    return false;
                }
            }
        }
        true
    }

    fn saved(folder: &Folder) -> Identity {
        Identity::read(&folder.read(FILE).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn a_phone_knows_the_tv_after_a_restart() {
        let scratch = Scratch::new("identity-same");
        let folder = scratch.folder();
        let quiet = |note: &str| panic!("{note}");
        let tv = || prepare(&folder, quiet).unwrap().config().unwrap();
        let first = tv();
        let phone = phone(&saved(&folder));
        assert!(accepts(&phone, first));
        assert!(accepts(&phone, tv()));
        let (stranger, _) = pair();
        assert!(!accepts(&phone, stranger));
    }

    #[test]
    fn a_damaged_file_gives_way_to_a_new_one() {
        let scratch = Scratch::new("identity-damaged");
        let folder = scratch.folder();
        let good = Identity::new().unwrap();
        let mixed = Identity {
            certificate: good.certificate.clone(),
            key: Identity::new().unwrap().key,
        };
        let half = good.text()[..200].to_owned();
        for text in [
            "",
            "{}",
            &half,
            &mixed.text(),
            &good.text().replace("30", "31"),
        ] {
            folder.write(FILE, text).unwrap();
            let notes = RefCell::new(Vec::new());
            let new = prepare(&folder, |note| notes.borrow_mut().push(note.to_owned())).unwrap();
            assert!(accepts(&phone(&saved(&folder)), new.config().unwrap()));
            let notes = notes.into_inner();
            assert!(
                notes.len() == 1 && notes[0].contains("damaged"),
                "{notes:?}"
            );
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_stays() {
        let scratch = Scratch::new("identity-unreadable");
        let folder = scratch.folder();
        // A folder in the place of the file is an error of its own kind.
        std::fs::create_dir(scratch.path().join(FILE)).unwrap();
        let notes = RefCell::new(Vec::new());
        let note = |note: &str| notes.borrow_mut().push(note.to_owned());
        assert!(prepare(&folder, note).is_ok());
        assert!(scratch.path().join(FILE).is_dir());
        assert_eq!(notes.borrow().len(), 1, "{notes:?}");
        // The program also works without a place for its files.
        std::fs::remove_dir_all(scratch.path()).unwrap();
        assert!(prepare(&folder, note).is_ok());
        assert!(notes.borrow()[1].contains("cannot save"), "{notes:?}");
    }
}
