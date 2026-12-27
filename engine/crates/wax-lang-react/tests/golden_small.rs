use std::path::{Path, PathBuf};

use wax_contract::{
    CalleeOrigin, LanguageId, MatchStatus, ResolutionEvidence, ResolutionEvidenceKind, ScanFacts,
    StyleContext, TokenCategory,
};
use wax_lang_api::{DiscoverRegistryRequest, ScanRequest, ScanRequestType, WIRE_API_VERSION};
use wax_lang_react::{
    ReactConfigMode, ReactLanguage, collect_react_source_files, configured_scan_facts,
    discover_registry_details, load_react_registry, parse_react_scan_config,
};

#[test]
fn small_fixture_matches_golden_facts_projection() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small");
    let golden = load_golden(&fixture_root.join("golden.json"));

    let request = scan_request(&fixture_root, "snap-golden-small");

    let facts = ReactLanguage::new()
        .scan(&request)
        .expect("react scan should succeed for the small fixture");

    assert_eq!(
        facts_golden_projection(&facts),
        golden,
        "scan facts drifted from golden projection"
    );
}

#[test]
fn scan_status_is_complete_when_configured() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small");

    let request = scan_request(&fixture_root, "snap-status");

    let facts = ReactLanguage::new()
        .scan(&request)
        .expect("scan should succeed");

    assert_eq!(
        facts.status,
        wax_contract::ScanStatus::Complete,
        "configured react scan should report Complete status"
    );
    assert_eq!(facts.language.parser_name, "swc", "parser_name must be swc");
    assert_eq!(
        facts.language.parser_version,
        wax_lang_react::SWC_PARSER_VERSION,
        "parser_version must track the pinned SWC crate version"
    );
    assert!(facts.metrics.files_scanned > 0);
    assert!(facts.metrics.parse_extract_ms >= 1);
    assert!(
        facts
            .token_sites
            .iter()
            .any(|site| site.token_id == "color.primary" && site.parent.is_some()),
        "React token references should include parent attribution inside components"
    );
    assert_style_context(
        &facts,
        TokenCategory::Color,
        StyleContext::Color,
        "\"#336699\"",
    );
    assert_style_context(
        &facts,
        TokenCategory::Spacing,
        StyleContext::Padding,
        "\"4px\"",
    );
    assert_style_context(
        &facts,
        TokenCategory::Spacing,
        StyleContext::Margin,
        "\"4px\"",
    );
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Gap, "\"4px\"");
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Width, "200");
    assert_style_context(&facts, TokenCategory::Spacing, StyleContext::Height, "40");
    assert_style_context(
        &facts,
        TokenCategory::Typography,
        StyleContext::Typography,
        "\"4px\"",
    );
    assert_style_context(
        &facts,
        TokenCategory::Radius,
        StyleContext::Radius,
        "\"4px\"",
    );
    assert_style_context(
        &facts,
        TokenCategory::Elevation,
        StyleContext::Elevation,
        "\"0 1px 2px #000\"",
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
}

#[test]
fn scan_rejects_invalid_react_default_import_metadata_with_field_path() {
    let fixture = tempfile::tempdir().unwrap();
    std::fs::create_dir(fixture.path().join("src")).unwrap();
    std::fs::create_dir(fixture.path().join("design-system")).unwrap();
    std::fs::write(
        fixture.path().join("design-system/registry.json"),
        r#"{"schema_version":1,"components":[{"id":"button","symbol":"Button","package":"@mui/material","react_default_imports":"@mui/material/Button"}]}"#,
    )
    .unwrap();
    let request = scan_request(fixture.path(), "snap-invalid-default-import-metadata");

    let error = ReactLanguage::new().scan(&request).unwrap_err();

    assert!(
        error
            .to_string()
            .contains("components[0].react_default_imports[0]"),
        "got: {error}"
    );
}

#[test]
fn scan_rejects_mismatched_and_duplicate_react_default_import_bindings() {
    for (components, expected_field) in [
        (
            r#"[{"id":"button","symbol":"Button","package":"@mui/other","react_default_imports":["@mui/material/Button"]}]"#,
            "components[0].react_default_imports[0]",
        ),
        (
            r#"[{"id":"button","symbol":"Button","package":"@mui/material","react_default_imports":["@mui/material/Button","@mui/material/Button"]}]"#,
            "components[0].react_default_imports[1]",
        ),
    ] {
        let fixture = tempfile::tempdir().unwrap();
        std::fs::create_dir(fixture.path().join("src")).unwrap();
        std::fs::create_dir(fixture.path().join("design-system")).unwrap();
        std::fs::write(
            fixture.path().join("design-system/registry.json"),
            format!(r#"{{"schema_version":1,"components":{components}}}"#),
        )
        .unwrap();
        let request = scan_request(fixture.path(), "snap-invalid-default-import-binding");

        let error = ReactLanguage::new().scan(&request).unwrap_err();

        assert!(error.to_string().contains(expected_field), "got: {error}");
    }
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
fn configured_scan_facts_records_timing_when_files_are_scanned() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small");
    let request = scan_request(&fixture_root, "snap-public-configured-facts");
    let facts = direct_configured_scan_facts(&fixture_root, &request);

    assert!(
        facts.metrics.parse_extract_ms >= 1,
        "public configured facts should record timing for {} scanned files",
        facts.metrics.files_scanned
    );
}

#[test]
fn configured_scan_facts_reports_zero_timing_when_no_files_are_scanned() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small");
    let mut request = scan_request(&fixture_root, "snap-public-configured-facts-empty");
    request
        .config
        .insert("roots".to_owned(), serde_json::json!(["missing"]));

    let facts = direct_configured_scan_facts(&fixture_root, &request);

    assert_eq!(facts.metrics.parse_extract_ms, 0);
}

#[test]
fn alias_usage_resolves_to_canonical_symbol() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/small");

    let request = scan_request(&fixture_root, "snap-alias");

    let facts = ReactLanguage::new()
        .scan(&request)
        .expect("scan should succeed");

    let alias_site = facts
        .usage_sites
        .iter()
        .find(|site| site.symbol == "PrimaryBtn")
        .expect("PrimaryBtn alias usage site must be present");

    assert_eq!(
        alias_site.registry_symbol.as_deref(),
        Some("PrimaryButton"),
        "alias must resolve to canonical PrimaryButton"
    );
}

#[test]
fn wrapper_fixture_reports_local_invocations_and_parent_attribution() {
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wrapper");
    let request = scan_request(&fixture_root, "snap-wrapper");
    let facts = ReactLanguage::new()
        .scan(&request)
        .expect("wrapper scan should succeed");

    assert_eq!(facts.counts.raw_invocations.local, 1);
    assert_eq!(facts.counts.raw_invocations.resolved, 3);
    assert_eq!(facts.counts.raw_invocations.total, 4);

    let episode_sites: Vec<_> = facts
        .usage_sites
        .iter()
        .filter(|site| site.symbol == "EpisodeCard")
        .collect();
    assert_eq!(episode_sites.len(), 1);
    assert_eq!(
        episode_sites[0].match_status,
        wax_contract::MatchStatus::Local
    );
    assert!(
        episode_sites[0]
            .parent
            .as_ref()
            .is_some_and(|parent| { parent.symbol == "DiscoverScreen" })
    );

    let tier_count = facts
        .usage_sites
        .iter()
        .filter(|site| {
            site.symbol == "Tier" && site.match_status == wax_contract::MatchStatus::Resolved
        })
        .count();
    let button_count = facts
        .usage_sites
        .iter()
        .filter(|site| {
            site.symbol == "Button" && site.match_status == wax_contract::MatchStatus::Resolved
        })
        .count();
    assert_eq!(tier_count, 1);
    assert_eq!(button_count, 2);

    assert!(facts.usage_sites.iter().any(|site| {
        site.symbol == "Button"
            && site
                .parent
                .as_ref()
                .is_some_and(|parent| parent.symbol == "DiscoverScreen")
    }));
}

#[test]
fn default_palette_import_resolves_discovered_package_scoped_token() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("design-system.json"),
        r##"{"schema_version":1,"tokens":[{"id":"default-blue9","key":"default.blue9","category":"color","package":"colors"}]}"##,
    )
    .unwrap();
    std::fs::write(
        root.join("src/Screen.tsx"),
        "import blue from 'colors'; export function Screen() { return <div style={{ color: blue.blue9 }} />; }",
    )
    .unwrap();
    let mut request = scan_request(root, "snap-default-palette-import");
    request.config.insert(
        "registry".to_owned(),
        serde_json::Value::String("design-system.json".to_owned()),
    );
    request
        .config
        .insert("packages".to_owned(), serde_json::json!({}));

    let facts = ReactLanguage::new().scan(&request).unwrap();

    assert_eq!(facts.token_sites.len(), 1);
    assert_eq!(facts.token_sites[0].token_id, "default-blue9");
    assert_eq!(facts.token_sites[0].key, "default.blue9");
}

fn scan_request(fixture_root: &Path, snapshot_id: &str) -> ScanRequest {
    let mut config = serde_json::Map::new();
    config.insert(
        "registry".to_owned(),
        serde_json::Value::String("design-system/registry.json".to_owned()),
    );
    config.insert("roots".to_owned(), serde_json::json!(["src"]));
    config.insert(
        "packages".to_owned(),
        serde_json::json!({
            "@acme/design-system": {
                "exports": {
                    ".": "src/ds/index.ts"
                }
            }
        }),
    );

    ScanRequest {
        request_type: ScanRequestType::Scan,
        api_version: WIRE_API_VERSION,
        language_id: LanguageId::try_from("react").expect("react id must be valid"),
        repo_root: fixture_root.display().to_string(),
        snapshot_id: snapshot_id.to_owned(),
        config,
    }
}

fn direct_configured_scan_facts(fixture_root: &Path, request: &ScanRequest) -> ScanFacts {
    let config = match parse_react_scan_config(&request.config).expect("config should parse") {
        ReactConfigMode::Configured(config) => config,
        ReactConfigMode::Scaffold => panic!("fixture config should be configured"),
    };
    let registry = load_react_registry(&fixture_root.join(&config.design_system_registry))
        .expect("registry should load");
    let collection = collect_react_source_files(fixture_root, &config.roots, &config.ignore)
        .expect("source files should collect");

    configured_scan_facts(
        request,
        &request.language_id,
        registry,
        collection,
        fixture_root,
        &config,
    )
    .expect("configured facts should assemble")
}

fn load_golden(path: &Path) -> serde_json::Value {
    let raw = std::fs::read_to_string(path).expect("golden.json must exist");
    serde_json::from_str(&raw).expect("golden.json must be valid JSON")
}

fn facts_golden_projection(facts: &ScanFacts) -> serde_json::Value {
    let mut value = serde_json::to_value(facts).expect("facts must serialize");
    let object = value
        .as_object_mut()
        .expect("serialized facts must be an object");
    object.remove("scanned_at");
    object.remove("snapshot_id");
    if let Some(language) = object.get_mut("language").and_then(|v| v.as_object_mut()) {
        language.remove("version");
    }
    if let Some(metrics) = object.get_mut("metrics").and_then(|v| v.as_object_mut()) {
        metrics.remove("parse_extract_ms");
    }
    object.remove("symbol_usage_summary");
    value
}

#[test]
fn scoped_token_sites_follow_imported_palette_bindings() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        r#"{
      "schema_version": 1, "tokens": [
        {"id":"blue","key":"blue.blue9","category":"color","package":"@radix-ui/colors"},
        {"id":"dark","key":"blueDark.blue9","category":"color","package":"@radix-ui/colors"},
        {"id":"gray","key":"gray.gray1","category":"color","package":"@radix-ui/colors"},
        {"id":"other-blue","key":"blue.blue9","category":"color","package":"other-palette"},
        {"id":"legacy","key":"theme[color]","category":"color"}
      ]
    }"#,
    )
    .unwrap();
    std::fs::write(
        root.join("src/Screen.tsx"),
        r#"import { blue as b, blue as light } from '@radix-ui/colors';
import * as palette from '@radix-ui/colors/subpath';
import { gray } from 'other-palette';
import type { blue as typeBlue } from '@radix-ui/colors';
import { type blue as inlineType } from '@radix-ui/colors';
import { blue as localBlue } from './local';
import { blue as aliasedBlue } from '@radix-ui/colors/local';
import { blue as other } from 'other-palette';

export function Screen() {
  const shadow = (b: any) => b.blue9;
  return <div style={{color: b.blue9, borderColor: light?.['blue9'],
    backgroundColor: palette.blueDark.blue9, fill: gray.gray1,
    outlineColor: theme[color]}}>
    {other.blue9}{blue.blue9}{typeBlue.blue9}{inlineType.blue9}
    {localBlue.blue9}{aliasedBlue.blue9}{b[color]}
  </div>;
}
"#,
    )
    .unwrap();
    let mut request = scan_request(root, "scoped-tokens");
    request.config.insert(
        "aliases".to_owned(),
        serde_json::json!({"@radix-ui/colors/local": ["src/local.ts"]}),
    );
    let facts = ReactLanguage::new().scan(&request).unwrap();
    assert!(facts.design_system_components.is_empty());
    let sites: Vec<_> = facts
        .token_sites
        .iter()
        .map(|site| {
            assert_eq!(site.parent.as_ref().unwrap().symbol, "Screen");
            (
                site.token_id.as_str(),
                site.key.as_str(),
                site.location.line,
                site.location.column,
            )
        })
        .collect();
    assert_eq!(
        sites,
        [
            ("blue", "blue.blue9", 12, Some(30)),
            ("blue", "blue.blue9", 12, Some(52)),
            ("dark", "blueDark.blue9", 13, Some(22)),
            ("legacy", "theme[color]", 14, Some(19)),
            ("other-blue", "blue.blue9", 15, Some(6)),
        ],
        "usage sites: {:#?}",
        facts.usage_sites
    );
}

#[test]
fn indexed_palette_sites_resolve_against_discovered_tokens() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::write(
        root.join("design-system/package.json"),
        r#"{"name":"colors","exports":"./index.ts"}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("design-system/index.ts"),
        r#"export const named = { light: '#000' };
export const indexed = { 500: '#123456', A100: '#654321' };
export const tuple = ['#abc', '#def'] as const;
export const sparse = [, '#123', 42, '#456'] as const;
"#,
    )
    .unwrap();
    let scan = scan_request(root, "indexed-palettes");
    let discovered = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: scan.language_id.clone(),
        repo_root: scan.repo_root.clone(),
        roots: vec!["design-system".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "tokens": [{"id": "legacy", "key": "legacy[500]", "category": "color"}]
        }))
        .unwrap(),
    })
    .unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        serde_json::to_vec(&discovered.document).unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("src/Screen.tsx"),
        r#"import { indexed as shades, named, tuple, sparse } from 'colors';
import * as palette from 'colors/subpath';
import { indexed } from 'other-colors';
export function Screen() {
  const shadow = (shades: string[]) => shades[500];
  return <div>
    {shades[500]}{shades['500']}{palette.indexed?.[0x1f4]}
    {named.light}{shades.A100}{tuple[0]}{tuple['1']}{sparse[3]}
    {shades[index]}{shades[250 * 2]}{indexed[500]}{palette['indexed.500']}
    {shades['0500']}{shades[500.5]}{sparse[0]}{sparse[2]}
    {legacy[500]}{legacy['500']}
  </div>;
}
"#,
    )
    .unwrap();

    let facts = ReactLanguage::new().scan(&scan).unwrap();

    assert_eq!(
        facts
            .token_sites
            .iter()
            .map(|site| (site.token_id.as_str(), site.location.line))
            .collect::<Vec<_>>(),
        [
            ("token:colors#indexed.500", 7),
            ("token:colors#indexed.500", 7),
            ("token:colors#indexed.500", 7),
            ("token:colors#named.light", 8),
            ("token:colors#indexed.A100", 8),
            ("token:colors#tuple.0", 8),
            ("token:colors#tuple.1", 8),
            ("token:colors#sparse.3", 8),
            ("legacy", 11),
        ]
    );
}

#[test]
fn scans_literal_inline_aspect_ratios_and_keeps_registry_references() {
    use wax_contract::{StyleContext, TokenCategory};

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        r#"{"schema_version":1,"tokens":[
            {"id":"wide","key":"Theme.wide","category":"ratio"},
            {"id":"square","key":"Theme.square","category":"aspect-ratio"}
        ]}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("src/Card.tsx"),
        r#"export const Card = () => <>
            <div style={{ aspectRatio: "16 / 9" }} />
            <div style={{ aspectRatio: 4 / 3 }} />
            <div style={{ aspectRatio: 1.5 }} />
            <div style={{ aspectRatio: "var(--aspect-wide)" }} />
            <div style={{ aspectRatio: Theme.wide }} />
            <div style={{ aspectRatio: Theme.square }} />
            <div style={{ aspectRatio: "auto" }} />
            <div style={{ aspectRatio: "16/0" }} />
            <div style={{ aspectRatio: width / 9 }} />
        </>;"#,
    )
    .unwrap();

    let facts = ReactLanguage::new()
        .scan(&scan_request(root, "inline-aspect-ratio"))
        .unwrap();
    let sites = facts
        .hardcoded_style_sites
        .iter()
        .map(|site| (site.value.as_str(), site.category, site.context))
        .collect::<Vec<_>>();
    assert_eq!(
        sites,
        [
            (
                "\"16 / 9\"",
                TokenCategory::AspectRatio,
                StyleContext::AspectRatio
            ),
            (
                "4 / 3",
                TokenCategory::AspectRatio,
                StyleContext::AspectRatio
            ),
            ("1.5", TokenCategory::AspectRatio, StyleContext::AspectRatio),
        ]
    );
    let json = serde_json::to_value(&facts).unwrap();
    assert_eq!(
        json["counts"]["tokens"]["token_references_by_category"]["aspect_ratio"],
        2
    );
    assert!(
        facts
            .token_sites
            .iter()
            .all(|site| site.category == TokenCategory::AspectRatio)
    );
}

#[test]
fn scans_tailwind_arbitrary_aspect_ratios() {
    use wax_contract::{StyleContext, TokenCategory};

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        r#"{"schema_version":1,"components":[]}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("src/Card.tsx"),
        r#"export const Card = () => (
            <div className="aspect-[4/3] md:aspect-[16_/_9] aspect-[1.5]
                aspect-[auto] aspect-[4/0] aspect-[var(--aspect-wide)] -aspect-[3] aspect-video" />
        );"#,
    )
    .unwrap();

    let facts = ReactLanguage::new()
        .scan(&scan_request(root, "tailwind-aspect-ratio"))
        .unwrap();
    let sites = facts
        .hardcoded_style_sites
        .iter()
        .map(|site| (site.value.as_str(), site.category, site.context))
        .collect::<Vec<_>>();
    assert_eq!(
        sites,
        [
            ("4/3", TokenCategory::AspectRatio, StyleContext::AspectRatio),
            (
                "16 / 9",
                TokenCategory::AspectRatio,
                StyleContext::AspectRatio
            ),
            ("1.5", TokenCategory::AspectRatio, StyleContext::AspectRatio),
        ]
    );
}

#[test]
fn exact_default_subpath_imports_resolve_to_the_same_components_as_named_imports() {
    let mut registry = serde_json::json!({
        "schema_version": 1,
        "components": [
            {"id": "mui.button", "symbol": "Button", "package": "@mui/material",
             "react_default_imports": ["@mui/material/Button"]},
            {"id": "mui.grid", "symbol": "Grid", "package": "@mui/material",
             "react_default_imports": ["@mui/material/Grid"]},
            {"id": "other.button", "symbol": "Button", "package": "other-ui"}
        ]
    });
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    std::fs::write(
        root.join("design-system/registry.json"),
        registry.to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join("src/Screen.tsx"),
        r#"import { Button, Grid } from '@mui/material';
import SaveButton from '@mui/material/Button';
import Layout from '@mui/material/Grid';
import ForeignButton from 'other-ui/Button';
import Unrelated from '@mui/material/internal/Button';
export function Shadow(SaveButton: React.ComponentType) { return <SaveButton />; }
export function HoistedShadow() {
  if (Math.random()) { var Layout = () => <div />; }
  return <Layout />;
}
export const Screen = () => <>
  <Button /><SaveButton /><Grid /><Layout />
  <ForeignButton /><Unrelated /><SaveButton.Icon />
</>;
"#,
    )
    .unwrap();
    let mut request = scan_request(root, "react-default-subpaths");
    let facts = ReactLanguage::new().scan(&request).unwrap();
    assert_eq!(
        resolved_components(&facts),
        [
            (
                "Button",
                "ds.@mui/material#Button",
                Some("@mui/material#Button")
            ),
            (
                "SaveButton",
                "ds.@mui/material#Button",
                Some("@mui/material#Button")
            ),
            ("Grid", "ds.Grid", Some("@mui/material#Grid")),
            ("Layout", "ds.Grid", Some("@mui/material#Grid")),
        ]
    );

    std::fs::write(
        root.join("src/LocalButton.tsx"),
        "export default function LocalButton() { return <button />; }",
    )
    .unwrap();
    request.config.insert(
        "aliases".into(),
        serde_json::json!({"@mui/material/Button": ["src/LocalButton.tsx"]}),
    );
    let local = ReactLanguage::new().scan(&request).unwrap();
    assert!(local.usage_sites.iter().any(|site| {
        site.symbol == "SaveButton" && site.match_status == wax_contract::MatchStatus::Local
    }));
    assert!(
        !resolved_components(&local)
            .iter()
            .any(|site| site.0 == "SaveButton")
    );

    for component in registry["components"].as_array_mut().unwrap() {
        component
            .as_object_mut()
            .unwrap()
            .remove("react_default_imports");
    }
    std::fs::write(
        root.join("design-system/registry.json"),
        registry.to_string(),
    )
    .unwrap();
    request.config.remove("aliases");
    let legacy = ReactLanguage::new().scan(&request).unwrap();
    assert_eq!(
        resolved_components(&legacy),
        [
            (
                "Button",
                "ds.@mui/material#Button",
                Some("@mui/material#Button")
            ),
            ("Grid", "ds.Grid", Some("@mui/material#Grid")),
        ]
    );
}

fn resolved_components(facts: &ScanFacts) -> Vec<(&str, &str, Option<&str>)> {
    facts
        .usage_sites
        .iter()
        .filter(|site| site.match_status == wax_contract::MatchStatus::Resolved)
        .map(|site| {
            let component = facts
                .design_system_components
                .iter()
                .find(|component| {
                    Some(component.registry_symbol.as_str()) == site.registry_symbol.as_deref()
                })
                .unwrap();
            (
                site.symbol.as_str(),
                component.id.as_str(),
                site.qualified_symbol.as_deref(),
            )
        })
        .collect()
}

#[test]
fn discovered_default_subpath_resolves_a_renamed_consumer_import() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for (path, contents) in [
        (
            "design-system/package.json",
            r#"{"name":"@acme/ui","exports":{".":"./src/index.js","./Button":"./src/Button/index.js","./Manual":"./src/Button/index.js","./*":"./src/*/index.js"}}"#,
        ),
        (
            "design-system/src/index.ts",
            "export { default as Button } from './Button/index.js';",
        ),
        (
            "design-system/src/Button/index.tsx",
            "export default function InternalButton() { return <button />; }",
        ),
        (
            "design-system/src/Link/index.ts",
            "export { default } from '../Button/index.js';",
        ),
        (
            "src/Screen.tsx",
            "import Save from '@acme/ui/Button'; import Link from '@acme/ui/Link'; import Manual from '@acme/ui/Manual'; export const Screen = () => <><Save /><Link /><Manual /></>;",
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    let mut discovery = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: root.display().to_string(),
        roots: vec!["design-system/src".into()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "ui.button", "symbol": "Button", "package": "@acme/ui",
                            "react_default_imports": ["@acme/ui/Manual"]}]
        }))
        .unwrap(),
    };
    let rediscover_and_scan = |discovery: &mut DiscoverRegistryRequest| {
        discovery.registry = discover_registry_details(discovery).unwrap().document;
        std::fs::write(
            root.join("design-system/registry.json"),
            serde_json::to_vec(&discovery.registry).unwrap(),
        )
        .unwrap();
        ReactLanguage::new()
            .scan(&scan_request(root, "discovered-default-subpath"))
            .unwrap()
    };

    let all_imports = [
        ("Save", "ds.Button", Some("@acme/ui#Button")),
        ("Link", "ds.Button", Some("@acme/ui#Button")),
        ("Manual", "ds.Button", Some("@acme/ui#Button")),
    ];
    assert_eq!(
        resolved_components(&rediscover_and_scan(&mut discovery)),
        all_imports
    );

    let route = root.join("design-system/src/Button/index.tsx");
    let manifest = root.join("design-system/package.json");
    let original_manifest = std::fs::read(&manifest).unwrap();
    std::fs::write(&manifest, "{").unwrap();
    assert_eq!(
        resolved_components(&rediscover_and_scan(&mut discovery)),
        all_imports
    );
    std::fs::write(&manifest, original_manifest).unwrap();

    std::fs::write(&route, "export default function ( {").unwrap();
    assert_eq!(
        resolved_components(&rediscover_and_scan(&mut discovery)),
        all_imports
    );

    std::fs::remove_file(&route).unwrap();
    std::fs::write(
        root.join("design-system/src/Button.tsx"),
        "export default function InternalButton() { return <button />; }",
    )
    .unwrap();
    std::fs::write(
        root.join("design-system/src/index.ts"),
        "export { default as Button } from './Button.js';",
    )
    .unwrap();
    std::fs::write(
        root.join("design-system/src/Link/index.ts"),
        "export { default } from '../Button.js';",
    )
    .unwrap();
    std::fs::write(
        manifest,
        r#"{"name":"@acme/ui","exports":{".":"./src/index.js","./*":"./src/*/index.js"}}"#,
    )
    .unwrap();
    assert_eq!(
        resolved_components(&rediscover_and_scan(&mut discovery)),
        [all_imports[1], all_imports[2]]
    );
}

#[test]
fn discovered_compound_members_resolve_named_and_namespace_jsx() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for (path, contents) in [
        ("design-system/package.json", r#"{"name":"@acme/ui"}"#),
        (
            "design-system/index.ts",
            "export { Compound as Input, Select, Table, AppShell } from './components';",
        ),
        (
            "design-system/components.tsx",
            r#"
function InternalInput() { return <input />; }
export const Compound = InternalInput as typeof InternalInput;
function Search() { return <input type="search" />; }
Compound.Search = Search;
Compound.Size = 12;
export function Select() { return <select />; }
Object.assign(Select, { Option: () => <option /> });
export function Table() { return <table />; }
Table.Column = () => <td />;
export function AppShell() { return <section />; }
AppShell.Main = () => <main />;
function Private() { return <section />; }
Private.Search = Search;
export function Dynamic() { return <section />; }
Dynamic[key] = Search;
"#,
        ),
        (
            "src/Screen.tsx",
            r#"
import { Input as Field, Select, Table, Dynamic } from '@acme/ui';
import * as UI from '@acme/ui';
import { Input } from '@other/ui';
export const Screen = () => <>
  <Field.Search /><Select.Option /><Table.Column /><UI.AppShell.Main />
  <Input.Search /><Field.Size /><UI.Private.Search /><Dynamic.Search />
</>;
"#,
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    let mut scan = scan_request(root, "discovered-compound");
    scan.config.remove("packages");
    let language = ReactLanguage::new();
    let roots = vec!["design-system".to_owned()];
    let discovered = language
        .discover(&wax_lang_api::DiscoverRequest {
            request_type: wax_lang_api::DiscoverRequestType::Discover,
            api_version: WIRE_API_VERSION,
            language_id: scan.language_id.clone(),
            repo_root: scan.repo_root.clone(),
            roots,
        })
        .unwrap();
    let components: Vec<_> = discovered
        .components
        .iter()
        .map(|component| {
            serde_json::json!({
                "id": component.symbol,
                "symbol": component.symbol,
                "package": component.package,
            })
        })
        .collect();
    std::fs::write(
        root.join("design-system/registry.json"),
        serde_json::to_vec(&serde_json::json!({"schema_version": 1, "components": components}))
            .unwrap(),
    )
    .unwrap();

    let facts = language.scan(&scan).unwrap();
    assert_eq!(
        facts.status,
        wax_contract::ScanStatus::Complete,
        "{:?}",
        facts.diagnostics
    );
    assert_eq!(
        resolved_components(&facts),
        [
            (
                "Field.Search",
                "ds.Input.Search",
                Some("@acme/ui#Input.Search")
            ),
            (
                "Select.Option",
                "ds.Select.Option",
                Some("@acme/ui#Select.Option")
            ),
            (
                "Table.Column",
                "ds.Table.Column",
                Some("@acme/ui#Table.Column")
            ),
            (
                "UI.AppShell.Main",
                "ds.AppShell.Main",
                Some("@acme/ui#AppShell.Main")
            ),
        ]
    );
}

#[test]
fn scan_resolves_root_and_subpath_imports_for_either_registry_package_form() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/package-subpaths");
    let mut request = scan_request(&root, "package-subpaths");
    request.config.remove("packages");

    let facts = ReactLanguage::new().scan(&request).unwrap();
    let observed: Vec<_> = facts
        .usage_sites
        .iter()
        .map(|site| {
            (
                site.symbol.as_str(),
                site.match_status,
                site.registry_symbol.as_deref(),
            )
        })
        .collect();
    use wax_contract::MatchStatus::{Candidate, Resolved, Unresolved};
    assert_eq!(
        observed,
        [
            ("RootBadge", Unresolved, None),
            ("SubpathBadge", Resolved, Some("Badge")),
            ("RootButton", Resolved, Some("Button")),
            ("SubpathButton", Resolved, Some("Button")),
            ("Panel", Resolved, Some("@acme/ui/panel#Panel")),
            ("RootPanel", Candidate, Some("@acme/ui/button#Panel")),
            ("SiblingBadge", Unresolved, None),
            ("OtherBadge", Unresolved, None),
        ]
    );
}

#[test]
fn subpath_resolution_evidence_keeps_the_observed_import_specifier() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/package-subpaths");
    let mut request = scan_request(&root, "package-subpaths-evidence");
    request.config.remove("packages");
    let facts = ReactLanguage::new().scan(&request).unwrap();
    let site = facts
        .usage_sites
        .iter()
        .find(|site| site.symbol == "SubpathBadge")
        .unwrap();
    assert_eq!(
        site.resolution_evidence.package.as_deref(),
        Some("@acme/ui/badge")
    );
}

#[test]
fn configured_root_import_requires_a_unique_subpath_export_of_the_same_binding() {
    use wax_contract::{CalleeOrigin::*, MatchStatus::*, ResolutionEvidenceKind::*};

    for (target, proven) in [
        (Some("design-system/src/badge.tsx"), true),
        (None, false),
        (Some("design-system/src/button-entry.ts"), false),
    ] {
        let mut request = configured_package_subpath_request();
        if let Some(target) = target {
            request.config["packages"]["@acme/ui"]["exports"]["./badge"] =
                serde_json::json!(target);
        }
        let facts = ReactLanguage::new().scan(&request).unwrap();
        let root_badge = if proven {
            (Some("Badge"), Resolved, Registry, RegistryPackageMatch)
        } else {
            (None, Unresolved, Application, PackageMismatch)
        };
        for (written, package, (identity, status, origin, kind)) in [
            ("RootBadge", "@acme/ui", root_badge),
            (
                "RootPanel",
                "@acme/ui",
                (
                    Some("@acme/ui/button#Panel"),
                    Candidate,
                    Registry,
                    RegistryImportAmbiguous,
                ),
            ),
            (
                "OtherBadge",
                "@other/ui/badge",
                (None, Unresolved, External, PackageMismatch),
            ),
        ] {
            assert_registry_usage(&facts, written, package, (identity, status, origin, kind));
        }
        let counts = &facts.counts.registry;
        assert_eq!(counts.used_component_count, 4);
        assert_eq!(
            counts.resolved_raw_invocation_count,
            if proven { 5 } else { 4 }
        );
        assert_eq!(counts.candidate_raw_invocation_count, 1);
    }
}

#[test]
fn configured_root_rename_resolves_to_the_registered_subpath_binding() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::create_dir(root.join("design-system")).unwrap();
    for (path, source) in [
        (
            "src/App.tsx",
            "import { Action } from '@acme/ui'; export const App = () => <Action />;",
        ),
        (
            "design-system/index.ts",
            "export { Badge as Action } from './badge';",
        ),
        (
            "design-system/badge.tsx",
            "export const Badge = () => <span />;",
        ),
        (
            "design-system/registry.json",
            r#"{"schema_version":1,"components":[{"id":"ui.badge","symbol":"Badge","package":"@acme/ui/badge"}]}"#,
        ),
    ] {
        std::fs::write(root.join(path), source).unwrap();
    }
    let mut request = scan_request(root, "renamed-root-export");
    request.config["roots"] = serde_json::json!(["src", "design-system"]);
    request.config["packages"] = serde_json::json!({
        "@acme/ui": {
            "exports": {
                ".": "design-system/index.ts",
                "./badge": "design-system/badge.tsx"
            }
        }
    });

    let facts = ReactLanguage::new().scan(&request).unwrap();
    assert_registry_usage(
        &facts,
        "Action",
        "@acme/ui",
        (
            Some("Badge"),
            MatchStatus::Resolved,
            CalleeOrigin::Registry,
            ResolutionEvidenceKind::RegistryPackageMatch,
        ),
    );
}

#[test]
fn a_path_alias_cannot_supply_package_export_proof() {
    let mut request = configured_package_subpath_request();
    request.config["packages"]["@acme/ui"]["exports"] = serde_json::json!({
        "./badge": "design-system/src/badge.tsx"
    });
    request.config.insert(
        "aliases".to_owned(),
        serde_json::json!({
            "@acme/ui": ["design-system/src/badge.tsx"]
        }),
    );
    let facts = ReactLanguage::new().scan(&request).unwrap();
    assert_registry_usage(
        &facts,
        "RootBadge",
        "@acme/ui",
        (
            None,
            MatchStatus::Unresolved,
            CalleeOrigin::Application,
            ResolutionEvidenceKind::PackageMismatch,
        ),
    );
}

fn configured_package_subpath_request() -> ScanRequest {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/package-subpaths");
    let mut request = scan_request(&root, "configured-package-subpaths");
    request.config["registry"] = serde_json::json!("design-system/scan-registry.json");
    request.config["roots"] = serde_json::json!(["src", "design-system/src"]);
    request.config["packages"] = serde_json::json!({
        "@acme/ui": {
            "exports": {
                ".": "design-system/src/index.ts",
                "./button": "design-system/src/button-entry.ts"
            }
        }
    });
    request
}

#[test]
fn exact_named_imports_resolve_to_their_own_package_with_or_without_exports() {
    let mut request = configured_package_subpath_request();
    for configured in [true, false] {
        if !configured {
            request.config.remove("packages");
        }
        let facts = ReactLanguage::new().scan(&request).unwrap();
        for (written, specifier, identity) in [
            ("RootButton", "@acme/ui", "@acme/ui#Button"),
            ("SubpathButton", "@acme/ui/button", "@acme/ui/button#Button"),
        ] {
            assert_registry_usage(
                &facts,
                written,
                specifier,
                (
                    Some(identity),
                    MatchStatus::Resolved,
                    CalleeOrigin::Registry,
                    ResolutionEvidenceKind::RegistryPackageMatch,
                ),
            );
        }
    }
}

#[test]
fn configured_root_import_cannot_resolve_a_different_component_by_local_alias() {
    let (_fixture, request) = scan_package_sources(
        "import { ButtonGroup as Button } from '@acme/ui'; export const App = () => <Button />;",
        "export { Button, ButtonGroup } from './button';",
        "export const Button = () => <button />; export const ButtonGroup = () => <div />;",
        r#"[{"id":"ui.button","symbol":"Button","package":"@acme/ui/button"}]"#,
    );
    let facts = ReactLanguage::new().scan(&request).unwrap();
    assert_registry_usage(
        &facts,
        "Button",
        "@acme/ui",
        (
            None,
            MatchStatus::Unresolved,
            CalleeOrigin::Application,
            ResolutionEvidenceKind::PackageMismatch,
        ),
    );
}

fn scan_package_sources(
    app: &str,
    root_export: &str,
    button_export: &str,
    components: &str,
) -> (tempfile::TempDir, ScanRequest) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for (path, source) in [
        ("src/App.tsx", app),
        ("design-system/index.ts", root_export),
        ("design-system/button.tsx", button_export),
        (
            "design-system/registry.json",
            &format!(r#"{{"schema_version":1,"components":{components}}}"#),
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
    let mut request = scan_request(root, "configured-package-exports");
    request.config["roots"] = serde_json::json!(["src", "design-system"]);
    request.config["packages"] = serde_json::json!({
        "@acme/ui": {
            "exports": {
                ".": "design-system/index.ts",
                "./button": "design-system/button.tsx"
            }
        }
    });
    (fixture, request)
}

#[test]
fn both_default_import_spellings_use_the_registered_default_mapping() {
    let (_fixture, mut request) = scan_package_sources(
        "import Plain from '@acme/ui/button';
         import { default as Renamed } from '@acme/ui/button';
         export const App = () => <><Plain /><Renamed /></>;",
        "export { default as Button } from './button';",
        "export default function Button() { return <button />; }",
        r#"[
            {"id":"ui.button","symbol":"Button","package":"@acme/ui","react_default_imports":["@acme/ui/button"]},
            {"id":"ui.subpath-button","symbol":"Button","package":"@acme/ui/button"}
        ]"#,
    );
    for configured in [true, false] {
        if !configured {
            request.config.remove("packages");
        }
        let facts = ReactLanguage::new().scan(&request).unwrap();
        for written in ["Plain", "Renamed"] {
            assert_registry_usage(
                &facts,
                written,
                "@acme/ui/button",
                (
                    Some("@acme/ui#Button"),
                    MatchStatus::Resolved,
                    CalleeOrigin::Registry,
                    ResolutionEvidenceKind::RegistryPackageMatch,
                ),
            );
        }
    }
}

#[test]
fn configured_root_import_through_deep_barrels_stays_unresolved() {
    let (fixture, mut request) = scan_package_sources(
        "import { Button } from '@acme/ui'; export const App = () => <Button />;",
        "export { Button } from './components';",
        "export const Button = () => <button />;",
        r#"[
            {"id":"ui.button","symbol":"Button","package":"@acme/ui/button"},
            {"id":"other.button","symbol":"Button","package":"@other/ui"}
        ]"#,
    );
    for (path, contents) in [
        ("components.ts", "export { Button } from './button-entry';"),
        ("button-entry.ts", "export { Button } from './button';"),
    ] {
        std::fs::write(fixture.path().join("design-system").join(path), contents).unwrap();
    }
    request.config["packages"]["@acme/ui"]["exports"]["./button"] =
        serde_json::json!("design-system/button-entry.ts");
    let facts = ReactLanguage::new().scan(&request).unwrap();
    assert_registry_usage(
        &facts,
        "Button",
        "@acme/ui",
        (
            None,
            MatchStatus::Unresolved,
            CalleeOrigin::Application,
            ResolutionEvidenceKind::PackageMismatch,
        ),
    );
    assert_eq!(facts.counts.registry.resolved_raw_invocation_count, 0);
}

#[track_caller]
fn assert_registry_usage(
    facts: &ScanFacts,
    written: &str,
    package: &str,
    expected: (
        Option<&str>,
        MatchStatus,
        CalleeOrigin,
        ResolutionEvidenceKind,
    ),
) {
    let site = facts
        .usage_sites
        .iter()
        .find(|site| site.symbol == written)
        .unwrap_or_else(|| panic!("no usage site for {written}"));
    let (identity, status, origin, kind) = expected;
    assert_eq!(
        (
            site.registry_symbol.as_deref(),
            site.match_status,
            site.callee_origin,
            &site.resolution_evidence,
        ),
        (
            identity,
            status,
            origin,
            &ResolutionEvidence {
                kind,
                package: Some(package.to_owned()),
            }
        ),
        "{written} imported from {package}"
    );
}
