//! React registry symbol loading and resolver index.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use wax_contract::{DesignSystemToken, css_custom_property_from_key, react_default_import_owners};
use wax_lang_api::{
    RegistryComponentIndex, RegistryTokenIndex, TokenMatch, registry_token_index,
    scan_registry_components,
};

const REGISTRY_SCHEMA_VERSION: u64 = 1;

/// React registry resolver index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactRegistryIndex {
    /// Package-aware design-system component lookup.
    pub components: RegistryComponentIndex,
    /// Design-system tokens loaded from the registry.
    pub design_system_tokens: Vec<DesignSystemToken>,
    /// Exact key/alias lookup index for token references.
    pub token_index: RegistryTokenIndex,
    pub(crate) default_imports: BTreeMap<String, String>,
    pub(crate) css_tokens: BTreeMap<String, TokenMatch>,
}

/// Kind of registry load failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryErrorKind {
    /// Configured registry file does not exist.
    NotFound,
    /// Registry exists but is malformed or incompatible with React scanning.
    Invalid,
}

/// Errors while loading the React registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError {
    kind: RegistryErrorKind,
    reason: String,
}

impl RegistryError {
    fn not_found(reason: impl Into<String>) -> Self {
        Self {
            kind: RegistryErrorKind::NotFound,
            reason: reason.into(),
        }
    }

    fn invalid(reason: impl Into<String>) -> Self {
        Self {
            kind: RegistryErrorKind::Invalid,
            reason: reason.into(),
        }
    }

    /// Returns the registry failure category.
    #[must_use]
    pub fn kind(&self) -> RegistryErrorKind {
        self.kind
    }

    /// Returns the human-readable registry load failure.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for RegistryError {}

/// Loads registry symbols and aliases into a React resolver index.
///
/// # Errors
///
/// Returns [`RegistryError`] with [`RegistryErrorKind::NotFound`] when the file
/// is absent, or [`RegistryErrorKind::Invalid`] when JSON, schema, component,
/// alias, package, or token definitions are invalid or ambiguous.
pub fn load_react_registry(path: &Path) -> Result<ReactRegistryIndex, RegistryError> {
    let raw = fs::read_to_string(path).map_err(|err| registry_read_error(path, err))?;
    let value: serde_json::Value = serde_json::from_str(&raw).map_err(|err| {
        RegistryError::invalid(format!(
            "registry JSON is invalid at {}: {err}",
            path.display()
        ))
    })?;
    validate_schema_version(&value, path)?;
    let token_index =
        registry_token_index(&value).map_err(|err| RegistryError::invalid(err.to_string()))?;
    let components = scan_registry_components(&value, !token_index.tokens.is_empty())
        .map_err(|err| RegistryError::invalid(err.to_string()))?;
    let default_imports = index_default_imports(components)?;
    let components = RegistryComponentIndex::from_components(components)
        .map_err(|err| RegistryError::invalid(err.to_string()))?;
    let css_tokens = token_index
        .tokens
        .iter()
        .filter_map(|token| {
            let name = css_custom_property_from_key(&token.key)?;
            let matched = token_index.matches.get(&token.key)?;
            (matched.token_id == token.id).then(|| (name.to_owned(), matched.clone()))
        })
        .collect();
    Ok(ReactRegistryIndex {
        css_tokens,
        default_imports,
        components,
        design_system_tokens: token_index.tokens.clone(),
        token_index,
    })
}

fn index_default_imports(
    components: &[serde_json::Value],
) -> Result<BTreeMap<String, String>, RegistryError> {
    let bindings: Vec<Vec<String>> = components
        .iter()
        .enumerate()
        .map(|(index, component)| {
            component.get("react_default_imports").map_or_else(
                || Ok(Vec::new()),
                |value| {
                    serde_json::from_value(value.clone()).map_err(|error| {
                        RegistryError::invalid(format!(
                            "components[{index}].react_default_imports: {error}"
                        ))
                    })
                },
            )
        })
        .collect::<Result<_, _>>()?;
    let owners = react_default_import_owners(
        components
            .iter()
            .zip(&bindings)
            .map(|(component, bindings)| (component["package"].as_str(), bindings.as_slice())),
    )
    .map_err(|error| RegistryError::invalid(error.to_string()))?;
    // The component index validates each symbol before scan extraction.
    Ok(owners
        .into_iter()
        .filter_map(|(specifier, index)| {
            Some((
                specifier.to_owned(),
                components[index]["symbol"].as_str()?.to_owned(),
            ))
        })
        .collect())
}

fn registry_read_error(path: &Path, err: io::Error) -> RegistryError {
    if err.kind() == io::ErrorKind::NotFound {
        RegistryError::not_found(format!(
            "design-system registry not found at {}: {err}",
            path.display()
        ))
    } else {
        RegistryError::invalid(format!(
            "failed to read design-system registry {}: {err}",
            path.display()
        ))
    }
}

fn validate_schema_version(value: &serde_json::Value, path: &Path) -> Result<(), RegistryError> {
    let Some(schema_version) = value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    else {
        return Err(RegistryError::invalid(format!(
            "registry JSON at {} must contain schema_version {}",
            path.display(),
            REGISTRY_SCHEMA_VERSION
        )));
    };
    if schema_version != REGISTRY_SCHEMA_VERSION {
        return Err(RegistryError::invalid(format!(
            "registry JSON at {} has unsupported schema_version {schema_version}; expected {}",
            path.display(),
            REGISTRY_SCHEMA_VERSION
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct RegistryFixture {
        file: tempfile::NamedTempFile,
    }

    impl RegistryFixture {
        fn write(contents: &str) -> Self {
            let mut file =
                tempfile::NamedTempFile::new().expect("registry fixture should be created");
            file.write_all(contents.as_bytes())
                .expect("registry fixture should be written");
            Self { file }
        }

        fn path(&self) -> &Path {
            self.file.path()
        }
    }

    #[test]
    fn registry_loads_symbols_when_targets_are_omitted() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":1,"components":[{"id":"ds.btn","symbol":"Button"}]}"#,
        );

        let index = load_react_registry(fixture.path()).expect("registry should load");
        assert_eq!(index.components.components().len(), 1);
        assert_eq!(index.components.components()[0].symbol, "Button");
        assert_eq!(
            index
                .components
                .resolve("Button", None)
                .and_then(|(_, target)| target)
                .map(|target| target.registry_symbol.as_str()),
            Some("Button")
        );
    }

    #[test]
    fn registry_loads_symbols_when_targets_are_null() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":1,"components":[{"id":"ds.btn","symbol":"Button","targets":null}]}"#,
        );

        let index = load_react_registry(fixture.path()).expect("registry should load");
        assert_eq!(index.components.components().len(), 1);
        assert_eq!(index.components.components()[0].symbol, "Button");
    }

    #[test]
    fn registry_loads_symbols_when_targets_include_react() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":1,"components":[{"id":"ds.btn","symbol":"Button","targets":["react"]}]}"#,
        );

        let index = load_react_registry(fixture.path()).expect("registry should load");
        assert_eq!(index.components.components().len(), 1);
        assert_eq!(index.components.components()[0].symbol, "Button");
    }

    #[test]
    fn registry_ignores_legacy_targets_field() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":1,"components":[{"id":"ds.btn","symbol":"Button","targets":["compose"]}]}"#,
        );

        let index = load_react_registry(fixture.path()).expect("registry should load");
        assert_eq!(index.components.components().len(), 1);
        assert_eq!(index.components.components()[0].symbol, "Button");
    }

    #[test]
    fn registry_builds_alias_maps_for_react_components() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":1,"components":[{"id":"ds.btn","symbol":"Button","aliases":["PrimaryButton"],"targets":["react","compose"]}]}"#,
        );

        let index = load_react_registry(fixture.path()).expect("registry should load");
        assert_eq!(
            index
                .components
                .resolve("PrimaryButton", None)
                .and_then(|(_, target)| target)
                .map(|target| target.registry_symbol.as_str()),
            Some("Button")
        );
    }

    #[test]
    fn registry_rejects_missing_components_array() {
        let fixture = RegistryFixture::write(r#"{"schema_version":1}"#);

        let err = load_react_registry(fixture.path()).expect_err("missing components should fail");
        assert_eq!(err.kind(), RegistryErrorKind::Invalid);
        assert!(err.reason().contains("components array"));
    }

    #[test]
    fn registry_rejects_non_string_symbol() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":1,"components":[{"id":"ds.btn","symbol":42}]}"#,
        );

        let err = load_react_registry(fixture.path()).expect_err("non-string symbol should fail");
        assert_eq!(err.kind(), RegistryErrorKind::Invalid);
        assert!(err.reason().contains("missing symbol"));
    }

    #[test]
    fn registry_rejects_malformed_json() {
        let fixture = RegistryFixture::write("{not-json");

        let err = load_react_registry(fixture.path()).expect_err("malformed JSON should fail");
        assert_eq!(err.kind(), RegistryErrorKind::Invalid);
        assert!(err.reason().contains("registry JSON is invalid"));
    }

    #[test]
    fn registry_rejects_missing_file() {
        let path = std::path::Path::new("/tmp/wax-react-missing-registry.json");

        let err = load_react_registry(path).expect_err("missing registry file should fail");
        assert_eq!(err.kind(), RegistryErrorKind::NotFound);
        assert!(err.reason().contains("design-system registry not found"));
    }

    #[test]
    fn registry_rejects_missing_schema_version() {
        let fixture = RegistryFixture::write(
            r#"{"components":[{"id":"ds.btn","symbol":"Button","targets":["react"]}]}"#,
        );

        let err =
            load_react_registry(fixture.path()).expect_err("missing schema_version should fail");
        assert_eq!(err.kind(), RegistryErrorKind::Invalid);
        assert!(err.reason().contains("schema_version"));
    }

    #[test]
    fn registry_rejects_unsupported_schema_version() {
        let fixture = RegistryFixture::write(
            r#"{"schema_version":2,"components":[{"id":"ds.btn","symbol":"Button","targets":["react"]}]}"#,
        );

        let err = load_react_registry(fixture.path())
            .expect_err("unsupported schema_version should fail");
        assert_eq!(err.kind(), RegistryErrorKind::Invalid);
        assert!(err.reason().contains("unsupported schema_version 2"));
    }
}
