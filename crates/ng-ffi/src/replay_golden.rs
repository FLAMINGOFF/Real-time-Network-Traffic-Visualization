use super::*;
#[path = "../../../fixtures/pcap/replay_context.rs"]
mod replay_context;

// Serialize the pointed-to arrays in ABI order with zeroed C padding. A raw
// memory read would include uninitialized padding and process-local pointers.
pub(super) fn byte_hash(frame: &NgFrame) -> String {
    let mut bytes = Vec::new();
    macro_rules! fields {
        ($($field:expr),+ $(,)?) => { $(bytes.extend($field.to_le_bytes());)+ };
    }
    let h = &frame.header;
    fields!(
        h.magic,
        h.abi_version,
        h.seq,
        h.engine_time_us,
        h.total_up_bps,
        h.total_down_bps,
        h.home_lat,
        h.home_lon,
        h.home_radius_km,
        h.flags,
        h.hidden_arc_count,
        h.hidden_node_count,
        h.flows_active,
        h.time_window,
        h.source_kind,
        h.source_state,
        h.max_risk,
        h.alert_new_count,
        0u32
    );
    assert_eq!(bytes.len(), size_of::<NgFrameHeader>());
    for a in &frame.arcs {
        fields!(
            a.id,
            a.app_id,
            a.app_slot,
            a.risk,
            a.flags,
            a.node_index,
            a.flows_active,
            a.up_bps,
            a.down_bps,
            a.age_s,
            a._reserved
        );
    }
    for n in &frame.nodes {
        fields!(
            n.id,
            n.lat,
            n.lon,
            n.up_bps,
            n.down_bps,
            n.flows_active,
            n.kind,
            n.risk,
            n.flags,
            n.precision,
            n.label.off,
            n.label.len
        );
    }
    for a in &frame.apps {
        fields!(
            a.app_id,
            a.color_index,
            a.risk,
            a.flags,
            a.color_override,
            a.up_bps,
            a.down_bps,
            a.flows_active,
            a.arc_count,
            a.category,
            a.signing,
            a.ui_presence,
            a.privacy
        );
        for coordinate in a.star_pos {
            fields!(coordinate);
        }
        for text in [a.display_name, a.group_key, a.icon_path] {
            fields!(text.off, text.len);
        }
        for sample in a.spark {
            fields!(sample);
        }
    }
    for e in &frame.entities {
        fields!(e.id);
        for coordinate in e.pos {
            fields!(coordinate);
        }
        fields!(
            e.anchor_lat,
            e.anchor_lon,
            e.up_bps,
            e.down_bps,
            e.kind,
            e.risk,
            e.flags,
            e._reserved,
            e.label.off,
            e.label.len
        );
    }
    for e in &frame.edges {
        fields!(
            e.app_slot,
            e.entity_index,
            e.up_bps,
            e.down_bps,
            e.risk,
            e.flags,
            e._reserved
        );
    }
    assert_eq!(
        bytes.len(),
        size_of::<NgFrameHeader>()
            + frame.arcs.len() * size_of::<NgArc>()
            + frame.nodes.len() * size_of::<NgNode>()
            + frame.apps.len() * size_of::<NgAppSlot>()
            + frame.entities.len() * size_of::<NgStarEntity>()
            + frame.edges.len() * size_of::<NgStarEdge>()
    );
    bytes.extend(&frame.strings);
    format!("{:016x}", xxh64(&bytes, 0))
}

#[test]
fn replay_matches_golden_frames_and_independent_tcp_attribution() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pcap");
    let mut captures: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "pcap")
                && path.with_extension("attribution.json").exists()
        })
        .collect();
    captures.sort();
    assert!(!captures.is_empty());
    for capture in captures {
        check_capture(
            &capture,
            crate::NG_ABI_VERSION,
            crate::NG_SOURCE_PCAP_FILE as u8,
        );
    }
}

#[cfg(test)]
fn check_capture(fixture: &std::path::Path, abi_version: u32, source_kind: u8) {
    use ng_engine::{Engine, ReplayEvent, ReplaySource};
    use serde_json::{Value, json};
    use std::fs;
    let mut replay = ReplaySource::open(fixture).unwrap();
    let mut engine = Engine::new();
    replay_context::prepare(&mut engine, fixture);
    replay.configure(&mut engine);
    let mut packets = Vec::new();
    loop {
        match replay.next_event().unwrap() {
            ReplayEvent::Packet(p) => packets.push(p),
            ReplayEvent::Skipped => continue,
            ReplayEvent::End => break,
        }
    }
    let start = packets.first().unwrap().ts_us / 1_000_000;
    let end = packets.last().unwrap().ts_us / 1_000_000;
    let mut packets = packets.into_iter().peekable();
    let mut builder = FrameBuilder::default();
    let mut summaries = Vec::new();
    for second in start..=end {
        let boundary = (second + 1) * 1_000_000;
        while packets.peek().is_some_and(|packet| packet.ts_us < boundary) {
            engine.ingest(packets.next().unwrap());
        }
        engine.advance(boundary);
        let frame = builder.build_for_engine(
            &engine,
            NgFrameHeader {
                seq: second - start + 1,
                engine_time_us: boundary,
                magic: 0x3146474e,
                abi_version,
                source_kind,
                ..Default::default()
            },
        );
        assert!(frame.validate());
        let mut arcs: Vec<_> = frame
            .arcs
            .iter()
            .map(|a| {
                let app = &frame.apps[a.app_slot as usize];
                let node = &frame.nodes[a.node_index as usize];
                (
                    frame.string_at(app.group_key),
                    frame.string_at(node.label),
                    a.up_bps,
                    a.down_bps,
                )
            })
            .collect();
        arcs.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        let nodes: Vec<_> = frame
            .nodes
            .iter()
            .map(|n| frame.string_at(n.label))
            .collect();
        let alerts: Value = serde_json::from_str(&engine.query(r#"{"op":"alerts.list"}"#)).unwrap();
        summaries.push(json!({"second":second,"frameXxh64":byte_hash(&frame),
            "upBps":frame.header.total_up_bps,"downBps":frame.header.total_down_bps,
            "arcs":arcs,"nodes":nodes,"alerts":alerts["result"]["rows"],
            "flows": engine.flow_rows().iter().map(|r| json!([r.group_key,r.remote_ip,r.bytes_up,r.bytes_down])).collect::<Vec<_>>() }));
    }
    let expectation = fixture.with_extension("expected.json");
    let actual = Value::Array(summaries);
    let rendered = serde_json::to_string_pretty(&actual).unwrap() + "\n";
    if std::env::var("UPDATE_GOLDEN").as_deref() == Ok("1") {
        fs::write(&expectation, &rendered).unwrap();
    }
    let expected = fs::read_to_string(expectation)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(rendered, expected, "{}", fixture.display());

    let truth: Value =
        serde_json::from_slice(&fs::read(fixture.with_extension("attribution.json")).unwrap())
            .unwrap();
    let rows = engine.flow_rows();
    let expected_flows = truth.as_array().unwrap();
    assert_eq!(expected_flows.len(), rows.len());
    let mut matched = 0;
    let mut total = 0;
    for row in &rows {
        let bytes = row.bytes_up + row.bytes_down;
        let expected = expected_flows
            .iter()
            .find(|f| {
                f["localPort"] == row.local_port
                    && f["remotePort"] == row.remote_port
                    && f["remoteIp"] == row.remote_ip.to_string()
                    && f["proto"].as_str().unwrap_or("TCP") == row.proto
            })
            .unwrap();
        if row.proto == "TCP" {
            total += bytes;
            if expected["groupKey"] == row.group_key {
                matched += bytes;
            }
        } else {
            assert_eq!(expected["groupKey"], row.group_key);
        }
    }
    assert!(matched * 100 >= total * 98, "{}", fixture.display());
}
