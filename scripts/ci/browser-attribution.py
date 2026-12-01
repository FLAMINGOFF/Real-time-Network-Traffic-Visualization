"""Verify one real Chrome network-service process against a local TLS socket."""

import argparse
import base64
import ctypes
import hashlib
import json
import os
import platform
import plistlib
import secrets
import selectors
import signal
import socket
import ssl
import subprocess
import tempfile
import time
from pathlib import Path

APP = Path("/Applications/Google Chrome.app")
EXECUTABLE = Path("Contents/MacOS/Google Chrome")
GOOGLE_TEAM = "EQHXZ8M8AV"


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def run(*argv, data=None):
    return subprocess.run(argv, input=data, capture_output=True, check=True, timeout=15)


def certificate(folder):
    cert, key = folder / "certificate.pem", folder / "key.pem"
    config = folder / "tls.conf"
    config.write_text(
        "[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=local\n"
        "[dn]\nCN=NetGlobe loopback integration\n[local]\nsubjectAltName=IP:127.0.0.1\n"
    )
    run(
        "openssl",
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "1",
        "-config",
        config,
        "-keyout",
        key,
        "-out",
        cert,
    )
    public = run("openssl", "x509", "-in", cert, "-pubkey", "-noout").stdout
    der = run("openssl", "pkey", "-pubin", "-outform", "DER", data=public).stdout
    pin = base64.b64encode(hashlib.sha256(der).digest()).decode()
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.minimum_version = ssl.TLSVersion.TLSv1_2
    ctx.load_cert_chain(certfile=cert, keyfile=key)
    return ctx, pin


def held_request(server, ctx, path):
    end = time.monotonic() + 30
    server.settimeout(2)
    while time.monotonic() < end:
        try:
            client, peer = server.accept()
        except TimeoutError:
            continue
        client.settimeout(3)
        try:
            conn = ctx.wrap_socket(client, server_side=True)
        except (ssl.SSLError, OSError):
            client.close()
            continue
        try:
            header = b""
            while len(header) < 16_384 and b"\r\n\r\n" not in header:
                part = conn.recv(2048)
                if not part:
                    break
                header += part
            expected = f"GET {path} HTTP/1.1\r\n".encode()
            if (
                peer[0] == "127.0.0.1"
                and header.startswith(expected)
                and b"\r\nuser-agent:" in header.lower()
                and b"Chrome/" in header
            ):
                conn.settimeout(15)
                return conn, peer[1]
        except (TimeoutError, OSError):
            pass
        conn.close()
    raise RuntimeError("headless Chrome did not request the private test URL over TLS")


def socket_owner(client, server):
    match = f"n127.0.0.1:{client}->127.0.0.1:{server}"
    output = run(
        "sudo",
        "-n",
        "/usr/sbin/lsof",
        "-nP",
        "-a",
        f"-iTCP@127.0.0.1:{server}",
        "-sTCP:ESTABLISHED",
        "-Fpn",
    ).stdout
    owners = set()
    pid = None
    for line in output.decode().splitlines():
        if line.startswith("p"):
            pid = int(line[1:])
        if line.split(" ", 1)[0] == match:
            owners.add(pid)
    require(
        len(owners) == 1 and None not in owners,
        "lsof could not isolate the browser-side socket",
    )
    return owners.pop()


def path_for(pid):
    lib = ctypes.CDLL("/usr/lib/libproc.dylib")
    lib.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    buf = ctypes.create_string_buffer(4096)
    require(
        lib.proc_pidpath(pid, buf, len(buf)) > 0, "could not read live executable path"
    )
    return Path(os.fsdecode(buf.value)).resolve()


def verify_signature(path, identifier):
    requirement = (
        f'anchor apple generic and certificate leaf[subject.OU] = "{GOOGLE_TEAM}" '
        f'and identifier "{identifier}"'
    )
    result = subprocess.run(
        [
            "/usr/bin/codesign",
            "--verify",
            "--strict",
            "--verbose=4",
            "-R=" + requirement,
            path,
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        timeout=60,
    )
    if result.returncode:
        raise RuntimeError(result.stdout.strip())


def verified_app(folder):
    try:
        verify_signature(APP, "com.google.Chrome")
        return APP
    except RuntimeError as exc:
        if "Disallowed xattr com.apple.FinderInfo" not in str(exc):
            raise
    # Finder display metadata can be attached to an otherwise valid installation.
    # Work on a private copy and keep quarantine and all signed contents intact.
    copy = folder / APP.name
    subprocess.run(["/usr/bin/ditto", APP, copy], check=True, timeout=120)
    run("/usr/bin/xattr", "-dr", "com.apple.FinderInfo", copy)
    verify_signature(copy, "com.google.Chrome")
    return copy


def location_category(path):
    # Only report known locations; a proc_pidpath result can include a private path.
    path = path.resolve()
    if "AppTranslocation" in path.parts:
        return "AppTranslocation"
    if path.is_relative_to("/System/Volumes/Data"):
        return "Data volume"
    if path.is_relative_to("/Applications"):
        return "/Applications"
    if path.is_relative_to(Path(tempfile.gettempdir()).resolve()):
        return "$TMPDIR"
    return "other location"


def verify_executable_paths(app, browser, owner):
    # APFS firmlinks can give the same file distinct, fully resolved paths.
    try:
        browser_matches = browser.samefile(app / EXECUTABLE)
        owner_in_app = any(parent.samefile(app) for parent in owner.parents)
    except OSError:
        raise RuntimeError("could not inspect the live Chrome executable paths") from None
    require(
        browser_matches,
        f"browser executable ({location_category(browser)}) differs from the "
        f"verified Chrome executable ({location_category(app)})",
    )
    require(
        owner_in_app,
        f"socket owner ({location_category(owner)}) is outside the "
        f"verified Chrome bundle ({location_category(app)})",
    )


def verified_identity(owner, browser, app):
    executable = path_for(owner)
    verify_executable_paths(app, path_for(browser), executable)
    argv = run("/bin/ps", "-ww", "-p", str(owner), "-o", "command=").stdout.decode()
    require(
        "--type=utility" in argv
        and "--utility-sub-type=network.mojom.NetworkService" in argv,
        "socket owner is not the Chrome network-service utility",
    )
    current = owner
    for depth in range(1, 24):
        current = int(run("/bin/ps", "-p", str(current), "-o", "ppid=").stdout)
        if current == browser:
            break
        require(current > 1, "socket owner is outside the spawned browser tree")
    else:
        raise RuntimeError("could not verify Chrome process ancestry")

    verify_signature(executable, "com.google.Chrome.helper")
    return {
        "verifiedSigningTeam": GOOGLE_TEAM,
        "verifiedParentDepth": depth,
        "ownerRole": "network.mojom.NetworkService",
    }


def line_from(proc, timeout):
    with selectors.DefaultSelector() as selector:
        selector.register(proc.stdout, selectors.EVENT_READ)
        require(selector.select(timeout), "native observation process timed out")
        line = proc.stdout.readline()
    if not line:
        error = proc.stderr.read(1024).decode(errors="replace").strip()
        raise RuntimeError(f"native observation process exited: {error}")
    return line


def stop(proc):
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait(timeout=5)


def verify(probe, output):
    require(
        platform.system() == "Darwin" and (APP / EXECUTABLE).is_file(),
        "Google Chrome on macOS is required",
    )
    with tempfile.TemporaryDirectory() as temp, socket.socket() as server:
        folder = Path(temp)
        app = verified_app(folder)
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        require(
            info["CFBundleIdentifier"] == "com.google.Chrome", "unexpected browser bundle"
        )
        server.bind(("127.0.0.1", 0))
        server.listen(8)
        port = server.getsockname()[1]
        ctx, pin = certificate(folder)
        req = "/netglobe-" + secrets.token_hex(12)
        url = f"https://127.0.0.1:{port}{req}"
        ctl = subprocess.Popen(
            ["sudo", "-n", probe, str(port)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            start_new_session=True,
        )
        try:
            require(
                line_from(ctl, 8) == b"capture-ready\n",
                "native capture did not become ready",
            )
            command = [
                app / EXECUTABLE,
                "--headless",
                "--dump-dom",
                f"--user-data-dir={folder / 'profile'}",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--disable-extensions",
                "--disable-quic",
                "--disable-default-apps",
                "--disable-breakpad",
                "--proxy-server=http://127.0.0.1:1",
                "--proxy-bypass-list=127.0.0.1",
                # Resolver rules also match literal IP addresses.
                "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
                f"--ignore-certificate-errors-spki-list={pin}",
                url,
            ]
            chrome = subprocess.Popen(
                command,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
            try:
                conn, client = held_request(server, ctx, req)
                with conn:
                    owner = socket_owner(client, port)
                    identity = verified_identity(owner, chrome.pid, app)
                    ctl.stdin.write(f"{client} {owner} {chrome.pid}\n".encode())
                    ctl.stdin.flush()
                    observed = json.loads(line_from(ctl, 20))
                    require(
                        ctl.wait(timeout=5) == 0
                        and observed["libprocMatchesLsof"]
                        and observed["ownerPidMatches"]
                        + observed["ownerEffectivePidMatches"]
                        > 0
                        and observed["engineGroupKey"]
                        == "bundle:" + info["CFBundleIdentifier"],
                        "independent owner, PKTAP and engine failed to agree",
                    )
                    tls = conn.version()
                    body = b"<html><body>NetGlobe verified local TLS</body></html>"
                    conn.sendall(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: "
                        + str(len(body)).encode()
                        + b"\r\n\r\n"
                        + body
                    )
                dom, _ = chrome.communicate(timeout=12)
                require(
                    chrome.returncode == 0 and b"NetGlobe verified local TLS" in dom,
                    "Chrome did not render the controlled response",
                )
            finally:
                stop(chrome)
        finally:
            stop(ctl)
        summary = {
            "macOS": platform.mac_ver()[0],
            "architecture": platform.machine(),
            "browserVersion": info["CFBundleShortVersionString"],
            "tls": tls,
            "renderedControlledResponse": True,
            **identity,
            **observed,
        }
        output.parent.mkdir(exist_ok=True, parents=True)
        output.write_text(json.dumps(summary, indent=2) + "\n")
        print(json.dumps(summary))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    verify(args.probe.resolve(), args.output)
