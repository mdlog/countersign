//! Reading the registry's events, as the Stellar CLI prints them.

use std::str::FromStr;
use stellar_xdr::{Limits, ScAddress, ScSymbol, ScVal, WriteXdr};

/// Someone asked verifiers to follow a recipe for a wasm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub author: String,
    pub wasm_hash: String,
    pub recipe_id: String,
}

/// Ledgers to ask about at a time. The RPC server looks at 10,000 per
/// question, and answers "none" without saying that it stopped there.
const WINDOW: u32 = 9_000;

pub fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_address(value: &str) -> bool {
    value.len() == 56
        && value.starts_with(['G', 'C'])
        && value
            .bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7'))
}

/// The requests among the events printed, one JSON object to a line. Anything
/// else is skipped, and so is a request whose values are not what they should
/// be.
pub fn requests(printed: &str) -> Vec<Request> {
    printed
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["event_name"] == "Requested")
        .filter_map(|event| {
            let text = |name: &str| event["params"][name].as_str().map(str::to_string);
            Some(Request {
                author: text("author").filter(|value| is_address(value))?,
                wasm_hash: text("wasm_hash").filter(|value| is_hash(value))?,
                recipe_id: text("recipe_id").filter(|value| is_hash(value))?,
            })
        })
        .collect()
}

/// The ledgers to start asking from, to see every event from `first` to
/// `last`.
pub fn windows(first: u32, last: u32) -> Vec<u32> {
    (first..=last).step_by(WINDOW as usize).collect()
}

/// The filter that picks requests out of a registry's events: the topics are
/// the symbol `requested`, the wasm hash and the author. With an author named,
/// the server leaves out everybody else's, so that nobody can bury them.
pub fn request_topics(author: Option<&str>) -> Result<String, String> {
    let encode = |value: ScVal| {
        value
            .to_xdr_base64(Limits::none())
            .map_err(|e| e.to_string())
    };
    let name = ScSymbol("requested".try_into().map_err(|_| "a symbol")?);
    let author = match author {
        None => "*".to_string(),
        Some(address) => encode(ScVal::Address(
            ScAddress::from_str(address).map_err(|_| format!("{address:?} is not an address"))?,
        ))?,
    };
    Ok(format!("{},*,{author}", encode(ScVal::Symbol(name))?))
}

/// Where to go on asking after a full page of `size` events: the last one's
/// id. `None` when the page was not full, so there are no more.
pub fn next_page(printed: &str, size: usize) -> Option<String> {
    let mut ids: Vec<String> = printed
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|event| event["id"].as_str().map(str::to_string))
        .collect();
    if ids.len() < size {
        return None;
    }
    ids.pop()
}
