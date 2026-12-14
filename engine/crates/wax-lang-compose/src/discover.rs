//! Compose registry symbol discovery.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use wax_contract::{Diagnostic, DiagnosticSeverity, SourceLocation};
use wax_lang_api::DiscoveredRegistrySymbol;
use wax_lang_api::discover::DISCOVERY_FILE_TIMEOUT;

use crate::kotlin_ast::{
    ParseKotlinFileError, collect_kotlin_files, function_name_from_decl, has_composable_annotation,
    has_preview_annotation, is_non_ui_scaffolding_composable_symbol, new_parser,
    node_has_error_ancestor_within, package_name_from_source, parse_kotlin_file_for_discovery,
    partial_tree_parse_diagnostic, unparseable_file_diagnostic,
};

/// Result of discovering Compose registry symbols from Kotlin source roots.
///
/// Distinct from [`wax_lang_api::DiscoverRegistryResult`] (`document` + diagnostics)
/// returned by rich registry enrichment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverSymbolsResult {
    /// Discovered design-system symbols with optional package identity.
    pub components: Vec<DiscoveredRegistrySymbol>,
    /// Structured diagnostics emitted while discovering symbols.
    pub diagnostics: Vec<Diagnostic>,
}

impl DiscoverSymbolsResult {
    /// Returns discovered symbol names in stable order.
    #[must_use]
    pub fn symbols(&self) -> Vec<String> {
        DiscoveredRegistrySymbol::symbol_names(&self.components)
    }
}

/// Errors produced while discovering Compose registry symbols or enriching
/// registry details from source.
#[derive(Debug)]
pub enum ComposeDiscoverError {
    /// The request contains an invalid language id.
    InvalidLanguageId(String),
    /// A configured discovery root does not exist.
    MissingRoot(PathBuf),
    /// Tree-sitter parser failed to initialize.
    ParserInitFailed(String),
    /// The seed registry document failed contract validation.
    InvalidRegistry(wax_contract::RegistryError),
    /// A filesystem operation failed.
    Io {
        /// Human-readable context.
        context: String,
        /// Underlying I/O error.
        source: std::io::Error,
    },
}

impl std::fmt::Display for ComposeDiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLanguageId(id) => write!(f, "invalid compose language id: {id}"),
            Self::MissingRoot(path) => {
                write!(f, "discovery root does not exist: {}", path.display())
            }
            Self::ParserInitFailed(reason) => write!(f, "parser init failed: {reason}"),
            Self::InvalidRegistry(error) => write!(f, "invalid compose registry: {error}"),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for ComposeDiscoverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidLanguageId(_) | Self::MissingRoot(_) | Self::ParserInitFailed(_) => None,
            Self::InvalidRegistry(error) => Some(error),
            Self::Io { source, .. } => Some(source),
        }
    }
}

/// Successfully parsed Kotlin source file retained for discovery and enrichment.
pub(crate) struct ParsedKotlinSourceFile {
    /// Repository-relative path for diagnostics and source evidence.
    pub relative_path: String,
    /// Package declaration from the source file, when present.
    pub package: Option<String>,
    /// Permissive parse result with recovery passes.
    pub parsed: crate::kotlin_ast::ParsedKotlinFile,
}

/// Discovers likely public top-level Compose component symbols from Kotlin source roots.
///
/// Unparseable files and files that exceed their parse budget are skipped and reported.
/// Recoverable syntax errors still allow symbol extraction from the partial tree.
///
/// # Errors
///
/// Returns [`ComposeDiscoverError::MissingRoot`] for a nonexistent root,
/// [`ComposeDiscoverError::ParserInitFailed`] when tree-sitter cannot initialize,
/// or [`ComposeDiscoverError::Io`] when source discovery or reading fails.
pub fn discover_registry_symbols(
    parse_root: &Path,
    roots: &[PathBuf],
) -> Result<DiscoverSymbolsResult, ComposeDiscoverError> {
    let mut diagnostics = Vec::new();
    let (parsed_files, _) = collect_and_parse_kotlin_sources(parse_root, roots, &mut diagnostics)?;

    let mut components = BTreeMap::<String, Option<String>>::new();
    for file in &parsed_files {
        for pass in file.parsed.passes() {
            collect_symbols(
                pass.tree.root_node(),
                file.parsed.source.as_bytes(),
                file.package.clone(),
                &pass.clean,
                &mut components,
                &mut diagnostics,
            );
        }
    }

    Ok(DiscoverSymbolsResult {
        components: components
            .into_iter()
            .map(|(symbol, package)| DiscoveredRegistrySymbol::new(symbol, package))
            .collect(),
        diagnostics,
    })
}

/// Collects Kotlin sources under `roots`, parses them permissively, and records damaged paths.
///
/// Unparseable and timed-out files contribute to `damaged_paths` and diagnostics. Partial trees are
/// retained so clean ranges can still yield symbols and enrichment facts.
pub(crate) fn collect_and_parse_kotlin_sources(
    parse_root: &Path,
    roots: &[PathBuf],
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(Vec<ParsedKotlinSourceFile>, Vec<String>), ComposeDiscoverError> {
    let mut parser =
        new_parser().map_err(|error| ComposeDiscoverError::ParserInitFailed(error.to_string()))?;

    let mut kotlin_files = Vec::new();
    for root in roots {
        if !root.exists() {
            return Err(ComposeDiscoverError::MissingRoot(root.clone()));
        }
        collect_kotlin_files(root, &mut kotlin_files).map_err(|source| {
            ComposeDiscoverError::Io {
                context: format!("read Kotlin root {}", root.display()),
                source,
            }
        })?;
    }
    kotlin_files.sort();

    let mut parsed_files = Vec::new();
    let mut damaged_paths = Vec::new();
    let fake_deadline = DISCOVERY_DEADLINE.with(|slot| slot.borrow().clone());
    for file_path in kotlin_files {
        let relative_path = repo_relative_path(parse_root, &file_path);
        let expired = fake_deadline
            .as_ref()
            .map(|check| |parsing| check(&relative_path, parsing));
        match parse_kotlin_file_for_discovery(
            &mut parser,
            &file_path,
            expired.as_ref().map(|check| check as &dyn Fn(bool) -> bool),
        ) {
            Ok(parsed) => {
                let package = package_name_from_source(
                    parsed.primary_tree().root_node(),
                    parsed.source.as_bytes(),
                );
                if parsed.is_partial() {
                    // Treat recoverable gaps as damage for enrichment so prior facts become
                    // stale instead of being replaced with generated removals.
                    damaged_paths.push(relative_path.clone());
                    diagnostics.extend(
                        parsed
                            .unresolved_problems
                            .iter()
                            .map(|problem| partial_tree_parse_diagnostic(problem, &relative_path)),
                    );
                }
                parsed_files.push(ParsedKotlinSourceFile {
                    relative_path,
                    package,
                    parsed,
                });
            }
            Err(ParseKotlinFileError::ParseFailed(_)) => {
                damaged_paths.push(relative_path.clone());
                diagnostics.push(unparseable_file_diagnostic(&relative_path));
            }
            Err(ParseKotlinFileError::TimedOut(_)) => {
                damaged_paths.push(relative_path.clone());
                diagnostics.push(Diagnostic {
                    severity: DiagnosticSeverity::Error,
                    code: DISCOVERY_FILE_TIMEOUT.to_owned(),
                    message: format!("Kotlin discovery timed out for {relative_path}"),
                    location: Some(SourceLocation {
                        file: relative_path,
                        line: 1,
                        column: None,
                        root_group: None,
                    }),
                });
            }
            Err(ParseKotlinFileError::Io { context, source }) => {
                return Err(ComposeDiscoverError::Io { context, source });
            }
        }
    }

    Ok((parsed_files, damaged_paths))
}

fn collect_symbols(
    root: tree_sitter::Node<'_>,
    source: &[u8],
    package: Option<String>,
    clean: &[crate::kotlin_recovery::ByteRange],
    components: &mut BTreeMap<String, Option<String>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if let Some(name) = discoverable_component_name(node, source, clean) {
            insert_discovered_symbol(components, diagnostics, name, package.clone());
        }

        for index in (0..node.child_count()).rev() {
            if let Some(child) = node.child(index) {
                stack.push(child);
            }
        }
    }
}

/// Shared predicate for public top-level Compose components eligible for discovery/enrichment.
pub(crate) fn discoverable_component_name(
    node: tree_sitter::Node<'_>,
    source: &[u8],
    clean: &[crate::kotlin_recovery::ByteRange],
) -> Option<String> {
    if node.kind() != "function_declaration"
        || !clean.iter().any(|range| range.contains_node(node))
        || node_has_error_ancestor_within(node, clean)
        || !is_top_level_declaration(node)
        || !has_composable_annotation(node, source)
        || has_preview_annotation(node, source)
        || !is_public(node, source)
    {
        return None;
    }
    let (name, _) = function_name_from_decl(node, source)?;
    if !name.starts_with(|c: char| c.is_ascii_uppercase())
        || is_non_ui_scaffolding_composable_symbol(&name)
    {
        return None;
    }
    Some(name)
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

fn is_top_level_declaration(node: tree_sitter::Node<'_>) -> bool {
    let mut parent = node.parent();
    while let Some(current) = parent {
        match current.kind() {
            "source_file" => return true,
            "class_declaration" | "object_declaration" | "function_declaration" => return false,
            _ => parent = current.parent(),
        }
    }
    false
}

fn is_public(node: tree_sitter::Node<'_>, source: &[u8]) -> bool {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut modifiers_cursor = child.walk();
            for modifier in child.named_children(&mut modifiers_cursor) {
                if modifier.kind() == "visibility_modifier"
                    && let Ok(visibility) = modifier.utf8_text(source)
                    && matches!(visibility, "private" | "internal")
                {
                    return false;
                }
            }
        }
    }
    true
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_discovery_uses_recovery_diagnostics_and_keeps_prior_symbols() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let source_dir = tempdir.path().join("design-system/src/main/kotlin");
        std::fs::create_dir_all(&source_dir).expect("create source dir");
        std::fs::write(
            source_dir.join("Components.kt"),
            "@Composable\nfun PrimaryButton() {}\nfun Broken(\n",
        )
        .expect("write source");

        let result = discover_registry_symbols(tempdir.path(), &[source_dir])
            .expect("discovery should keep symbols from partial files");

        assert_eq!(result.symbols(), vec!["PrimaryButton".to_owned()]);
        let parse_failed = result
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == "parse_failed")
            .expect("parse_failed diagnostic");
        assert_eq!(
            parse_failed.location.as_ref().map(|location| location.line),
            Some(3)
        );
        assert!(
            parse_failed.message.contains("file scanned with gaps"),
            "partial discovery message should explain retained symbol coverage"
        );
    }
}

type FakeDeadline = Rc<dyn Fn(&str, bool) -> bool>;

thread_local! {
    static DISCOVERY_DEADLINE: RefCell<Option<FakeDeadline>> = const { RefCell::new(None) };
}

/// Runs discovery with a scoped fake deadline for integration tests.
///
/// The predicate receives the repository-relative path and whether the check
/// comes from tree-sitter's progress callback.
#[doc(hidden)]
pub fn with_discovery_deadline<T>(
    expired: impl Fn(&str, bool) -> bool + 'static,
    run: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<FakeDeadline>);

    impl Drop for Restore {
        fn drop(&mut self) {
            DISCOVERY_DEADLINE.with(|slot| slot.replace(self.0.take()));
        }
    }

    let _restore = Restore(DISCOVERY_DEADLINE.with(|slot| slot.replace(Some(Rc::new(expired)))));
    run()
}
