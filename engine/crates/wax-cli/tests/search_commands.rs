mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::TestDir;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn search_validator() -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(include_str!(
        "../../wax-contract/schemas/registry-search.schema.json"
    ))
    .unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn detail_validator() -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(include_str!(
        "../../wax-contract/schemas/registry-detail.schema.json"
    ))
    .unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn error_validator() -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(include_str!(
        "../../wax-contract/schemas/registry-lookup-error.schema.json"
    ))
    .unwrap();
    jsonschema::validator_for(&schema).unwrap()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            use std::fmt::Write;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

fn write_registry(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create registry parent");
    }
    fs::write(path, body).expect("write registry");
}

fn remember_local_registry(wax_home: &Path, design_system_id: &str, registry_path: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args([
            "registry",
            "add",
            design_system_id,
            &registry_path.display().to_string(),
            "--language",
            "react",
            "--name",
            "Search Fixture",
        ])
        .env("WAX_HOME", wax_home)
        .output()
        .expect("spawn registry add");
    assert!(
        output.status.success(),
        "registry add failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_wax(wax_home: &Path, repo: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_wax"))
        .args(args)
        .args(["--repo-root"])
        .arg(repo)
        .env("WAX_HOME", wax_home)
        // Selector defaults from the developer's shell must not leak into tests.
        .env_remove("WAX_DESIGN_SYSTEM")
        .env_remove("WAX_LANGUAGE")
        .output()
        .expect("spawn wax")
}

fn fixture_registry() -> &'static str {
    r##"{
  "schema_version": 1,
  "language": "react",
  "components": [{
    "id": "ds.button",
    "symbol": "Button",
    "package": "@acme/ui",
    "aliases": ["ActionButton"],
    "metadata": {
      "description": "Primary action control",
      "tags": ["control"]
    },
    "details": {
      "status": "complete",
      "documentation": "Use for primary actions."
    },
    "legacy_flag": true
  }],
  "tokens": [{
    "id": "color.primary",
    "key": "color.primary",
    "category": "color",
    "value": "#ff00aa",
    "metadata": {
      "description": "Brand primary color"
    }
  }]
}"##
}

#[test]
fn search_json_finds_fuzzy_component_and_keeps_stdout_schema_valid() {
    let root = TestDir::new("search-json");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "buton",
            "--design-system",
            "acme",
            "--format",
            "json",
        ],
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let value: Value = serde_json::from_str(stdout.trim()).expect("stdout json");
    assert!(
        search_validator().is_valid(&value),
        "search response failed schema: {value}"
    );
    assert_eq!(value["results"][0]["id"], "ds.button");
    assert_eq!(value["results"][0]["kind"], "component");
    assert_eq!(
        value["results"][0]["aliases"],
        serde_json::json!(["ActionButton"])
    );
    assert_eq!(value["results"][0]["tags"], serde_json::json!(["control"]));
    assert!(!stdout.contains("error:"));
    assert!(!stderr.contains('{'), "progress must not emit JSON objects");
}

#[test]
fn search_text_includes_aliases_and_tags() {
    let root = TestDir::new("search-text-fields");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax(
        &wax_home,
        &repo,
        &["search", "button", "--design-system", "acme"],
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("  aliases: ActionButton"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("  tags: control"), "stdout: {stdout}");
}

#[test]
fn search_compact_is_terse_and_snapshot_actionable() {
    let root = TestDir::new("search-compact");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    let registry_body = fixture_registry().replace(
        r#""symbol": "Button""#,
        r#""symbol": "Button\tPrimary\nCTA""#,
    );
    write_registry(&registry, &registry_body);
    let digest = sha256_hex(registry_body.as_bytes());
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax(
        &wax_home,
        &repo,
        &["search", "primary", "--design-system", "acme", "--compact"],
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    // Snapshot identity is printed once for consecutive results from one
    // snapshot, and the source only appears when results span several sources.
    let expected = format!(
        "results=2\nsnapshot\tlanguage=react\tdigest={digest}\ncomponent\tds.button\tButton Primary CTA\ntoken\tcolor.primary\tcolor.primary\n",
    );
    assert_eq!(stdout, expected);
}

fn compact_detail_registry() -> &'static str {
    r##"{
  "schema_version": 1,
  "language": "react",
  "components": [{
    "id": "ds.button",
    "symbol": "Button",
    "package": "@acme/ui",
    "aliases": ["ActionButton"],
    "metadata": { "description": "Primary\naction control", "tags": ["control"] },
    "details": {
      "status": "partial",
      "documentation": "Use for\n  primary actions.",
      "source_evidence": { "path": "src/button.tsx", "start_line": 1, "end_line": 9 },
      "signature": {
        "type_text": "function Button(props: ButtonProps)",
        "parameters": [
          { "name": "variant", "type_kind": "enum", "allowed_values": ["solid", "ghost"], "default": "\"solid\"", "required": false, "description": "Visual weight" },
          { "name": "onPress", "type_text": "() => void", "required": true },
          { "name": "icon", "type_text": "IconName", "package": "@acme/icons" },
          { "name": "...", "type_text": "React.ComponentProps<\"div\">", "package": "react" }
        ]
      },
      "deprecation": { "message": "Use ActionButton", "replaced_by": "ds.action-button" },
      "best_practices": [{ "description": "One primary button per view." }],
      "field_gaps": [{ "field": "signature.parameters", "reason": "spread props need type resolution" }],
      "attachments": [{ "kind": "example", "path": "examples/button.tsx", "content": "<Button />" }]
    }
  }],
  "tokens": [
    { "id": "css.color-primary", "key": "var(--color-primary)", "category": "color", "css_variants": ["color.primary"] },
    { "id": "color.primary", "key": "color.primary", "category": "color", "value": "#ff00aa", "metadata": { "description": "Brand primary color" } }
  ]
}"##
}

#[test]
fn detail_compact_keeps_usable_facts_and_drops_evidence() {
    let root = TestDir::new("detail-compact");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, compact_detail_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let component = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            "ds.button",
            "--design-system",
            "acme",
            "--compact",
        ],
    );
    assert!(
        component.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&component.stderr)
    );
    assert_eq!(
        String::from_utf8(component.stdout).unwrap(),
        concat!(
            "component\tds.button\tButton\n",
            "package: @acme/ui\n",
            "aliases: ActionButton\n",
            "summary: Primary action control\n",
            "status: partial\n",
            "doc: Use for primary actions.\n",
            "deprecated: Use ActionButton; replaced by ds.action-button\n",
            "param variant?: enum(solid|ghost) = \"solid\" - Visual weight\n",
            "param onPress: () => void\n",
            "param icon: IconName (from @acme/icons)\n",
            "param ...: React.ComponentProps<\"div\"> (from react)\n",
            "practice: One primary button per view.\n",
            "gap: signature.parameters: spread props need type resolution\n",
            "attachments: 1 (use --format json)\n",
        )
    );

    let token = run_wax(
        &wax_home,
        &repo,
        &[
            "token",
            "color.primary",
            "--design-system",
            "acme",
            "--compact",
        ],
    );
    assert!(token.status.success());
    assert_eq!(
        String::from_utf8(token.stdout).unwrap(),
        "token\tcolor.primary\tcolor.primary\nvalue: #ff00aa\ncategory: color\nsummary: Brand primary color\n"
    );

    let css = run_wax(
        &wax_home,
        &repo,
        &[
            "token",
            "css.color-primary",
            "--design-system",
            "acme",
            "--compact",
        ],
    );
    assert!(css.status.success());
    assert_eq!(
        String::from_utf8(css.stdout).unwrap(),
        "token\tcss.color-primary\tvar(--color-primary)\ncategory: color\nvariants: color.primary\n"
    );
}

#[test]
fn detail_compact_shows_signature_only_without_parameters() {
    let root = TestDir::new("detail-compact-signature");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(
        &registry,
        &compact_detail_registry().replace(r#""parameters": ["#, r#""unused": ["#),
    );
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            "ds.button",
            "--design-system",
            "acme",
            "--compact",
        ],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("signature: function Button(props: ButtonProps)\n"),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("param "), "stdout: {stdout}");
}

#[test]
fn detail_compact_lists_same_file_siblings_and_hides_complete_status() {
    let root = TestDir::new("detail-compact-siblings");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = repo.join("registry.json");
    let siblings = (1..=11)
        .rev()
        .map(|n| {
            format!(
                r#"{{"id":"ds.card-z{n:02}","symbol":"CardZ{n:02}","package":"@/ui/card",
                     "details":{{"status":"complete","source_evidence":{{"path":"ui/card.tsx"}}}}}},"#
            )
        })
        .collect::<String>();
    let evidence = |path: &str| format!(r#""source_evidence": {{ "path": "{path}" }}"#);
    let body = format!(
        r#"{{
  "schema_version": 1,
  "language": "react",
  "components": [
    {{ "id": "ds.card", "symbol": "Card", "package": "@/ui/card",
       "details": {{ "status": "complete", {card},
         "signature": {{ "parameters": [{{ "name": "size", "type_text": "\"sm\" | \"md\"", "required": false }}] }} }} }},
    {siblings}
    {{ "id": "ds.card-title", "symbol": "CardTitle", "package": "@/ui/card",
       "details": {{ "status": "complete", {card},
         "deprecation": {{ "message": "Use CardHeading", "replaced_by": "ds.card-heading" }},
         "signature": {{ "parameters": [{{ "name": "props", "type_text": "ComponentProps<\"div\">", "package": "react" }}] }} }} }},
    {{ "id": "ds.card-footer", "symbol": "CardFooter", "package": "@/ui/card",
       "details": {{ "status": "partial", {card} }} }},
    {{ "id": "ds.card-other-file", "symbol": "CardGrid", "package": "@/ui/card",
       "details": {{ "status": "complete", {grid} }} }},
    {{ "id": "ds.badge", "symbol": "Badge", "package": "@/ui/badge",
       "details": {{ "status": "complete", {card} }} }}
  ],
  "tokens": []
}}"#,
        card = evidence("ui/card.tsx"),
        grid = evidence("ui/card-grid.tsx"),
    );
    write_registry(&registry, &body);
    write_registry(
        &repo.join("other.json"),
        r#"{"schema_version":1,"language":"compose","components":[
          {"id":"ds.card-foreign","symbol":"CardForeign","package":"@/ui/card",
           "details":{"status":"complete","source_evidence":{"path":"ui/card.tsx"}}}
        ],"tokens":[]}"#,
    );
    write_registry(
        &repo.join(".wax/wax.config.json"),
        r#"{"schema_version":2,"languages":{
          "react":{"roots":["src"],"registry":{"source":"registry.json"}},
          "compose":{"roots":["src"],"registry":{"source":"other.json"}}
        }}"#,
    );

    let digest = sha256_hex(body.as_bytes());
    let other_digest = sha256_hex(&fs::read(repo.join("other.json")).unwrap());
    write_registry(
        &repo.join(".wax/wax.lock.json"),
        &format!(
            r#"{{"schema_version":2,"engine_api_version":1,"wax_version":"0.1.0",
              "registries":{{
                "react":{{"source":"registry.json","sha256":"{digest}"}},
                "compose":{{"source":"other.json","sha256":"{other_digest}"}}
              }},"languages":{{}}}}"#
        ),
    );

    let mut expected_body = concat!(
        "package: @/ui/card\n",
        "param size?: \"sm\" | \"md\"\n",
        "sibling ds.card-footer CardFooter [partial]\n",
        "sibling ds.card-title CardTitle: props: ComponentProps<\"div\"> (from react) [deprecated: Use CardHeading; replaced by ds.card-heading]\n",
    )
    .to_owned();
    for n in 1..=10 {
        use std::fmt::Write;
        writeln!(expected_body, "sibling ds.card-z{n:02} CardZ{n:02}").unwrap();
    }
    expected_body.push_str("sibling +1 more (search to list them)\n");

    let output = run_wax(&wax_home, &repo, &["component", "ds.card", "--compact"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("component\tds.card\tCard\n{expected_body}")
    );

    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "ds.card",
            "--compact",
            "--details",
            "--limit",
            "1",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "results=1\nsnapshot\tlanguage=react\tdigest={digest}\ncomponent\tds.card\tCard\ndetail\tds.card\n{expected_body}"
        )
    );
}

#[test]
fn detail_compact_rejects_explicit_format() {
    let root = TestDir::new("detail-compact-format-conflict");
    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path.join("repo"),
        &["component", "ds.button", "--compact", "--format", "json"],
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn search_compact_no_match_reports_inventory() {
    let root = TestDir::new("search-compact-empty");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    let mut fixture: Value = serde_json::from_str(fixture_registry()).unwrap();
    fixture["tokens"].as_array_mut().unwrap().extend([
        serde_json::json!({"id": "space.sm", "key": "space.sm", "category": "spacing"}),
        serde_json::json!({"id": "color.secondary", "key": "color.secondary", "category": "color"}),
    ]);
    write_registry(&registry, &fixture.to_string());
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "unrelated-query-with-no-match",
            "--design-system",
            "acme",
            "--compact",
            "--kind",
            "component",
        ],
    );

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "results=0\ninventory\tcomponents=1\ttokens=3\ttoken_categories=color:2,spacing:1\n"
    );
}

#[test]
fn search_compact_rejects_explicit_format() {
    let root = TestDir::new("search-compact-format-conflict");

    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path.join("repo"),
        &["search", "button", "--compact", "--format", "json"],
    );

    assert_eq!(output.status.code(), Some(2));
    let rendered = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(rendered.contains("cannot be used with '--format"));
}

#[test]
fn search_rejects_empty_query_and_zero_limit_with_typed_json_errors() {
    let root = TestDir::new("search-invalid");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let empty = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "   ",
            "--design-system",
            "acme",
            "--format",
            "json",
        ],
    );
    assert!(!empty.status.success());
    let empty_value: Value =
        serde_json::from_str(String::from_utf8(empty.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&empty_value));
    assert_eq!(empty_value["code"], "invalid_argument");

    let zero = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--design-system",
            "acme",
            "--limit",
            "0",
            "--format",
            "json",
        ],
    );
    assert!(!zero.status.success());
    let zero_value: Value =
        serde_json::from_str(String::from_utf8(zero.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&zero_value));
    assert_eq!(zero_value["code"], "invalid_argument");
}

#[test]
fn search_no_matches_is_success_with_empty_results() {
    let root = TestDir::new("search-empty");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "unrelated-query-with-no-match",
            "--design-system",
            "acme",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success());
    let value: Value =
        serde_json::from_str(String::from_utf8(output.stdout).unwrap().trim()).unwrap();
    assert!(search_validator().is_valid(&value));
    assert_eq!(value["results"], serde_json::json!([]));
    assert!(value.get("inventory").is_none());
}

#[test]
fn search_supports_kind_language_limit_and_offline() {
    let root = TestDir::new("search-flags");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let tokens = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "primary",
            "--design-system",
            "acme",
            "--kind",
            "token",
            "--language",
            "react",
            "--limit",
            "1",
            "--offline",
            "--format",
            "json",
        ],
    );
    assert!(
        tokens.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&tokens.stderr)
    );
    let value: Value =
        serde_json::from_str(String::from_utf8(tokens.stdout).unwrap().trim()).unwrap();
    assert!(search_validator().is_valid(&value));
    assert_eq!(value["filters"]["kind"], "token");
    assert_eq!(value["filters"]["language"], "react");
    assert_eq!(value["filters"]["limit"], 1);
    assert_eq!(value["results"].as_array().unwrap().len(), 1);
    assert_eq!(value["results"][0]["id"], "color.primary");
}

#[test]
fn search_tag_selects_git_snapshot_and_offline_miss_is_typed() {
    let root = TestDir::new("search-tag-offline");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    let work = root.path.join("git-work");
    let remote = root.path.join("remote.git");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(work.join(".wax/registries")).unwrap();

    let git = |args: &[&str], cwd: &Path| {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Wax Test",
                "-c",
                "user.email=wax-test@example.com",
            ])
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    git(&["init", "-q", "-b", "main"], &work);
    git(
        &[
            "init",
            "--bare",
            "-q",
            remote.to_str().expect("remote path"),
        ],
        &root.path,
    );
    git(&["symbolic-ref", "HEAD", "refs/heads/main"], &remote);
    write_registry(
        &work.join(".wax/registries/react.json"),
        r#"{"schema_version":1,"language":"react","components":[{"id":"ds.button","symbol":"Button"}],"tokens":[]}"#,
    );
    git(&["add", "."], &work);
    git(&["commit", "-q", "-m", "first"], &work);
    git(&["tag", "v1.0.0"], &work);
    git(
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("remote path"),
        ],
        &work,
    );
    git(&["push", "-q", "origin", "main", "--tags"], &work);

    // Local bare repos are directories, so force the Git selector via `git+`.
    let remote_url = format!("git+{}", remote.display());
    let tagged = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--design-system",
            &remote_url,
            "--language",
            "react",
            "--tag",
            "v1.0.0",
            "--format",
            "json",
        ],
    );
    assert!(
        tagged.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&tagged.stderr)
    );
    let tagged_value: Value =
        serde_json::from_str(String::from_utf8(tagged.stdout).unwrap().trim()).unwrap();
    assert!(search_validator().is_valid(&tagged_value));
    assert_eq!(tagged_value["results"][0]["id"], "ds.button");

    let offline_miss = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--design-system",
            "http://127.0.0.1:9/missing-registry.json",
            "--language",
            "react",
            "--offline",
            "--format",
            "json",
        ],
    );
    assert!(!offline_miss.status.success());
    let miss_value: Value =
        serde_json::from_str(String::from_utf8(offline_miss.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&miss_value));
    assert_eq!(miss_value["code"], "offline_cache_miss");
}

#[test]
fn component_and_token_detail_json_include_complete_sections() {
    let root = TestDir::new("detail-json");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let component = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            "ds.button",
            "--design-system",
            "acme",
            "--format",
            "json",
        ],
    );
    assert!(component.status.success());
    let component_value: Value =
        serde_json::from_str(String::from_utf8(component.stdout).unwrap().trim()).unwrap();
    assert!(detail_validator().is_valid(&component_value));
    assert_eq!(component_value["kind"], "component");
    assert_eq!(component_value["entry"]["legacy_flag"], true);
    assert_eq!(
        component_value["entry"]["metadata"]["description"],
        "Primary action control"
    );
    assert_eq!(
        component_value["entry"]["details"]["documentation"],
        "Use for primary actions."
    );

    let token = run_wax(
        &wax_home,
        &repo,
        &[
            "token",
            "color.primary",
            "--design-system",
            "acme",
            "--format",
            "json",
        ],
    );
    assert!(token.status.success());
    let token_value: Value =
        serde_json::from_str(String::from_utf8(token.stdout).unwrap().trim()).unwrap();
    assert!(detail_validator().is_valid(&token_value));
    assert_eq!(token_value["kind"], "token");
    assert_eq!(token_value["entry"]["value"], "#ff00aa");
}

#[test]
fn detail_reports_absence_and_ambiguity_as_typed_json_errors() {
    let root = TestDir::new("detail-errors");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let first = root.path.join("first.json");
    let second = root.path.join("second.json");
    write_registry(
        &first,
        r#"{"schema_version":1,"language":"react","components":[{"id":"shared","symbol":"One"}],"tokens":[]}"#,
    );
    write_registry(
        &second,
        r#"{"schema_version":1,"language":"compose","components":[{"id":"shared","symbol":"Two"}],"tokens":[]}"#,
    );
    remember_local_registry(&wax_home, "one", &first);
    let add_compose = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args([
            "registry",
            "add",
            "two",
            &second.display().to_string(),
            "--language",
            "compose",
            "--name",
            "Two",
        ])
        .env("WAX_HOME", &wax_home)
        .output()
        .unwrap();
    assert!(add_compose.status.success());

    fs::create_dir_all(repo.join(".wax")).unwrap();
    fs::copy(&first, repo.join("first.json")).unwrap();
    fs::copy(&second, repo.join("second.json")).unwrap();
    fs::write(
        repo.join(".wax/wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {
    "react": {
      "roots": ["src"],
      "registry": {"source": "first.json"}
    },
    "compose": {
      "roots": ["src"],
      "registry": {"source": "second.json"}
    }
  }
}"#,
    )
    .unwrap();
    let first_bytes = fs::read(repo.join("first.json")).unwrap();
    let second_bytes = fs::read(repo.join("second.json")).unwrap();
    fs::write(
        repo.join(".wax/wax.lock.json"),
        format!(
            r#"{{
  "schema_version": 2,
  "engine_api_version": 1,
  "wax_version": "0.1.0",
  "registries": {{
    "react": {{
      "source": "first.json",
      "sha256": "{}"
    }},
    "compose": {{
      "source": "second.json",
      "sha256": "{}"
    }}
  }},
  "languages": {{}}
}}"#,
            sha256_hex(&first_bytes),
            sha256_hex(&second_bytes)
        ),
    )
    .unwrap();

    let missing = run_wax(
        &wax_home,
        &repo,
        &["component", "missing", "--format", "json"],
    );
    assert!(!missing.status.success());
    let missing_value: Value =
        serde_json::from_str(String::from_utf8(missing.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&missing_value));
    assert_eq!(missing_value["code"], "entry_not_found");

    let ambiguous = run_wax(
        &wax_home,
        &repo,
        &["component", "shared", "--format", "json"],
    );
    assert!(!ambiguous.status.success());
    let ambiguous_value: Value =
        serde_json::from_str(String::from_utf8(ambiguous.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&ambiguous_value));
    assert_eq!(ambiguous_value["code"], "ambiguous_entry");

    let compact = run_wax(&wax_home, &repo, &["component", "shared", "--compact"]);
    assert!(!compact.status.success());
    assert!(
        String::from_utf8_lossy(&compact.stderr)
            .contains("multiple Component registry entries have exact id `shared`")
    );

    let pinned = run_wax(
        &wax_home,
        &repo,
        &["search", "Two", "--compact", "--details", "--limit", "1"],
    );
    assert!(
        pinned.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&pinned.stderr)
    );
    let digest = sha256_hex(&second_bytes);
    assert_eq!(
        String::from_utf8(pinned.stdout).unwrap(),
        format!(
            "results=1\nsnapshot\tlanguage=compose\tdigest={digest}\ncomponent\tshared\tTwo\ndetail\tshared\n"
        )
    );
}

#[test]
fn search_to_detail_preserves_snapshot_after_refresh() {
    let root = TestDir::new("search-to-detail-refresh");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let search = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--design-system",
            "acme",
            "--kind",
            "component",
            "--format",
            "json",
        ],
    );
    assert!(search.status.success());
    let search_value: Value =
        serde_json::from_str(String::from_utf8(search.stdout).unwrap().trim()).unwrap();
    let digest = search_value["results"][0]["snapshot"]["digest"]
        .as_str()
        .expect("digest")
        .to_owned();
    let source = search_value["results"][0]["snapshot"]["source"]
        .as_str()
        .expect("source")
        .to_owned();
    let component_id = search_value["results"][0]["id"]
        .as_str()
        .expect("id")
        .to_owned();

    let token_search = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "ff00aa",
            "--design-system",
            "acme",
            "--kind",
            "token",
            "--format",
            "json",
        ],
    );
    assert!(token_search.status.success());
    let token_search_value: Value =
        serde_json::from_str(String::from_utf8(token_search.stdout).unwrap().trim()).unwrap();
    let token_digest = token_search_value["results"][0]["snapshot"]["digest"]
        .as_str()
        .expect("token digest")
        .to_owned();
    let token_id = token_search_value["results"][0]["id"]
        .as_str()
        .expect("token id")
        .to_owned();

    write_registry(
        &registry,
        r##"{
  "schema_version": 1,
  "language": "react",
  "components": [{"id": "ds.button", "symbol": "NewButton"}],
  "tokens": [{"id": "color.primary", "key": "color.primary", "category": "color", "value": "#00ff00"}]
}"##,
    );
    let refresh = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args(["registry", "refresh", "acme"])
        .env("WAX_HOME", &wax_home)
        .output()
        .unwrap();
    assert!(
        refresh.status.success(),
        "refresh failed: {}",
        String::from_utf8_lossy(&refresh.stderr)
    );

    let component = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            &component_id,
            "--design-system",
            "acme",
            "--offline",
            "--snapshot",
            &digest,
            "--format",
            "json",
        ],
    );
    assert!(
        component.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&component.stderr)
    );
    let component_value: Value =
        serde_json::from_str(String::from_utf8(component.stdout).unwrap().trim()).unwrap();
    assert!(detail_validator().is_valid(&component_value));
    assert_eq!(component_value["snapshot"]["digest"], digest);
    assert_eq!(component_value["snapshot"]["source"], source);
    assert_eq!(component_value["snapshot"]["language"], "react");
    assert_eq!(component_value["entry"]["symbol"], "Button");
    assert!(
        component_value["entry"].get("package_version").is_none(),
        "registry pin must not claim installed package compatibility"
    );

    let token = run_wax(
        &wax_home,
        &repo,
        &[
            "token",
            &token_id,
            "--design-system",
            "acme",
            "--offline",
            "--snapshot",
            &token_digest,
            "--format",
            "json",
        ],
    );
    assert!(token.status.success());
    let token_value: Value =
        serde_json::from_str(String::from_utf8(token.stdout).unwrap().trim()).unwrap();
    assert_eq!(token_value["snapshot"]["digest"], token_digest);
    assert_eq!(token_value["entry"]["value"], "#ff00aa");
}

#[test]
fn search_to_detail_preserves_app_lock_snapshot() {
    let root = TestDir::new("search-to-detail-app-lock");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(repo.join(".wax")).unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();
    let registry_bytes = fixture_registry().as_bytes();
    fs::write(repo.join(".wax/react.registry.json"), registry_bytes).unwrap();
    fs::write(
        repo.join(".wax/wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {
    "react": {
      "roots": ["src"],
      "registry": {"source": ".wax/react.registry.json"}
    }
  }
}"#,
    )
    .unwrap();
    fs::write(
        repo.join(".wax/wax.lock.json"),
        format!(
            r#"{{
  "schema_version": 2,
  "engine_api_version": 1,
  "wax_version": "0.1.0",
  "registries": {{
    "react": {{
      "source": ".wax/react.registry.json",
      "sha256": "{}"
    }}
  }},
  "languages": {{}}
}}"#,
            sha256_hex(registry_bytes)
        ),
    )
    .unwrap();
    fs::create_dir_all(&wax_home).unwrap();

    let search = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--kind",
            "component",
            "--format",
            "json",
        ],
    );
    assert!(
        search.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&search.stderr)
    );
    let search_value: Value =
        serde_json::from_str(String::from_utf8(search.stdout).unwrap().trim()).unwrap();
    let digest = search_value["results"][0]["snapshot"]["digest"]
        .as_str()
        .unwrap()
        .to_owned();

    let token_search = run_wax(
        &wax_home,
        &repo,
        &["search", "ff00aa", "--kind", "token", "--format", "json"],
    );
    assert!(
        token_search.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&token_search.stderr)
    );
    let token_search_value: Value =
        serde_json::from_str(String::from_utf8(token_search.stdout).unwrap().trim()).unwrap();
    let token_digest = token_search_value["results"][0]["snapshot"]["digest"]
        .as_str()
        .unwrap()
        .to_owned();

    // A newer on-disk registry must not override the app lock when detailing by digest.
    fs::write(
        repo.join(".wax/react.registry.json"),
        r##"{"schema_version":1,"language":"react","components":[{"id":"ds.button","symbol":"NewButton"}],"tokens":[{"id":"color.primary","key":"color.primary","category":"color","value":"#00ff00"}]}"##,
    )
    .unwrap();

    let detail = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            "ds.button",
            "--snapshot",
            &digest,
            "--format",
            "json",
        ],
    );
    assert!(
        detail.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&detail.stderr)
    );
    let detail_value: Value =
        serde_json::from_str(String::from_utf8(detail.stdout).unwrap().trim()).unwrap();
    assert_eq!(detail_value["snapshot"]["digest"], digest);
    assert_eq!(detail_value["entry"]["symbol"], "Button");

    let token_detail = run_wax(
        &wax_home,
        &repo,
        &[
            "token",
            "color.primary",
            "--snapshot",
            &token_digest,
            "--format",
            "json",
        ],
    );
    assert!(
        token_detail.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&token_detail.stderr)
    );
    let token_detail_value: Value =
        serde_json::from_str(String::from_utf8(token_detail.stdout).unwrap().trim()).unwrap();
    assert_eq!(token_detail_value["snapshot"]["digest"], token_digest);
    assert_eq!(token_detail_value["entry"]["value"], "#ff00aa");
}

#[test]
fn detail_reports_missing_metadata_duplicate_ids_and_snapshot_mismatch() {
    let root = TestDir::new("detail-contract-errors");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();

    let sparse = root.path.join("sparse.json");
    write_registry(
        &sparse,
        r#"{"schema_version":1,"language":"react","components":[{"id":"ds.sparse","symbol":"Sparse"}],"tokens":[]}"#,
    );
    remember_local_registry(&wax_home, "sparse", &sparse);
    let missing_metadata = run_wax(
        &wax_home,
        &repo,
        &["component", "ds.sparse", "--design-system", "sparse"],
    );
    assert!(
        missing_metadata.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&missing_metadata.stderr)
    );
    let missing_stdout = String::from_utf8(missing_metadata.stdout).unwrap();
    assert!(
        missing_stdout.contains("metadata:") && missing_stdout.contains("<missing>"),
        "text detail must render missing metadata explicitly, got:\n{missing_stdout}"
    );
    assert!(
        missing_stdout.contains("details:") && missing_stdout.contains("<missing>"),
        "text detail must render missing details explicitly, got:\n{missing_stdout}"
    );

    let duplicate = root.path.join("duplicate.json");
    write_registry(
        &duplicate,
        r#"{"schema_version":1,"language":"react","components":[{"id":"dup","symbol":"One"},{"id":"dup","symbol":"Two"}],"tokens":[]}"#,
    );
    let add_dup = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args([
            "registry",
            "add",
            "dupes",
            &duplicate.display().to_string(),
            "--language",
            "react",
            "--name",
            "Dupes",
        ])
        .env("WAX_HOME", &wax_home)
        .output()
        .unwrap();
    assert!(
        !add_dup.status.success(),
        "duplicate ids must fail before remember succeeds"
    );
    let search_dup = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "dup",
            "--design-system",
            &duplicate.display().to_string(),
            "--language",
            "react",
            "--format",
            "json",
        ],
    );
    assert!(!search_dup.status.success());
    let dup_value: Value =
        serde_json::from_str(String::from_utf8(search_dup.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&dup_value));
    assert_eq!(dup_value["code"], "invalid_registry");

    let valid = root.path.join("valid.json");
    write_registry(&valid, fixture_registry());
    remember_local_registry(&wax_home, "acme", &valid);
    let mismatch = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            "ds.button",
            "--design-system",
            "acme",
            "--snapshot",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "--format",
            "json",
        ],
    );
    assert!(!mismatch.status.success());
    let mismatch_value: Value =
        serde_json::from_str(String::from_utf8(mismatch.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&mismatch_value));
    assert_eq!(mismatch_value["code"], "snapshot_mismatch");
}

#[test]
fn selected_source_failure_fails_the_whole_query() {
    let root = TestDir::new("source-failure");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();

    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--design-system",
            "/missing/registry.json",
            "--format",
            "json",
        ],
    );
    assert!(!output.status.success());
    let value: Value =
        serde_json::from_str(String::from_utf8(output.stdout).unwrap().trim()).unwrap();
    assert!(error_validator().is_valid(&value));
    assert!(
        value["code"] == "source_not_found"
            || value["code"] == "invalid_argument"
            || value["code"] == "invalid_registry",
        "unexpected code: {}",
        value["code"]
    );
}

#[test]
fn text_search_and_detail_render_readable_sections() {
    let root = TestDir::new("text-output");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let search = run_wax(
        &wax_home,
        &repo,
        &["search", "button", "--design-system", "acme"],
    );
    assert!(search.status.success());
    let stdout = String::from_utf8(search.stdout).unwrap();
    assert!(stdout.contains("query: button"));
    assert!(stdout.contains("ds.button"));
    assert!(stdout.contains("summary: Primary action control"));

    let detail = run_wax(
        &wax_home,
        &repo,
        &["component", "ds.button", "--design-system", "acme"],
    );
    assert!(detail.status.success());
    let detail_stdout = String::from_utf8(detail.stdout).unwrap();
    assert!(detail_stdout.contains("kind: component"));
    assert!(detail_stdout.contains("id: ds.button"));
    assert!(detail_stdout.contains("metadata:"));
    assert!(detail_stdout.contains("details:"));
    assert!(detail_stdout.contains("Primary action control"));
}

#[test]
fn clap_argument_failure_emits_json_when_format_json_selected() {
    let output = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args(["search", "--format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let value: Value = serde_json::from_str(stdout.trim()).expect("json error on stdout");
    assert!(error_validator().is_valid(&value));
    assert_eq!(value["code"], "invalid_argument");
}

#[test]
fn non_lookup_clap_failure_with_format_json_does_not_emit_lookup_error_json() {
    let output = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args(["scan", "--format", "json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.trim().is_empty()
            || serde_json::from_str::<Value>(stdout.trim())
                .ok()
                .is_none_or(|value| !error_validator().is_valid(&value)),
        "non-lookup commands must not advertise registry lookup error JSON; stdout was: {stdout}"
    );
}

#[test]
fn detail_snapshot_digest_pins_matching_language_after_multi_lang_refresh() {
    let root = TestDir::new("multi-lang-snapshot-pin");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("publisher");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(repo.join(".wax/registries")).unwrap();
    write_registry(
        &repo.join(".wax/registries/compose.json"),
        r#"{"schema_version":1,"language":"compose","components":[{"id":"compose.chip","symbol":"Chip"}],"tokens":[]}"#,
    );
    write_registry(
        &repo.join(".wax/registries/react.json"),
        r#"{"schema_version":1,"language":"react","components":[{"id":"react.button","symbol":"Button"}],"tokens":[]}"#,
    );
    fs::write(
        repo.join(".wax/wax.config.json"),
        r#"{
  "schema_version": 2,
  "languages": {},
  "design_systems": {
    "acme": {
      "name": "Acme",
      "registries": {
        "compose": {"source": ".wax/registries/compose.json"},
        "react": {"source": ".wax/registries/react.json"}
      }
    }
  }
}"#,
    )
    .unwrap();
    let add = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args([
            "registry",
            "add",
            "acme",
            &repo.display().to_string(),
            "--name",
            "Acme Multi",
        ])
        .env("WAX_HOME", &wax_home)
        .output()
        .unwrap();
    assert!(
        add.status.success(),
        "registry add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );

    let search = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "button",
            "--design-system",
            "acme",
            "--kind",
            "component",
            "--format",
            "json",
        ],
    );
    assert!(
        search.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&search.stderr)
    );
    let search_value: Value =
        serde_json::from_str(String::from_utf8(search.stdout).unwrap().trim()).unwrap();
    let hit = search_value["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["id"] == "react.button")
        .expect("react.button search hit");
    let digest = hit["snapshot"]["digest"].as_str().unwrap().to_owned();
    let source = hit["snapshot"]["source"].as_str().unwrap().to_owned();
    assert!(
        source.contains("react"),
        "expected react source identity, got {source}"
    );

    write_registry(
        &repo.join(".wax/registries/compose.json"),
        r#"{"schema_version":1,"language":"compose","components":[{"id":"compose.chip","symbol":"NewChip"}],"tokens":[]}"#,
    );
    write_registry(
        &repo.join(".wax/registries/react.json"),
        r#"{"schema_version":1,"language":"react","components":[{"id":"react.button","symbol":"NewButton"}],"tokens":[]}"#,
    );
    let refresh = Command::new(env!("CARGO_BIN_EXE_wax"))
        .args(["registry", "refresh", "acme"])
        .env("WAX_HOME", &wax_home)
        .output()
        .unwrap();
    assert!(
        refresh.status.success(),
        "refresh failed: {}",
        String::from_utf8_lossy(&refresh.stderr)
    );

    let detail = run_wax(
        &wax_home,
        &repo,
        &[
            "component",
            "react.button",
            "--design-system",
            "acme",
            "--snapshot",
            &digest,
            "--format",
            "json",
        ],
    );
    assert!(
        detail.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&detail.stderr)
    );
    let detail_value: Value =
        serde_json::from_str(String::from_utf8(detail.stdout).unwrap().trim()).unwrap();
    assert!(detail_validator().is_valid(&detail_value));
    assert_eq!(detail_value["snapshot"]["digest"], digest);
    assert_eq!(detail_value["snapshot"]["language"], "react");
    assert_eq!(detail_value["snapshot"]["source"], source);
    assert_eq!(detail_value["entry"]["symbol"], "Button");
}

#[test]
fn public_search_before_install_keeps_exact_detail_after_catalogue_refresh() {
    let root = TestDir::new("public-search");
    common::catalog::seed_catalogue(&root.path);
    let search = common::catalog::run(
        &root.path,
        &[
            "search",
            "Button",
            "--design-system",
            "public:acme@1",
            "--language",
            "react",
            "--format",
            "json",
        ],
    );
    assert!(
        search.status.success(),
        "{} {}",
        String::from_utf8_lossy(&search.stdout),
        String::from_utf8_lossy(&search.stderr)
    );
    let result: Value = serde_json::from_slice(&search.stdout).unwrap();
    assert!(search_validator().is_valid(&result));
    let digest = result["results"][0]["snapshot"]["digest"].as_str().unwrap();
    common::catalog::change_registry(&root.path);
    assert!(
        common::catalog::run(&root.path, &["registry", "find", "--format", "json"])
            .status
            .success()
    );
    let detail = common::catalog::run(
        &root.path,
        &[
            "component",
            "button",
            "--design-system",
            "public:acme@1",
            "--language",
            "react",
            "--snapshot",
            digest,
            "--offline",
            "--format",
            "json",
        ],
    );
    assert!(
        detail.status.success(),
        "{} {}",
        String::from_utf8_lossy(&detail.stdout),
        String::from_utf8_lossy(&detail.stderr)
    );
    let detail: Value = serde_json::from_slice(&detail.stdout).unwrap();
    assert!(detail_validator().is_valid(&detail));
    assert_eq!(detail["entry"]["symbol"], "Button");
    let wrong = common::catalog::run(
        &root.path,
        &[
            "component",
            "button",
            "--design-system",
            "public:acme@1",
            "--language",
            "compose",
            "--snapshot",
            digest,
            "--offline",
            "--format",
            "json",
        ],
    );
    assert!(!wrong.status.success());
    let error: Value = serde_json::from_slice(&wrong.stdout).unwrap();
    assert_eq!(error["code"], "snapshot_mismatch");
    assert!(
        wax_core::global_state::load_global_state(root.path.join("home/state.json"))
            .unwrap()
            .design_systems
            .is_empty()
    );
}

#[test]
fn token_detail_retains_ordered_css_variant_links_retrievable_by_id() {
    let root = TestDir::new("detail-css-variants");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(
        &registry,
        r##"{
  "schema_version": 1,
  "language": "react",
  "components": [],
  "tokens": [
    {"id":"css.blue-9","key":"var(--blue-9)","category":"color","css_variants":["blue.blue9","blueDark.blue9","blueP3.blue9","blueDarkP3.blue9"]},
    {"id":"blue.blue9","key":"blue.blue9","category":"color","package":"@radix-ui/colors","value":"#0090ff"},
    {"id":"blueDark.blue9","key":"blueDark.blue9","category":"color","package":"@radix-ui/colors","value":"#0090ff"},
    {"id":"blueP3.blue9","key":"blueP3.blue9","category":"color","package":"@radix-ui/colors","value":"color(display-p3 0.247 0.556 0.969)"},
    {"id":"blueDarkP3.blue9","key":"blueDarkP3.blue9","category":"color","package":"@radix-ui/colors","value":"color(display-p3 0.247 0.556 0.969)"}
  ]
}"##,
    );
    remember_local_registry(&wax_home, "acme", &registry);

    let detail = |id: &str| -> Value {
        let output = run_wax(
            &wax_home,
            &repo,
            &["token", id, "--design-system", "acme", "--format", "json"],
        );
        assert!(output.status.success(), "{id}: {output:?}");
        let value: Value =
            serde_json::from_str(String::from_utf8(output.stdout).unwrap().trim()).unwrap();
        assert!(detail_validator().is_valid(&value));
        value
    };

    let logical = detail("css.blue-9");
    let links = logical["entry"]["css_variants"].clone();
    assert_eq!(
        links,
        serde_json::json!([
            "blue.blue9",
            "blueDark.blue9",
            "blueP3.blue9",
            "blueDarkP3.blue9"
        ])
    );
    let digest = logical["snapshot"]["digest"].clone();
    let values: Vec<_> = links
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            let linked = detail(id.as_str().unwrap());
            assert_eq!(linked["snapshot"]["digest"], digest);
            linked["entry"]["value"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        values,
        [
            "#0090ff",
            "#0090ff",
            "color(display-p3 0.247 0.556 0.969)",
            "color(display-p3 0.247 0.556 0.969)"
        ]
    );
}

fn run_wax_with_env(
    wax_home: &Path,
    repo: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_wax"));
    command
        .args(args)
        .args(["--repo-root"])
        .arg(repo)
        .env("WAX_HOME", wax_home)
        .env_remove("WAX_DESIGN_SYSTEM")
        .env_remove("WAX_LANGUAGE");
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("spawn wax")
}

#[test]
fn lookup_selectors_default_from_environment() {
    let root = TestDir::new("lookup-env-defaults");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);
    let env = [("WAX_DESIGN_SYSTEM", "acme"), ("WAX_LANGUAGE", "react")];

    let with_env = run_wax_with_env(&wax_home, &repo, &["search", "primary", "--compact"], &env);
    let with_flags = run_wax_with_env(
        &wax_home,
        &repo,
        &[
            "search",
            "primary",
            "--design-system",
            "acme",
            "--language",
            "react",
            "--compact",
        ],
        &[],
    );
    assert!(
        with_env.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&with_env.stderr)
    );
    assert_eq!(with_env.stdout, with_flags.stdout);

    let detail = run_wax_with_env(
        &wax_home,
        &repo,
        &["component", "ds.button", "--compact"],
        &env,
    );
    assert!(
        detail.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&detail.stderr)
    );
    assert!(
        String::from_utf8(detail.stdout)
            .unwrap()
            .starts_with("component\tds.button\tButton\n")
    );
}

#[test]
fn lookup_selector_flags_override_environment() {
    let root = TestDir::new("lookup-env-override");
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, fixture_registry());
    remember_local_registry(&wax_home, "acme", &registry);

    let output = run_wax_with_env(
        &wax_home,
        &repo,
        &["search", "primary", "--design-system", "acme", "--compact"],
        &[("WAX_DESIGN_SYSTEM", "not-remembered")],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .starts_with("results=2\n")
    );

    let from_env = run_wax_with_env(
        &wax_home,
        &repo,
        &["search", "primary", "--compact"],
        &[("WAX_DESIGN_SYSTEM", "not-remembered")],
    );
    assert!(
        !from_env.status.success(),
        "an unknown environment selector must fail like the flag"
    );
}

fn one_shot_registry() -> &'static str {
    r##"{
  "schema_version": 1,
  "language": "react",
  "components": [
    { "id": "ds.card", "symbol": "Card", "package": "@/ui/card",
      "details": { "status": "complete", "source_evidence": { "path": "ui/card.tsx" },
        "signature": { "parameters": [{ "name": "size", "type_text": "\"sm\" | \"md\"", "required": false }] } } },
    { "id": "ds.card-title", "symbol": "CardTitle", "package": "@/ui/card",
      "details": { "status": "complete", "source_evidence": { "path": "ui/card.tsx" },
        "signature": { "parameters": [{ "name": "props", "type_text": "ComponentProps<\"div\">", "package": "react" }] } } },
    { "id": "ds.switch", "symbol": "Switch", "package": "@/ui/card",
      "details": { "status": "complete" } }
  ],
  "tokens": [
    { "id": "color.primary", "key": "color.primary", "package": "@/ui/card", "category": "color",
      "details": { "status": "complete", "source_evidence": { "path": "ui/card.tsx" } } }
  ]
}"##
}

fn remember_one_shot(name: &str) -> (TestDir, std::path::PathBuf, std::path::PathBuf, String) {
    let root = TestDir::new(name);
    let wax_home = root.path.join("wax-home");
    let repo = root.path.join("repo");
    fs::create_dir_all(&wax_home).unwrap();
    fs::create_dir_all(&repo).unwrap();
    let registry = root.path.join("registry.json");
    write_registry(&registry, one_shot_registry());
    let digest = sha256_hex(one_shot_registry().as_bytes());
    remember_local_registry(&wax_home, "acme", &registry);
    (root, wax_home, repo, digest)
}

#[test]
fn search_compact_accepts_several_queries_in_one_call() {
    let (_root, wax_home, repo, digest) = remember_one_shot("search-several-queries");
    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "card title",
            "switch",
            "--design-system",
            "acme",
            "--compact",
            "--limit",
            "1",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "query=card title\nresults=1\nsnapshot\tlanguage=react\tdigest={digest}\ncomponent\tds.card-title\tCardTitle\nquery=switch\nresults=1\nsnapshot\tlanguage=react\tdigest={digest}\ncomponent\tds.switch\tSwitch\n"
        )
    );
}

#[test]
fn search_details_prints_top_result_detail_with_siblings() {
    let (_root, wax_home, repo, digest) = remember_one_shot("search-details");
    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "card",
            "unrelated-query-with-no-match",
            "color.primary",
            "switch",
            "--design-system",
            "acme",
            "--compact",
            "--limit",
            "1",
            "--details",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            concat!(
                "query=card\n",
                "results=1\n",
                "snapshot\tlanguage=react\tdigest={digest}\n",
                "component\tds.card\tCard\n",
                "detail\tds.card\n",
                "package: @/ui/card\n",
                "param size?: \"sm\" | \"md\"\n",
                "sibling ds.card-title CardTitle: props: ComponentProps<\"div\"> (from react)\n",
                "query=unrelated-query-with-no-match\n",
                "results=0\n",
                "inventory\tcomponents=3\ttokens=1\ttoken_categories=color:1\n",
                "query=color.primary\n",
                "results=1\n",
                "snapshot\tlanguage=react\tdigest={digest}\n",
                "token\tcolor.primary\tcolor.primary\n",
                "detail\tcolor.primary\n",
                "package: @/ui/card\n",
                "category: color\n",
                "query=switch\n",
                "results=1\n",
                "snapshot\tlanguage=react\tdigest={digest}\n",
                "component\tds.switch\tSwitch\n",
                "detail\tds.switch\n",
                "package: @/ui/card\n",
            ),
            digest = digest
        )
    );
}

#[test]
fn search_details_skips_queries_without_results() {
    let (_root, wax_home, repo, _digest) = remember_one_shot("search-details-empty");
    let output = run_wax(
        &wax_home,
        &repo,
        &[
            "search",
            "unrelated-query-with-no-match",
            "--design-system",
            "acme",
            "--compact",
            "--details",
        ],
    );
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "results=0\ninventory\tcomponents=3\ttokens=1\ttoken_categories=color:1\n"
    );
}

#[test]
fn several_queries_and_details_require_compact() {
    let (_root, wax_home, repo, _digest) = remember_one_shot("search-several-requires-compact");
    let several = run_wax(
        &wax_home,
        &repo,
        &["search", "card", "switch", "--design-system", "acme"],
    );
    assert!(!several.status.success());
    assert!(
        String::from_utf8_lossy(&several.stderr).contains("several queries require --compact"),
        "stderr: {}",
        String::from_utf8_lossy(&several.stderr)
    );

    let details = run_wax(
        &wax_home,
        &repo,
        &["search", "card", "--design-system", "acme", "--details"],
    );
    assert_eq!(details.status.code(), Some(2));
}

#[test]
fn detail_rejects_foreign_snapshot_digest_online_and_offline() {
    let root = TestDir::new("detail-foreign-digest");
    let wax_home = root.path.join("wax-home");
    let alpha = fixture_registry();
    write_registry(&root.path.join("alpha.json"), alpha);
    write_registry(
        &root.path.join("bravo.json"),
        &alpha.replace("\"Button\"", "\"Bravo\""),
    );
    for source in ["./alpha.json", "./bravo.json"] {
        let search = run_wax(
            &wax_home,
            &root.path,
            &[
                "search",
                "button",
                "--design-system",
                source,
                "--format",
                "json",
            ],
        );
        assert!(search.status.success(), "{search:?}");
    }

    let digest = sha256_hex(alpha.as_bytes());
    for (kind, id) in [("component", "ds.button"), ("token", "color.primary")] {
        for offline in [false, true] {
            let mut args = vec![
                kind,
                id,
                "--design-system",
                "./bravo.json",
                "--snapshot",
                &digest,
                "--format",
                "json",
            ];
            if offline {
                args.push("--offline");
            }
            let output = run_wax(&wax_home, &root.path, &args);
            assert!(
                !output.status.success(),
                "{kind}, offline={offline}: {output:?}"
            );
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert!(error_validator().is_valid(&response), "{response}");
            assert_eq!(response["code"], "snapshot_mismatch");
            assert!(response.get("entry").is_none());
        }
    }
}

#[test]
fn detail_accepts_identical_bytes_under_each_recorded_source() {
    let root = TestDir::new("detail-shared-bytes");
    let wax_home = root.path.join("wax-home");
    let bytes = fixture_registry();
    let digest = sha256_hex(bytes.as_bytes());
    for filename in ["alpha.json", "bravo.json"] {
        let path = root.path.join(filename);
        write_registry(&path, bytes);
        let selector = format!("./{filename}");
        let search = run_wax(
            &wax_home,
            &root.path,
            &[
                "search",
                "button",
                "--design-system",
                &selector,
                "--format",
                "json",
            ],
        );
        assert!(search.status.success(), "{search:?}");

        fs::remove_file(&path).unwrap();
        let detail = run_wax(
            &wax_home,
            &root.path,
            &[
                "component",
                "ds.button",
                "--design-system",
                &selector,
                "--snapshot",
                &digest,
                "--offline",
                "--format",
                "json",
            ],
        );
        assert!(detail.status.success(), "{detail:?}");
        let response: Value = serde_json::from_slice(&detail.stdout).unwrap();
        assert_eq!(
            response["snapshot"]["source"],
            format!("file:{}", path.display())
        );
        assert_eq!(response["entry"]["symbol"], "Button");
    }
}

#[test]
fn search_all_lists_every_token_in_id_order_with_one_snapshot() {
    let root = TestDir::new("search-all-tokens");
    let registry = root.path.join("registry.json");
    let mut fixture: Value = serde_json::from_str(fixture_registry()).unwrap();
    fixture["tokens"] = Value::Array(
        (0..22)
            .rev()
            .map(|index| {
                let id = format!("color.{index:02}");
                serde_json::json!({"id": id, "key": id, "category": "color"})
            })
            .collect(),
    );
    let body = fixture.to_string();
    write_registry(&registry, &body);

    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path,
        &[
            "search",
            "--all",
            "--kind",
            "token",
            "--compact",
            "--design-system",
            "./registry.json",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let digest = sha256_hex(body.as_bytes());
    let mut expected = format!("results=22\nsnapshot\tlanguage=react\tdigest={digest}\n");
    for index in 0..22 {
        use std::fmt::Write as _;

        writeln!(expected, "token\tcolor.{index:02}\tcolor.{index:02}").unwrap();
    }
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
}

#[test]
fn search_all_filters_by_token_category_before_limiting() {
    let root = TestDir::new("search-all-category");
    let mut fixture: Value = serde_json::from_str(fixture_registry()).unwrap();
    fixture["tokens"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id": "a.spacing", "key": "space.sm", "category": "spacing"}));
    write_registry(&root.path.join("registry.json"), &fixture.to_string());

    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path,
        &[
            "search",
            "--all",
            "--kind",
            "token",
            "--category",
            "color",
            "--limit",
            "1",
            "--compact",
            "--design-system",
            "./registry.json",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .skip(2)
            .collect::<Vec<_>>(),
        ["token\tcolor.primary\tcolor.primary"]
    );
}

#[test]
fn search_all_requires_compact_and_conflicts_with_queries() {
    let root = TestDir::new("search-all-arguments");
    let wax_home = root.path.join("wax-home");

    let no_compact = run_wax(&wax_home, &root.path, &["search", "--all"]);
    assert_eq!(no_compact.status.code(), Some(2), "{no_compact:?}");
    assert!(String::from_utf8_lossy(&no_compact.stderr).contains("--compact"));

    let with_query = run_wax(
        &wax_home,
        &root.path,
        &["search", "button", "--all", "--compact"],
    );
    assert_eq!(with_query.status.code(), Some(2), "{with_query:?}");
    assert!(String::from_utf8_lossy(&with_query.stderr).contains("cannot be used with"));
}

#[test]
fn search_query_rejects_inventory_category() {
    let root = TestDir::new("search-query-category");
    write_registry(&root.path.join("registry.json"), fixture_registry());
    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path,
        &[
            "search",
            "button",
            "--category",
            "color",
            "--compact",
            "--design-system",
            "./registry.json",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
}

#[test]
fn search_all_rejects_unknown_category_names() {
    let root = TestDir::new("search-invalid-category");
    write_registry(&root.path.join("registry.json"), fixture_registry());
    for category in ["colour", "Color"] {
        let output = run_wax(
            &root.path.join("wax-home"),
            &root.path,
            &[
                "search",
                "--all",
                "--category",
                category,
                "--compact",
                "--design-system",
                "./registry.json",
            ],
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("invalid value"), "{stderr}");
        assert!(stderr.contains("aspect_ratio"), "{stderr}");
    }
}

#[test]
fn search_all_rejects_details() {
    let root = TestDir::new("search-all-details");
    write_registry(&root.path.join("registry.json"), fixture_registry());
    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path,
        &[
            "search",
            "--all",
            "--details",
            "--compact",
            "--design-system",
            "./registry.json",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot be used with"), "{stderr}");
}

#[test]
fn search_all_rejects_category_with_component_kind() {
    let root = TestDir::new("search-all-component-category");
    write_registry(&root.path.join("registry.json"), fixture_registry());
    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path,
        &[
            "search",
            "--all",
            "--kind",
            "component",
            "--category",
            "color",
            "--compact",
            "--design-system",
            "./registry.json",
        ],
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--category cannot be used with --kind component"),
        "{stderr}"
    );
}

#[test]
fn search_all_groups_snapshots_after_applying_the_global_limit() {
    let root = TestDir::new("search-all-snapshots");
    let mut languages = serde_json::Map::new();
    let mut registries = serde_json::Map::new();
    for (language, ids) in [("compose", ["a", "c"]), ("react", ["b", "d"])] {
        let source = format!("{language}.json");
        let body = serde_json::json!({
            "schema_version": 1, "language": language, "components": [],
            "tokens": ids.map(|id| serde_json::json!({"id": id, "key": id, "category": "color"}))
        })
        .to_string();
        write_registry(&root.path.join(&source), &body);
        languages.insert(
            language.into(),
            serde_json::json!({
                "roots": ["src"], "registry": {"source": source}
            }),
        );
        registries.insert(
            language.into(),
            serde_json::json!({
                "source": source, "sha256": sha256_hex(body.as_bytes())
            }),
        );
    }
    write_registry(
        &root.path.join(".wax/wax.config.json"),
        &serde_json::json!({
            "schema_version": 2, "languages": languages
        })
        .to_string(),
    );
    write_registry(
        &root.path.join(".wax/wax.lock.json"),
        &serde_json::json!({
            "schema_version": 2, "engine_api_version": 1, "wax_version": "0.1.0",
            "registries": registries, "languages": {}
        })
        .to_string(),
    );

    let output = run_wax(
        &root.path.join("wax-home"),
        &root.path,
        &[
            "search",
            "--all",
            "--kind",
            "token",
            "--compact",
            "--limit",
            "3",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 6, "{stdout}");
    assert_eq!(lines[0], "results=3");
    assert!(lines[1].starts_with("snapshot\tlanguage=compose\tdigest="));
    assert_eq!(lines[2..4], ["token\ta\ta", "token\tc\tc"]);
    assert!(lines[4].starts_with("snapshot\tlanguage=react\tdigest="));
    assert_eq!(lines[5], "token\tb\tb");
}
