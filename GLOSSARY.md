# YangForge

YangForge checks SONiC configuration snapshots against YANG models and simulates gNMI operations on the resulting data.

## Language

**Binding** — A mapping from a `config_db` table to a YANG list, including the row key, fields and references.

**Projection** — The rows and fields of a submitted snapshot interpreted through its **bindings**. A row can have a normalised key that differs from the key in the source JSON.

**Member reference** — An array element that names a row in one of the target tables declared by a **binding**. For example, each `ACL_TABLE.ports` member can name a port or a port channel.

**Finding** — A validation result tied to a location in the submitted JSON. Its pointer and source span identify the same row, field or array member.

**Instance path** — A resolved gNMI address with the root module as its origin and list keys in schema order.

**Schema generation** — One installation of a compiled schema. A subscription keeps its original generation when reading current values, even after another schema is installed.
