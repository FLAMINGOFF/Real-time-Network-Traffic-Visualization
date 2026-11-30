use ng_intel::{TrackerList, registrable};
use ng_parse::{Reassembly, client_hello, dns_message, http_host, proxy_host};
use ng_proto::{ClientMsg, HelperMsg, read_client, read_helper, write_client, write_helper};
use proptest::prelude::*;

proptest! {
    #[test]
    fn concatenated_directional_frames_round_trip(
        nonce in any::<u64>(),
        ports in prop::collection::vec(1..=65535u16, 0..65),
        request_id in 1..=u32::MAX,
        pids in prop::collection::vec(1..i32::MAX, 0..129),
    ) {
        let mut buffer = Vec::new();
        let messages = [ClientMsg::SetLoopbackPorts { ports }, ClientMsg::RequestProcessInfo { request_id, pids }, ClientMsg::Ping { nonce }];
        for message in &messages { write_client(&mut buffer, message).unwrap(); }
        let mut stream = buffer.as_slice();
        for message in messages { prop_assert_eq!(read_client(&mut stream).unwrap(), message); }
        prop_assert!(stream.is_empty());
        buffer.clear();
        let reply = HelperMsg::Pong {nonce};
        write_helper(&mut buffer, &reply).unwrap();
        prop_assert_eq!(read_helper(&mut buffer.as_slice()).unwrap(), reply);
    }

    #[test]
    fn arbitrary_handshake_data_stays_bounded(data in prop::collection::vec(any::<u8>(), 0..4097)) {
        let _ = client_hello(&data);
        let _ = dns_message(&data);
        let _ = http_host(&data);
        let _ = proxy_host(&data);
    }

    #[test]
    fn tcp_reassembly_reorders_and_handles_wrapped_sequences(
        start in any::<u32>(),
        first in prop::collection::vec(any::<u8>(), 1..129),
        last in prop::collection::vec(any::<u8>(), 1..129),
    ) {
        let split = start.wrapping_add(first.len() as u32);
        let mut window = Reassembly::starting_at(start);
        let _ = window.push(split, &last);
        let all = window.push(start, &first).unwrap();
        let expected = [first.as_slice(), last.as_slice()].concat();
        prop_assert_eq!(all, expected.as_slice());
    }

    #[test]
    fn public_suffix_and_tracker_rules_are_stable(
        label in "[a-z][a-z0-9]{0,14}", child in "[a-z][a-z0-9]{0,12}"
    ) {
        let domain = format!("{label}.example");
        let host = format!("{child}.{domain}");
        let base = registrable(&host).unwrap();
        prop_assert_eq!(registrable(&base), Some(base));
        let list = TrackerList::parse(&domain).unwrap();
        prop_assert!(list.matches(&host));
    }
}

#[test]
fn tracker_suffix_stops_at_private_psl_boundary() {
    assert_eq!(registrable("a.sa.com").as_deref(), Some("a.sa.com"));
    assert!(!TrackerList::parse("sa.com").unwrap().matches("a.sa.com"));
    assert!(
        TrackerList::parse("a.sa.com")
            .unwrap()
            .matches("child.a.sa.com")
    );
}
