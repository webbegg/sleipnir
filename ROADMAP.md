# Roadmap

Where Sleipnir is going, up to 1.0.0. Each version links to its GitHub milestone, which lists
the deliverables and when the version counts as done. What each released version changed is in
[CHANGELOG.md](CHANGELOG.md).

## What 1.0 means

Sleipnir's own contracts are frozen under semver, and there is a tagged, installable release:

- the `sleipnir.json` format (format 1);
- the plugin API (API 1) and the `ctx.*` surface plugins see;
- the on-disk formats: settings and plugin approvals;
- the public Rust API of Sleipnir's own types.

Rune is pre-release, so it stays a documented git pin ([docs/rune-pin.md](docs/rune-pin.md)).
A Rune bump that changes Sleipnir's public API is a major version.

Sleipnir's crates go to crates.io once every Rune crate they use is there: crates.io refuses a
crate with git dependencies. Until then, a release is a git tag.

## Versions

| Version | Theme |
|---|---|
| [0.2.0](https://github.com/webbegg/sleipnir/milestone/1) | **Release plumbing.** Tags, a CHANGELOG, GitHub releases, a license check |
| [0.3.0](https://github.com/webbegg/sleipnir/milestone/2) | **Usable outside the monorepo.** Depend on a tag from your own repo, a starter template, an ad-hoc-signed desktop app (Developer ID signing and notarization later) |
| [0.4.0](https://github.com/webbegg/sleipnir/milestone/3) | **Contract hardening.** A smaller public API, documented items, written specs for `sleipnir.json` and the plugin API |
| [0.5.0](https://github.com/webbegg/sleipnir/milestone/4) | **Platform and dependency stance.** The 1.0 platform matrix, the Rune pin policy, devflow's place, crates.io publishing once Rune's crates are there |
| [1.0.0](https://github.com/webbegg/sleipnir/milestone/5) | **Stable.** Semver checks in CI, a release candidate and a soak with no breaking change |

The roadmap changes as the project does; the milestones are the source of truth for what is in
each version.
