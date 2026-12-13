//! SwiftUI language pack implementation.
//!
//! # Examples
//!
//! An empty config runs the pack in scaffold mode without reading repository files:
//!
//! ```
//! use wax_contract::ScanStatus;
//! use wax_lang_api::{ScanConfig, ScanRequest, ScanRequestType, WIRE_API_VERSION};
//! use wax_lang_swift::SwiftLanguage;
//!
//! let request = ScanRequest {
//!     request_type: ScanRequestType::Scan,
//!     api_version: WIRE_API_VERSION,
//!     language_id: "swift".try_into()?,
//!     repo_root: ".".to_owned(),
//!     snapshot_id: "docs-swift".to_owned(),
//!     config: ScanConfig::new(),
//! };
//! let facts = SwiftLanguage::new().scan(&request)?;
//!
//! assert_eq!(facts.status, ScanStatus::Partial);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![deny(missing_docs)]

mod component_detect;
pub mod discover;
mod registry_details;
mod representable;
mod swift_ast;
mod swift_recovery;
mod tree_sitter_scan;

use std::path::Path;
use std::time::Instant;

pub use discover::{DiscoverRegistryResult, SwiftDiscoverError, discover_registry_symbols};
pub use registry_details::discover_registry_details;
use time::OffsetDateTime;
use wax_contract::{
    CountSummary, Diagnostic, DiagnosticSeverity, LanguageId, LanguageMetadata, Metrics,
    SCHEMA_VERSION, ScanFacts, ScanFactsError, ScanStatus,
};
use wax_lang_api::{
    DiscoverRequest, DiscoveredRegistrySymbol, ScanRequest, build_version, parse_extract_millis,
};

/// Parser version bundled through the `tree-sitter-swift` dependency.
pub const TREE_SITTER_SWIFT_GRAMMAR_VERSION: &str = env!("TREE_SITTER_SWIFT_GRAMMAR_VERSION");
use tree_sitter_scan::TreeSitterScanError;
pub use tree_sitter_scan::{SwiftConfigMode, SwiftScanConfig};

const SWIFT_LANGUAGE_ID: &str = "swift";

/// Result of a Swift registry symbol discovery request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverSymbolsResult {
    /// Discovered design-system symbols with optional package identity.
    pub components: Vec<DiscoveredRegistrySymbol>,
    /// Non-fatal diagnostics emitted during discovery.
    pub diagnostics: Vec<Diagnostic>,
}

impl DiscoverSymbolsResult {
    /// Returns discovered symbol names in stable order.
    #[must_use]
    pub fn symbols(&self) -> Vec<String> {
        DiscoveredRegistrySymbol::symbol_names(&self.components)
    }
}

/// Errors returned by [`SwiftLanguage::scan`].
#[derive(Debug)]
pub enum SwiftScanError {
    /// The request contains an invalid language id.
    InvalidLanguageId(String),
    /// Failed to produce contract-valid facts.
    InvalidFacts(ScanFactsError),
    /// Swift scan config was present but invalid.
    InvalidConfig(String),
    /// Tree-sitter parser failed to initialise.
    ParserInitFailed(String),
    /// Configured design-system registry file does not exist.
    RegistryNotFound(String),
    /// Tree-sitter scanner failed before facts could be assembled.
    Scanner(TreeSitterScanError),
}

impl std::fmt::Display for SwiftScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLanguageId(id) => write!(f, "invalid swift language id: {id}"),
            Self::InvalidFacts(err) => write!(f, "swift facts validation failed: {err}"),
            Self::InvalidConfig(reason) => write!(f, "invalid swift scan config: {reason}"),
            Self::ParserInitFailed(reason) => write!(f, "parser init failed: {reason}"),
            Self::RegistryNotFound(reason) => write!(f, "swift registry not found: {reason}"),
            Self::Scanner(err) => write!(f, "swift scan failed: {err}"),
        }
    }
}

impl std::error::Error for SwiftScanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidLanguageId(_)
            | Self::InvalidConfig(_)
            | Self::ParserInitFailed(_)
            | Self::RegistryNotFound(_) => None,
            Self::InvalidFacts(err) => Some(err),
            Self::Scanner(err) => Some(err),
        }
    }
}

/// SwiftUI language extractor.
#[derive(Debug, Default)]
pub struct SwiftLanguage;

impl SwiftLanguage {
    /// Creates a SwiftUI language extractor.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Executes a Swift scan for the provided request.
    ///
    /// # Errors
    ///
    /// Returns [`SwiftScanError::InvalidLanguageId`] for a non-Swift request,
    /// [`SwiftScanError::InvalidConfig`] for invalid settings,
    /// [`SwiftScanError::ParserInitFailed`] when tree-sitter cannot initialize,
    /// [`SwiftScanError::RegistryNotFound`] for a missing registry,
    /// [`SwiftScanError::Scanner`] for scan I/O or parse failures, or
    /// [`SwiftScanError::InvalidFacts`] for contract-invalid output.
    pub fn scan(&self, request: &ScanRequest) -> Result<ScanFacts, SwiftScanError> {
        let swift_language_id = parse_swift_scan_language_id(SWIFT_LANGUAGE_ID)?;

        if request.language_id != swift_language_id {
            return Err(SwiftScanError::InvalidLanguageId(
                request.language_id.to_string(),
            ));
        }

        let mut facts = match tree_sitter_scan::parse_swift_scan_config(&request.config)
            .map_err(map_scan_error)?
        {
            SwiftConfigMode::Scaffold => scaffold_facts(request, &swift_language_id),
            SwiftConfigMode::Configured(scan_config) => {
                let started = Instant::now();
                let repo_root = Path::new(&request.repo_root);
                let result = tree_sitter_scan::scan_repository(repo_root, &scan_config)
                    .map_err(map_scan_error)?;
                let parse_extract_ms =
                    parse_extract_millis(started.elapsed(), result.files_scanned);
                facts_from_scan(request, result, &swift_language_id, parse_extract_ms)
            }
        };
        facts
            .recompute_counts()
            .map_err(SwiftScanError::InvalidFacts)?;
        facts.validate().map_err(SwiftScanError::InvalidFacts)?;
        Ok(facts)
    }

    /// Discovers likely public SwiftUI design-system component symbols.
    ///
    /// # Errors
    ///
    /// Returns [`SwiftDiscoverError::InvalidLanguageId`] for a non-Swift
    /// request, or propagates missing-root, parser-initialization, and I/O
    /// variants from [`discover_registry_symbols`].
    pub fn discover(
        &self,
        request: &DiscoverRequest,
    ) -> Result<DiscoverSymbolsResult, SwiftDiscoverError> {
        let swift_language_id = parse_swift_discover_language_id(SWIFT_LANGUAGE_ID)?;

        if request.language_id != swift_language_id {
            return Err(SwiftDiscoverError::InvalidLanguageId(
                request.language_id.to_string(),
            ));
        }

        let repo_root = Path::new(&request.repo_root);
        let roots = request
            .roots
            .iter()
            .map(|root| repo_root.join(root))
            .collect::<Vec<_>>();
        let result = discover_registry_symbols(repo_root, &roots)?;

        Ok(DiscoverSymbolsResult {
            components: result.components,
            diagnostics: result.diagnostics,
        })
    }
}

fn parse_swift_scan_language_id(language_id: &str) -> Result<LanguageId, SwiftScanError> {
    LanguageId::try_from(language_id)
        .map_err(|_| SwiftScanError::InvalidLanguageId(language_id.to_owned()))
}

fn parse_swift_discover_language_id(language_id: &str) -> Result<LanguageId, SwiftDiscoverError> {
    LanguageId::try_from(language_id)
        .map_err(|_| SwiftDiscoverError::InvalidLanguageId(language_id.to_owned()))
}

fn map_scan_error(err: TreeSitterScanError) -> SwiftScanError {
    match err {
        TreeSitterScanError::ConfigInvalid { reason } => SwiftScanError::InvalidConfig(reason),
        TreeSitterScanError::ParserInitFailed { reason } => {
            SwiftScanError::ParserInitFailed(reason)
        }
        TreeSitterScanError::RegistryNotFound { path, reason } => {
            SwiftScanError::RegistryNotFound(format!(
                "design-system registry not found at {}: {reason}",
                path.display()
            ))
        }
        other => SwiftScanError::Scanner(other),
    }
}

fn facts_from_scan(
    request: &ScanRequest,
    result: tree_sitter_scan::TreeSitterScanResult,
    language_id: &LanguageId,
    parse_extract_ms: u64,
) -> ScanFacts {
    ScanFacts {
        schema_version: SCHEMA_VERSION,
        language: LanguageMetadata {
            id: language_id.clone(),
            version: build_version().to_owned(),
            ecosystem: "swiftui".to_owned(),
            parser_name: "tree-sitter-swift".to_owned(),
            parser_version: TREE_SITTER_SWIFT_GRAMMAR_VERSION.to_owned(),
        },
        snapshot_id: request.snapshot_id.clone(),
        scanned_at: OffsetDateTime::now_utc(),
        status: result.status,
        design_system_components: result.design_system_components,
        local_components: result.local_components,
        usage_sites: result.usage_sites,
        diagnostics: result.diagnostics,
        metrics: Metrics {
            invocation_adoption_ratio: None,
            registry_resolution_ratio: None,
            parse_extract_ms,
            files_scanned: result.files_scanned,
        },
        counts: CountSummary::default(),
        symbol_usage_summary: vec![],
        design_system_tokens: result.design_system_tokens,
        token_sites: result.token_sites,
        hardcoded_style_sites: result.hardcoded_style_sites,
        token_usage_summary: vec![],
    }
}

fn scaffold_facts(request: &ScanRequest, language_id: &LanguageId) -> ScanFacts {
    ScanFacts {
        schema_version: SCHEMA_VERSION,
        language: LanguageMetadata {
            id: language_id.clone(),
            version: build_version().to_owned(),
            ecosystem: "swiftui".to_owned(),
            parser_name: "tree-sitter-swift".to_owned(),
            parser_version: TREE_SITTER_SWIFT_GRAMMAR_VERSION.to_owned(),
        },
        snapshot_id: request.snapshot_id.clone(),
        scanned_at: OffsetDateTime::now_utc(),
        status: ScanStatus::Partial,
        design_system_components: Vec::new(),
        local_components: Vec::new(),
        usage_sites: Vec::new(),
        diagnostics: vec![Diagnostic {
            severity: DiagnosticSeverity::Info,
            code: "swift_scaffold".to_owned(),
            message: "SwiftUI extraction is scaffolded; configure registry and roots to scan."
                .to_owned(),
            location: None,
        }],
        metrics: Metrics {
            invocation_adoption_ratio: None,
            registry_resolution_ratio: None,
            parse_extract_ms: 0,
            files_scanned: 0,
        },
        counts: CountSummary::default(),
        symbol_usage_summary: vec![],
        design_system_tokens: vec![],
        token_sites: vec![],
        hardcoded_style_sites: vec![],
        token_usage_summary: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SwiftDiscoverError, SwiftScanError, parse_swift_discover_language_id,
        parse_swift_scan_language_id,
    };

    #[test]
    fn invalid_hardcoded_language_id_maps_to_typed_scan_error() {
        let invalid_id = "Swift!";

        let error =
            parse_swift_scan_language_id(invalid_id).expect_err("language id should be invalid");

        assert!(
            matches!(error, SwiftScanError::InvalidLanguageId(ref id) if id == invalid_id),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn invalid_hardcoded_language_id_maps_to_typed_discover_error() {
        let invalid_id = "Swift!";

        let error = parse_swift_discover_language_id(invalid_id)
            .expect_err("language id should be invalid");

        assert!(
            matches!(error, SwiftDiscoverError::InvalidLanguageId(ref id) if id == invalid_id),
            "unexpected error: {error}"
        );
    }
}
