use serde_json::Value;

pub const NODES: usize = 20_000;

pub fn parse(text: &[u8], limit: usize) -> Option<Value> {
    let (mut quoted, mut escaped) = (false, false);
    let node = |byte: &&u8| {
        let node = !quoted && matches!(**byte, b'{' | b'[' | b',');
        (quoted, escaped) = match **byte {
            b'"' if !escaped => (!quoted, false),
            b'\\' => (quoted, !escaped),
            _ => (quoted, false),
        };
        node
    };
    let nodes = text.iter().filter(node).count();
    (nodes <= limit).then(|| serde_json::from_slice(text).ok()).flatten()
}
