use std::fs;
use std::path::{Path, PathBuf};

use wax_contract::{MatchStatus, ScanFacts, ScanStatus, StyleContext, TokenCategory};
use wax_lang_api::{ScanConfig, ScanRequest, ScanRequestType, WIRE_API_VERSION};
use wax_lang_swift::SwiftLanguage;

#[test]
fn golden_small_swiftui_fixture_matches_counts() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small");
    let golden: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture.join("golden.json")).unwrap()).unwrap();

    let facts = scan_small_fixture();

    assert_eq!(facts.status, ScanStatus::Complete);
    assert_eq!(
        facts.counts.raw_invocations.total,
        golden["raw_invocations"]["total"].as_u64().unwrap() as u32
    );
    assert_eq!(
        facts.counts.raw_invocations.resolved,
        golden["raw_invocations"]["resolved"].as_u64().unwrap() as u32
    );
    assert_eq!(
        facts.counts.raw_invocations.local,
        golden["raw_invocations"]["local"].as_u64().unwrap() as u32
    );
    assert_eq!(
        facts.counts.definitions.local_definition_count,
        golden["definitions"]["local_definition_count"]
            .as_u64()
            .unwrap() as u32
    );
    assert_eq!(
        facts.counts.registry.component_count,
        golden["registry"]["component_count"].as_u64().unwrap() as u32
    );
    assert_eq!(facts.counts.invocation_origins.registry, 6);
    assert_eq!(facts.counts.invocation_origins.local, 2);
    assert_eq!(facts.counts.invocation_origins.framework, 11);
    assert_eq!(facts.counts.adoption.eligible_invocation_count, 8);
    assert_eq!(facts.counts.adoption.adopted_invocation_count, 6);
    assert_eq!(facts.counts.adoption.non_adopted_invocation_count, 2);
    assert_eq!(facts.counts.adoption.adoption_excluded_invocation_count, 11);
    let alias_sites = facts
        .usage_sites
        .iter()
        .filter(|site| site.symbol == "PrimaryCTA")
        .collect::<Vec<_>>();
    assert_eq!(
        alias_sites.len(),
        2,
        "expected qualified and unqualified PrimaryCTA alias usages"
    );
    assert!(
        alias_sites
            .iter()
            .all(|site| site.registry_symbol.as_deref() == Some("PrimaryButton")),
        "all PrimaryCTA alias usages must resolve to PrimaryButton"
    );
    assert!(
        facts
            .token_sites
            .iter()
            .any(|site| site.token_id == "color.primary" && site.parent.is_some()),
        "SwiftUI token references should include parent attribution inside views"
    );
    assert!(
        facts.hardcoded_style_sites.iter().any(|site| {
            site.category == TokenCategory::Color
                && site.context == StyleContext::Color
                && site.value.contains("Color")
        }),
        "SwiftUI Color(...) should be a color hard-coded candidate with Color context"
    );
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Gap, "4");
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Padding, "4");
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Width, "200");
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Height, "40");
    assert_style_context(
        &facts,
        TokenCategory::Typography,
        StyleContext::Typography,
        "4",
    );
    assert_style_context(&facts, TokenCategory::Radius, StyleContext::Radius, "4");
    assert_style_context(
        &facts,
        TokenCategory::Elevation,
        StyleContext::Elevation,
        "4",
    );
    assert!(
        facts
            .hardcoded_style_sites
            .iter()
            .any(|site| site.context == StyleContext::Width && site.value == "200"),
        "fixed width 200 must remain a raw hard-coded site"
    );
    assert!(
        !facts
            .hardcoded_style_sites
            .iter()
            .any(|site| site.value == "200" && site.context != StyleContext::Width),
        "non-style ordinary numbers must stay absent"
    );
    assert_eq!(
        facts
            .token_sites
            .iter()
            .filter(|site| site.token_id == "color.primary")
            .count(),
        1,
        "overlapping alias matches must collapse to one token site"
    );
}

#[test]
fn non_ds_import_is_not_counted_when_registry_package_is_set() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let registry_dir = tmp.path().join("design-system");
    std::fs::create_dir_all(&registry_dir).unwrap();
    std::fs::write(
        registry_dir.join("registry.json"),
        r#"{
            "schema_version": 1,
            "components": [
                {
                    "id": "ds.btn",
                    "symbol": "Button",
                    "package": "AcmeDesignSystem"
                }
            ]
        }"#,
    )
    .unwrap();

    let source_dir = tmp.path().join("app/Sources");
    std::fs::create_dir_all(&source_dir).unwrap();
    std::fs::write(
        source_dir.join("Screen.swift"),
        r#"
import SwiftUI

struct Screen: View {
    var body: some View {
        Button("Save") {}
    }
}
"#,
    )
    .unwrap();

    let mut config = ScanConfig::new();
    config.insert(
        "registry".to_owned(),
        serde_json::json!("design-system/registry.json"),
    );
    config.insert("roots".to_owned(), serde_json::json!(["app/Sources"]));

    let request = ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: tmp.path().to_string_lossy().to_string(),
        snapshot_id: "snap-swift-non-ds-import".to_owned(),
        config,
    };

    let facts = SwiftLanguage::new().scan(&request).unwrap();

    assert_eq!(facts.counts.raw_invocations.total, 1);
    assert_eq!(facts.counts.raw_invocations.resolved, 0);
    assert_eq!(facts.counts.raw_invocations.unresolved, 1);
    assert_eq!(
        facts.usage_sites[0].resolution_evidence.kind,
        wax_contract::ResolutionEvidenceKind::PackageMismatch
    );
    assert_eq!(
        facts.usage_sites[0].resolution_evidence.package.as_deref(),
        Some("SwiftUI")
    );
    assert_eq!(facts.counts.raw_invocations.candidate, 0);
}

#[test]
fn scan_status_is_complete_when_configured() {
    let facts = scan_small_fixture();

    assert_eq!(facts.status, ScanStatus::Complete);
    assert_eq!(facts.language.parser_name, "tree-sitter-swift");
    assert!(facts.metrics.files_scanned > 0);
    assert!(facts.metrics.parse_extract_ms >= 1);
}

#[test]
fn alias_usage_resolves_to_canonical_symbol() {
    let facts = scan_small_fixture();
    let alias_sites = facts
        .usage_sites
        .iter()
        .filter(|site| site.symbol == "PrimaryCTA")
        .collect::<Vec<_>>();

    assert_eq!(
        alias_sites.len(),
        2,
        "Sample.swift and Extended.swift each contribute one PrimaryCTA alias usage"
    );
    assert!(
        alias_sites
            .iter()
            .all(|site| site.registry_symbol.as_deref() == Some("PrimaryButton")),
        "all PrimaryCTA alias usages must resolve to PrimaryButton"
    );
}

#[test]
fn wrapper_fixture_reports_local_invocations_and_parent_attribution() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wrapper");
    let facts = scan_fixture(&fixture_root, "app/Sources", "snap-wrapper");

    assert_eq!(facts.counts.raw_invocations.local, 1);
    assert_eq!(facts.counts.raw_invocations.resolved, 3);
    assert_eq!(facts.counts.raw_invocations.total, 4);

    let episode_sites: Vec<_> = facts
        .usage_sites
        .iter()
        .filter(|site| site.symbol == "EpisodeCardView")
        .collect();
    assert_eq!(episode_sites.len(), 1);
    assert_eq!(episode_sites[0].match_status, MatchStatus::Local);
    assert!(
        episode_sites[0]
            .parent
            .as_ref()
            .is_some_and(|parent| { parent.symbol == "DiscoverView" })
    );

    let tier_count = facts
        .usage_sites
        .iter()
        .filter(|site| site.symbol == "Tier" && site.match_status == MatchStatus::Resolved)
        .count();
    let button_count = facts
        .usage_sites
        .iter()
        .filter(|site| site.symbol == "Button" && site.match_status == MatchStatus::Resolved)
        .count();
    assert_eq!(tier_count, 1);
    assert_eq!(button_count, 2);

    assert!(facts.usage_sites.iter().any(|site| {
        site.symbol == "Button"
            && site
                .parent
                .as_ref()
                .is_some_and(|parent| parent.symbol == "DiscoverView")
    }));
}

fn scan_fixture(fixture_root: &Path, roots: &str, snapshot_id: &str) -> ScanFacts {
    let mut config = ScanConfig::new();
    config.insert(
        "registry".to_owned(),
        serde_json::json!("design-system/registry.json"),
    );
    config.insert("roots".to_owned(), serde_json::json!([roots]));

    let request = ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: fixture_root.to_string_lossy().to_string(),
        snapshot_id: snapshot_id.to_owned(),
        config,
    };

    SwiftLanguage::new().scan(&request).unwrap()
}

#[test]
fn css_variant_registry_validation_and_legacy_registry_compatibility() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::create_dir(root.join("Sources")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        r##"{"schema_version":1,"components":[],"tokens":[
            {"id":"css.blue","key":"var(--blue-9)","category":"color","css_variants":["light"]},
            {"id":"light","key":"blue.blue9","category":"color","value":"#0090ff"}
        ]}"##,
    )
    .unwrap();
    std::fs::write(
        root.join("Sources/Screen.swift"),
        "let color = blue.blue9\n",
    )
    .unwrap();

    let facts = scan_fixture(root, "Sources", "snap-css-variants");
    assert_eq!(facts.token_sites.len(), 1);
    assert_eq!(facts.token_sites[0].token_id, "light");

    std::fs::write(
        root.join("design-system/registry.json"),
        r##"{"schema_version":1,"components":[],"tokens":[
            {"id":"css.blue","key":"var(--blue-9)","category":"color","css_variants":["missing"]}
        ]}"##,
    )
    .unwrap();
    let mut config = ScanConfig::new();
    config.insert(
        "registry".to_owned(),
        serde_json::json!("design-system/registry.json"),
    );
    config.insert("roots".to_owned(), serde_json::json!(["Sources"]));
    let request = ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: root.to_string_lossy().to_string(),
        snapshot_id: "snap-invalid-css-variants".to_owned(),
        config,
    };
    assert!(SwiftLanguage::new().scan(&request).is_err());

    std::fs::write(
        root.join("design-system/registry.json"),
        r#"{"schema_version":1,"components":[],"tokens":[{"id":"legacy","key":"blue.blue9","category":"color"}]}"#,
    )
    .unwrap();
    let legacy = scan_fixture(root, "Sources", "snap-legacy-token-registry");
    assert_eq!(legacy.token_sites.len(), 1);
    assert_eq!(legacy.token_sites[0].token_id, "legacy");
}

fn scan_small_fixture() -> ScanFacts {
    let fixture = fixture_root();
    let mut config = ScanConfig::new();
    config.insert(
        "registry".to_owned(),
        serde_json::json!("design-system/registry.json"),
    );
    config.insert("roots".to_owned(), serde_json::json!(["app/Sources"]));

    let request = ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: WIRE_API_VERSION,
        language_id: "swift".try_into().unwrap(),
        repo_root: fixture.to_string_lossy().to_string(),
        snapshot_id: "snap-swift-golden".to_owned(),
        config,
    };

    SwiftLanguage::new().scan(&request).unwrap()
}

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small")
}

fn assert_style_context(
    facts: &ScanFacts,
    category: TokenCategory,
    context: StyleContext,
    value: &str,
) {
    assert!(
        facts.hardcoded_style_sites.iter().any(|site| {
            site.category == category && site.context == context && site.value == value
        }),
        "expected {category:?}/{context:?} value={value}, got: {:?}",
        facts.hardcoded_style_sites
    );
}

#[test]
fn scoped_tokens_follow_swift_module_and_selective_imports() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::create_dir(root.join("Sources")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        r#"{
      "schema_version": 1, "tokens": [
        {"id":"blue","key":"Colors.blue","category":"color","package":"Design"},
        {"id":"other-blue","key":"Colors.blue","category":"color","package":"Other"},
        {"id":"gray","key":"Colors.gray","category":"color","package":"Design"},
        {"id":"legacy","key":"computed()","category":"color"}
      ]
    }"#,
    )
    .unwrap();
    for (file, source) in [
        (
            "Screen.swift",
            r#"import SwiftUI
import struct Design.Colors
import Other
import Foreign

struct Screen: View {
  var body: some View {
    Text("Sample").foregroundStyle(Colors.blue)
      .background(Design.Colors.blue)
      .tint(Other.Colors.blue)
      .shadow(color: Foreign.Colors.gray, radius: 1)
      .border(computed())
  }
}
func shadow(_ Colors: LocalColors) -> Color { Colors.blue }
func loop() {
    for Colors in palettes { use(Colors.blue) }
    if let Colors = local { use(Colors.blue) }
    guard let Colors = local else { return }
    use(Colors.blue)
}
"#,
        ),
        ("Module.swift", "import Design\nlet blue = Colors.blue\n"),
        (
            "Ambiguous.swift",
            "import Design\nimport Other\nlet blue = Colors.blue\n",
        ),
        (
            "NoOrigin.swift",
            "let blue = Colors.blue\nlet fake = Design.Colors.blue\n",
        ),
    ] {
        std::fs::write(root.join("Sources").join(file), source).unwrap();
    }
    let facts = scan_fixture(root, "Sources", "scoped-tokens");
    assert!(facts.design_system_components.is_empty());
    let sites: Vec<_> = facts
        .token_sites
        .iter()
        .map(|site| {
            (
                site.location.file.as_str(),
                site.location.line,
                site.token_id.as_str(),
                site.key.as_str(),
                site.parent.as_ref().map(|parent| parent.symbol.as_str()),
            )
        })
        .collect();
    assert_eq!(
        sites,
        [
            ("Sources/Module.swift", 2, "blue", "Colors.blue", None),
            (
                "Sources/Screen.swift",
                8,
                "blue",
                "Colors.blue",
                Some("Screen")
            ),
            (
                "Sources/Screen.swift",
                9,
                "blue",
                "Colors.blue",
                Some("Screen")
            ),
            (
                "Sources/Screen.swift",
                10,
                "other-blue",
                "Colors.blue",
                Some("Screen")
            ),
            (
                "Sources/Screen.swift",
                12,
                "legacy",
                "computed()",
                Some("Screen")
            ),
        ]
    );
}

#[test]
fn scans_swiftui_aspect_ratios_from_the_first_unlabeled_argument() {
    use wax_contract::{StyleContext, TokenCategory};

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("Sources")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        r#"{"schema_version":1,"components":[]}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("Sources/Card.swift"),
        r#"import SwiftUI

struct Card: View {
    var body: some View {
        VStack {
            Text("Wide").aspectRatio(16/9, contentMode: .fit)
            Text("Tall").aspectRatio(0.75, contentMode: .fill)
            Text("Fit").aspectRatio(contentMode: .fit)
            Text("Token").aspectRatio(Theme.ratio / 9, contentMode: .fit)
            Text("Invalid").aspectRatio(16/0, contentMode: .fit)
            Text("Dynamic").aspectRatio(max(1, 2), contentMode: .fit)
        }
    }
}
"#,
    )
    .unwrap();

    let facts = scan_fixture(root, "Sources", "swift-aspect-ratio");
    let sites = facts
        .hardcoded_style_sites
        .iter()
        .map(|site| {
            (
                site.value.as_str(),
                site.category,
                site.context,
                site.parent.as_ref().map(|parent| parent.symbol.as_str()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sites,
        [
            (
                "16/9",
                TokenCategory::AspectRatio,
                StyleContext::AspectRatio,
                Some("Card")
            ),
            (
                "0.75",
                TokenCategory::AspectRatio,
                StyleContext::AspectRatio,
                Some("Card")
            ),
        ]
    );
}

fn scan_activity_indicator(
    exports: Option<serde_json::Value>,
    files: &[(&str, &str)],
) -> ScanFacts {
    let mut registry = serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "ds.ActivityIndicator",
            "symbol": "ActivityIndicator",
            "package": "SwiftUIX"
        }]
    });
    if let Some(exports) = exports {
        registry["swift_module_exports"] = exports;
    }
    scan_swift_sources(registry, files)
}

fn scan_swift_sources(registry: serde_json::Value, files: &[(&str, &str)]) -> ScanFacts {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("design-system")).unwrap();
    fs::create_dir_all(root.join("Sources/App")).unwrap();
    fs::write(
        root.join("design-system/registry.json"),
        registry.to_string(),
    )
    .unwrap();
    for (file, source) in files {
        fs::write(root.join("Sources/App").join(file), source).unwrap();
    }
    scan_fixture(root, "Sources", "swift-module-exports")
}

#[test]
fn swift_exports_preserve_legacy_name_only_evidence() {
    let registry = serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "ds.ActivityIndicator", "symbol": "ActivityIndicator"}],
        "swift_module_exports": activity_indicator_exports(),
    });
    let facts = scan_swift_sources(
        registry,
        &[(
            "Legacy.swift",
            "import SwiftUI\nimport SwiftUIX\nfunc render() { ActivityIndicator() }",
        )],
    );

    assert_eq!(facts.usage_sites.len(), 1);
    let site = &facts.usage_sites[0];
    assert_eq!(site.match_status, MatchStatus::Resolved);
    assert_eq!(
        site.resolution_evidence.kind,
        wax_contract::ResolutionEvidenceKind::RegistryNameOnlyLegacy
    );
    assert_eq!(site.resolution_evidence.package, None);
    assert_eq!(site.qualified_symbol, None);
}

fn activity_indicator_exports() -> serde_json::Value {
    serde_json::json!({
        "SwiftUI": {"symbols": ["View"], "reexports": []},
        "SwiftUIX": {"symbols": ["ActivityIndicator"], "reexports": ["SwiftUI"]}
    })
}

#[test]
fn swiftuix_export_evidence_resolves_mixed_imports() {
    let facts = scan_activity_indicator(
        Some(activity_indicator_exports()),
        &[
            (
                "Single.swift",
                "import SwiftUIX\nfunc single() { ActivityIndicator() }",
            ),
            (
                "Qualified.swift",
                "import SwiftUI\nimport SwiftUIX\nfunc qualified() { SwiftUIX.ActivityIndicator() }",
            ),
            (
                "Mixed.swift",
                "import SwiftUI\nimport SwiftUIX\nfunc mixed() { ActivityIndicator() }",
            ),
            (
                "Control.swift",
                "import SwiftUI\nfunc control() { ActivityIndicator() }",
            ),
        ],
    );

    assert_eq!(facts.counts.adoption.adopted_invocation_count, 3);
    let sites = facts
        .usage_sites
        .iter()
        .map(|site| {
            (
                site.location.file.as_str(),
                site.match_status,
                site.registry_symbol.as_deref(),
                site.resolution_evidence.package.as_deref(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sites,
        [
            (
                "Sources/App/Control.swift",
                MatchStatus::Unresolved,
                None,
                Some("SwiftUI")
            ),
            (
                "Sources/App/Mixed.swift",
                MatchStatus::Resolved,
                Some("ActivityIndicator"),
                Some("SwiftUIX")
            ),
            (
                "Sources/App/Qualified.swift",
                MatchStatus::Resolved,
                Some("ActivityIndicator"),
                Some("SwiftUIX")
            ),
            (
                "Sources/App/Single.swift",
                MatchStatus::Resolved,
                Some("ActivityIndicator"),
                Some("SwiftUIX")
            ),
        ]
    );
    assert_eq!(facts.design_system_components[0].id, "ds.ActivityIndicator");
}

#[test]
fn swift_duplicate_whole_module_imports_keep_single_module_resolution() {
    let facts = scan_activity_indicator(
        None,
        &[(
            "Duplicate.swift",
            "import SwiftUIX\nimport SwiftUIX\nfunc render() { ActivityIndicator() }",
        )],
    );

    assert_eq!(facts.usage_sites.len(), 1);
    assert_eq!(facts.usage_sites[0].match_status, MatchStatus::Resolved);
    assert_eq!(
        facts.usage_sites[0].resolution_evidence.package.as_deref(),
        Some("SwiftUIX")
    );
}

#[test]
fn swift_competing_selective_imports_remain_ambiguous_with_exports() {
    let facts = scan_activity_indicator(
        Some(activity_indicator_exports()),
        &[
            (
                "Competing.swift",
                "import SwiftUI\nimport SwiftUIX\nimport struct Other.ActivityIndicator\nimport struct SwiftUIX.ActivityIndicator\nfunc render() { ActivityIndicator() }",
            ),
            (
                "Selective.swift",
                "import SwiftUI\nimport Other\nimport struct SwiftUIX.ActivityIndicator\nfunc render() { ActivityIndicator() }",
            ),
        ],
    );

    assert_eq!(facts.counts.adoption.adopted_invocation_count, 1);
    assert_eq!(facts.usage_sites.len(), 2);
    let [competing, selective] = facts.usage_sites.as_slice() else {
        unreachable!()
    };
    assert_eq!(competing.match_status, MatchStatus::Candidate);
    assert_eq!(
        competing.resolution_evidence.kind,
        wax_contract::ResolutionEvidenceKind::RegistryImportAmbiguous
    );
    assert_eq!(competing.resolution_evidence.package, None);
    assert_eq!(selective.match_status, MatchStatus::Resolved);
    assert_eq!(
        selective.resolution_evidence.package.as_deref(),
        Some("SwiftUIX")
    );
}

#[test]
fn swift_competing_selective_imports_without_module_imports_remain_ambiguous() {
    let facts = scan_activity_indicator(
        Some(activity_indicator_exports()),
        &[(
            "Competing.swift",
            "import struct Other.ActivityIndicator\\nimport struct SwiftUIX.ActivityIndicator\\nfunc render() { ActivityIndicator() }",
        )],
    );

    assert_eq!(facts.usage_sites.len(), 1);
    assert_eq!(facts.usage_sites[0].match_status, MatchStatus::Candidate);
    assert_eq!(
        facts.usage_sites[0].resolution_evidence.kind,
        wax_contract::ResolutionEvidenceKind::RegistryImportAmbiguous
    );
    assert_eq!(facts.usage_sites[0].resolution_evidence.package, None);
}

#[test]
fn swift_reexport_cycle_and_diamond_count_the_defining_module_once() {
    let mut exports = activity_indicator_exports();
    exports["Umbrella"] = serde_json::json!({"symbols": [], "reexports": ["Left", "Right"]});
    exports["Left"] = serde_json::json!({"symbols": [], "reexports": ["SwiftUIX", "Umbrella"]});
    exports["Right"] = serde_json::json!({"symbols": [], "reexports": ["SwiftUIX"]});
    let facts = scan_activity_indicator(
        Some(exports),
        &[
            (
                "Direct.swift",
                "import SwiftUIX\nimport Umbrella\nfunc render() { ActivityIndicator() }",
            ),
            (
                "Indirect.swift",
                "import SwiftUI\nimport Umbrella\nfunc render() { ActivityIndicator() }",
            ),
        ],
    );

    assert_eq!(facts.counts.adoption.adopted_invocation_count, 2);
    assert_eq!(facts.usage_sites.len(), 2);
    for site in &facts.usage_sites {
        assert_eq!(site.match_status, MatchStatus::Resolved);
        assert_eq!(site.registry_symbol.as_deref(), Some("ActivityIndicator"));
        assert_eq!(
            site.qualified_symbol.as_deref(),
            Some("SwiftUIX.ActivityIndicator")
        );
        assert_eq!(
            site.resolution_evidence.package.as_deref(),
            Some("SwiftUIX")
        );
    }
}

#[test]
fn swift_incomplete_or_conflicting_export_evidence_stays_candidate() {
    let files = &[(
        "Mixed.swift",
        "import SwiftUI\nimport SwiftUIX\nfunc render() { ActivityIndicator() }",
    )];
    let mut second_owner = activity_indicator_exports();
    second_owner["SwiftUI"]["symbols"] = serde_json::json!(["View", "ActivityIndicator"]);
    let mut missing_direct = activity_indicator_exports();
    missing_direct.as_object_mut().unwrap().remove("SwiftUI");
    let mut missing_transitive = activity_indicator_exports();
    missing_transitive["SwiftUI"]["reexports"] = serde_json::json!(["Unknown"]);

    for exports in [
        None,
        Some(second_owner),
        Some(missing_direct),
        Some(missing_transitive),
    ] {
        let facts = scan_activity_indicator(exports, files);
        assert_eq!(facts.counts.adoption.adopted_invocation_count, 0);
        assert_eq!(facts.usage_sites.len(), 1);
        let site = &facts.usage_sites[0];
        assert_eq!(site.match_status, MatchStatus::Candidate);
        assert_eq!(
            site.resolution_evidence.kind,
            wax_contract::ResolutionEvidenceKind::RegistryImportAmbiguous
        );
        assert_eq!(site.resolution_evidence.package, None);
    }
}

#[test]
fn swift_export_owner_must_match_the_registry_package() {
    let mut exports = activity_indicator_exports();
    exports["Other"] = serde_json::json!({"symbols": ["ActivityIndicator"], "reexports": []});
    let facts = scan_activity_indicator(
        Some(exports),
        &[(
            "Other.swift",
            "import SwiftUI\nimport Other\nfunc render() { ActivityIndicator() }",
        )],
    );

    assert_eq!(facts.counts.adoption.adopted_invocation_count, 0);
    assert_eq!(facts.usage_sites.len(), 1);
    let site = &facts.usage_sites[0];
    assert_eq!(site.match_status, MatchStatus::Unresolved);
    assert_eq!(
        site.resolution_evidence.kind,
        wax_contract::ResolutionEvidenceKind::PackageMismatch
    );
    assert_eq!(site.resolution_evidence.package.as_deref(), Some("Other"));
}

#[test]
fn swift_same_file_declaration_takes_precedence_over_module_exports() {
    let facts = scan_activity_indicator(
        Some(activity_indicator_exports()),
        &[(
            "Local.swift",
            "
import SwiftUI
import SwiftUIX
struct ActivityIndicator: View {
    var body: some View { EmptyView() }
}
func render() { ActivityIndicator() }
",
        )],
    );

    assert_eq!(facts.counts.adoption.adopted_invocation_count, 0);
    let site = facts
        .usage_sites
        .iter()
        .find(|site| site.symbol == "ActivityIndicator")
        .unwrap();
    assert_eq!(site.match_status, MatchStatus::Local);
    assert_eq!(
        site.resolution_evidence.kind,
        wax_contract::ResolutionEvidenceKind::LocalSameFile
    );
}

#[test]
fn react_default_import_metadata_preserves_swift_alias_resolution() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let mut registry: serde_json::Value = serde_json::from_str(include_str!(
        "../../../fixtures/registry-search/react-default-imports.json"
    ))
    .unwrap();
    registry["components"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "ds.primary", "symbol": "PrimaryButton", "aliases": ["PrimaryCTA"]
        }));
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::create_dir(root.join("Sources")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        registry.to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join("Sources/Screen.swift"),
        "import SwiftUI\nstruct Screen: View { var body: some View { PrimaryCTA() } }",
    )
    .unwrap();

    let facts = scan_fixture(root, "Sources", "react-metadata-compatibility");
    assert!(facts.usage_sites.iter().any(|site| {
        site.symbol == "PrimaryCTA"
            && site.match_status == MatchStatus::Resolved
            && site.registry_symbol.as_deref() == Some("PrimaryButton")
    }));
}
