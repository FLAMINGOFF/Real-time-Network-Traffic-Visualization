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
#[test]
fn reference_scores_and_signal_exclusions() {
    let mut baseline = Baseline::default();
    baseline.ensure_started(100);
    let trackers = Trackers::default();
    // Scores and levels for the 15 reference scenarios in design section 11.9.
    let expected = [
        (76, 0, "high"),
        (2, 0, "none"),
        (3, 0, "none"),
        (17, 0, "none"),
        (37, 0, "low"),
        (57, 0, "medium"),
        (33, 0, "low"),
        (50, 0, "medium"),
        (0, 35, "none"),
        (17, 0, "none"),
        (23, 0, "none"),
        (17, 0, "none"),
        (0, 0, "none"),
        (50, 0, "medium"),
        (51, 0, "medium"),
    ];
    for (index, &(security, privacy, risk)) in expected.iter().enumerate() {
        let scenario = index + 1;
        let mut f = sample();
        let mut trust = Vec::new();
        let mut watch = BTreeSet::new();
        let mut uploads = HashMap::new();
        let mut idle = 0;
        f.row.country = Some("FR".into());
        f.row.host = Some("service.example".into());
        let home = if matches!(scenario, 4 | 8 | 9 | 13 | 14) {
            Some("FR")
        } else {
            Some("DE")
        };
        let now = if scenario == 10 {
            4_000_000
        } else {
            baseline.until + 1
        };
        match scenario {
            1 => {
                f.row.host = None;
                f.background = true;
                f.exec_path = Some("/Users/demo/Downloads/tool".into());
                f.signing = Signing::Unsigned;
                f.tls_seen = true;
            }
            2 => {
                f.signing = Signing::Apple;
                f.row.category = "app".into();
                f.row.group_key = "bundle:com.apple.Safari".into();
            }
            3 => {
                f.signing = Signing::DeveloperId;
                f.row.group_key = "bundle:com.google.Chrome".into();
                f.row.asn = Some(13335);
            }
            4 | 5 | 6 | 10 | 11 | 12 => {
                f.signing = Signing::DeveloperId;
                f.background = true;
                if scenario == 6 {
                    f.row.bytes_up = 50_000_000;
                    uploads.insert(1, 50_000_000);
                    idle = 301;
                }
                if scenario == 11 {
                    f.row.location_uncertain = true;
                }
                if scenario == 12 {
                    trust.push(TrustRule {
                        app_id: Some(1),
                        scope: "appCountry".into(),
                        country: Some("FR".into()),
                        ..Default::default()
                    });
                }
            }
            7 => {
                f.signing = Signing::Apple;
                f.apple = true;
                f.row.category = "commandLine".into();
                f.row.launched_by = Some("Terminal".into());
                f.row.host = None;
                f.tls_seen = true;
            }
            8 => {
                f.signing = Signing::Invalid;
            }
            9 => {
                f.row.host = Some("ad.doubleclick.net".into());
            }
            13 => {
                f.tls_seen = true;
                f.ech = true;
            }
            14 => {
                f.row.team_id = Some("NEW".into());
                trust.push(TrustRule {
                    app_id: Some(1),
                    scope: "app".into(),
                    team_id: Some("OLD".into()),
                    ..Default::default()
                });
            }
            15 => {
                f.signing = Signing::DeveloperId;
                watch.insert("FR".to_owned());
            }
            _ => unreachable!(),
        }
        evaluate(
            &mut f,
            &Policy {
                lists: &trackers,
                trust: &trust,
                sensitivity: "standard",
                watch: &watch,
                baseline: &baseline,
                rare: &BTreeSet::new(),
                browsers: &[],
                home,
                now,
                idle_secs: idle,
                uploads: &uploads,
            },
        );
        assert_eq!(
            (f.row.score, f.row.privacy_score, f.row.risk.as_str()),
            (security, privacy, risk),
            "reference scenario {scenario}; {:?}",
            f.row.reasons
        );
    }
}

#[test]
fn monitor_exemption_only_affects_its_two_expected_signature_signals() {
    let baseline = Baseline::default();
    let lists = Trackers::default();
    let set = BTreeSet::new();
    let uploads = HashMap::new();
    let policy = Policy {
        lists: &lists,
        trust: &[],
        watch: &set,
        browsers: &[],
        rare: &set,
        home: None,
        now: 100,
        idle_secs: 0,
        baseline: &baseline,
        uploads: &uploads,
        sensitivity: "standard",
    };
    for (signing, signal) in [
        (Signing::AdHoc, "ADHOC_SIGNED"),
        (Signing::Unsigned, "UNSIGNED"),
        (Signing::Invalid, "INVALID_SIGNATURE"),
    ] {
        for monitor in [false, true] {
            let mut flow = sample();
            flow.row.app = "NetGlobe".into();
            flow.exec_path = Some("/Applications/NetGlobe.app/Contents/MacOS/NetGlobe".into());
            flow.signing = signing;
            flow.monitor_process = monitor;
            flow.row.bytes_up = 10_000_000;
            evaluate(&mut flow, &policy);
            assert_eq!(
                flow.row.reasons.iter().any(|r| r == signal),
                !monitor || signing == Signing::Invalid
            );
            assert!(flow.row.reasons.iter().any(|r| r == "HIGH_UPLOAD_RATIO"));
        }
    }
}
