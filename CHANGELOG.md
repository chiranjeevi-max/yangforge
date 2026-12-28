# Changelog

Notable changes to YangForge. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/). Before 1.0, a minor version may
change the HTTP API.

## [Unreleased]

### Added

- `CONTRIBUTING.md`, `SECURITY.md`, and this changelog.

### Fixed

- Diff, datastore loading, and configuration export reject snapshots that
  lose values or rows during import. Validate still reports the source location.
- Schema uses the root module for gNMI paths, skips choices and cases, and
  asks for missing list keys before opening a watch.
- Saved schemas retain enabled features across CLI commands.
- Datastore files and telemetry keep scalar leaves distinct from leaf-lists,
  including lists with a single member.
- Subscription paths track their own samples, changes, and heartbeats.
  Offline streams report only changes under the requested path.
- Findings downloads use the displayed validation run. The export menu stays
  inside the viewport on narrow screens.
- Stop cancels pending subscriptions. The browser stops reconnecting when
  the server expires or cancels a stream.
- Diff rejects references that match multiple distinct tables, even when
  the referring row is unchanged. Repeating a table in a binding counts once.
- A gNMI path with a unique root addresses the same entry with or without
  its module name.
- Existing subscriptions keep their original field types and exclude new
  fields after a schema change.
- Validation highlights the offending array member, including non-string
  members rejected during import.
- Schema loads roots beyond the first 500. Use **More roots** past the
  initial 6,000-node limit. Kind filters keep unloaded branches available
  for expansion. If the schema changes while loading, **Retry** loads the new tree.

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
