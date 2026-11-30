use crate::{
    baseline::Baseline,
    model::{Flow, Key},
    rules::{Policy, TrustRule, evaluate},
    trackers::Trackers,
};
use ng_identity::Signing;
use std::collections::{BTreeSet, HashMap};

fn sample() -> Flow {
    let mut f = Flow::new(
        1,
        Key {
            proto: 6,
            local: "10.0.0.1:50000".parse().unwrap(),
            remote: "8.2.4.6:443".parse().unwrap(),
        },
        100,
        ng_geo::GeoInfo::default(),
    );
    f.row.app_id = 1;
    f.row.confidence = 95;
    f.row.initiated_locally = Some(true);
    f.parse_done = true;
    f.row.bytes_up = 2048;
    f
}
#[test]
fn learned_country_unsigned_background_direct_tls_combines_design_weights() {
    let mut f = sample();
    f.row.country = Some("XY".into());
    f.background = true;
    f.signing = Signing::Unsigned;
    f.exec_path = Some("/Users/demo/Downloads/demo".into());
    f.tls_seen = true;
    let mut baseline = Baseline::default();
    baseline.ensure_started(100);
    let trackers = Trackers::default();
    let countries = BTreeSet::new();
    let uploads = HashMap::new();
    let mut p = Policy {
        lists: &trackers,
        trust: &[],
        watch: &countries,
        browsers: &[],
        rare: &countries,
        home: None,
        now: baseline.until + 1,
        idle_secs: 0,
        baseline: &baseline,
        uploads: &uploads,
        sensitivity: "standard",
    };
    evaluate(&mut f, &p);
    assert_eq!(f.row.score, 76);
    assert_eq!(f.row.risk, "high");
    for expected in [
        "UNUSUAL_COUNTRY",
        "DIRECT_IP",
        "EXEC_FROM_TEMP",
        "UNSIGNED",
        "BACKGROUND_PROCESS",
        "NO_SNI",
    ] {
        assert!(f.row.reasons.iter().any(|s| s == expected), "{expected}");
    }
    p.now = 4_000_000;
    evaluate(&mut f, &p);
    assert!(
        !f.row
            .reasons
            .iter()
            .any(|s| s == "UNUSUAL_COUNTRY" || s == "DIRECT_IP")
    );
    f.ech = true;
    evaluate(&mut f, &p);
    assert!(!f.row.reasons.iter().any(|s| s == "NO_SNI"));
}
#[test]
fn app_trust_suspends_on_changed_team_and_privacy_stays_separate() {
    let mut f = sample();
    f.signing = Signing::Invalid;
    f.row.team_id = Some("OTHERTEAM1".into());
    f.row.host = Some("metrics.google-analytics.com".into());
    let rule = TrustRule {
        app_id: Some(1),
        scope: "app".into(),
        team_id: Some("FIRSTTEAM1".into()),
        ..Default::default()
    };
    let baseline = Baseline::default();
    let trackers = Trackers::default();
    let set = BTreeSet::new();
    let uploads = HashMap::from([(1, 5_000_001)]);
    let rules = [rule];
    let p = Policy {
        lists: &trackers,
        trust: &rules,
        watch: &set,
        browsers: &[],
        rare: &set,
        home: None,
        now: 9_000_000,
        idle_secs: 300,
        baseline: &baseline,
        uploads: &uploads,
        sensitivity: "standard",
    };
    evaluate(&mut f, &p);
    assert_eq!(f.row.score, 83);
    assert_eq!(f.row.privacy_score, 35);
    assert!(f.row.reasons.iter().any(|s| s == "SIGNER_CHANGED"));
    assert!(f.row.reasons.iter().any(|s| s == "BACKGROUND_UPLOAD"));
    f.row.team_id = Some("FIRSTTEAM1".into());
    evaluate(&mut f, &p);
    assert_eq!((f.row.score, f.row.privacy_score), (0, 35));
}
#[test]
fn frequent_port_and_known_country_become_common_during_learning() {
    let mut f = sample();
    f.row.remote_port = 4713;
    f.row.country = Some("XY".into());
    let mut baseline = Baseline::default();
    baseline.ensure_started(100);
    baseline.observe(&mut f, 5_000_000);
    assert!(baseline.common(1, "port:4713", baseline.until + 1));
    assert!(baseline.common(1, "country:XY", baseline.until + 1));
    let mut fresh = sample();
    fresh.row.first_seen_us = baseline.until + 1;
    fresh.row.app_id = 2;
    fresh.row.remote_port = 4713;
    let trackers = Trackers::default();
    let set = BTreeSet::new();
    let uploads = HashMap::new();
    evaluate(
        &mut fresh,
        &Policy {
            lists: &trackers,
            trust: &[],
            watch: &set,
            browsers: &[],
            rare: &set,
            home: None,
            now: baseline.until + 2,
            idle_secs: 0,
            baseline: &baseline,
            uploads: &uploads,
            sensitivity: "standard",
        },
    );
    for signal in ["NEW_APP", "NONSTANDARD_PORT"] {
        assert!(fresh.row.reasons.iter().any(|s| s == signal));
    }
}
