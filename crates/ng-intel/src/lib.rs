//! Local tracker rules and public suffix matching.
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::net::IpAddr;

pub fn registrable(host: &str) -> Option<String> {
    if host.parse::<IpAddr>().is_ok() {
        return None;
    }
    psl::domain_str(host.trim_end_matches('.')).map(str::to_ascii_lowercase)
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TrackerList {
    block: HashSet<String>,
    allow: HashSet<String>,
}
impl TrackerList {
    pub fn builtin() -> Self {
        Self::parse(include_str!("../data/trackers-builtin.txt"))
            .expect("valid bundled tracker rules")
    }
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        if text.len() > 50 * 1024 * 1024 {
            return Err("tracker list exceeds 50 MiB");
        }
        let mut list = Self::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() || line.starts_with('!') {
                continue;
            }
            let (allow, value) = if let Some(rule) = line.strip_prefix("@@||") {
                (true, rule.split_once('^').map(|v| v.0))
            } else if let Some(rule) = line.strip_prefix("||") {
                (false, rule.split_once('^').map(|v| v.0))
            } else {
                let mut fields = line.split_whitespace();
                let first = fields.next();
                (
                    false,
                    match first {
                        Some("0.0.0.0" | "127.0.0.1" | "::") => fields.next(),
                        single if fields.next().is_none() => single,
                        _ => None,
                    },
                )
            };
            let Some(value) = value else {
                continue;
            };
            let host = value.trim_end_matches('.').to_ascii_lowercase();
            if host.len() > 253
                || !host.split('.').all(|part| {
                    !part.is_empty()
                        && part.len() <= 63
                        && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
                || registrable(&host).is_none()
            {
                continue;
            }
            if allow {
                list.allow.insert(host);
            } else {
                list.block.insert(host);
            }
            if list.block.len() + list.allow.len() > 2_000_000 {
                return Err("too many tracker rules");
            }
        }
        Ok(list)
    }
    pub fn len(&self) -> usize {
        self.block.len() + self.allow.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn matches(&self, host: &str) -> bool {
        self.decision(host) == Some(true)
    }
    pub fn decision(&self, host: &str) -> Option<bool> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let domain = registrable(&host)?;
        let mut suffix = host.as_str();
        let mut hit = false;
        loop {
            if self.allow.contains(suffix) {
                return Some(false);
            }
            hit |= self.block.contains(suffix);
            if suffix == domain {
                break;
            }
            let Some((_, tail)) = suffix.split_once('.') else {
                break;
            };
            suffix = tail;
        }
        hit.then_some(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_rules_are_registrable_and_keep_shared_hosts_unlisted() {
        let list = TrackerList::builtin();
        assert!(list.len() >= 270);
        for host in &list.block {
            assert_eq!(registrable(host).as_deref(), Some(host.as_str()), "{host}");
        }
        assert!(list.matches("sdk.fpjs.io"));
        assert!(list.matches("pagead2.googlesyndication.com"));
        for host in [
            "www.google.com",
            "www.yahoo.com",
            "customer.amazonaws.com",
            "www.facebook.com",
            "example.test",
        ] {
            assert!(!list.matches(host), "{host}");
        }
    }
    #[test]
    fn matches_per_label_with_exceptions() {
        let list = TrackerList::parse(
            "||ads.example.co.uk^\n@@||stats.ads.example.co.uk^\n0.0.0.0 track.example.org",
        )
        .unwrap();
        assert!(list.matches("X.ADS.EXAMPLE.CO.UK"));
        assert!(!list.matches("NOTads.example.co.uk"));
        assert!(!list.matches("stats.ads.example.co.uk"));
        assert_eq!(
            registrable("a.b.example.co.uk").as_deref(),
            Some("example.co.uk")
        );
    }
}
