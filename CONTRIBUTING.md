# Contributing to NetGlobe

Start in the repository root on a Mac with Xcode 26, Homebrew and rustup. Run builds, tests, demo and replay from a normal user account. Direct capture and the live end-to-end test use macOS capture privileges.

```sh
make bootstrap
make lint
make test
make app
```

`make rust` builds the workspace. `make xcframework` builds the library imported by Swift. XcodeGen creates the Xcode project from `apps/macos/project.yml`. Commit changes to the spec and the generated C header. Keep Xcode build products out of git.

## Branches and pull requests

Branch from `main` for each milestone, for example `m0-bootstrap` or `m1-capture`. Use small, reviewable changes and Conventional Commits. Include test results, the reason for fixture changes, and steps for any tests that require a Mac. Record design decisions that affect external behavior in [the decisions log](docs/decisions.md).

The repository owner authors the commits integrated into this repository. Outside contributors can propose changes through issues or share patches under their own identity. The maintainer applies accepted changes on a milestone branch. For maintainer commits, the repository-local author and committer are `FLAMINGOFF <117170753+FLAMINGOFF@users.noreply.github.com>`. GitHub may supply `noreply@github.com` as the committer for web commits. Use plain commit messages without attribution trailers. Run `scripts/check-commits.sh <base> <head>` to check the range and `scripts/check-commits.sh --self-test` to exercise the policy.

Use squash merge after CI passes. The maintainer confirms milestone completion, helper/IPC/authentication changes, privacy behavior and signing/release changes before merge. Dependency update proposals are reviewed and applied on a maintainer branch.

For dependency updates, apply the reviewed versions to a maintainer-authored `chore(deps)` branch. Keep GitHub Actions pinned to full commit hashes and refresh both Cargo lockfiles when shared crates change. The replacement PR should link the original proposals and include workspace tests and a fuzz-crate build. Check the RFC QUIC vectors when changing its cryptographic dependencies. Close the superseded proposals once the replacement is verified.
