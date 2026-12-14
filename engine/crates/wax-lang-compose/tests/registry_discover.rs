use std::path::PathBuf;
use std::{fs, io};

use wax_contract::{DiagnosticSeverity, RegistryDocument};
use wax_lang_api::{
    DiscoverRegistryRequest, DiscoverRequest, DiscoverRequestType, WIRE_API_VERSION,
};
use wax_lang_compose::discover::discover_registry_symbols;
use wax_lang_compose::{ComposeDiscoverError, ComposeLanguage, discover_registry_details};

#[path = "support/large_clean_kotlin.rs"]
mod large_clean_kotlin;

fn fixture_parse_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/discover")
}

fn fixture_root() -> PathBuf {
    fixture_parse_root().join("design-system/src/main/kotlin")
}

#[test]
fn discover_registry_details_returns_typed_error_for_invalid_registry() {
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: fixture_parse_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/src/main/kotlin".to_owned()],
        registry: serde_json::from_value(serde_json::json!({"schema_version": 2})).unwrap(),
    };

    let error = discover_registry_details(&request).expect_err("registry should be rejected");

    assert!(matches!(error, ComposeDiscoverError::InvalidRegistry(_)));
}

#[test]
fn discover_registry_details_extracts_direct_component_api_facts() {
    let repo_root = fixture_parse_root();
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "compose.rich-button",
            "symbol": "RichButton",
            "package": "com.example.ds"
        }]
    }))
    .expect("registry fixture should deserialize");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: repo_root.to_string_lossy().into_owned(),
        roots: vec!["design-system/src/main/kotlin".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("matching component should be enriched");

    assert_eq!(
        serde_json::to_value(details).unwrap(),
        serde_json::json!({
            "status": "complete",
            "source_evidence": {
                "path": "design-system/src/main/kotlin/Rich.kt",
                "start_line": 23,
                "end_line": 31
            },
            "documentation": "A button used for important actions.",
            "signature": {
                "type_text": "fun RichButton(\n    text: String,\n    enabled: Boolean = true,\n    onClick: () -> Unit,\n    style: Style = Style.strong,\n)",
                "parameters": [
                    {
                        "name": "text",
                        "type_text": "String",
                        "type_kind": "string",
                        "description": "Visible button label.",
                        "required": true
                    },
                    {
                        "name": "enabled",
                        "type_text": "Boolean",
                        "type_kind": "boolean",
                        "description": "Whether the button accepts input.",
                        "default": "true",
                        "required": false
                    },
                    {
                        "name": "onClick",
                        "type_text": "() -> Unit",
                        "type_kind": "function",
                        "description": "Invoked when the button is pressed.",
                        "required": true
                    },
                    {
                        "name": "style",
                        "type_text": "Style",
                        "type_kind": "enum",
                        "allowed_values": ["strong", "quiet"],
                        "description": "Visual emphasis.",
                        "default": "Style.strong",
                        "required": false
                    }
                ]
            },
            "deprecation": {
                "message": "Prefer ActionButton instead."
            },
            "attachments": [{
                "kind": "example",
                "path": "design-system/src/main/kotlin/Rich.kt",
                "content": "RichButton(text = \"Go\") {}",
                "language": "kotlin"
            }],
            "best_practices": [
                {"description": "Prefer touch-first controls."},
                {"description": "Keep labels concise."}
            ]
        })
    );
}

#[test]
fn discover_registry_details_extracts_kdoc_before_opt_in_annotation() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("SeekBar.kt"),
        r#"package com.example

import androidx.compose.runtime.Composable

/**
 * A SeekBar component that allows users to select a value.
 */
@OptIn(ExperimentalWildApi::class)
@Composable
fun SeekBar() {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "seek-bar", "symbol": "SeekBar", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("matching component should be enriched");

    assert_eq!(
        details.documentation.as_deref(),
        Some("A SeekBar component that allows users to select a value.")
    );
    Ok(())
}

#[test]
fn discover_registry_details_extracts_kdoc_before_opt_in_on_overloads() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("DialogRepro.kt"),
        r#"package com.example
import androidx.compose.runtime.Composable

/**
 * Primary overload docs.
 */
@OptIn(ExperimentalWildApi::class)
@Composable
fun DialogRepro(onDismissRequest: () -> Unit, content: @Composable () -> Unit) {}

/**
 * Secondary overload docs.
 */
@Composable
fun DialogRepro(title: String, onDismissRequest: () -> Unit) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "dialog-repro", "symbol": "DialogRepro", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("matching component should be enriched");

    assert_eq!(
        details.documentation.as_deref(),
        Some("Primary overload docs.")
    );
    let start_line = details
        .source_evidence
        .as_ref()
        .and_then(|evidence| evidence.start_line)
        .expect("source evidence start_line");
    // Span must include leading @OptIn so the line before start_line is the KDoc closer.
    assert_eq!(start_line, 7);
    Ok(())
}

#[test]
fn discover_registry_details_extracts_kdoc_before_opt_in_on_extension_after_sibling()
-> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("BarItemRepro.kt"),
        r#"package com.example
import androidx.compose.runtime.Composable
import androidx.compose.foundation.layout.RowScope

@Composable
fun NavigationBarX(content: @Composable RowScope.() -> Unit) {}

/**
 * A navigation bar item for use within a NavigationBar.
 */
@OptIn(ExperimentalWildApi::class)
@Composable
fun RowScope.BarItemX(selected: Boolean, onClick: () -> Unit) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "bar-item-x", "symbol": "BarItemX", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("matching component should be enriched");

    assert_eq!(
        details.documentation.as_deref(),
        Some("A navigation bar item for use within a NavigationBar.")
    );
    let start_line = details
        .source_evidence
        .as_ref()
        .and_then(|evidence| evidence.start_line)
        .expect("source evidence start_line");
    // Span must include leading @OptIn so the line before start_line is the KDoc closer.
    assert_eq!(start_line, 11);
    Ok(())
}

#[test]
fn discover_registry_details_records_imported_parameter_package_without_a_gap() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("ImportedButton.kt"),
        r#"package com.example

import com.acme.ImportedProps
import androidx.compose.runtime.Composable

@Composable
fun ImportedButton(props: ImportedProps) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "imported", "symbol": "ImportedButton", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0].details.as_ref().unwrap();

    assert_eq!(
        serde_json::to_value(details).unwrap(),
        serde_json::json!({
            "status": "complete",
            "source_evidence": {
                "path": "src/ImportedButton.kt",
                "start_line": 6,
                "end_line": 7
            },
            "signature": {
                "type_text": "fun ImportedButton(props: ImportedProps)",
                "parameters": [{
                    "name": "props",
                    "type_text": "ImportedProps",
                    "package": "com.acme",
                    "required": true
                }]
            }
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_prefers_explicit_enum_import_to_sibling_package_enum() -> io::Result<()>
{
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Button.kt"),
        r#"package com.example

import androidx.compose.runtime.Composable
import com.styles.Variant

@Composable
fun Button(variant: Variant) {}
"#,
    )?;
    fs::write(
        src.join("Local.kt"),
        "package com.example\n\nenum class Variant { localOnly }\n",
    )?;
    fs::write(
        src.join("Variant.kt"),
        "package com.styles\n\nenum class Variant { primary, secondary }\n",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "button", "symbol": "Button", "package": "com.example"}]
    }))
    .unwrap();

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    })
    .expect("registry discovery should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters[0];

    assert_eq!(parameter.package.as_deref(), Some("com.styles"));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_ignores_unknown_kdoc_parameter() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("DocumentedButton.kt"),
        r#"package com.example

import androidx.compose.runtime.Composable

/**
 * A documented button.
 * @param label First line
 *   continued here.
 * @param missing Must not synthesize a parameter.
 * @param label Duplicate text is ignored.
 *   Duplicate continuation is ignored too.
 * @guidance
 * @guidanceNote This is a different tag and must be ignored.
 */
@Composable
fun DocumentedButton(label: String) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "documented",
            "symbol": "DocumentedButton",
            "package": "com.example"
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0].details.as_ref().unwrap();

    assert_eq!(
        serde_json::to_value(details.signature.as_ref().unwrap()).unwrap(),
        serde_json::json!({
            "type_text": "fun DocumentedButton(label: String)",
            "parameters": [{
                "name": "label",
                "type_text": "String",
                "type_kind": "string",
                "description": "First line continued here.",
                "required": true
            }]
        })
    );
    assert_eq!(
        details.documentation.as_deref(),
        Some("A documented button.")
    );
    assert!(details.best_practices.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_omits_empty_or_imported_enum_facts() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Kinds.kt"),
        r#"package com.example

import androidx.compose.runtime.Composable
import com.acme.ImportedStyle

enum class Empty
data class Config(val name: String)

@Composable
fun Kinds(
    empty: Empty,
    imported: ImportedStyle,
    qualified: com.acme.QualifiedStyle,
    generic: Wrapper<String>,
    count: Int,
    items: List<String>,
    config: Config,
) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "kinds", "symbol": "Kinds", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let parameters = &result.document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters;

    assert_eq!(
        serde_json::to_value(parameters).unwrap(),
        serde_json::json!([
            {"name": "empty", "type_text": "Empty", "required": true},
            {
                "name": "imported",
                "type_text": "ImportedStyle",
                "package": "com.acme",
                "required": true
            },
            {"name": "qualified", "type_text": "com.acme.QualifiedStyle", "required": true},
            {"name": "generic", "type_text": "Wrapper<String>", "required": true},
            {
                "name": "count",
                "type_text": "Int",
                "type_kind": "number",
                "required": true
            },
            {
                "name": "items",
                "type_text": "List<String>",
                "type_kind": "collection",
                "required": true
            },
            {
                "name": "config",
                "type_text": "Config",
                "type_kind": "object",
                "required": true
            }
        ])
    );
    Ok(())
}

#[test]
fn discover_registry_details_classifies_outer_collection_with_function_argument() -> io::Result<()>
{
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Callbacks.kt"),
        r#"package com.example

@Composable
fun Callbacks(callbacks: List<() -> Unit>) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "callbacks", "symbol": "Callbacks", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters[0];

    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Collection)
    );
    Ok(())
}

#[test]
fn discover_registry_details_classifies_nullable_parenthesized_function() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("NullableCallback.kt"),
        r#"package com.example

@Composable
fun NullableCallback(callback: (() -> Unit)?) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "nullable-callback", "symbol": "NullableCallback", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters[0];

    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Function)
    );
    Ok(())
}

#[test]
fn discover_registry_details_does_not_use_nested_enum_with_same_name() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Styles.kt"),
        r#"package com.example

enum class Style { Compact, Comfortable }

object Unrelated {
    enum class Style { Wrong, AlsoWrong }
}

@Composable
fun Styled(style: Style) {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "styled", "symbol": "Styled", "package": "com.example"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters[0];

    assert_eq!(parameter.allowed_values, vec!["Compact", "Comfortable"]);
    Ok(())
}

#[test]
fn discover_registry_details_enriches_only_explicitly_associated_tokens() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Tokens.kt"),
        "object Tokens {\n    val ColorPrimary = \"#fff\"\n    val SpacingSm = \"4\"\n}\n",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "tokens": [
            {
                "id": "color.primary",
                "key": "Tokens.ColorPrimary",
                "category": "color",
                "value": "#000",
                "metadata": {"sources": [{
                    "kind": "declaration",
                    "path": "src/Tokens.kt",
                    "start_line": 2,
                    "end_line": 2,
                    "language": "kotlin"
                }]}
            },
            {
                "id": "spacing.sm",
                "key": "Tokens.SpacingSm",
                "category": "spacing",
                "value": "8"
            }
        ]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");

    assert_eq!(
        serde_json::to_value(&result.document.tokens).unwrap(),
        serde_json::json!([
            {
                "id": "color.primary",
                "key": "Tokens.ColorPrimary",
                "category": "color",
                "value": "#000",
                "metadata": {"sources": [{
                    "kind": "declaration",
                    "path": "src/Tokens.kt",
                    "start_line": 2,
                    "end_line": 2,
                    "language": "kotlin"
                }]},
                "details": {
                    "status": "complete",
                    "source_evidence": {
                        "path": "src/Tokens.kt",
                        "start_line": 2,
                        "end_line": 2
                    }
                }
            },
            {
                "id": "spacing.sm",
                "key": "Tokens.SpacingSm",
                "category": "spacing",
                "value": "8"
            }
        ])
    );
    Ok(())
}

#[test]
fn discover_registry_details_preserves_prior_facts_as_stale_on_damaged_syntax() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(src.join("Broken.kt"), "@Composable\nfun Broken(")?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "broken",
            "symbol": "Broken",
            "details": {
                "status": "complete",
                "documentation": "Prior documentation",
                "source_evidence": {
                    "path": "src/Broken.kt",
                    "start_line": 1,
                    "end_line": 1
                }
            }
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("damaged source should be recoverable");

    assert_eq!(
        serde_json::to_value(result.document.components[0].details.as_ref().unwrap()).unwrap(),
        serde_json::json!({
            "status": "stale",
            "documentation": "Prior documentation",
            "source_evidence": {
                "path": "src/Broken.kt",
                "start_line": 1,
                "end_line": 1
            }
        })
    );
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    Ok(())
}

#[test]
fn discover_registry_details_keeps_prior_stale_when_partial_parse_still_finds_declaration()
-> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    // Recoverable damage: PrimaryButton remains in a clean range, but the file is partial.
    fs::write(
        src.join("Partial.kt"),
        r#"import androidx.compose.runtime.Composable

/**
 * Prior documentation that a damaged sibling can make hard to re-extract.
 */
@Composable
fun PrimaryButton() {}

fun Broken(
@Composable
fun SecondaryButton() {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "primary",
            "symbol": "PrimaryButton",
            "details": {
                "status": "complete",
                "documentation": "Prior documentation that a damaged sibling can make hard to re-extract.",
                "source_evidence": {
                    "path": "src/Partial.kt",
                    "start_line": 6,
                    "end_line": 6
                }
            }
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("partial parse should be recoverable");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("prior facts should be retained");

    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Stale
    );
    assert_eq!(
        details.documentation.as_deref(),
        Some("Prior documentation that a damaged sibling can make hard to re-extract.")
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "parse_failed"),
        "expected partial-tree damage diagnostics, got {:?}",
        result.diagnostics
    );
    Ok(())
}

#[test]
fn discover_registry_details_routes_kdoc_tag_continuations() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::create_dir(repo.path().join("src"))?;
    fs::write(
        repo.path().join("src/Button.kt"),
        r#"package com.example

import androidx.compose.runtime.Composable

/**
 * Shows a button.
 * @guidance Prefer concise labels
 * when space is limited.
 * @see AnotherButton
 * See its compact variant.
 * @return A button
 * with the supplied label.
 *
 * Use in toolbars.
 * @param label The visible
 *
 * button label.
 */
@Composable
fun Button(label: String) {}
"#,
    )?;
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "button", "symbol": "Button"}]
        }))
        .unwrap(),
    })
    .expect("discover button");
    let details = result.document.components[0].details.as_ref().unwrap();

    assert_eq!(
        details
            .best_practices
            .iter()
            .map(|rule| rule.description.as_str())
            .collect::<Vec<_>>(),
        ["Prefer concise labels when space is limited."]
    );
    assert_eq!(
        details.documentation.as_deref(),
        Some("Shows a button.\nUse in toolbars.")
    );
    assert_eq!(
        details.signature.as_ref().unwrap().parameters[0]
            .description
            .as_deref(),
        Some("The visible button label.")
    );
    Ok(())
}

#[test]
fn discover_registry_details_omits_sample_tag_as_example_body() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("SampleOnly.kt"),
        r#"package com.example

import androidx.compose.runtime.Composable

/**
 * Documented button.
 *
 * @sample com.example.samples.SampleOnlyButtonSample
 */
@Composable
fun SampleOnlyButton() {}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "sample-only",
            "symbol": "SampleOnlyButton",
            "package": "com.example"
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("matching component should be enriched");

    assert_eq!(details.documentation.as_deref(), Some("Documented button."));
    assert!(
        details.attachments.is_empty(),
        "@sample FQN is a file reference for Phase 3d, not embedded example body: {:?}",
        details.attachments
    );
    Ok(())
}

#[test]
fn discover_registry_details_does_not_stale_unrelated_components_on_damage() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(src.join("Broken.kt"), "@Composable\nfun Broken(")?;
    fs::write(src.join("Intact.kt"), "@Composable\nfun Intact() {}\n")?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "other",
            "symbol": "Other",
            "details": {
                "status": "complete",
                "documentation": "Prior documentation",
                "source_evidence": {
                    "path": "src/Other.kt",
                    "start_line": 1,
                    "end_line": 3
                }
            }
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("damaged source should be recoverable");
    let details = result.document.components[0].details.as_ref().unwrap();

    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    assert_eq!(
        details.documentation.as_deref(),
        Some("Prior documentation")
    );
    assert!(result.diagnostics.iter().any(|d| d.code == "parse_failed"));
    Ok(())
}

#[test]
fn discover_registry_details_is_idempotent_on_clean_reruns() {
    let repo_root = fixture_parse_root();
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "compose.rich-button",
            "symbol": "RichButton",
            "package": "com.example.ds"
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: repo_root.to_string_lossy().into_owned(),
        roots: vec!["design-system/src/main/kotlin".to_owned()],
        registry,
    };
    let first = discover_registry_details(&request).expect("first discover should succeed");
    let rerun = DiscoverRegistryRequest {
        registry: first.document.clone(),
        ..request
    };

    let second = discover_registry_details(&rerun).expect("second discover should succeed");

    assert_eq!(second.document, first.document);
}

#[test]
fn discovers_public_top_level_composables() {
    let result = discover_registry_symbols(&fixture_parse_root(), &[fixture_root()])
        .expect("discover symbols");

    assert!(!result.symbols().iter().any(|symbol| symbol == "NestedCard"));
    assert_eq!(
        result.symbols(),
        vec![
            "PrimaryButton",
            "QualifiedButton",
            "RichButton",
            "SecondaryButton"
        ]
    );
    let package_for = |symbol: &str| {
        result
            .components
            .iter()
            .find(|component| component.symbol == symbol)
            .and_then(|component| component.package.as_deref())
    };
    assert_eq!(package_for("SecondaryButton"), Some("com.example.ds"));
    assert_eq!(package_for("QualifiedButton"), Some("com.example.ds"));
    assert_eq!(package_for("RichButton"), Some("com.example.ds"));
    assert_eq!(package_for("PrimaryButton"), None);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "discover_package_conflict");
}

#[test]
fn compose_language_discover_resolves_repo_relative_roots() {
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: fixture_parse_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/src/main/kotlin".to_owned()],
    };

    let result = ComposeLanguage::new()
        .discover(&request)
        .expect("discover should succeed");

    assert!(result.symbols().contains(&"RichButton".to_owned()));
}

#[test]
fn discover_finds_trailing_composables_in_large_clean_source() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir(&src)?;
    fs::write(src.join("LargeClean.kt"), large_clean_kotlin::source())?;
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
    };

    let result = ComposeLanguage::new()
        .discover(&request)
        .expect("discover should succeed");

    assert_eq!(result.symbols(), ["TrailingButton", "TrailingScreen"]);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    Ok(())
}

#[test]
fn missing_root_fails() {
    let missing = fixture_root().join("missing");

    let err = discover_registry_symbols(&fixture_parse_root(), &[missing])
        .expect_err("missing root should fail");

    assert!(err.to_string().contains("discovery root does not exist"));
}

#[test]
fn parse_failures_do_not_block_symbols_from_other_files() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let good_file = tempdir.path().join("Good.kt");
    let broken_file = tempdir.path().join("Broken.kt");
    fs::write(&good_file, "@Composable\nfun GoodButton() {}\n")?;
    fs::write(&broken_file, "@Composable\nfun Broken(")?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should continue after parse failure");

    assert_eq!(result.symbols(), vec!["GoodButton"]);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    assert_eq!(
        result.diagnostics[0]
            .location
            .as_ref()
            .map(|location| location.file.as_str()),
        Some("Broken.kt")
    );
    Ok(())
}

#[test]
fn skips_preview_provider_and_effect_composables() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let source_file = tempdir.path().join("Components.kt");
    fs::write(
        source_file,
        r#"
@Composable
fun PrimaryButton() {}

@Preview
@Composable
fun PrimaryButtonPreview() {}

@Composable
fun ProvideTheme() {}

@Composable
fun ScrollFrameDurationEffect() {}
"#,
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover symbols");

    assert_eq!(result.symbols(), vec!["PrimaryButton"]);
    Ok(())
}

#[test]
fn parse_failures_are_skipped_with_diagnostics() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let broken_file = tempdir.path().join("Broken.kt");
    fs::write(&broken_file, "@Composable\nfun Broken(")?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should continue after parse failure");

    assert!(result.symbols().is_empty());
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].severity, DiagnosticSeverity::Error);
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    assert_eq!(
        result.diagnostics[0]
            .location
            .as_ref()
            .map(|location| location.file.as_str()),
        Some("Broken.kt")
    );
    assert!(result.diagnostics[0].message.contains("Broken.kt"));
    Ok(())
}

fn discover_button_enums(
    component: &str,
    enum_files: &[(&str, &str)],
) -> io::Result<wax_lang_api::DiscoverRegistryResult> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(src.join("Button.kt"), component)?;
    for (path, content) in enum_files {
        fs::write(tempdir.path().join(path), content)?;
    }
    let registry = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "button", "symbol": "Button", "package": "com.example"}]
    }))
    .unwrap();
    Ok(discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    })
    .expect("rich discover should succeed"))
}

fn button_parameter(
    result: &wax_lang_api::DiscoverRegistryResult,
) -> &wax_contract::RegistryParameter {
    &result.document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters[0]
}

const BUTTON_WITH_VARIANT: &str =
    "package com.example\n\n@Composable\nfun Button(variant: Variant) {}\n";

#[test]
fn discovers_compose_enum_from_a_sibling_in_the_same_package() -> io::Result<()> {
    let result = discover_button_enums(
        BUTTON_WITH_VARIANT,
        &[(
            "src/Variant.kt",
            "package com.example\n\nenum class Variant { Primary, Secondary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameter.allowed_values, ["Primary", "Secondary"]);
    assert_eq!(parameter.package, None);
    Ok(())
}

#[test]
fn discovers_compose_enum_from_an_explicit_import() -> io::Result<()> {
    let result = discover_button_enums(
        "package com.example\n\nimport com.styles.Variant as ButtonVariant\n\n@Composable\nfun Button(variant: ButtonVariant) {}\n",
        &[(
            "src/Variant.kt",
            "package com.styles\n\nenum class Variant { Primary, Secondary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameter.allowed_values, ["Primary", "Secondary"]);
    assert_eq!(parameter.package.as_deref(), Some("com.styles"));
    Ok(())
}

#[test]
fn discovers_compose_enum_from_the_only_wildcard_package_that_defines_it() -> io::Result<()> {
    let result = discover_button_enums(
        "package com.example\n\nimport com.styles.*\nimport com.other.*\n\n@Composable\nfun Button(variant: Variant) {}\n",
        &[(
            "src/Variant.kt",
            "package com.styles\n\nenum class Variant { Primary, Secondary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameter.allowed_values, ["Primary", "Secondary"]);
    assert_eq!(parameter.package.as_deref(), Some("com.styles"));
    Ok(())
}

#[test]
fn omits_compose_enum_kind_when_two_files_define_the_same_name() -> io::Result<()> {
    let result = discover_button_enums(
        BUTTON_WITH_VARIANT,
        &[
            (
                "src/Variant.kt",
                "package com.example\n\nenum class Variant { Primary }\n",
            ),
            (
                "src/Other.kt",
                "package com.example\n\nenum class Variant { Secondary }\n",
            ),
        ],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn ignores_compose_enum_in_a_damaged_sibling_file() -> io::Result<()> {
    let result = discover_button_enums(
        "package com.example\n\nimport com.styles.Variant\n\n@Composable\nfun Button(variant: Variant) {}\n",
        &[(
            "src/Variant.kt",
            "package com.styles\n\nenum class Variant { Primary }\n\nfun Broken(",
        )],
    )?;
    assert!(!result.diagnostics.is_empty());
    let parameter = button_parameter(&result);
    assert_eq!(parameter.package.as_deref(), Some("com.styles"));
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn keeps_compose_import_package_when_enum_is_outside_the_discovery_roots() -> io::Result<()> {
    let result = discover_button_enums(
        "package com.example\n\nimport com.styles.Variant\n\n@Composable\nfun Button(variant: Variant) {}\n",
        &[(
            "Variant.kt",
            "package com.styles\n\nenum class Variant { Primary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(parameter.package.as_deref(), Some("com.styles"));
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn compose_discover_skips_timed_out_file_and_keeps_healthy_neighbor() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let src = repo.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("A.kt"),
        format!(
            "@Composable\nfun Skipped() {{}}\n{}",
            "private fun filler() {}\n".repeat(256)
        ),
    )?;
    fs::write(
        src.join("B.kt"),
        "package example.healthy\n\n@Composable\nfun Healthy() {}\n",
    )?;
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
    };

    let result = wax_lang_compose::discover::with_discovery_deadline(
        |path, parsing| path == "src/A.kt" && parsing,
        || ComposeLanguage::new().discover(&request),
    )
    .expect("discovery should continue past a timeout");

    assert_eq!(result.symbols(), ["Healthy"]);
    assert_eq!(
        result.components[0].package.as_deref(),
        Some("example.healthy")
    );
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "discovery_file_timeout");
    assert_eq!(
        result.diagnostics[0].location.as_ref().unwrap().file,
        "src/A.kt"
    );
    Ok(())
}

#[test]
fn discover_registry_details_marks_prior_evidence_from_timed_out_file_stale() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let src = repo.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("A.kt"),
        "/** New docs. */\n@Composable\nfun Skipped() {}\n",
    )?;
    fs::write(
        src.join("B.kt"),
        "/** Healthy docs. */\n@Composable\nfun Healthy() {}\n",
    )?;
    let prior = serde_json::json!({
        "status": "complete",
        "documentation": "Prior docs.",
        "source_evidence": { "path": "src/A.kt", "start_line": 1, "end_line": 3 }
    });
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [
                { "id": "skipped", "symbol": "Skipped", "details": prior },
                { "id": "healthy", "symbol": "Healthy" }
            ]
        }))
        .unwrap(),
    };

    let result = wax_lang_compose::discover::with_discovery_deadline(
        |path, _| path == "src/A.kt",
        || discover_registry_details(&request),
    )
    .expect("rich discovery should return partial results");

    let details = |id| {
        result
            .document
            .components
            .iter()
            .find(|component| component.id == id)
            .unwrap()
            .details
            .as_ref()
            .unwrap()
    };
    let mut stale = prior;
    stale["status"] = "stale".into();
    assert_eq!(serde_json::to_value(details("skipped")).unwrap(), stale);
    assert_eq!(
        details("healthy").documentation.as_deref(),
        Some("Healthy docs.")
    );
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "discovery_file_timeout");
    assert_eq!(
        result.diagnostics[0].location.as_ref().unwrap().file,
        "src/A.kt"
    );
    Ok(())
}
