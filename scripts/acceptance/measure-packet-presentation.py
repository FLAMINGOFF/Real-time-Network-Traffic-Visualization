"""Pair kernel timestamps for isolated loopback CONNECT packets to the first foreground drawable carrying each flow."""
import argparse
import gzip
import hashlib
import random
import re
import selectors
import shlex
import json
import math
import os
from pathlib import Path
import platform
import socket
import struct
import subprocess
import tempfile
import threading
import time


def wait_for(check, timeout, description):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.025)
    raise RuntimeError(description)


def frames(path):
    if not path.exists():
        return []
    out = []
    for line in path.read_text().splitlines():
        fields = line.split()
        if len(fields) == 6:
            seq, flows, routes, rate, active, presented = fields
            out.append(dict(sequence=int(seq), contributingFlows=int(flows), installedRoutes=int(routes),
                            installedRate=float(rate), activeKeyVisible=active == "1", presentedUnix=float(presented)))
    return out


def pcapng_options(data):
    pos = 0
    while pos + 4 <= len(data):
        code, size = struct.unpack_from("<HH", data, pos)
        pos += 4
        if code == 0:
            break
        if pos + size > len(data):
            raise ValueError("Invalid pcapng option")
        yield code, data[pos:pos + size]
        pos += (size + 3) & ~3


def relay(stream, path, output, sources, destination, address, stop, pktap, details):
    seen = {}
    def packet(data, link, usec, pid_reference=False):
        start = {0:4, 1:14, 12:0, 101:0}.get(link)
        if start is None or len(data) < start + 40 or data[start] >> 4 != 4:
            raise RuntimeError("Unexpected controlled link-layer record")
        ip = data[start:]
        if ip[9] != 6 or ip[12:20] != socket.inet_aton(address) * 2:
            raise RuntimeError("Unexpected address in isolated capture")
        tcp = 4 * (ip[0] & 15)
        sport, dport = struct.unpack("!HH", ip[tcp:tcp+4])
        if sport not in sources or dport != destination or not ip[tcp+4*(ip[tcp+12] >> 4):].startswith(b"CONNECT "):
            raise RuntimeError("Unexpected socket or payload")
        ordinal = sources[sport]
        host = f"packet-{ordinal}.invalid"
        expected = f"CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n".encode()
        if ip[tcp + 4 * (ip[tcp+12] >> 4):] != expected:
            raise RuntimeError("Captured request did not match the bound source port's ordinal")
        if ordinal in seen:
            seen[ordinal]["capturedCopies"] += 1
            return
        info = {"ordinal":ordinal,"kernelUnixUs":usec,"ipBytes":struct.unpack("!H",ip[2:4])[0],
                "relayUnixUs":time.time_ns()//1000,"capturedCopies":1}
        if pktap:
            info["appleProcessOptionPresent"] = pid_reference
        output.append(info)
        seen[ordinal] = info

    try:
        with path.open("wb", buffering=0) as pipe:
            pipe.write(b"N")
            if pktap:
                links = []
                details.update(format="Apple pcapng", processInfoBlocks=0, interfaces=[])
                while not stop.is_set():
                    h=stream.read(8)
                    if len(h)!=8:
                        break
                    kind, length = struct.unpack("<II",h)
                    if length < 12 or length > 131072:
                        raise RuntimeError("Unexpected pcapng block size or byte order")
                    tail=stream.read(length-8)
                    if len(tail)!=length-8 or struct.unpack("<I",tail[-4:])[0]!=length:
                        raise RuntimeError("Incomplete pcapng block")
                    body=tail[:-4]
                    if kind==0x0a0d0d0a:
                        if body[:4]!=b"\x4d\x3c\x2b\x1a":
                            raise RuntimeError("Expected little-endian Apple stream")
                    elif kind==1:
                        link=struct.unpack_from("<H",body)[0]
                        opts=dict(pcapng_options(body[8:]))
                        resolution=opts.get(9,b"\x06")[0]
                        ticks=(2**(resolution & 127)) if resolution & 128 else (10**resolution)
                        offset=struct.unpack("<q",opts.get(14,bytes(8)))[0]
                        links.append((link,ticks,offset))
                        details["interfaces"].append({"linkType":link,"ticksPerSecond":ticks,"offsetSeconds":offset})
                    elif kind==0x80000001:
                        details["processInfoBlocks"]+=1
                    elif kind==6:
                        dev,high,low,n,original=struct.unpack_from("<IIIII",body)
                        if n>original or n>256:
                            raise RuntimeError("Oversized controlled packet")
                        link,ticks,offset = links[dev]
                        opts=dict(pcapng_options(body[20+((n+3) & ~3):]))
                        packet(body[20:20+n],link,((high<<32)+low)*1_000_000//ticks+offset*1_000_000,0x8001 in opts or 0x8003 in opts)
                    pipe.write(h+tail)
                # A counted writer can exit immediately after the last EPB. Keep the session
                # running until its next ordinary engine tick has reached the screen.
                stop.wait(20)
            else:
                h=stream.read(24)
                if len(h)!=24 or h[:4] not in (b"\xd4\xc3\xb2\xa1",b"\xa1\xb2\xc3\xd4"):
                    raise RuntimeError("Expected classic pcap")
                endian="<" if h[0]==0xd4 else ">"
                link=struct.unpack(endian+"I",h[20:24])[0]
                details.update(format="classic pcap",linkType=link)
                pipe.write(h)
                while not stop.is_set():
                    h=stream.read(16)
                    if len(h)!=16:
                        break
                    sec,micro,n,orig=struct.unpack(endian+"IIII",h)
                    if not 40<=n<=256 or n>orig:
                        raise RuntimeError("Unexpected packet size")
                    data=stream.read(n)
                    packet(data,link,sec*1_000_000+micro)
                    pipe.write(h+data)
    except Exception as exc:
        if not stop.is_set():
            output.append({"error":str(exc)})


def run(app, count, work, pktap, immediate, verify_command):
    address = "127.0.0.1"
    clients = [socket.socket() for _ in range(count)]
    accepted = []
    server = socket.socket()
    for port in random.sample(range(18000, 28000), 20):
        try:
            server.bind((address, port)); break
        except OSError:
            continue
    else:
        raise RuntimeError("No free private listener port below the ephemeral range")
    server.listen(count)
    server.settimeout(1)
    port = server.getsockname()[1]
    sources = {}
    for i, c in enumerate(clients, 1):
        c.bind((address, 0))
        c.settimeout(2)
        sources[c.getsockname()[1]] = i
    binary = app / "Contents/MacOS/NetGlobe"
    environment = {**os.environ, "NETGLOBE_PACKET_PROBE": str(work), "NETGLOBE_MEASURE_LAUNCH": "1"}
    options = ["-onboarding.completed", "YES", "-ui.menuBar", "NO", "-ui.quality", "high",
               "-ui.autoRotate", "NO", "-ApplePersistenceIgnoreState", "YES"]
    packets, stop = [], threading.Event()
    capture = None
    with (work / "app.log").open("wb") as log:
        application = subprocess.Popen([binary, *options], env=environment, stdout=log, stderr=log)
        try:
            wait_for(lambda: (work/"pipe").is_file(), 14, "The terminal capture session did not start")
            subprocess.run(["open", "-a", app], check=True)
            baseline = {}
            if pktap:
                # The public launch probe records a CAMetalDrawable even when Terminal is
                # waiting for its first pcapng block and thus has no "running" sequence yet.
                # No packet can reach this newly created store before the capture is opened.
                def first_presented():
                    match = re.search(r"NETGLOBE_FIRST_PRESENTED ([0-9.]+)", (work / "app.log").read_text(errors="replace"))
                    return float(match.group(1)) if match else None
                launch_time = wait_for(first_presented, 12, "The application did not present its initial empty scene")
                def frontmost():
                    asn = subprocess.check_output(["/usr/bin/lsappinfo", "front"], text=True).strip()
                    if not asn:
                        return False
                    info = subprocess.check_output(["/usr/bin/lsappinfo", "info", "-only", "pid", asn], text=True)
                    return bool(re.search(r"(?<![0-9])" + str(application.pid) + r"(?![0-9])", info))
                wait_for(frontmost, 5, "The isolated observer was not frontmost before the capture")
                baseline = {"initialDrawableUnix": launch_time, "frontmostBeforeCapture": True,
                            "captureOpenedAfterInitialDrawable": True, "isolatedStore": True}
            native_args = None
            if verify_command:
                pieces = shlex.split((work/"command").read_text())
                start = pieces.index("/usr/sbin/tcpdump") + 1
                native_args = pieces[start:pieces.index("|", start)]
                expected = ["-n", "-p", "-U"] + (["--immediate-mode"] if immediate else []) + [
                    "-i", "pktap,all", "-s", "4096", "-w", "-"]
                if native_args != expected:
                    raise RuntimeError("The generated production terminal arguments differ from the measured capture")
            pipe = Path((work/"pipe").read_text())
            filt = (f"ip and tcp and src host {address} and dst host {address} and dst port {port}"
                    " and tcp[((tcp[12] & 0xf0) >> 2):4] = 0x434f4e4e and (" +
                    " or ".join(f"src port {p}" for p in sources) + ")")
            with (work/"tcpdump.log").open("wb") as err:
                flags = ["--immediate-mode"] if immediate else []
                capture_socket = None
                if pktap:
                    # Only tcpdump needs the macOS approval. Feed the process's standard output to
                    # a private, pre-bound Unix socket so root never opens a user-controlled file.
                    capture_socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                    socket_path = work / "capture"
                    capture_socket.bind(str(socket_path))
                    capture_socket.listen(1)
                    capture_socket.settimeout(1)

                    tcpdump = ["/usr/sbin/tcpdump", "-n", "-p", "-U", *flags, "-i", "pktap,all",
                               "-s", "4096", "-c", str(count * 2), "-w", "-", filt]
                    limited = ["/usr/bin/perl", "-e", "alarm 42; exec @ARGV", *tcpdump]
                    command = shlex.join(limited) + " | " + shlex.join(["/usr/bin/nc", "-U", str(socket_path)])
                    apple = ("on run argv\nwith timeout of 160 seconds\n"
                             "do shell script (item 1 of argv) with administrator privileges\nend timeout\nend run")
                    capture = subprocess.Popen(["/usr/bin/osascript","-e",apple,command], stdout=err, stderr=err)
                    deadline = time.monotonic() + 145
                    with selectors.DefaultSelector() as ready:
                        ready.register(capture_socket, selectors.EVENT_READ)
                        while not ready.select(0.5):
                            if capture.poll() is not None:
                                err.flush()
                                message = (work / "tcpdump.log").read_text(errors="replace")[-350:]
                                raise RuntimeError(f"PKTAP authorization or stream setup failed: {message}")
                            if time.monotonic() >= deadline:
                                raise RuntimeError("macOS did not grant the PKTAP capture authorization before the deadline")
                    peer, _ = capture_socket.accept()
                    stream = peer.makefile("rb")
                    subprocess.run(["open", "-a", app], check=True)
                else:
                    tcpdump = ["/usr/sbin/tcpdump","-n","-p","-U",*flags,"-i","lo0","-y","NULL",
                               "-s","256","-w","-",filt]
                    capture = subprocess.Popen(tcpdump, stdout=subprocess.PIPE, stderr=err, env={**os.environ,"LC_ALL":"C"})
                    stream = capture.stdout
                    wait_for(lambda: b"listening on lo0" in (work/"tcpdump.log").read_bytes(), 5, "tcpdump did not open lo0")
                details = {}
                worker = threading.Thread(target=relay, args=(stream, pipe, packets, sources, port, address, stop, pktap, details), daemon=True)
                worker.start()
                time.sleep(1)
                for ordinal, c in enumerate(clients, 1):
                    c.connect(server.getsockname())
                    conn, _ = server.accept()
                    accepted.append(conn)
                    host = f"packet-{ordinal}.invalid"
                    request = f"CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n".encode()
                    c.sendall(request)
                    conn.settimeout(1)
                    if conn.recv(1024) != request:
                        raise RuntimeError("Test receiver did not see its CONNECT request")
                    time.sleep(.34)
                wait_for(lambda: len(packets) == count and all("ordinal" in row for row in packets), 5,
                         f"Missing filtered packet sequence (started with {packets[:1]})")
                try:
                    wait_for(lambda: any(f["contributingFlows"] >= count and f["activeKeyVisible"] for f in frames(work/"frames")),
                             7, "Final contributing route flow count was not presented")
                except RuntimeError as e:
                    last=frames(work/"frames")[-3:]
                    raise RuntimeError(f"{e}; maximum observed flows {max((f['contributingFlows'] for f in frames(work/'frames')),default=0)}; last rendered observations {last}") from e
            rendered = sorted(frames(work/"frames"), key=lambda f:f["presentedUnix"])
            if [r["ordinal"] for r in packets] != list(range(1,count+1)):
                raise RuntimeError("Independent capture lost or reordered a test connection")
            has_running_zero = any(f["contributingFlows"] == 0 and f["activeKeyVisible"] for f in rendered)
            if baseline and baseline["initialDrawableUnix"] >= packets[0]["kernelUnixUs"] / 1_000_000:
                raise RuntimeError("The initial empty drawable did not precede every packet")
            if not baseline and not has_running_zero:
                raise RuntimeError("No visible zero-flow baseline")
            flow_counts = [f["contributingFlows"] for f in rendered]
            if max(flow_counts) != count or any(b < a for a,b in zip(flow_counts, flow_counts[1:])):
                raise RuntimeError("Controlled route membership was not an uninterrupted monotone prefix")
            rows=[]
            for packet in packets:
                qualifying = [f for f in rendered if f["contributingFlows"] >= packet["ordinal"] and f["installedRoutes"]>0]
                if not qualifying or not qualifying[0]["activeKeyVisible"]:
                    raise RuntimeError("First matching drawable missing or obscured")
                first = qualifying[0]
                lag = 1000*(first["presentedUnix"]-packet["kernelUnixUs"]/1_000_000)
                if lag < 0:
                    raise RuntimeError("Flow appeared before its captured packet")
                rows.append({**packet, "firstPresentedSequence": first["sequence"],
                             "firstPresentedUnix":first["presentedUnix"],"latencyMs":lag,
                             "installedRoutes":first["installedRoutes"],"contributingFlows":first["contributingFlows"]})
            p95=sorted(r["latencyMs"] for r in rows)[math.ceil(.95*len(rows))-1]
            return {"capture":"terminal FIFO, system tcpdump -U", "tcpdumpImmediateMode":immediate,
                    "captureInterface":"pktap,all" if pktap else "lo0", "stream":details,
                    "verifiedNativeTcpdumpArguments":native_args,
                    "clockDomain":"kernel Unix microseconds and CAMetalDrawable.presentedTime converted to Unix",
                    "emptyScene":{**baseline, "runningEmptySceneAlsoPresented":has_running_zero},
                    "profile":"globe High, LAN shown, default application Workspace 100 ms poll",
                    "matchedPackets":len(rows),"nearestRankP95Ms":p95,"targetMs":300,"metTarget":p95<=300,
                    "modes":"local HTTP CONNECT listener that never forwards, one distinct TCP connection and one request per captured packet",
                    "packets":rows,"presentedFrames":rendered,"architecture":platform.machine(),"macOS":platform.mac_ver()[0],
                    "observerBinarySHA256":hashlib.sha256(binary.read_bytes()).hexdigest()}
        finally:
            stop.set()
            if capture is not None:
                capture.terminate()
                capture.wait(timeout=4)
            if pktap and 'peer' in locals():
                peer.close()
                capture_socket.close()
            application.terminate()
            application.wait(timeout=7)
            for c in [*accepted, *clients, server]:
                c.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--summarize", type=Path, metavar="TRACE",
                        help="recompute p95 from archived JSON or JSON.gz without capturing traffic")
    parser.add_argument("app",type=Path,nargs="?")
    parser.add_argument("output",type=Path,nargs="?")
    parser.add_argument("--packets",type=int,default=30,choices=range(20,51),metavar="20–50")
    parser.add_argument("--pktap", action="store_true", help="use Apple PKTAP and its administrator prompt")
    parser.add_argument("--immediate", action="store_true", help="pass --immediate-mode to tcpdump")
    parser.add_argument("--verify-command", action="store_true", help="require the real app-generated tcpdump options to match")
    args=parser.parse_args()
    if args.summarize:
        if args.app or args.output:
            parser.error("--summarize takes only a trace path")
        path = args.summarize
        opener = gzip.open if path.suffix == ".gz" else open
        with opener(path, "rt", encoding="utf-8") as stream:
            report = json.load(stream)
        latencies = sorted((row["firstPresentedUnix"] - row["kernelUnixUs"] / 1_000_000) * 1000
                           for row in report["packets"])
        if not latencies or len(latencies) != report["matchedPackets"]:
            parser.error("packet count differs from the recorded matches")
        p95 = latencies[math.ceil(.95 * len(latencies)) - 1]
        if not math.isclose(p95, report["nearestRankP95Ms"], abs_tol=0.001):
            parser.error("recomputed p95 differs from the recorded value")
        print(f"{len(latencies)} packets, p95 {p95:.3f} ms")
        return
    if not args.app or not args.output:
        parser.error("capture requires an app and a new output path")
    if args.output.exists() or os.getuid()==0:
        parser.error("Use a new output file and an ordinary account with BPF access")
    with tempfile.TemporaryDirectory(prefix="ng-packet-", dir="/private/tmp") as tmp:
        report=run(args.app.resolve(),args.packets,Path(tmp),args.pktap,args.immediate,args.verify_command)
    built = args.app.resolve()
    build_dir = next((parent.parent for parent in built.parents if parent.name == "DerivedData"), None)
    if build_dir and (build_dir / "build-provenance.json").is_file():
        report["build"] = json.loads((build_dir / "build-provenance.json").read_bytes())
    args.output.parent.mkdir(parents=True,exist_ok=True)
    encoded = (json.dumps(report, indent=2) + "\n").encode("utf-8")
    with args.output.open("xb") as stream:
        if args.output.suffix == ".gz":
            with gzip.GzipFile(filename="", mode="wb", fileobj=stream, mtime=0) as archive:
                archive.write(encoded)
        else:
            stream.write(encoded)
    print(f"{report['matchedPackets']} packets, p95 {report['nearestRankP95Ms']:.3f} ms")


if __name__=="__main__":
    main()
