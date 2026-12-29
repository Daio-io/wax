//! Cross-pack enrichment parity for React, Compose, and Swift rich discovery.
//!
//! Parser packs must expose the same enrichment semantics: complete direct API
//! facts when declarations are local, and the same attachment/deprecation shape.
//! The legacy `basic` pack does not support registry discovery
//! (`WireErrorCode::DiscoverUnsupported`); engines fall back to symbol-only
//! discovery when `registry_details_v1` is false.
//!
//! End-to-end publish/merge → `wax search` / `wax component|token` coverage for
//! each parser pack lives at the CLI binary seam in
//! `wax-cli/tests/pack_search_integration.rs`. Cross-pack merge → search/detail
//! without the CLI binary is covered in
//! `wax-core/tests/cross_pack_registry_search.rs`.

use serde_json::json;
use std::io::Cursor;
use std::path::PathBuf;
use wax_contract::{RegistryDocument, RegistryExtractionStatus, RegistrySourceKind};
use wax_lang_api::{
    DiscoverRegistryRequest, WIRE_API_VERSION, WireErrorCode, WirePackHandler, WirePackResponse,
    serve_one,
};
use wax_lang_basic::BasicWireHandler;
use wax_lang_compose::discover_registry_details as compose_details;
use wax_lang_react::discover_registry_details as react_details;
use wax_lang_swift::discover_registry_details as swift_details;

fn react_fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../wax-lang-react/tests/fixtures/discover")
}

fn compose_fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../wax-lang-compose/tests/fixtures/discover")
}

fn swift_fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../wax-lang-swift/tests/fixtures/rich-discover")
}

#[derive(Debug)]
struct PackEnrichment {
    language: &'static str,
    status: RegistryExtractionStatus,
    documentation: Option<String>,
    parameter_count: usize,
    parameter_description: Option<String>,
    enum_values: Vec<String>,
    best_practices: Vec<String>,
    deprecation_message: Option<String>,
    examples: Vec<String>,
}

fn enrich_react() -> PackEnrichment {
    let registry: RegistryDocument = serde_json::from_value(json!({
        "schema_version": 1,
        "components": [{
            "id": "react.rich-button",
            "symbol": "RichButton",
            "package": "@acme/design-system"
        }]
    }))
    .unwrap();
    let result = react_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: react_fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/src".to_owned()],
        registry,
    })
    .expect("react enrichment");
    summarize("react", &result.document)
}

fn enrich_compose() -> PackEnrichment {
    let registry: RegistryDocument = serde_json::from_value(json!({
        "schema_version": 1,
        "components": [{
            "id": "compose.rich-button",
            "symbol": "RichButton",
            "package": "com.example.ds"
        }]
    }))
    .unwrap();
    let result = compose_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "compose".try_into().unwrap(),
        repo_root: compose_fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/src/main/kotlin".to_owned()],
        registry,
    })
    .expect("compose enrichment");
    summarize("compose", &result.document)
}

fn enrich_swift() -> PackEnrichment {
    let registry: RegistryDocument = serde_json::from_value(json!({
        "schema_version": 1,
        "components": [{
            "id": "swift.rich-button",
            "symbol": "RichButton",
            "package": "AcmeDesignSystem"
        }]
    }))
    .unwrap();
    let result = swift_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: swift_fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/Sources".to_owned()],
        registry,
    })
    .expect("swift enrichment");
    summarize("swift", &result.document)
}

fn summarize(language: &'static str, document: &RegistryDocument) -> PackEnrichment {
    let details = document.components[0]
        .details
        .as_ref()
        .expect("enriched component");
    let parameters = details
        .signature
        .as_ref()
        .map(|signature| signature.parameters.as_slice())
        .unwrap_or_default();
    let enum_parameter = parameters
        .iter()
        .find(|parameter| !parameter.allowed_values.is_empty())
        .expect("enum parameter");
    PackEnrichment {
        language,
        status: details.status,
        documentation: details.documentation.clone(),
        parameter_count: parameters.len(),
        parameter_description: enum_parameter.description.clone(),
        enum_values: enum_parameter.allowed_values.to_vec(),
        best_practices: details
            .best_practices
            .iter()
            .map(|practice| practice.description.clone())
            .collect(),
        deprecation_message: details
            .deprecation
            .as_ref()
            .and_then(|deprecation| deprecation.message.clone()),
        examples: details
            .attachments
            .iter()
            .filter(|attachment| attachment.kind == RegistrySourceKind::Example)
            .map(|attachment| attachment.content.clone())
            .collect(),
    }
}

#[test]
fn parser_packs_share_rich_button_enrichment_semantics() {
    let packs = [enrich_react(), enrich_compose(), enrich_swift()];

    let expected = [
        ("Use ActionButton instead.", r#"<Button tone="quiet" />"#),
        (
            "Prefer ActionButton instead.",
            r#"RichButton(text = "Go") {}"#,
        ),
        (
            "Use ActionButton instead.",
            "RichButton(tone: .quiet, disabled: false)\n- Guidance: Example-only guidance.",
        ),
    ];

    for (pack, (deprecation, example)) in packs.iter().zip(expected) {
        assert_eq!(
            pack.status,
            RegistryExtractionStatus::Complete,
            "{} enrichment should be complete for directly declared API facts",
            pack.language
        );
        assert_eq!(
            pack.documentation.as_deref(),
            Some("A button used for important actions."),
            "{} should extract the shared documentation sentence",
            pack.language
        );
        assert!(
            pack.parameter_count >= 2,
            "{} should extract at least two direct parameters",
            pack.language
        );
        assert!(
            pack.parameter_description
                .as_deref()
                .is_some_and(|description| !description.is_empty()),
            "{} should describe its enum parameter",
            pack.language
        );
        assert_eq!(
            pack.enum_values.len(),
            2,
            "{} should extract both enum values",
            pack.language
        );
        assert_eq!(
            pack.best_practices,
            ["Prefer touch-first controls.", "Keep labels concise."],
            "{} should join wrapped guidance and preserve item order",
            pack.language
        );
        assert_eq!(
            pack.deprecation_message.as_deref(),
            Some(deprecation),
            "{} should surface the declared deprecation message",
            pack.language
        );
        assert_eq!(
            pack.examples,
            [example],
            "{} should preserve literal example content",
            pack.language
        );
    }

    for pack in &packs[1..] {
        assert_eq!(
            pack.parameter_description, packs[0].parameter_description,
            "{} should match React's enum parameter description",
            pack.language
        );
        assert_eq!(
            pack.enum_values, packs[0].enum_values,
            "{} should match React's enum values",
            pack.language
        );
    }
}

fn assert_discover_unsupported(output: &[u8]) {
    let line = std::str::from_utf8(output).expect("utf8").trim();
    let response: WirePackResponse = serde_json::from_str(line).expect("wire response");
    match response {
        WirePackResponse::Error {
            code, language_id, ..
        } => {
            assert_eq!(code, WireErrorCode::DiscoverUnsupported);
            assert_eq!(language_id.as_str(), "basic");
        }
        other => panic!("expected discover_unsupported, got {other:?}"),
    }
}

#[test]
fn basic_pack_discovery_path_returns_discover_unsupported() {
    let handler = BasicWireHandler::new();

    let mut symbol_output = Vec::new();
    serve_one(
        Cursor::new(
            r#"{"type":"discover","api_version":1,"language_id":"basic","repo_root":"/tmp/repo","roots":["src"]}
"#,
        ),
        &mut symbol_output,
        &handler,
    )
    .expect("serve symbol discover");
    assert_discover_unsupported(&symbol_output);

    let mut rich_output = Vec::new();
    serve_one(
        Cursor::new(
            r#"{"type":"discover_registry","api_version":1,"language_id":"basic","repo_root":"/tmp/repo","roots":["src"],"registry":{"schema_version":1,"components":[]}}
"#,
        ),
        &mut rich_output,
        &handler,
    )
    .expect("serve rich discover");
    assert_discover_unsupported(&rich_output);

    assert!(!handler.registry_details_v1());
    assert_eq!(
        serde_json::to_value(WireErrorCode::DiscoverUnsupported).unwrap(),
        json!("discover_unsupported")
    );
}

#[test]
fn parser_packs_share_sibling_enum_enrichment_semantics() {
    let repo = tempfile::tempdir().unwrap();
    let compose_root = repo.path().join("kotlin");
    let swift_root = repo.path().join("Sources/DesignSystem");
    let react_root = repo.path().join("react");
    std::fs::create_dir_all(&compose_root).unwrap();
    std::fs::create_dir_all(&swift_root).unwrap();
    std::fs::create_dir_all(&react_root).unwrap();
    std::fs::write(
        compose_root.join("RichButton.kt"),
        "package acme\n\n@Composable\nfun RichButton(variant: Variant) {}\n",
    )
    .unwrap();
    std::fs::write(
        compose_root.join("Variant.kt"),
        "package acme\n\nenum class Variant { primary, secondary }\n",
    )
    .unwrap();
    std::fs::write(
        swift_root.join("RichButton.swift"),
        r#"import SwiftUI

public struct RichButton: View {
    public init(variant: Variant) {}
    public var body: some View { EmptyView() }
}
"#,
    )
    .unwrap();
    std::fs::write(
        swift_root.join("Variant.swift"),
        "public enum Variant { case primary, secondary }\n",
    )
    .unwrap();
    std::fs::write(react_root.join("package.json"), r#"{"name":"@acme/ui"}"#).unwrap();
    std::fs::write(
        react_root.join("RichButton.tsx"),
        r#"import type { Variant } from './Variant';

export function RichButton({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}
"#,
    )
    .unwrap();
    std::fs::write(
        react_root.join("Variant.ts"),
        "export type Variant = 'primary' | 'secondary';\n",
    )
    .unwrap();

    let request = |language: &str, root: &str, package: &str| DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: language.try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec![root.to_owned()],
        registry: serde_json::from_value(json!({
            "schema_version": 1,
            "components": [{"id": "button", "symbol": "RichButton", "package": package}]
        }))
        .unwrap(),
    };
    let compose = compose_details(&request("compose", "kotlin", "acme")).unwrap();
    let swift = swift_details(&request("swift", "Sources", "DesignSystem")).unwrap();
    let react = react_details(&request("react", "react", "@acme/ui")).unwrap();
    for document in [compose.document, swift.document, react.document] {
        let details = document.components[0].details.as_ref().unwrap();
        assert_eq!(details.status, RegistryExtractionStatus::Complete);
        let parameter = &details.signature.as_ref().unwrap().parameters[0];
        assert_eq!(
            parameter.type_kind,
            Some(wax_contract::RegistryParameterTypeKind::Enum)
        );
        assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    }
}

#[test]
fn parser_packs_share_missing_declaration_rediscovery_semantics() {
    let cases = [
        (
            "compose",
            "kt",
            "@Composable\nfun Broken(",
            "/** Fresh documentation. */\n@Composable\nfun Healthy() {}",
            "no matching directly declared Compose declaration was observed",
        ),
        (
            "react",
            "tsx",
            "export const Broken = (",
            "/** Fresh documentation. */\nexport function Healthy() { return <span />; }",
            "no matching exported React component declaration was observed",
        ),
        (
            "swift",
            "swift",
            "public struct Broken: View {\n",
            "/// Fresh documentation.\npublic struct Healthy: View {\n public init() {}\n public var body: some View { EmptyView() }\n}",
            "no matching public Swift View or function declaration was observed",
        ),
    ];

    for (language, extension, broken, healthy, reason) in cases {
        let repo = tempfile::tempdir().unwrap();
        let broken_path = format!("Broken.{extension}");
        std::fs::write(repo.path().join(&broken_path), broken).unwrap();
        std::fs::write(repo.path().join(format!("Healthy.{extension}")), healthy).unwrap();

        let prior = json!({
            "status": "partial",
            "documentation": "Prior documentation.",
            "source_evidence": {"path": broken_path, "start_line": 2, "end_line": 3},
            "signature": {"type_text": "Prior signature"},
            "custom_facts": {"reviewed": true}
        });
        let mut unrelated = prior.clone();
        unrelated["source_evidence"]["path"] = json!(format!("Other.{extension}"));
        let mut no_evidence = unrelated.clone();
        no_evidence
            .as_object_mut()
            .unwrap()
            .remove("source_evidence");
        let request = DiscoverRegistryRequest {
            api_version: WIRE_API_VERSION,
            language_id: language.try_into().unwrap(),
            repo_root: repo.path().to_string_lossy().into_owned(),
            roots: vec![".".to_owned()],
            registry: serde_json::from_value(json!({
                "schema_version": 1,
                "components": [
                    {"id": "broken", "symbol": "Broken", "details": prior},
                    {"id": "other", "symbol": "Other", "details": unrelated},
                    {"id": "pathless", "symbol": "Pathless", "details": no_evidence},
                    {"id": "unknown", "symbol": "Unknown"},
                    {"id": "healthy", "symbol": "Healthy", "details": unrelated}
                ]
            }))
            .unwrap(),
        };
        let rediscover = || match language {
            "compose" => compose_details(&request).unwrap(),
            "react" => react_details(&request).unwrap(),
            "swift" => swift_details(&request).unwrap(),
            _ => unreachable!(),
        };

        let damaged = rediscover();
        assert!(
            damaged.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == "parse_failed"
                    && diagnostic
                        .location
                        .as_ref()
                        .is_some_and(|location| location.file == broken_path)
            }),
            "{language}: expected a diagnostic for {broken_path}"
        );
        let mut stale = prior;
        stale["status"] = json!("stale");
        let unavailable = json!({
            "status": "unavailable",
            "field_gaps": [{"field": "source_evidence", "reason": reason}]
        });
        let details = |document: &RegistryDocument, index: usize| {
            serde_json::to_value(&document.components[index].details).unwrap()
        };
        assert_eq!(details(&damaged.document, 0), stale, "{language}");
        assert_eq!(details(&damaged.document, 1), unrelated, "{language}");
        assert_eq!(details(&damaged.document, 2), no_evidence, "{language}");
        assert_eq!(details(&damaged.document, 3), unavailable, "{language}");
        assert_eq!(
            details(&damaged.document, 4)["documentation"],
            "Fresh documentation.",
            "{language}"
        );

        std::fs::remove_file(repo.path().join(broken_path)).unwrap();
        let clean = rediscover();
        assert!(
            clean.diagnostics.is_empty(),
            "{language}: {:?}",
            clean.diagnostics
        );
        for index in 0..4 {
            assert_eq!(details(&clean.document, index), unavailable, "{language}");
        }
    }
}
