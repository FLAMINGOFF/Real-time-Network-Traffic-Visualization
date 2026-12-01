//! Passive protocol examples use reserved DNS names and documentation addresses.
use ng_parse::{HttpHost, Parsed, Reassembly, client_hello, dns_message, http_host, proxy_target};
use std::net::{IpAddr, Ipv6Addr};

fn dns_name(name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for label in name.split('.') {
        bytes.push(label.len() as u8);
        bytes.extend(label.bytes());
    }
    bytes.push(0);
    bytes
}

fn answer(packet: &mut Vec<u8>, owner: &[u8], kind: u16, ttl: u32, data: &[u8]) {
    packet.extend(owner);
    packet.extend(kind.to_be_bytes());
    packet.extend(1_u16.to_be_bytes());
    packet.extend(ttl.to_be_bytes());
    packet.extend((data.len() as u16).to_be_bytes());
    packet.extend(data);
}

fn question(kind: u16, count: u16) -> Vec<u8> {
    let mut wire = vec![0x12, 0x34, 0x81, 0x80, 0, 1];
    wire.extend(count.to_be_bytes());
    wire.extend([0; 4]);
    wire.extend(dns_name("App.Example"));
    wire.extend(kind.to_be_bytes());
    wire.extend(1_u16.to_be_bytes());
    wire
}

#[test]
fn dns_follows_compressed_aliases_and_ignores_unrelated_addresses() {
    let mut packet = question(1, 4);
    let alias = dns_name("edge.example");
    let v6 = "2001:db8::22".parse::<Ipv6Addr>().unwrap();
    answer(&mut packet, &[0xc0, 12], 5, 900, &alias);
    answer(&mut packet, &alias, 1, 80, &[192, 0, 2, 22]);
    answer(&mut packet, &alias, 28, 120, &v6.octets());
    answer(
        &mut packet,
        &dns_name("other.example"),
        1,
        60,
        &[192, 0, 2, 99],
    );
    let decoded = dns_message(&packet).unwrap();
    assert!(decoded.response);
    assert_eq!(
        (decoded.id, decoded.question.as_str()),
        (0x1234, "app.example")
    );
    assert_eq!(
        decoded.addresses,
        vec![(IpAddr::from([192, 0, 2, 22]), 80), (v6.into(), 120)]
    );
}

#[test]
fn https_service_binding_exposes_only_address_hints() {
    let mut packet = question(65, 1);
    let v6 = "2001:db8::44".parse::<Ipv6Addr>().unwrap();
    let mut params = vec![
        0, 1, 0, 0, 1, 0, 3, 2, b'h', b'2', 0, 4, 0, 4, 192, 0, 2, 44, 0, 6, 0, 16,
    ];
    params.extend(v6.octets());
    answer(&mut packet, &[0xc0, 12], 65, 30, &params);
    assert_eq!(
        dns_message(&packet).unwrap().addresses,
        vec![(IpAddr::from([192, 0, 2, 44]), 30), (v6.into(), 30)]
    );
}

#[test]
fn socks_connect_with_numeric_destinations() {
    let v6 = "2001:db8::7".parse::<Ipv6Addr>().unwrap();
    let mut six = vec![5, 1, 0, 4];
    six.extend(v6.octets());
    six.extend(8443_u16.to_be_bytes());
    for (wire, host, port) in [
        (six, "2001:db8::7", 8443),
        (vec![5, 1, 0, 1, 192, 0, 2, 7, 0, 80], "192.0.2.7", 80),
    ] {
        assert_eq!(proxy_target(&wire[..wire.len() - 1]), Parsed::NeedMore);
        assert_eq!(proxy_target(&wire), Parsed::Done((host.into(), port)));
    }
}

#[test]
fn absolute_http_request_uses_destination_authority() {
    let request = b"GET https://[2001:db8::9]/data HTTP/1.1\r\nHost: relay.example\r\n\r\n";
    assert_eq!(
        http_host(request),
        Parsed::Done(HttpHost {
            host: "2001:db8::9".into(),
            port: Some(443),
            proxy: true
        })
    );
}

fn extension(kind: u16, value: &[u8], out: &mut Vec<u8>) {
    out.extend(kind.to_be_bytes());
    out.extend((value.len() as u16).to_be_bytes());
    out.extend(value);
}

#[test]
fn tcp_reassembly_preserves_client_hello_observations() {
    let mut extensions = Vec::new();
    extension(0, b"\x00\x0f\x00\x00\x0cedge.example", &mut extensions);
    extension(16, b"\x00\x0c\x02h2\x08http/1.1", &mut extensions);
    extension(0xfe0d, &[1], &mut extensions);
    // A legacy-version ClientHello carrying an outer name and two ALPN offers.
    let mut hello = vec![3, 3];
    hello.extend([0; 32]);
    hello.extend([0, 0, 2, 0x13, 1, 1, 0]);
    hello.extend((extensions.len() as u16).to_be_bytes());
    hello.extend(extensions);
    let mut record = vec![22, 3, 3];
    record.extend(((hello.len() + 4) as u16).to_be_bytes());
    record.extend([1, 0, 0, hello.len() as u8]);
    record.extend(hello);
    let mut stream = Reassembly::starting_at(1000);
    assert!(stream.push(1032, &record[32..]).unwrap().is_empty());
    assert_eq!(
        client_hello(stream.push(1000, &record[..10]).unwrap()),
        Parsed::NeedMore
    );
    let Parsed::Done(info) = client_hello(stream.push(1010, &record[10..32]).unwrap()) else {
        panic!("expected a complete ClientHello")
    };
    assert_eq!(info.sni.as_deref(), Some("edge.example"));
    assert_eq!(info.alpn, ["h2", "http/1.1"]);
    assert!(info.ech);
    assert!(!info.pq_kex);
}
