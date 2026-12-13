//! Lossless design-system registry document types and validation.

use crate::TokenCategory;
use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Registry JSON schema version. Enrichment fields are additive under version 1.
pub const REGISTRY_SCHEMA_VERSION: u32 = 1;

/// Errors returned while parsing or validating registry documents.
#[derive(Debug, Error)]
pub enum RegistryError {
    /// JSON could not be deserialized into the registry contract.
    #[error("invalid registry JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
    /// `schema_version` did not match [`REGISTRY_SCHEMA_VERSION`].
    #[error("unsupported registry schema_version {found}; engine supports {supported}")]
    UnsupportedSchemaVersion {
        /// Schema version found in the input document.
        found: u32,
        /// Schema version supported by this crate.
        supported: u32,
    },
    /// The document deserialized but violated registry contract invariants.
    #[error("invalid registry contract at {field}: {message}")]
    ContractViolation {
        /// Dotted field path for the violated contract field.
        field: String,
        /// Human-readable validation message.
        message: String,
    },
}

/// Published design-system registry document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistryDocument {
    /// Registry schema version. Must be [`REGISTRY_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Component entries. May be empty for token-only lookup documents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<RegistryComponent>,
    /// Token entries. May be empty for component-only registries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tokens: Vec<RegistryToken>,
    /// Publisher-supplied export evidence for pinned Swift module versions.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_swift_module_exports"
    )]
    pub swift_module_exports: Option<SwiftModuleExports>,
    /// Unknown root fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Complete export evidence indexed by Swift module name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub struct SwiftModuleExports(pub BTreeMap<String, SwiftModuleExport>);

/// A pinned Swift module's own importable names and whole-module re-exports.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SwiftModuleExport {
    /// All importable names defined by this module.
    pub symbols: Vec<String>,
    /// All modules this module re-exports in full.
    pub reexports: Vec<String>,
    /// Unknown fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn deserialize_present_swift_module_exports<'de, D>(
    deserializer: D,
) -> Result<Option<SwiftModuleExports>, D::Error>
where
    D: Deserializer<'de>,
{
    SwiftModuleExports::deserialize(deserializer).map(Some)
}

impl SwiftModuleExports {
    /// Parses and validates export evidence from a registry JSON field.
    ///
    /// # Errors
    ///
    /// Returns a registry error if the value has an invalid shape or names.
    pub fn from_value(value: &Value) -> Result<Self, RegistryError> {
        let exports = Self::deserialize(value)?;
        exports.validate()?;
        Ok(exports)
    }

    /// Validates module, symbol, and re-export names.
    ///
    /// # Errors
    ///
    /// Returns a contract violation for empty names or duplicates within an array.
    pub fn validate(&self) -> Result<(), RegistryError> {
        for (module, exports) in &self.0 {
            require_non_empty("swift_module_exports module name", module)?;
            for (field, names) in [
                ("symbols", &exports.symbols),
                ("reexports", &exports.reexports),
            ] {
                let mut seen = BTreeSet::new();
                for (index, name) in names.iter().enumerate() {
                    let field = format!("swift_module_exports.{module}.{field}[{index}]");
                    require_non_empty(&field, name)?;
                    if !seen.insert(name) {
                        return Err(RegistryError::ContractViolation {
                            field,
                            message: format!("duplicate name `{name}`"),
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

/// Component entry in a published registry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistryComponent {
    /// Stable component id within the registry.
    pub id: String,
    /// Source symbol used by the language ecosystem.
    pub symbol: String,
    /// Optional package or module identity for resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Exact npm subpaths whose React default export is this component.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_react_default_imports"
    )]
    pub react_default_imports: Vec<String>,
    /// Exact source-facing aliases for the same component.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// Creator-owned metadata for this entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<RegistryMetadata>,
    /// Discovered details for this entry.
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "extracted")]
    pub details: Option<RegistryDetails>,
    /// Unknown entry fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn deserialize_react_default_imports<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Vec::deserialize(deserializer)
        .map_err(|error| serde::de::Error::custom(format!("react_default_imports: {error}")))
}

/// Validates React default import bindings and maps each subpath to its component index.
///
/// Pass each component's declared package and bindings in document order.
///
/// # Errors
///
/// Returns a contract violation for invalid, mismatched, or duplicate bindings.
pub fn react_default_import_owners<'a>(
    components: impl IntoIterator<Item = (Option<&'a str>, &'a [String])>,
) -> Result<BTreeMap<&'a str, usize>, RegistryError> {
    let mut owners = BTreeMap::new();
    for (index, (package, bindings)) in components.into_iter().enumerate() {
        for (binding_index, specifier) in bindings.iter().enumerate() {
            let invalid = |message| RegistryError::ContractViolation {
                field: format!("components[{index}].react_default_imports[{binding_index}]"),
                message,
            };
            let root = react_default_import_package(specifier).ok_or_else(|| {
                invalid(format!(
                    "expected an exact npm subpath specifier, got `{specifier}`"
                ))
            })?;
            if package != Some(root) {
                return Err(invalid(format!("requires component package `{root}`")));
            }
            if let Some(previous) = owners.insert(specifier.as_str(), index) {
                return Err(invalid(format!(
                    "duplicate default import `{specifier}` already declared by components[{previous}]"
                )));
            }
        }
    }
    Ok(owners)
}

fn react_default_import_package(specifier: &str) -> Option<&str> {
    let (first, remainder) = specifier.split_once('/')?;
    let (package, name, subpath) = if let Some(scope) = first.strip_prefix('@') {
        if !is_npm_package_segment(scope) {
            return None;
        }
        let (name, subpath) = remainder.split_once('/')?;
        (&specifier[..first.len() + 1 + name.len()], name, subpath)
    } else {
        (first, first, remainder)
    };
    (is_npm_package_segment(name)
        && subpath.split('/').all(|segment| {
            !matches!(segment, "" | "." | "..")
                && segment.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-')
                })
        }))
    .then_some(package)
}

fn is_npm_package_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with(['.', '_'])
        && segment.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'.' | b'_' | b'~' | b'-')
        })
}

fn deserialize_registry_token_category<'de, D>(deserializer: D) -> Result<TokenCategory, D::Error>
where
    D: Deserializer<'de>,
{
    let category = String::deserialize(deserializer)?;
    match category.as_str() {
        "ratio" | "aspect-ratio" => Ok(TokenCategory::AspectRatio),
        category => TokenCategory::deserialize(category.into_deserializer()),
    }
}

/// Token entry in a published registry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistryToken {
    /// Stable token id within the registry.
    pub id: String,
    /// Exact source-facing token key.
    pub key: String,
    /// Import package or module that owns this token.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_package"
    )]
    pub package: Option<String>,
    /// Token category.
    #[serde(deserialize_with = "deserialize_registry_token_category")]
    pub category: TokenCategory,
    /// Exact source-facing aliases for the same token.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// Optional canonical source-facing value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Stable IDs of concrete variants in the same registry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub css_variants: Vec<String>,
    /// Creator-owned metadata for this entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<RegistryMetadata>,
    /// Discovered details for this entry.
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "extracted")]
    pub details: Option<RegistryDetails>,
    /// Unknown entry fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn deserialize_present_package<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

/// Creator-owned registry entry metadata.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryMetadata {
    /// Human-readable description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Free-form tags for search and organization.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Explicit source associations for this entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<RegistrySourceAssociation>,
    /// Unknown metadata fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Kind of explicit source association on a registry entry.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RegistrySourceKind {
    /// Source declaration for the entry.
    Declaration,
    /// Documentation file associated with the entry.
    Documentation,
    /// Example file associated with the entry.
    Example,
}

/// Explicit creator association between an entry and a repository path.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistrySourceAssociation {
    /// Association kind.
    pub kind: RegistrySourceKind,
    /// Repository-relative path.
    pub path: String,
    /// Optional inclusive start line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// Optional inclusive end line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// Optional language id or language hint for the associated file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Unknown association fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Extraction completeness for generated registry facts.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RegistryExtractionStatus {
    /// All expected extracted fields were observed.
    Complete,
    /// Some extracted fields are present but incomplete.
    Partial,
    /// Extraction was attempted but facts are unavailable.
    Unavailable,
    /// Previously extracted facts may no longer match source.
    Stale,
    /// Extraction was not attempted for this entry.
    NotObserved,
}

/// Source location evidence captured during extraction.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistrySourceEvidence {
    /// Repository-relative path of the observed declaration.
    pub path: String,
    /// Optional inclusive start line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// Optional inclusive end line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// Unknown evidence fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Normalized kind of a public parameter type.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegistryParameterTypeKind {
    /// Boolean parameter.
    Boolean,
    /// String parameter.
    String,
    /// Numeric parameter.
    Number,
    /// Parameter constrained to a set of allowed values.
    Enum,
    /// Callable parameter.
    Function,
    /// Collection parameter.
    Collection,
    /// Structured object parameter.
    Object,
}

/// Generated best-practice guidance for a registry entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryBestPractice {
    /// Human-readable guidance.
    pub description: String,
    /// Unknown guidance fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Parameter fact extracted from a public declaration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryParameter {
    /// Parameter name as written in source.
    pub name: String,
    /// Source type text when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_text: Option<String>,
    /// Import or module package for this parameter's type when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Normalized parameter type kind when it can be classified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_kind: Option<RegistryParameterTypeKind>,
    /// Allowed values for enum parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_values: Vec<String>,
    /// Human-readable parameter documentation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Default expression text when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Requiredness when syntax establishes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    /// Unknown parameter fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Signature facts extracted from a public declaration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistrySignature {
    /// Full source signature text when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_text: Option<String>,
    /// Extracted parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<RegistryParameter>,
    /// Unknown signature fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Deprecation facts extracted or published for an entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryDeprecation {
    /// Human-readable deprecation message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Version or date when deprecation began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// Replacement entry id when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
    /// Unknown deprecation fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Materialized documentation or example attachment content.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryAttachment {
    /// Attachment kind.
    pub kind: RegistrySourceKind,
    /// Repository-relative path of the attachment source.
    pub path: String,
    /// Materialized file contents.
    pub content: String,
    /// Optional language hint for the attachment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Unknown attachment fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Explicit gap for an extracted field that could not be observed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryFieldGap {
    /// Dotted field path that is missing or incomplete.
    pub field: String,
    /// Human-readable reason the field is unavailable.
    pub reason: String,
    /// Unknown gap fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Human-facing details discovered for a registry entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryDetails {
    /// Extraction completeness status.
    pub status: RegistryExtractionStatus,
    /// Source evidence for the declaration when observed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_evidence: Option<RegistrySourceEvidence>,
    /// Extracted documentation text when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// Signature and parameter facts when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<RegistrySignature>,
    /// Deprecation facts when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecation: Option<RegistryDeprecation>,
    /// Materialized attachments for offline lookup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<RegistryAttachment>,
    /// Fields that could not be fully extracted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_gaps: Vec<RegistryFieldGap>,
    /// Generated usage guidance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub best_practices: Vec<RegistryBestPractice>,
    /// Unknown detail fields preserved across round trips.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Deserializes a registry document from JSON and validates the contract.
///
/// # Errors
///
/// Returns [`RegistryError::InvalidJson`] for malformed JSON,  
/// [`RegistryError::UnsupportedSchemaVersion`] for an incompatible schema, or  
/// [`RegistryError::ContractViolation`] when invariants fail.
pub fn registry_from_json(input: &str) -> Result<RegistryDocument, RegistryError> {
    let document: RegistryDocument = serde_json::from_str(input)?;
    document.validate()?;
    Ok(document)
}

/// Serializes a registry document to JSON.
///
/// # Errors
///
/// Returns [`RegistryError::InvalidJson`] when serialization fails.
pub fn registry_to_json(document: &RegistryDocument) -> Result<String, RegistryError> {
    Ok(serde_json::to_string(document)?)
}

impl RegistryDocument {
    /// Validates schema version and entry invariants.
    ///
    /// # Errors
    ///
    /// Returns [`RegistryError::UnsupportedSchemaVersion`] or
    /// [`RegistryError::ContractViolation`] when validation fails.
    pub fn validate(&self) -> Result<(), RegistryError> {
        if self.schema_version != REGISTRY_SCHEMA_VERSION {
            return Err(RegistryError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: REGISTRY_SCHEMA_VERSION,
            });
        }

        react_default_import_owners(self.components.iter().map(|component| {
            (
                component.package.as_deref(),
                component.react_default_imports.as_slice(),
            )
        }))?;

        let mut component_ids = BTreeSet::new();
        for (index, component) in self.components.iter().enumerate() {
            let field = format!("components[{index}]");
            require_non_empty(&format!("{field}.id"), &component.id)?;
            require_non_empty(&format!("{field}.symbol"), &component.symbol)?;
            if let Some(package) = &component.package {
                require_non_empty(&format!("{field}.package"), package)?;
            }
            for (alias_index, alias) in component.aliases.iter().enumerate() {
                require_non_empty(&format!("{field}.aliases[{alias_index}]"), alias)?;
            }
            if !component_ids.insert(component.id.clone()) {
                return Err(RegistryError::ContractViolation {
                    field: format!("{field}.id"),
                    message: format!("duplicate component id `{}`", component.id),
                });
            }
            if let Some(metadata) = &component.metadata {
                validate_metadata(&format!("{field}.metadata"), metadata)?;
            }
            if let Some(details) = &component.details {
                validate_details(&format!("{field}.details"), details)?;
            }
        }

        let mut token_ids = BTreeSet::new();
        for (index, token) in self.tokens.iter().enumerate() {
            let field = format!("tokens[{index}]");
            require_non_empty(&format!("{field}.id"), &token.id)?;
            require_non_empty(&format!("{field}.key"), &token.key)?;
            if let Some(package) = &token.package {
                require_non_empty(&format!("{field}.package"), package)?;
            }
            if let Some(value) = &token.value {
                require_non_empty(&format!("{field}.value"), value)?;
            }
            for (alias_index, alias) in token.aliases.iter().enumerate() {
                require_non_empty(&format!("{field}.aliases[{alias_index}]"), alias)?;
            }
            if !token_ids.insert(token.id.clone()) {
                return Err(RegistryError::ContractViolation {
                    field: format!("{field}.id"),
                    message: format!("duplicate token id `{}`", token.id),
                });
            }
            if let Some(metadata) = &token.metadata {
                validate_metadata(&format!("{field}.metadata"), metadata)?;
            }
            if let Some(details) = &token.details {
                validate_details(&format!("{field}.details"), details)?;
            }
        }

        if let Some(exports) = &self.swift_module_exports {
            exports.validate()?;
        }
        validate_css_variant_links(&self.tokens)
    }
}

/// Returns whether a name is a literal, unescaped CSS custom property.
pub fn is_css_custom_property(name: &str) -> bool {
    name.strip_prefix("--").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix.chars().all(|ch| {
                ch.is_ascii_alphanumeric()
                    || matches!(ch, '_' | '-')
                    || (!ch.is_ascii() && !ch.is_whitespace())
            })
    })
}

/// Extracts the property name from a canonical CSS token key.
pub fn css_custom_property_from_key(key: &str) -> Option<&str> {
    let name = key.strip_prefix("var(")?.strip_suffix(')')?;
    is_css_custom_property(name).then_some(name)
}

/// Validates logical CSS token links after token IDs have been checked for uniqueness.
///
/// # Errors
///
/// Returns a contract violation for an invalid logical token or variant reference.
pub fn validate_css_variant_links(tokens: &[RegistryToken]) -> Result<(), RegistryError> {
    let groups = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| !token.css_variants.is_empty());
    let mut groups = groups.peekable();
    if groups.peek().is_none() {
        return Ok(());
    }
    let by_id: BTreeMap<_, _> = tokens
        .iter()
        .map(|token| (token.id.as_str(), token))
        .collect();
    for (index, token) in groups {
        let invalid = |message| RegistryError::ContractViolation {
            field: format!("tokens[{index}].css_variants"),
            message,
        };
        if css_custom_property_from_key(&token.key).is_none()
            || token.package.is_some()
            || token.value.is_some()
        {
            return Err(invalid(
                "requires an unscoped canonical var(--name) key without a value".to_owned(),
            ));
        }
        let mut seen = BTreeSet::new();
        for id in &token.css_variants {
            if !seen.insert(id) {
                return Err(invalid(format!("duplicate CSS variant ID `{id}`")));
            }
            if *id == token.id {
                return Err(invalid(format!("token `{id}` cannot link to itself")));
            }
            let target = by_id
                .get(id.as_str())
                .ok_or_else(|| invalid(format!("unknown CSS variant ID `{id}`")))?;
            if !target.css_variants.is_empty()
                || target.category != token.category
                || target
                    .value
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
            {
                return Err(invalid(format!(
                    "CSS variant `{id}` must be a concrete token of the same category with a nonblank value"
                )));
            }
        }
    }
    Ok(())
}

fn validate_metadata(field: &str, metadata: &RegistryMetadata) -> Result<(), RegistryError> {
    if let Some(description) = &metadata.description {
        require_non_empty(&format!("{field}.description"), description)?;
    }
    for (index, tag) in metadata.tags.iter().enumerate() {
        require_non_empty(&format!("{field}.tags[{index}]"), tag)?;
    }
    for (index, source) in metadata.sources.iter().enumerate() {
        let source_field = format!("{field}.sources[{index}]");
        require_non_empty(&format!("{source_field}.path"), &source.path)?;
        if let Some(language) = &source.language {
            // Language hints may be free-form (for example `kotlin`).
            require_non_empty(&format!("{source_field}.language"), language)?;
        }
        if let (Some(start), Some(end)) = (source.start_line, source.end_line)
            && start > end
        {
            return Err(RegistryError::ContractViolation {
                field: source_field,
                message: "start_line must be <= end_line".to_owned(),
            });
        }
    }
    Ok(())
}

fn validate_details(field: &str, details: &RegistryDetails) -> Result<(), RegistryError> {
    if let Some(documentation) = &details.documentation {
        require_non_empty(&format!("{field}.documentation"), documentation)?;
    }
    if let Some(evidence) = &details.source_evidence {
        require_non_empty(&format!("{field}.source_evidence.path"), &evidence.path)?;
        if let (Some(start), Some(end)) = (evidence.start_line, evidence.end_line)
            && start > end
        {
            return Err(RegistryError::ContractViolation {
                field: format!("{field}.source_evidence"),
                message: "start_line must be <= end_line".to_owned(),
            });
        }
    }
    if let Some(signature) = &details.signature {
        if let Some(type_text) = &signature.type_text {
            require_non_empty(&format!("{field}.signature.type_text"), type_text)?;
        }
        for (index, parameter) in signature.parameters.iter().enumerate() {
            let parameter_field = format!("{field}.signature.parameters[{index}]");
            require_non_empty(&format!("{parameter_field}.name"), &parameter.name)?;
            if let Some(type_text) = &parameter.type_text {
                require_non_empty(&format!("{parameter_field}.type_text"), type_text)?;
            }
            if let Some(package) = &parameter.package {
                require_non_empty(&format!("{parameter_field}.package"), package)?;
            }
            if let Some(description) = &parameter.description {
                require_non_empty(&format!("{parameter_field}.description"), description)?;
            }
            let mut allowed_values = BTreeSet::new();
            for (value_index, value) in parameter.allowed_values.iter().enumerate() {
                let value_field = format!("{parameter_field}.allowed_values[{value_index}]");
                require_non_empty(&value_field, value)?;
                if !allowed_values.insert(value) {
                    return Err(RegistryError::ContractViolation {
                        field: value_field,
                        message: format!("duplicate allowed value `{value}`"),
                    });
                }
            }
            match parameter.type_kind {
                Some(RegistryParameterTypeKind::Enum) if parameter.allowed_values.is_empty() => {
                    return Err(RegistryError::ContractViolation {
                        field: format!("{parameter_field}.allowed_values"),
                        message: "enum parameters require at least one allowed value".to_owned(),
                    });
                }
                Some(RegistryParameterTypeKind::Enum) => {}
                _ if !parameter.allowed_values.is_empty() => {
                    return Err(RegistryError::ContractViolation {
                        field: format!("{parameter_field}.allowed_values"),
                        message: "allowed values require type_kind `enum`".to_owned(),
                    });
                }
                _ => {}
            }
            if let Some(default) = &parameter.default {
                require_non_empty(&format!("{parameter_field}.default"), default)?;
            }
        }
    }
    if let Some(deprecation) = &details.deprecation {
        if let Some(message) = &deprecation.message {
            require_non_empty(&format!("{field}.deprecation.message"), message)?;
        }
        if let Some(since) = &deprecation.since {
            require_non_empty(&format!("{field}.deprecation.since"), since)?;
        }
        if let Some(replaced_by) = &deprecation.replaced_by {
            require_non_empty(&format!("{field}.deprecation.replaced_by"), replaced_by)?;
        }
    }
    for (index, attachment) in details.attachments.iter().enumerate() {
        let attachment_field = format!("{field}.attachments[{index}]");
        require_non_empty(&format!("{attachment_field}.path"), &attachment.path)?;
        // Content may be empty for intentionally blank examples.
        if let Some(language) = &attachment.language {
            require_non_empty(&format!("{attachment_field}.language"), language)?;
        }
    }
    for (index, gap) in details.field_gaps.iter().enumerate() {
        let gap_field = format!("{field}.field_gaps[{index}]");
        require_non_empty(&format!("{gap_field}.field"), &gap.field)?;
        require_non_empty(&format!("{gap_field}.reason"), &gap.reason)?;
    }
    for (index, best_practice) in details.best_practices.iter().enumerate() {
        require_non_empty(
            &format!("{field}.best_practices[{index}].description"),
            &best_practice.description,
        )?;
    }
    Ok(())
}

fn require_non_empty(field: &str, value: &str) -> Result<(), RegistryError> {
    if value.is_empty() {
        Err(RegistryError::ContractViolation {
            field: field.to_owned(),
            message: "must be a non-empty string".to_owned(),
        })
    } else {
        Ok(())
    }
}
