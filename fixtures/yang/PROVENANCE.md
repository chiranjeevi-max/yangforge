# YANG fixture provenance

## Vendored IETF modules

`real/ietf-yang-types@2013-07-15.yang`, `real/ietf-interfaces@2018-02-20.yang`,
and `real/ietf-inet-types@2013-07-15.yang` are copies from the
[YangModels/yang](https://github.com/YangModels/yang) repository at commit
`72d5d07493545a1ad1ba35c6442ca913e7ff88b6`, under `standard/ietf/RFC/`.
They are published by the IETF under the IETF Trust Legal Provisions and carry
the Simplified BSD License grant in their text. They are not edited here.

| File | SHA-256 |
|---|---|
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

**One mechanical normalization.** RFC 7950 §7.1.2 requires `yang-version` to be
the first statement, and the parser refuses the upstream order. Thirteen of the
fourteen SONiC copies differ from upstream by moving that one line; the hashes
below are of the normalized copies, and `fixtures/corpus.json` records the same
hashes. The moves fall into two groups:

- Six files needed the semantic move because upstream places `yang-version`
  after `namespace` and `prefix`: `sonic-bgp-common.yang`,
  `sonic-bgp-global.yang`, `sonic-bgp-neighbor.yang`,
  `sonic-bgp-peergroup.yang`, `sonic-route-map.yang`, and
  `sonic-routing-policy-sets.yang`.
- Seven files already had `yang-version` first upstream and differ only because
  the blank line after the `module` line moved below `yang-version`:
  `sonic-acl.yang`, `sonic-extension.yang`,
  `sonic-loopback-interface.yang`, `sonic-port.yang`,
  `sonic-portchannel.yang`, `sonic-types.yang`, and `sonic-vlan.yang`.

`sonic-vrf.yang` is byte-identical to upstream. No other byte differs in any
file.

| File | SHA-256 |
|---|---|
| `sonic-port.yang` | `d6fe1d6119cef6570b33f3421fa4d4c9debf32b27becfeab5fe27bdc76a911f1` |
| `sonic-portchannel.yang` | `11e9a79f7ec83372b352f6c9e5e2f380f0b21bcdaf94f3c984e837016e7d4106` |
| `sonic-vlan.yang` | `121a457465646fe1ca8b92c14db14e80e4839e44063ec5891cf7ba4141d733b1` |
| `sonic-acl.yang` | `4ad975c52ea826b2cabaca5c3383f17c62c571a6c991bca930fc8fb6a9e19823` |
| `sonic-bgp-global.yang` | `0d037d605de643f9e29ccdbb20ec61c83650569c41aee665e262b84ad305f133` |
| `sonic-bgp-neighbor.yang` | `2b3cbe4a1f9ef68f538a9853572a6a9842ace5b54449f719cdb7142dacf90a74` |
| `sonic-bgp-common.yang` | `414527af26fa82fce74715cd0017d98a0086aea2bf0eb5e5548376eb766d1976` |
| `sonic-bgp-peergroup.yang` | `72d7d2884e1d07a94f64f06bf0a699b97cee500daf6eebecd50ad6a24ea2ee49` |
| `sonic-route-map.yang` | `f5b090b59a43fdce694bba49b00dc24a818bec257821c66671cd46ef3ab92716` |
| `sonic-loopback-interface.yang` | `0f7bc4a9c699344e7f60ad456e895679e71994c30a0044c6da488601635d8281` |
| `sonic-routing-policy-sets.yang` | `94963e6684b79209c3f1df8a97e1c8ca1b68427da99f33c8829c75a7997d987f` |
| `sonic-types.yang` | `38dfefcaf51c16bff0ee712c729aaa7cd85bcec29bdac1e6b58e2b7abfcf480f` |
| `sonic-extension.yang` | `6d8ab814c5298bae5ceaac3f2e3e72bd41014796d7daf95c4b758ec5f21c4279` |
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
|---|---|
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
