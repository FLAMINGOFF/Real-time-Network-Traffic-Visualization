"""Validate commit metadata and the current pull request against CONTRIBUTING.md."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


OWNER = "FLAMINGOFF"
EMAIL = "117170753+FLAMINGOFF@users.noreply.github.com"
KEYWORDS = re.compile(
    r"chatgpt|openai|codex|copilot|claude|anthropic|gemini|\bgpt\b|generated (?:with|by)|\U0001F916",
    re.IGNORECASE,
)
TRAILER = re.compile(r"^[ \t]*[\w-]+-by[ \t]*:", re.IGNORECASE | re.MULTILINE)


def git(*args):
    return subprocess.check_output(["git", *args]).decode("utf-8", errors="replace").rstrip("\n")


def commit_ids(refs):
    if not refs:
        if subprocess.run(["git", "show-ref", "--verify", "--quiet", "refs/remotes/origin/main"]).returncode == 0:
            refs = ("origin/main", "HEAD")
        else:
            # First local branch of an empty repository.
            return git("rev-list", "HEAD").splitlines()
    if len(refs) != 2:
        raise ValueError("Specify both <base> and <head>, or neither")
    base, head = refs
    last = git("rev-parse", "--verify", "--end-of-options", f"{head}^{{commit}}")
    if re.fullmatch(r"0{40}|0{64}", base):
        return [last]
    first = git("rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}")
    return git("rev-list", f"{first}..{last}").splitlines()


def text_issues(label, value):
    for rule, reason in [(TRAILER, "attribution trailer"), (KEYWORDS, "restricted phrase")]:
        for match in rule.finditer(value):
            line = 1 + value.count("\n", 0, match.start())
            yield f"{label} line {line}: {reason}"


def issues(refs, pull):
    for sha in commit_ids(refs):
        author, email, committer, message = git(
            "show", "-s", "--format=%an%x00%ae%x00%ce%x00%B", sha
        ).split("\x00", 3)
        if (author, email) != (OWNER, EMAIL):
            yield f"{sha} author: expected {OWNER} <{EMAIL}>"
        if committer not in (EMAIL, "noreply@github.com"):
            yield f"{sha} committer: unexpected email"
        yield from text_issues(f"{sha} message", message)
    for key in ("title", "body"):
        yield from text_issues(f"PR {key}", pull.get(key) or "")


def self_test():
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        env = os.environ.copy()
        env.update(GIT_AUTHOR_NAME=OWNER, GIT_AUTHOR_EMAIL=EMAIL, GIT_COMMITTER_NAME=OWNER,
                   GIT_COMMITTER_EMAIL=EMAIL, GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        subprocess.run(["git", "init", "--quiet", str(work)], check=True)
        script = str(Path(__file__).resolve())
        event = work / "event.json"
        env["GITHUB_EVENT_PATH"] = str(event)
        event.write_text("{}", encoding="utf-8")
        cases = [
            ("build: initial workspace", {}, None),
            ("test: second valid change", {"GIT_COMMITTER_EMAIL": "noreply@github.com"}, None),
            ("test: name", {"GIT_AUTHOR_NAME": "Fixture"}, "author"),
            ("test: author email", {"GIT_AUTHOR_EMAIL": "fixture@example.com"}, "author"),
            ("test: committer", {"GIT_COMMITTER_EMAIL": "fixture@example.com"}, "committer"),
            ("test: trailers\n\nCo-Authored-By: Fixture", {}, "attribution trailer"),
            ("test: trailer\n\nSigned-off-by: Fixture", {}, "attribution trailer"),
            ("test: keyword\n\nGenerated with a tool", {}, "restricted phrase"),
            ("test: keyword GPT-9", {}, "restricted phrase"),
        ]
        for message, changes, reason in cases:
            subprocess.run(["git", "commit", "--quiet", "--allow-empty", "-m", message],
                           cwd=work, env={**env, **changes}, check=True)
            result = subprocess.run([sys.executable, script, "0" * 40, "HEAD"],
                                    cwd=work, env=env, capture_output=True, text=True)
            expected_code = int(reason is not None)
            if result.returncode != expected_code or (reason and reason not in result.stderr):
                raise RuntimeError(f"Unexpected result for {message!r}: {result.stderr}")
        event.write_text(json.dumps({"pull_request": {"title": "test: clean", "body": "assisted-by: fixture"}}),
                         encoding="utf-8")
        result = subprocess.run([sys.executable, script, "HEAD", "HEAD"], cwd=work, env=env,
                                capture_output=True, text=True)
        if result.returncode != 1 or "PR body" not in result.stderr:
            raise RuntimeError("PR description check failed")
    print("Commit and PR policy self-tests passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("refs", nargs="*", metavar="REF")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    event = os.environ.get("GITHUB_EVENT_PATH")
    pull = json.loads(Path(event).read_text(encoding="utf-8")).get("pull_request", {}) if event else {}
    errors = list(issues(args.refs, pull))
    for error in errors:
        print(error, file=sys.stderr)
    return int(bool(errors))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Commit check failed: {error}")
