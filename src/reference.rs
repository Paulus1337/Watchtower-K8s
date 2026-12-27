#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reference {
    pub host: String,
    pub repository: String,
    pub tag: String,
    pub digest: String,
}

impl Reference {
    pub fn name(&self) -> String {
        format!("{}/{}", self.host, self.repository)
    }

    pub fn tagged(&self) -> String {
        let mark = if is_digest(&self.tag) { '@' } else { ':' };
        format!("{}/{}{mark}{}", self.host, self.repository, self.tag)
    }
}

fn hex(text: &str, size: usize) -> bool {
    text.len() == size && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn component(text: &str) -> bool {
    let word = |c: char| c.is_ascii_digit() || c.is_ascii_lowercase();
    let separator = |run: &str| matches!(run, "." | "_" | "__") || run.bytes().all(|byte| byte == b'-');
    text.starts_with(word) && text.ends_with(word) && text.split(word).all(separator)
}

pub(crate) fn split(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, Some(port)),
        _ => (text, None),
    }
}

fn domain(text: &str) -> bool {
    let digits = |port: &str| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    let address = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b':');
    let label = |text: &str| {
        let edge = |c: char| c.is_ascii_alphanumeric();
        text.starts_with(edge) && text.ends_with(edge) && text.bytes().all(|byte| edge(byte.into()) || byte == b'-')
    };
    let (host, port) = split(text);
    let literal = host.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
    port.is_none_or(digits) && literal.map_or_else(|| host.split('.').all(label), address)
}

fn parts(image: &str) -> (&str, Option<&str>, Option<&str>) {
    let (rest, digest) = image.split_once('@').map_or((image, None), |(rest, digest)| (rest, Some(digest)));
    match rest.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, Some(tag), digest),
        _ => (rest, None, digest),
    }
}

pub fn plain(image: &str) -> &str {
    image.split_once('@').map_or(image, |(rest, _)| rest)
}

pub fn pinned(image: &str, digest: &str) -> String {
    let (name, tag, _) = parts(image);
    format!("{name}:{}@{digest}", tag.unwrap_or("latest"))
}

pub fn parse(image: &str) -> Result<Reference, String> {
    let (name, tag, digest) = parts(image);
    let (host, remote) = match name.split_once('/') {
        Some((host, remote)) if host == "localhost" || host.contains(['.', ':']) || host != host.to_lowercase() => {
            (if host == "index.docker.io" { "docker.io" } else { host }, remote)
        }
        _ => ("docker.io", name),
    };
    let repository =
        if host == "docker.io" && !remote.contains('/') { format!("library/{remote}") } else { remote.into() };
    let lower = host.to_ascii_lowercase();
    let renamed = host != "docker.io" && ["docker.io", "index.docker.io"].contains(&lower.as_str());
    let length = if domain(host) { repository.len() } else { host.len() + 1 + repository.len() };
    let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let tagged = |tag: &str| {
        let rest = |byte: u8| word(byte) || byte == b'.' || byte == b'-';
        tag.len() <= 128 && tag.bytes().next().is_some_and(word) && tag.bytes().all(rest)
    };
    let digested = |digest: &str| {
        let sized =
            |(algorithm, size): &(&str, usize)| digest.strip_prefix(algorithm).is_some_and(|rest| hex(rest, *size));
        [("sha256:", 64), ("sha384:", 96), ("sha512:", 128)].iter().any(sized)
    };
    let checks = [
        (hex(image, 64), "an image id is not a name"),
        (renamed || split(host).0.len() > 253 || !domain(host) && !component(host), "invalid host"),
        (!repository.split('/').all(component), "invalid repository"),
        (length > 255, "repository too long"),
        (!tag.is_none_or(tagged), "invalid tag"),
        (!digest.is_none_or(digested), "invalid digest"),
    ];
    match checks.iter().find(|(failed, _)| *failed) {
        Some((_, reason)) => Err(reason.to_string()),
        None => Ok(Reference {
            host: lower,
            repository,
            tag: tag.unwrap_or(if digest.is_none() { "latest" } else { "" }).into(),
            digest: digest.unwrap_or_default().into(),
        }),
    }
}

pub fn is_digest(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|rest| hex(rest, 64))
}

pub fn image_id(value: &str) -> Option<(String, String)> {
    let value = value.split_once("://").map_or(value, |(_, rest)| rest);
    let Some((name, digest)) = value.rsplit_once('@') else {
        let id = value.strip_prefix("sha256:").unwrap_or(value);
        return hex(id, 64).then(|| (String::new(), format!("sha256:{id}")));
    };
    let reference = parse(name).ok().filter(|_| is_digest(digest))?;
    Some((reference.name(), digest.into()))
}
