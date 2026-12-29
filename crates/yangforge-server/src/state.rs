//! Server state: one active schema generation, one datastore generation, the
//! bounded run stores, the simulated clock, and the concurrency pools.

use crate::config::Config;
use crate::error::ApiError;
use crate::runs::RunStore;
use axum::http::StatusCode;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use tokio::sync::{Mutex, Semaphore, broadcast};
use yangforge_core::binding::{BindingSet, builtin};
use yangforge_core::configdb::project_instance;
use yangforge_core::gnmi::{
    Clock, Datastore, SetOutcome, SetRequest, StoreError, StoreValue, Telemetry, TelemetryKind,
    UnresolvedPaths, apply, from_instance,
};
use yangforge_core::{CompileOptions, Compiled, LoadUnit, Plan, ValidationReport, compile};

/// Provenance for one vendored module, parsed from `fixtures/yang/manifest.json`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModuleProvenance {
    /// Publishing organisation.
    pub vendor: String,
    /// Repository and pinned commit or tag.
    pub source: String,
    /// License named by the vendored copy.
    pub license: String,
    /// Repository-relative file path.
    pub file: String,
}

#[derive(Debug, serde::Deserialize)]
struct ModuleManifest {
    format: String,
    modules: BTreeMap<String, ModuleProvenance>,
}

/// One retained schema generation.
#[derive(Debug)]
pub struct Generation {
    /// Monotonic generation number.
    pub id: u64,
    /// Strong ETag derived from the schema digest and counts.
    pub etag: String,
    /// Schema digest.
    pub digest: u64,
    /// Compiled schema and informational diagnostics.
    pub compiled: Arc<Compiled>,
    /// Source units, reused by a compile with no explicit modules.
    pub units: Arc<Vec<LoadUnit>>,
    /// Enabled features.
    pub features: BTreeSet<String>,
}

impl Generation {
    /// Node count.
    pub fn nodes(&self) -> usize {
        self.compiled.schema.nodes.len()
    }

    /// Type count.
    pub fn types(&self) -> usize {
        self.compiled.schema.types.len()
    }

    /// Module count.
    pub fn modules(&self) -> usize {
        self.compiled.schema.modules.len()
    }
}

/// One generation together with the stores rebased to it.
#[derive(Debug, Clone)]
pub struct LiveSnapshot {
    /// The active generation.
    pub generation: Arc<Generation>,
    /// The configuration datastore for that generation.
    pub datastore: Arc<Datastore>,
    /// The state overlay for that generation.
    pub state_store: Arc<Datastore>,
}

/// One retained validation run.
#[derive(Debug)]
pub struct ValidationRun {
    /// Run id.
    pub id: String,
    /// The report.
    pub report: ValidationReport,
    /// Whether the request used strict promotion.
    pub strict: bool,
    /// Schema generation the report was produced against.
    pub generation: u64,
}

/// One retained diff run.
#[derive(Debug)]
pub struct DiffRun {
    /// Plan id.
    pub id: String,
    /// The plan.
    pub plan: Plan,
}

/// One live subscription.
#[derive(Debug)]
pub struct Subscription {
    /// Subscription id.
    pub id: String,
    /// Pinned generation.
    pub generation: Arc<Generation>,
    /// Subscription paths in request order, each with its own schedule and history.
    pub paths: Vec<yangforge_core::gnmi::stream::PathStream>,
    /// Sum of the histories of all requested paths, including overlapping ones.
    pub(crate) history_bytes: usize,
    /// Next sequence number.
    pub seq: u64,
    /// Total events ever produced, for the 1,000,000 bound.
    pub total_events: u64,
    /// The inspector ring: the last 1,024 events.
    pub ring: VecDeque<Arc<yangforge_core::gnmi::Event>>,
    /// The first sequence still in the ring.
    pub history_start_seq: u64,
    /// Events not yet sent to the reader.
    pub channel: VecDeque<Arc<yangforge_core::gnmi::Event>>,
    /// Events dropped by a stalled channel.
    pub dropped: u64,
    /// A typed close, when the stream ended.
    pub closed: Option<StreamClose>,
    /// Whether one SSE reader holds the stream.
    pub reader: std::sync::atomic::AtomicBool,
    /// Tick after which the subscription is expired.
    pub expiry_tick: u64,
    /// Wakes the SSE writer.
    pub notify: broadcast::Sender<()>,
}

/// The process-wide sample rate, in events per simulated second.
pub const STREAM_EVENTS_PER_SECOND: u64 = 2_000;
/// The burst one clock advance may draw from the shared sample budget.
pub const STREAM_EVENT_BURST: u64 = 2_000;

/// The process-wide sample budget.
///
/// Tokens refill at `STREAM_EVENTS_PER_SECOND` per simulated second and are
/// capped at `STREAM_EVENT_BURST`, so a burst cannot queue without a bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamBudget {
    /// Events available to emit.
    pub tokens: u64,
    /// Simulated instant the tokens were last refilled.
    pub at_ns: u64,
}

impl StreamBudget {
    /// A full burst at the clock start.
    pub fn new() -> Self {
        Self {
            tokens: STREAM_EVENT_BURST,
            at_ns: yangforge_core::gnmi::START_NS,
        }
    }

    /// Refills for the simulated interval that ends at `now_ns` and returns
    /// the tokens available for this advance.
    pub fn refill(&mut self, now_ns: u64) -> u64 {
        let elapsed_ms = now_ns.saturating_sub(self.at_ns) / 1_000_000;
        let refill = STREAM_EVENTS_PER_SECOND.saturating_mul(elapsed_ms) / 1_000;
        self.tokens = self.tokens.saturating_add(refill).min(STREAM_EVENT_BURST);
        self.at_ns = now_ns;
        self.tokens
    }
}

impl Default for StreamBudget {
    fn default() -> Self {
        Self::new()
    }
}

/// A typed stream close.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamClose {
    /// `stream_gap`, `stream_overflow`, `stream_rate_limit`,
    /// `stream_event_limit`, `stream_expired`, `stream_consumed`, `incompatible_value_shape`, or
    /// `subscription_too_large`.
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
    /// The exact dropped count or missing range, when applicable.
    pub detail: serde_json::Value,
}

/// The shared server state.
#[derive(Clone)]
pub struct AppState {
    /// The inner state.
    pub inner: Arc<Inner>,
}

/// State shared by every handler.
pub struct Inner {
    /// Runtime configuration.
    pub config: Config,
    /// Wall-clock start, used only by `/api/health`.
    pub started: Instant,
    /// The seven binding manifests.
    pub bindings: Arc<BindingSet>,
    /// Provenance declared by the vendored-module manifest, keyed by module name.
    pub module_manifest: Arc<BTreeMap<String, ModuleProvenance>>,
    /// The active generation and both stores, published as one value.
    snapshot: std::sync::RwLock<LiveSnapshot>,
    /// Telemetry points by canonical path.
    pub telemetry: Arc<BTreeMap<String, Telemetry>>,
    /// The simulated clock.
    pub clock: std::sync::Mutex<Clock>,
    /// Wakes sample subscriptions after a clock advance.
    pub clock_notify: broadcast::Sender<u64>,
    /// Two compile permits.
    pub compile_pool: Arc<Semaphore>,
    /// Shared permits for validation, diff, import and export.
    pub work_pool: Arc<Semaphore>,
    /// The writer shared by Set and schema installs.
    writer: Arc<Mutex<()>>,
    /// Retained validation runs.
    pub validations: std::sync::Mutex<RunStore<Arc<ValidationRun>>>,
    /// Retained diff runs.
    pub diffs: std::sync::Mutex<RunStore<Arc<DiffRun>>>,
    /// Live subscriptions.
    pub subscriptions: std::sync::Mutex<BTreeMap<String, Arc<std::sync::Mutex<Subscription>>>>,
    /// The process-wide sample budget.
    pub stream_budget: std::sync::Mutex<StreamBudget>,
    // Reports, plans and subscriptions share the lifetime of this server instance.
    instance_id: u64,
    resource_seq: AtomicU64,
    /// Generation id source.
    pub generation_seq: AtomicU64,
}

/// A startup failure.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// A file could not be read.
    #[error("I/O error at {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A JSON fixture could not be parsed.
    #[error("fixture {path}: {message}")]
    Fixture {
        /// Fixture path.
        path: String,
        /// Parse or shape failure.
        message: String,
    },
    /// The initial schema did not compile.
    #[error("initial schema did not compile: {0}")]
    Compile(String),
    /// A datastore or state overlay did not project.
    #[error("datastore: {0}")]
    Datastore(String),
    /// The OS could not supply an identifier for this server instance.
    #[error("server instance id: {0}")]
    InstanceId(getrandom::Error),
    /// No schema directory was found.
    #[error("no YANG modules were found; pass --schema <dir>")]
    NoSchema,
}

impl AppState {
    /// Loads the initial generation, datastore, state overlay, and telemetry.
    pub fn load(config: Config) -> Result<Self, ServerError> {
        let bindings = Arc::new(builtin_set()?);
        let module_manifest = Arc::new(load_module_manifest(&config)?);
        let mut schema_dirs = config.schema_dirs.clone();
        if schema_dirs.is_empty() {
            for name in ["yang/sonic", "yang/real"] {
                let candidate = config.fixtures_root.join(name);
                if candidate.is_dir() {
                    schema_dirs.push(candidate);
                }
            }
        }
        let units = load_units_from_dirs(&schema_dirs)?;
        if units.is_empty() {
            return Err(ServerError::NoSchema);
        }
        let generation = Arc::new(
            build_generation(1, units, BTreeSet::new(), &bindings)
                .map_err(|error| ServerError::Compile(error.to_string()))?,
        );
        let mut datastore = Datastore::new();
        if let Some(path) = &config.datastore {
            let bytes = std::fs::read(path).map_err(|source| ServerError::Io {
                path: path.display().to_string(),
                source,
            })?;
            let instance = project_instance("datastore.json", &bytes, &bindings)
                .map_err(|error| ServerError::Datastore(error.to_string()))?;
            datastore = from_instance(&generation.compiled.schema, &bindings, &instance)
                .map_err(|error| ServerError::Datastore(error.to_string()))?;
        }
        let state_store = load_state(&config, &generation)?;
        let telemetry = load_telemetry(&config)?;
        let (clock_notify, _) = broadcast::channel(64);
        let validations_capacity = config.max_retained_runs.unwrap_or(16);
        let diffs_capacity = config.max_retained_runs.unwrap_or(8);
        let inner = Inner {
            config,
            started: Instant::now(),
            bindings,
            module_manifest,
            snapshot: std::sync::RwLock::new(LiveSnapshot {
                generation,
                datastore: Arc::new(datastore),
                state_store: Arc::new(state_store),
            }),
            telemetry: Arc::new(telemetry),
            clock: std::sync::Mutex::new(Clock::new()),
            clock_notify,
            compile_pool: Arc::new(Semaphore::new(2)),
            work_pool: Arc::new(Semaphore::new(4)),
            writer: Arc::new(Mutex::new(())),
            validations: std::sync::Mutex::new(RunStore::new(validations_capacity.max(1))),
            diffs: std::sync::Mutex::new(RunStore::new(diffs_capacity.max(1))),
            subscriptions: std::sync::Mutex::new(BTreeMap::new()),
            stream_budget: std::sync::Mutex::new(StreamBudget::new()),
            instance_id: getrandom::u64().map_err(ServerError::InstanceId)?,
            resource_seq: AtomicU64::new(1),
            generation_seq: AtomicU64::new(2),
        };
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// A stale URL must not select a new resource after a restart.
    pub(crate) fn resource_id(&self, kind: char) -> String {
        let seq = self.inner.resource_seq.fetch_add(1, Ordering::Relaxed);
        format!("{kind}-{seq}-{:016x}", self.inner.instance_id)
    }

    /// Selects the requested run, or the newest run when no id was supplied.
    pub(crate) fn validation_run(&self, id: Option<&str>) -> Result<Arc<ValidationRun>, ApiError> {
        let store = match self.inner.validations.lock() {
            Ok(store) => store,
            Err(poisoned) => poisoned.into_inner(),
        };
        match id {
            Some(id) => store.get(id).cloned().ok_or_else(|| {
                ApiError::not_found(format!("validation run `{id}` is not retained"))
            }),
            None => store.latest().cloned().ok_or_else(|| {
                ApiError::not_found("no validation run is retained; run /api/config/validate")
            }),
        }
    }

    /// The active generation and both stores.
    pub fn snapshot(&self) -> LiveSnapshot {
        match self.inner.snapshot.read() {
            Ok(lock) => lock.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// The active generation.
    pub fn generation(&self) -> Arc<Generation> {
        self.snapshot().generation
    }

    /// The active configuration datastore.
    pub fn datastore(&self) -> Arc<Datastore> {
        self.snapshot().datastore
    }

    /// The state overlay, rebased with the active generation.
    pub fn state_store(&self) -> Arc<Datastore> {
        self.snapshot().state_store
    }

    /// The current simulated instant.
    pub fn now_ns(&self) -> u64 {
        match self.inner.clock.lock() {
            Ok(clock) => clock.now_ns(),
            Err(poisoned) => poisoned.into_inner().now_ns(),
        }
    }

    /// The current tick.
    pub fn tick(&self) -> u64 {
        match self.inner.clock.lock() {
            Ok(clock) => clock.tick(),
            Err(poisoned) => poisoned.into_inner().tick(),
        }
    }

    /// Advances the clock and returns the new instant.
    pub fn advance_clock(&self, ms: u64) -> u64 {
        let now = match self.inner.clock.lock() {
            Ok(mut clock) => clock.advance_ms(ms),
            Err(poisoned) => poisoned.into_inner().advance_ms(ms),
        };
        let _ = self.inner.clock_notify.send(now);
        now
    }

    /// Acquires one compile permit or answers `BUSY`.
    pub fn acquire_compile(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ApiError> {
        Arc::clone(&self.inner.compile_pool)
            .try_acquire_owned()
            .map_err(|_| ApiError::busy("two compiles are already running"))
    }

    /// Acquires one shared work permit or answers `BUSY`.
    pub fn acquire_work(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ApiError> {
        Arc::clone(&self.inner.work_pool)
            .try_acquire_owned()
            .map_err(|_| {
                ApiError::busy("four validation, diff, import or export jobs are already active")
            })
    }

    /// Installs a new generation and rebases both stores as one publication.
    ///
    /// The single-writer lock keeps a concurrent `Set` from swapping a store
    /// built against the previous generation into the new one. Readers see
    /// either the old generation with its stores or the new one with its
    /// stores, never a mixture.
    pub async fn install_generation(
        &self,
        generation: Arc<Generation>,
        unresolved: UnresolvedPaths,
    ) -> Result<(), ApiError> {
        let _writer = self.inner.writer.lock().await;
        let current = self.snapshot();
        let rebase = |store: &Datastore| {
            store
                .rebased(&generation.compiled.schema, unresolved)
                .map_err(|error| {
                    let failure = ApiError::compile(error.to_string());
                    let (class, path) = match error {
                        StoreError::UnresolvedPath(path) => ("unresolved_stored_path", path),
                        StoreError::ValueShape(path) => ("incompatible_value_shape", path),
                        _ => return failure,
                    };
                    failure.with_details(serde_json::json!({"class": class, "path": path}))
                })
        };
        let datastore = rebase(&current.datastore)?;
        let state_store = rebase(&current.state_store)?;
        self.publish(LiveSnapshot {
            generation,
            datastore: Arc::new(datastore),
            state_store: Arc::new(state_store),
        });
        Ok(())
    }

    pub(crate) async fn apply_set(
        &self,
        request: SetRequest,
    ) -> Result<(u64, SetOutcome), ApiError> {
        let writer = Arc::clone(&self.inner.writer)
            .try_lock_owned()
            .map_err(|_| Self::set_busy())?;
        let snapshot = self.snapshot();
        // A dropped HTTP future leaves the blocking job running. The guard
        // travels with that job and the candidate stays unpublished.
        let (mut snapshot, writer, candidate) = tokio::task::spawn_blocking(move || {
            let candidate = apply(
                &snapshot.generation.compiled.schema,
                &snapshot.datastore,
                &request,
            );
            (snapshot, writer, candidate)
        })
        .await
        .map_err(|error| ApiError::internal(format!("Set task failed: {error}")))?;
        let (datastore, outcome) = candidate?;
        let generation = snapshot.generation.id;
        snapshot.datastore = Arc::new(datastore);
        self.publish(snapshot);
        crate::routes::stream::notify_change(self, &outcome.changes);
        drop(writer);
        Ok((generation, outcome))
    }

    fn publish(&self, snapshot: LiveSnapshot) {
        let previous = match self.inner.snapshot.write() {
            Ok(mut lock) => std::mem::replace(&mut *lock, snapshot),
            Err(poisoned) => std::mem::replace(&mut *poisoned.into_inner(), snapshot),
        };
        drop(previous);
    }

    /// Resolves a fixture-relative path and refuses escapes.
    pub fn resolve_allowed_path(&self, text: &str) -> Result<PathBuf, ApiError> {
        let candidate = Path::new(text);
        if candidate
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(ApiError::forbidden("`..` is not allowed in a load path"));
        }
        if text.contains('\0') {
            return Err(ApiError::forbidden("a load path contains a NUL byte"));
        }
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.inner.config.fixtures_root.join(candidate)
        };
        let canonical = std::fs::canonicalize(&joined)
            .map_err(|_| ApiError::not_found(format!("`{text}` does not exist")))?;
        let mut roots = vec![self.inner.config.fixtures_root.clone()];
        roots.extend(self.inner.config.allow_paths.iter().cloned());
        for root in roots {
            if let Ok(root) = std::fs::canonicalize(root)
                && canonical.starts_with(&root)
            {
                return Ok(canonical);
            }
        }
        Err(ApiError::forbidden(
            "the path is outside the fixtures root and the allowed paths",
        ))
    }

    /// Reads a snapshot reference, using blocking I/O off the async reactor.
    pub async fn read_snapshot(
        &self,
        value: crate::json_body::SnapshotValue,
    ) -> Result<String, ApiError> {
        match value {
            crate::json_body::SnapshotValue::Inline(text) => {
                if text.len() > 32 * 1024 * 1024 {
                    return Err(ApiError::limit("inline snapshot exceeds 32 MiB"));
                }
                Ok(text)
            }
            crate::json_body::SnapshotValue::Path(path) => {
                let resolved = self.resolve_allowed_path(&path)?;
                let read = tokio::task::spawn_blocking(move || std::fs::read(&resolved))
                    .await
                    .map_err(|error| {
                        ApiError::internal(format!("snapshot task failed: {error}"))
                    })?;
                let bytes = read.map_err(|error| {
                    ApiError::not_found(format!("snapshot `{path}` could not be read: {error}"))
                })?;
                if bytes.len() > 32 * 1024 * 1024 {
                    return Err(ApiError::limit("snapshot exceeds 32 MiB"));
                }
                String::from_utf8(bytes).map_err(|_| ApiError::invalid("snapshot is not UTF-8"))
            }
        }
    }

    /// Compiles explicit units against the active bindings.
    pub fn compile_generation(
        &self,
        units: Vec<LoadUnit>,
        features: BTreeSet<String>,
    ) -> Result<Arc<Generation>, ApiError> {
        let id = self.inner.generation_seq.fetch_add(1, Ordering::Relaxed);
        build_generation(id, units, features, &self.inner.bindings)
            .map(Arc::new)
            .map_err(|error| {
                ApiError::compile(error.to_string()).with_details(serde_json::json!({
                    "diagnostics": diagnostic_details(&error),
                    "diagnostics_total": error.total,
                    "diagnostics_truncated": error.truncated,
                }))
            })
    }

    /// Uptime in whole seconds.
    pub fn uptime_s(&self) -> u64 {
        self.inner.started.elapsed().as_secs()
    }

    /// Builds a typed `BUSY` error for a contended Set.
    fn set_busy() -> ApiError {
        ApiError::new(
            StatusCode::CONFLICT,
            "BUSY",
            "another Set transaction holds the single writer",
        )
    }
}

fn builtin_set() -> Result<BindingSet, ServerError> {
    BindingSet::new(builtin()).map_err(|error| ServerError::Datastore(error.to_string()))
}

fn build_generation(
    id: u64,
    units: Vec<LoadUnit>,
    features: BTreeSet<String>,
    _bindings: &BindingSet,
) -> Result<Generation, yangforge_core::CompileError> {
    let compiled = compile(
        &units,
        &CompileOptions {
            features: features.clone(),
        },
    )?;
    let digest = compiled.schema.digest;
    let etag = format!(
        "\"{digest:016x}-{}-{}\"",
        compiled.schema.nodes.len(),
        compiled.schema.types.len()
    );
    Ok(Generation {
        id,
        etag,
        digest,
        compiled: Arc::new(compiled),
        units: Arc::new(units),
        features,
    })
}

/// Loads YANG files from directories or single files, sorted by file name.
pub fn load_units_from_dirs(paths: &[PathBuf]) -> Result<Vec<LoadUnit>, ServerError> {
    let mut paths: Vec<PathBuf> = paths.to_vec();
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        if path.is_file() {
            if path
                .extension()
                .is_some_and(|extension| extension == "yang")
            {
                files.push(path);
            }
            continue;
        }
        let entries = std::fs::read_dir(&path).map_err(|source| ServerError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| ServerError::Io {
                path: path.display().to_string(),
                source,
            })?;
            let candidate = entry.path();
            if candidate.is_file()
                && candidate
                    .extension()
                    .is_some_and(|extension| extension == "yang")
            {
                found.push(candidate);
            }
        }
        found.sort();
        files.extend(found);
    }
    if files.len() > yangforge_core::MAX_MODULES_PER_LOAD {
        return Err(ServerError::Compile(format!(
            "{} modules exceed the {}-module limit",
            files.len(),
            yangforge_core::MAX_MODULES_PER_LOAD
        )));
    }
    let mut units = Vec::with_capacity(files.len());
    for file in files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| ServerError::Fixture {
                path: file.display().to_string(),
                message: "file name is not UTF-8".to_string(),
            })?
            .to_string();
        let text = std::fs::read_to_string(&file).map_err(|source| ServerError::Io {
            path: file.display().to_string(),
            source,
        })?;
        units.push(LoadUnit {
            filename: name,
            text,
        });
    }
    Ok(units)
}

fn diagnostic_details(error: &yangforge_core::CompileError) -> Vec<serde_json::Value> {
    error
        .diagnostics
        .iter()
        .map(|diagnostic| {
            serde_json::json!({
                "code": diagnostic.code.as_str(),
                "severity": diagnostic.severity.as_str(),
                "message": diagnostic.message,
                "module": diagnostic.source,
                "line": diagnostic.span.line,
                "column": diagnostic.span.column,
                "offset": diagnostic.span.offset,
                "end_offset": diagnostic.span.end_offset,
            })
        })
        .collect()
}

fn load_state(config: &Config, generation: &Generation) -> Result<Datastore, ServerError> {
    let directory = config.fixtures_root.join("state");
    let mut store = Datastore::new();
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Ok(store);
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ServerError::Io {
            path: directory.display().to_string(),
            source,
        })?;
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    for path in paths {
        let bytes = std::fs::read(&path).map_err(|source| ServerError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| ServerError::Fixture {
                path: path.display().to_string(),
                message: error.to_string(),
            })?;
        let Some(values) = value.get("values").and_then(|values| values.as_object()) else {
            return Err(ServerError::Fixture {
                path: path.display().to_string(),
                message: "state fixture needs a `values` object".to_string(),
            });
        };
        for (key, value) in values {
            let Some(text) = value.as_str() else {
                return Err(ServerError::Fixture {
                    path: path.display().to_string(),
                    message: format!("state value for `{key}` must be a string"),
                });
            };
            store
                .insert_path(
                    &generation.compiled.schema,
                    key,
                    StoreValue::Scalar(text.to_string()),
                    true,
                )
                .map_err(|error| ServerError::Datastore(error.to_string()))?;
        }
    }
    Ok(store)
}

fn load_module_manifest(
    config: &Config,
) -> Result<BTreeMap<String, ModuleProvenance>, ServerError> {
    let path = config.fixtures_root.join("yang/manifest.json");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(source) => {
            return Err(ServerError::Io {
                path: path.display().to_string(),
                source,
            });
        }
    };
    let manifest: ModuleManifest =
        serde_json::from_slice(&bytes).map_err(|error| ServerError::Fixture {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
    if manifest.format != "yangforge.yang-manifest/1" {
        return Err(ServerError::Fixture {
            path: path.display().to_string(),
            message: format!("unknown manifest format `{}`", manifest.format),
        });
    }
    Ok(manifest.modules)
}

fn load_telemetry(config: &Config) -> Result<BTreeMap<String, Telemetry>, ServerError> {
    let directory = config.fixtures_root.join("telemetry");
    let mut telemetry = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Ok(telemetry);
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ServerError::Io {
            path: directory.display().to_string(),
            source,
        })?;
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    for path in paths {
        let bytes = std::fs::read(&path).map_err(|source| ServerError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| ServerError::Fixture {
                path: path.display().to_string(),
                message: error.to_string(),
            })?;
        let point = telemetry_from_json(&value).map_err(|message| ServerError::Fixture {
            path: path.display().to_string(),
            message,
        })?;
        point.validate().map_err(|error| ServerError::Fixture {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
        telemetry.insert(point.path.clone(), point);
    }
    Ok(telemetry)
}

fn telemetry_from_json(value: &serde_json::Value) -> Result<Telemetry, String> {
    let path = value
        .get("path")
        .and_then(|value| value.as_str())
        .ok_or_else(|| "telemetry needs a `path` string".to_string())?;
    let kind = value
        .get("kind")
        .and_then(|value| value.as_str())
        .and_then(TelemetryKind::parse)
        .ok_or_else(|| "telemetry `kind` must be counter or gauge".to_string())?;
    let base = value
        .get("base")
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| "telemetry `base` must be an integer".to_string())?;
    let step = value
        .get("step")
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| "telemetry `step` must be an integer".to_string())?;
    let period = value
        .get("period")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let max = value
        .get("max")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(i64::MAX);
    Ok(Telemetry {
        path: path.to_string(),
        kind,
        base: i128::from(base),
        step: i128::from(step),
        period,
        max: i128::from(max),
    })
}
