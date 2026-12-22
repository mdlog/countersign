//! Reading the registry's events, as the Stellar CLI prints them.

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
