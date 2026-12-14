use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use sha2::{Digest, Sha256};
use wax_core::paths::WaxHome;
use wax_core::registry_discovery::{
    RegistryDiscoverError, RegistryDiscoverOptions, discover_registry,
};
use wax_core::subprocess_discover::DiscoverError;
use wax_lang_api::WireErrorCode;

fn bytes_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            use std::fmt::Write;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

struct TestRepo {
    path: PathBuf,
}

impl TestRepo {
    fn new(name: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time should be after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("wax-core-{name}-{nonce}"));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn compose_fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../wax-lang-compose/tests/fixtures/discover/design-system/src/main/kotlin")
}

fn compose_fixture_design_system_dir() -> PathBuf {
    compose_fixture_root()
        .parent()
        .and_then(|path| path.parent())
        .and_then(|path| path.parent())
        .expect("compose design-system fixture directory")
        .to_path_buf()
}

fn link_compose_fixture_into_repo(repo: &Path) {
    copy_dir_all(
        &compose_fixture_design_system_dir(),
        &repo.join("design-system"),
    )
    .expect("copy compose fixture");
}

fn copy_dir_all(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn compose_config_json(roots: &[&str]) -> String {
    let roots_json: Vec<String> = roots.iter().map(|root| format!("\"{root}\"")).collect();
    format!(
        r#"{{
  "schema_version": 2,
  "languages": {{
    "compose": {{
      "roots": [{roots}]
    }}
  }}
}}
"#,
        roots = roots_json.join(", ")
    )
}

fn write_compose_config_with_roots(repo: &Path, roots: &[&str]) {
    let wax_dir = repo.join(".wax");
    fs::create_dir_all(&wax_dir).expect("create .wax directory");
    fs::write(wax_dir.join("wax.config.json"), compose_config_json(roots))
        .expect("write wax config");
}

fn write_compose_config_with_grouped_roots(repo: &Path, roots: &[&str]) {
    let wax_dir = repo.join(".wax");
    fs::create_dir_all(&wax_dir).expect("create .wax directory");
    let roots_json: Vec<String> = roots.iter().map(|root| format!("\"{root}\"")).collect();
    fs::write(
        wax_dir.join("wax.config.json"),
        format!(
            r#"{{
  "schema_version": 2,
  "languages": {{
    "compose": {{
      "roots": {{"design-system": [{roots}]}}
    }}
  }}
}}
"#,
            roots = roots_json.join(", ")
        ),
    )
    .expect("write grouped wax config");
}

fn write_config_with_registry_object(repo: &Path, language_id: &str, registry_json: &str) {
    fs::create_dir_all(repo.join(".wax")).expect("create .wax directory");
    fs::write(
        repo.join(".wax/wax.config.json"),
        format!(
            r#"{{
  "schema_version": 2,
  "languages": {{
    "{language_id}": {{
      "registry": {registry_json}
    }}
  }}
}}
"#
        ),
    )
    .expect("write wax config with registry object");
}

fn write_compose_lockfile(repo: &Path) {
    fs::create_dir_all(repo.join(".wax")).expect("create .wax directory");
    fs::write(
        repo.join(".wax/wax.lock.json"),
        r#"{
  "schema_version": 2,
  "engine_api_version": 1,
  "wax_version": "0.0.0",
  "registries": {},
  "languages": {
    "compose": {
      "version": "0.1.0",
      "api_version": 1,
      "source": "https://example.invalid/compose-index.json",
      "resolved": {
        "target": "x86_64-unknown-linux-gnu",
        "url": "https://example.invalid/compose-0.1.0.tgz",
        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "signature": null
      }
    }
  }
}
"#,
    )
    .expect("write compose lockfile");
}

fn write_multi_language_config(repo: &Path) {
    fs::create_dir_all(repo.join(".wax")).expect("create .wax directory");
    fs::write(
        repo.join(".wax/wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {
    "compose": {
      "roots": ["design-system/src/main/kotlin"]
    },
    "react": {
      "roots": ["design-system/src"]
    }
  }
}
"#,
    )
    .expect("write multi-language wax config");
}

fn write_multi_language_lockfile(repo: &Path) {
    fs::create_dir_all(repo.join(".wax")).expect("create .wax directory");
    fs::write(
        repo.join(".wax/wax.lock.json"),
        r#"{
  "schema_version": 2,
  "engine_api_version": 1,
  "wax_version": "0.0.0",
  "registries": {},
  "languages": {
    "compose": {
      "version": "0.1.0",
      "api_version": 1,
      "source": "https://example.invalid/compose-index.json",
      "resolved": {
        "target": "x86_64-unknown-linux-gnu",
        "url": "https://example.invalid/compose-0.1.0.tgz",
        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "signature": null
      }
    },
    "react": {
      "version": "0.1.0",
      "api_version": 1,
      "source": "https://example.invalid/react-index.json",
      "resolved": {
        "target": "x86_64-unknown-linux-gnu",
        "url": "https://example.invalid/react-0.1.0.tgz",
        "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "signature": null
      }
    }
  }
}
"#,
    )
    .expect("write multi-language lockfile");
}

fn install_compose_pack_fixture() -> TestRepo {
    install_discover_fixture_pack(
        "compose",
        "0.1.0",
        r#"{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["PrimaryButton","SecondaryButton","QualifiedButton"],"diagnostics":[]}"#,
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    )
}

fn install_react_discover_fixture_pack() -> TestRepo {
    install_discover_fixture_pack(
        "react",
        "0.1.0",
        r#"{"type":"discover_symbols","api_version":1,"language_id":"react","symbols":["Button"],"diagnostics":[]}"#,
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    )
}

fn install_discover_fixture_pack(
    language_id: &str,
    version: &str,
    response_json: &str,
    sha256: &str,
) -> TestRepo {
    let wax_home = TestRepo::new("registry-discover-home");
    let install_dir = wax_home
        .path()
        .join(format!("langs/{language_id}/{version}"));
    fs::create_dir_all(&install_dir).expect("create language install dir");

    let script_path = install_dir.join(format!("wax-lang-{language_id}"));
    fs::write(
        &script_path,
        format!(
            r#"#!/bin/sh
request=$(cat)
case "$request" in
  *'"type":"capabilities"'*)
    cat <<'JSON'
{{"type":"capabilities","api_version":1,"language_id":"{language_id}","registry_details_v1":false}}
JSON
    ;;
  *)
    printf '%s' "$request" > "$(dirname "$0")/last-discover-request.json"
    cat <<'JSON'
{response_json}
JSON
    ;;
esac
"#
        ),
    )
    .expect("write fixture language pack script");
    #[cfg(unix)]
    {
        let mut permissions = fs::metadata(&script_path)
            .expect("read fixture script metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script_path, permissions).expect("set fixture script permissions");
    }

    fs::write(
        install_dir.join("manifest.json"),
        format!(
            r#"{{
  "id": "{language_id}",
  "version": "{version}",
  "api_version": 1,
  "command": ["./wax-lang-{language_id}"],
  "target": "x86_64-unknown-linux-gnu",
  "sha256": "{sha256}",
  "ecosystem": "test",
  "parser_name": "fixture",
  "parser_version": "1.0.0"
}}
"#
        ),
    )
    .expect("write fixture manifest");

    fs::write(
        wax_home.path().join("state.json"),
        format!(
            r#"{{
  "installed_languages": {{
    "{language_id}": {{
      "{version}": {{ "install_dir": "{}" }}
    }}
  }}
}}
"#,
            install_dir.display()
        ),
    )
    .expect("write fixture state file");

    wax_home
}

fn install_rich_discover_fixture_pack() -> TestRepo {
    let language_id = "compose";
    let version = "0.1.0";
    let wax_home = TestRepo::new("registry-rich-home");
    let install_dir = wax_home
        .path()
        .join(format!("langs/{language_id}/{version}"));
    fs::create_dir_all(&install_dir).expect("create language install dir");
    let script_path = install_dir.join("wax-lang-compose");
    fs::write(
        &script_path,
        r##"#!/bin/sh
request=$(cat)
case "$request" in
  *'"type":"capabilities"'*)
    printf '%s\n' '{"type":"capabilities","api_version":1,"language_id":"compose","registry_details_v1":true}'
    ;;
  *'"type":"discover_registry"'*'"publisher":"css-conflict"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"tokens":[{"id":"light","key":"blueDark.blue9","category":"color","package":"design"}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*'"publisher":"css-reused-id"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"tokens":[{"id":"light","key":"blue.blue9","category":"color","package":"foreign"}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*'"publisher":"css-duplicate-match"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"tokens":[{"id":"first","key":"blue.blue9","category":"color","package":"design"},{"id":"second","key":"blue.blue9","category":"color","package":"design"}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*'"publisher":"css-variants"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"tokens":[{"id":"generated-blue","key":"blue.blue9","category":"color","package":"design","value":"\u0023ffffff","details":{"status":"complete","documentation":"Fresh details"}}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*'"publisher":"scoped-tokens"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"tokens":[{"id":"fresh-blue","key":"Colors.blue","category":"color","package":"design"},{"id":"foreign-blue","key":"Colors.blue","category":"color","package":"foreign"}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*'"publisher":"palette-refresh"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"tokens":[{"id":"token:design#blue.blue9","key":"blue.blue9","category":"color","package":"design","value":"#0090ff","details":{"status":"complete","discovered_literal_value":"#0090ff"}},{"id":"token:design#blue.blue10","key":"blue.blue10","category":"color","package":"design","value":"#0588f0","details":{"status":"complete","discovered_literal_value":"#0588f0"}}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*'"id":"button"'*)
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":{"schema_version":1,"components":[{"id":"button","symbol":"Button","metadata":{"sources":[{"kind":"documentation","path":"pack-injected.md"}]},"details":{"status":"partial","documentation":"Generated docs"}},{"id":"card","symbol":"Card","metadata":{"sources":[{"kind":"example","path":"secret.txt"}]},"details":{"status":"complete"}}]},"diagnostics":[]}'
    ;;
  *'"type":"discover_registry"'*)
    case "$request" in
      *'"id":"ds.button"'*'"publisher":"fail-enrichment"'*)
        printf '%s\n' '{"type":"error","api_version":1,"language_id":"compose","code":"config_invalid","message":"cannot enrich seed","diagnostics":[]}'
        exit 0
        ;;
    esac
    registry=$(printf '%s' "$request" | sed -e 's/^.*"registry"://' -e 's/}$//' -e 's/"symbol":"Button"/"symbol":"Button","details":{"status":"complete"}/')
    printf '%s\n' '{"type":"registry_details","api_version":1,"language_id":"compose","document":' "$registry" ',"diagnostics":[]}'
    ;;
  *)
    printf '%s\n' '{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["Button"],"diagnostics":[{"severity":"info","code":"symbols-discovered","message":"Discovered Button"}]}'
    ;;
esac
"##,
    )
    .expect("write rich fixture language pack script");
    #[cfg(unix)]
    {
        let mut permissions = fs::metadata(&script_path)
            .expect("read fixture script metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script_path, permissions).expect("set fixture script permissions");
    }
    fs::write(
        install_dir.join("manifest.json"),
        r#"{
  "id": "compose",
  "version": "0.1.0",
  "api_version": 1,
  "command": ["./wax-lang-compose"],
  "target": "x86_64-unknown-linux-gnu",
  "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
}
"#,
    )
    .expect("write rich fixture manifest");
    fs::write(
        wax_home.path().join("state.json"),
        format!(
            "{}\n",
            serde_json::to_string(&json!({
                "installed_languages": {
                    "compose": {
                        "0.1.0": {"install_dir": install_dir}
                    }
                }
            }))
            .unwrap()
        ),
    )
    .expect("write rich fixture state");
    wax_home
}

fn discover_with_config_roots(
    repo: &Path,
    home: WaxHome,
) -> Result<wax_core::registry_discovery::RegistryDiscoverResult, RegistryDiscoverError> {
    discover_registry(RegistryDiscoverOptions {
        repo_root: repo,
        wax_home: Some(home),
        language_id: "compose",
        roots: vec![],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
}

fn discover_with_config_roots_write(
    repo: &Path,
    home: WaxHome,
) -> Result<wax_core::registry_discovery::RegistryDiscoverResult, RegistryDiscoverError> {
    discover_registry(RegistryDiscoverOptions {
        repo_root: repo,
        wax_home: Some(home),
        language_id: "compose",
        roots: vec![],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
}

#[test]
fn discovery_remembers_design_system_in_explicit_home() {
    let repo = TestRepo::new("registry-discovery-remember");
    let wax_home = install_compose_pack_fixture();

    discover_registry(RegistryDiscoverOptions {
        repo_root: repo.path(),
        wax_home: Some(WaxHome::new(wax_home.path())),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: false,
        design_system_id: Some("acme"),
        design_system_name: Some("Acme"),
    })
    .expect("discover with the pack installed in the explicit home");

    let systems = wax_core::registry_memory::list_remembered_design_systems(
        wax_home.path().join("state.json"),
    )
    .expect("load remembered systems from the explicit home");
    assert_eq!(systems[0].id, "acme");
}

#[test]
fn first_rich_discovery_enumerates_and_enriches_components_without_force() {
    let repo = TestRepo::new("registry-discovery-first-rich");
    let wax_home = install_rich_discover_fixture_pack();
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);

    let result = discover_with_config_roots(repo.path(), WaxHome::new(wax_home.path()))
        .expect("first rich preview");

    assert_eq!(
        result.registry["components"],
        json!([{
            "id": "ds.button",
            "symbol": "Button",
            "details": {"status": "complete"}
        }])
    );
    assert_eq!(result.diagnostics[0].code, "symbols-discovered");
}

#[test]
fn first_rich_write_populates_token_only_registry_and_preserves_authored_fields() {
    let repo = TestRepo::new("registry-discovery-token-only");
    let wax_home = install_rich_discover_fixture_pack();
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    let path = repo.path().join(".wax/compose.registry.json");
    let original = json!({
        "schema_version": 1,
        "tokens": [{
            "id": "color.brand",
            "key": "color.brand",
            "category": "color",
            "metadata": {"description": "Creator token"},
            "customTokenField": true
        }],
        "publisher": "design-systems"
    });
    fs::write(&path, original.to_string()).expect("write token-only registry");

    discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect("populate token-only registry");

    let written: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(written["components"][0]["symbol"], "Button");
    assert_eq!(written["tokens"], original["tokens"]);
    assert_eq!(written["publisher"], original["publisher"]);
}

#[test]
fn rich_rediscovery_refreshes_generated_values_and_keeps_authored_ones() {
    let repo = TestRepo::new("registry-discovery-palette-refresh");
    let wax_home = install_rich_discover_fixture_pack();
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    let path = repo.path().join(".wax/compose.registry.json");
    let seed = |id: &str, key: &str, value: &str, marker: Option<&str>| {
        let mut token = json!({
            "id": id, "key": key, "category": "color", "package": "design", "value": value,
            "aliases": ["kept"]
        });
        if let Some(marker) = marker {
            token["details"] = json!({"status": "complete", "discovered_literal_value": marker});
        }
        token
    };
    let original = json!({
        "schema_version": 1,
        "tokens": [
            seed("token:design#blue.blue9", "blue.blue9", "#000000", Some("#000000")),
            seed("token:design#blue.blue10", "blue.blue10", "#authored", Some("#000001")),
        ],
        "publisher": "palette-refresh"
    });
    fs::write(&path, original.to_string()).expect("write seeded registry");

    discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect("refresh palette tokens");

    let written: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let tokens = written["tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 2);
    let blue9 = tokens.iter().find(|t| t["key"] == "blue.blue9").unwrap();
    assert_eq!(blue9["value"], "#0090ff");
    assert_eq!(blue9["details"]["discovered_literal_value"], "#0090ff");
    assert_eq!(blue9["aliases"], json!(["kept"]));
    let blue10 = tokens.iter().find(|t| t["key"] == "blue.blue10").unwrap();
    assert_eq!(blue10["value"], "#authored");
    assert!(blue10["details"].get("discovered_literal_value").is_none());
}

#[test]
fn failed_rich_bootstrap_preserves_token_only_registry() {
    let repo = TestRepo::new("registry-discovery-bootstrap-failure");
    let wax_home = install_rich_discover_fixture_pack();
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    let path = repo.path().join(".wax/compose.registry.json");
    let original = br#"{"schema_version":1,"tokens":[{"id":"brand","key":"Brand","category":"color"}],"publisher":"fail-enrichment"}"#;
    fs::write(&path, original).expect("write token-only registry");

    let error = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect_err("enrichment failed");

    assert!(matches!(
        error,
        RegistryDiscoverError::DiscoverSubprocess(DiscoverError::Wire {
            code: WireErrorCode::ConfigInvalid,
            ..
        })
    ));
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn generated_registry_json_contains_schema_version_1() {
    let registry = dry_run_registry();

    assert_eq!(registry["schema_version"], json!(1));
}

#[test]
fn generated_ids_use_ds_kebab_case_symbol() {
    let registry = dry_run_registry();
    let components = registry["components"].as_array().expect("components array");

    let ids: Vec<&str> = components
        .iter()
        .map(|component| {
            component["id"]
                .as_str()
                .expect("component id should be a string")
        })
        .collect();

    assert_eq!(
        ids,
        vec![
            "ds.primary-button",
            "ds.qualified-button",
            "ds.secondary-button"
        ]
    );
}

#[test]
fn generated_ids_split_acronym_boundaries() {
    let repo = TestRepo::new("registry-discovery-acronym");
    let source_root = repo.path().join("src/main/kotlin");
    fs::create_dir_all(&source_root).expect("create source root");
    fs::write(
        source_root.join("Components.kt"),
        r#"import androidx.compose.runtime.Composable

@Composable
fun XMLButton() {}
"#,
    )
    .expect("write kotlin fixture");
    write_compose_lockfile(repo.path());
    let wax_home = install_discover_fixture_pack(
        "compose",
        "0.1.0",
        r#"{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["XMLButton"],"diagnostics":[]}"#,
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![source_root],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("dry run should succeed");

    assert_eq!(
        result.registry["components"],
        json!([
            {
                "id": "ds.xml-button",
                "symbol": "XMLButton",
                "details": {"status": "unavailable"}
            }
        ])
    );
}

#[test]
fn conflicting_symbols_with_same_generated_id_are_rejected() {
    let repo = TestRepo::new("registry-discovery-id-collision");
    let source_root = repo.path().join("src/main/kotlin");
    fs::create_dir_all(&source_root).expect("create source root");
    fs::write(
        source_root.join("Components.kt"),
        r#"import androidx.compose.runtime.Composable

@Composable
fun XMLButton() {}

@Composable
fun XmlButton() {}
"#,
    )
    .expect("write kotlin fixture");
    write_compose_lockfile(repo.path());
    let wax_home = install_discover_fixture_pack(
        "compose",
        "0.1.0",
        r#"{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["XMLButton","XmlButton"],"diagnostics":[]}"#,
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );

    let err = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![source_root],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect_err("colliding generated ids should fail");

    match err {
        RegistryDiscoverError::IdCollision {
            id,
            first_symbol,
            second_symbol,
        } => {
            assert_eq!(id, "ds.xml-button");
            assert_eq!(first_symbol, "XMLButton");
            assert_eq!(second_symbol, "XmlButton");
        }
        other => panic!("expected id collision error, got {other}"),
    }
}

#[test]
fn output_components_are_sorted() {
    let registry = dry_run_registry();
    let components = registry["components"].as_array().expect("components array");

    let symbols: Vec<&str> = components
        .iter()
        .map(|component| {
            component["symbol"]
                .as_str()
                .expect("component symbol should be a string")
        })
        .collect();

    assert_eq!(
        symbols,
        vec!["PrimaryButton", "QualifiedButton", "SecondaryButton"]
    );
}

#[test]
fn duplicate_symbols_collapse_to_one_component() {
    let registry = dry_run_registry();
    let components = registry["components"].as_array().expect("components array");

    let primary_count = components
        .iter()
        .filter(|component| component["symbol"] == json!("PrimaryButton"))
        .count();

    assert_eq!(primary_count, 1);
    assert_eq!(components.len(), 3);
}

#[test]
fn resolves_roots_from_wax_config_when_roots_omitted() {
    let repo = TestRepo::new("registry-discovery-config-roots");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    let wax_home = install_compose_pack_fixture();

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("config roots should resolve");

    assert!(result.used_config_roots);
    assert_eq!(
        result.registry["components"]
            .as_array()
            .expect("components array")
            .len(),
        3
    );
}

/// Reads the discover request the fixture pack recorded for `language_id`.
fn last_discover_request(wax_home: &Path, language_id: &str) -> serde_json::Value {
    let path = wax_home.join(format!(
        "langs/{language_id}/0.1.0/last-discover-request.json"
    ));
    let raw = fs::read_to_string(&path).expect("read recorded discover request");
    serde_json::from_str(&raw).expect("parse recorded discover request")
}

#[cfg(unix)]
#[test]
fn configured_roots_are_sent_repo_relative_when_repo_root_is_not_canonical() {
    let real_repo = TestRepo::new("registry-discovery-config-roots-real");
    link_compose_fixture_into_repo(real_repo.path());
    write_compose_config_with_roots(real_repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(real_repo.path());
    let links = TestRepo::new("registry-discovery-config-roots-link");
    let linked_repo = links.path().join("repo");
    symlink(real_repo.path(), &linked_repo).expect("symlink repo root");
    let wax_home = install_compose_pack_fixture();

    let result = discover_with_config_roots(&linked_repo, WaxHome::new(wax_home.path()))
        .expect("config roots should resolve through a symlinked repo root");

    assert!(result.used_config_roots);
    let request = last_discover_request(wax_home.path(), "compose");
    assert_eq!(request["roots"], json!(["design-system/src/main/kotlin"]));
}

#[cfg(unix)]
#[test]
fn configured_root_symlink_inside_repo_is_sent_as_its_target() {
    let real_repo = TestRepo::new("registry-discovery-config-root-symlink-real");
    link_compose_fixture_into_repo(real_repo.path());
    symlink(
        real_repo.path().join("design-system/src/main/kotlin"),
        real_repo.path().join("ds-link"),
    )
    .expect("symlink root inside repo");
    write_compose_config_with_roots(real_repo.path(), &["ds-link"]);
    write_compose_lockfile(real_repo.path());
    let links = TestRepo::new("registry-discovery-config-root-symlink-link");
    let linked_repo = links.path().join("repo");
    symlink(real_repo.path(), &linked_repo).expect("symlink repo root");
    let wax_home = install_compose_pack_fixture();

    discover_with_config_roots(&linked_repo, WaxHome::new(wax_home.path()))
        .expect("symlinked configured root inside the repo should resolve");

    let request = last_discover_request(wax_home.path(), "compose");
    assert_eq!(request["roots"], json!(["design-system/src/main/kotlin"]));
}

#[cfg(unix)]
#[test]
fn absolute_cli_roots_inside_repo_are_sent_repo_relative() {
    let real_repo = TestRepo::new("registry-discovery-absolute-cli-root-real");
    link_compose_fixture_into_repo(real_repo.path());
    let links = TestRepo::new("registry-discovery-absolute-cli-root-link");
    let linked_repo = links.path().join("repo");
    symlink(real_repo.path(), &linked_repo).expect("symlink repo root");
    let canonical_root = fs::canonicalize(real_repo.path().join("design-system/src/main/kotlin"))
        .expect("canonicalize design-system root");
    let wax_home = install_compose_pack_fixture();

    discover_registry(RegistryDiscoverOptions {
        repo_root: &linked_repo,
        wax_home: Some(WaxHome::new(wax_home.path())),
        language_id: "compose",
        roots: vec![canonical_root],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("absolute CLI root inside the repo should resolve");

    let request = last_discover_request(wax_home.path(), "compose");
    assert_eq!(request["roots"], json!(["design-system/src/main/kotlin"]));
}

#[test]
fn resolves_grouped_roots_from_wax_config_when_roots_omitted() {
    let repo = TestRepo::new("registry-discovery-grouped-config-roots");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_grouped_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    let wax_home = install_compose_pack_fixture();

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("grouped config roots should resolve");

    assert!(result.used_config_roots);
    assert_eq!(result.root_count, 1);
}

#[test]
fn missing_configured_roots_fails_with_guidance() {
    let repo = TestRepo::new("registry-discovery-missing-config-roots");
    fs::create_dir_all(repo.path().join(".wax")).expect("create .wax directory");
    fs::write(
        repo.path().join(".wax/wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {"compose": {}}
}
"#,
    )
    .expect("write wax config without roots");

    let err = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(repo.path().join("wax-home"))),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect_err("missing configured roots should fail");

    let message = err.to_string();
    assert!(message.contains("pass --root path/to/design-system"));
}

#[test]
fn omitted_language_fails_with_guidance() {
    let repo = TestRepo::new("registry-discovery-omitted-language");
    link_compose_fixture_into_repo(repo.path());
    let wax_dir = repo.path().join(".wax");
    fs::create_dir_all(&wax_dir).expect("create .wax directory");
    fs::write(
        wax_dir.join("wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {
    "react": {
      "roots": ["design-system/src"]
    }
  }
}
"#,
    )
    .expect("write wax config");

    let err = discover_with_config_roots(repo.path(), WaxHome::new(repo.path().join("wax-home")))
        .expect_err("omitted language should not resolve roots");

    assert!(matches!(
        err,
        RegistryDiscoverError::LanguageNotConfigured { .. }
    ));
    assert!(
        err.to_string()
            .contains("pass --root path/to/design-system")
    );
}

#[test]
fn absolute_configured_root_is_rejected() {
    let repo = TestRepo::new("registry-discovery-absolute-root");
    link_compose_fixture_into_repo(repo.path());
    let absolute_root = repo.path().join("design-system/src/main/kotlin");
    write_compose_config_with_roots(repo.path(), &[absolute_root.to_str().unwrap()]);

    let err = discover_with_config_roots(repo.path(), WaxHome::new(repo.path().join("wax-home")))
        .expect_err("absolute configured root should fail");

    assert!(matches!(err, RegistryDiscoverError::InvalidRootPath { .. }));
}

#[test]
fn parent_dir_configured_root_is_rejected() {
    let repo = TestRepo::new("registry-discovery-parent-dir-root");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["../design-system/src/main/kotlin"]);

    let err = discover_with_config_roots(repo.path(), WaxHome::new(repo.path().join("wax-home")))
        .expect_err("parent-dir configured root should fail");

    assert!(matches!(err, RegistryDiscoverError::InvalidRootPath { .. }));
}

#[test]
fn missing_configured_root_path_is_rejected() {
    let repo = TestRepo::new("registry-discovery-missing-root-path");
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin/missing"]);

    let err = discover_with_config_roots(repo.path(), WaxHome::new(repo.path().join("wax-home")))
        .expect_err("missing configured root path should fail");

    assert!(matches!(err, RegistryDiscoverError::RootNotFound { .. }));
}

#[cfg(unix)]
#[test]
fn configured_root_symlink_outside_repo_is_rejected() {
    let repo = TestRepo::new("registry-discovery-symlink-escape");
    let outside = repo.path().parent().expect("temp parent").join(format!(
        "wax-outside-{}",
        repo.path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("repo")
    ));
    let _ = fs::remove_dir_all(&outside);
    copy_dir_all(
        &compose_fixture_design_system_dir(),
        &outside.join("design-system"),
    )
    .expect("copy compose fixture outside repo");
    symlink(
        outside.join("design-system"),
        repo.path().join("design-system"),
    )
    .expect("symlink design-system outside repo");
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);

    let err = discover_with_config_roots(repo.path(), WaxHome::new(repo.path().join("wax-home")))
        .expect_err("symlink escape should fail");

    assert!(matches!(err, RegistryDiscoverError::RootEscapesRepo { .. }));
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn discover_writes_language_specific_default_registry_path() {
    let repo = TestRepo::new("discover-compose-default-path");
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    link_compose_fixture_into_repo(repo.path());
    write_compose_lockfile(repo.path());
    let wax_home = install_compose_pack_fixture();

    let result = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect("discover should succeed");

    assert_eq!(
        result.output_path,
        repo.path().join(".wax/compose.registry.json")
    );
    assert!(!repo.path().join(".wax/wax.registry.json").exists());

    let config_path = repo.path().join(".wax/wax.config.json");
    let config_contents = fs::read_to_string(&config_path).unwrap();
    assert!(config_contents.ends_with('\n'));
    let config: serde_json::Value = serde_json::from_str(&config_contents).unwrap();
    wax_core::config::waxrc::load_waxrc(&config_path).expect("production config reader");
    assert_eq!(
        config["languages"]["compose"]["registry"],
        ".wax/compose.registry.json"
    );

    let lock_path = repo.path().join(".wax/wax.lock.json");
    let lock_contents = fs::read_to_string(&lock_path).unwrap();
    assert!(lock_contents.ends_with('\n'));
    let lock: serde_json::Value = serde_json::from_str(&lock_contents).unwrap();
    wax_core::config::lockfile::load_lockfile(&lock_path).expect("production lockfile reader");
    assert_eq!(
        lock["registries"]["compose"]["source"],
        ".wax/compose.registry.json"
    );
    let written_bytes = fs::read(repo.path().join(".wax/compose.registry.json")).unwrap();
    assert_eq!(
        lock["registries"]["compose"]["sha256"],
        bytes_sha256(&written_bytes)
    );
}

#[test]
fn discover_compose_then_react_writes_both_without_force() {
    let repo = TestRepo::new("discover-multi-language");
    write_multi_language_config(repo.path());
    link_compose_fixture_into_repo(repo.path());
    write_multi_language_lockfile(repo.path());
    let compose_home = install_compose_pack_fixture();

    discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(compose_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![repo.path().join("design-system/src/main/kotlin")],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("compose discover");

    let react_home = install_react_discover_fixture_pack();
    discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(react_home.path())),
        repo_root: repo.path(),
        language_id: "react",
        roots: vec![repo.path().join("design-system/src")],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("react discover via fixture pack");

    let compose_path = repo.path().join(".wax/compose.registry.json");
    let react_path = repo.path().join(".wax/react.registry.json");
    assert!(compose_path.is_file());
    assert!(react_path.is_file());

    let compose_registry: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(compose_path).unwrap()).unwrap();
    let react_registry: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(react_path).unwrap()).unwrap();
    assert!(
        compose_registry["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["symbol"] == "PrimaryButton")
    );
    assert!(
        react_registry["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["symbol"] == "Button")
    );
}

#[test]
fn discover_rejects_external_registry_source() {
    let repo = TestRepo::new("discover-external-registry-source");
    write_config_with_registry_object(
        repo.path(),
        "compose",
        r#"{ "source": "https://example.com/registry.json" }"#,
    );
    link_compose_fixture_into_repo(repo.path());
    write_compose_lockfile(repo.path());
    let wax_home = install_compose_pack_fixture();

    let err = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect_err("hosted registry source should not be writable by discover");

    assert!(matches!(
        err,
        RegistryDiscoverError::RegistryExternalSource { .. }
    ));
}

#[test]
fn discover_rejects_uppercase_https_and_other_external_schemes() {
    for source in [
        "HTTPS://example.com/registry.json",
        "ftp://example.com/registry.json",
    ] {
        let repo = TestRepo::new("discover-external-registry-scheme");
        write_config_with_registry_object(repo.path(), "compose", &format!(r#""{source}""#));
        link_compose_fixture_into_repo(repo.path());
        write_compose_lockfile(repo.path());
        let wax_home = install_compose_pack_fixture();

        let err = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
            .expect_err("external registry source should not be writable by discover");

        assert!(
            matches!(err, RegistryDiscoverError::RegistryExternalSource { .. }),
            "expected external source rejection for {source}, got {err}"
        );
    }
}

#[test]
fn discover_writes_configured_registry_path() {
    let repo = TestRepo::new("discover-registry-key");
    fs::create_dir_all(repo.path().join(".wax")).unwrap();
    fs::write(
        repo.path().join(".wax/wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {
    "compose": {
      "registry": "design-system/registry.json",
      "roots": ["design-system/src/main/kotlin"]
    }
  }
}"#,
    )
    .unwrap();
    link_compose_fixture_into_repo(repo.path());
    write_compose_lockfile(repo.path());
    let wax_home = install_compose_pack_fixture();

    let result = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect("registry path discover");

    assert_eq!(
        result.output_path,
        repo.path().join("design-system/registry.json")
    );
}

#[test]
fn discover_without_installed_pack_returns_clear_error() {
    let repo = TestRepo::new("discover-missing-pack");
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    link_compose_fixture_into_repo(repo.path());
    write_compose_lockfile(repo.path());
    let wax_home = TestRepo::new("empty-home");
    fs::write(
        wax_home.path().join("state.json"),
        "{\"installed_languages\":{}}\n",
    )
    .expect("write empty wax state");

    let err = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect_err("missing installed pack");

    assert!(matches!(
        err,
        RegistryDiscoverError::PackNotInstalled { .. }
    ));
}

#[test]
fn unchanged_discover_rerun_succeeds_without_force_and_is_stable() {
    let repo = TestRepo::new("discover-same-language-overwrite");
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    link_compose_fixture_into_repo(repo.path());
    write_compose_lockfile(repo.path());
    let wax_home = install_compose_pack_fixture();

    let first = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect("first discover");
    let first_contents = fs::read_to_string(&first.output_path).expect("read first registry");
    let second = discover_with_config_roots_write(repo.path(), WaxHome::new(wax_home.path()))
        .expect("second discover");
    let second_contents = fs::read_to_string(&second.output_path).expect("read second registry");

    assert_eq!(second_contents, first_contents);
    assert!(second.changes.is_empty());
}

#[test]
fn dry_run_generates_registry_without_writing_output() {
    let repo = TestRepo::new("registry-discovery-dry-run");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("dry run should succeed");

    assert_eq!(
        result.output_path,
        repo.path().join(".wax/compose.registry.json")
    );
    assert!(!result.output_path.exists());
}

#[test]
fn default_write_targets_centralized_registry_path() {
    let repo = TestRepo::new("registry-discovery-default-write");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("write should succeed");

    let expected_path = repo.path().join(".wax/compose.registry.json");
    assert_eq!(result.output_path, expected_path);
    assert!(expected_path.is_file());
}

#[test]
fn rediscovery_without_force_retains_unobserved_components() {
    let repo = TestRepo::new("registry-discovery-safe-refresh");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());
    let output_path = repo.path().join(".wax/compose.registry.json");
    fs::create_dir_all(output_path.parent().expect("registry parent")).unwrap();
    let original_contents = r#"{"schema_version":1,"components":[{"id":"primary","symbol":"PrimaryButton","metadata":{"description":"Authored"}},{"id":"legacy","symbol":"LegacyControl"}],"tokens":[{"id":"color.brand","key":"color.brand","category":"color"}]}
"#;
    fs::write(&output_path, original_contents).unwrap();

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("existing registry should refresh through lossless merge");

    assert_eq!(
        result.document.components[0]
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.description.as_deref()),
        Some("Authored")
    );
    assert_eq!(result.document.tokens.len(), 1);
    assert_eq!(result.document.components[1].id, "legacy");
}

#[test]
fn invalid_existing_registry_failure_keeps_previous_file_recoverable() {
    let repo = TestRepo::new("registry-discovery-invalid-existing-recovery");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());
    let output_path = repo.path().join(".wax/compose.registry.json");
    fs::create_dir_all(output_path.parent().expect("registry parent"))
        .expect("create registry dir");
    let original_contents = "{\"schema_version\":1,\"components\":[";
    fs::write(&output_path, original_contents).expect("seed invalid registry");

    let err = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect_err("invalid existing registry should fail before replacement");

    assert!(matches!(
        err,
        RegistryDiscoverError::InvalidExistingRegistry { .. }
    ));
    assert_eq!(
        fs::read_to_string(output_path).expect("read recoverable registry"),
        original_contents
    );
}

#[test]
fn failed_forced_discovery_leaves_previous_file_unchanged() {
    let repo = TestRepo::new("registry-discovery-force-failure");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());
    let script_path = wax_home.path().join("langs/compose/0.1.0/wax-lang-compose");
    let marker_path = wax_home.path().join("replacement-discover-started");
    fs::write(
        &script_path,
        format!(
            r#"#!/bin/sh
request=$(cat)
case "$request" in
  *'"type":"capabilities"'*)
    printf '%s\n' '{{"type":"capabilities","api_version":1,"language_id":"compose","registry_details_v1":false}}'
    ;;
  *)
    if [ -f '{}' ]; then
      printf '%s\n' 'replacement enrichment failed' >&2
      exit 7
    fi
    touch '{}'
    printf '%s\n' '{{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["PrimaryButton"],"diagnostics":[]}}'
    ;;
esac
"#,
            marker_path.display(),
            marker_path.display(),
        ),
    )
    .expect("replace fixture pack script");
    #[cfg(unix)]
    {
        let mut permissions = fs::metadata(&script_path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script_path, permissions).unwrap();
    }
    let output_path = repo.path().join(".wax/compose.registry.json");
    fs::create_dir_all(output_path.parent().expect("registry parent"))
        .expect("create registry dir");
    let original_contents =
        r#"{"schema_version":1,"components":[{"id":"legacy","symbol":"LegacyControl"}]}"#;
    fs::write(&output_path, original_contents).expect("seed registry");

    let error = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: true,
        design_system_id: None,
        design_system_name: None,
    })
    .expect_err("failed replacement enrichment should abort publication");

    assert!(matches!(
        error,
        RegistryDiscoverError::DiscoverSubprocess(_)
    ));
    assert_eq!(
        fs::read_to_string(output_path).expect("read recoverable registry"),
        original_contents
    );
}

#[test]
fn force_prunes_unobserved_components_and_keeps_observed_creator_fields() {
    let repo = TestRepo::new("registry-discovery-force");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());
    let output_path = repo.path().join(".wax/compose.registry.json");
    fs::create_dir_all(output_path.parent().expect("registry parent")).unwrap();
    fs::write(
        &output_path,
        r#"{"schema_version":1,"publisher":"design-systems","components":[{"id":"primary","symbol":"PrimaryButton","metadata":{"description":"Keep me"}},{"id":"legacy","symbol":"LegacyControl"}],"tokens":[{"id":"color.brand","key":"color.brand","category":"color"}]}"#,
    )
    .unwrap();

    discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: true,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("force should replace existing registry");

    let written = fs::read_to_string(&output_path).expect("read written registry");
    let written_json: serde_json::Value = serde_json::from_str(&written).expect("valid json");
    assert_eq!(
        written_json,
        json!({
            "schema_version": 1,
            "publisher": "design-systems",
            "components": [
                {
                    "id": "primary",
                    "symbol": "PrimaryButton",
                    "metadata": {"description": "Keep me"},
                    "details": {"status": "unavailable"},
                },
                {
                    "id": "ds.qualified-button",
                    "symbol": "QualifiedButton",
                    "details": {"status": "unavailable"},
                },
                {
                    "id": "ds.secondary-button",
                    "symbol": "SecondaryButton",
                    "details": {"status": "unavailable"},
                },
            ],
            "tokens": [{
                "id": "color.brand",
                "key": "color.brand",
                "category": "color",
            }],
        })
    );
}

#[test]
fn configless_discover_without_lockfile_uses_global_install() {
    let repo = TestRepo::new("configless-discover-no-lockfile-core");
    link_compose_fixture_into_repo(repo.path());
    let wax_home = install_compose_pack_fixture();

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("configless discover should succeed without lockfile");

    assert!(result.output_path.exists());
    assert!(
        !repo.path().join(".wax/wax.lock.json").exists(),
        "configless discover should not create a lockfile"
    );
    assert!(!result.wax_config_present);
    assert!(!result.lockfile_present);
}

#[test]
fn discover_with_lockfile_does_not_fallback_to_latest_global_install() {
    let repo = TestRepo::new("discover-lockfile-no-global-fallback");
    link_compose_fixture_into_repo(repo.path());
    write_compose_lockfile(repo.path());
    let wax_home = install_discover_fixture_pack(
        "compose",
        "0.2.0",
        r#"{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["WrongPack"],"diagnostics":[]}"#,
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    );

    let err = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect_err("lockfile pin should not fall back to a different global install");

    assert!(matches!(
        err,
        RegistryDiscoverError::PackNotInstalled { .. }
    ));
}

#[test]
fn dry_run_returns_losslessly_merged_rich_document_and_structured_changes() {
    let repo = TestRepo::new("registry-discovery-rich-merge");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    fs::create_dir_all(repo.path().join("docs")).expect("create docs directory");
    fs::write(repo.path().join("docs/button.md"), "Offline button docs\n")
        .expect("write attachment source");
    fs::write(repo.path().join("secret.txt"), "must not be read\n")
        .expect("write unassociated file");
    let output_path = repo.path().join(".wax/compose.registry.json");
    fs::write(
        &output_path,
        r#"{
  "schema_version": 1,
  "components": [{
    "id": "button",
    "symbol": "Button",
    "metadata": {
      "description": "Creator description",
      "sources": [{"kind": "documentation", "path": "docs/button.md"}]
    }
  }, {
    "id": "legacy",
    "symbol": "LegacyControl",
    "metadata": {"description": "Keep outside narrow roots"}
  }],
  "tokens": [{
    "id": "color.brand",
    "key": "color.brand",
    "category": "color",
    "metadata": {"description": "Creator token"}
  }]
}
"#,
    )
    .expect("write authored registry");
    let wax_home = install_rich_discover_fixture_pack();

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![repo.path().join("design-system/src/main/kotlin")],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("rich dry run should merge");

    assert!(result.diagnostics.is_empty());
    assert_eq!(
        result.document.components[0]
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.description.as_deref()),
        Some("Creator description")
    );
    assert_eq!(result.document.components.len(), 3);
    assert_eq!(
        result.document.components[1]
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.description.as_deref()),
        Some("Keep outside narrow roots")
    );
    assert_eq!(result.document.tokens.len(), 1);
    let card = result
        .document
        .components
        .iter()
        .find(|component| component.id == "card")
        .expect("new rich component");
    assert!(card.metadata.is_none());
    assert!(
        card.details
            .as_ref()
            .expect("rich card extraction")
            .attachments
            .is_empty()
    );
    assert_eq!(
        result.document.components[0]
            .details
            .as_ref()
            .expect("rich extraction")
            .attachments[0]
            .content,
        "Offline button docs\n"
    );
    assert!(result.changes.iter().any(|change| change.id == "card"));
    assert_eq!(
        fs::read_to_string(output_path).expect("dry run preserves source registry"),
        r#"{
  "schema_version": 1,
  "components": [{
    "id": "button",
    "symbol": "Button",
    "metadata": {
      "description": "Creator description",
      "sources": [{"kind": "documentation", "path": "docs/button.md"}]
    }
  }, {
    "id": "legacy",
    "symbol": "LegacyControl",
    "metadata": {"description": "Keep outside narrow roots"}
  }],
  "tokens": [{
    "id": "color.brand",
    "key": "color.brand",
    "category": "color",
    "metadata": {"description": "Creator token"}
  }]
}
"#
    );
}

#[cfg(unix)]
#[test]
fn attachment_failure_leaves_existing_registry_recoverable() {
    let repo = TestRepo::new("registry-discovery-attachment-recovery");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    fs::create_dir_all(repo.path().join("docs")).expect("create docs directory");
    let outside_path = repo.path().with_extension("outside.md");
    fs::write(&outside_path, "outside\n").expect("write outside file");
    symlink(&outside_path, repo.path().join("docs/button.md"))
        .expect("create escaping attachment symlink");
    let output_path = repo.path().join(".wax/compose.registry.json");
    let original_contents = r#"{"schema_version":1,"components":[{"id":"button","symbol":"Button","metadata":{"description":"Recover me","sources":[{"kind":"documentation","path":"docs/button.md"}]}}]}
"#;
    fs::write(&output_path, original_contents).expect("write authored registry");
    let wax_home = install_rich_discover_fixture_pack();

    let error = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![],
        dry_run: false,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect_err("unsafe attachment should abort publication");

    assert!(matches!(error, RegistryDiscoverError::Attachment(_)));
    assert_eq!(
        fs::read_to_string(output_path).expect("read recoverable registry"),
        original_contents
    );
    fs::remove_file(outside_path).expect("remove outside file");
}

fn dry_run_registry() -> serde_json::Value {
    let repo = TestRepo::new("registry-discovery-dry-run-shared");
    let wax_home = install_compose_pack_fixture();
    write_compose_lockfile(repo.path());

    discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![compose_fixture_root()],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .expect("dry run should succeed")
    .registry
}

#[test]
fn replacement_discovery_preserves_token_metadata_by_package_and_key() {
    let repo = TestRepo::new("registry-discovery-scoped-tokens");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    let wax_home = install_rich_discover_fixture_pack();
    fs::write(
        repo.path().join(".wax/compose.registry.json"),
        r#"{
        "schema_version": 1, "publisher": "scoped-tokens",
        "tokens": [
            {"id":"design-blue","key":"Colors.blue","category":"color","package":"design",
             "metadata":{"description":"Design palette"}},
            {"id":"other-blue","key":"Colors.blue","category":"color","package":"other",
             "metadata":{"description":"Other palette"}}
        ]
    }"#,
    )
    .unwrap();

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "compose",
        roots: vec![repo.path().join("design-system/src/main/kotlin")],
        dry_run: true,
        force: true,
        design_system_id: None,
        design_system_name: None,
    })
    .unwrap();
    assert_eq!(
        result
            .document
            .tokens
            .iter()
            .map(|token| (
                token.id.as_str(),
                token
                    .metadata
                    .as_ref()
                    .and_then(|meta| meta.description.as_deref())
            ))
            .collect::<Vec<_>>(),
        [
            ("fresh-blue", Some("Design palette")),
            ("foreign-blue", None)
        ]
    );
}

#[test]
fn discovery_keeps_authored_css_groups_and_shared_variants_in_both_write_modes() {
    let repo = TestRepo::new("registry-discovery-css-variants");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    let wax_home = install_rich_discover_fixture_pack();
    let path = repo.path().join(".wax/compose.registry.json");
    let seed = json!({
        "schema_version": 1, "publisher": "css-variants",
        "tokens": [
            {"id":"css.blue","key":"var(--blue-9)","category":"color","css_variants":["light","dark"]},
            {"id":"css.brand","key":"var(--brand)","category":"color","css_variants":["light"]},
            {"id":"light","key":"blue.blue9","category":"color","package":"design","value":"#0090ff",
             "details":{"status":"complete","source_evidence":{"path":"src/Colors.kt","authored":"light-token"}}},
            {"id":"dark","key":"blueDark.blue9","category":"color","package":"design","value":"#0090ff"},
            {"id":"unrelated","key":"Colors.red","category":"color"}
        ]
    });
    for force in [false, true] {
        fs::write(&path, seed.to_string()).unwrap();
        discover_registry(RegistryDiscoverOptions {
            wax_home: Some(WaxHome::new(wax_home.path())),
            repo_root: repo.path(),
            language_id: "compose",
            roots: vec![],
            dry_run: false,
            force,
            design_system_id: None,
            design_system_name: None,
        })
        .unwrap();
        let registry =
            wax_contract::registry_from_json(&fs::read_to_string(&path).unwrap()).unwrap();
        let tokens = registry
            .tokens
            .iter()
            .map(|token| (token.id.as_str(), token))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(registry.tokens.len(), if force { 4 } else { 5 });
        assert_eq!(tokens["css.blue"].css_variants, ["light", "dark"]);
        assert_eq!(tokens["css.brand"].css_variants, ["light"]);
        assert_eq!(
            tokens["light"]
                .details
                .as_ref()
                .unwrap()
                .source_evidence
                .as_ref()
                .unwrap()
                .extra["authored"],
            "light-token"
        );
        assert_eq!(tokens["dark"].value.as_deref(), Some("#0090ff"));
        let light = tokens["light"];
        assert_eq!(light.value.as_deref(), Some("#0090ff"));
        assert_eq!(
            light.details.as_ref().unwrap().documentation.as_deref(),
            Some("Fresh details")
        );
        assert_eq!(tokens.contains_key("unrelated"), !force);
    }
}

#[test]
fn discovery_rejects_conflicting_css_variant_identities_without_writing() {
    use wax_core::registry_merge::RegistryMergeError;
    let repo = TestRepo::new("registry-discovery-css-conflict");
    link_compose_fixture_into_repo(repo.path());
    write_compose_config_with_roots(repo.path(), &["design-system/src/main/kotlin"]);
    write_compose_lockfile(repo.path());
    let wax_home = install_rich_discover_fixture_pack();
    let path = repo.path().join(".wax/compose.registry.json");

    for publisher in ["css-conflict", "css-reused-id", "css-duplicate-match"] {
        let seed = json!({
            "schema_version": 1, "publisher": publisher,
            "tokens": [
                {"id":"css.blue","key":"var(--blue-9)","category":"color","css_variants":["light","dark"]},
                {"id":"light","key":"blue.blue9","category":"color","package":"design","value":"#0090ff"},
                {"id":"dark","key":"blueDark.blue9","category":"color","package":"design","value":"#0090ff"}
            ]
        }).to_string();
        for force in [false, true] {
            fs::write(&path, &seed).unwrap();
            let result = discover_registry(RegistryDiscoverOptions {
                wax_home: Some(WaxHome::new(wax_home.path())),
                repo_root: repo.path(),
                language_id: "compose",
                roots: vec![],
                dry_run: false,
                force,
                design_system_id: None,
                design_system_name: None,
            });
            assert!(
                matches!(
                    result,
                    Err(RegistryDiscoverError::Merge(
                        RegistryMergeError::InvalidDiscovered(
                            wax_contract::RegistryError::ContractViolation { .. }
                        )
                    ))
                ),
                "{publisher}: {result:?}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), seed);
        }
    }
}

#[test]
fn forced_discovery_preserves_persisted_state_when_either_pass_times_out() {
    for timeout_pass in ["symbols", "details"] {
        let repo = TestRepo::new("registry-discovery-file-timeout");
        let wax_home = install_rich_discover_fixture_pack();
        fs::create_dir_all(repo.path().join("src")).unwrap();
        write_compose_config_with_roots(repo.path(), &["src"]);
        write_compose_lockfile(repo.path());
        let paths = [
            repo.path().join(".wax/compose.registry.json"),
            repo.path().join(".wax/wax.config.json"),
            repo.path().join(".wax/wax.lock.json"),
        ];
        fs::write(
            &paths[0],
            r#"{"schema_version":1,"components":[{"id":"legacy","symbol":"LegacyControl"}]}"#,
        )
        .unwrap();
        let snapshot = || paths.each_ref().map(|path| fs::read(path).unwrap());
        let before = snapshot();

        let timeout = json!([
            {
                "severity": "error",
                "code": "discovery_file_timeout",
                "message": "Kotlin discovery timed out",
                "location": { "file": "src/Slow.kt", "line": 1 }
            },
            {
                "severity": "error",
                "code": "discovery_file_timeout",
                "message": "Kotlin discovery timed out",
                "location": { "file": "src/Another.kt", "line": 1 }
            },
            {
                "severity": "error",
                "code": "discovery_file_timeout",
                "message": "Kotlin discovery timed out",
                "location": null
            }
        ]);
        let diagnostics = |pass| {
            if pass == timeout_pass {
                timeout.to_string()
            } else {
                "[]".into()
            }
        };
        fs::write(
            wax_home.path().join("langs/compose/0.1.0/wax-lang-compose"),
            format!(
                r#"#!/bin/sh
request=$(cat)
case "$request" in
  *'"type":"capabilities"'*)
    printf '%s\n' '{{"type":"capabilities","api_version":1,"language_id":"compose","registry_details_v1":true}}'
    ;;
  *'"type":"discover_registry"'*)
    printf '%s\n' '{{"type":"registry_details","api_version":1,"language_id":"compose","document":{{"schema_version":1,"components":[{{"id":"ds.healthy","symbol":"Healthy"}}]}},"diagnostics":{}}}'
    ;;
  *)
    printf '%s\n' '{{"type":"discover_symbols","api_version":1,"language_id":"compose","symbols":["Healthy"],"diagnostics":{}}}'
    ;;
esac
"#,
                diagnostics("details"),
                diagnostics("symbols"),
            ),
        )
        .unwrap();

        let error = discover_registry(RegistryDiscoverOptions {
            wax_home: Some(WaxHome::new(wax_home.path())),
            repo_root: repo.path(),
            language_id: "compose",
            roots: vec![],
            dry_run: false,
            force: true,
            design_system_id: None,
            design_system_name: None,
        })
        .expect_err(timeout_pass);

        assert!(matches!(
            &error,
            RegistryDiscoverError::DiscoverSubprocess(DiscoverError::FileTimeout { paths })
                if paths == &["<unknown file>", "src/Another.kt", "src/Slow.kt"]
        ));
        let message = error.to_string();
        assert!(
            message.contains("src/Another.kt")
                && message.contains("src/Slow.kt")
                && message.contains("<unknown file>"),
            "{message}"
        );
        assert_eq!(snapshot(), before);
    }
}

#[test]
fn generated_react_ids_preserve_dotted_component_paths() {
    let repo = TestRepo::new("registry-discovery-dotted-react-ids");
    let source_root = repo.path().join("src");
    fs::create_dir_all(&source_root).unwrap();
    let wax_home = install_discover_fixture_pack(
        "react",
        "0.1.0",
        r#"{"type":"discover_symbols","api_version":1,"language_id":"react","symbols":["Combobox.ClearButton","ComboboxClearButton"],"diagnostics":[]}"#,
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    );

    let result = discover_registry(RegistryDiscoverOptions {
        wax_home: Some(WaxHome::new(wax_home.path())),
        repo_root: repo.path(),
        language_id: "react",
        roots: vec![source_root],
        dry_run: true,
        force: false,
        design_system_id: None,
        design_system_name: None,
    })
    .unwrap();

    let ids: Vec<_> = result.registry["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|component| component["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["ds.combobox.clear-button", "ds.combobox-clear-button"]
    );
}
