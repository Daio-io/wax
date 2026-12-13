use std::fs;
use std::path::PathBuf;

use wax_contract::{ScanStatus, SourceLocation};
use wax_lang_api::{
    DiscoverRequest, DiscoverRequestType, ScanConfig, ScanRequest, ScanRequestType,
};
use wax_lang_swift::{SwiftLanguage, discover::discover_registry_symbols};

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/discover/grammar-gaps")
}

fn parse_source(source: &str) -> bool {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources).expect("sources");
    fs::write(sources.join("Test.swift"), source).expect("write");

    let result = discover_registry_symbols(tempdir.path(), &[sources]).expect("discover");
    result
        .diagnostics
        .iter()
        .all(|diagnostic| diagnostic.code != "parse_failed")
}

fn scan_source(source: &str) -> wax_contract::ScanFacts {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources).expect("sources");
    fs::write(sources.join("Test.swift"), source).expect("write source");
    fs::write(
        tempdir.path().join("registry.json"),
        r#"{"schema_version":1,
            "components":[{"id":"ds.primary-button","symbol":"PrimaryButton","targets":["swift"]}],
            "tokens":[{"id":"color.primary","key":"Theme.primary","category":"color"}]}"#,
    )
    .expect("write registry");

    let mut config = ScanConfig::new();
    config.insert(
        "registry".to_owned(),
        serde_json::Value::String("registry.json".to_owned()),
    );
    config.insert("roots".to_owned(), serde_json::json!(["Sources"]));
    let request = ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: 1,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        snapshot_id: "swift-grammar-gap-recovery".to_owned(),
        config,
    };

    SwiftLanguage::new().scan(&request).expect("scan")
}

fn continuation_reproduction(optional_binding: &str) -> String {
    format!(
        "import SwiftUI\n\
func wait(_ continuation: CheckedContinuation<Void, any Swift.Error>, error: Error?) async {{\n\
    Task {{\n\
        {optional_binding} {{\n\
            continuation.resume(throwing: error)\n\
            return\n\
        }}\n\
        continuation.resume(returning: ())\n\
    }}\n\
}}\n\
struct AfterContinuation: View {{\n\
    var body: some View {{ PrimaryButton(title: \"after\") }}\n\
}}\n"
    )
}

#[test]
fn bare_preview_parses_cleanly_in_tree_sitter_swift() {
    let source = "import SwiftUI\nstruct V: View { var body: some View { Text(\"x\") } }\n#Preview { V() }\n";
    assert!(
        parse_source(source),
        "bare #Preview should parse without error nodes"
    );
}

#[test]
fn available_on_preview_parses_cleanly_after_recovery() {
    let source = "import SwiftUI\nstruct V: View { var body: some View { Text(\"x\") } }\n@available(iOS 18.0, *)\n#Preview { V() }\n";
    assert!(
        parse_source(source),
        "@available immediately before #Preview should be recovered"
    );
}

#[test]
fn named_preview_parses_cleanly_after_recovery() {
    let source = "import SwiftUI\nstruct V: View { var body: some View { Text(\"x\") } }\n#Preview(\"Card\") { V() }\n";

    assert!(parse_source(source));
}

#[test]
fn preview_traits_parse_cleanly_after_recovery() {
    let source = "import SwiftUI\nstruct V: View { var body: some View { Text(\"x\") } }\n#Preview(\"Card\", traits: .fixedLayout(width: 100, height: 100)) { V() }\n";

    assert!(parse_source(source));
}

#[test]
fn debug_preview_parses_cleanly_after_recovery() {
    let source = "import SwiftUI\nstruct V: View { var body: some View { Text(\"x\") } }\n#if DEBUG\n#Preview { V() }\n#endif\n";

    assert!(parse_source(source));
}

#[test]
fn debug_available_preview_parses_cleanly_after_recovery() {
    let source = "import SwiftUI\nstruct V: View { var body: some View { Text(\"x\") } }\n#if DEBUG\n@available(iOS 18.0, *)\n#Preview { V() }\n#endif\n";

    assert!(parse_source(source));
}

#[test]
fn isolated_existential_any_parses_cleanly_without_recovery() {
    assert!(parse_source("func use(_ error: any Swift.Error) {}\n"));
}

#[test]
fn typed_checked_continuation_parses_cleanly_without_recovery() {
    assert!(parse_source(
        "func use(_ continuation: CheckedContinuation<Void, any Swift.Error>) {}\n"
    ));
}

#[test]
fn shorthand_optional_binding_parses_cleanly_without_recovery() {
    assert!(parse_source(
        "func use(_ error: Error?) { if let error { _ = error } }\n"
    ));
}

#[test]
fn expanded_optional_binding_parses_cleanly_without_recovery() {
    assert!(parse_source(
        "func use(_ error: Error?) { if let error = error { _ = error } }\n"
    ));
}

#[test]
fn continuation_reproductions_scan_completely_and_retain_later_facts() {
    for optional_binding in ["if let error", "if let error = error"] {
        let source = continuation_reproduction(optional_binding);
        let facts = scan_source(&source);
        let baseline_source = source.replacen("returning: ()", "returning: {}", 1);
        assert_ne!(baseline_source, source);
        let baseline = scan_source(&baseline_source);

        assert_eq!(facts.status, ScanStatus::Complete);
        assert!(
            facts
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "parse_failed")
        );
        assert!(facts.usage_sites.iter().any(|usage| {
            usage.symbol == "PrimaryButton"
                && usage.location.file == "Sources/Test.swift"
                && usage.location.line == 12
        }));
        assert_eq!(facts.usage_sites, baseline.usage_sites);
        assert_eq!(facts.local_components, baseline.local_components);
    }
}

#[test]
fn shorthand_and_expanded_optional_binding_have_identical_scan_facts() {
    let shorthand = scan_source(&continuation_reproduction("if let error"));
    let expanded = scan_source(&continuation_reproduction("if let error = error"));

    assert_eq!(shorthand.status, expanded.status);
    assert_eq!(shorthand.local_components, expanded.local_components);
    assert_eq!(shorthand.usage_sites, expanded.usage_sites);
    assert_eq!(
        shorthand.hardcoded_style_sites,
        expanded.hardcoded_style_sites
    );
    assert_eq!(shorthand.diagnostics, expanded.diagnostics);
}

#[test]
fn unit_expression_recovery_does_not_emit_parser_only_style_observations() {
    let facts = scan_source(
        "let value: Void = ()\nstruct After: View { var body: some View { PrimaryButton(title: \"after\") } }\n",
    );

    assert_eq!(facts.status, ScanStatus::Complete);
    assert!(facts.hardcoded_style_sites.is_empty());
}

#[test]
fn unknown_syntax_emits_one_parse_gap_and_keeps_later_facts() {
    let facts = scan_source(
        "func broken() { let value = ; }\nstruct After: View { var body: some View { PrimaryButton(title: \"after\") } }\n",
    );

    assert_eq!(facts.status, ScanStatus::Partial);
    let parse_failure_count = facts
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "parse_failed")
        .count();
    assert_eq!(parse_failure_count, 1);
    let diagnostic = facts
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "parse_failed")
        .expect("parse failure diagnostic");
    let location = diagnostic.location.as_ref().expect("diagnostic location");
    assert_eq!(location.file, "Sources/Test.swift");
    assert_eq!(location.line, 1);
    assert!(location.column.is_some());
    assert!(
        facts
            .usage_sites
            .iter()
            .any(|usage| { usage.symbol == "PrimaryButton" && usage.location.line == 2 })
    );
}

#[test]
fn empty_paren_attribute_parses_cleanly_in_current_grammar() {
    let source = "import SwiftUI\nstruct V: View {\n  @Themed() private var theme\n  var body: some View { Text(\"x\") }\n}\n";
    assert!(
        parse_source(source),
        "tree-sitter-swift 0.7.4 should parse @Name() without error nodes"
    );
}

#[test]
fn discover_finds_component_with_available_preview_fixture() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources).expect("sources dir");
    fs::copy(
        fixture_root().join("Sources/AvailablePreview.swift"),
        sources.join("AvailablePreview.swift"),
    )
    .expect("copy fixture");

    let result = discover_registry_symbols(tempdir.path(), &[sources]).expect("discover symbols");
    assert_eq!(
        result.symbols(),
        vec!["AfterAvailablePreviewCard", "AvailablePreviewCard"]
    );
    assert!(result.diagnostics.is_empty());
}

#[test]
fn discover_finds_component_with_empty_paren_attribute_fixture() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources).expect("sources dir");
    fs::copy(
        fixture_root().join("Sources/EmptyParenAttribute.swift"),
        sources.join("EmptyParenAttribute.swift"),
    )
    .expect("copy fixture");

    let result = discover_registry_symbols(tempdir.path(), &[sources]).expect("discover symbols");
    assert_eq!(result.symbols(), vec!["EmptyParenAttributeCard"]);
    assert!(
        result.diagnostics.is_empty(),
        "empty-paren attributes are not a parse gap on tree-sitter-swift 0.7.4: {:?}",
        result.diagnostics
    );
}

#[test]
fn discover_via_stdio_finds_grammar_gap_components() {
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: 1,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: fixture_root().to_string_lossy().into_owned(),
        roots: vec!["Sources".to_owned()],
    };

    let result = SwiftLanguage::new()
        .discover(&request)
        .expect("discover via language wrapper");
    assert_eq!(
        result.symbols(),
        vec![
            "AfterAvailablePreviewCard",
            "AvailablePreviewCard",
            "EmptyParenAttributeCard"
        ]
    );
    assert!(
        result.diagnostics.is_empty(),
        "grammar-gap fixtures should discover cleanly on tree-sitter-swift 0.7.4: {:?}",
        result.diagnostics
    );
}

#[test]
fn scan_recovers_available_preview_without_preview_adoption_or_location_shift() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let sources = tempdir.path().join("Sources");
    fs::create_dir_all(&sources).expect("sources");
    fs::copy(
        fixture_root().join("Sources/AvailablePreview.swift"),
        sources.join("AvailablePreview.swift"),
    )
    .expect("copy fixture");
    let registry = tempdir.path().join("registry.json");
    fs::write(
        &registry,
        r#"{"schema_version":1,"components":[{"id":"ds.preview-only","symbol":"PreviewOnlyButton","targets":["swift"]}]}"#,
    )
    .expect("write registry");

    let mut config = ScanConfig::new();
    config.insert(
        "registry".to_owned(),
        serde_json::Value::String("registry.json".to_owned()),
    );
    config.insert("roots".to_owned(), serde_json::json!(["Sources"]));
    let request = ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: 1,
        language_id: "swift".try_into().expect("swift id"),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        snapshot_id: "available-preview-recovery".to_owned(),
        config,
    };

    let facts = SwiftLanguage::new().scan(&request).expect("scan");

    assert_eq!(facts.status, ScanStatus::Complete);
    assert!(
        facts
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "parse_failed")
    );
    assert_eq!(facts.local_components.len(), 2);
    assert!(facts.local_components.iter().any(|component| {
        component.symbol == "AvailablePreviewCard"
            && component.location
                == SourceLocation {
                    file: "Sources/AvailablePreview.swift".to_owned(),
                    line: 3,
                    column: Some(8),
                    root_group: None,
                }
    }));
    assert!(facts.local_components.iter().any(|component| {
        component.symbol == "AfterAvailablePreviewCard"
            && component.location
                == SourceLocation {
                    file: "Sources/AvailablePreview.swift".to_owned(),
                    line: 15,
                    column: Some(8),
                    root_group: None,
                }
    }));
    assert_eq!(facts.usage_sites.len(), 2);
    assert!(facts.usage_sites.iter().all(|usage| {
        usage.callee_origin == wax_contract::CalleeOrigin::Framework
            && usage.registry_symbol.is_none()
    }));
}

fn discover_source(source: &str) -> wax_lang_swift::DiscoverSymbolsResult {
    let repo = tempfile::tempdir().expect("tempdir");
    fs::create_dir(repo.path().join("Sources")).expect("sources");
    fs::write(repo.path().join("Sources/Test.swift"), source).expect("write source");
    SwiftLanguage::new()
        .discover(&DiscoverRequest {
            request_type: DiscoverRequestType::Discover,
            api_version: 1,
            language_id: "swift".try_into().expect("swift id"),
            repo_root: repo.path().to_string_lossy().into_owned(),
            roots: vec!["Sources".to_owned()],
        })
        .expect("discover")
}

fn assert_recovers_following_view(source: &str, line: u32) -> wax_contract::ScanFacts {
    let discovered = discover_source(source);
    assert!(
        discovered.diagnostics.is_empty(),
        "{:?}",
        discovered.diagnostics
    );
    let facts = scan_source(source);
    assert_eq!(
        facts.status,
        ScanStatus::Complete,
        "{:?}",
        facts.diagnostics
    );
    assert_eq!(discovered.symbols(), vec!["After"]);
    let location = |line, column| SourceLocation {
        file: "Sources/Test.swift".to_owned(),
        line,
        column: Some(column),
        root_group: None,
    };
    assert_eq!(facts.local_components.len(), 1);
    assert_eq!(facts.local_components[0].location, location(line, 8));
    assert!(
        facts.usage_sites.iter().any(|usage| {
            usage.symbol == "PrimaryButton" && usage.location == location(line + 1, 27)
        }),
        "{:?}",
        facts.usage_sites
    );
    facts
}

#[test]
fn recovers_nil_literal_initializer_and_preserves_following_view_locations() {
    let source = r#"import SwiftUI
struct Empty: ExpressibleByNilLiteral {
    init(nilLiteral: ()) {}
}
struct After: View {
    var body: some View { PrimaryButton(title: "after") }
}
"#;
    assert_recovers_following_view(source, 5);
}

#[test]
fn recovers_associated_type_default_before_where_and_preserves_following_view_locations() {
    let source = r#"import SwiftUI
protocol Example {
    associatedtype U
    associatedtype T = U where T == U
}
struct After: View {
    var body: some View { PrimaryButton(title: "after") }
}
"#;
    assert_recovers_following_view(source, 6);
}

#[test]
fn recovers_conditional_switch_and_keeps_every_case_usage() {
    let source = r#"import SwiftUI
func platform(_ value: Int) {
    switch value {
    #if os(macOS) && canImport(Theme.primary)
    case 1: PrimaryButton(title: "mac", tint: Theme.primary)
    #elseif os(iOS)
    case 2: PrimaryButton(title: "iOS")
    #else
    case 3: PrimaryButton(title: "other")
    #endif
    default: break
    }
}
struct After: View {
    var body: some View { PrimaryButton(title: "after") }
}
"#;
    let facts = assert_recovers_following_view(source, 14);
    let locations: Vec<_> = facts
        .usage_sites
        .iter()
        .map(|usage| {
            (
                usage.symbol.as_str(),
                usage.location.line,
                usage.location.column,
            )
        })
        .collect();
    assert_eq!(
        locations,
        vec![
            ("PrimaryButton", 5, Some(13)),
            ("PrimaryButton", 7, Some(13)),
            ("PrimaryButton", 9, Some(13)),
            ("PrimaryButton", 15, Some(27)),
        ]
    );
    let token_locations: Vec<_> = facts
        .token_sites
        .iter()
        .map(|site| {
            (
                site.token_id.as_str(),
                site.location.line,
                site.location.column,
            )
        })
        .collect();
    assert_eq!(token_locations, vec![("color.primary", 5, Some(47))]);
}

#[test]
fn recovers_plain_conditional_switch_case_and_following_view_coordinates() {
    let source = r#"import SwiftUI
func platform(_ value: Int) {
    switch value {
    #if os(macOS)
    case 1: PrimaryButton(title: "mac")
    #endif
    default: break
    }
}
struct After: View {
    var body: some View { PrimaryButton(title: "after") }
}
"#;
    let facts = assert_recovers_following_view(source, 10);
    assert_eq!(facts.usage_sites.len(), 2);
    assert_eq!(facts.usage_sites[0].location.line, 5);
    assert_eq!(facts.usage_sites[0].location.column, Some(13));
    assert_eq!(facts.usage_sites[1].location.line, 11);
    assert_eq!(facts.usage_sites[1].location.column, Some(27));
}

#[test]
fn diagnoses_unbalanced_conditional_switch_case_even_after_an_unconditional_case() {
    let source = r#"import SwiftUI
func platform(_ value: Int) {
    switch value {
    case 0: break
    #if os(macOS)
    case 1: PrimaryButton(title: "mac")
    }
}

struct After: View {
    var body: some View { PrimaryButton(title: "after") }
}
"#;
    let facts = scan_source(source);
    assert_eq!(facts.status, ScanStatus::Partial);
    let discovered = discover_source(source);
    for diagnostics in [&facts.diagnostics, &discovered.diagnostics] {
        let gaps: Vec<_> = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "parse_failed")
            .collect();
        assert_eq!(gaps.len(), 1, "{diagnostics:?}");
        assert_eq!(
            gaps[0].location.as_ref().expect("directive location").line,
            5
        );
    }
    assert_eq!(discovered.symbols(), vec!["After"]);
}

#[test]
fn leaves_malformed_type_declarations_diagnosable() {
    for declaration in [
        "struct Empty { init(nilLiteral: (,)) {} }",
        "protocol Example { associatedtype T = where T == U }",
        "protocol Example { associatedtype T = U where T == }",
        // Recovery deliberately covers a single-word default only; generic defaults and
        // constrained associated types remain parse gaps until their token context is verified.
        "protocol Example { associatedtype T = Array<U> where T == Array<U> }",
        "protocol Example { associatedtype T: Q = U where T == U }",
    ] {
        let source = format!(
            "import SwiftUI\n{declaration}\n\
             struct After: View {{ var body: some View {{ PrimaryButton(title: \"after\") }} }}\n"
        );
        let discovered = discover_source(&source);
        let facts = scan_source(&source);
        assert_eq!(facts.status, ScanStatus::Partial, "{declaration}");
        for diagnostics in [&discovered.diagnostics, &facts.diagnostics] {
            let gaps: Vec<_> = diagnostics
                .iter()
                .filter(|gap| gap.code == "parse_failed")
                .collect();
            assert_eq!(gaps.len(), 1, "{declaration}: {diagnostics:?}");
            assert_eq!(
                gaps[0].location.as_ref().expect("parse gap location").line,
                2,
                "{declaration}: {diagnostics:?}"
            );
            assert!(
                diagnostics
                    .iter()
                    .all(|diagnostic| diagnostic.code == "parse_failed")
            );
        }
        assert_eq!(discovered.symbols(), vec!["After"]);
        assert!(
            facts
                .usage_sites
                .iter()
                .any(|usage| { usage.symbol == "PrimaryButton" && usage.location.line == 3 })
        );
    }
}

#[test]
fn leaves_directives_inside_a_case_body_unmasked() {
    let source = r#"import SwiftUI
func platform(_ value: Int) {
    switch value {
    #if os(macOS)
    case 1:
    #endif
        PrimaryButton(title: "not wholly inside the branch")
    default: break
    }
}
"#;
    let facts = scan_source(source);
    assert_eq!(facts.status, ScanStatus::Partial);
    assert!(
        discover_source(source)
            .diagnostics
            .iter()
            .any(|gap| gap.code == "parse_failed")
    );
}

#[test]
fn diagnoses_case_directive_closed_outside_its_switch() {
    let source = r#"import SwiftUI
func platform(_ value: Int) {
    switch value {
    case 0: break
    #if os(macOS)
    case 1: PrimaryButton(title: "mac")
    }
    #endif
}
struct After: View {
    var body: some View { PrimaryButton(title: "after") }
}
"#;
    let facts = scan_source(source);
    assert_eq!(facts.status, ScanStatus::Partial);
    let discovered = discover_source(source);
    assert_eq!(discovered.symbols(), vec!["After"]);
    let gaps: Vec<_> = discovered
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "parse_failed")
        .collect();
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        gaps[0].location.as_ref().expect("directive location").line,
        5
    );
}
