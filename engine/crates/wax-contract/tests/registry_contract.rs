use std::collections::BTreeSet;

use wax_contract::{
    RegistryDetailResponse, RegistryDocument, RegistryEntryKind, RegistryError,
    RegistryExtractionStatus, RegistryLookupError, RegistryLookupErrorCode,
    RegistryParameterTypeKind, RegistrySearchResponse, RegistrySnapshotRef, TokenCategory,
    registry_from_json, registry_to_json,
};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/registry-search/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {path}: {err}"))
}

fn registry_schema() -> jsonschema::Validator {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/registry.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn search_schema() -> jsonschema::Validator {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/registry-search.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn detail_schema() -> jsonschema::Validator {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/registry-detail.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn lookup_error_schema() -> jsonschema::Validator {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/registry-lookup-error.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn assert_schema_valid(validator: &jsonschema::Validator, value: &serde_json::Value) {
    let errors = validator
        .iter_errors(value)
        .map(|error| error.to_string())
        .collect::<Vec<_>>();
    assert!(
        errors.is_empty(),
        "expected schema acceptance, got: {errors:?}\nvalue={value}"
    );
}

fn assert_schema_invalid(validator: &jsonschema::Validator, value: &serde_json::Value) {
    assert!(
        validator.iter_errors(value).next().is_some(),
        "expected schema rejection\nvalue={value}"
    );
}

#[test]
fn registry_details_roundtrip_uses_details_field() {
    let input = serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "button",
            "symbol": "Button",
            "details": {
                "status": "complete",
                "documentation": "Primary action"
            }
        }]
    });

    let document = registry_from_json(&input.to_string()).expect("details should deserialize");
    assert_eq!(
        document.components[0]
            .details
            .as_ref()
            .and_then(|details| details.documentation.as_deref()),
        Some("Primary action")
    );

    let encoded = serde_json::to_value(&document).expect("details should serialize");
    assert_eq!(
        encoded["components"][0]["details"],
        input["components"][0]["details"]
    );
    assert!(encoded["components"][0].get("extracted").is_none());
    assert_schema_valid(&registry_schema(), &encoded);
}

#[test]
fn legacy_extracted_field_is_read_as_details_and_published_as_details() {
    let input = serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "button",
            "symbol": "Button",
            "extracted": {"status": "partial", "documentation": "Legacy docs"}
        }],
        "tokens": [{
            "id": "color-primary",
            "key": "color.primary",
            "category": "color",
            "extracted": {"status": "complete", "documentation": "Legacy token docs"}
        }]
    });

    let document = registry_from_json(&input.to_string()).expect("legacy registry should load");
    assert_eq!(
        document.components[0]
            .details
            .as_ref()
            .unwrap()
            .documentation
            .as_deref(),
        Some("Legacy docs")
    );
    assert_eq!(
        document.tokens[0]
            .details
            .as_ref()
            .unwrap()
            .documentation
            .as_deref(),
        Some("Legacy token docs")
    );

    let encoded = serde_json::to_value(&document).expect("legacy registry should serialize");
    assert!(encoded["components"][0].get("extracted").is_none());
    assert!(encoded["tokens"][0].get("extracted").is_none());
    assert_eq!(encoded["components"][0]["details"]["status"], "partial");
    assert_eq!(encoded["tokens"][0]["details"]["status"], "complete");
}

#[test]
fn legacy_and_enriched_registry_roundtrip() {
    let component_only = registry_from_json(&fixture("legacy-component-only.json"))
        .expect("component-only registry should load");
    assert_eq!(component_only.schema_version, 1);
    assert_eq!(component_only.components.len(), 2);
    assert!(component_only.tokens.is_empty());
    assert!(component_only.components[0].metadata.is_none());
    assert!(component_only.components[0].details.is_none());
    assert_eq!(
        component_only.components[1].package.as_deref(),
        Some("com.acme.design")
    );

    let with_tokens = registry_from_json(&fixture("legacy-with-tokens.json"))
        .expect("token-bearing registry should load");
    let categories = with_tokens
        .tokens
        .iter()
        .map(|token| token.category)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        categories,
        BTreeSet::from([
            TokenCategory::Color,
            TokenCategory::Spacing,
            TokenCategory::Typography,
            TokenCategory::Radius,
            TokenCategory::Elevation,
            TokenCategory::Unknown,
        ])
    );
    assert_eq!(with_tokens.tokens[1].value.as_deref(), Some("16"));

    let enriched = registry_from_json(&fixture("enriched-registry.json"))
        .expect("enriched registry should load");
    assert_eq!(
        enriched
            .extra
            .get("publisher_note")
            .and_then(|v| v.as_str()),
        Some("root extension")
    );
    assert_eq!(
        enriched.extra.get("system_id").and_then(|v| v.as_str()),
        Some("acme-ds")
    );
    let button = &enriched.components[0];
    assert_eq!(
        button.extra.get("legacy_flag"),
        Some(&serde_json::json!(true))
    );
    let metadata = button.metadata.as_ref().expect("metadata");
    assert_eq!(metadata.description, None);
    assert_eq!(metadata.tags, vec!["action", "form"]);
    assert_eq!(
        metadata.extra.get("author").and_then(|v| v.as_str()),
        Some("design-system")
    );
    assert_eq!(metadata.sources.len(), 3);
    let details = button.details.as_ref().expect("details");
    assert_eq!(details.status, RegistryExtractionStatus::Partial);
    let parameters = &details.signature.as_ref().expect("signature").parameters;
    assert_eq!(
        parameters[0].type_kind,
        Some(RegistryParameterTypeKind::Enum)
    );
    assert_eq!(
        parameters[0].description.as_deref(),
        Some("Visual density.")
    );
    assert_eq!(parameters[0].allowed_values, ["Compact", "Comfortable"]);
    assert_eq!(
        parameters[3].extra.get("type"),
        Some(&serde_json::json!("legacy-string"))
    );
    assert_eq!(details.best_practices.len(), 2);
    assert_eq!(
        details.best_practices[0].extra.get("source"),
        Some(&serde_json::json!("design-guidelines"))
    );
    assert_eq!(details.field_gaps.len(), 1);
    assert_eq!(
        details
            .extra
            .get("extractor_version")
            .and_then(|v| v.as_str()),
        Some("1.2.3")
    );
    assert_eq!(
        enriched.tokens[0].extra.get("token_ext"),
        Some(&serde_json::json!(1))
    );

    for name in [
        "legacy-component-only.json",
        "legacy-with-tokens.json",
        "enriched-registry.json",
    ] {
        let document = registry_from_json(&fixture(name)).unwrap();
        let encoded = registry_to_json(&document).expect("encode");
        let round_tripped = registry_from_json(&encoded).expect("re-parse");
        assert_eq!(
            round_tripped, document,
            "{name} must survive a lossless typed round trip"
        );
        let encoded_value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_schema_valid(&registry_schema(), &encoded_value);
    }

    let enriched_json: serde_json::Value =
        serde_json::from_str(&registry_to_json(&enriched).unwrap()).unwrap();
    assert_eq!(enriched_json["publisher_note"], "root extension");
    assert_eq!(enriched_json["components"][0]["legacy_flag"], true);
    assert_eq!(
        enriched_json["components"][0]["metadata"]["author"],
        "design-system"
    );
    assert_eq!(
        enriched_json["components"][0]["details"]["extractor_version"],
        "1.2.3"
    );
    assert_eq!(enriched_json["tokens"][0]["token_ext"], 1);
}

#[test]
fn structured_parameter_and_guidance_validate() {
    let valid = serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "button",
            "symbol": "Button",
            "details": {
                "status": "complete",
                "signature": {
                    "parameters": [{
                        "name": "size",
                        "type_kind": "enum",
                        "allowed_values": ["small", "large"],
                        "description": "Visual size"
                    }]
                },
                "best_practices": [{"description": "Use one primary action"}]
            }
        }]
    });
    registry_from_json(&valid.to_string()).expect("structured facts should validate");
    assert_schema_valid(&registry_schema(), &valid);

    let invalid_cases = [
        (
            "empty parameter package",
            serde_json::json!({"package": ""}),
            "components[0].details.signature.parameters[0].package",
        ),
        (
            "empty parameter description",
            serde_json::json!({"description": ""}),
            "components[0].details.signature.parameters[0].description",
        ),
        (
            "empty allowed value",
            serde_json::json!({"type_kind": "enum", "allowed_values": [""]}),
            "components[0].details.signature.parameters[0].allowed_values[0]",
        ),
        (
            "duplicate allowed value",
            serde_json::json!({"type_kind": "enum", "allowed_values": ["small", "small"]}),
            "components[0].details.signature.parameters[0].allowed_values[1]",
        ),
        (
            "allowed values on non-enum",
            serde_json::json!({"type_kind": "string", "allowed_values": ["small"]}),
            "components[0].details.signature.parameters[0].allowed_values",
        ),
        (
            "enum without allowed values",
            serde_json::json!({"type_kind": "enum"}),
            "components[0].details.signature.parameters[0].allowed_values",
        ),
    ];

    for (case, mut parameter, expected_field) in invalid_cases {
        parameter["name"] = serde_json::json!("value");
        let input = serde_json::json!({
            "schema_version": 1,
            "components": [{
                "id": "button",
                "symbol": "Button",
                "details": {
                    "status": "complete",
                    "signature": {"parameters": [parameter]}
                }
            }]
        });
        let error = registry_from_json(&input.to_string()).expect_err(case);
        assert!(
            matches!(error, RegistryError::ContractViolation { ref field, .. } if field == expected_field),
            "case: {case}; error: {error}"
        );
        assert_schema_invalid(&registry_schema(), &input);
    }

    let empty_guidance = serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "button",
            "symbol": "Button",
            "details": {
                "status": "complete",
                "best_practices": [{"description": ""}]
            }
        }]
    });
    let error = registry_from_json(&empty_guidance.to_string())
        .expect_err("empty best-practice description must fail");
    assert!(matches!(
        error,
        RegistryError::ContractViolation { field, .. }
            if field == "components[0].details.best_practices[0].description"
    ));
    assert_schema_invalid(&registry_schema(), &empty_guidance);
}

#[test]
fn parameter_package_roundtrips_as_a_typed_field() {
    let input = serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "button",
            "symbol": "Button",
            "details": {
                "status": "complete",
                "signature": {
                    "parameters": [{
                        "name": "props",
                        "type_text": "ImportedProps",
                        "package": "com.acme"
                    }]
                }
            }
        }]
    });

    let document = registry_from_json(&input.to_string()).expect("parameter package should load");
    let parameter = &document.components[0]
        .details
        .as_ref()
        .unwrap()
        .signature
        .as_ref()
        .unwrap()
        .parameters[0];
    assert_eq!(parameter.package.as_deref(), Some("com.acme"));

    let encoded = serde_json::to_value(&document).expect("parameter package should serialize");
    assert_eq!(encoded, input);
    assert_schema_valid(&registry_schema(), &encoded);
}

#[test]
fn malformed_known_fields_and_duplicate_ids_fail() {
    let err = registry_from_json(r#"{"schema_version":1,"components":[{"id":"a","symbol":1}]}"#)
        .expect_err("symbol must be a string");
    assert!(matches!(err, RegistryError::InvalidJson(_)));

    for malformed_parameter in [
        serde_json::json!({"name": "size", "type_kind": "choice"}),
        serde_json::json!({"name": "size", "allowed_values": "small"}),
        serde_json::json!({"name": "size", "description": false}),
    ] {
        let input = serde_json::json!({
            "schema_version": 1,
            "components": [{
                "id": "button",
                "symbol": "Button",
                "details": {
                    "status": "complete",
                    "signature": {"parameters": [malformed_parameter]}
                }
            }]
        });
        let err = registry_from_json(&input.to_string())
            .expect_err("malformed structured parameter field must fail");
        assert!(matches!(err, RegistryError::InvalidJson(_)));
    }

    let err = registry_from_json(r#"{"schema_version":2,"components":[{"id":"a","symbol":"A"}]}"#)
        .expect_err("schema_version must remain 1");
    assert!(matches!(
        err,
        RegistryError::UnsupportedSchemaVersion {
            found: 2,
            supported: 1
        }
    ));

    let err = registry_from_json(
        r#"{
            "schema_version": 1,
            "components": [
                {"id":"dup","symbol":"A"},
                {"id":"dup","symbol":"B"}
            ]
        }"#,
    )
    .expect_err("duplicate component ids must fail");
    assert!(matches!(
        err,
        RegistryError::ContractViolation { field, .. } if field.contains("components")
    ));

    let err = registry_from_json(
        r#"{
            "schema_version": 1,
            "tokens": [
                {"id":"dup","key":"a","category":"color"},
                {"id":"dup","key":"b","category":"spacing"}
            ]
        }"#,
    )
    .expect_err("duplicate token ids must fail");
    assert!(matches!(
        err,
        RegistryError::ContractViolation { field, .. } if field.contains("tokens")
    ));
}

#[test]
fn token_only_lookup_document_is_valid() {
    let document =
        registry_from_json(&fixture("token-only.json")).expect("token-only registry should load");
    assert!(document.components.is_empty());
    assert_eq!(document.tokens.len(), 1);
    let encoded = registry_to_json(&document).unwrap();
    let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_schema_valid(&registry_schema(), &value);
}

#[test]
fn search_detail_and_error_json_match_schemas_and_preserve_extensions() {
    let search = RegistrySearchResponse {
        schema_version: 1,
        query: "buton".to_owned(),
        filters: wax_contract::RegistrySearchFilters {
            kind: Some(RegistryEntryKind::Component),
            language: Some(wax_contract::LanguageId::try_from("compose").unwrap()),
            limit: 20,
            extra: [("client".to_owned(), serde_json::json!("agent"))]
                .into_iter()
                .collect(),
        },
        snapshots: vec![RegistrySnapshotRef {
            source: "file:./.wax/compose.registry.json".to_owned(),
            language: wax_contract::LanguageId::try_from("compose").unwrap(),
            digest: "a".repeat(64),
            system_id: Some("acme-ds".to_owned()),
            git_commit: None,
            extra: Default::default(),
        }],
        results: vec![wax_contract::RegistrySearchResult {
            snapshot: RegistrySnapshotRef {
                source: "file:./.wax/compose.registry.json".to_owned(),
                language: wax_contract::LanguageId::try_from("compose").unwrap(),
                digest: "a".repeat(64),
                system_id: None,
                git_commit: Some("abc123".to_owned()),
                extra: Default::default(),
            },
            kind: RegistryEntryKind::Component,
            id: "ds.button".to_owned(),
            label: "Button".to_owned(),
            summary: "Primary action control".to_owned(),
            aliases: vec!["ActionButton".to_owned()],
            tags: vec!["action".to_owned(), "control".to_owned()],
            extraction_status: Some(RegistryExtractionStatus::Partial),
            extra: [("score_hint".to_owned(), serde_json::json!(0.91))]
                .into_iter()
                .collect(),
        }],
        diagnostics: vec![],
        extra: [("trace_id".to_owned(), serde_json::json!("t-1"))]
            .into_iter()
            .collect(),
    };
    let search_value = serde_json::to_value(&search).unwrap();
    assert_eq!(search_value["filters"]["client"], "agent");
    assert_eq!(search_value["results"][0]["aliases"][0], "ActionButton");
    assert_eq!(search_value["results"][0]["tags"][0], "action");
    assert_eq!(search_value["results"][0]["score_hint"], 0.91);
    assert_eq!(search_value["trace_id"], "t-1");
    assert_schema_valid(&search_schema(), &search_value);

    let document = registry_from_json(&fixture("enriched-registry.json")).unwrap();
    let detail = RegistryDetailResponse {
        schema_version: 1,
        snapshot: RegistrySnapshotRef {
            source: "git:https://example.com/ds.git".to_owned(),
            language: wax_contract::LanguageId::try_from("compose").unwrap(),
            digest: "b".repeat(64),
            system_id: Some("acme-ds".to_owned()),
            git_commit: Some("deadbeef".to_owned()),
            extra: Default::default(),
        },
        kind: RegistryEntryKind::Component,
        entry: serde_json::to_value(&document.components[0]).unwrap(),
        extra: [("request_id".to_owned(), serde_json::json!("r-1"))]
            .into_iter()
            .collect(),
    };
    let detail_value = serde_json::to_value(&detail).unwrap();
    assert_eq!(detail_value["request_id"], "r-1");
    assert_eq!(detail_value["entry"]["legacy_flag"], true);
    assert_schema_valid(&detail_schema(), &detail_value);

    let error = RegistryLookupError {
        code: RegistryLookupErrorCode::AmbiguousEntry,
        message: "multiple entries matched ds.button".to_owned(),
        diagnostics: vec![],
        extra: [("candidates".to_owned(), serde_json::json!(2))]
            .into_iter()
            .collect(),
    };
    let error_value = serde_json::to_value(&error).unwrap();
    assert_eq!(error_value["code"], "ambiguous_entry");
    assert_eq!(error_value["candidates"], 2);
    assert_schema_valid(&lookup_error_schema(), &error_value);

    for code in [
        RegistryLookupErrorCode::InvalidArgument,
        RegistryLookupErrorCode::SourceNotFound,
        RegistryLookupErrorCode::InvalidRegistry,
        RegistryLookupErrorCode::OfflineCacheMiss,
        RegistryLookupErrorCode::LockedSnapshotUnavailable,
        RegistryLookupErrorCode::AmbiguousEntry,
        RegistryLookupErrorCode::EntryNotFound,
        RegistryLookupErrorCode::SnapshotMismatch,
    ] {
        let value = serde_json::to_value(RegistryLookupError {
            code,
            message: "x".to_owned(),
            diagnostics: vec![],
            extra: Default::default(),
        })
        .unwrap();
        assert_schema_valid(&lookup_error_schema(), &value);
    }
}

#[test]
fn snapshot_schema_requires_language_identity() {
    let snapshot_without_language = serde_json::json!({
        "source": "file:./.wax/compose.registry.json",
        "digest": "a".repeat(64)
    });
    assert!(
        search_schema()
            .iter_errors(&serde_json::json!({
                "schema_version": 1,
                "query": "button",
                "filters": {"limit": 10},
                "snapshots": [snapshot_without_language],
                "results": []
            }))
            .next()
            .is_some()
    );
}

#[test]
fn registry_document_type_is_usable_for_later_phases() {
    let _: fn(&str) -> Result<RegistryDocument, RegistryError> = registry_from_json;
    let _: fn(&RegistryDocument) -> Result<String, RegistryError> = registry_to_json;
}

#[test]
fn existing_language_pack_registry_fixture_still_loads() {
    let path = format!(
        "{}/../../crates/wax-lang-basic/tests/fixtures/small/design-system/registry.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {path}: {err}"));
    let document = registry_from_json(&raw).expect("legacy pack fixture should load");
    assert!(!document.components.is_empty());
    assert!(!document.tokens.is_empty());
}

#[test]
fn token_package_is_optional_and_nonempty_in_registry_v1() {
    let mut input = serde_json::json!({
        "schema_version": 1,
        "tokens": [
            {"id": "scoped", "key": "blue.blue9", "category": "color", "package": "@radix-ui/colors"},
            {"id": "legacy", "key": "Colors.blue", "category": "color"}
        ]
    });
    let registry = registry_from_json(&input.to_string()).unwrap();
    assert_eq!(
        registry.tokens[0].package.as_deref(),
        Some("@radix-ui/colors")
    );
    assert_eq!(registry.tokens[1].package, None);
    let output: serde_json::Value =
        serde_json::from_str(&registry_to_json(&registry).unwrap()).unwrap();
    assert_eq!(output, input);
    assert_schema_valid(&registry_schema(), &output);

    for invalid in [serde_json::json!(""), serde_json::Value::Null] {
        input["tokens"][0]["package"] = invalid;
        assert_schema_invalid(&registry_schema(), &input);
        assert!(registry_from_json(&input.to_string()).is_err());
    }
}

#[test]
fn css_variant_links_roundtrip_in_authored_order_and_validate() {
    let input = serde_json::json!({
        "schema_version": 1,
        "tokens": [
            {"id": "css.blue", "key": "var(--blue-9)", "category": "color", "css_variants": ["light", "dark"]},
            {"id": "light", "key": "blue.blue9", "category": "color", "package": "@radix-ui/colors", "value": "#0090ff"},
            {"id": "dark", "key": "blueDark.blue9", "category": "color", "value": "#0090ff"}
        ]
    });
    let roundtrip = |input: &serde_json::Value| {
        let document = registry_from_json(&input.to_string()).unwrap();
        serde_json::to_value(document).unwrap()
    };
    assert_eq!(roundtrip(&input), input);
    assert_schema_valid(&registry_schema(), &input);

    let mut empty = input.clone();
    empty["tokens"][0]["css_variants"] = serde_json::json!([]);
    assert!(roundtrip(&empty)["tokens"][0].get("css_variants").is_none());

    for malformed in [
        serde_json::json!("light"),
        serde_json::json!([1]),
        serde_json::Value::Null,
    ] {
        let mut invalid = input.clone();
        invalid["tokens"][0]["css_variants"] = malformed;
        assert_schema_invalid(&registry_schema(), &invalid);
        assert!(matches!(
            registry_from_json(&invalid.to_string()),
            Err(RegistryError::InvalidJson(_))
        ));
    }

    for (index, field, value) in [
        (0, "css_variants", serde_json::json!(["light", "light"])),
        (0, "css_variants", serde_json::json!([""])),
        (0, "css_variants", serde_json::json!(["missing"])),
        (0, "css_variants", serde_json::json!(["css.blue"])),
        (0, "key", serde_json::json!("var( --blue-9)")),
        (0, "key", serde_json::json!("var(--bl\\ue-9)")),
        (0, "key", serde_json::json!("var(--)")),
        (0, "package", serde_json::json!("@radix-ui/colors")),
        (0, "value", serde_json::json!("#0090ff")),
        (1, "category", serde_json::json!("spacing")),
        (1, "value", serde_json::json!(" ")),
    ] {
        let mut invalid = input.clone();
        invalid["tokens"][index][field] = value;
        if field == "css_variants"
            && matches!(invalid["tokens"][0][field][0].as_str(), Some("light" | ""))
        {
            assert_schema_invalid(&registry_schema(), &invalid);
        }
        assert!(
            matches!(
                registry_from_json(&invalid.to_string()),
                Err(RegistryError::ContractViolation { .. })
            ),
            "{invalid}"
        );
    }

    let mut invalid = input;
    let light = invalid["tokens"][1].as_object_mut().unwrap();
    light.remove("value");
    assert!(registry_from_json(&invalid.to_string()).is_err());
    invalid["tokens"][1] = serde_json::json!({
        "id": "light", "key": "var(--other)", "category": "color", "css_variants": ["dark"]
    });
    assert!(registry_from_json(&invalid.to_string()).is_err());
}

#[test]
fn swift_module_exports_require_complete_named_evidence() {
    let schema = registry_schema();
    for evidence in [
        serde_json::json!({"Design": {"symbols": ["Button"], "reexports": ["Base"]}}),
        serde_json::json!({"Empty": {"symbols": [], "reexports": []}}),
        serde_json::json!({}),
    ] {
        let input = serde_json::json!({"schema_version": 1, "swift_module_exports": evidence});
        assert_schema_valid(&schema, &input);
        let document = registry_from_json(&input.to_string()).unwrap();
        assert_eq!(serde_json::to_value(document).unwrap(), input);
    }

    for evidence in [
        serde_json::json!(null),
        serde_json::json!({"": {"symbols": [], "reexports": []}}),
        serde_json::json!({"Design": {"symbols": []}}),
        serde_json::json!({"Design": {"reexports": []}}),
        serde_json::json!({"Design": {"symbols": [""], "reexports": []}}),
        serde_json::json!({"Design": {"symbols": [], "reexports": [""]}}),
        serde_json::json!({"Design": {"symbols": ["Button", "Button"], "reexports": []}}),
        serde_json::json!({"Design": {"symbols": [], "reexports": ["Base", "Base"]}}),
    ] {
        let input = serde_json::json!({"schema_version": 1, "swift_module_exports": evidence});
        assert_schema_invalid(&schema, &input);
        assert!(registry_from_json(&input.to_string()).is_err(), "{input}");
    }
}

#[test]
fn react_default_imports_require_exact_npm_subpath_strings() {
    let schema = registry_schema();
    let mut registry = serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "ds.button", "symbol": "Button", "package": "@mui/material"}]
    });
    for specifier in [
        "@mui/material",
        "@mui/material/",
        "@mui/material/*",
        "@mui/material/${name}",
        "@mui/material/../Button",
        "@mui/material//Button",
        "@mui/material/Button?raw",
        "@mui/material/Button#default",
        "@mui/material/%42utton",
        "@mui/material/Button\\index",
        "@mui/material/Button\n",
        "./Button",
        "/Button",
        "@MUI/material/Button",
        "https://example.com/Button",
    ] {
        registry["components"][0]["react_default_imports"] = serde_json::json!([specifier]);
        let error = registry_from_json(&registry.to_string()).unwrap_err();
        assert!(
            matches!(error, RegistryError::ContractViolation { ref field, .. }
            if field == "components[0].react_default_imports[0]"),
            "{error}"
        );
        assert_schema_invalid(&schema, &registry);
    }
    for invalid_shape in [
        serde_json::Value::Null,
        serde_json::json!("pkg/Button"),
        serde_json::json!([17]),
    ] {
        registry["components"][0]["react_default_imports"] = invalid_shape;
        let error = registry_from_json(&registry.to_string()).unwrap_err();
        assert!(
            error.to_string().contains("react_default_imports"),
            "{error}"
        );
        assert_schema_invalid(&schema, &registry);
    }
}

#[test]
fn react_default_imports_have_one_package_qualified_owner() {
    let registry = fixture("react-default-imports.json");
    let valid: serde_json::Value = serde_json::from_str(&registry).unwrap();
    let document = registry_from_json(&registry).unwrap();
    assert_eq!(serde_json::to_value(document).unwrap(), valid);
    let schema = registry_schema();
    assert_schema_valid(&schema, &valid);

    let mut unqualified = valid.clone();
    unqualified["components"][0]
        .as_object_mut()
        .unwrap()
        .remove("package");
    assert_schema_invalid(&schema, &unqualified);
    let mut wrong_package = valid.clone();
    wrong_package["components"][0]["package"] = serde_json::json!("@mui/other");
    let mut repeated = valid.clone();
    repeated["components"][0]["react_default_imports"] =
        serde_json::json!(["@mui/material/Button", "@mui/material/Button"]);
    assert_schema_invalid(&schema, &repeated);
    let mut conflicting = valid;
    conflicting["components"][1]["package"] = serde_json::json!("@mui/material");
    conflicting["components"][1]["react_default_imports"] =
        serde_json::json!(["@mui/material/Button"]);

    for (registry, index, binding, reason) in [
        (wrong_package, 0, 0, "package"),
        (unqualified, 0, 0, "package"),
        (repeated, 0, 1, "duplicate"),
        (conflicting, 1, 0, "duplicate"),
    ] {
        let error = registry_from_json(&registry.to_string()).unwrap_err();
        assert!(
            matches!(error, RegistryError::ContractViolation { field, message }
            if field == format!("components[{index}].react_default_imports[{binding}]")
                && message.contains(reason))
        );
    }
}
