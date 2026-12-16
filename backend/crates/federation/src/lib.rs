//! Building blocks of the federation (E05) that need no web framework: the domain of an instance, the discovery
//! documents (WebFinger, NodeInfo), the signing keys, the actor document `ff:Company` and the documents `ff:Invoice`
//! and `ff:InvoiceStatus` of the vocabulary `ns/v1` (docs/federation.md, docs/vocabulary.md). The HTTP routes and the
//! discovery client live in `fedifinance-api`.

pub mod actor;
pub mod document;
pub mod domain;
pub mod handshake;
pub mod keys;
pub mod nodeinfo;
pub mod security;
pub mod signature;
pub mod webfinger;

pub use actor::Actor;
pub use domain::{Domain, Scheme};

/// A domain or a document received from another instance violates the specification.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("invalid domain: {0}")]
    InvalidDomain(String),
    #[error("invalid document: {0}")]
    InvalidDocument(String),
    #[error("invalid key: {0}")]
    InvalidKey(String),
}
