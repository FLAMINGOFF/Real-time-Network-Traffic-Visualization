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
    pub team_id: Option<String>,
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
        if id == "SIGNER_CHANGED"
            || self.app_id.is_some()
                && self
                    .team_id
                    .as_ref()
                    .zip(r.team_id.as_ref())
                    .is_some_and(|(a, b)| a != b)
        {
            return false;
        }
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
    pub baseline: &'a crate::baseline::Baseline,
    pub rare: &'a BTreeSet<String>,
    pub browsers: &'a [serde_json::Value],
    pub home: Option<&'a str>,
    pub now: u64,
    pub idle_secs: u64,
    pub uploads: &'a std::collections::HashMap<u32, u64>,
}

pub(crate) fn evaluate(f: &mut Flow, policy: &Policy<'_>) {
    let r = &f.row;
    let mut signals = Vec::new();
    let age = policy.now.saturating_sub(r.first_seen_us);
    if (r.confidence < 40 || !f.parse_done) && age < 3_000_000
        || r.initiated_locally == Some(false) && r.tcp_state == "synReceived"
    {
        return;
    }
    let learned = policy.baseline.until != 0 && policy.now >= policy.baseline.until;
    if learned {
        if let Some(c) = r.country.as_deref()
            && Some(c) != policy.home
            && !policy
                .baseline
                .common(r.app_id, &format!("country:{c}"), policy.now)
        {
            let mut weight: f64 = if policy.watch.contains(c) {
                60.
            } else if policy.rare.contains(c) {
                40.
            } else {
                30.
            };
            if !policy.watch.contains(c) {
                if matches!(
                    r.asn,
                    Some(
                        13335
                            | 16509
                            | 14618
                            | 15169
                            | 396982
                            | 8075
                            | 20940
                            | 16625
                            | 54113
                            | 714
                            | 6185
                            | 32934
                            | 2906
                    )
                ) {
                    weight *= 0.5;
                }
                if policy.browsers.iter().any(|v| {
                    v.as_str()
                        .is_some_and(|id| r.group_key.strip_prefix("bundle:") == Some(id))
                }) || matches!(
                    r.group_key.as_str(),
                    "bundle:com.apple.Safari"
                        | "bundle:com.apple.SafariTechnologyPreview"
                        | "bundle:com.google.Chrome"
                        | "bundle:com.google.Chrome.canary"
                        | "bundle:org.mozilla.firefox"
                        | "bundle:com.microsoft.edgemac"
                        | "bundle:company.thebrowser.Browser"
                        | "bundle:com.brave.Browser"
                        | "bundle:com.operasoftware.Opera"
                        | "bundle:com.vivaldi.Vivaldi"
                ) {
                    weight *= 0.2;
                }
            }
            if r.location_uncertain {
                weight *= 0.3;
            }
            signals.push(("UNUSUAL_COUNTRY", weight.round() as u8));
        }
        if r.host.is_none()
            && age >= 3_000_000
            && r.bytes_up.saturating_add(r.bytes_down) >= 1024
            && !policy.baseline.common(r.app_id, "direct", policy.now)
        {
            signals.push(("DIRECT_IP", 15));
        }
        if matches!(r.proto.as_str(), "TCP" | "UDP")
            && !matches!(r.remote_port,22|53|80|123|143|443|465|500|587|853|993|995|1194|3478..=3481|4500|5223|5228|8080|8443|19302..=19309|51820)
            && !policy
                .baseline
                .common(r.app_id, &format!("port:{}", r.remote_port), policy.now)
        {
            signals.push(("NONSTANDARD_PORT", 10));
        }
        let first = policy.baseline.first(r.app_id).unwrap_or(r.first_seen_us);
        if first >= policy.baseline.until && policy.now.saturating_sub(first) < crate::DAY {
            signals.push(("NEW_APP", 10));
        }
    }
    if let Some(path) = &f.exec_path
        && (["/tmp/", "/private/tmp/", "/Volumes/"]
            .iter()
            .any(|p| path.starts_with(p))
            || path.starts_with("/private/var/folders/") && path.split('/').nth(6) == Some("T")
            || path
                .strip_prefix("/Users/")
                .and_then(|p| p.split_once('/'))
                .is_some_and(|(_, s)| {
                    s.starts_with("Downloads/") || s.starts_with("Library/Caches/")
                }))
    {
        signals.push(("EXEC_FROM_TEMP", 20));
    }
    if !f.apple
        && policy.idle_secs >= 300
        && policy.uploads.get(&r.app_id).copied().unwrap_or(0) >= 5_000_000
    {
        signals.push(("BACKGROUND_UPLOAD", 30));
    }
    match f.signing {
        ng_identity::Signing::Invalid => signals.push(("INVALID_SIGNATURE", 50)),
        ng_identity::Signing::Unsigned if !f.monitor_process => signals.push(("UNSIGNED", 15)),
        ng_identity::Signing::AdHoc if !f.monitor_process => signals.push(("ADHOC_SIGNED", 10)),
        _ => {}
    }
    if policy.trust.iter().any(|t| {
        t.app_id == Some(r.app_id)
            && t.team_id
                .as_ref()
                .zip(r.team_id.as_ref())
                .is_some_and(|(a, b)| a != b)
    }) {
        signals.push(("SIGNER_CHANGED", 50));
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
    let factor = match f.signing {
        ng_identity::Signing::Apple if r.category == "app" => 0.3,
        ng_identity::Signing::Apple if r.category == "commandLine" => 0.6,
        ng_identity::Signing::Apple => 0.2,
        ng_identity::Signing::AppStore => 0.7,
        ng_identity::Signing::DeveloperId => 0.85,
        _ => 1.0,
    };
    signals.sort_by_key(|(_, w)| std::cmp::Reverse(*w));
    let mut prob = 1.0;
    let mut bypass = 1.0;
    for &(id, weight) in &signals {
        let p = 1. - f64::from(weight) / 100.;
        match id {
            "SIGNER_CHANGED" | "INVALID_SIGNATURE" => bypass *= p,
            "TRACKER_DOMAIN" => {}
            _ => prob *= p,
        }
    }
    let r = &mut f.row;
    r.score = ((1. - (1. - factor * (1. - prob)) * bypass) * 100.).round() as u8;
    r.privacy_score = if signals.iter().any(|(id, _)| *id == "TRACKER_DOMAIN") {
        35
    } else {
        0
    };
    let risk = level(r.score, policy.sensitivity);
    if r.risk != risk {
        risk.clone_into(&mut r.risk);
    }
    if !r
        .reasons
        .iter()
        .map(String::as_str)
        .eq(signals.iter().map(|&(id, _)| id))
    {
        r.reasons = signals.into_iter().map(|(id, _)| id.to_string()).collect();
    }
}
