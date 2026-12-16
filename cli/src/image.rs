//! Which build images a verifier is willing to run.
//!
//! SEP-58: "A digest pin protects integrity but not honesty: a malicious
//! image can emit attacker-chosen bytes from any source." So a verifier
//! names the repositories it accepts images from.

/// Accepted when the verifier names no repository of their own: the image
/// the Stellar Development Foundation publishes for the Stellar CLI.
pub const DEFAULT_SOURCES: &[&str] = &["docker.io/stellar/stellar-cli"];

/// The image reference without its tag and digest.
pub fn repository(bldimg: &str) -> &str {
    let name = bldimg.split('@').next().unwrap_or(bldimg);
    // A colon after the last slash starts a tag; one before it is a port.
    let last_part = name.rfind('/').map_or(0, |slash| slash + 1);
    match name[last_part..].find(':') {
        Some(colon) => &name[..last_part + colon],
        None => name,
    }
}

/// Whether the image comes from one of the accepted repositories.
pub fn allowed(bldimg: &str, sources: &[String]) -> bool {
    if bldimg.starts_with('-') {
        return false;
    }
    let repository = repository(bldimg);
    sources.iter().any(|source| source == repository)
}
