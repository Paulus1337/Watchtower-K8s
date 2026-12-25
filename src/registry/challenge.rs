use super::target::Target;
use crate::http::Response;

pub(super) enum Challenge {
    Bearer(Target, Option<String>),
    Basic,
    Unknown,
}

#[derive(Default)]
struct Offer {
    scheme: String,
    realm: Option<Target>,
    service: Option<String>,
}

impl Offer {
    fn new(scheme: String) -> Offer {
        Offer { scheme, ..Offer::default() }
    }
}

fn unquote(text: &str) -> (String, &str) {
    let (mut plain, mut escaped) = (String::new(), false);
    for (index, symbol) in text.char_indices() {
        if symbol == '"' && !escaped {
            return (plain, text.get(index + 1..).unwrap_or_default());
        }
        escaped = symbol == '\\' && !escaped;
        plain.extend((!escaped).then_some(symbol));
    }
    (plain, "")
}

fn words(text: &str) -> Vec<String> {
    text.split([',', ' ', '\t']).filter(|word| !word.is_empty()).map(str::to_ascii_lowercase).collect()
}

fn offers(challenge: &str) -> Vec<Offer> {
    let (mut found, mut last, mut rest) = (Vec::new(), Offer::default(), challenge);
    while let Some((names, after)) = rest.split_once('=') {
        let mut names = words(names);
        let name = names.pop().unwrap_or_default();
        for scheme in names {
            found.push(std::mem::replace(&mut last, Offer::new(scheme)));
        }
        let (text, tail) = match after.trim_start().strip_prefix('"') {
            Some(quoted) => unquote(quoted),
            None => after.split_once(',').map_or((after.to_owned(), ""), |(text, tail)| (text.to_owned(), tail)),
        };
        match name.as_str() {
            "realm" => last.realm = Target::parse(text.trim()),
            "service" => last.service = Some(text.trim().to_owned()).filter(|service| !service.is_empty()),
            _ => {}
        }
        rest = tail;
    }
    found.push(last);
    found.extend(words(rest).into_iter().map(Offer::new));
    found
}

pub(super) fn challenge(response: &Response, allowed: impl Fn(&Target) -> bool) -> Challenge {
    let stated = response.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("www-authenticate"));
    let offers: Vec<Offer> = stated.flat_map(|(_, value)| offers(value)).collect();
    let basic = offers.iter().any(|offer| offer.scheme == "basic");
    let bearer = offers.into_iter().filter(|offer| offer.scheme == "bearer").find_map(|offer| {
        let realm = offer.realm.filter(|realm| allowed(realm))?;
        Some(Challenge::Bearer(realm, offer.service))
    });
    bearer.unwrap_or(if basic { Challenge::Basic } else { Challenge::Unknown })
}
