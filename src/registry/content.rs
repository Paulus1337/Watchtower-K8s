use super::{Class, Error, error};
use crate::reference::is_digest;
use crate::{config, json, state};
use serde_json::Value;

const ENTRIES: usize = 64;

fn plain(text: &str) -> bool {
    let known = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
    (1..=32).contains(&text.len()) && text.bytes().all(known)
}

fn entry(item: &Value) -> Option<Option<String>> {
    let digest = item.get("digest").and_then(Value::as_str).filter(|digest| is_digest(digest))?;
    let Some(platform) = item.get("platform").filter(|platform| !platform.is_null()) else {
        return Some(Some(format!("*={digest}")));
    };
    let word = |name: &str| platform.get(name).and_then(Value::as_str);
    let (os, architecture) = config::usual(word("os")?, word("architecture")?);
    if architecture.is_empty() || os == "unknown" && architecture == "unknown" {
        return Some(None);
    }
    let variant = word("variant").filter(|text| plain(text)).map(|text| format!("/{text}")).unwrap_or_default();
    (plain(&os) && plain(&architecture)).then(|| Some(format!("{os}/{architecture}{variant}={digest}")))
}

pub(super) fn entries(digest: &str, body: &[u8]) -> Result<Vec<String>, Error> {
    let document = json::parse(body, json::NODES).unwrap_or_default();
    if document.get("schemaVersion").and_then(Value::as_u64) != Some(2) {
        return Err(error(Class::Registry, "the content is not a schema 2 manifest"));
    }
    let Some(manifests) = document.get("manifests") else {
        let id = document.pointer("/config/digest").and_then(Value::as_str).filter(|id| is_digest(id));
        return Ok([format!("*={digest}")].into_iter().chain(id.map(state::image)).collect());
    };
    let found: Option<Vec<_>> = manifests.as_array().into_iter().flatten().map(entry).collect();
    let Some(found) = found.filter(|_| json::plain(body, &document)) else {
        return Ok(vec![format!("*={digest}")]);
    };
    let mut found: Vec<String> = found.into_iter().flatten().collect();
    found.sort();
    found.dedup();
    if found.len() > ENTRIES {
        return Err(error(Class::Registry, "the index has more than 64 platform entries"));
    }
    Ok(found)
}
