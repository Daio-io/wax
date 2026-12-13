//! SwiftUI registry symbol discovery.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use wax_contract::{Diagnostic, DiagnosticSeverity};
use wax_lang_api::{DiscoveredRegistrySymbol, swift_module_from_source_path};

use crate::representable::RepresentableIndex;
use crate::swift_ast::{
    ParseSwiftFileError, ParsedSwiftFile, collect_swift_files, new_parser,
    parse_swift_file_permissive, unparseable_file_diagnostic,
};

/// Result of discovering SwiftUI registry symbols from source roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverRegistryResult {
    /// Discovered design-system symbols with optional package identity.
    pub components: Vec<DiscoveredRegistrySymbol>,
    /// Structured diagnostics emitted while discovering symbols.
    pub diagnostics: Vec<Diagnostic>,
}

impl DiscoverRegistryResult {
    /// Returns discovered symbol names in stable order.
    #[must_use]
    pub fn symbols(&self) -> Vec<String> {
        DiscoveredRegistrySymbol::symbol_names(&self.components)
    }
}

/// Errors produced while discovering SwiftUI registry symbols.
#[derive(Debug)]
pub enum SwiftDiscoverError {
    /// The request contains an invalid language id.
    InvalidLanguageId(String),
    /// A configured discovery root does not exist.
    MissingRoot(PathBuf),
    /// Tree-sitter parser failed to initialize.
    ParserInitFailed(String),
    /// The input or enriched registry violates the shared registry contract.
    InvalidRegistry(wax_contract::RegistryError),
    /// A filesystem operation failed.
    Io {
        /// Human-readable context.
        context: String,
        /// Underlying I/O error.
        source: std::io::Error,
    },
}

impl std::fmt::Display for SwiftDiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLanguageId(id) => write!(f, "invalid swift language id: {id}"),
            Self::MissingRoot(path) => {
                write!(f, "discovery root does not exist: {}", path.display())
            }
            Self::ParserInitFailed(reason) => write!(f, "parser init failed: {reason}"),
            Self::InvalidRegistry(error) => write!(f, "invalid Swift registry: {error}"),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for SwiftDiscoverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidLanguageId(_) | Self::MissingRoot(_) | Self::ParserInitFailed(_) => None,
            Self::InvalidRegistry(error) => Some(error),
            Self::Io { source, .. } => Some(source),
        }
    }
}

/// Discovers likely public top-level SwiftUI component symbols from source roots.
///
/// Files that tree-sitter cannot parse at all are skipped and reported as diagnostics.
/// Recoverable syntax errors still allow symbol extraction from the partial tree.
///
/// # Errors
///
/// Returns [`SwiftDiscoverError::MissingRoot`] for a nonexistent root,
/// [`SwiftDiscoverError::ParserInitFailed`] when tree-sitter cannot initialize,
/// or [`SwiftDiscoverError::Io`] when source discovery or reading fails.
pub fn discover_registry_symbols(
    parse_root: &Path,
    roots: &[PathBuf],
) -> Result<DiscoverRegistryResult, SwiftDiscoverError> {
    let DiscoverySources {
        files,
        diagnostics: file_diagnostics,
        ..
    } = load_discovery_sources(roots, |file| repo_relative_path(parse_root, file))?;
    let representables = RepresentableIndex::new(&files);
    let mut components = BTreeMap::<String, Option<String>>::new();
    let mut package_diagnostics = Vec::<(String, Diagnostic)>::new();
    for file in &files {
        for component in representables.components(file) {
            let mut emitted = Vec::new();
            insert_discovered_symbol(
                &mut components,
                &mut emitted,
                component.symbol,
                file.module.clone(),
            );
            package_diagnostics.extend(
                emitted
                    .into_iter()
                    .map(|diagnostic| (file.path.clone(), diagnostic)),
            );
        }
    }
    let mut unlocated = Vec::new();
    let mut ordered = file_diagnostics
        .into_iter()
        .filter_map(|diagnostic| {
            let Some(path) = diagnostic
                .location
                .as_ref()
                .map(|location| location.file.clone())
            else {
                unlocated.push(diagnostic);
                return None;
            };
            Some((path, 0_u8, diagnostic))
        })
        .chain(
            package_diagnostics
                .into_iter()
                .map(|(path, diagnostic)| (path, 1_u8, diagnostic)),
        )
        .collect::<Vec<_>>();
    ordered.sort_by(|left, right| (&left.0, left.1).cmp(&(&right.0, right.1)));
    let mut diagnostics = ordered
        .into_iter()
        .map(|(_, _, diagnostic)| diagnostic)
        .collect::<Vec<_>>();
    diagnostics.extend(unlocated);

    Ok(DiscoverRegistryResult {
        components: components
            .into_iter()
            .map(|(symbol, package)| DiscoveredRegistrySymbol::new(symbol, package))
            .collect(),
        diagnostics,
    })
}

pub(crate) struct DiscoverySource {
    pub(crate) parsed: ParsedSwiftFile,
    pub(crate) path: String,
    pub(crate) module: Option<String>,
    pub(crate) damaged: bool,
    pub(crate) module_root: PathBuf,
}

pub(crate) struct DiscoverySources {
    pub(crate) files: Vec<DiscoverySource>,
    pub(crate) damaged_paths: Vec<String>,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

pub(crate) fn load_discovery_sources(
    roots: &[PathBuf],
    relative_path: impl Fn(&Path) -> String,
) -> Result<DiscoverySources, SwiftDiscoverError> {
    let mut files = Vec::new();
    for root in roots {
        if !root.exists() {
            return Err(SwiftDiscoverError::MissingRoot(root.clone()));
        }
        collect_swift_files(root, &mut files).map_err(|source| SwiftDiscoverError::Io {
            context: format!("read Swift root {}", root.display()),
            source,
        })?;
    }
    files.sort();
    files.dedup();

    let mut parser =
        new_parser().map_err(|error| SwiftDiscoverError::ParserInitFailed(error.to_string()))?;
    let mut sources = Vec::new();
    let mut damaged_paths = Vec::new();
    let mut diagnostics = Vec::new();
    for file in files {
        let path = relative_path(&file);
        match parse_swift_file_permissive(&mut parser, &file) {
            Ok(parsed) => {
                let gap = parsed.parse_gap(&path);
                let damaged = gap.is_some();
                if let Some(diagnostic) = gap {
                    damaged_paths.push(path.clone());
                    diagnostics.push(diagnostic);
                }
                let module = swift_module_from_source_path(&file);
                let parent = file.parent().unwrap_or(&file);
                // Without a known module, only siblings can share declaration evidence.
                let module_root = parent
                    .ancestors()
                    .find(|ancestor| {
                        module.is_some()
                            && ancestor.parent().and_then(Path::file_name)
                                == Some("Sources".as_ref())
                    })
                    .unwrap_or(parent)
                    .to_path_buf();
                sources.push(DiscoverySource {
                    parsed,
                    path,
                    module,
                    damaged,
                    module_root,
                });
            }
            Err(ParseSwiftFileError::ParseFailed(_)) => {
                diagnostics.push(unparseable_file_diagnostic(&path));
                damaged_paths.push(path);
            }
            Err(ParseSwiftFileError::Io { context, source }) => {
                return Err(SwiftDiscoverError::Io { context, source });
            }
        }
    }
    Ok(DiscoverySources {
        files: sources,
        damaged_paths,
        diagnostics,
    })
}

fn insert_discovered_symbol(
    components: &mut BTreeMap<String, Option<String>>,
    diagnostics: &mut Vec<Diagnostic>,
    symbol: String,
    package: Option<String>,
) {
    if let Some(existing) = components.get(&symbol) {
        if existing.as_ref() != package.as_ref() && existing.is_some() && package.is_some() {
            diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "discover_package_conflict".to_owned(),
                message: format!(
                    "symbol '{symbol}' was discovered in multiple packages; omitting package metadata"
                ),
                location: None,
            });
            components.insert(symbol, None);
        }
        return;
    }

    components.insert(symbol, package);
}

fn repo_relative_path(parse_root: &Path, file_path: &Path) -> String {
    file_path
        .strip_prefix(parse_root)
        .map(|relative| relative.to_string_lossy().replace("\\", "/"))
        .unwrap_or_else(|_| {
            file_path
                .file_name()
                .map(|name| name.to_string_lossy().replace("\\", "/"))
                .unwrap_or_else(|| file_path.to_string_lossy().replace("\\", "/"))
        })
}
