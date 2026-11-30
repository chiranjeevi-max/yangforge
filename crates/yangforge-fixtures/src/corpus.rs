//! Corpus discovery, the `corpus.json` index, and the generated stress module.

use crate::expect::Expectation;
use crate::{FixtureError, fnv_hex, read, relative};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use yangforge_core::parse_module_bytes;

/// Format identifier written into `fixtures/corpus.json`.
pub const INDEX_FORMAT: &str = "yangforge.yang-corpus/1";

/// Path of the generated stress module relative to the fixtures root.
pub const STRESS_PATH: &str = "yang/stress/stress-1000.yang";

/// Number of leaves in the generated stress module.
pub const STRESS_LEAVES: usize = 1000;

/// The corpus index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusIndex {
    /// Format identifier.
    pub format: String,
    /// Hand-written cases, valid then invalid, each sorted by file name.
    pub cases: Vec<IndexCase>,
    /// Byte-identical vendored modules.
    pub real: Vec<IndexFile>,
    /// Generated files.
    pub generated: Vec<IndexFile>,
}

/// One hand-written case in the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexCase {
    /// File stem.
    pub name: String,
    /// `valid` or `invalid`.
    pub kind: String,
    /// Module path relative to the fixtures root.
    pub path: String,
    /// Expectation path relative to the fixtures root.
    pub expect: String,
    /// Module byte length.
    pub bytes: u64,
    /// FNV-1a hash of the module bytes.
    pub fnv1a64: String,
    /// FNV-1a hash of the expectation bytes.
    pub expect_fnv1a64: String,
    /// Diagnostic class for an invalid case.
    pub class: Option<String>,
    /// RFC 7950 clause the case exercises.
    pub clause: String,
}

/// One vendored or generated file in the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexFile {
    /// Path relative to the fixtures root.
    pub path: String,
    /// Byte length.
    pub bytes: u64,
    /// FNV-1a hash.
    pub fnv1a64: String,
    /// Parsed module name, when the file is a module.
    pub module: Option<String>,
    /// Newest revision date, when the module declares one.
    pub revision: Option<String>,
}

/// Whether a case must parse or must fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseKind {
    /// The module must parse without an error.
    Valid,
    /// The module must fail with the expected diagnostic.
    Invalid,
}

impl CaseKind {
    /// Directory name and expectation kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Invalid => "invalid",
        }
    }
}

/// One loaded hand-written case.
#[derive(Debug, Clone)]
pub struct Case {
    /// File stem.
    pub name: String,
    /// Valid or invalid.
    pub kind: CaseKind,
    /// Path to the `.yang` file.
    pub path: PathBuf,
    /// Path to the `.expect.json` file.
    pub expect_path: PathBuf,
    /// Module bytes.
    pub bytes: Vec<u8>,
    /// Parsed expectation.
    pub expect: Expectation,
}

/// One loaded vendored module.
#[derive(Debug, Clone)]
pub struct RealModule {
    /// Path to the `.yang` file.
    pub path: PathBuf,
    /// Module bytes.
    pub bytes: Vec<u8>,
    /// Parsed module name.
    pub module: String,
    /// Newest revision date.
    pub revision: Option<String>,
}

/// The loaded corpus and its index.
#[derive(Debug, Clone)]
pub struct Corpus {
    /// Hand-written cases.
    pub cases: Vec<Case>,
    /// Vendored modules.
    pub real: Vec<RealModule>,
    /// Index built from the loaded files.
    pub index: CorpusIndex,
}

impl Corpus {
    /// Loads the corpus under a YANG root (`.../yang`) and builds its index.
    pub fn load(yang_root: &Path) -> Result<Self, FixtureError> {
        let corpus_root = yang_root.join("corpus");
        let mut cases = load_cases(&corpus_root, CaseKind::Valid)?;
        cases.extend(load_cases(&corpus_root, CaseKind::Invalid)?);
        check_orphan_expectations(&corpus_root)?;
        let real = load_real(yang_root)?;
        let index = build_index(yang_root, &cases, &real)?;
        Ok(Self { cases, real, index })
    }

    /// Serialized index with a trailing newline.
    pub fn index_bytes(&self) -> Result<Vec<u8>, FixtureError> {
        index_bytes(&self.index)
    }
}

/// Serializes an index with a trailing newline.
pub fn index_bytes(index: &CorpusIndex) -> Result<Vec<u8>, FixtureError> {
    let mut text = serde_json::to_string_pretty(index).map_err(|source| FixtureError::Json {
        path: "corpus.json".to_string(),
        source,
    })?;
    text.push('\n');
    Ok(text.into_bytes())
}

/// The deterministic stress module.
pub fn stress_bytes() -> Vec<u8> {
    let mut out = String::new();
    out.push_str("module stress-1000 {\n");
    out.push_str("  yang-version 1.1;\n");
    out.push_str("  namespace \"urn:yangforge:stress:1000\";\n");
    out.push_str("  prefix s1000;\n\n");
    out.push_str("  container root {\n");
    for index in 0..STRESS_LEAVES {
        out.push_str(&format!("    leaf n{index:04} {{\n"));
        out.push_str("      type string;\n");
        out.push_str(&format!(
            "      description \"generated leaf {index:04}\";\n"
        ));
        out.push_str("    }\n");
    }
    out.push_str("  }\n}\n");
    out.into_bytes()
}

fn load_cases(corpus_root: &Path, kind: CaseKind) -> Result<Vec<Case>, FixtureError> {
    let dir = corpus_root.join(kind.as_str());
    let paths = yang_files(&dir)?;
    if paths.is_empty() {
        return Err(FixtureError::Invalid(format!(
            "{}: no .yang cases",
            dir.display()
        )));
    }
    let mut cases = Vec::new();
    for path in paths {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                FixtureError::Invalid(format!("{}: file name is not UTF-8", path.display()))
            })?;
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| {
                FixtureError::Invalid(format!("{}: file stem is not UTF-8", path.display()))
            })?;
        let bytes = read(&path)?;
        let expect_path = path.with_extension("expect.json");
        let expect = Expectation::load(&expect_path)?;
        let case_path = format!("{}/{file_name}", kind.as_str());
        expect.validate(&case_path, kind.as_str())?;
        cases.push(Case {
            name: name.to_string(),
            kind,
            path,
            expect_path,
            bytes,
            expect,
        });
    }
    Ok(cases)
}

fn check_orphan_expectations(corpus_root: &Path) -> Result<(), FixtureError> {
    for kind in [CaseKind::Valid, CaseKind::Invalid] {
        let dir = corpus_root.join(kind.as_str());
        let entries = read_dir(&dir)?;
        for path in entries {
            let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(stem) = file_name.strip_suffix(".expect.json") else {
                continue;
            };
            let yang = dir.join(format!("{stem}.yang"));
            if !yang.is_file() {
                return Err(FixtureError::Invalid(format!(
                    "{}: expectation has no matching .yang file",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

fn load_real(yang_root: &Path) -> Result<Vec<RealModule>, FixtureError> {
    let mut modules = Vec::new();
    for directory in ["real", "sonic", "openconfig"] {
        let dir = yang_root.join(directory);
        let paths = yang_files(&dir)?;
        if paths.is_empty() {
            return Err(FixtureError::Invalid(format!(
                "{}: no vendored modules",
                dir.display()
            )));
        }
        for path in paths {
            let bytes = read(&path)?;
            let report = parse_module_bytes(&path.display().to_string(), &bytes);
            let Some(module) = report.module() else {
                let first = report
                    .diagnostics()
                    .first()
                    .map_or_else(|| "no diagnostic".to_string(), ToString::to_string);
                return Err(FixtureError::Invalid(format!(
                    "{}: vendored module does not parse: {first}",
                    path.display()
                )));
            };
            modules.push(RealModule {
                path,
                bytes,
                module: module.name.clone(),
                revision: module
                    .revisions
                    .first()
                    .map(|revision| revision.date.clone()),
            });
        }
    }
    Ok(modules)
}

fn build_index(
    yang_root: &Path,
    cases: &[Case],
    real: &[RealModule],
) -> Result<CorpusIndex, FixtureError> {
    let base = yang_root.parent().unwrap_or(yang_root);
    let mut index_cases = Vec::with_capacity(cases.len());
    for case in cases {
        let expect_bytes = read(&case.expect_path)?;
        index_cases.push(IndexCase {
            name: case.name.clone(),
            kind: case.kind.as_str().to_string(),
            path: relative(base, &case.path),
            expect: relative(base, &case.expect_path),
            bytes: u64::try_from(case.bytes.len()).unwrap_or(u64::MAX),
            fnv1a64: fnv_hex(&case.bytes),
            expect_fnv1a64: fnv_hex(&expect_bytes),
            class: case.expect.class.clone(),
            clause: case.expect.clause.clone(),
        });
    }
    let real_files = real
        .iter()
        .map(|module| IndexFile {
            path: relative(base, &module.path),
            bytes: u64::try_from(module.bytes.len()).unwrap_or(u64::MAX),
            fnv1a64: fnv_hex(&module.bytes),
            module: Some(module.module.clone()),
            revision: module.revision.clone(),
        })
        .collect();
    let stress = stress_bytes();
    let snapshot = crate::snapshots::large();
    let generated = vec![
        IndexFile {
            path: STRESS_PATH.to_string(),
            bytes: u64::try_from(stress.len()).unwrap_or(u64::MAX),
            fnv1a64: fnv_hex(&stress),
            module: Some("stress-1000".to_string()),
            revision: None,
        },
        IndexFile {
            path: "config_db/large-12k.json".to_string(),
            bytes: u64::try_from(snapshot.len()).unwrap_or(u64::MAX),
            fnv1a64: fnv_hex(snapshot.as_bytes()),
            module: None,
            revision: None,
        },
    ];
    Ok(CorpusIndex {
        format: INDEX_FORMAT.to_string(),
        cases: index_cases,
        real: real_files,
        generated,
    })
}

fn yang_files(dir: &Path) -> Result<Vec<PathBuf>, FixtureError> {
    let mut paths = Vec::new();
    for path in read_dir(dir)? {
        if path.extension().and_then(|extension| extension.to_str()) == Some("yang")
            && path.is_file()
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>, FixtureError> {
    let entries = std::fs::read_dir(dir).map_err(|source| FixtureError::Io {
        path: dir.display().to_string(),
        source,
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| FixtureError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        paths.push(entry.path());
    }
    paths.sort();
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::{CorpusIndex, STRESS_LEAVES, stress_bytes};
    use yangforge_core::parse_module_bytes;

    #[test]
    fn the_readme_valid_case_count_matches_the_manifest() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text =
            std::fs::read_to_string(root.join("fixtures/corpus.json")).expect("corpus manifest");
        let index: CorpusIndex = serde_json::from_str(&text).expect("corpus index");
        let valid = index
            .cases
            .iter()
            .filter(|case| case.kind == "valid")
            .count();
        let readme = std::fs::read_to_string(root.join("README.md")).expect("README");
        let sentence = format!("holds {valid} valid modules");
        assert!(
            readme.contains(&sentence),
            "README must say `{sentence}`; the corpus manifest is the source of truth"
        );
    }

    #[test]
    fn the_stress_module_is_valid_and_deterministic() {
        let first = stress_bytes();
        let second = stress_bytes();
        assert_eq!(first, second);
        let report = parse_module_bytes("stress-1000.yang", &first);
        assert!(report.is_ok());
        let Some(module) = report.module() else {
            return;
        };
        let leaves = module
            .walk()
            .filter(|(_, statement)| statement.keyword == yangforge_core::Keyword::Leaf)
            .count();
        assert_eq!(leaves, STRESS_LEAVES);
    }
}
