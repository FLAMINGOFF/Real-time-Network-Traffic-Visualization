use super::*;
use ng_engine::Engine;

fn header(time: u64) -> NgFrameHeader {
    NgFrameHeader {
        magic: 0x3146474e,
        abi_version: 2,
        engine_time_us: time,
        source_kind: 2,
        home_lat: 40.,
        home_lon: -70.,
        ..Default::default()
    }
}
#[test]
fn custom_app_color_reaches_the_abi_and_clears_to_palette() {
    let mut engine = Engine::demo();
    let id = engine.frame_rows().next().unwrap().app_id;
    let mut b = FrameBuilder::default();
    for (color, want) in [(Some("#1234ab"), Some(0x1234ab)), (None, None)] {
        let reply = engine.command(
            &serde_json::json!({"op":"apps.set_color","args":{"appId":id,"rgb":color}}).to_string(),
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&reply).unwrap()["ok"],
            true
        );
        let f = b.build_for_engine(&engine, header(engine.now_us()));
        let slot = f.apps.iter().find(|s| s.app_id == id).unwrap();
        assert_eq!(slot.flags & NG_APP_COLOR_OVERRIDE != 0, want.is_some());
        assert_eq!(slot.color_override, want.unwrap_or(0));
    }
}
#[test]
fn immutable_pool_reuses_storage_and_counts_slow_readers() {
    let engine = Engine::demo();
    let mut b = FrameBuilder::default();
    let mut held: Vec<_> = (0..4)
        .map(|i| {
            let mut h = header(engine.now_us());
            h.seq = i;
            b.publish(&engine, h)
        })
        .collect();
    let old = held.remove(0);
    let view = old.view();
    assert!(view.arc_count > 0 && view.app_count > 0 && view.strings_len > 0);
    let slot = Arc::as_ptr(&old);
    assert_eq!(b.frame_pool_misses(), 0);
    let overflow = b.publish(&engine, header(engine.now_us()));
    assert_eq!(b.frame_pool_misses(), 1);
    assert_eq!(held[2].header.seq, 3);
    assert_ne!(slot, Arc::as_ptr(&overflow));
    drop(old);
    let recycled = b.publish(&engine, header(engine.now_us()));
    assert_eq!(Arc::as_ptr(&recycled), slot);
    let next = recycled.view();
    assert_eq!(next.arcs, view.arcs);
    assert_eq!(next.apps, view.apps);
    assert_eq!(next.nodes, view.nodes);
    assert_eq!(next.star_entities, view.star_entities);
    assert_eq!(next.star_edges, view.star_edges);
    assert_eq!(next.strings, view.strings);
    assert_eq!(b.frame_pool_misses(), 1);
    drop(b);
    assert!(overflow.validate() && held.iter().all(|f| f.validate()));
}
fn base() -> FlowRow {
    let mut r = Engine::demo().flow_rows().remove(0);
    r.first_seen_us = 1_000_000;
    r.last_seen_us = 5_000_000;
    r.app_id = 10;
    r.group_key = "bundle:example.app".into();
    r.app = "Browser".into();
    r.remote_ip = "8.8.8.8".parse().unwrap();
    r.country = Some("US".into());
    r.city = Some("Test city".into());
    r.lat = Some(1.);
    r.lon = Some(2.);
    r.registrable = Some("example.com".into());
    r.up_bps = 30.;
    r.down_bps = 70.;
    r.risk = "none".into();
    r.ended = false;
    r
}
fn str_at(frame: &NgFrame, r: NgStrRef) -> &str {
    std::str::from_utf8(&frame.strings[r.off as usize..(r.off + r.len) as usize]).unwrap()
}
#[test]
fn changing_table_order_and_sparse_churn_match_ordered_frames_byte_for_byte() {
    let mut rows: Vec<_> = (1..=80u64)
        .map(|id| {
            let mut r = base();
            r.flow_id = id;
            r.app_id = (id % 4) as u32;
            r.app = format!("app-{}", r.app_id);
            r.group_key = format!("path:/app-{}", r.app_id);
            // Four sockets initially share each route, so subsequent frames hit
            // cached slots while other members change identity and style.
            r.city = Some(format!("city-{}", id % 4));
            r.registrable = Some(format!("service-{}.example", id % 5));
            r.up_bps = 1.1_f64.powi((id % 65) as i32);
            r.bytes_up = id * 100;
            r
        })
        .collect();
    let (mut reference, mut table) = (FrameBuilder::default(), FrameBuilder::default());
    let mut revisions = std::collections::HashMap::new();
    for tick in 0..12u64 {
        let now = 5_000_000 + tick * 1_000_000;
        let hide = if tick % 3 == 0 {
            HashSet::from([1])
        } else {
            HashSet::new()
        };
        let search = if tick >= 8 { "changed" } else { "" };
        let filter = (&hide, None, search, true, (tick % 3) as u8);
        for r in rows.iter_mut().skip((tick % 5) as usize).step_by(5) {
            r.last_seen_us = now;
            revisions.insert(r.flow_id, tick + 1);
            r.bytes_up += 31;
            r.up_bps *= 1.1;
            r.registrable = Some(format!("changed-{}.example", r.flow_id % 3));
            r.city = Some(format!("moved-{}", tick % 2));
            r.risk = if tick % 2 == 0 { "medium" } else { "none" }.into();
        }
        if tick % 2 == 1 {
            let mut replacement = rows.remove(0);
            replacement.flow_id += 50_000 + tick;
            replacement.first_seen_us = now;
            replacement.last_seen_us = now;
            replacement.app_id += 4;
            rows.push(replacement);
        }
        rows.sort_unstable_by_key(|r| r.flow_id);
        let count = rows.len();
        let ordered = reference.build(rows.iter(), header(now), filter);
        let range = Some((rows[0].flow_id, rows[count - 1].flow_id, count));
        table.windows.reserve(count);
        table
            .route_hints
            .resize(count.next_power_of_two(), RouteHint::default());
        rows.rotate_left((17 * tick as usize + 7) % count);
        let sorted = in_flow_order(range, rows.iter().rev(), |r| r.flow_id);
        let inputs = sorted.into_iter().flatten().map(|r| {
            (
                r,
                (r.flow_id, revisions.get(&r.flow_id).copied().unwrap_or(0)),
            )
        });
        let changed = table.build_with_revision(inputs, header(now), filter);
        if tick == 0 {
            assert!(table.live_order.len() < count);
        }
        assert_eq!(
            super::replay_golden::byte_hash(&changed),
            super::replay_golden::byte_hash(&ordered),
            "tick {tick}"
        );
    }
}
#[test]
fn record_flags_distinguish_anycast_new_apps_and_nat_copies() {
    let mut r = base();
    r.anycast = true;
    r.location_uncertain = true;
    r.dbip = true;
    r.reasons.push("NEW_APP".into());
    r.proxy_app_id = Some(r.app_id);
    let mut duplicate = r.clone();
    duplicate.flow_id += 1;
    duplicate.nat_copy = true;
    let filters = HashSet::new();
    let f = FrameBuilder::default().build(
        [&r, &duplicate].into_iter(),
        header(r.first_seen_us),
        (&filters, None, "", false, NG_WINDOW_LIVE),
    );
    assert_eq!(f.header.flows_active, 1);
    assert_eq!(f.header.total_up_bps, r.up_bps as f32);
    let wanted = NG_NODE_ANYCAST | NG_NODE_LOCATION_UNCERTAIN | NG_NODE_DBIP | NG_NODE_NEW;
    assert_eq!(f.nodes[0].flags & wanted, wanted);
    assert_ne!(f.header.flags & NG_FRAME_GEO_FALLBACK, 0);
    assert_ne!(f.apps[0].flags & NG_APP_LOCAL_PROXY, 0);
    assert_ne!(f.apps[0].flags & NG_APP_NEW_APP, 0);
    assert_ne!(f.entities[0].flags & NG_STAR_NEW, 0);
}
#[test]
fn history_age_search_and_strings() {
    let mut r = base();
    let path = format!("/Applications/{}/app", "名称".repeat(60));
    r.group_key = format!("path:{path}");
    r.app = "名称".repeat(60);
    let hide = HashSet::new();
    let mut builder = FrameBuilder::default();
    let f = builder.build(
        [&r].into_iter(),
        header(5_000_000),
        (&hide, None, "example.com", false, 0),
    );
    assert!(f.validate());
    assert_eq!(f.arcs[0].age_s, 4.0);
    assert_eq!(f.apps[0].spark[59], 100.);
    assert_eq!(f.apps[0].spark[58], 0.);
    assert_eq!(str_at(&f, f.apps[0].group_key), r.group_key);
    assert_eq!(str_at(&f, f.apps[0].icon_path), path);
    let label = str_at(&f, f.apps[0].display_name);
    assert!(label.len() <= 120 && label.ends_with('…'));
    assert_ne!(f.header.flags & 16, 0);
    assert_ne!(f.arcs[0].flags & 64, 0);
    assert_ne!(f.nodes[0].flags & 8, 0);
    assert_ne!(f.entities[0].flags & 4, 0);
    r.up_bps = 40.;
    let next = builder.build(
        [&r].into_iter(),
        header(7_000_000),
        (&hide, None, "missing", false, 0),
    );
    assert_eq!(&next.apps[0].spark[57..], &[100., 0., 110.]);
    assert_eq!(next.arcs[0].flags & 64, 0);
    let closing = builder.build(
        [&r].into_iter(),
        header(36_000_000),
        (&hide, None, "", false, 0),
    );
    assert_ne!(closing.arcs[0].flags & 2, 0);
    let expired = builder.build(
        [&r].into_iter(),
        header(38_000_000),
        (&hide, None, "", false, 0),
    );
    assert!(expired.arcs.is_empty());
}
#[test]
fn local_unknown_and_hidden_apps_remain_distinct() {
    let mut lan = base();
    lan.flow_id = 1;
    lan.remote_ip = "192.168.1.7".parse().unwrap();
    let mut unknown = base();
    unknown.flow_id = 2;
    unknown.lat = None;
    let mut hidden = base();
    hidden.flow_id = 3;
    hidden.app_id = 11;
    let rows = [&lan, &unknown, &hidden];
    let hide = HashSet::from([11]);
    let mut b = FrameBuilder::default();
    let f = b.build(
        rows.into_iter(),
        header(5_500_000),
        (&hide, None, "", false, 0),
    );
    assert_eq!(f.apps.len(), 2);
    assert_eq!(f.arcs.len(), 1);
    assert_eq!(f.nodes[0].kind, 5);
    let slot = f.apps.iter().find(|a| a.app_id == 11).unwrap();
    assert!(slot.flags & 1 != 0 && slot.arc_count == 0);
    let f = b.build(
        rows.into_iter(),
        header(5_500_000),
        (&hide, Some(10), "", true, 1),
    );
    assert_eq!(f.header.flags & 32, 32);
    assert_eq!(f.header.time_window, 1);
    assert_eq!(
        f.nodes.iter().map(|n| n.kind).collect::<HashSet<_>>(),
        [3, 5].into()
    );
    assert!(f.nodes.iter().all(|n| n.lat == 40.0 && n.lon == -70.0));
    assert_eq!(f.apps.iter().map(|a| a.arc_count).sum::<u32>(), 2);
}
#[test]
fn shared_service_center_and_history_smoothing() {
    let a = base();
    let mut b = a.clone();
    b.app_id = 11;
    b.group_key = "bundle:second.app".into();
    b.remote_ip = "8.8.4.4".parse().unwrap();
    b.lat = Some(45.);
    b.up_bps = 1000.;
    let hide = HashSet::new();
    let filter = (&hide, None, "", false, 0);
    let mut builder = FrameBuilder::default();
    let initial = builder.build([&a].into_iter(), header(5_000_000), filter);
    let old = initial.entities[0].pos;
    assert!(old[0].hypot(old[1]) >= 0.75);
    let target = FrameBuilder::default().build([&a, &b].into_iter(), header(5_100_000), filter);
    let center = target.entities[0].pos;
    assert!(center[0].hypot(center[1]) < 0.38);
    assert_eq!(target.entities[0].anchor_lat, 45.);
    let smooth = builder.build([&a, &b].into_iter(), header(5_100_000), filter);
    for (i, &coord) in smooth.entities[0].pos.iter().enumerate() {
        assert!((coord - (old[i] + 0.25 * (center[i] - old[i]))).abs() < 0.00001);
    }
    assert_eq!(target.entities[0].flags & 2, 2);
    assert_eq!(smooth.entities[0].flags & 2, 0);
    let again = FrameBuilder::default().build([&b, &a].into_iter(), header(5_100_000), filter);
    assert_eq!(target.entities[0].pos, again.entities[0].pos);
    assert_eq!(target.entities[0].anchor_lat, again.entities[0].anchor_lat);
    assert_eq!(
        target.arcs.iter().map(|a| a.id).collect::<Vec<_>>(),
        again.arcs.iter().map(|a| a.id).collect::<Vec<_>>()
    );
}
#[test]
fn caps_preserve_risky_arcs_stable_order_and_valid_references() {
    let src = base();
    let mut rows = Vec::new();
    for i in 0..6_101 {
        let mut r = src.clone();
        let (app, city) = if i < 5_000 {
            let a = i % 1000;
            (a, (a + [0, 1000, 251, 751, 1501][i / 1000]) % 2000)
        } else {
            (1000 + i - 5000, 2000 + i - 5000)
        };
        r.app_id = app as u32;
        r.flow_id = i as u64 + 1;
        r.city = Some(format!("City {city}"));
        r.group_key = format!("synthetic:{app}");
        r.registrable = Some(format!("svc-{}.example", city % 800));
        r.up_bps = if i < 5000 { 10_000. + i as f64 } else { 1. };
        r.down_bps = 0.;
        rows.push(r);
    }
    rows.last_mut().unwrap().risk = "high".into();
    let f = FrameBuilder::default().build(
        rows.iter(),
        header(6_000_000),
        (&HashSet::new(), None, "", true, 0),
    );
    assert!(f.validate());
    assert_eq!(f.apps.len(), APPS);
    assert_eq!(f.nodes.len(), NODES);
    assert_eq!(
        f.arcs.len() + f.header.hidden_arc_count as usize,
        rows.len()
    );
    assert_eq!(f.nodes.len() + f.header.hidden_node_count as usize, 3101);
    assert_eq!(f.entities.len(), ENTITIES);
    assert!(f.edges.len() <= EDGES);
    assert_eq!(f.arcs.last().unwrap().app_id, 2100);
    assert_eq!(f.arcs.last().unwrap().risk, 3);
    assert!(f.apps.windows(2).all(|p| p[0].up_bps >= p[1].up_bps));
    let mut referenced = vec![0u32; f.apps.len()];
    for a in &f.arcs {
        referenced[a.app_slot as usize] += 1;
    }
    assert!(f.apps.iter().zip(referenced).all(|(a, n)| a.arc_count == n));
    let mut builder = FrameBuilder {
        selection: Selection::Flow(rows[5004].flow_id),
        ..Default::default()
    };
    let pinned = builder.build(
        rows.iter(),
        header(6_000_000),
        (&HashSet::new(), None, "", true, 0),
    );
    assert!(
        pinned
            .arcs
            .iter()
            .any(|arc| arc.app_id == rows[5004].app_id)
    );
    assert!(pinned.arcs.iter().any(|arc| arc.risk == 3));
}

#[test]
fn historical_views_keep_exact_live_sparklines_with_filters_and_expiry() {
    let src = base();
    let mut rows: Vec<_> = (1..=31)
        .map(|id| {
            let mut r = src.clone();
            r.flow_id = id;
            r.app_id = (id % 3) as u32;
            r.city = Some(format!("City {}", id % 5));
            r.registrable = Some(format!("service-{}.example", id % 7));
            r.bytes_up = id * 100;
            r.up_bps = 1.17_f64.powi(id as i32);
            r
        })
        .collect();
    let hidden = HashSet::from([1]);
    let (mut live, mut history) = (FrameBuilder::default(), FrameBuilder::default());
    for tick in 0..8 {
        let now = 5_000_000 + tick * 1_000_000;
        for r in &mut rows {
            r.ended = r.flow_id % 4 == 0;
            if !r.ended {
                r.last_seen_us = now;
                r.bytes_up += r.flow_id;
                r.up_bps *= 1.03;
            }
        }
        let mut filter = (&hidden, Some(0), "example", true, NG_WINDOW_LIVE);
        let live_frame = live.build(rows.iter(), header(now), filter);
        filter.4 = if tick % 2 == 0 {
            NG_WINDOW_5M
        } else {
            NG_WINDOW_1H
        };
        let history_frame = history.build(rows.iter(), header(now), filter);
        assert_eq!(history_frame.header.time_window, filter.4);
        assert_eq!(history_frame.apps.len(), live_frame.apps.len());
        for app in history_frame.apps {
            let expected = live_frame
                .apps
                .iter()
                .find(|s| s.app_id == app.app_id)
                .unwrap();
            assert_eq!(app.spark, expected.spark);
        }
    }
}

#[test]
fn minute_windows_count_deltas_across_retirement_and_expiry() {
    let hide = HashSet::new();
    let mut r = base();
    r.bytes_up = 600;
    r.bytes_down = 300;
    let mut b = FrameBuilder::default();
    b.build(
        [&r].into_iter(),
        header(5_000_000),
        (&hide, None, "", false, 0),
    );
    r.last_seen_us = 70_000_000;
    r.bytes_up = 900;
    r.bytes_down = 600;
    let f = b.build(
        [&r].into_iter(),
        header(70_000_000),
        (&hide, None, "", false, 1),
    );
    assert_eq!(f.header.time_window, 1);
    assert_eq!((f.arcs[0].up_bps, f.arcs[0].down_bps), (3., 2.));
    assert_eq!(f.apps[0].spark[59], 100.);
    let later = b.build(
        [].into_iter(),
        header(301_000_000),
        (&hide, None, "", false, 1),
    );
    assert_eq!(
        (
            later.arcs[0].up_bps,
            later.arcs[0].down_bps,
            later.arcs[0].flows_active
        ),
        (1., 1., 0)
    );
    let hour = b.build(
        [].into_iter(),
        header(302_000_000),
        (&hide, None, "", false, 2),
    );
    assert_eq!(hour.header.time_window, 2);
    assert_eq!(hour.arcs[0].up_bps, 900. / 3600.);
    let expired = b.build(
        [].into_iter(),
        header(3_671_000_000),
        (&hide, None, "", false, 2),
    );
    assert!(expired.arcs.is_empty());
}
