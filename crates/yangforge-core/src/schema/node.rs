//! The 48-byte schema node and its slab indices.

/// Sentinel for an absent slab index.
pub const NO_NODE: u32 = u32::MAX;
/// Sentinel for an absent type index.
pub const NO_TYPE: u32 = u32::MAX;

/// The kind of a schema node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NodeKind {
    /// `container`
    Container = 0,
    /// `leaf`
    Leaf = 1,
    /// `leaf-list`
    LeafList = 2,
    /// `list`
    List = 3,
    /// `choice`
    Choice = 4,
    /// `case`
    Case = 5,
    /// `anydata`
    Anydata = 6,
    /// `anyxml`
    Anyxml = 7,
    /// `rpc`
    Rpc = 8,
    /// `action`
    Action = 9,
    /// `input`
    Input = 10,
    /// `output`
    Output = 11,
    /// `notification`
    Notification = 12,
}

impl NodeKind {
    /// Maps a statement keyword to a node kind.
    pub const fn from_u8(value: u8) -> Option<Self> {
        let kind = match value {
            0 => Self::Container,
            1 => Self::Leaf,
            2 => Self::LeafList,
            3 => Self::List,
            4 => Self::Choice,
            5 => Self::Case,
            6 => Self::Anydata,
            7 => Self::Anyxml,
            8 => Self::Rpc,
            9 => Self::Action,
            10 => Self::Input,
            11 => Self::Output,
            12 => Self::Notification,
            _ => return None,
        };
        Some(kind)
    }

    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Leaf => "leaf",
            Self::LeafList => "leaf-list",
            Self::List => "list",
            Self::Choice => "choice",
            Self::Case => "case",
            Self::Anydata => "anydata",
            Self::Anyxml => "anyxml",
            Self::Rpc => "rpc",
            Self::Action => "action",
            Self::Input => "input",
            Self::Output => "output",
            Self::Notification => "notification",
        }
    }

    /// Whether the node can hold an instance value.
    pub const fn is_value(self) -> bool {
        matches!(self, Self::Leaf | Self::LeafList)
    }

    /// Whether the node is an operation or notification, never datastore data.
    pub const fn is_operation(self) -> bool {
        matches!(
            self,
            Self::Rpc | Self::Action | Self::Input | Self::Output | Self::Notification
        )
    }

    /// Whether the node is a data node in the schema tree.
    pub const fn is_data(self) -> bool {
        matches!(
            self,
            Self::Container
                | Self::Leaf
                | Self::LeafList
                | Self::List
                | Self::Anydata
                | Self::Anyxml
        )
    }
}

/// Node flags packed into one byte.
pub mod flags {
    /// The node is configuration data.
    pub const CONFIG: u8 = 1 << 0;
    /// The node carries `mandatory true`.
    pub const MANDATORY: u8 = 1 << 1;
    /// The container carries a `presence` statement.
    pub const PRESENCE: u8 = 1 << 2;
    /// The leaf is a list key.
    pub const KEY: u8 = 1 << 3;
    /// A constraint on the node is outside the documented subset.
    pub const UNVERIFIABLE: u8 = 1 << 4;
    /// The node is the target of an unapplied deviation.
    pub const DEVIATION: u8 = 1 << 5;
    /// The node is an operation, not datastore data.
    pub const OPERATION: u8 = 1 << 6;
    /// The node carries at least one `must` or `when` in the subset.
    pub const CONSTRAINED: u8 = 1 << 7;
}

/// A schema node, pinned at 48 bytes by a compile-time assertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    /// Index into the schema name table.
    pub name: u32,
    /// Index into the schema module table.
    pub module: u16,
    /// [`NodeKind`] discriminant.
    pub kind: u8,
    /// [`flags`] bits.
    pub flags: u8,
    /// Parent node, or [`NO_NODE`].
    pub parent: u32,
    /// First child in display order, or [`NO_NODE`].
    pub first_child: u32,
    /// Next sibling in display order, or [`NO_NODE`].
    pub next_sibling: u32,
    /// Type table index for a leaf or leaf-list, or [`NO_TYPE`].
    pub type_id: u32,
    /// First entry in the key index for a list.
    pub first_key: u32,
    /// Source line of the defining statement.
    pub line: u32,
    /// Source column of the defining statement.
    pub column: u16,
    /// Number of key leaves.
    pub key_count: u8,
    /// FNV-1a-64 of the display path.
    pub path_hash: u64,
}

const _: () = assert!(std::mem::size_of::<Node>() == 48);

impl Node {
    /// A node with no links yet.
    pub const fn empty() -> Self {
        Self {
            name: 0,
            module: 0,
            kind: 0,
            flags: 0,
            parent: NO_NODE,
            first_child: NO_NODE,
            next_sibling: NO_NODE,
            type_id: NO_TYPE,
            first_key: NO_NODE,
            line: 0,
            column: 0,
            key_count: 0,
            path_hash: 0,
        }
    }

    /// The kind, or `None` when the discriminant is invalid.
    pub const fn kind(&self) -> Option<NodeKind> {
        NodeKind::from_u8(self.kind)
    }

    /// Whether a flag is set.
    pub const fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
}
