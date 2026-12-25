use ureq::http::Uri;

pub(super) type Site = (bool, String, u16);

#[derive(Clone)]
pub(super) struct Target {
    pub(super) secure: bool,
    pub(super) authority: String,
    pub(super) rest: String,
    host: String,
    port: u16,
}

impl Target {
    pub(super) fn parse(url: &str) -> Option<Target> {
        let uri = url.parse::<Uri>().ok()?;
        let secure = match uri.scheme_str()? {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let authority = uri.authority().filter(|authority| !authority.as_str().contains('@'))?;
        let port = match authority.as_str().strip_prefix(authority.host()) {
            Some("") if secure => 443,
            Some("") => 80,
            _ => authority.port_u16()?,
        };
        let rest = uri.path_and_query().map(ToString::to_string).unwrap_or_default();
        let host = authority.host().to_ascii_lowercase();
        Some(Target { secure, authority: authority.to_string(), rest, host, port })
    }

    fn scheme(&self) -> &'static str {
        if self.secure { "https" } else { "http" }
    }

    pub(super) fn url(&self) -> String {
        format!("{}://{}{}", self.scheme(), self.authority, self.rest)
    }

    pub(super) fn origin(&self) -> (bool, &str, u16) {
        (self.secure, &self.host, self.port)
    }

    pub(super) fn site(&self) -> Site {
        (self.secure, self.host.clone(), self.port)
    }

    pub(super) fn image(&self) -> Option<(&str, &str)> {
        let (root, rest) = self.rest.split_once("/v2/")?;
        rest.rsplit_once("/manifests/").map(|(repository, _)| (root, repository))
    }

    pub(super) fn at(&self, rest: String) -> Target {
        Target { rest, ..self.clone() }
    }

    pub(super) fn follow(&self, location: &str) -> Option<Target> {
        let local = location.starts_with('/') && !location.starts_with("//");
        let prefix = if local { format!("{}://{}", self.scheme(), self.authority) } else { String::new() };
        Target::parse(&format!("{prefix}{location}")).filter(|next| next.secure || next.origin() == self.origin())
    }
}
