# Roadmap

YangForge today works on files. It compiles YANG, validates `config_db`
snapshots, plans the order of a change, and simulates gNMI in memory. The
roadmap takes it from there to the tool a network engineer keeps open
during a change: it reads models and state from real devices, checks
intent before anything is pushed, writes configuration with a way back,
and shows what the network did afterwards.

Items are grouped by area, not by date. Each group starts with work that
stays offline and moves toward work that touches devices. Pick one up by
opening an issue that names the item. Small, testable slices are easier to
review than whole sections.

## Ground rules

These hold for every item below.

- **Local first.** The server keeps listening on loopback by default. Remote
  access, multiple users, and device credentials are opt-in.
- **Read before write.** A device feature ships read-only first. Writes come
  later, behind their own flag.
- **No silent writes.** Every write shows a diff and a validated plan,
  needs an explicit confirmation, and has a rollback path such as a
  commit-confirmed timer, a saved checkpoint, or a generated reverse plan.
- **Credentials never touch disk in plain text.** They come from the OS
  keychain, environment variables, or an external secret store.
- **Unverifiable stays unverifiable.** A check the tool cannot prove is
  reported as such, on devices as in files.
- **Everything is auditable.** Device sessions and writes are logged with
  who, what, when, and the plan that was applied.

Crossing from simulation to real devices changes the
[scope](ARCHITECTURE.md#1-scope). That section is updated in the same
change that adds the first device connection.

## Models and schema

- [ ] Keep `description`, `reference`, `units`, and `status` in the compiled
  schema and show them in the node detail.
- [ ] OpenConfig model set with the common deviations of each vendor.
- [ ] Vendor native models: Arista EOS, Cisco IOS XR and NX-OS, Juniper
  Junos, Nokia SR Linux.
- [ ] Revision diff between two versions of a module, with backward
  compatibility rules from RFC 7950 section 11.
- [ ] SONiC release diff: what changed in the models between two releases,
  and which tables an upgrade affects.
- [ ] Feature and deviation what-if: compare the tree with and without a
  feature or deviation.
- [ ] Wider XPath coverage for `must` and `when`, so fewer constraints are
  reported as unverifiable.
- [ ] Export as pyang tree text, JSON Schema, and a Markdown reference.
- [ ] YIN input and output.
- [ ] Instance data files (RFC 9195).
- [ ] Model search across loaded modules and a YangCatalog import.

## Configuration authoring and validation

- [ ] Schema-driven form editor for a table or subtree, which writes valid
  `config_db` JSON.
- [ ] Templates (variables plus loops) rendered and validated in one step.
- [ ] Conversion between `config_db` JSON, RFC 7951 JSON, and NETCONF XML.
- [ ] Import from `show runningconfiguration all` and `sonic-cfggen` output.
- [ ] Golden-config compliance: rules that every device must satisfy, and a
  report of drift per device.
- [ ] Policy as code: user rules such as "every uplink has MTU 9100" or
  "no port in admin down without a description".
- [ ] Fleet validation: one run across many snapshots, grouped by finding
  class and device.
- [ ] Consistency checks across devices: MTU, VLAN, and LAG membership on
  both ends of a link.

## Change planning

- [ ] Render a plan as SONiC `config` commands, gNMI `SetRequest`s, or
  NETCONF `edit-config`.
- [ ] Generate the reverse plan for rollback with every plan.
- [ ] Blast radius: the ports, BGP neighbors, VLANs, and ACLs a plan
  touches.
- [ ] Pre-checks and post-checks attached to a plan, for example "BGP
  neighbor 10.0.0.1 is Established".
- [ ] Saved plans with a reviewer, an approval state, and a change window.
- [ ] Staged rollout across devices: canary first, then batches, with a stop
  condition.

## Device connectivity (read-only)

- [ ] Inventory from a YAML file, NetBox, or Nautobot.
- [ ] gNMI client over gRPC with TLS and mTLS: Capabilities, Get, and
  Subscribe against real targets, in the same gNMI workspace.
- [ ] NETCONF over SSH: `get-config`, `get`, and `get-schema` to pull the
  models a device actually runs.
- [ ] RESTCONF client.
- [ ] SSH CLI collection for devices without a programmatic interface.
- [ ] Pull a running `config_db` from a SONiC device and validate it.
- [ ] Compare running configuration with the intended snapshot.
- [ ] Dial-out telemetry receiver.
- [ ] Credential providers: OS keychain, environment variables, HashiCorp
  Vault.

## Device writes

- [ ] gNMI Set against a real target, gated by a validated plan and an
  explicit confirmation.
- [ ] NETCONF candidate datastore: lock, `edit-config`, `validate`,
  `confirmed-commit` with an automatic rollback timer.
- [ ] Merge and replace modes, shown side by side before the write.
- [ ] SONiC `config replace` and checkpoint rollback.
- [ ] Post-change verification that compares state before and after the
  write.
- [ ] Audit log of every session and write, exportable.

## Telemetry and operations

- [ ] Live views of real subscriptions: counters with rates, interface
  state, optics levels.
- [ ] Record a telemetry session to a file and replay it on the manual
  clock.
- [ ] Thresholds and alerts on subscribed paths.
- [ ] Export to Prometheus, InfluxDB, and OpenTelemetry.
- [ ] Before and after comparison of telemetry around a change.

## Network analysis

- [ ] Topology from LLDP neighbors, with link and interface state.
- [ ] BGP view: sessions, state, prefixes received and advertised.
- [ ] Route table and route-policy evaluation for a given prefix.
- [ ] ACL evaluation: which rule a packet hits.
- [ ] Reachability questions such as "can host A reach host B on port 443",
  answered from configuration.

## Labs and testing

- [ ] containerlab integration: start SONiC-VS nodes, push a snapshot,
  validate, and tear down.
- [ ] Virtual SONiC targets for the gNMI client and the write path.
- [ ] Scenario files: a snapshot, a change, and the checks that must pass.
- [ ] Record and replay device sessions for regression tests.

## Automation and integrations

- [ ] CLI parity: every workspace action available from `yangforge`.
- [ ] GitHub Action and pre-commit hook that validate snapshots and plans in
  CI.
- [ ] OpenAPI description of the HTTP API.
- [ ] Ansible module, Nornir plugin, and Terraform provider.
- [ ] Python client library.
- [ ] Webhooks for finished runs, plans, and alerts.
- [ ] Batfish export for deeper offline analysis.

## Editor tooling

- [ ] YANG language server: diagnostics, go to definition, hover, and
  completion, from the same compiler.
- [ ] VS Code extension built on the language server.
- [ ] JSON Schema for `config_db` files, so any editor can check them.

## Teams and deployment

- [ ] Self-hosted deployment behind TLS, with a hardened container image.
- [ ] Sign-in with OIDC.
- [ ] Roles: viewer, operator, approver, admin.
- [ ] Shared workspaces, saved runs, and comments on plans.

## Workbench

- [ ] Compare more than two snapshots.
- [ ] Saved queries and filters per workspace.
- [ ] Every action reachable from the command palette.
- [ ] Offline documentation pack for air-gapped networks.
