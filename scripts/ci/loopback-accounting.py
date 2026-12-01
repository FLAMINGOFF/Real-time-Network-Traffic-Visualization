"""Compare NetGlobe's IP bytes with macOS lo0 counters using one generated UDP flow."""
import json
import os
import selectors
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def counters():
    lines = subprocess.check_output(
        ["/usr/sbin/netstat", "-ibn", "-I", "lo0"], text=True
    ).splitlines()
    # netstat leaves the Address column blank in the link-layer row. Index
    # counters from the right so an absent address cannot shift the columns.
    row = next(line.split() for line in lines if "<Link#" in line)
    return int(row[-5]), int(row[-2])


def run(cli):
    count, payload = 4096, bytes(1024)
    with tempfile.TemporaryDirectory() as tmp, socket.socket(
        socket.AF_INET, socket.SOCK_DGRAM
    ) as client, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as server:
        server.bind(("127.0.0.1", 0))
        client.connect(server.getsockname())
        server.settimeout(2)
        sport, dport = client.getsockname()[1], server.getsockname()[1]
        pcap = Path(tmp, "loopback.pcap")
        tcpdump = ["/usr/sbin/tcpdump", "-n", "-p", "-s", "2048", "-i", "lo0", "-y", "NULL",
                   "-U", "-c", str(count), "-w", "-", "udp", "and", "src", "host",
                   "127.0.0.1", "and", "dst", "host", "127.0.0.1", "and", "src",
                   "port", str(sport), "and", "dst", "port", str(dport)]
        if not os.access("/dev/bpf0", os.R_OK):
            tcpdump = ["/usr/bin/sudo", "-n", *tcpdump]
        with pcap.open("wb") as out, subprocess.Popen(
            tcpdump, stdout=out, stderr=subprocess.PIPE, env={**os.environ, "LC_ALL": "C"}
        ) as capture:
            try:
                # Multiple startup messages can arrive in one pipe write. Read
                # from the fd directly so a BufferedReader cannot hide the
                # second line from the next selector call.
                diagnostics = bytearray()
                deadline = time.monotonic() + 15
                with selectors.DefaultSelector() as ready:
                    ready.register(capture.stderr, selectors.EVENT_READ)
                    while b"listening on lo0" not in diagnostics:
                        remaining = deadline - time.monotonic()
                        if remaining <= 0 or not ready.select(remaining):
                            raise TimeoutError(f"tcpdump readiness: {diagnostics.decode(errors='replace')}")
                        chunk = os.read(capture.stderr.fileno(), 4096)
                        if not chunk:
                            raise RuntimeError(f"tcpdump startup: {diagnostics.decode(errors='replace')}")
                        diagnostics.extend(chunk)
                        if len(diagnostics) > 16384:
                            raise RuntimeError("unexpected tcpdump startup output")
                before = counters()
                for _ in range(count):
                    client.send(payload)
                    if len(server.recv(2048)) != len(payload):
                        raise RuntimeError("incomplete UDP datagram")
                after = counters()
                if capture.wait(timeout=12):
                    raise RuntimeError("tcpdump failed")
            finally:
                if capture.poll() is None:
                    capture.terminate()
        result = subprocess.check_output([cli, "replay", str(pcap), "--json"], text=True)
        rows = [json.loads(line) for line in result.splitlines()]
        if len(rows) != 1:
            raise RuntimeError(f"expected one generated flow, got {len(rows)}")
        engine = rows[0]["bytesUp"] + rows[0]["bytesDown"]
        received, sent = (end - start for start, end in zip(before, after))
        # Each generated loopback datagram increments both kernel counters once.
        errors = [abs(engine - n) / n for n in (received, sent) if n > 0]
        report = dict(interface="lo0", packets=count, payloadBytes=len(payload),
                      netglobeIpBytes=engine, netstatIbytes=received, netstatObytes=sent,
                      errorFraction=errors)
        print(json.dumps(report), flush=True)
        if len(errors) != 2 or max(errors) > 0.01:
            sys.exit("loopback byte-count error exceeded 1%")


if __name__ == "__main__":
    run(sys.argv[1])
