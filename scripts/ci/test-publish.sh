#!/usr/bin/env bash
# Exercise publish.sh against a local REST API model. No GitHub credentials are used.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$root/build"
stage=$(mktemp -d "$root/build/publish-test.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
export VERSION=1.2.3 GITHUB_REF=refs/tags/1.2.3 GH_TOKEN=test GITHUB_REPOSITORY=example/project
export TEST_RELEASE_STATE="$stage/state.json" TEST_SOURCE
TEST_SOURCE=$(git -C "$root" rev-parse HEAD)
mkdir -p "$stage/build/dist" "$stage/bin"
cat > "$stage/bin/sleep" <<'SLEEP'
#!/usr/bin/env bash
exit 0
SLEEP
cat > "$stage/bin/gh" <<'MOCK'
#!/usr/bin/env python3
import copy
import hashlib
import json
import os
from pathlib import Path
import sys
from urllib.parse import parse_qs, urlsplit

args = sys.argv[1:]
path = Path(os.environ["TEST_RELEASE_STATE"])
state = json.loads(path.read_text())
release = state["release"]
scenario = os.environ.get("TEST_SCENARIO", "")
repo = "repos/example/project"
tag = "1.2.3"
source = os.environ["TEST_SOURCE"]
method = "GET"
endpoint = None
fields = {}
options = {}
headers = {}
pages = set()

def finish(body=None, error=None):
    path.write_text(json.dumps(state))
    if error:
        sys.exit(error)
    if body is not None:
        print(body if isinstance(body, str) else json.dumps(body))
    sys.exit(0)

def require(condition, message):
    if not condition:
        finish(error="Mock rejected " + message)

require(args and args.pop(0) == "api", "non-REST invocation")
while args:
    arg = args.pop(0)
    if arg in ("-X", "--method"):
        method = args.pop(0)
    elif arg in ("-f", "-F", "--field", "--raw-field"):
        name, value = args.pop(0).split("=", 1)
        fields[name] = value
    elif arg in ("-H", "--header"):
        key, value = args.pop(0).split(":", 1)
        headers[key.lower()] = value.strip()
    elif arg in ("--input", "--jq", "--hostname"):
        options[arg] = args.pop(0)
    elif arg in ("--paginate", "--slurp", "--silent"):
        pages.add(arg)
    else:
        require(endpoint is None and not arg.startswith("-"), "unexpected argument " + arg)
        endpoint = arg

if method != "GET":
    state["attempts"].append(f"{method} {endpoint}")

if method == "GET" and endpoint == f"{repo}/commits/refs%2Ftags%2F{tag}":
    require(options.get("--jq") == ".sha", "tag lookup without SHA projection")
    moved = scenario == "moved-before-patch" and release and len(release["assets"]) == 3
    finish("0" * 40 if moved or scenario == "wrong-source" else source)
if method == "GET" and endpoint == f"{repo}/releases?per_page=100":
    require({"--paginate", "--slurp"}.issubset(pages), "unpaginated release lookup")
    # Slurped REST pages also contain unrelated releases.
    other = {"id": 8, "tag_name": "1.2.2", "draft": False, "prerelease": False, "assets": []}
    visible = release and scenario != "eventual"
    listed = copy.deepcopy(release)
    if scenario == "stale-public" and listed:
        require(not listed["draft"], "expected an already published fixture")
        listed["assets"].pop()
        state["events"].append("list-public")
    if scenario == "lost-create" and release:
        if "list-hidden" not in state["events"]:
            state["events"].append("list-hidden")
            visible = False
        else:
            state["events"].append("list-visible")
    finish([[other], [listed] if visible else []])
if method == "POST" and endpoint == f"{repo}/releases":
    require(release is None, "duplicate draft creation")
    require(fields.get("tag_name") == tag and fields.get("draft") == "true", "unsafe draft creation")
    require(fields.get("target_commitish") == source, "draft target")
    require(fields.get("name") == "NetGlobe " + tag and fields.get("body") == "@notes.md", "draft metadata")
    release = {"id": 42, "tag_name": tag, "target_commitish": source, "name": fields["name"],
               "body": Path("notes.md").read_text(), "draft": True, "prerelease": False,
               "html_url": "https://github.com/example/project/releases/untagged/abc",
               "upload_url": "https://uploads.github.com/repos/example/project/releases/42/assets{?name,label}",
               "assets": []}
    state["release"] = release
    state["writes"].append("create")
    if scenario == "lost-create":
        state["events"].append("create-reply-lost")
        finish(error="simulated connection loss after creating the draft")
    finish(release)
if method == "GET" and endpoint == f"{repo}/releases/42":
    if not release:
        finish(error="gh: Not Found (HTTP 404)")
    if scenario == "eventual" and "404" not in state["events"]:
        state["events"].append("404")
        finish(error="gh: Not Found (HTTP 404)")
    doc = copy.deepcopy(release)
    if scenario == "stale-public" and "id-stale-draft" not in state["events"]:
        state["events"].append("id-stale-draft")
        doc["draft"] = True
        doc["assets"].pop()
    if scenario == "wrong-id-tag":
        doc["tag_name"] = "9.9.9"
    if scenario == "eventual" and release["assets"]:
        last = doc["assets"][-1]
        for event in ("hidden", "no-digest"):
            marker = last["name"] + ":" + event
            if marker not in state["events"]:
                state["events"].append(marker)
                if event == "hidden":
                    doc["assets"].pop()
                else:
                    last["digest"] = None
                break
    finish(doc)
if method == "POST" and endpoint and endpoint.startswith("https://uploads.github.com/"):
    url = urlsplit(endpoint)
    require(url.netloc == "uploads.github.com" and url.path == "/" + repo + "/releases/42/assets", "asset destination")
    names = parse_qs(url.query).get("name", [])
    input_file = Path(options.get("--input", ""))
    require(len(names) == 1 and input_file.is_file() and input_file.name == names[0], "asset input")
    name = names[0]
    mime = {".zip": "application/zip", ".gz": "application/gzip", ".txt": "text/plain"}
    require(headers.get("content-type") == mime.get(input_file.suffix), "asset media type")
    require(headers.get("content-length") == str(input_file.stat().st_size), "asset content length")
    require(release and release["draft"], "upload to a public or missing release")
    if any(a["name"] == name for a in release["assets"]):
        state["events"].append("duplicate-upload")
        finish(error="gh: already_exists (HTTP 422)")
    if name == os.environ.get("TEST_STOP_ON"):
        finish(error="simulated upload interruption")
    data = input_file.read_bytes()
    asset = {"id": 100 + len(release["assets"]), "name": name, "state": "uploaded", "size": len(data),
             "digest": "sha256:" + hashlib.sha256(data).hexdigest()}
    release["assets"].append(asset)
    state["writes"].append("upload:" + name)
    if name == os.environ.get("TEST_LOST_REPLY"):
        state["events"].append("reply-lost")
        finish(error="simulated connection loss after accepting uploaded bytes")
    finish(asset)
if method == "PATCH" and endpoint == f"{repo}/releases/42":
    require(release and release["draft"] and fields == {"draft": "false"}, "unexpected release mutation")
    require(len(release["assets"]) == 3, "publication with missing artifacts")
    release["draft"] = False
    state["writes"].append("publish")
    finish(release)
finish(error="Unexpected CLI operation: " + " ".join(sys.argv[1:]))
MOCK
chmod +x "$stage/bin/"{gh,sleep}
export PATH="$stage/bin:$PATH"
cd "$stage/build/dist"
app=NetGlobe-1.2.3-macOS-universal.zip
cli=netglobe-cli-1.2.3-macos-universal.tar.gz
echo app > "$app"; echo cli > "$cli"; echo notes > notes.md
shasum -a 256 "$app" "$cli" > SHA256SUMS.txt
cd "$stage"

reset_state() { printf '{"release":null,"writes":[],"events":[],"attempts":[]}\n' > "$TEST_RELEASE_STATE"; }
publish() { bash "$root/scripts/ci/publish.sh"; }
reject() {
  if publish; then echo "Unexpected success: $1" >&2; exit 1; fi
}
assert_state() { jq -e "$1" "$TEST_RELEASE_STATE" >/dev/null || { echo "Failed: $1" >&2; exit 1; }; }
# Compare only mutations: reads may advance the simulated consistency clock.
frozen() { jq -S '{release, writes}' "$TEST_RELEASE_STATE"; }
update_state() {
  jq "$1" "$TEST_RELEASE_STATE" > "$stage/updated"
  mv "$stage/updated" "$TEST_RELEASE_STATE"
}

reset_state
TEST_SCENARIO=eventual publish
assert_state '.release.draft == false and (.writes | length == 5) and (.events | index("404") != null)
  and (.events | any(endswith(":hidden"))) and (.events | any(endswith(":no-digest")))
  and (.events | index("duplicate-upload") == null)'

reset_state
TEST_SCENARIO=lost-create publish
assert_state '.release.draft == false and (.writes | length == 5)
  and .events == ["create-reply-lost", "list-hidden", "list-visible"]
  and ([.attempts[] | select(. == "POST repos/example/project/releases")] | length == 1)'

reset_state
TEST_LOST_REPLY="$app" publish
assert_state '.release.draft == false and (.writes | length == 5) and .events == ["reply-lost"]'

reset_state
TEST_STOP_ON="$cli" reject "upload interruption"
assert_state '.release.draft and (.release.assets | length == 1) and (.writes | length == 2)'
cp "$TEST_RELEASE_STATE" "$stage/partial"
publish
assert_state '.release.draft == false and (.release.assets | length == 3) and (.writes | length == 5)'
frozen > "$stage/published"
update_state '.attempts = [] | .events = []'
TEST_SCENARIO=stale-public publish
assert_state '.attempts == [] and .events == ["list-public", "id-stale-draft"]'
frozen | cmp "$stage/published" -
publish
frozen | cmp "$stage/published" -
echo different > "build/dist/$app"
(cd build/dist && shasum -a 256 "$app" "$cli" > SHA256SUMS.txt)
reject "immutable public release with different local bytes"
frozen | cmp "$stage/published" -
echo app > "build/dist/$app"
(cd build/dist && shasum -a 256 "$app" "$cli" > SHA256SUMS.txt)

cp "$stage/partial" "$TEST_RELEASE_STATE"
update_state '.release.assets[0].digest = ("sha256:" + ("a" * 64))'
frozen > "$stage/draft"
reject "same-named draft asset with different bytes"
frozen | cmp "$stage/draft" -

cp "$stage/partial" "$TEST_RELEASE_STATE"
frozen > "$stage/draft"
TEST_SCENARIO=wrong-id-tag reject "release ID returned another tag"
frozen | cmp "$stage/draft" -
update_state '.release.prerelease = true'
frozen > "$stage/draft"
reject "unexpected prerelease"
frozen | cmp "$stage/draft" -

reset_state
TEST_SCENARIO=wrong-source reject "remote tag points to another source"
assert_state '.writes == []'
TEST_SCENARIO=moved-before-patch reject "remote tag moved before final publish"
assert_state '.release.draft and (.release.assets | length == 3) and (.writes | index("publish") == null)'
echo "Release consistency, resume, immutable content and tag checks passed"
