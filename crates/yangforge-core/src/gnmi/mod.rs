//! Simulated gNMI: paths, datastore, atomic Set, subscriptions, clock, and
//! closed-form telemetry.
//!
//! This module performs no I/O and reads no wall clock. Path resolution follows
//! `ARCHITECTURE.md` section 8: an origin is a module name, keys canonicalise in
//! sorted order, and a list addressed without keys is a prefix expansion only
//! in Get and Subscribe.

pub mod clock;
pub mod path;
pub mod set;
mod set_validate;
pub mod store;
pub mod stream;
pub mod subscribe;
pub mod telemetry;
pub mod value;

pub use clock::{Clock, START_NS, TICK_NS, due_ordinal};
pub use path::{
    GnmiPath, KeyValue, MAX_SUBSCRIPTION_PATHS, PathElem, PathError, ResolveError, ResolvedElem,
    ResolvedPath, escape_key_value, key_map, nearest, parse_path, pointer_of, resolve,
};
pub use set::{
    Change, SetError, SetOutcome, SetRequest, SetUpdate, SetValue, apply, apply_in_place,
};
pub use store::{
    Datastore, Entry, GetError, Notification, ReadType, StoreError, UnresolvedPaths, Update,
    from_instance, get, resolved_canonical,
};
pub use subscribe::{
    Encoding, Event, EventValue, Mode, PathSubscription, SubscribeError, SubscribeRequest,
    ValidatedPath, ValidatedRequest, validate_request,
};
pub use telemetry::{Telemetry, TelemetryError, TelemetryKind};
pub use value::{Rendered, StoreValue, render_scalar, render_store_value};
