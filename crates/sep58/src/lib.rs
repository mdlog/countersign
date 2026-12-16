//! Format rules of SEP-58, "Contract Build Reproducibility for Verification"
//! (draft v0.6.0), as plain byte matchers.
//!
//! SEP-58 gives each field a regular expression. A contract cannot run a regex
//! engine, so each rule is written out by hand here and the test suite holds
//! it to the SEP's own expression. The same code runs in the registry contract
//! and in the command-line tool, so the two cannot disagree about what a
//! well-formed value is.
//!
//! SEP-58 also says "Values are ASCII strings". These matchers therefore
//! reject every byte outside printable ASCII, including where a regex class
//! such as `[^\s@/]` would accept one.
#![no_std]

/// Printable ASCII without the space: `!` to `~`.
fn graphic(byte: u8) -> bool {
    (0x21..=0x7e).contains(&byte)
}

/// Printable ASCII including the space.
fn graphic_or_space(byte: u8) -> bool {
    (0x20..=0x7e).contains(&byte)
}

fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

/// `bldimg`: a container image pinned by digest, with an explicit registry
/// host.
///
/// `^(?:localhost(?::\d+)?|[^\s@/]*[.:][^\s@/]*)/[^\s@]+@sha256:[0-9a-f]{64}$`
///
/// This checks the shape only. Whether the digest names a single-architecture
/// manifest, as the SEP requires, can only be answered by the image registry.
pub fn is_bldimg(value: &[u8]) -> bool {
    const MARKER: &[u8] = b"@sha256:";
    const TAIL: usize = MARKER.len() + 64;

    if value.len() <= TAIL {
        return false;
    }
    let (name, tail) = value.split_at(value.len() - TAIL);
    let (marker, digest) = tail.split_at(MARKER.len());
    if marker != MARKER || !digest.iter().copied().all(lower_hex) {
        return false;
    }
    if !name.iter().all(|&byte| graphic(byte) && byte != b'@') {
        return false;
    }
    // The host cannot contain a slash, so it ends at the first one.
    let Some(slash) = name.iter().position(|&byte| byte == b'/') else {
        return false;
    };
    let (host, path) = (&name[..slash], &name[slash + 1..]);
    if path.is_empty() {
        return false;
    }
    // `localhost:<port>` contains a colon, so the second test covers it too.
    host == b"localhost" || host.iter().any(|&byte| byte == b'.' || byte == b':')
}

/// `bldopt`: one long flag, with its value attached by `=` if it has one.
///
/// `^--[A-Za-z][A-Za-z0-9_-]*(=.+)?$`
pub fn is_bldopt(value: &[u8]) -> bool {
    let Some(name) = value.strip_prefix(b"--") else {
        return false;
    };
    let Some((first, rest)) = name.split_first() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    let name_end = rest
        .iter()
        .position(|&byte| !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'))
        .unwrap_or(rest.len());
    match rest[name_end..].split_first() {
        None => true,
        Some((b'=', flag_value)) => {
            !flag_value.is_empty() && flag_value.iter().copied().all(graphic_or_space)
        }
        Some(_) => false,
    }
}

/// `bldarg`: one argument, any non-empty single line.
///
/// `^.+$`
pub fn is_bldarg(value: &[u8]) -> bool {
    !value.is_empty() && value.iter().copied().all(graphic_or_space)
}

/// `source_uri`: a scheme, a colon, then anything without whitespace.
///
/// `^[a-zA-Z][a-zA-Z0-9+.-]*:\S+$`
pub fn is_source_uri(value: &[u8]) -> bool {
    // The scheme cannot contain a colon, so it ends at the first one.
    let Some(colon) = value.iter().position(|&byte| byte == b':') else {
        return false;
    };
    let (scheme, rest) = (&value[..colon], &value[colon + 1..]);
    let Some((first, scheme_rest)) = scheme.split_first() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && scheme_rest
            .iter()
            .all(|&byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
        && !rest.is_empty()
        && rest.iter().copied().all(graphic)
}

/// `source_sha256`: 64 lowercase hex digits.
///
/// `^[0-9a-f]{64}$`
pub fn is_source_sha256(value: &[u8]) -> bool {
    value.len() == 64 && value.iter().copied().all(lower_hex)
}
