"""Record or independently validate one sanitized, loopback-only PKTAP fixture."""

import argparse
import hashlib
import json
import platform
import selectors
import socket
import struct
import subprocess
import tempfile
import threading
import time
from pathlib import Path

STEM = "terminal-loopback-http"
REQUEST = b"GET /fixture HTTP/1.1\r\nHost: fixture.example\r\nUser-Agent: NetGlobeFixture/1\r\nAccept: */*\r\n\r\n"
RESPONSE = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK"
SIDECAR = {
    "localAddresses": ["192.0.2.1"],
    "processes": [{"pid": 500, "comm": "curl", "path": "/usr/bin/curl"}],
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def checksum(data):
    data += b"\0" * (len(data) % 2)
    total = sum(v[0] for v in struct.iter_unpack("!H", data))
    while total >> 16:
        total = (total & 65535) + (total >> 16)
    return total == 65535


def verify_pcap(data):
    require(24 <= len(data) < 128 * 1024, "invalid fixture size")
    require(
        data[:24] == struct.pack("<IHHIIII", 0xA1B2C3D4, 2, 4, 0, 0, 65535, 258),
        "invalid pcap header",
    )
    streams = [{}, {}]
    addr = [socket.inet_aton(ip) for ip in ("192.0.2.1", "198.51.100.1")]
    count = curl_packets = 0
    pos = 24
    while pos < len(data):
        sec, usec, n, original = struct.unpack_from("<IIII", data, pos)
        pos += 16
        require(
            148 <= n <= 512 and n == original and pos + n <= len(data),
            "invalid frame size",
        )
        require(1 <= sec <= 10 and usec < 1_000_000, "unexpected capture timestamp")
        pkt = data[pos : pos + n]
        pos += n
        count += 1
        direction = pkt[36]
        require(direction in (1, 2), "missing client-relative direction")
        i = int(direction == 1)
        pid = struct.unpack_from("<i", pkt, 52)[0]
        require(pid in (0, 500), "unredacted PID")
        header = bytearray(108)
        header[0], header[4], header[8], header[36], header[40] = (
            108,
            1,
            12,
            direction,
            2,
        )
        header[12:15] = b"lo0"
        if pid == 500:
            struct.pack_into("<i", header, 52, 500)
            header[56:60] = b"curl"
            curl_packets += int(i == 0)
        require(pkt[:108] == header, "unexpected PKTAP metadata")
        ip, tcp = pkt[108:128], pkt[128:]
        require(
            ip[:2] == b"\x45\0" and ip[4:10] == b"\0\0\0\0\x40\x06",
            "unexpected IP header",
        )
        require(
            struct.unpack("!H", ip[2:4])[0] == len(tcp) + 20 and checksum(ip),
            "invalid IP checksum/length",
        )
        require(ip[12:20] == addr[i] + addr[1 - i], "unredacted endpoints")
        require(
            checksum(ip[12:20] + b"\0\6" + struct.pack("!H", len(tcp)) + tcp),
            "invalid TCP checksum",
        )
        require(
            tcp[:4] == struct.pack("!HH", *[(52001, 18080), (18080, 52001)][i])
            and tcp[12] == 0x50,
            "unexpected TCP ports/options",
        )
        base = [10001, 20001][i]
        seq = struct.unpack("!I", tcp[4:8])[0] - base
        expected = [REQUEST, RESPONSE][i]
        for k, byte in enumerate(tcp[20:], seq):
            require(
                0 <= k < len(expected) and byte == expected[k],
                "unexpected application bytes",
            )
            streams[i][k] = byte
    require(3 <= count <= 256 and curl_packets > 0, "missing observed curl attribution")
    for stream, expected in zip(streams, [REQUEST, RESPONSE]):
        require(
            bytes(stream[k] for k in sorted(stream)) == expected,
            "incomplete HTTP stream",
        )
    return count


def verify(folder, cli):
    data = (folder / f"{STEM}.pcap").read_bytes()
    count = verify_pcap(data)
    require(
        json.loads((folder / f"{STEM}.procs.json").read_text()) == SIDECAR,
        "unexpected process sidecar",
    )
    replay = subprocess.run(
        [cli, "replay", folder / f"{STEM}.pcap", "--json"],
        check=True,
        capture_output=True,
        text=True,
        timeout=20,
    )
    rows = [json.loads(line) for line in replay.stdout.splitlines() if line.strip()]
    require(
        any(
            r.get("pid") == 500
            and r.get("groupKey") == "path:/usr/bin/curl"
            and r.get("host") == "fixture.example"
            and r.get("bytesUp", 0) > 0
            and r.get("bytesDown", 0) > 0
            for r in rows
        ),
        "CLI replay attribution/HTTP host mismatch",
    )
    result = {"packets": count, "sha256": hashlib.sha256(data).hexdigest()}
    provenance = folder / f"{STEM}.provenance.json"
    if provenance.exists():
        require(
            json.loads(provenance.read_text()).get("files") == result,
            "provenance packet count or digest mismatch",
        )
    return result


def ready(proc):
    with selectors.DefaultSelector() as sel:
        sel.register(proc.stderr, selectors.EVENT_READ)
        limit = time.monotonic() + 8
        while time.monotonic() < limit and sel.select(limit - time.monotonic()):
            line = proc.stderr.readline()
            if line == b"capture-ready\n":
                return
            if not line:
                break
    raise RuntimeError("PKTAP recorder failed to start")


def record(folder, recorder, cli):
    require(platform.system() == "Darwin", "native recording requires macOS")
    with tempfile.TemporaryDirectory() as tmp, socket.socket() as server:
        stage = Path(tmp)
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        server.settimeout(12)
        with socket.socket() as client:
            client.bind(("127.0.0.1", 0))
            port = client.getsockname()[1]
        srv_port = server.getsockname()[1]
        served = []

        def respond():
            with server.accept()[0] as conn:
                conn.settimeout(5)
                message = b""
                while len(message) < 1024 and b"\r\n\r\n" not in message:
                    part = conn.recv(256)
                    if not part:
                        break
                    message += part
                if message == REQUEST and conn.getpeername() == ("127.0.0.1", port):
                    conn.sendall(RESPONSE)
                    served.append(True)

        server_thread = threading.Thread(target=respond, daemon=True)
        server_thread.start()
        with (
            (stage / f"{STEM}.pcap").open("xb") as output,
            subprocess.Popen(
                ["sudo", "-n", recorder, str(port), str(srv_port)],
                stdin=subprocess.PIPE,
                stdout=output,
                stderr=subprocess.PIPE,
            ) as cap,
        ):
            try:
                ready(cap)
                # Avoid ambient proxy, curl config, authorization and cookie settings.
                cmd = [
                    "/usr/bin/curl",
                    "-q",
                    "--noproxy",
                    "*",
                    "--http1.1",
                    "--local-port",
                    str(port),
                    "--max-time",
                    "4",
                    "--silent",
                    "--fail",
                    "--user-agent",
                    "NetGlobeFixture/1",
                    "--header",
                    "Host: fixture.example",
                    f"http://127.0.0.1:{srv_port}/fixture",
                ]
                with subprocess.Popen(
                    cmd,
                    env={"HOME": tmp, "PATH": "/usr/bin:/bin", "LC_ALL": "C"},
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                ) as curl:
                    cap.stdin.write(f"{curl.pid}\n".encode())
                    cap.stdin.flush()
                    body, _ = curl.communicate(timeout=6)
                    require(
                        curl.returncode == 0 and body == b"OK",
                        "controlled curl transfer failed",
                    )
                server_thread.join(1)
                require(served, "server did not verify expected request and local port")
                require(
                    cap.wait(timeout=12) == 0, "native recorder rejected the capture"
                )
                measurements = cap.stderr.readline().decode("ascii").split()
                require(
                    len(measurements) == 9 and measurements[0] == "measurement",
                    "missing native link-layer measurements",
                )
                observation = dict(
                    zip(
                        [
                            "dlt",
                            "pktapV1",
                            "pktapV2",
                            "outgoing",
                            "incoming",
                            "unknownDirection",
                            "matchingPairs",
                            "filteredCopies",
                        ],
                        map(int, measurements[1:]),
                        strict=True,
                    )
                )
            finally:
                if cap.poll() is None:
                    cap.stdin.close()
                    cap.wait(timeout=12)
        (stage / f"{STEM}.procs.json").write_text(json.dumps(SIDECAR, indent=2) + "\n")
        result = verify(stage, cli)
        require(
            observation["dlt"] in (149, 258)
            and observation["pktapV1"] + observation["pktapV2"] == result["packets"]
            and observation["filteredCopies"] == observation["matchingPairs"],
            f"native packet and duplicate counters disagree: {observation}",
        )
        manifest = {
            "fixture": STEM,
            "source": "macOS loopback PKTAP",
            "macOS": platform.mac_ver()[0],
            "architecture": platform.machine(),
            "nativeObservations": observation,
            "groundTruth": "Spawned /usr/bin/curl PID matched PKTAP pid or epid on a client packet; loopback server independently checked both TCP ports and exact HTTP request.",
            "normalization": "Documentation addresses and ports, client-relative direction, verified curl PID mapped to 500, relative TCP sequence numbers and timestamps, original IP/TCP options removed.",
            "files": result,
        }
        (stage / f"{STEM}.provenance.json").write_text(
            json.dumps(manifest, indent=2) + "\n"
        )
        folder.mkdir(parents=True, exist_ok=True)
        for suffix in ["pcap", "procs.json", "provenance.json"]:
            target = folder / f"{STEM}.{suffix}"
            with target.open("xb") as dest:
                dest.write((stage / target.name).read_bytes())
        print(json.dumps(result))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["record", "verify"])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--cli", required=True, type=Path)
    parser.add_argument("--recorder", type=Path)
    args = parser.parse_args()
    if args.action == "record":
        if args.recorder is None:
            parser.error("record requires --recorder")
        record(args.folder, args.recorder.resolve(), args.cli.resolve())
    else:
        print(json.dumps(verify(args.folder, args.cli.resolve())))
