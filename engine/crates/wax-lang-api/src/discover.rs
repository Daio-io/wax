//! Shared registry discovery types for language packs and the engine.

use serde::{Deserialize, Serialize};
use wax_contract::RegistryDetails;

/// Diagnostic code for a file skipped after its registry discovery budget expired.
///
/// Packs should include the repository-relative path in the diagnostic location.
pub const DISCOVERY_FILE_TIMEOUT: &str = "discovery_file_timeout";

/// Registry details extension listing the React default imports owned by source discovery.
///
/// An empty array records that prior generated imports were cleared.
pub const DISCOVERED_REACT_DEFAULT_IMPORTS: &str = "discovered_react_default_imports";

/// How to handle prior component details when rediscovery finds no declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingDeclarationOutcome {
    /// Set the prior extraction status to stale and preserve its other facts.
    MarkStale,
    /// Preserve the prior details, including their extraction status.
    Retain,
    /// Report an unavailable declaration using the pack's reason.
    Unavailable,
}

/// Decides what to report after the pack has exhausted its declaration lookup.
///
/// Damage anywhere in the scanned sources makes a missing declaration inconclusive
/// evidence of removal, so prior details are preserved. If the prior evidence path
/// is damaged, only the extraction status changes to stale. If there are no prior
/// details, the declaration is reported as unavailable even when sources are damaged.
///
/// `has_damage` indicates whether any source was damaged. `is_damaged_path` checks
/// the prior evidence path against the pack's damaged sources, if a path exists.
#[must_use]
pub fn missing_declaration_outcome(
    prior: Option<&RegistryDetails>,
    has_damage: bool,
    is_damaged_path: impl FnOnce(&str) -> bool,
) -> MissingDeclarationOutcome {
    let Some(prior) = prior.filter(|_| has_damage) else {
        return MissingDeclarationOutcome::Unavailable;
    };

    if prior
        .source_evidence
        .as_ref()
        .is_some_and(|evidence| is_damaged_path(&evidence.path))
    {
        MissingDeclarationOutcome::MarkStale
    } else {
        MissingDeclarationOutcome::Retain
    }
}

/// One design-system component symbol discovered from source, with optional package identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveredRegistrySymbol {
    /// Public component symbol name.
    pub symbol: String,
    /// Design-system package identity when the language pack can infer it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
}

impl DiscoveredRegistrySymbol {
    /// Creates one discovered symbol record.
    #[must_use]
    pub fn new(symbol: impl Into<String>, package: Option<String>) -> Self {
        Self {
            symbol: symbol.into(),
            package,
        }
    }

    /// Returns symbol names in discovery order.
    #[must_use]
    pub fn symbol_names(components: &[Self]) -> Vec<String> {
        components
            .iter()
            .map(|component| component.symbol.clone())
            .collect()
    }

    /// Builds symbol-only records for backward-compatible wire responses.
    #[must_use]
    pub fn from_symbol_names(symbols: &[String]) -> Vec<Self> {
        symbols
            .iter()
            .map(|symbol| Self::new(symbol.clone(), None))
            .collect()
    }
}

/// Returns structured discover components, falling back to symbol-only records.
#[must_use]
pub fn normalize_discovered_components(
    symbols: Vec<String>,
    components: Vec<DiscoveredRegistrySymbol>,
) -> Vec<DiscoveredRegistrySymbol> {
    if components.is_empty() {
        DiscoveredRegistrySymbol::from_symbol_names(&symbols)
    } else {
        components
    }
}

/// Resolves the npm package name for discovery roots by walking upward for `package.json`.
#[must_use]
pub fn npm_package_name_for_roots(
    repo_root: &std::path::Path,
    roots: &[std::path::PathBuf],
) -> Option<String> {
    for root in roots {
        if let Some(name) = npm_package_name_for_path(repo_root, root) {
            return Some(name);
        }
    }

    None
}

/// Resolves the npm package name for one source file or directory by walking upward for `package.json`.
#[must_use]
pub fn npm_package_name_for_path(
    repo_root: &std::path::Path,
    path: &std::path::Path,
) -> Option<String> {
    let mut current = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };

    loop {
        let package_json = current.join("package.json");
        if package_json.is_file()
            && let Ok(contents) = std::fs::read_to_string(&package_json)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&contents)
            && let Some(name) = value.get("name").and_then(serde_json::Value::as_str)
            && !name.is_empty()
        {
            return Some(name.to_owned());
        }

        if current == repo_root {
            break;
        }
        current = current.parent()?;
    }

    None
}

/// Infers a Swift module name from a source file path under `Sources/<Module>/`.
#[must_use]
pub fn swift_module_from_source_path(file_path: &std::path::Path) -> Option<String> {
    let file_parent = file_path.parent()?;
    let mut ancestor = file_parent;
    while let Some(parent) = ancestor.parent() {
        if ancestor.file_name().and_then(|name| name.to_str()) == Some("Sources") {
            return file_parent
                .strip_prefix(ancestor)
                .ok()?
                .components()
                .next()
                .and_then(|component| component.as_os_str().to_str())
                .filter(|module| !module.is_empty())
                .map(str::to_owned);
        }
        ancestor = parent;
    }

    None
}

/// Returns the borrowed suffix after an exact documentation tag.
///
/// The tag must start the line and be followed by whitespace or the end of the line.
/// Any leading whitespace in the suffix is preserved.
pub fn doc_tag_suffix<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
    let suffix = line.strip_prefix(tag)?;
    (suffix.is_empty() || suffix.starts_with(char::is_whitespace)).then_some(suffix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn npm_package_name_is_found_above_discovery_root() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let package_dir = tempdir.path().join("packages/design-system");
        std::fs::create_dir_all(package_dir.join("src")).unwrap();
        std::fs::write(
            package_dir.join("package.json"),
            r#"{"name":"@acme/design-system"}"#,
        )
        .unwrap();

        let name = npm_package_name_for_roots(tempdir.path(), &[package_dir.join("src")]);
        assert_eq!(name.as_deref(), Some("@acme/design-system"));
    }

    #[test]
    fn npm_package_name_is_inferred_from_source_file_path() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let package_dir = tempdir.path().join("packages/design-system");
        std::fs::create_dir_all(package_dir.join("src")).unwrap();
        std::fs::write(
            package_dir.join("package.json"),
            r#"{"name":"@acme/design-system"}"#,
        )
        .unwrap();
        let source_file = package_dir.join("src/Button.tsx");

        let name = npm_package_name_for_path(tempdir.path(), &source_file);
        assert_eq!(name.as_deref(), Some("@acme/design-system"));
    }

    #[test]
    fn swift_module_is_inferred_from_sources_layout() {
        let path = PathBuf::from("design-system/Sources/AcmeDesignSystem/Button.swift");
        assert_eq!(
            swift_module_from_source_path(&path).as_deref(),
            Some("AcmeDesignSystem")
        );
    }

    #[test]
    fn swift_module_is_inferred_for_nested_source_directories() {
        let path = PathBuf::from("design-system/Sources/AcmeDesignSystem/Views/Button.swift");
        assert_eq!(
            swift_module_from_source_path(&path).as_deref(),
            Some("AcmeDesignSystem")
        );
    }
}
