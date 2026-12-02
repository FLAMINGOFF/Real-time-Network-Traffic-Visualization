"""Check the production terminal FIFO against a small, generated loopback HTTP exchange."""
import argparse
import base64
import json
import os
from pathlib import Path
import platform
import shlex
import socketserver
import subprocess
import threading
import time


class Response(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.recv(8192)
        self.request.sendall(b"HTTP/1.0 200 OK\r\nContent-Length: 0\r\n\r\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new aggregate JSON result")
    parser.add_argument("--admin-prompt", action="store_true", help="use the macOS administrator dialog")
    parser.add_argument("--root-client", action="store_true", help="launch loopback curl as root using noninteractive sudo")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("choose a new output path")
    build = subprocess.run(
        ["cargo", "test", "--locked", "-p", "ng-ffi", "--lib", "--no-run", "--message-format=json"],
        check=True, stdout=subprocess.PIPE, text=True,
    )
    binary = next(row["executable"] for line in build.stdout.splitlines()
                  if (row := json.loads(line)).get("executable") and row.get("profile", {}).get("test"))
    children = []
    with socketserver.TCPServer(("127.0.0.1", 0), Response) as server:
        port = server.server_address[1]
        threading.Thread(target=server.serve_forever, daemon=True).start()
        # Only client SYNs to the listening socket owned by this process. No HTTP data is tapped.
        pcap_filter = f"tcp and src host 127.0.0.1 and dst host 127.0.0.1 and dst port {port} and tcp[tcpflags] & (tcp-syn|tcp-ack) = tcp-syn"
        command = ["/usr/sbin/tcpdump", "-n", "-p", "-U", "--immediate-mode", "-c", "4", "-i", "pktap,all",
                   "-s", "4096", "-w", "-", pcap_filter]
        if args.admin_prompt:
            script = ("on run argv\nwith timeout of 160 seconds\n"
                      "return do shell script (item 1 of argv) with administrator privileges\n"
                      "end timeout\nend run")
            command = ["/usr/bin/osascript", "-e", script, shlex.join(command) + " | /usr/bin/base64"]
        else:
            command = ["/usr/bin/sudo", "-n", *command]
        with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as capture:
            try:
                deadline = time.monotonic() + 150
                while capture.poll() is None and time.monotonic() < deadline:
                    curl = ["/usr/bin/curl", "--disable", "--noproxy", "*", "--silent",
                            "--max-time", "2", "--output", "/dev/null", f"http://127.0.0.1:{port}/"]
                    if args.root_client:
                        # exec preserves the PID of this shell; sudo's process may have a different PID.
                        shell = 'printf "%s %s\\n" "$$" "$(/usr/bin/id -u)"; exec "$@"'
                        child = subprocess.run(["/usr/bin/sudo", "-n", "/bin/sh", "-c", shell,
                                                "loopback-client", *curl], capture_output=True, check=True)
                        pid, uid = map(int, child.stdout.split())
                        if uid != 0:
                            raise RuntimeError("the controlled child did not have root credentials")
                        children.append(pid)
                    else:
                        with subprocess.Popen(curl) as child:
                            children.append(child.pid)
                            child.wait()
                    time.sleep(0.4)
                if capture.poll() is None:
                    raise TimeoutError("timed out collecting the four controlled SYN observations")
                data, _ = capture.communicate()
                if capture.returncode != 0:
                    raise RuntimeError("tcpdump was not authorized or could not collect the controlled stream")
            finally:
                if capture.poll() is None:
                    capture.terminate()
            if args.admin_prompt:
                data = base64.b64decode(data)
        server.shutdown()
    if not data.startswith(bytes.fromhex("0a0d0d0a")):
        raise RuntimeError("the system capture did not produce a pcapng section")
    result = subprocess.run(
        [binary, "--ignored", "--exact", "runtime::terminal::tests::system_pktap_attributes_an_exited_loopback_curl", "--nocapture"],
        input=data, stdout=subprocess.PIPE, check=True,
        env={**os.environ, "NETGLOBE_TEST_CURL_CHILDREN": json.dumps(children)},
    )
    observed = next(json.loads(line.removeprefix("NETGLOBE_PROBE ")) for line in result.stdout.decode().splitlines()
                    if line.startswith("NETGLOBE_PROBE "))
    report = {"macOS": platform.mac_ver()[0], "arch": platform.machine(), "scope": "locally generated loopback TCP SYNs only",
              "format": "pcapng", "capturedStreamBytes": len(data), "requestedPacketCount": 4,
              "childProcessesHadExitedBeforeEngineStart": True, **observed}
    if args.root_client:
        report["independentlyVerifiedClientUid"] = 0
    with args.output.open("x") as output:
        json.dump(report, output, indent=2)
        output.write("\n")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
