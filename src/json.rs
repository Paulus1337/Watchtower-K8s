use serde_json::Value;
use std::collections::HashSet;

pub const NODES: usize = 20_000;

fn count(text: &[u8], marks: &[u8]) -> usize {
    let (mut quoted, mut escaped) = (false, false);
    let mark = |byte: &&u8| {
        let mark = !quoted && marks.contains(byte);
        (quoted, escaped) = match **byte {
            b'"' if !escaped => (!quoted, false),
            b'\\' => (quoted, !escaped),
            _ => (quoted, false),
        };
        mark
    };
    text.iter().filter(mark).count()
}

pub fn parse(text: &[u8], limit: usize) -> Option<Value> {
    (count(text, b"{[,") <= limit).then(|| serde_json::from_slice(text).ok()).flatten()
}

fn names(value: &Value) -> usize {
    match value {
        Value::Object(fields) => {
            let own: HashSet<String> = fields.keys().map(|name| name.to_uppercase().to_lowercase()).collect();
            own.len() + fields.values().map(names).sum::<usize>()
        }
        Value::Array(items) => items.iter().map(names).sum(),
        _ => 0,
    }
}

pub fn plain(text: &[u8], value: &Value) -> bool {
    count(text, b":") == names(value)
}
