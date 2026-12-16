//! Reading the metadata a contract wasm carries.

use std::fmt;
use std::io::Cursor;
use stellar_xdr::{Limited, Limits, ReadXdr, ScMetaEntry};
use wasmparser::{Parser, Payload};

/// The custom section Soroban contracts keep their metadata in.
const SECTION: &str = "contractmetav0";

/// More metadata than any real contract carries; a bound on what is decoded.
const MAX_METADATA_BYTES: usize = 1 << 20;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetaError {
    NotWasm(String),
    BadMetadata(String),
}

impl fmt::Display for MetaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetaError::NotWasm(why) => write!(f, "this is not a wasm file: {why}"),
            MetaError::BadMetadata(why) => {
                write!(f, "the contract's metadata cannot be read: {why}")
            }
        }
    }
}

/// Every metadata entry in the wasm, as `(key, value)`, in recorded order.
pub fn entries(wasm: &[u8]) -> Result<Vec<(String, String)>, MetaError> {
    let mut found = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        let payload = payload.map_err(|e| MetaError::NotWasm(e.to_string()))?;
        let Payload::CustomSection(section) = payload else {
            continue;
        };
        if section.name() != SECTION {
            continue;
        }
        let data = section.data();
        let limits = Limits {
            depth: 16,
            len: MAX_METADATA_BYTES,
        };
        let mut reader = Limited::new(Cursor::new(data), limits);
        for entry in ScMetaEntry::read_xdr_iter(&mut reader) {
            let ScMetaEntry::ScMetaV0(entry) =
                entry.map_err(|e| MetaError::BadMetadata(e.to_string()))?;
            let key = entry
                .key
                .to_utf8_string()
                .map_err(|e| MetaError::BadMetadata(e.to_string()))?;
            let val = entry
                .val
                .to_utf8_string()
                .map_err(|e| MetaError::BadMetadata(e.to_string()))?;
            found.push((key, val));
        }
    }
    Ok(found)
}
