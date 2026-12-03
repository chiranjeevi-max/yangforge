# Changelog

Notable changes to YangForge. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/). Before 1.0, a minor version may
change the HTTP API.

## [Unreleased]

### Added

- `CONTRIBUTING.md`, `SECURITY.md`, and this changelog.

## [0.1.0] - 2026-12-03

First tagged version.

### Added

- YANG 1.1 compiler with import and submodule resolution, grouping and
  augment expansion, leafref resolution, features, and deviations, with
  diagnostics that carry line and column.
- `config_db` validation through binding manifests for `PORT`,
  `PORTCHANNEL`, `VLAN`, `VLAN_MEMBER`, `ACL_TABLE`, `ACL_RULE`, and
  `BGP_NEIGHBOR`. Constraints the tool cannot check are reported as
  unverifiable.
- Dependency-ordered change plans between two snapshots, with blocked-delete
  detection.
- Simulated gNMI Get, Set, and Subscribe over an in-memory datastore with a
  manual clock.
- Browser workbench with Validate, Schema, Diff, and gNMI workspaces, a
  Modules & Features sheet, and Light and Dark themes.
- HTTP API and `yangforge` CLI, served on loopback, with a Docker Compose
  setup.

[Unreleased]: https://github.com/chiranjeevi-max/yangforge/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/chiranjeevi-max/yangforge/releases/tag/v0.1.0
