"""Reproduce synthetic-terminal-http.pcap. All addresses, PIDs and bytes are invented."""
import ipaddress
from pathlib import Path
import struct

def checksum(data):
    if len(data) % 2:
        data += b"\0"
    words = sum(struct.unpack(f"!{len(data) // 2}H", data))
    while words >> 16:
        words = (words & 0xffff) + (words >> 16)
    return ~words & 0xffff

def packet(outbound, seq, ack, flags, payload):
    client = ipaddress.IPv4Address("192.0.2.10").packed
    server = ipaddress.IPv4Address("203.0.113.9").packed
    src, dst, sport, dport = (client, server, 52345, 80) if outbound else (server, client, 80, 52345)
    tcp = bytearray(struct.pack("!HHIIBBHHH", sport, dport, seq, ack, 0x50, flags, 65535, 0, 0) + payload)
    struct.pack_into("!H", tcp, 16, checksum(src + dst + struct.pack("!BBH", 0, 6, len(tcp)) + tcp))
    ip = bytearray(struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(tcp), 1, 0, 64, 6, 0, src, dst))
    struct.pack_into("!H", ip, 10, checksum(ip))
    tap = bytearray(108)
    struct.pack_into("<III", tap, 0, 108, 1, 12)
    tap[12:15] = b"en0"
    struct.pack_into("<I", tap, 36, 2 if outbound else 1)
    struct.pack_into("<i", tap, 52, 500)
    tap[56:60] = b"curl"
    return tap + ip + tcp

body = b"GET / HTTP/1.1\r\nHost: fixture.example\r\n\r\n"
packets = [
    (0, packet(True, 99, 0, 2, b"")),
    (20000, packet(False, 799, 100, 0x12, b"")),
    (30000, packet(True, 100, 800, 0x18, body[:18])),
    (50000, packet(True, 118, 800, 0x18, body[18:])),
    (150000, packet(False, 800, 100 + len(body), 0x10, b"")),
]
with Path(__file__).with_name("synthetic-terminal-http.pcap").open("wb") as output:
    output.write(struct.pack("<IHHIIII", 0xa1b2c3d4, 2, 4, 0, 0, 65535, 258))
    for micros, frame in packets:
        output.write(struct.pack("<IIII", 100, micros, len(frame), len(frame)))
        output.write(frame)
