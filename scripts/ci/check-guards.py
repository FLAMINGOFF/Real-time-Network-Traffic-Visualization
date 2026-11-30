"""Exercise the same header and dependency checks as lint using isolated changes."""

from pathlib import Path
import shutil
import subprocess
import tempfile


def expect_rejection(command, diagnostic, cwd=None):
    result = subprocess.run(command, cwd=cwd, capture_output=True, encoding="utf-8", errors="replace")
    if result.returncode == 0 or diagnostic not in result.stdout + result.stderr:
        raise RuntimeError(f"{command} did not report {diagnostic!r}\n{result.stdout}{result.stderr}")


with tempfile.TemporaryDirectory() as directory:
    temp = Path(directory)
    changed = temp / "NetGlobeCore.h"
    source = Path("crates/ng-ffi/include/NetGlobeCore.h")
    marker = "guard test: modified header"
    changed.write_bytes(source.read_bytes() + f"\n/* {marker} */\n".encode("ascii"))
    expect_rejection(["make", "check-header", f"HEADER_UNDER_TEST={changed}"], marker)

    # Give the real cargo-deny policy a minimal local dependency with a banned name.
    # This checks the rule independently of the availability of the public registry.
    for crate in ("fixture", "reqwest"):
        folder = temp / crate
        (folder / "src").mkdir(parents=True)
        (folder / "src/lib.rs").touch()
        (folder / "Cargo.toml").write_text(
            f'[package]\nname = "{crate}"\nversion = "0.1.0"\nedition = "2024"\nlicense = "MIT"\n',
            encoding="utf-8",
        )
    project = temp / "fixture"
    shutil.copyfile("deny.toml", project / "deny.toml")
    config = project / "Cargo.toml"
    command = ["cargo", "deny", "check", "bans"]
    subprocess.run(command, cwd=project, check=True)
    with config.open("a", encoding="utf-8") as manifest:
        manifest.write('\n[dependencies]\nreqwest = { path = "../reqwest", version = "=0.1.0" }\n')
    expect_rejection(command, "banned", cwd=project)
print("Header drift and banned dependency were both rejected")
