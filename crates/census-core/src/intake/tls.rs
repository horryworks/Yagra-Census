// SPDX-License-Identifier: AGPL-3.0-only
//! Trusting a certificate a person pasted on a pull source (ADR-017).
//!
//! A tool in a closed network often serves a self-signed certificate, made for its own container
//! name, that no public root signed and that does not name the address Census reaches it by. So a
//! pasted certificate is trusted two ways:
//!
//! - **pinned:** a server presenting exactly that certificate is accepted, whatever name it
//!   carries. Only the holder of its private key can complete the handshake, so this is as strict
//!   as a name check, and stricter than trusting a CA.
//! - **as a root:** anything else is checked the ordinary way, with the pasted certificates added
//!   to the public roots, so a private CA's certificate works as one would expect (name checked).
//!
//! The handshake signatures are always checked with the same crypto provider reqwest uses.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{ring, CryptoProvider};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};

/// A paste holds at most this many certificates (a leaf and its chain, or a few CAs).
const MAX_CERTS: usize = 20;

/// The certificates in a PEM paste; `None` if it holds none, too many, or one that does not parse.
pub(crate) fn parse_pem(pem: &str) -> Option<Vec<CertificateDer<'static>>> {
    let certs: Vec<_> = CertificateDer::pem_slice_iter(pem.as_bytes())
        .collect::<Result<_, _>>()
        .ok()?;
    if certs.is_empty() || certs.len() > MAX_CERTS {
        return None;
    }
    // Each must be a certificate webpki can read, not just base64 between the markers.
    certs
        .iter()
        .all(|c| webpki::EndEntityCert::try_from(c).is_ok())
        .then_some(certs)
}

/// The TLS setup for a source with pasted certificates.
pub(super) fn client_config(pem: &str) -> Option<ClientConfig> {
    let verifier = verifier(pem)?;
    let config = ClientConfig::builder_with_provider(verifier.provider.clone())
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Some(config)
}

fn verifier(pem: &str) -> Option<Arc<Pinned>> {
    let pins = parse_pem(pem)?;
    // The ring provider reqwest's own `rustls-tls` builds. rustls 0.23.48 deprecated it for lack of
    // post-quantum key exchange; Census moves when reqwest's TLS does (aws-lc-rs needs a C build).
    #[allow(deprecated)]
    let provider = Arc::new(ring::default_provider());
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.add_parsable_certificates(pins.iter().cloned());
    let inner = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .ok()?;
    Some(Arc::new(Pinned {
        pins,
        inner,
        provider,
    }))
}

#[derive(Debug)]
struct Pinned {
    pins: Vec<CertificateDer<'static>>,
    inner: Arc<WebPkiServerVerifier>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if self.pins.iter().any(|p| p.as_ref() == end_entity.as_ref()) {
            return Ok(ServerCertVerified::assertion());
        }
        self.inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = include_str!("testdata/fake-yagra.pem");

    #[test]
    fn a_paste_holds_certificates_and_nothing_else() {
        assert_eq!(parse_pem(FAKE).map(|c| c.len()), Some(1));
        assert!(parse_pem("").is_none());
        assert!(parse_pem("hello").is_none());
        assert!(parse_pem(
            "-----BEGIN CERTIFICATE-----\nbm90IGEgY2VydA==\n-----END CERTIFICATE-----\n"
        )
        .is_none());
        assert!(client_config(FAKE).is_some());
    }

    #[test]
    fn the_pinned_certificate_passes_whatever_name_is_asked() {
        let pins = parse_pem(FAKE).unwrap();
        let verifier = verifier(FAKE).unwrap();
        // The certificate names yagra.example.com; Census reaches it by an address.
        let name = ServerName::try_from("192.0.2.10").unwrap();
        assert!(verifier
            .verify_server_cert(&pins[0], &[], &name, &[], UnixTime::now())
            .is_ok());
    }
}
