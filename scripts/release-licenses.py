"""Assemble notices for the app, helper and CLI from their locked macOS graph."""
import html
import json
from pathlib import Path
import shutil
import subprocess
import sys


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def main(destination):
    third_party = destination / "ThirdParty"
    third_party.mkdir(parents=True)
    shutil.copyfile("LICENSE", destination / "LICENSE")
    targets = ("aarch64-apple-darwin", "x86_64-apple-darwin")
    packages = {}
    needed = set()
    for target in targets:
        metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version=1", "--filter-platform", target))
        packages.update({(p["name"], p["version"]): p for p in metadata["packages"]})
        tree = output("cargo", "tree", "--locked", "--target", target, "--edges", "normal,build",
                      "-p", "ng-ffi", "-p", "ng-helper", "-p", "ng-cli", "--prefix", "none", "--format", "{p}")
        for line in filter(None, tree.splitlines()):
            name, version = line.split()[:2]
            needed.add((name, version.removeprefix("v")))
    subprocess.run(["cargo", "about", "generate", "--locked", "--workspace", "--fail", "--target", targets[0],
                    "--target", targets[1], "-o", destination / "third-party-licenses.html",
                    "packaging/licenses.hbs"], check=True)
    notices = ["<!DOCTYPE html><meta charset=utf-8><title>NetGlobe dependency notices</title>",
               "<h1>NetGlobe macOS dependency notices</h1>"]
    psl_source = None
    for key in sorted(needed):
        package = packages[key]
        if not package["source"]:
            continue
        name, version = key
        source = Path(package["manifest_path"]).parent
        notices.append(f"<h2>{html.escape(name)} {html.escape(version)}</h2>")
        for path in sorted(source.rglob("*")):
            if not path.is_file() or not path.name.lower().startswith(("license", "licence", "copying", "notice", "copyright")):
                continue
            text = path.read_text(encoding="utf-8", errors="replace")
            notices.append(f"<details><summary>{html.escape(str(path.relative_to(source)))}</summary><pre>{html.escape(text)}</pre></details>")
        if name == "psl":
            shutil.copyfile(source / "data/rules.txt", third_party / "Public-Suffix-List-rules.txt")
            psl_source = f"https://static.crates.io/crates/psl/psl-{version}.crate"
    if psl_source is None:
        sys.exit("The locked platform dependency graph has no Public Suffix List source.")
    (third_party / "crate-notices.html").write_text("\n".join(notices))
    shutil.copyfile("packaging/MPL-2.0.txt", third_party / "Public-Suffix-List-MPL-2.0.txt")
    rust_doc = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html"
    if not rust_doc.is_file():
        sys.exit("Install standard-library copyright notices with rustup component add rust-docs.")
    shutil.copyfile(rust_doc, third_party / "rust-standard-library.html")
    notice = Path("NOTICE").read_text()
    notice += f"""
The bundled Rust crates and standard library are documented in
third-party-licenses.html, ThirdParty/crate-notices.html and
ThirdParty/rust-standard-library.html. The Public Suffix List rule data
and its MPL 2.0 license are in ThirdParty/. The exact generated table
and its build recipe are available in the versioned source at {psl_source}.
SQLite is in the public domain (https://sqlite.org/copyright.html).
The app includes the DB-IP country database and its CC BY 4.0 attribution
in GeoFallback/. The command-line archive omits that database.
"""
    (destination / "NOTICE").write_text(notice)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
