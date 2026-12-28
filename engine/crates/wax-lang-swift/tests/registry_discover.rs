use std::path::{Path, PathBuf};
use std::{fs, io};

use wax_contract::RegistryDocument;
use wax_lang_api::{
    DiscoverRegistryRequest, DiscoverRequest, DiscoverRequestType, WIRE_API_VERSION,
};
use wax_lang_swift::{
    SwiftLanguage, discover::discover_registry_symbols, discover_registry_details,
};

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/discover")
}

fn fixture_sources_root() -> PathBuf {
    fixture_root().join("design-system/Sources")
}

fn rich_fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rich-discover")
}

#[test]
fn discover_registry_details_extracts_direct_component_api_facts() {
    let repo_root = rich_fixture_root();
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "swift.rich-button",
            "symbol": "RichButton",
            "package": "AcmeDesignSystem"
        }]
    }))
    .expect("registry fixture should deserialize");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: repo_root.to_string_lossy().into_owned(),
        roots: vec!["design-system/Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("matching component should be enriched");

    assert_eq!(
        serde_json::to_value(details).expect("serialize details"),
        serde_json::json!({
            "status": "complete",
            "source_evidence": {
                "path": "design-system/Sources/AcmeDesignSystem/RichComponents.swift",
                "start_line": 15,
                "end_line": 22
            },
            "documentation": "A button used for important actions.",
            "signature": {
                "type_text": "public init(tone: Tone = .strong, disabled: Bool)",
                "parameters": [
                    {
                        "name": "tone",
                        "type_text": "Tone",
                        "type_kind": "enum",
                        "allowed_values": ["strong", "quiet"],
                        "description": "Visual emphasis.",
                        "default": ".strong",
                        "required": false
                    },
                    {
                        "name": "disabled",
                        "type_text": "Bool",
                        "type_kind": "boolean",
                        "description": "Whether the button ignores interaction.",
                        "package": "SwiftUI",
                        "required": true
                    }
                ]
            },
            "deprecation": {
                "message": "Use ActionButton instead."
            },
            "attachments": [{
                "kind": "example",
                "path": "design-system/Sources/AcmeDesignSystem/RichComponents.swift",
                "content": "RichButton(tone: .quiet, disabled: false)\n- Guidance: Example-only guidance.",
                "language": "swift"
            }],
            "best_practices": [
                {"description": "Prefer touch-first controls."},
                {"description": "Keep labels concise."}
            ]
        })
    );
}

#[test]
fn discover_registry_details_resumes_swift_documentation_after_example_fence() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::create_dir(repo.path().join("Sources"))?;
    fs::write(
        repo.path().join("Sources/DocumentedCard.swift"),
        r#"import SwiftUI

/// Renders documented content.
/// Example:
/// ```swift
/// DocumentedCard()
/// - Guidance: Example guidance.
/// - Parameter title: Example title.
/// - Parameters:
///   - subtitle: Example subtitle.
/// - Deprecated: Example deprecation.
/// ```
/// Use on the home screen.
/// - Example:
/// DocumentedCard()
/// - Guidance: Keep it
///   concise.
/// - Parameter title: The visible title.
public func DocumentedCard(title: String, subtitle: String) -> some View {
    Text(title)
}

/**
 * - Example:
 * ````swift
 * ```swift
 * - Guidance: Still literal.
 */
/// Documentation after the block comment.
public func UnclosedCard() -> some View {
    Text("Unclosed")
}

/// A separate card.
/// - Guidance: Keep it short.
public func NextCard() -> some View {
    Text("Next")
}
"#,
    )?;
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [
                {"id": "documented", "symbol": "DocumentedCard"},
                {"id": "unclosed", "symbol": "UnclosedCard"},
                {"id": "next", "symbol": "NextCard"}
            ]
        }))
        .unwrap(),
    })
    .expect("discover card");
    let details = result.document.components[0].details.as_ref().unwrap();

    assert_eq!(
        details.documentation.as_deref(),
        Some("Renders documented content.\nUse on the home screen.")
    );
    assert_eq!(
        details.attachments[0].content,
        concat!(
            "DocumentedCard()\n",
            "- Guidance: Example guidance.\n",
            "- Parameter title: Example title.\n",
            "- Parameters:\n",
            "- subtitle: Example subtitle.\n",
            "- Deprecated: Example deprecation.\n",
            "DocumentedCard()"
        )
    );
    assert_eq!(details.best_practices.len(), 1);
    assert_eq!(details.best_practices[0].description, "Keep it concise.");
    assert!(details.deprecation.is_none());
    let parameters = &details.signature.as_ref().unwrap().parameters;
    assert_eq!(
        parameters[0].description.as_deref(),
        Some("The visible title.")
    );
    assert!(parameters[1].description.is_none());

    let unclosed = result.document.components[1].details.as_ref().unwrap();
    assert_eq!(
        unclosed.attachments[0].content,
        "```swift\n- Guidance: Still literal."
    );
    assert_eq!(
        unclosed.documentation.as_deref(),
        Some("Documentation after the block comment.")
    );
    assert!(unclosed.best_practices.is_empty());

    let next = result.document.components[2].details.as_ref().unwrap();
    assert_eq!(next.documentation.as_deref(), Some("A separate card."));
    assert_eq!(next.best_practices.len(), 1);
    assert_eq!(next.best_practices[0].description, "Keep it short.");
    assert!(next.attachments.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_ends_examples_at_inline_block_comment_terminators() -> io::Result<()> {
    for ending in ["Card()\n * ``` */", "Card() */"] {
        let details = discover_card_docs(&format!(
            "/**\n * - Example:\n * ```swift\n * {ending}\n/// - Guidance: Keep short."
        ))?;

        assert_eq!(details.attachments[0].content, "Card()", "{ending}");
        assert_eq!(details.best_practices[0].description, "Keep short.");
    }
    Ok(())
}

#[test]
fn discover_registry_details_isolates_docs_from_adjacent_attributed_declaration() -> io::Result<()>
{
    let details = discover_card_docs(
        r#"/// - Example:
/// ```swift
/// Other()
@ViewBuilder public func Other() -> some View { Text("o") }
/// Card docs.
/// - Guidance: Keep short.
/// - Parameter title: The title."#,
    )?;

    assert_eq!(details.documentation.as_deref(), Some("Card docs."));
    assert!(details.attachments.is_empty());
    assert_eq!(details.best_practices[0].description, "Keep short.");
    assert_eq!(
        details.signature.unwrap().parameters[0]
            .description
            .as_deref(),
        Some("The title.")
    );
    Ok(())
}

#[test]
fn discover_registry_details_preserves_inline_code_and_following_directives() -> io::Result<()> {
    let details = discover_card_docs(
        r#"/// - Example:
/// ```Card()```
/// More prose.
/// - Guidance: Keep short.
/// - Parameter title: The title."#,
    )?;

    assert_eq!(details.attachments[0].content, "```Card()```\nMore prose.");
    assert_eq!(details.best_practices[0].description, "Keep short.");
    assert_eq!(
        details.signature.unwrap().parameters[0]
            .description
            .as_deref(),
        Some("The title.")
    );
    Ok(())
}

#[test]
fn discover_registry_details_keeps_consecutive_example_fences_literal() -> io::Result<()> {
    let details = discover_card_docs(
        r#"/// Card docs.
/// - Example:
/// ```swift
/// Card()
/// ```
/// ```swift
/// - Guidance: Literal text.
/// ```
/// After the examples.
/// - Guidance: Keep short."#,
    )?;

    assert_eq!(
        details.documentation.as_deref(),
        Some("Card docs.\nAfter the examples.")
    );
    assert_eq!(
        details.attachments[0].content,
        "Card()\n- Guidance: Literal text."
    );
    assert_eq!(details.best_practices.len(), 1);
    assert_eq!(details.best_practices[0].description, "Keep short.");
    Ok(())
}

fn discover_card_docs(prefix: &str) -> io::Result<wax_contract::RegistryDetails> {
    let repo = tempfile::tempdir()?;
    fs::create_dir(repo.path().join("Sources"))?;
    fs::write(
        repo.path().join("Sources/Card.swift"),
        format!(
            "import SwiftUI\n\n{prefix}\npublic func Card(title: String) -> some View {{ Text(title) }}\n"
        ),
    )?;
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "card", "symbol": "Card"}]
        }))
        .unwrap(),
    })
    .expect("discover card");
    Ok(result
        .document
        .components
        .into_iter()
        .next()
        .unwrap()
        .details
        .unwrap())
}

#[test]
fn discover_registry_details_parses_docc_parameter_blocks_and_continuations() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("DocumentedCard.swift"),
        r#"import SwiftUI

/// Renders documented content.
/// - Parameter title: The visible title
///   shown above the content.
/// - Parameters:
///   - internalAction: Runs when selected.
///   - missing: Must not synthesize a parameter.
///   - count:
///   - count: Number of rows.
///   - title: A duplicate must not replace the first description.
public func DocumentedCard(
    _ title: String,
    action internalAction: () -> Void,
    count: Int
) -> some View {
    Text(title)
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "documented", "symbol": "DocumentedCard"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("documented discover should succeed");
    let parameters = &result.document.components[0]
        .details
        .as_ref()
        .expect("component should be enriched")
        .signature
        .as_ref()
        .expect("function should have a signature")
        .parameters;

    assert_eq!(
        parameters
            .iter()
            .map(|parameter| (parameter.name.as_str(), parameter.description.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("title", Some("The visible title shown above the content.")),
            ("internalAction", Some("Runs when selected.")),
            ("count", Some("Number of rows.")),
        ]
    );
    Ok(())
}

#[test]
fn discover_registry_details_records_imported_type_package_without_enrichment_gaps()
-> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources/DesignSystem");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("ImportedCard.swift"),
        r#"import SwiftUI
import VendorKit

public func ImportedCard(
    configuration: VendorKit.Configuration,
    result: Result<String, Error>
) -> some View {
    Text(configuration.title)
}

"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "imported", "symbol": "ImportedCard"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("component should be enriched");

    assert_eq!(
        details.signature.as_ref().and_then(|signature| {
            signature
                .parameters
                .first()
                .map(|parameter| (parameter.type_text.as_deref(), parameter.package.as_deref()))
        }),
        Some((Some("VendorKit.Configuration"), Some("VendorKit")))
    );
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_ignores_private_sibling_enum_for_explicit_module_import()
-> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let styles = tempdir.path().join("Sources/Styles");
    let app = tempdir.path().join("Sources/App");
    fs::create_dir_all(&styles)?;
    fs::create_dir_all(&app)?;
    fs::write(
        styles.join("Variant.swift"),
        "public enum Variant { case primary, secondary }\n",
    )?;
    fs::write(
        app.join("Local.swift"),
        "private enum Variant { case localOnly }\n",
    )?;
    fs::write(
        app.join("Button.swift"),
        r#"import enum Styles.Variant
import SwiftUI

public func Button(variant: Variant) -> some View {
    Text("Button")
}

"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "button", "symbol": "Button", "package": "App"}]
    }))
    .expect("registry fixture");

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    })
    .expect("registry discovery should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .expect("button should be enriched")
        .signature
        .as_ref()
        .expect("button should have a signature")
        .parameters[0];

    assert_eq!(parameter.package.as_deref(), Some("Styles"));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_keeps_competing_selective_type_imports_ambiguous() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let styles = tempdir.path().join("Sources/Styles");
    let other = tempdir.path().join("Sources/Other");
    let app = tempdir.path().join("Sources/App");
    fs::create_dir_all(&styles)?;
    fs::create_dir_all(&other)?;
    fs::create_dir_all(&app)?;
    fs::write(
        styles.join("Variant.swift"),
        "public enum Variant { case primary }\n",
    )?;
    fs::write(
        other.join("Variant.swift"),
        "public enum Variant { case alternate }\n",
    )?;
    fs::write(
        app.join("Button.swift"),
        "import enum Styles.Variant\nimport enum Other.Variant\nimport SwiftUI\n\
         public func Button(variant: Variant) -> some View { Text(\"Button\") }\n",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "button", "symbol": "Button", "package": "App"}]
    }))
    .expect("registry fixture");

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    })
    .expect("registry discovery should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .expect("button should be enriched")
        .signature
        .as_ref()
        .expect("button should have a signature")
        .parameters[0];

    assert_eq!(parameter.package, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_does_not_resolve_internal_enum_from_imported_module() -> io::Result<()>
{
    let tempdir = tempfile::tempdir()?;
    let styles = tempdir.path().join("Sources/Styles");
    let app = tempdir.path().join("Sources/App");
    fs::create_dir_all(&styles)?;
    fs::create_dir_all(&app)?;
    fs::write(
        styles.join("Variant.swift"),
        "enum Variant { case localOnly }\n",
    )?;
    fs::write(
        app.join("Button.swift"),
        r#"import enum Styles.Variant
import SwiftUI

public func Button(variant: Variant) -> some View {
    Text("Button")
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "button", "symbol": "Button", "package": "App"}]
    }))
    .expect("registry fixture");

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    })
    .expect("registry discovery should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .expect("button should be enriched")
        .signature
        .as_ref()
        .expect("button should have a signature")
        .parameters[0];

    assert_eq!(parameter.package.as_deref(), Some("Styles"));
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Object)
    );
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_classifies_direct_swift_type_shapes() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("ShapeCard.swift"),
        r#"import SwiftUI
import Vendor

enum Tone {
    case strong, quiet
}

enum Empty {}

struct Container {
    enum Nested {
        case value
    }
}

public func ShapeCard(
    enabled: Bool?,
    title: Character,
    subtitle: String,
    count: Int16,
    unsigned: UInt8,
    opacity: Float,
    ratio: Double,
    action: () -> Void,
    names: [String],
    items: Array<String>,
    tags: Set<String>,
    lookup: Dictionary<String, Int>,
    pair: (String, Int),
    tone: Tone?,
    configuration: Configuration,
    imported: Vendor.Configuration,
    generic: Result<String, Error>,
    genericAction: (Result<String, Error>) -> Void,
    optionalAction: (() -> Void)?,
    scalar: (Int),
    empty: Empty,
    nested: Container.Nested
) -> some View {
    Text("shape")
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "shape", "symbol": "ShapeCard"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("shape discover should succeed");
    let parameters = &result.document.components[0]
        .details
        .as_ref()
        .expect("component should be enriched")
        .signature
        .as_ref()
        .expect("function should have a signature")
        .parameters;

    assert_eq!(
        parameters
            .iter()
            .map(|parameter| {
                (
                    parameter.name.as_str(),
                    parameter.type_kind,
                    parameter.allowed_values.clone(),
                )
            })
            .collect::<Vec<_>>(),
        vec![
            (
                "enabled",
                Some(wax_contract::RegistryParameterTypeKind::Boolean),
                vec![]
            ),
            (
                "title",
                Some(wax_contract::RegistryParameterTypeKind::String),
                vec![]
            ),
            (
                "subtitle",
                Some(wax_contract::RegistryParameterTypeKind::String),
                vec![]
            ),
            (
                "count",
                Some(wax_contract::RegistryParameterTypeKind::Number),
                vec![]
            ),
            (
                "unsigned",
                Some(wax_contract::RegistryParameterTypeKind::Number),
                vec![]
            ),
            (
                "opacity",
                Some(wax_contract::RegistryParameterTypeKind::Number),
                vec![]
            ),
            (
                "ratio",
                Some(wax_contract::RegistryParameterTypeKind::Number),
                vec![]
            ),
            (
                "action",
                Some(wax_contract::RegistryParameterTypeKind::Function),
                vec![]
            ),
            (
                "names",
                Some(wax_contract::RegistryParameterTypeKind::Collection),
                vec![]
            ),
            (
                "items",
                Some(wax_contract::RegistryParameterTypeKind::Collection),
                vec![]
            ),
            (
                "tags",
                Some(wax_contract::RegistryParameterTypeKind::Collection),
                vec![]
            ),
            (
                "lookup",
                Some(wax_contract::RegistryParameterTypeKind::Collection),
                vec![]
            ),
            (
                "pair",
                Some(wax_contract::RegistryParameterTypeKind::Collection),
                vec![]
            ),
            (
                "tone",
                Some(wax_contract::RegistryParameterTypeKind::Enum),
                vec!["strong".to_owned(), "quiet".to_owned()]
            ),
            (
                "configuration",
                Some(wax_contract::RegistryParameterTypeKind::Object),
                vec![]
            ),
            ("imported", None, vec![]),
            ("generic", None, vec![]),
            ("genericAction", None, vec![]),
            (
                "optionalAction",
                Some(wax_contract::RegistryParameterTypeKind::Function),
                vec![]
            ),
            (
                "scalar",
                Some(wax_contract::RegistryParameterTypeKind::Number),
                vec![]
            ),
            ("empty", None, vec![]),
            ("nested", None, vec![]),
        ]
    );
    assert_eq!(
        parameters
            .iter()
            .filter_map(|parameter| {
                parameter
                    .package
                    .as_deref()
                    .map(|package| (parameter.name.as_str(), package))
            })
            .collect::<Vec<_>>(),
        [("imported", "Vendor")]
    );
    Ok(())
}

#[test]
fn discover_registry_details_omits_guidance_and_matches_internal_labels() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("Guidance.swift"),
        r#"import SwiftUI

/// Keeps ordinary documentation.
/// Example:
/// ```swift
/// EmptyGuidanceCard(title: "Title")
/// ```
/// - Guidance: Prefer this initializer
///   for custom titles.
public func EmptyGuidanceCard(title internalTitle: String) -> some View {
    Text(internalTitle)
}

public func NoGuidanceCard() -> some View {
    Text("none")
}

/// - Guidance:
public func BareEmptyGuidanceCard() -> some View {
    Text("bare")
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [
            {"id": "empty-guidance", "symbol": "EmptyGuidanceCard"},
            {"id": "no-guidance", "symbol": "NoGuidanceCard"},
            {"id": "bare-empty-guidance", "symbol": "BareEmptyGuidanceCard"}
        ]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("guidance discover should succeed");
    let empty_guidance = result.document.components[0]
        .details
        .as_ref()
        .expect("empty-guidance component should be enriched");
    let no_guidance = result.document.components[1]
        .details
        .as_ref()
        .expect("no-guidance component should be enriched");
    let bare_empty_guidance = result.document.components[2]
        .details
        .as_ref()
        .expect("bare-empty-guidance component should be enriched");

    assert_eq!(
        (
            empty_guidance
                .signature
                .as_ref()
                .and_then(|signature| signature
                    .parameters
                    .first()
                    .map(|parameter| parameter.name.as_str())),
            empty_guidance.documentation.as_deref(),
            empty_guidance
                .attachments
                .first()
                .map(|attachment| attachment.content.as_str()),
            serde_json::to_value(empty_guidance)
                .expect("serialize empty guidance")
                .get("best_practices")
                .cloned(),
            serde_json::to_value(no_guidance)
                .expect("serialize absent guidance")
                .get("best_practices")
                .cloned(),
            serde_json::to_value(bare_empty_guidance)
                .expect("serialize bare empty guidance")
                .get("best_practices")
                .cloned(),
        ),
        (
            Some("internalTitle"),
            Some("Keeps ordinary documentation."),
            Some("EmptyGuidanceCard(title: \"Title\")"),
            Some(
                serde_json::json!([{"description": "Prefer this initializer for custom titles."}])
            ),
            None,
            None,
        )
    );
    Ok(())
}

#[test]
fn discover_registry_details_reads_initializer_parameter_documentation() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("InitializerDocs.swift"),
        r#"import SwiftUI

/// Component documentation.
public struct DocumentedCard: View {
    /// Creates a documented card.
    /// - Parameter title: The visible title.
    public init(title: String) {}

    public var body: some View { Text("card") }
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "documented-card", "symbol": "DocumentedCard"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("initializer docs should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .expect("component should be enriched")
        .signature
        .as_ref()
        .expect("signature should be details")
        .parameters[0];

    assert_eq!(parameter.description.as_deref(), Some("The visible title."));
    Ok(())
}

#[test]
fn discover_registry_details_classifies_parenthesized_optional_closures() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("Closure.swift"),
        r#"import SwiftUI

public func ClosureCard(action: (() -> Void)?) -> some View {
    Text("card")
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "closure-card", "symbol": "ClosureCard"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("closure discovery should succeed");
    let parameter = &result.document.components[0]
        .details
        .as_ref()
        .expect("component should be enriched")
        .signature
        .as_ref()
        .expect("signature should be details")
        .parameters[0];

    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Function)
    );
    Ok(())
}

#[test]
fn discover_registry_details_extracts_swift_initializer_shapes_without_confusing_attributes()
-> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources/DesignSystem");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("Shapes.swift"),
        r#"import SwiftUI

@available(iOS 17, *)
public struct AttributedCard: View {
    public init<T>(value: T = "Hello, world", disabled: Bool = false) {}
    public var body: some View { Text("card") }
}

public struct DeprecatedMemberCard: View {
    @available(*, deprecated, message: "Use replacement")
    public init?(value: String) {}
    public var body: some View { Text("card") }
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [
            {"id": "attributed", "symbol": "AttributedCard"},
            {"id": "deprecated-member", "symbol": "DeprecatedMemberCard"}
        ]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let attributed = result.document.components[0]
        .details
        .as_ref()
        .expect("attributed component should be enriched");
    assert_eq!(
        attributed.signature.as_ref().map(|signature| {
            signature
                .parameters
                .iter()
                .map(|parameter| (parameter.name.as_str(), parameter.default.as_deref()))
                .collect::<Vec<_>>()
        }),
        Some(vec![
            ("value", Some("\"Hello, world\"")),
            ("disabled", Some("false")),
        ])
    );
    assert_eq!(attributed.deprecation, None);

    let deprecated_member = result.document.components[1]
        .details
        .as_ref()
        .expect("optional initializer component should be enriched");
    assert_eq!(
        deprecated_member
            .signature
            .as_ref()
            .map(|signature| signature.parameters.len()),
        Some(1)
    );
    assert_eq!(
        deprecated_member
            .deprecation
            .as_ref()
            .and_then(|deprecation| deprecation.message.as_deref()),
        Some("Use replacement")
    );
    Ok(())
}

#[test]
fn discover_registry_details_scopes_available_deprecation_to_declaration() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("Deprecations.swift"),
        r#"@available(*, deprecated, message: "Do not use OldCard")
public struct OldCard: View {
    public var body: some View { Text("old") }
}

@available(iOS 17, *)
public struct CurrentCard: View {
    public var body: some View { Text("current") }
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [
            {"id": "old", "symbol": "OldCard"},
            {"id": "current", "symbol": "CurrentCard"}
        ]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    assert!(
        result.document.components[0]
            .details
            .as_ref()
            .and_then(|details| details.deprecation.as_ref())
            .is_some()
    );
    assert_eq!(
        result.document.components[1]
            .details
            .as_ref()
            .and_then(|details| details.deprecation.as_ref()),
        None
    );
    Ok(())
}

#[test]
fn discover_registry_details_marks_synthesized_initializer_unavailable() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources/DesignSystem");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("SynthesizedCard.swift"),
        r#"import SwiftUI

public struct SynthesizedCard: View {
    public let title: String
    public var body: some View { Text(title) }
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "synthesized", "symbol": "SynthesizedCard"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("component should be enriched");

    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Partial
    );
    assert!(details.signature.is_none());
    assert!(
        details
            .field_gaps
            .iter()
            .any(|gap| { gap.field == "signature.parameters" && gap.reason.contains("compiler") })
    );
    Ok(())
}

#[test]
fn discover_registry_details_enriches_only_explicit_existing_tokens() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("DesignTokens.swift"),
        "public let primaryColor = \"#3366ff\"\npublic let sourceFacingOnly = 12\n",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "tokens": [
            {
                "id": "color.primary",
                "key": "primaryColor",
                "category": "color",
                "value": "#3366ff",
                "metadata": {
                    "sources": [{
                        "kind": "declaration",
                        "path": "Sources/DesignTokens.swift",
                        "start_line": 1,
                        "end_line": 1,
                        "language": "swift"
                    }]
                }
            },
            {
                "id": "spacing.unassociated",
                "key": "sourceFacingOnly",
                "category": "spacing",
                "value": "12"
            }
        ]
    }))
    .expect("registry fixture");
    let original_tokens = registry.tokens.clone();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");

    assert_eq!(result.document.tokens[0].id, original_tokens[0].id);
    assert_eq!(result.document.tokens[0].value, original_tokens[0].value);
    assert_eq!(result.document.tokens[1].id, original_tokens[1].id);
    assert_eq!(result.document.tokens[1].value, original_tokens[1].value);
    assert_eq!(
        result.document.tokens[0]
            .details
            .as_ref()
            .and_then(|details| details.source_evidence.as_ref())
            .map(|evidence| evidence.path.as_str()),
        Some("Sources/DesignTokens.swift")
    );
    assert!(result.document.tokens[1].details.is_none());
    assert_eq!(result.document.tokens.len(), 2);
    Ok(())
}

#[test]
fn discover_registry_details_preserves_facts_when_syntax_is_damaged() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources)?;
    fs::write(
        sources.join("Damaged.swift"),
        "public struct DamagedCard: View {\n",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [
            {
                "id": "damaged",
                "symbol": "DamagedCard",
                "details": {
                    "status": "complete",
                    "source_evidence": {"path": "Sources/Damaged.swift"},
                    "documentation": "Prior damaged documentation"
                }
            },
            {
                "id": "unrelated",
                "symbol": "UnrelatedCard",
                "details": {
                    "status": "complete",
                    "source_evidence": {"path": "Sources/Other.swift"},
                    "documentation": "Prior unrelated documentation"
                }
            },
            {"id": "unknown", "symbol": "UnknownCard"}
        ]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");

    assert_eq!(
        result.document.components[0]
            .details
            .as_ref()
            .map(|details| details.status),
        Some(wax_contract::RegistryExtractionStatus::Stale)
    );
    assert_eq!(
        result.document.components[1]
            .details
            .as_ref()
            .and_then(|details| details.documentation.as_deref()),
        Some("Prior unrelated documentation")
    );
    assert_eq!(
        result.document.components[2]
            .details
            .as_ref()
            .map(|details| details.status),
        Some(wax_contract::RegistryExtractionStatus::Unavailable)
    );
    assert!(result.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "parse_failed"
            && diagnostic
                .location
                .as_ref()
                .is_some_and(|location| location.file == "Sources/Damaged.swift")
    }));
    Ok(())
}

#[test]
fn discover_registry_details_publishes_recovered_matches_only_without_prior_facts() -> io::Result<()>
{
    let repo = tempfile::tempdir()?;
    fs::write(
        repo.path().join("Partial.swift"),
        r#"func broken() { let value = ; }

/// Recovered documentation.
public struct Recovered: View {
    public init() {}
    public var body: some View { EmptyView() }
}
"#,
    )?;
    let mut request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec![".".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "recovered", "symbol": "Recovered"}]
        }))
        .unwrap(),
    };

    let first = discover_registry_details(&request).unwrap();
    assert_eq!(first.diagnostics[0].code, "parse_failed");
    let recovered = first.document.components[0].details.as_ref().unwrap();
    assert_eq!(
        recovered.documentation.as_deref(),
        Some("Recovered documentation.")
    );
    let mut prior = recovered.clone();
    prior.documentation = Some("Prior documentation.".to_owned());
    request.registry.components[0].details = Some(prior.clone());

    let rediscovered = discover_registry_details(&request).unwrap();
    prior.status = wax_contract::RegistryExtractionStatus::Stale;
    assert_eq!(rediscovered.document.components[0].details, Some(prior));
    Ok(())
}

#[test]
fn discover_registry_details_is_idempotent_on_clean_reruns() {
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "rich", "symbol": "RichButton"}]
    }))
    .expect("registry fixture");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: rich_fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/Sources".to_owned()],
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
fn discover_registry_details_returns_typed_error_for_invalid_registry() {
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/Sources".to_owned()],
        registry: serde_json::from_value(serde_json::json!({"schema_version": 2}))
            .expect("registry fixture"),
    };

    let error = discover_registry_details(&request).expect_err("registry should be rejected");

    assert!(matches!(
        error,
        wax_lang_swift::SwiftDiscoverError::InvalidRegistry(_)
    ));
}

#[test]
fn discovers_public_and_package_swiftui_symbols() {
    let result = discover_registry_symbols(&fixture_root(), &[fixture_sources_root()])
        .expect("discover symbols");
    assert_eq!(
        result.symbols(),
        vec!["Badge", "PackageCard", "PrimaryButton"]
    );
    assert!(
        result
            .components
            .iter()
            .all(|component| component.package.as_deref() == Some("AcmeDesignSystem"))
    );
    assert!(result.diagnostics.is_empty());
}

#[test]
fn missing_discovery_root_fails() {
    let missing = fixture_sources_root().join("missing");
    let err = discover_registry_symbols(&fixture_root(), &[missing])
        .expect_err("missing root should fail");
    assert!(err.to_string().contains("discovery root does not exist"));
}

#[test]
fn parse_failures_are_reported_while_discovery_continues() {
    let root = fixture_root().join("broken/Sources");
    let result =
        discover_registry_symbols(&fixture_root(), &[root]).expect("discover should continue");
    assert!(result.symbols().is_empty());
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    assert_eq!(
        result.diagnostics[0]
            .location
            .as_ref()
            .map(|location| location.file.as_str()),
        Some("broken/Sources/Broken.swift")
    );
}

#[test]
fn duplicate_symbols_are_deduped_and_nested_symbols_are_excluded() {
    let result = discover_registry_symbols(&fixture_root(), &[fixture_sources_root()])
        .expect("discover symbols");
    assert_eq!(
        result
            .symbols()
            .iter()
            .filter(|symbol| *symbol == "PrimaryButton")
            .count(),
        1
    );
    assert!(!result.symbols().iter().any(|symbol| symbol == "NestedCard"));
}

#[test]
fn swift_language_discover_joins_repo_relative_roots() {
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: 1,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/Sources".to_owned()],
    };

    let result = SwiftLanguage::new()
        .discover(&request)
        .expect("discover via language wrapper");
    assert_eq!(
        result.symbols(),
        vec!["Badge", "PackageCard", "PrimaryButton"]
    );
}

#[test]
fn parse_failures_do_not_block_symbols_from_other_files() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let good_file = tempdir.path().join("Good.swift");
    let broken_file = tempdir.path().join("Broken.swift");
    fs::write(
        &good_file,
        "@MainActor\nstruct GoodButton: View { var body: some View { Text(\"ok\") } }\n",
    )?;
    fs::write(&broken_file, "struct Broken(")?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should continue after parse failure");

    assert_eq!(result.symbols(), vec!["GoodButton"]);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    Ok(())
}

fn discover_button_enums(
    component: &str,
    enum_files: &[(&str, &str)],
) -> io::Result<wax_lang_api::DiscoverRegistryResult> {
    let tempdir = tempfile::tempdir()?;
    let button = tempdir.path().join("Sources/DesignSystem/Button.swift");
    fs::create_dir_all(button.parent().unwrap())?;
    fs::write(button, component)?;
    for (path, content) in enum_files {
        let path = tempdir.path().join(path);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, content)?;
    }
    let registry = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "button", "symbol": "Button", "package": "DesignSystem"}]
    }))
    .unwrap();
    Ok(discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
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

const BUTTON_WITH_VARIANT: &str = r#"import SwiftUI

public struct Button: View {
    public init(variant: Variant) {}
    public var body: some View { EmptyView() }
}
"#;

#[test]
fn discovers_swift_enum_from_a_sibling_in_the_same_module() -> io::Result<()> {
    let result = discover_button_enums(
        BUTTON_WITH_VARIANT,
        &[(
            "Sources/DesignSystem/Variant.swift",
            "public enum Variant { case primary, secondary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discovers_swift_enum_from_an_imported_module_in_the_roots() -> io::Result<()> {
    let result = discover_button_enums(
        &format!("import Styles\n{BUTTON_WITH_VARIANT}"),
        &[(
            "Sources/Styles/Variant.swift",
            "public enum Variant { case primary, secondary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discovers_swift_enum_from_a_selective_import() -> io::Result<()> {
    let result = discover_button_enums(
        &format!("import enum Styles.Variant\n{BUTTON_WITH_VARIANT}"),
        &[(
            "Sources/Styles/Variant.swift",
            "public enum Variant { case primary, secondary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    assert_eq!(parameter.package.as_deref(), Some("Styles"));
    Ok(())
}

#[test]
fn omits_swift_enum_kind_when_two_files_define_the_same_name() -> io::Result<()> {
    let result = discover_button_enums(
        BUTTON_WITH_VARIANT,
        &[
            (
                "Sources/DesignSystem/Variant.swift",
                "public enum Variant { case primary }\n",
            ),
            (
                "Sources/DesignSystem/Other.swift",
                "public enum Variant { case secondary }\n",
            ),
        ],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn ignores_swift_enum_in_a_damaged_sibling_file() -> io::Result<()> {
    let result = discover_button_enums(
        BUTTON_WITH_VARIANT,
        &[(
            "Sources/DesignSystem/Variant.swift",
            "public enum Variant { case primary }\n\nfunc broken(",
        )],
    )?;
    assert!(!result.diagnostics.is_empty());
    let parameter = button_parameter(&result);
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Object)
    );
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn keeps_swift_import_package_when_enum_is_outside_the_discovery_roots() -> io::Result<()> {
    let result = discover_button_enums(
        &format!("import enum Styles.Variant\n{BUTTON_WITH_VARIANT}"),
        &[(
            "external/Sources/Styles/Variant.swift",
            "public enum Variant { case primary }\n",
        )],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(parameter.package.as_deref(), Some("Styles"));
    assert_eq!(
        parameter.type_kind,
        Some(wax_contract::RegistryParameterTypeKind::Object)
    );
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn prefers_swift_enum_in_the_same_module_over_an_import() -> io::Result<()> {
    let result = discover_button_enums(
        &format!("import enum Styles.Variant\n{BUTTON_WITH_VARIANT}"),
        &[
            (
                "Sources/DesignSystem/Variant.swift",
                "public enum Variant { case primary }\n",
            ),
            (
                "Sources/Styles/Variant.swift",
                "public enum Variant { case secondary }\n",
            ),
        ],
    )?;
    let parameter = button_parameter(&result);
    assert_eq!(parameter.allowed_values, ["primary"]);
    assert_eq!(parameter.package, None);
    Ok(())
}

#[test]
fn rich_discovery_preserves_nil_literal_initializer_source_spans() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::create_dir(repo.path().join("Sources"))?;
    fs::write(
        repo.path().join("Sources/LiteralView.swift"),
        concat!(
            "import SwiftUI\r\n",
            "public struct LiteralView: View, ExpressibleByNilLiteral {\r\n",
            "    public init(nilLiteral: (\r\n",
            "        /* unit = empty ( */\r\n",
            "    )) {}\r\n",
            "    public var body: some View { Text(\"literal\") }\r\n",
            "}\r\n",
        ),
    )?;
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "literal", "symbol": "LiteralView"}]
        }))
        .expect("registry"),
    })
    .expect("discover literal view");

    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let details = result.document.components[0]
        .details
        .as_ref()
        .expect("details");
    let evidence = details.source_evidence.as_ref().expect("source evidence");
    assert_eq!(evidence.path, "Sources/LiteralView.swift");
    assert_eq!((evidence.start_line, evidence.end_line), (Some(2), Some(7)));
    let signature = details.signature.as_ref().expect("initializer signature");
    assert_eq!(
        signature.type_text.as_deref(),
        Some("public init(nilLiteral: (\r\n        /* unit = empty ( */\r\n    ))")
    );
    assert_eq!(signature.parameters.len(), 1);
    let param = &signature.parameters[0];
    assert_eq!(param.name, "nilLiteral");
    assert_eq!(
        param.type_text.as_deref(),
        Some("(\r\n        /* unit = empty ( */\r\n    )")
    );
    assert_eq!(param.required, Some(true));
    assert_eq!(param.default, None);
    assert_eq!(param.type_kind, None);
    assert_eq!(param.package.as_deref(), Some("SwiftUI"));
    Ok(())
}

fn discover_representable_fixture(
    repo: &Path,
    roots: &[&str],
) -> wax_lang_swift::DiscoverSymbolsResult {
    SwiftLanguage::new()
        .discover(&DiscoverRequest {
            request_type: DiscoverRequestType::Discover,
            api_version: WIRE_API_VERSION,
            language_id: "swift".try_into().unwrap(),
            repo_root: repo.to_string_lossy().into_owned(),
            roots: roots.iter().map(|root| (*root).to_owned()).collect(),
        })
        .expect("discover representables")
}

#[test]
fn discovers_inline_swiftui_representable_without_view_body() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let module = repo.path().join("Sources/DesignSystem");
    fs::create_dir_all(&module)?;
    fs::write(
        module.join("ActivityIndicator.swift"),
        "import SwiftUI\npublic struct ActivityIndicator: UIViewRepresentable {}\n",
    )?;

    let result = discover_representable_fixture(repo.path(), &["Sources"]);
    assert_eq!(
        result.components,
        [wax_lang_api::DiscoveredRegistrySymbol::new(
            "ActivityIndicator".to_owned(),
            Some("DesignSystem".to_owned()),
        )]
    );
    Ok(())
}

#[test]
fn discovers_representables_declared_in_platform_branches() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let module = repo.path().join("Sources/DesignSystem");
    fs::create_dir_all(&module)?;
    fs::write(
        module.join("Bridge.swift"),
        r#"import SwiftUI
#if os(iOS)
public struct InlineBridge: UIViewRepresentable {}
#elseif os(macOS)
public struct InlineBridge: NSViewRepresentable {}
#endif
#if os(iOS)
public struct ExtensionBridge {}
extension ExtensionBridge: UIViewRepresentable {}
#elseif os(macOS)
public struct ExtensionBridge {}
extension ExtensionBridge: NSViewRepresentable {}
#endif
"#,
    )?;

    let result = discover_representable_fixture(repo.path(), &["Sources"]);
    assert_eq!(result.symbols(), ["ExtensionBridge", "InlineBridge"]);
    Ok(())
}

#[test]
fn discovery_diagnostics_keep_file_order_across_parse_and_package_warnings() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    for (path, source) in [
        (
            "Sources/Alpha/Component.swift",
            "import SwiftUI\nstruct Shared: UIViewRepresentable {}\n",
        ),
        (
            "Sources/Beta/Component.swift",
            "import SwiftUI\nstruct Shared: UIViewRepresentable {}\n",
        ),
        ("Sources/Zeta/Broken.swift", "func broken( {\n"),
    ] {
        let file = repo.path().join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, source)?;
    }

    let result = discover_representable_fixture(repo.path(), &["Sources"]);
    assert_eq!(
        result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect::<Vec<_>>(),
        ["discover_package_conflict", "parse_failed"]
    );
    Ok(())
}

#[test]
fn enriches_split_platform_representable_from_the_struct_declaration() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let module = repo.path().join("Sources/DesignSystem");
    fs::create_dir_all(module.join("Platform"))?;
    fs::write(
        module.join("ActivityIndicator.swift"),
        "/// A platform progress indicator.\npublic struct ActivityIndicator {\n    public init(spinning: Bool) {}\n}\n",
    )?;
    fs::write(
        module.join("Platform/Bridges.swift"),
        "#if os(iOS)\nextension ActivityIndicator: SwiftUI.UIViewRepresentable {}\n#elseif os(macOS)\nextension ActivityIndicator: SwiftUI.NSViewRepresentable {}\n#endif\n",
    )?;

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{
                "id": "indicator",
                "symbol": "ActivityIndicator",
                "package": "DesignSystem"
            }]
        }))
        .unwrap(),
    })
    .expect("enrich platform representable");
    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(
        serde_json::to_value(details).unwrap(),
        serde_json::json!({
            "status": "complete",
            "source_evidence": {
                "path": "Sources/DesignSystem/ActivityIndicator.swift",
                "start_line": 2,
                "end_line": 4
            },
            "documentation": "A platform progress indicator.",
            "signature": {
                "type_text": "public init(spinning: Bool)",
                "parameters": [{
                    "name": "spinning",
                    "type_text": "Bool",
                    "type_kind": "boolean",
                    "required": true
                }]
            }
        })
    );
    Ok(())
}

#[test]
fn discovers_only_unambiguous_local_representable_structs() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let module = repo.path().join("Sources/DesignSystem");
    let other = repo.path().join("Sources/Other");
    let same_module_name = repo.path().join("OtherPackage/Sources/DesignSystem");
    fs::create_dir_all(&module)?;
    fs::create_dir_all(&other)?;
    fs::create_dir_all(&same_module_name)?;
    fs::write(
        module.join("Components.swift"),
        r#"import SwiftUI
public struct Bridge {}
public struct Unrelated {}
private struct Hidden: SwiftUI.NSViewRepresentable {}
public struct HiddenExtension {}
public struct Ambiguous: SwiftUI.UIViewRepresentable {}
struct Shadowed: NSViewRepresentable {}
struct Qualified: SwiftUI.NSViewControllerRepresentable {}
struct Namespace {
    struct Nested: SwiftUI.UIViewRepresentable {}
}
"#,
    )?;
    fs::write(
        module.join("LocalTypes.swift"),
        "protocol NSViewRepresentable {}\nenum Ambiguous {}\n",
    )?;
    fs::write(
        module.join("Bridges.swift"),
        r#"#if os(iOS)
extension Bridge: SwiftUI.UIViewRepresentable {}
#elseif os(macOS)
extension Bridge: SwiftUI.NSViewRepresentable {}
#endif
private extension HiddenExtension: SwiftUI.UIViewRepresentable {}
extension Namespace.Nested: SwiftUI.UIViewRepresentable {}
extension Other.Unrelated: SwiftUI.UIViewRepresentable {}
extension Foreign: SwiftUI.UIViewRepresentable {}
extension RemoteOnly: SwiftUI.UIViewRepresentable {}
"#,
    )?;
    fs::write(
        other.join("Components.swift"),
        "struct Bridge {}\nstruct Unrelated {}\nstruct Foreign {}\n",
    )?;
    fs::write(
        same_module_name.join("Components.swift"),
        "struct RemoteOnly {}\n",
    )?;

    let result = discover_representable_fixture(repo.path(), &["Sources", "OtherPackage/Sources"]);
    assert_eq!(
        result.components,
        ["Bridge", "Qualified"].map(|symbol| wax_lang_api::DiscoveredRegistrySymbol::new(
            symbol,
            Some("DesignSystem".to_owned()),
        ))
    );
    assert!(
        discover_representable_fixture(repo.path(), &["Sources/Other"])
            .components
            .is_empty()
    );
    Ok(())
}

#[test]
fn discovers_unqualified_representables_with_source_reexports() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    for (path, source) in [
        ("Exports/Exports.swift", "@_exported import SwiftUI\n"),
        ("Facade/Facade.swift", "@_exported import Exports\n"),
        ("DesignSystem/Exports.swift", "@_exported import Facade\n"),
        (
            "DesignSystem/Bridge.swift",
            "struct SiblingBridge {}\nextension SiblingBridge: UIViewControllerRepresentable {}\n",
        ),
        (
            "Feature/Bridge.swift",
            "import Facade\nstruct ImportedBridge: NSViewControllerRepresentable {}\n",
        ),
        ("Unrelated/Imports.swift", "import SwiftUI\n"),
        (
            "Unrelated/Bridge.swift",
            "struct Unproven: UIViewRepresentable {}\n",
        ),
    ] {
        let file = repo.path().join("Sources").join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, source)?;
    }

    let result = discover_representable_fixture(repo.path(), &["Sources"]);
    assert_eq!(result.symbols(), ["ImportedBridge", "SiblingBridge"]);
    assert!(
        discover_representable_fixture(repo.path(), &["Sources/Feature"])
            .components
            .is_empty()
    );
    Ok(())
}

#[test]
fn discovers_extension_qualified_with_its_own_module() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let module = repo.path().join("Sources/DesignSystem");
    fs::create_dir_all(&module)?;
    fs::write(module.join("Bridge.swift"), "struct Bridge {}\n")?;
    fs::write(
        module.join("Conformance.swift"),
        "extension DesignSystem.Bridge: SwiftUI.UIViewRepresentable {}\n",
    )?;

    let result = discover_representable_fixture(repo.path(), &["Sources"]);
    assert_eq!(result.symbols(), ["Bridge"]);
    Ok(())
}

#[test]
fn selective_import_proves_only_its_swiftui_representable_protocol() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::write(
        repo.path().join("Bridge.swift"),
        "import protocol SwiftUI.UIViewRepresentable\nstruct Bridge: UIViewRepresentable {}\nstruct Unproven: NSViewRepresentable {}\n",
    )?;
    let result = discover_representable_fixture(repo.path(), &["."]);
    assert_eq!(result.symbols(), ["Bridge"]);
    Ok(())
}

#[test]
fn representable_details_keep_partial_evidence_and_ignore_damaged_extensions() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::write(
        repo.path().join("Bridge.swift"),
        r#"struct Synthesized: SwiftUI.UIViewRepresentable {}
struct Damaged {}
extension Damaged: SwiftUI.NSViewRepresentable {
    let broken = )
}
"#,
    )?;

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec![".".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [
                {"id": "synthesized", "symbol": "Synthesized"},
                {"id": "damaged", "symbol": "Damaged"}
            ]
        }))
        .unwrap(),
    })
    .expect("enrich with malformed extension");
    let details = serde_json::to_value(&result.document.components).unwrap();
    assert_eq!(details[0]["details"]["status"], "partial");
    assert_eq!(details[0]["details"]["source_evidence"]["start_line"], 1);
    assert_eq!(
        details[0]["details"]["field_gaps"][0]["field"],
        "signature.parameters"
    );
    assert_eq!(details[1]["details"]["status"], "unavailable");
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    Ok(())
}
