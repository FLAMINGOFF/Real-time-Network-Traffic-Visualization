use crate::model::Flow;
use crate::trackers::Trackers;
use ng_geo::{AddrClass, classify};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct TrustRule {
    pub rule_id: u64,
    pub scope: String,
    pub app_id: Option<u32>,
    pub country: Option<String>,
    pub registrable: Option<String>,
    pub asn: Option<u32>,
    pub signal: Option<String>,
}
impl TrustRule {
    pub fn valid(&self) -> bool {
        match self.scope.as_str() {
            "app" => self.app_id.is_some(),
            "appDomain" => self.app_id.is_some() && self.registrable.is_some(),
            "domain" | "trackerAllow" => self.registrable.is_some(),
            "appCountry" => self.app_id.is_some() && self.country.is_some(),
            "asn" => self.asn.is_some(),
            "appSignal" => self.app_id.is_some() && self.signal.is_some(),
            _ => false,
        }
    }
    fn matches(&self, f: &Flow, id: &str) -> bool {
        let r = &f.row;
        match self.scope.as_str() {
            "trackerAllow" => {
                id == "TRACKER_DOMAIN"
                    && self.registrable.is_some()
                    && self.registrable == r.registrable
            }
            "app" => id != "TRACKER_DOMAIN" && self.app_id == Some(r.app_id),
            "appDomain" | "domain" => {
                id != "TRACKER_DOMAIN"
                    && (self.scope == "domain" || self.app_id == Some(r.app_id))
                    && self.registrable.is_some()
                    && self.registrable == r.registrable
            }
            "appCountry" => {
                id == "UNUSUAL_COUNTRY"
                    && self.app_id == Some(r.app_id)
                    && self.country.is_some()
                    && self.country == r.country
            }
            "asn" => {
                matches!(id, "UNUSUAL_COUNTRY" | "DIRECT_IP" | "NO_SNI")
                    && self.asn.is_some()
                    && self.asn == r.asn
            }
            "appSignal" => self.app_id == Some(r.app_id) && self.signal.as_deref() == Some(id),
            _ => false,
        }
    }
}

pub(crate) fn level(score: u8, sensitivity: &str) -> &'static str {
    let (low, medium, high) = match sensitivity {
        "high" => (15, 35, 60),
        "low" => (35, 55, 80),
        _ => (25, 45, 70),
    };
    if score >= high {
        "high"
    } else if score >= medium {
        "medium"
    } else if score >= low {
        "low"
    } else {
        "none"
    }
}

pub(crate) struct Policy<'a> {
    pub lists: &'a Trackers,
    pub trust: &'a [TrustRule],
    pub sensitivity: &'a str,
    pub watch: &'a BTreeSet<String>,
    pub learning: bool,
}

pub(crate) fn evaluate(f: &mut Flow, policy: &Policy<'_>) {
    let r = &f.row;
    let mut signals = Vec::new();
    if !policy.learning && r.country.as_ref().is_some_and(|c| policy.watch.contains(c)) {
        signals.push(("UNUSUAL_COUNTRY", 60));
    }
    if f.tls_seen
        && !f.ech
        && !matches!(r.name_source.as_str(), "sni" | "quicSni")
        && classify(r.remote_ip) == AddrClass::Public
    {
        signals.push(("NO_SNI", 25));
    }
    if f.tls_ip {
        signals.push(("SNI_IP_LITERAL", 15));
    }
    if f.background && !f.apple && r.launched_by.is_none() && r.initiated_locally == Some(true) {
        signals.push(("BACKGROUND_PROCESS", 20));
    }
    if r.bytes_up >= 10_000_000 && r.bytes_up >= r.bytes_down.saturating_mul(10) {
        signals.push(("HIGH_UPLOAD_RATIO", 15));
    }
    if r.host.as_ref().is_some_and(|s| policy.lists.matches(s)) {
        signals.push(("TRACKER_DOMAIN", 35));
    }
    signals.retain(|(id, _)| !policy.trust.iter().any(|rule| rule.matches(f, id)));
    let prob = signals
        .iter()
        .filter(|(id, _)| *id != "TRACKER_DOMAIN")
        .fold(1.0_f64, |acc, (_, w)| acc * (1. - *w as f64 / 100.));
    let r = &mut f.row;
    r.score = ((1. - prob) * 100.).round() as u8;
    r.privacy_score = if signals.iter().any(|(id, _)| *id == "TRACKER_DOMAIN") {
        35
    } else {
        0
    };
    r.risk = level(r.score, policy.sensitivity).into();
    r.reasons = signals.into_iter().map(|(id, _)| id.to_string()).collect();
}
