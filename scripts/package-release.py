"""Package built macOS products and check the contents of the resulting archives."""
import gzip
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile


def run(*args):
    subprocess.run(args, check=True)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_product(executable):
    run("xcrun", "lipo", executable, "-verify_arch", "arm64", "x86_64")
    run("codesign", "--verify", "--strict", "--all-architectures", executable)
    for arch in ("arm64", "x86_64"):
        build = output("xcrun", "vtool", "-arch", arch, "-show-build", executable).splitlines()
        if ["minos", "14.0"] not in [line.split() for line in build]:
            sys.exit(f"{executable.name} {arch} does not target macOS 14")
        links = output("otool", "-arch", arch, "-L", executable).splitlines()[1:]
        if not links or any(not line.strip().startswith(("/System/Library/", "/usr/lib/", "@rpath/libswift")) for line in links):
            sys.exit(f"Unexpected library dependency in {executable.name} {arch}")


def package(version, archive_app, cli, licenses, dist):
    dist.mkdir()
    with tempfile.TemporaryDirectory(dir=dist.parent) as tmp:
        stage = Path(tmp)
        app = stage / "NetGlobe.app"
        run("ditto", "--norsrc", "--noextattr", "--noacl", archive_app, app)
        resources = app / "Contents/Resources"
        shutil.copytree(licenses, resources, dirs_exist_ok=True)
        database = resources / "GeoFallback/dbip-country-lite.mmdb"
        local_geo = Path("apps/macos/NetGlobe/Resources/GeoFallback")
        if not database.stat().st_size or digest(database) != digest(local_geo / database.name):
            sys.exit("Bundled country database differs from the validated input.")
        if (resources / "GeoFallback/Attribution.txt").read_bytes() != (local_geo / "Attribution.txt").read_bytes():
            sys.exit("Missing DB-IP attribution")
        source_hashes = Path("build/dbip.sha256")
        if f"{digest(database)}  {database.name}" not in source_hashes.read_text().splitlines():
            sys.exit("Country database does not match the fetch receipt")
        shutil.copyfile(source_hashes, database.parent / "DBIP-SHA256.txt")
        run("bash", "scripts/sign.sh", "--sign", app)
        app_zip = dist / f"NetGlobe-{version}-macOS-universal.zip"
        run("ditto", "-c", "-k", "--norsrc", "--noextattr", "--noacl", "--keepParent", app, app_zip)
        unpacked = stage / "unpacked"
        run("ditto", "-x", "-k", app_zip, unpacked)
        shipped_app = unpacked / app.name
        run("bash", "scripts/sign.sh", "--verify", shipped_app)
        info = plistlib.loads((shipped_app / "Contents/Info.plist").read_bytes())
        if info["CFBundleShortVersionString"] != version or info["LSMinimumSystemVersion"] != "14.0":
            sys.exit("The archived app version or deployment target does not match")
        if "NG_BUILD_NUMBER" in os.environ and info["CFBundleVersion"] != os.environ["NG_BUILD_NUMBER"]:
            sys.exit("Archived app build number differs from the Rust build setting")
        for name in ("NetGlobe", "netglobe-helper"):
            check_product(shipped_app / "Contents/MacOS" / name)
        if output(shipped_app / "Contents/MacOS/netglobe-helper", "--version") != f"netglobe-helper {version}":
            sys.exit("Helper version mismatch")

        payload = stage / f"netglobe-cli-{version}"
        shutil.copytree(licenses, payload)
        shutil.copyfile("docs/man/netglobe.1", payload / "netglobe.1")
        binary = payload / "netglobe"
        shutil.copyfile(cli, binary)
        binary.chmod(0o755)
        run("codesign", "--force", "--sign", "-", "--timestamp=none", "--identifier",
            "io.github.flamingoff.netglobe.cli", binary)
        cli_tar = dist / f"netglobe-cli-{version}-macos-universal.tar.gz"
        source_time = int(output("git", "show", "-s", "--format=%ct", "HEAD"))
        with cli_tar.open("wb") as archive, gzip.GzipFile(filename="", fileobj=archive, mode="wb", mtime=source_time) as gz, \
                tarfile.open(fileobj=gz, mode="w|", format=tarfile.USTAR_FORMAT) as tar:
            for path in sorted(payload.rglob("*")):
                if path.is_file():
                    item = tar.gettarinfo(str(path), str(path.relative_to(stage)))
                    item.mtime = source_time
                    item.mode = 0o755 if path == binary else 0o644
                    item.uid = item.gid = 0
                    item.uname = item.gname = ""
                    with path.open("rb") as content:
                        tar.addfile(item, content)
        with tarfile.open(cli_tar, "r:gz") as tar:
            tar.extractall(unpacked, filter="data")
        shipped_cli = unpacked / payload.name / "netglobe"
        check_product(shipped_cli)
        if output(shipped_cli, "--version") != f"netglobe {version}":
            sys.exit("CLI version mismatch")
        fixture = "fixtures/pcap/synthetic-terminal-http.pcap"
        flow = json.loads(output(shipped_cli, "replay", "--json", fixture))
        if flow["host"] != "fixture.example" or flow["app"] != "curl":
            sys.exit("Archived CLI replay failed")
        for notice in licenses.rglob("*"):
            if notice.is_file():
                relative = notice.relative_to(licenses)
                for tree in (shipped_app / "Contents/Resources", shipped_cli.parent):
                    if digest(tree / relative) != digest(notice):
                        sys.exit(f"Missing or different notice: {relative}")
        (dist / "SHA256SUMS.txt").write_text("".join(f"{digest(p)}  {p.name}\n" for p in (app_zip, cli_tar)))


if __name__ == "__main__":
    package(sys.argv[1], *map(Path, sys.argv[2:]))
