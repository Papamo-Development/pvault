use super::*;
use regex::{Regex, RegexBuilder};
struct Term {
    key: String,
    negative: bool,
    pattern: Regex,
}
pub(super) struct Query(Option<Vec<Term>>);
impl Query {
    pub fn parse(input: &str) -> Self {
        let mut quoted = false;
        let mut word = String::new();
        let mut terms = Vec::new();
        for c in input.chars().chain([' ']) {
            if c == '"' {
                quoted = !quoted
            } else if !quoted && c.is_whitespace() {
                if word.is_empty() {
                    continue;
                }
                let Some(term) = Term::parse(&word) else {
                    return Self(None);
                };
                terms.push(term);
                word.clear();
            } else {
                word.push(c)
            }
        }
        Self((!quoted).then_some(terms))
    }
    pub fn matches(&self, v: &OpenVault, i: usize) -> bool {
        let Some(terms) = &self.0 else { return false };
        let row = &v.rows[i];
        if terms.is_empty() {
            return true;
        }
        let Some(e) = v.file.database.root().entry_by_uuid(row.id) else {
            return false;
        };
        terms
            .iter()
            .all(|term| term.test(v, row, e) != term.negative)
    }
}
impl Term {
    fn parse(raw: &str) -> Option<Self> {
        let negative = raw.starts_with(['-', '!']);
        let raw = if negative { &raw[1..] } else { raw };
        let (key, value) = raw
            .split_once(':')
            .filter(|(k, _)| {
                matches!(
                    *k,
                    "title"
                        | "t"
                        | "user"
                        | "username"
                        | "u"
                        | "url"
                        | "notes"
                        | "n"
                        | "tag"
                        | "group"
                        | "g"
                        | "attr"
                        | "attach"
                        | "is"
                        | "pw"
                        | "password"
                        | "p"
                )
            })
            .unwrap_or(("", raw));
        let pattern = if let Some(exact) = value.strip_prefix('+') {
            format!("^{}$", regex::escape(exact))
        } else if let Some(re) = value.strip_prefix('*') {
            re.to_owned()
        } else {
            regex::escape(value)
                .replace(r"\*", ".*")
                .replace(r"\?", ".")
                .replace(r"\|", "|")
        };
        let pattern = RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .size_limit(1 << 20)
            .build()
            .ok()?;
        Some(Self {
            key: key.into(),
            negative,
            pattern,
        })
    }
    fn status(&self, e: &Entry) -> bool {
        (self.pattern.is_match("expired") && expired(e))
            || (self.pattern.is_match("weak") && health::weak(e.password().expose_secret()))
    }
    fn test(&self, v: &OpenVault, r: &Row, e: &Entry) -> bool {
        let m = |s: &str| self.pattern.is_match(s);
        match self.key.as_str() {
            "title" | "t" => m(&r.title),
            "user" | "username" | "u" => m(&r.user),
            "url" => m(&r.url),
            "notes" | "n" => m(e.notes()),
            _ => self.metadata(v, r, e),
        }
    }
    fn metadata(&self, v: &OpenVault, r: &Row, e: &Entry) -> bool {
        let m = |s: &str| self.pattern.is_match(s);
        match self.key.as_str() {
            "tag" => e.tags().iter().map(String::as_str).any(m),
            "attr" => e.custom_fields().keys().map(String::as_str).any(m),
            "attach" => e.attachments().iter().any(|a| m(a.name())),
            "group" | "g" => v.folders.iter().any(|f| f.id == r.group && m(&f.name)),
            "pw" | "password" | "p" => m(e.password().expose_secret()),
            "is" => self.status(e),
            _ => [r.title.as_str(), &r.user, &r.url, e.notes()]
                .into_iter()
                .chain(e.tags().iter().map(String::as_str))
                .any(m),
        }
    }
}
pub(super) fn expired(e: &Entry) -> bool {
    e.times().expires && e.times().expiry.secs() <= keepassxcr::model::Timestamp::now().secs()
}
