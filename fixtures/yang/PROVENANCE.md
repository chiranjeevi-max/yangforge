# YANG fixture provenance

## Vendored IETF modules

`real/ietf-yang-types@2013-07-15.yang`, `real/ietf-interfaces@2018-02-20.yang`,
and `real/ietf-inet-types@2013-07-15.yang` are copies from the
[YangModels/yang](https://github.com/YangModels/yang) repository at commit
`72d5d07493545a1ad1ba35c6442ca913e7ff88b6`, under `standard/ietf/RFC/`.
They are published by the IETF under the IETF Trust Legal Provisions and carry
the Simplified BSD License grant in their text. They are not edited here.

| File | SHA-256 |
| --- | --- |
| `ietf-yang-types@2013-07-15.yang` | `a04cdcc875764a76e89b7a0200c6b9d800b10713978093acda7840c7c2907c3f` |
| `ietf-interfaces@2018-02-20.yang` | `f6faea9938f0341ed48fda93dba9a69aa32ee7142c463342efec3d38f4eb3621` |
| `ietf-inet-types@2013-07-15.yang` | `12d98b0143a5ca5095b36420f9ebc1ffa61cfd2eaa850080244cadf01b86ddf9` |

## Vendored SONiC modules

`sonic/*.yang` are copies from
[sonic-net/sonic-buildimage](https://github.com/sonic-net/sonic-buildimage) at
commit `97d70e3e8b388956c6160f647304cd72090e198e`, under
`src/sonic-yang-models/yang-models/`. The package uses the
[Apache License 2.0](LICENSE-APACHE-2.0) and carries the notice
`Copyright 2019 Microsoft, Inc`. See the [upstream package license](https://github.com/sonic-net/sonic-buildimage/blob/97d70e3e8b388956c6160f647304cd72090e198e/src/sonic-yang-models/LICENSE).

The set covers the seven tables in the binding manifests and their import closure
(`sonic-types`, `sonic-extension`, `sonic-vrf`, `sonic-bgp-common`,
`sonic-bgp-peergroup`, `sonic-route-map`, `sonic-loopback-interface`,
`sonic-routing-policy-sets`).

YangForge's parser expects `yang-version` to be the first statement in the
module body. Thirteen SONiC copies carry a change notice near the header.
The changes fall into two groups:

- Six files needed the semantic move because upstream places `yang-version`
  after `namespace` and `prefix`: `sonic-bgp-common.yang`,
  `sonic-bgp-global.yang`, `sonic-bgp-neighbor.yang`,
  `sonic-bgp-peergroup.yang`, `sonic-route-map.yang`, and
  `sonic-routing-policy-sets.yang`.
- Seven files already had `yang-version` first upstream. The blank line after
  the `module` line moved below `yang-version`:
  `sonic-acl.yang`, `sonic-extension.yang`,
  `sonic-loopback-interface.yang`, `sonic-port.yang`,
  `sonic-portchannel.yang`, `sonic-types.yang`, and `sonic-vlan.yang`.

`sonic-vrf.yang` matches its pinned upstream file byte for byte. The SHA-256
sums below cover the vendored bytes, including the change notices. The
[corpus index](../corpus.json) records byte lengths and FNV-1a digests.

| File | SHA-256 |
| --- | --- |
| `sonic-port.yang` | `3fb6810a975eac99abe0123e82ab3533b7b93a3732d60a953efbee760e517275` |
| `sonic-portchannel.yang` | `d046738083fc0249ed6ea392e037317550c77498145cad1d73afe5625df28205` |
| `sonic-vlan.yang` | `e02e6a89ba9910a9209f2132e1052836dfc7b8fbdb9158b1c320ffb2b582e8a2` |
| `sonic-acl.yang` | `571f668666fb3ed4e1fbb1275c32e57159b2c7a4f9d7e57896c62574f137abe2` |
| `sonic-bgp-global.yang` | `0c42fb47fa6c9c637fe102d5520e243abc52e2a10e8cbbca29886fafb36e7236` |
| `sonic-bgp-neighbor.yang` | `93d79996a3c43d348973e031dba103f9e9253fc0a223221325f909829429e9bf` |
| `sonic-bgp-common.yang` | `1620d4f35defd8664958a177cf7c87f692472025628a988aa5e45f4b9ab78602` |
| `sonic-bgp-peergroup.yang` | `011b2dc8c136314319718e35c8b5cd6565e2a5966fd78e320fe8ba12eb3757fd` |
| `sonic-route-map.yang` | `9e3edefcc1f28999542aad38df201a83320726b5cf20103292bedb746000d8c4` |
| `sonic-loopback-interface.yang` | `6717c592d42c1189a3aa3ccf3800d0e90c555a6297781bc3800d7b4d014c6085` |
| `sonic-routing-policy-sets.yang` | `bbee89a08a08bd66ea06315dbb6004dc790ae624b5d73a2e6c8764220b3b9605` |
| `sonic-types.yang` | `9b3cad5a03da8e34e55243c719c6cc4444dcba81d7b23686657dbd86c8197bf3` |
| `sonic-extension.yang` | `3161cdfe345b9005d59c9fb8b8ddf13a566e041893bec95a28ada04b4d1ecde5` |
| `sonic-vrf.yang` | `8e98d2fad3bc4280b6191780c786723eaf850b12e74433ac16e22ac336917b9d` |

## Vendored OpenConfig modules

`openconfig/*.yang` are copies from
[openconfig/public](https://github.com/openconfig/public) tag `v1.0.0`, commit
`f04dff4e782f9795da6e06323353c44000853a07`, under `release/models/`.
`iana-if-type.yang` comes from the same tag's `third_party/ietf/` directory.
The OpenConfig modules use the [Apache License 2.0](LICENSE-APACHE-2.0). The
IANA module carries the IETF Trust Legal Provisions notice. The files match the
pinned source. The schema tests exercise `openconfig-interfaces` and
`openconfig-vlan`. The remaining files are their import closure.

| File | SHA-256 |
| --- | --- |
| `openconfig-extensions.yang` | `89d0f3ef53b8dbf9181fc9e6fb10adc300d6bd651ab3454bc6e6793fc8af1b51` |
| `openconfig-types.yang` | `9ec6e39d68c90086177bf295f9cece6d5082545dbbb1b526f3d6bab14f1ff504` |
| `openconfig-yang-types.yang` | `d527481bd00d0de2b439552eefb54a8fb84f8f6118f2ef87f56fcf93a1c09e54` |
| `openconfig-vlan-types.yang` | `12df035f395a09b2f22e61de255e61463970b7d1dd9bff01517b8d52be41a0b2` |
| `openconfig-interfaces.yang` | `7974a3aaf3536f0b0acdd446456a3f0e59a1233952198dbf18a87edaf1e5743e` |
| `openconfig-vlan.yang` | `d9ced5abd62fc01cd63a1882967ab6efc752969db4cb55b8d636257d4d1f34fd` |
| `openconfig-if-ethernet.yang` | `eb1300c134c19e1d61fdc31d6f2d1355410900228f37587ff1ce7e63219d0c24` |
| `openconfig-if-aggregate.yang` | `e81c7f2b63ae8568bf85d32a760b42d7c4ad202ce05f02de84f5d74cff468754` |
| `iana-if-type.yang` | `2974f52d12e631ac139ec6067f9806bc16ddf0cf85ad72e461b80e6efec088a9` |

`test/mac-probe.yang` is hand-written for the validator's MAC probe; it is not
a vendor module.

## Hand-written corpus

`corpus/valid/` and `corpus/invalid/` are written for this repository from
RFC 7950 and the bounds in `ARCHITECTURE.md`. Every `.yang` file is paired with
a sibling `.expect.json` naming the module (valid) or the diagnostic class,
1-based line, 1-based column, and the RFC clause (invalid). The corpus is not
regenerated from the parser under test; `verify-yang` compares the parser's
first error with the hand-written expectation in both directions.

`stress/stress-1000.yang` is generated by `gen-fixtures` and is labelled under
`generated` in `fixtures/corpus.json`. It exists to exercise scale; it is not a
corpus case and has no expectation.

`manifest.json` is the machine-readable form of the three tables above. The
server reads it at startup and returns `{vendor, source, license, file}` with
each module in `GET /api/schema`; the modules scene renders those fields
instead of inferring a vendor from a module-name prefix. A module compiled from
inline source or a path outside the vendored set has `provenance: null`.
