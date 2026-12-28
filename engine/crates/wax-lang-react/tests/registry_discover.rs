use std::path::PathBuf;
use std::{fs, io};

use wax_contract::{
    RegistryDetails, RegistryDocument, RegistryExtractionStatus, RegistryParameterTypeKind,
};
use wax_lang_api::{
    DiscoverRegistryRequest, DiscoverRequest, DiscoverRequestType, WIRE_API_VERSION,
};
use wax_lang_react::{
    ReactDiscoverError, ReactLanguage, ReactParseOutcome, discover_local_components,
    discover_registry_details, discover_registry_symbols, parse_react_source_file,
};

#[test]
fn discover_registry_details_returns_typed_error_for_invalid_registry() {
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: fixture_root().to_string_lossy().into_owned(),
        roots: vec!["design-system/src".to_owned()],
        registry: serde_json::from_value(serde_json::json!({"schema_version": 2})).unwrap(),
    };

    let error = discover_registry_details(&request).expect_err("registry should be rejected");

    assert!(matches!(error, ReactDiscoverError::InvalidRegistry(_)));
}

#[test]
fn discover_registry_details_extracts_direct_component_api_facts() {
    // Keep this rich fixture aligned with Compose and Swift so parity tests compare
    // the same structured facts across parser-backed packs.
    let repo_root = fixture_root();
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "react.rich-button",
            "symbol": "RichButton",
            "package": "@acme/design-system"
        }]
    }))
    .expect("registry fixture should deserialize");
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo_root.to_string_lossy().into_owned(),
        roots: vec!["design-system/src".to_owned()],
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
                "path": "design-system/src/rich.tsx",
                "start_line": 27,
                "end_line": 29
            },
            "documentation": "A button used for important actions.",
            "signature": {
                "type_text": "export function RichButton({ tone = \"strong\", disabled }: ButtonProps)",
                "parameters": [
                    {
                        "name": "tone",
                        "type_text": "\"strong\" | \"quiet\"",
                        "type_kind": "enum",
                        "allowed_values": ["strong", "quiet"],
                        "description": "Visual emphasis.",
                        "default": "\"strong\"",
                        "required": false
                    },
                    {
                        "name": "disabled",
                        "type_text": "boolean",
                        "type_kind": "boolean",
                        "description": "Prevents interaction.",
                        "required": true
                    }
                ]
            },
            "deprecation": {
                "message": "Use ActionButton instead."
            },
            "attachments": [{
                "kind": "example",
                "path": "design-system/src/rich.tsx",
                "content": "<Button tone=\"quiet\" />",
                "language": "tsx"
            }],
            "best_practices": [
                {"description": "Prefer touch-first controls."},
                {"description": "Keep labels concise."}
            ]
        })
    );
}

fn discover_documented_button(source: &str) -> io::Result<RegistryDetails> {
    discover_button_with_sources(source, &[])
}

#[test]
fn discover_registry_details_extracts_signature_for_base_ui_render_hook() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"export { Badge as Button } from "./Badge";"#,
        &[(
            "src/Badge.tsx",
            r#"import { useRender } from "@base-ui/react/use-render";
export function Badge(props: { disabled: boolean }) {
    return useRender({ props });
}

"#,
        )],
    )?;
    assert_eq!(
        details
            .signature
            .as_ref()
            .and_then(|sig| sig.type_text.as_deref()),
        Some("export function Badge(props: { disabled: boolean })")
    );
    Ok(())
}

const EXTERNAL_ALIAS_SOURCE: &str = r#"import { Select as SelectPrimitive } from "@base-ui/react/select";
import * as RechartsPrimitive from "recharts";
import { FormProvider } from "react-hook-form";
import Controls from "external/controls";
import React from "react";
import { createPortal } from "react-dom/client";
import { RelativePrimitive } from "./relative";
import { PathPrimitive } from "@/components";
import { TildePrimitive } from "~/components";
import type { TypePrimitive } from "external";
import { type InlineType } from "external";

export const Select = SelectPrimitive.Root,
    ChartTooltip = RechartsPrimitive.Tooltip;
const Form = FormProvider;
export { Form };
export const Nested = Controls.Fields.Input;
export const DefaultAlias = Controls;
export const CarouselContext = React.createContext(null);
export const Fragment = React.Fragment;
export const Portal = createPortal;
export const Relative = RelativePrimitive, Path = PathPrimitive, Tilde = TildePrimitive;
export const Lowercase = Controls.input, Computed = Controls["Input"];
export const Namespace = RechartsPrimitive, typed = Controls.Input;
export const FromType = TypePrimitive, FromInlineType = InlineType;
export let Mutable = Controls.Input;
const Private = Controls.Input;
export { DirectionProvider } from "@base-ui/react/direction-provider";
"#;

#[test]
fn discover_registry_symbols_lists_public_external_component_aliases() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::write(repo.path().join("Aliases.tsx"), EXTERNAL_ALIAS_SOURCE)?;

    let result = discover_registry_symbols(repo.path(), &[repo.path().to_path_buf()])
        .expect("discover external aliases");

    assert_eq!(
        result.symbols(),
        ["ChartTooltip", "DefaultAlias", "Form", "Nested", "Select"]
    );
    Ok(())
}

const RENDER_HOOK_SOURCE: &str = r#"import { useRender as render } from "@base-ui/react";
import { useRender as legacyRender } from "@base-ui-components/react/use-render";
import * as BaseUI from "@base-ui/react/use-render";
import LegacyUI from "@base-ui-components/react";
import { useRender as otherRender } from "another-package";
import type { useRender as typeRender } from "@base-ui/react";
import { type useRender as inlineTypeRender } from "@base-ui/react";
import { Primitive } from "third-party";

function useRender() { return null; }
export function Renamed() { return render({}); }
export const Legacy = () => legacyRender({});
export const Namespace = function () { return BaseUI.useRender({}); };
export default function DefaultMember() { return LegacyUI.useRender({}); }
export function LocalHook() { return useRender(); }
export function OtherPackage() { return otherRender({}); }
export const TypeImport = () => typeRender({});
export const InlineTypeImport = () => inlineTypeRender({});
export function Shadowed(render) { return render({}); }
export function ShadowedNamespace(BaseUI) { return BaseUI.useRender({}); }
export const ExternalAlias = Primitive;
"#;

#[test]
fn discover_registry_symbols_recognises_supported_render_hook_imports() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::write(repo.path().join("Components.tsx"), RENDER_HOOK_SOURCE)?;

    let result = discover_registry_symbols(repo.path(), &[repo.path().to_path_buf()])
        .expect("discover Base UI render-hook exports");

    assert_eq!(
        result.symbols(),
        [
            "DefaultMember",
            "ExternalAlias",
            "Legacy",
            "Namespace",
            "Renamed"
        ]
    );
    Ok(())
}

#[test]
fn discover_local_components_recognises_only_app_authored_render_hook_components() -> io::Result<()>
{
    let repo = tempfile::tempdir()?;
    let path = std::path::Path::new("App.tsx");
    fs::write(repo.path().join(path), RENDER_HOOK_SOURCE)?;
    let ReactParseOutcome::Parsed(parsed) =
        parse_react_source_file(repo.path(), path).expect("read app source")
    else {
        panic!("app source should parse");
    };

    let components = discover_local_components(&[parsed]);
    assert_eq!(
        components
            .iter()
            .map(|component| component.symbol.as_str())
            .collect::<Vec<_>>(),
        ["DefaultMember", "Legacy", "Namespace", "Renamed"]
    );
    Ok(())
}

#[test]
fn discover_registry_details_records_external_alias_declarators() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    fs::write(repo.path().join("Aliases.tsx"), EXTERNAL_ALIAS_SOURCE)?;
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec![".".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [
                {"id": "select", "symbol": "Select"},
                {"id": "chart-tooltip", "symbol": "ChartTooltip"},
                {"id": "form", "symbol": "Form"}
            ]
        }))
        .unwrap(),
    })
    .expect("enrich external aliases");

    for (component, line) in result.document.components.iter().zip([13, 14, 15]) {
        let details = component.details.as_ref().expect("alias details");
        assert_eq!(details.status, RegistryExtractionStatus::Partial);
        let evidence = details
            .source_evidence
            .as_ref()
            .expect("declarator evidence");
        assert_eq!(
            (
                evidence.path.as_str(),
                evidence.start_line,
                evidence.end_line
            ),
            ("Aliases.tsx", Some(line), Some(line))
        );
        assert_eq!(
            details
                .field_gaps
                .iter()
                .map(|gap| gap.field.as_str())
                .collect::<Vec<_>>(),
            ["signature.type_text", "signature.parameters"]
        );
    }
    Ok(())
}

fn discover_button_with_sources(
    source: &str,
    siblings: &[(&str, &str)],
) -> io::Result<RegistryDetails> {
    let repo = tempfile::tempdir()?;
    fs::create_dir(repo.path().join("src"))?;
    fs::write(repo.path().join("src/Button.tsx"), source)?;
    for (path, contents) in siblings {
        let path = repo.path().join(path);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, contents)?;
    }
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "button", "symbol": "Button"}]
        }))
        .unwrap(),
    })
    .expect("discover button");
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
fn discover_registry_details_routes_jsdoc_tag_continuations() -> io::Result<()> {
    let details = discover_documented_button(
        r#"/** Shows a button.
 * @guidance Prefer concise labels
 * when space is limited.
 *
 * Use in toolbars.
 * @see AnotherButton
 * See its compact variant.
 * @returns A button
 * with the supplied label.
 * @remarks Internal notes
 * about the implementation.
 * @param props Button props
 * supplied by the caller.
 *
 * Use in dialogs too.
 */
export function Button() {
    return <button />;
}
"#,
    )?;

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
        Some("Shows a button.\nUse in toolbars.\nUse in dialogs too.")
    );
    Ok(())
}

#[test]
fn discover_registry_details_ignores_jsdoc_tag_lookalikes() -> io::Result<()> {
    let details = discover_documented_button(
        r#"/** Shows a button.
 * @guidance Prefer concise labels
 * when space is limited.
 * @guidanceExtra Ignore this rule.
 * Ignore this continuation too.
 * @deprecatedSince 4.0
 * @exampleExtra <Ignore />
 * <IgnoreContinuation />
 * @example <Button />
 */
export function Button() {
    return <button />;
}
"#,
    )?;

    assert_eq!(
        details
            .best_practices
            .iter()
            .map(|rule| rule.description.as_str())
            .collect::<Vec<_>>(),
        ["Prefer concise labels when space is limited."]
    );
    assert_eq!(details.documentation.as_deref(), Some("Shows a button."));
    assert!(details.deprecation.is_none());
    assert_eq!(details.attachments[0].content, "<Button />");
    Ok(())
}

#[test]
fn discover_registry_details_combines_fenced_and_unfenced_jsdoc_examples() -> io::Result<()> {
    let details = discover_documented_button(
        r#"/**
 * @example
 * ```tsx
 * <Button label="Save" />
 *
 * <Button label="Cancel" />
 * ```
 * @example <Button label="Close" />
 *
 * <Button label="Exit" />
 */
export function Button() {
    return <button />;
}
"#,
    )?;

    assert_eq!(
        details.attachments[0].content,
        "<Button label=\"Save\" />\n\n<Button label=\"Cancel\" />\n<Button label=\"Close\" />\n<Button label=\"Exit\" />"
    );
    Ok(())
}

#[test]
fn discover_registry_details_uses_same_file_named_export_declarations() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        tempdir.path().join("package.json"),
        r#"{"name": "@acme/design-system"}"#,
    )?;
    fs::write(
        src.join("button.tsx"),
        r#"/** A button for important actions. */
function Button({ label }: { label: string }) {
    return <button>{label}</button>;
}

export { Button };
"#,
    )?;
    fs::write(
        src.join("controls.tsx"),
        r#"import { memo } from "react";

export { ArrowButton, MemoButton };

/** An arrow button. */
const ArrowButton = ({ label }: { label: string }) =>
    <button>{label}</button>;

/** A value shared by the controls. */
const defaultLabel = "OK",
    GroupedButton = ({ label }: { label: string }) =>
        <button>{label || defaultLabel}</button>;

/** A memoized button. */
const MemoButton = memo(ArrowButton);

export { GroupedButton };
"#,
    )?;
    fs::write(
        src.join("excluded.tsx"),
        r#"import { ImportedButton } from "../external";

function TypeButton() { return <button />; }
function InlineTypeButton() { return <button />; }
function RemoteButton() { return <button />; }
function AliasedButton() { return <button />; }
declare function AmbientButton(): React.JSX.Element;

export type { TypeButton };
export { type InlineTypeButton, ImportedButton, AmbientButton };
export { RemoteButton } from "../external";
export { AliasedButton as PublicButton };
"#,
    )?;
    fs::write(
        tempdir.path().join("external.tsx"),
        r#"export function ImportedButton() { return <button />; }
export function RemoteButton() { return <button />; }
"#,
    )?;

    let symbols = [
        "Button",
        "ArrowButton",
        "GroupedButton",
        "MemoButton",
        "TypeButton",
        "InlineTypeButton",
        "ImportedButton",
        "AmbientButton",
        "RemoteButton",
        "AliasedButton",
        "PublicButton",
    ];
    let components: Vec<_> = symbols
        .iter()
        .map(|symbol| {
            serde_json::json!({
                "id": format!("react.{}", symbol.to_ascii_lowercase()),
                "symbol": symbol,
                "package": "@acme/design-system"
            })
        })
        .collect();

    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": components
        }))
        .unwrap(),
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    assert_eq!(
        result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect::<Vec<_>>(),
        ["discover_export_unresolved", "discover_export_unresolved"]
    );
    let expected_declarations = [
        (
            "src/button.tsx",
            2,
            4,
            Some("A button for important actions."),
            "function Button({ label }: { label: string })",
        ),
        (
            "src/controls.tsx",
            6,
            7,
            Some("An arrow button."),
            "const ArrowButton = ({ label }: { label: string }) =>",
        ),
        (
            "src/controls.tsx",
            11,
            12,
            None,
            "GroupedButton = ({ label }: { label: string }) =>",
        ),
        (
            "src/controls.tsx",
            15,
            15,
            Some("A memoized button."),
            "({ label }: { label: string }) =>",
        ),
    ];
    let (local, excluded) = result
        .document
        .components
        .split_at(expected_declarations.len());
    for (component, (path, start_line, end_line, documentation, signature)) in
        local.iter().zip(expected_declarations)
    {
        let details = component.details.as_ref().unwrap();
        let mut expected = serde_json::json!({
            "status": "complete",
            "source_evidence": {
                "path": path,
                "start_line": start_line,
                "end_line": end_line
            },
            "signature": {
                "type_text": signature,
                "parameters": [{
                    "name": "label",
                    "type_text": "string",
                    "type_kind": "string",
                    "required": true
                }]
            }
        });
        if let Some(documentation) = documentation {
            expected["documentation"] = serde_json::json!(documentation);
        }
        assert_eq!(
            serde_json::to_value(details).unwrap(),
            expected,
            "{}",
            component.symbol
        );
    }

    let (public_alias, excluded) = excluded.split_last().unwrap();
    let alias_details = public_alias.details.as_ref().unwrap();
    assert_eq!(public_alias.symbol, "PublicButton");
    assert_eq!(
        alias_details.source_evidence.as_ref().unwrap().path,
        "src/excluded.tsx"
    );
    for component in excluded {
        let details = component.details.as_ref().unwrap();
        assert_eq!(
            details.status,
            wax_contract::RegistryExtractionStatus::Unavailable,
            "{}",
            component.symbol
        );
        assert!(details.source_evidence.is_none(), "{}", component.symbol);
        assert!(details.signature.is_none(), "{}", component.symbol);
        assert_eq!(details.field_gaps[0].field, "source_evidence");
    }

    Ok(())
}

#[test]
fn discover_registry_details_records_imported_props_package_without_a_gap() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("ImportedButton.tsx"),
        r#"import type { ImportedProps } from "@acme/ui";
export const ImportedButton = ({ size }: ImportedProps) => <button data-size={size} />;
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "imported", "symbol": "ImportedButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
                "path": "src/ImportedButton.tsx",
                "start_line": 2,
                "end_line": 2
            },
            "signature": {
                "type_text": "export const ImportedButton = ({ size }: ImportedProps) =>",
                "parameters": [{
                    "name": "props",
                    "type_text": "ImportedProps",
                    "package": "@acme/ui",
                    "required": true
                }]
            }
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_omits_unobserved_qualified_props_package() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("QualifiedButton.tsx"),
        r#"export const QualifiedButton = (props: React.HTMLAttributes<HTMLButtonElement>) => <button {...props} />;
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "qualified", "symbol": "QualifiedButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
                "path": "src/QualifiedButton.tsx",
                "start_line": 1,
                "end_line": 1
            },
            "signature": {
                "type_text": "export const QualifiedButton = (props: React.HTMLAttributes<HTMLButtonElement>) =>",
                "parameters": [{
                    "name": "props",
                    "type_text": "React.HTMLAttributes<HTMLButtonElement>",
                    "required": true
                }]
            }
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_decodes_string_literal_union_values() -> io::Result<()> {
    let details = discover_documented_button(
        r#"export function Button({ variant = 'primary' }: {
  variant?: 'primary' | 'secondary' | 'it\'s quoted' | "\u0071uiet";
}) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(
        parameter.allowed_values,
        ["primary", "secondary", "it's quoted", "quiet"]
    );
    assert_eq!(parameter.default.as_deref(), Some("'primary'"));
    Ok(())
}

#[test]
fn discover_registry_details_resolves_same_file_literal_union_alias() -> io::Result<()> {
    let details = discover_documented_button(
        r#"interface Props {
  variant?: Variant;
}
export function Button({ variant }: Props) {
  return <button data-variant={variant} />;
}
type Variant = 'primary' | 'secondary';"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(parameter.type_text.as_deref(), Some("Variant"));
    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_resolves_exported_literal_union_alias() -> io::Result<()> {
    let details = discover_documented_button(
        r#"export type Variant = "primary" | "secondary";
type Props = { variant: Variant };
export function Button({ variant }: Props) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_does_not_resolve_a_shadowing_generic_parameter() -> io::Result<()> {
    let details = discover_documented_button(
        r#"type Variant = 'primary' | 'secondary';
export function Button<Variant>({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_text.as_deref(), Some("Variant"));
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_resolves_relative_literal_union_alias() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { Variant } from './types';
export function Button({ variant }: { variant?: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[(
            "src/types.ts",
            "export type Variant = 'primary' | 'secondary';",
        )],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    assert_eq!(parameter.package, None);
    Ok(())
}

#[test]
fn discover_registry_details_resolves_javascript_specifier_to_typescript_source() -> io::Result<()>
{
    let details = discover_button_with_sources(
        r#"import type { Variant } from './types.js';
export function Button({ variant }: { variant?: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[(
            "src/types.ts",
            "export type Variant = 'primary' | 'secondary';",
        )],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_prefers_declaration_over_javascript_implementation() -> io::Result<()>
{
    let details = discover_button_with_sources(
        r#"import type { Variant } from './types';
export function Button({ variant }: { variant?: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[
            ("src/types.js", "export const Variant = 'runtime';"),
            (
                "src/types.d.ts",
                "export type Variant = 'primary' | 'secondary';",
            ),
        ],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_resolves_relative_directory_index_enum() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import { Variant } from './variants';
interface Props { variant: Variant }
export function Button({ variant }: Props) {
  return <button data-variant={variant} />;
}"#,
        &[(
            "src/variants/index.ts",
            "export enum Variant { Primary, Secondary }",
        )],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["Primary", "Secondary"]);
    assert_eq!(parameter.package, None);
    Ok(())
}

#[test]
fn discover_registry_details_follows_renamed_relative_import() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import { type Variant as V } from './types.ts';
export function Button({ variant }: { variant: V }) {
  return <button data-variant={variant} />;
}"#,
        &[(
            "src/types.ts",
            "export type Variant = 'primary' | 'secondary';",
        )],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    assert_eq!(parameter.type_text.as_deref(), Some("V"));
    assert_eq!(parameter.package, None);
    Ok(())
}

#[test]
fn discover_registry_details_resolves_one_named_enum_reexport() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { Variant } from './barrels/variants';
export function Button({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[
            (
                "src/barrels/variants.ts",
                "export type { Tone as Variant } from '../types';",
            ),
            (
                "src/types.ts",
                "export type Tone = 'primary' | 'secondary';",
            ),
        ],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    assert_eq!(parameter.package, None);
    Ok(())
}

#[test]
fn discover_registry_details_resolves_a_local_type_export_alias() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { Variant } from './types';
export function Button({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[(
            "src/types.ts",
            "type Tone = 'primary' | 'secondary'; export type { Tone as Variant };",
        )],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["primary", "secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_keeps_outside_root_import_opaque() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { Variant } from '../types';
export function Button({ variant }: { variant?: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[("types.ts", "export type Variant = 'primary' | 'secondary';")],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(
        serde_json::to_value(parameter).unwrap(),
        serde_json::json!({
            "name": "variant",
            "type_text": "Variant",
            "package": "../types",
            "required": false
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_resolves_declaration_file_enums() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { Variant } from './types';
import type { Size } from './sizes';
export function Button({ variant, size }: { variant: Variant; size: Size }) {
  return <button data-variant={variant} data-size={size} />;
}"#,
        &[
            (
                "src/types.d.ts",
                "export declare enum Variant { Primary, Secondary }",
            ),
            (
                "src/sizes/index.d.ts",
                "export type Size = 'small' | 'large';",
            ),
        ],
    )?;
    let parameters = details.signature.unwrap().parameters;

    assert_eq!(
        parameters[0].type_kind,
        Some(RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameters[0].allowed_values, ["Primary", "Secondary"]);
    assert_eq!(
        parameters[1].type_kind,
        Some(RegistryParameterTypeKind::Enum)
    );
    assert_eq!(parameters[1].allowed_values, ["small", "large"]);
    Ok(())
}

#[test]
fn discover_registry_details_accepts_ambient_consts_only_in_declaration_files() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let src = repo.path().join("src");
    fs::create_dir(&src)?;
    fs::write(
        src.join("Button.tsx"),
        r#"import type { Variant } from './variants';
export function Button({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    fs::write(
        src.join("variants.d.ts"),
        "export type Variant = 'primary' | 'secondary';\n\
         export const defaultVariant: Variant;",
    )?;
    fs::write(src.join("broken.d.ts"), "export const broken: ;")?;
    fs::write(src.join("implementation.ts"), "export const value: number;")?;

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [{"id": "button", "symbol": "Button"}]
        }))
        .unwrap(),
    })
    .expect("discover button");

    let parse_failure_paths: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "parse_failed")
        .map(|diagnostic| diagnostic.location.as_ref().unwrap().file.as_str())
        .collect();
    assert_eq!(
        parse_failure_paths,
        ["src/broken.d.ts", "src/implementation.ts"]
    );

    let signature = result.document.components[0]
        .details
        .as_ref()
        .and_then(|details| details.signature.as_ref())
        .expect("button signature");
    assert_eq!(
        signature.parameters[0].allowed_values,
        ["primary", "secondary"]
    );
    Ok(())
}

#[test]
fn discover_registry_details_ignores_damaged_relative_enum_targets() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { Variant } from './types';
export function Button({ variant }: { variant?: Variant }) {
  return <button data-variant={variant} />;
}"#,
        &[
            (
                "src/types.ts",
                "export type Variant = 'primary' | 'secondary'; const = ;",
            ),
            ("src/types/index.ts", "export enum Variant { WrongTarget }"),
        ],
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(
        serde_json::to_value(parameter).unwrap(),
        serde_json::json!({
            "name": "variant",
            "type_text": "Variant",
            "package": "./types",
            "required": false
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_keeps_imported_alias_opaque() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import type { Variant } from "@acme/types";
export function Button({ variant }: { variant?: Variant }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(
        serde_json::to_value(parameter).unwrap(),
        serde_json::json!({
            "name": "variant",
            "type_text": "Variant",
            "package": "@acme/types",
            "required": false
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_uses_enum_member_names() -> io::Result<()> {
    let details = discover_documented_button(
        r#"export enum Variant {
  Primary = "primary",
  Secondary = "secondary",
  "high-contrast" = "contrast",
}
export function Button({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(
        parameter.allowed_values,
        ["Primary", "Secondary", "high-contrast"]
    );
    Ok(())
}

#[test]
fn discover_registry_details_combines_merged_enum_declarations() -> io::Result<()> {
    let details = discover_documented_button(
        r#"enum Variant { Primary = 'primary' }
enum Variant { Secondary = 'secondary' }
export function Button({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let parameter = &details.signature.unwrap().parameters[0];

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, ["Primary", "Secondary"]);
    Ok(())
}

#[test]
fn discover_registry_details_reads_const_and_ambient_enums() -> io::Result<()> {
    let details = discover_documented_button(
        r#"const enum Size { Small, Large }
declare enum Tone { Quiet, Strong }
export function Button({ size, tone }: { size: Size; tone: Tone }) {
  return <button data-size={size} data-tone={tone} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    for (parameter, names) in signature
        .parameters
        .iter()
        .zip([["Small", "Large"], ["Quiet", "Strong"]])
    {
        assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
        assert_eq!(parameter.allowed_values, names);
    }
    assert_eq!(signature.parameters.len(), 2);
    Ok(())
}

#[test]
fn discover_registry_details_omits_enum_facts_for_union_with_undefined() -> io::Result<()> {
    let details = discover_documented_button(
        r#"type Variant = 'primary' | undefined;
export function Button({ variant }: { variant: Variant }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_omits_enum_facts_for_an_empty_string_value() -> io::Result<()> {
    let details = discover_documented_button(
        r#"export function Button({ variant }: { variant: '' | 'primary' }) {
  return <button data-variant={variant} />;
}"#,
    )?;
    let signature = details.signature.unwrap();
    let parameter = &signature.parameters[0];

    assert_eq!(parameter.type_text.as_deref(), Some("'' | 'primary'"));
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_omits_structured_kind_for_mixed_union() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("MixedButton.tsx"),
        r#"interface MixedButtonProps {
  tone: "strong" | CustomTone;
}
export function MixedButton({ tone }: MixedButtonProps) {
  return <button data-tone={tone} />;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "mixed", "symbol": "MixedButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
        serde_json::to_value(parameter).unwrap(),
        serde_json::json!({
            "name": "tone",
            "type_text": "\"strong\" | CustomTone",
            "required": true
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_deduplicates_enum_values() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("DuplicateButton.tsx"),
        r#"interface DuplicateButtonProps {
  tone: "strong" | "quiet" | "strong";
}
export function DuplicateButton({ tone }: DuplicateButtonProps) {
  return <button data-tone={tone} />;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "duplicate", "symbol": "DuplicateButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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

    assert_eq!(parameter.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(parameter.allowed_values, vec!["strong", "quiet"]);
    Ok(())
}

#[test]
fn discover_registry_details_does_not_classify_open_ended_template_literal_as_enum()
-> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("TemplateButton.tsx"),
        r#"interface TemplateButtonProps {
  size: `size-${string}` | "auto";
}
export function TemplateButton({ size }: TemplateButtonProps) {
  return <button data-size={size} />;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "template", "symbol": "TemplateButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
        parameter.type_text.as_deref(),
        Some("`size-${string}` | \"auto\"")
    );
    assert_eq!(parameter.type_kind, None);
    assert!(parameter.allowed_values.is_empty());
    Ok(())
}

#[test]
fn discover_registry_details_classifies_syntax_proven_parameter_kinds() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("FactButton.tsx"),
        r#"interface FactButtonProps {
  label: string;
  count: number;
  onPress: () => void;
  items: string[];
  pair: [string, number];
  settings: { compact: boolean };
  metadata: object;
}
export function FactButton(props: FactButtonProps) {
  return <button>{props.label}</button>;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "facts", "symbol": "FactButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
        parameters
            .iter()
            .map(|parameter| parameter.type_kind)
            .collect::<Vec<_>>(),
        vec![
            Some(RegistryParameterTypeKind::String),
            Some(RegistryParameterTypeKind::Number),
            Some(RegistryParameterTypeKind::Function),
            Some(RegistryParameterTypeKind::Collection),
            Some(RegistryParameterTypeKind::Collection),
            Some(RegistryParameterTypeKind::Object),
            Some(RegistryParameterTypeKind::Object),
        ]
    );
    Ok(())
}

#[test]
fn discover_registry_details_marks_inherited_props_partial() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("ExtendedButton.tsx"),
        r#"type Variant = 'primary' | 'secondary';
interface BaseProps {
  id: string;
}
export interface ExtendedProps extends BaseProps {
  label: string;
  variant?: Variant;
}
export function ExtendedButton({ label, variant }: ExtendedProps) {
  return <button data-variant={variant}>{label}</button>;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "extended", "symbol": "ExtendedButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let details = result.document.components[0].details.as_ref().unwrap();

    assert_eq!(
        serde_json::to_value(details).unwrap(),
        serde_json::json!({
            "status": "partial",
            "source_evidence": {
                "path": "src/ExtendedButton.tsx",
                "start_line": 9,
                "end_line": 11
            },
            "signature": {
                "type_text": "export function ExtendedButton({ label, variant }: ExtendedProps)",
                "parameters": [{
                    "name": "label",
                    "type_text": "string",
                    "required": true
                }, {
                    "name": "variant",
                    "type_text": "Variant",
                    "required": false
                }]
            },
            "field_gaps": [{
                "field": "signature.parameters",
                "reason": "props type `ExtendedProps` inherits fields that require type resolution"
            }]
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_enriches_only_explicitly_associated_tokens() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("tokens.ts"),
        "export const tokens = { color: { primary: '#fff' }, spacing: { sm: '4px' } };\n",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "tokens": [
            {
                "id": "color.primary",
                "key": "tokens.color.primary",
                "category": "color",
                "value": "#000",
                "metadata": {"sources": [{
                    "kind": "declaration",
                    "path": "src/tokens.ts",
                    "start_line": 1,
                    "end_line": 1,
                    "language": "react"
                }]}
            },
            {
                "id": "spacing.sm",
                "key": "tokens.spacing.sm",
                "category": "spacing",
                "value": "8px"
            }
        ]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
                "key": "tokens.color.primary",
                "category": "color",
                "value": "#000",
                "metadata": {"sources": [{
                    "kind": "declaration",
                    "path": "src/tokens.ts",
                    "start_line": 1,
                    "end_line": 1,
                    "language": "react"
                }]},
                "details": {
                    "status": "complete",
                    "source_evidence": {
                        "path": "src/tokens.ts",
                        "start_line": 1,
                        "end_line": 1
                    }
                }
            },
            {
                "id": "spacing.sm",
                "key": "tokens.spacing.sm",
                "category": "spacing",
                "value": "8px"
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
    fs::write(src.join("Broken.tsx"), "export const Broken = (")?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "broken",
            "symbol": "Broken",
            "details": {
                "status": "complete",
                "documentation": "Prior documentation",
                "source_evidence": {
                    "path": "src/Broken.tsx",
                    "start_line": 1,
                    "end_line": 1
                }
            }
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
                "path": "src/Broken.tsx",
                "start_line": 1,
                "end_line": 1
            }
        })
    );
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    Ok(())
}

#[test]
fn discover_registry_details_does_not_stale_unrelated_components_on_damage() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(src.join("Broken.tsx"), "export const Broken = (")?;
    fs::write(
        src.join("Intact.tsx"),
        "export function Intact() { return <span />; }",
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{
            "id": "other",
            "symbol": "Other",
            "details": {
                "status": "complete",
                "documentation": "Prior documentation",
                "source_evidence": {
                    "path": "src/Other.tsx",
                    "start_line": 1,
                    "end_line": 3
                }
            }
        }]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
fn discover_registry_details_extracts_inline_props_type_literal() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Inline.tsx"),
        r#"export function Inline({ label }: { label: string; optional?: boolean }) {
  return <button>{label}</button>;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "inline", "symbol": "Inline"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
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
                "path": "src/Inline.tsx",
                "start_line": 1,
                "end_line": 3
            },
            "signature": {
                "type_text": "export function Inline({ label }: { label: string; optional?: boolean })",
                "parameters": [
                    {
                        "name": "label",
                        "type_text": "string",
                        "type_kind": "string",
                        "required": true
                    },
                    {
                        "name": "optional",
                        "type_text": "boolean",
                        "type_kind": "boolean",
                        "required": false
                    }
                ]
            }
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_reads_forward_ref_generic_props() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import React from "react";
interface CardProps { size?: "1" | "2" }
export const Button = React.forwardRef<HTMLDivElement, CardProps>((props, ref) =>
  <div data-size={props.size} ref={ref} />
);
"#,
    )?;
    let signature = details.signature.unwrap();

    assert_eq!(
        signature.type_text.as_deref(),
        Some("export const Button = React.forwardRef<HTMLDivElement, CardProps>((props, ref) =>")
    );
    assert_eq!(
        serde_json::to_value(signature.parameters).unwrap(),
        serde_json::json!([{
            "name": "size",
            "type_text": "\"1\" | \"2\"",
            "type_kind": "enum",
            "allowed_values": ["1", "2"],
            "required": false
        }])
    );
    assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    Ok(())
}

#[test]
fn discover_registry_details_reads_react_function_component_annotations() -> io::Result<()> {
    for (import, annotation) in [
        (r#"import React from "react";"#, "React.FC"),
        (r#"import * as UI from "react";"#, "UI.FunctionComponent"),
        (r#"import { FC } from "react";"#, "FC"),
        (
            r#"import { FunctionComponent as Component } from "react";"#,
            "Component",
        ),
        (r#"import type { FC } from "react";"#, "FC"),
        (
            r#"import { type FunctionComponent } from "react";"#,
            "FunctionComponent",
        ),
    ] {
        let details = discover_documented_button(&format!(
            r#"{import}
type RootProps = {{ label: string }};
export const Button: {annotation}<RootProps> = (props) => <button>{{props.label}}</button>;
"#
        ))?;

        assert_eq!(
            serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
            serde_json::json!([{
                "name": "label", "type_text": "string", "type_kind": "string", "required": true
            }]),
            "{import} {annotation}"
        );
        assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    }
    Ok(())
}

#[test]
fn discover_registry_details_keeps_local_fc_props_through_memo() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { memo, type FC } from "react";
const Base: FC<{ label: string }> = ({ label = "Save" }) => <button>{label}</button>;
export const Button = memo(Base);
"#,
    )?;

    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([{
            "name": "label", "type_text": "string", "type_kind": "string",
            "default": "\"Save\"", "required": false
        }])
    );
    assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    Ok(())
}

#[test]
fn discover_registry_details_prefers_exported_fc_props_over_wrapped_component_props()
-> io::Result<()> {
    let details = discover_documented_button(
        r#"import { memo, type FC } from "react";
const Base: FC<{ label?: string }> = (props) => <button>{props.label}</button>;
export const Button: FC<{ label: string }> = memo(Base);
"#,
    )?;

    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([{
            "name": "label", "type_text": "string", "type_kind": "string", "required": true
        }])
    );
    assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    Ok(())
}

#[test]
fn discover_registry_details_keeps_inherited_gap_for_nested_forward_ref_props() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { forwardRef as withRef, memo } from "react";
interface BaseProps { id: string }
interface ButtonProps extends BaseProps { label: string }
export const Button = memo(withRef<HTMLButtonElement, ButtonProps>((props, ref) =>
  <button ref={ref}>{props.label}</button>
));
"#,
    )?;

    assert_eq!(details.status, RegistryExtractionStatus::Partial);
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([{"name": "label", "type_text": "string", "required": true}])
    );
    assert_eq!(
        serde_json::to_value(details.field_gaps).unwrap(),
        serde_json::json!([{
            "field": "signature.parameters",
            "reason": "props type `ButtonProps` inherits fields that require type resolution"
        }])
    );
    Ok(())
}

#[test]
fn discover_registry_details_prefers_parameter_annotations_to_props_fallbacks() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { forwardRef } from "react";
type OtherProps = { other: number };
export const Button = forwardRef<HTMLButtonElement, OtherProps>(
  ({ label = "Save" }: { label: string }, ref) => <button ref={ref}>{label}</button>
);
"#,
    )?;

    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([{
            "name": "label", "type_text": "string", "type_kind": "string",
            "default": "\"Save\"", "required": false
        }])
    );
    assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    Ok(())
}

#[test]
fn discover_registry_details_requires_a_react_value_import_for_forward_ref() -> io::Result<()> {
    for declaration in [
        "function forwardRef<T, P>(callback: (props: P) => unknown) { return callback; }",
        r#"import { forwardRef } from "other";"#,
        r#"import type { forwardRef } from "react";"#,
    ] {
        let details = discover_documented_button(&format!(
            r#"{declaration}
export const Button = forwardRef<HTMLButtonElement, {{ label: string }}>(
  (props) => <button>{{props.label}}</button>
);
"#
        ))?;
        assert!(details.signature.is_none(), "{declaration}");
    }
    Ok(())
}

#[test]
fn discover_registry_details_keeps_the_gap_without_a_proven_props_type() -> io::Result<()> {
    for (declaration, button) in [
        (
            r#"import { forwardRef } from "react";"#,
            "Button = forwardRef((props) => <button />)",
        ),
        (
            r#"import { memo } from "react";"#,
            "Button = memo<Props>((props) => <button />)",
        ),
        (
            r#"import type { FC } from "other";"#,
            "Button: FC<Props> = (props) => <button />",
        ),
        (
            "type FC<T> = (props: T) => unknown;",
            "Button: FC<Props> = (props) => <button />",
        ),
    ] {
        let details = discover_documented_button(&format!(
            r#"{declaration}
type Props = {{ label: string }};
export const {button};
"#
        ))?;
        assert!(details.signature.unwrap().parameters.is_empty(), "{button}");
        assert_eq!(
            serde_json::to_value(details.field_gaps).unwrap(),
            serde_json::json!([{
                "field": "signature.parameters",
                "reason": "the exported component has no direct props type annotation"
            }]),
            "{declaration} {button}"
        );
    }
    Ok(())
}

#[test]
fn discover_registry_details_reads_imported_forward_ref_props() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { forwardRef } from "react";
import type { ImportedProps } from "@acme/ui";
export const Button = forwardRef<HTMLButtonElement, ImportedProps>((props, ref) =>
  <button ref={ref} {...props} />
);
"#,
    )?;

    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([{
            "name": "props", "type_text": "ImportedProps", "package": "@acme/ui", "required": true
        }])
    );
    assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    Ok(())
}

#[test]
fn discover_registry_details_reads_fc_props_intersections() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import type React from "react";
type LabelProps = { label: string };
export const Button: React.FunctionComponent<LabelProps & { disabled?: boolean }> =
  (props) => <button disabled={props.disabled}>{props.label}</button>;
"#,
    )?;

    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "label", "type_text": "string", "type_kind": "string", "required": true},
            {"name": "disabled", "type_text": "boolean", "type_kind": "boolean", "required": false}
        ])
    );
    assert!(details.field_gaps.is_empty(), "{:?}", details.field_gaps);
    Ok(())
}

#[test]
fn discover_registry_details_extracts_memo_forward_ref_and_default_exports() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let src = tempdir.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("Wrapped.tsx"),
        r#"import React, { forwardRef, memo } from "react";

interface MemoProps {
  label: string;
}

function MemoBase({ label }: MemoProps) {
  return <button>{label}</button>;
}

export const MemoButton = memo(MemoBase);

export const RefInput = forwardRef(function RefInput(
  { value }: { value: string },
  _ref: React.Ref<HTMLInputElement>,
) {
  return <input value={value} />;
});

export default function DefaultPanel({ title }: { title: string }) {
  return <aside>{title}</aside>;
}
"#,
    )?;
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [
            {"id": "memo", "symbol": "MemoButton"},
            {"id": "ref", "symbol": "RefInput"},
            {"id": "default", "symbol": "DefaultPanel"}
        ]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: tempdir.path().to_string_lossy().into_owned(),
        roots: vec!["src".to_owned()],
        registry,
    };

    let result = discover_registry_details(&request).expect("rich discover should succeed");
    let by_symbol = |symbol: &str| {
        result
            .document
            .components
            .iter()
            .find(|component| component.symbol == symbol)
            .and_then(|component| component.details.as_ref())
            .expect("component should be enriched")
    };

    let memo = by_symbol("MemoButton");
    assert_eq!(
        memo.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    assert_eq!(
        memo.signature
            .as_ref()
            .map(|signature| signature.parameters.len()),
        Some(1)
    );
    assert_eq!(
        memo.signature.as_ref().and_then(|signature| {
            signature
                .parameters
                .iter()
                .find(|parameter| parameter.name == "label")
                .and_then(|parameter| parameter.type_text.as_deref())
        }),
        Some("string")
    );

    let ref_input = by_symbol("RefInput");
    assert_eq!(
        ref_input.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    assert_eq!(
        ref_input.signature.as_ref().and_then(|signature| {
            signature
                .parameters
                .iter()
                .find(|parameter| parameter.name == "value")
                .and_then(|parameter| parameter.type_text.as_deref())
        }),
        Some("string")
    );

    let default_panel = by_symbol("DefaultPanel");
    assert_eq!(
        default_panel.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    assert_eq!(
        default_panel.signature.as_ref().and_then(|signature| {
            signature
                .parameters
                .iter()
                .find(|parameter| parameter.name == "title")
                .and_then(|parameter| parameter.type_text.as_deref())
        }),
        Some("string")
    );
    Ok(())
}

#[test]
fn discover_registry_details_is_idempotent_on_clean_reruns() {
    let repo_root = fixture_root();
    let registry: RegistryDocument = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "components": [{"id": "rich", "symbol": "RichButton"}]
    }))
    .unwrap();
    let request = DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo_root.to_string_lossy().into_owned(),
        roots: vec!["design-system/src".to_owned()],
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
fn discover_registry_symbols_emits_exported_public_components() {
    let root = fixture_root().join("design-system/src");

    let result =
        discover_registry_symbols(&fixture_root(), &[root]).expect("discover should succeed");

    assert_eq!(
        result.symbols(),
        vec![
            "Button".to_owned(),
            "Card".to_owned(),
            "Dialog".to_owned(),
            "MemoButton".to_owned(),
            "TextInput".to_owned(),
        ]
    );
}

#[test]
fn react_language_discover_resolves_repo_relative_roots() {
    let repo_root = fixture_root();
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: 1,
        language_id: "react".try_into().unwrap(),
        repo_root: repo_root.to_string_lossy().to_string(),
        roots: vec!["design-system/src".to_owned()],
    };

    let result = ReactLanguage::new()
        .discover(&request)
        .expect("discover should succeed");

    assert!(result.diagnostics.is_empty());
    assert!(result.symbols().contains(&"Button".to_owned()));
    assert_eq!(
        result
            .components
            .iter()
            .find(|component| component.symbol == "Button")
            .and_then(|component| component.package.as_deref()),
        Some("@acme/design-system")
    );
    assert!(!result.symbols().contains(&"PrivateBadge".to_owned()));
    assert!(!result.symbols().contains(&"lowerBadge".to_owned()));
    assert!(!result.symbols().contains(&"notComponent".to_owned()));
    assert!(!result.symbols().contains(&"FactoryMemo".to_owned()));
    assert!(!result.symbols().contains(&"FactoryRef".to_owned()));
}

#[test]
fn missing_root_fails() {
    let missing = fixture_root().join("missing");

    let err = discover_registry_symbols(&fixture_root(), &[missing])
        .expect_err("missing root should fail");

    assert!(err.to_string().contains("discovery root does not exist"));
}

#[test]
fn parse_failures_are_skipped_with_diagnostics() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let broken_file = tempdir.path().join("Broken.tsx");
    fs::write(&broken_file, "export const Broken = (")?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should continue after parse failure");

    assert!(result.symbols().is_empty());
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    assert_eq!(
        result.diagnostics[0]
            .location
            .as_ref()
            .map(|location| location.file.as_str()),
        Some("Broken.tsx")
    );
    Ok(())
}

#[test]
fn parse_failures_do_not_block_symbols_from_other_files() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    fs::write(
        tempdir.path().join("Button.tsx"),
        "export function Button() { return <button />; }",
    )?;
    fs::write(tempdir.path().join("Broken.tsx"), "export const Broken = (")?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should continue after parse failure");

    assert_eq!(result.symbols(), vec!["Button".to_owned()]);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "parse_failed");
    Ok(())
}

#[test]
fn discover_detects_chained_memo_forward_ref_exports() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    fs::write(
        tempdir.path().join("Wrapped.tsx"),
        r#"
        import { forwardRef, memo } from "react";

        export const ChainedInput = memo(forwardRef(function ChainedInput() {
            return <input />;
        }));
        "#,
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should succeed");

    assert_eq!(result.symbols(), vec!["ChainedInput".to_owned()]);
    Ok(())
}

#[test]
fn discover_detects_default_chained_memo_forward_ref_exports() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    fs::write(
        tempdir.path().join("DefaultWrapped.tsx"),
        r#"
        import { forwardRef, memo } from "react";

        export default memo(forwardRef(function DefaultChainedInput() {
            return <input />;
        }));
        "#,
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should succeed");

    assert_eq!(result.symbols(), vec!["DefaultChainedInput".to_owned()]);
    Ok(())
}

#[test]
fn discover_detects_default_forward_ref_exports() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    fs::write(
        tempdir.path().join("DefaultInput.tsx"),
        r#"
        import { forwardRef } from "react";

        export default forwardRef(function DefaultInput() {
            return <input />;
        });
        "#,
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should succeed");

    assert_eq!(result.symbols(), vec!["DefaultInput".to_owned()]);
    Ok(())
}

#[test]
fn discover_uses_the_alias_for_a_named_export_without_a_barrel() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    fs::write(
        tempdir.path().join("Button.tsx"),
        r#"
        function Button() {
            return <button />;
        }

        export { Button as Alias };
        "#,
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[tempdir.path().to_path_buf()])
        .expect("discover should succeed");

    assert_eq!(result.symbols(), ["Alias"]);
    Ok(())
}

#[test]
fn invalid_language_id_fails() {
    let request = DiscoverRequest {
        request_type: DiscoverRequestType::Discover,
        api_version: 1,
        language_id: "compose".try_into().unwrap(),
        repo_root: fixture_root().to_string_lossy().to_string(),
        roots: vec!["design-system/src".to_owned()],
    };

    let err = ReactLanguage::new()
        .discover(&request)
        .expect_err("wrong language should fail");

    assert!(err.to_string().contains("invalid react language id"));
}

#[test]
fn discover_merges_symbols_from_multiple_roots_with_per_package_metadata() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let pkg_a = tempdir.path().join("packages/pkg-a");
    let pkg_b = tempdir.path().join("packages/pkg-b");
    let root_a = pkg_a.join("src");
    let root_b = pkg_b.join("src");
    fs::create_dir_all(&root_a)?;
    fs::create_dir_all(&root_b)?;
    fs::write(pkg_a.join("package.json"), r#"{"name":"@acme/pkg-a"}"#)?;
    fs::write(pkg_b.join("package.json"), r#"{"name":"@acme/pkg-b"}"#)?;
    fs::write(
        root_a.join("Alpha.tsx"),
        "export function Alpha() { return <a />; }",
    )?;
    fs::write(
        root_b.join("Beta.tsx"),
        "export function Beta() { return <b />; }",
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[root_a, root_b])
        .expect("discover should succeed");

    assert_eq!(
        result.symbols(),
        vec!["Alpha".to_owned(), "Beta".to_owned()]
    );
    let package_for = |symbol: &str| {
        result
            .components
            .iter()
            .find(|component| component.symbol == symbol)
            .and_then(|component| component.package.as_deref())
    };
    assert_eq!(package_for("Alpha"), Some("@acme/pkg-a"));
    assert_eq!(package_for("Beta"), Some("@acme/pkg-b"));
    assert!(result.diagnostics.is_empty());
    Ok(())
}

#[test]
fn discover_omits_package_when_symbol_appears_in_multiple_npm_packages() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let pkg_a = tempdir.path().join("packages/pkg-a");
    let pkg_b = tempdir.path().join("packages/pkg-b");
    let root_a = pkg_a.join("src");
    let root_b = pkg_b.join("src");
    fs::create_dir_all(&root_a)?;
    fs::create_dir_all(&root_b)?;
    fs::write(pkg_a.join("package.json"), r#"{"name":"@acme/pkg-a"}"#)?;
    fs::write(pkg_b.join("package.json"), r#"{"name":"@acme/pkg-b"}"#)?;
    fs::write(
        root_a.join("Shared.tsx"),
        "export function Shared() { return <a />; }",
    )?;
    fs::write(
        root_b.join("Shared.tsx"),
        "export function Shared() { return <b />; }",
    )?;

    let result = discover_registry_symbols(tempdir.path(), &[root_a, root_b])
        .expect("discover should succeed");

    assert_eq!(result.symbols(), vec!["Shared".to_owned()]);
    assert_eq!(
        result
            .components
            .iter()
            .find(|component| component.symbol == "Shared")
            .and_then(|component| component.package.as_deref()),
        None
    );
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "discover_package_conflict");
    Ok(())
}

#[test]
fn discover_skips_excluded_source_files() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let root = tempdir.path().join("src");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("Button.tsx"),
        "export function Button() { return <button />; }",
    )?;
    fs::write(
        root.join("Button.test.tsx"),
        "export function ButtonTest() { return <button />; }",
    )?;
    fs::write(
        root.join("Card.stories.tsx"),
        "export function CardStory() { return <section />; }",
    )?;

    let result =
        discover_registry_symbols(tempdir.path(), &[root]).expect("discover should succeed");

    assert_eq!(result.symbols(), vec!["Button".to_owned()]);
    Ok(())
}

#[test]
fn discover_only_recognizes_memo_imported_from_react() -> io::Result<()> {
    let result = discover_files(
        &["src"],
        &[
            (
                "src/memo.tsx",
                r#"
                import { memo } from "react";
                function Base() { return <button />; }
                export const MemoButton = memo(Base);
            "#,
            ),
            (
                "src/fake-memo.tsx",
                r#"
                function memo(component) { return component; }
                function Base() { return <button />; }
                export const FakeMemo = memo(Base);
            "#,
            ),
        ],
    )?;
    assert_eq!(result.symbols(), ["MemoButton"]);
    Ok(())
}

#[test]
fn discover_skips_barrel_only_roots_without_implementation_files() -> io::Result<()> {
    let tempdir = tempfile::tempdir()?;
    let root = tempdir.path().join("src");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("index.ts"),
        r#"export { Button } from "./components";"#,
    )?;

    let result =
        discover_registry_symbols(tempdir.path(), &[root]).expect("discover should succeed");

    assert!(result.symbols().is_empty());
    Ok(())
}

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/discover")
}

#[test]
fn discover_prefers_the_root_index_and_keeps_loose_roots_independent() -> io::Result<()> {
    let result = discover_files(
        &["src", "src", "src/nested", "loose"],
        &[
            (
                "src/index.tsx",
                "export function Public() { return <p />; }",
            ),
            (
                "src/index.jsx",
                "export function LowerPriority() { return <p />; }",
            ),
            (
                "src/internal.tsx",
                "export function Internal() { return <p />; }",
            ),
            (
                "src/nested/index.tsx",
                "export function Nested() { return <p />; }",
            ),
            (
                "loose/button.tsx",
                "export function Loose() { return <p />; }",
            ),
        ],
    )?;

    assert_eq!(result.symbols(), ["Loose", "Nested", "Public"]);
    Ok(())
}

#[test]
fn discover_uses_the_in_scope_package_entry_across_roots() -> io::Result<()> {
    let result = discover_files(
        &["a/src", "a/other", "b/src", "b/other"],
        &[
            (
                "a/package.json",
                r#"{"name":"ui","exports":{".":{"import":"./dist/index.js","source":"./src/public.tsx"},"./other":"./other/internal.tsx"},"source":"./src/index.tsx"}"#,
            ),
            (
                "a/src/public.tsx",
                "export function Public() { return <p />; }",
            ),
            (
                "a/src/index.tsx",
                "export function InternalIndex() { return <p />; }",
            ),
            (
                "a/other/internal.tsx",
                "export function Internal() { return <p />; }",
            ),
            (
                "a/dist/index.js",
                "export function Built() { return <p />; }",
            ),
            (
                "b/package.json",
                r#"{"name":"ui","main":"./dist/index.js"}"#,
            ),
            (
                "b/src/index.tsx",
                "export function SeparateIndex() { return <p />; }",
            ),
            (
                "b/src/internal.tsx",
                "export function SeparateInternal() { return <p />; }",
            ),
            (
                "b/other/loose.tsx",
                "export function Loose() { return <p />; }",
            ),
        ],
    )?;

    assert_eq!(result.symbols(), ["Loose", "Public", "SeparateIndex"]);
    assert!(
        result
            .components
            .iter()
            .all(|entry| entry.package.as_deref() == Some("ui"))
    );
    Ok(())
}

#[test]
fn discover_follows_public_aliases_to_value_declarations() -> io::Result<()> {
    let result = discover_files(
        &["src"],
        &[
            (
                "src/index.ts",
                r#"
                export { LocalButton as Button, default as Icon } from "./controls";
                export { Fallback as default } from "./fallback";
                import { LocalButton as Imported } from "./controls";
                export { Imported as Action };
            "#,
            ),
            (
                "src/controls.tsx",
                r#"
                function implementation() { return <button />; }
                export { implementation as LocalButton };
                export default function InternalIcon() { return <svg />; }
            "#,
            ),
            (
                "src/fallback.tsx",
                r#"
                import { memo } from "react";
                export function Fallback() { return <button />; }
                export default memo(function UnrelatedDefault() { return <p />; });
                "#,
            ),
        ],
    )?;

    assert_eq!(result.symbols(), ["Action", "Button", "Fallback", "Icon"]);
    Ok(())
}

#[test]
fn discover_follows_nested_stars_and_namespaces_through_js_specifiers() -> io::Result<()> {
    let result = discover_files(
        &["src"],
        &[
            (
                "src/index.ts",
                r#"
                export * as Dialog from "./dialog.js";
                import * as Controls from "./controls.jsx";
                export { Controls };
            "#,
            ),
            ("src/dialog.ts", r#"export * from "./middle";"#),
            ("src/middle.ts", r#"export * from "./panel";"#),
            (
                "src/panel.tsx",
                r#"
                function DialogRoot() { return <dialog />; }
                export { DialogRoot as Root };
                export default function StarDefault() { return <p />; }
            "#,
            ),
            (
                "src/controls.tsx",
                "export function Button() { return <p />; }",
            ),
            (
                "src/internal.tsx",
                "export function BaseButton() { return <p />; }",
            ),
        ],
    )?;

    assert_eq!(result.symbols(), ["Controls.Button", "Dialog.Root"]);
    assert!(result.diagnostics.is_empty());
    Ok(())
}

#[test]
fn discover_omits_ambiguous_star_exports_and_resolves_cycles_by_origin() -> io::Result<()> {
    let result = discover_files(
        &["src"],
        &[
            (
                "src/index.ts",
                r#"
                export * from "./a";
                export * from "./b";
                export { Winner } from "./a";
                export { Cycle } from "./a";
                export { Conflict as NestedConflict } from "./nested";
            "#,
            ),
            (
                "src/a.tsx",
                r#"
                export * from "./index";
                export { Cycle } from "./index";
                export { Shared } from "./shared";
                export function Conflict() { return <a />; }
                export function Winner() { return <a />; }
            "#,
            ),
            (
                "src/b.tsx",
                r#"
                export { Shared } from "./shared";
                export function Conflict() { return <b />; }
                export function Winner() { return <b />; }
            "#,
            ),
            (
                "src/nested.ts",
                r#"export * from "./a"; export * from "./b";"#,
            ),
            (
                "src/shared.tsx",
                "export function Shared() { return <p />; }",
            ),
        ],
    )?;

    assert_eq!(result.symbols(), ["Shared", "Winner"]);
    assert!(result.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "discover_export_ambiguous" && diagnostic.message.contains("Conflict")
    }));
    Ok(())
}

#[test]
fn discover_reports_broken_local_edges_and_skips_external_and_type_exports() -> io::Result<()> {
    let result = discover_files(
        &["src"],
        &[
            (
                "src/index.ts",
                r#"
                export { Broken } from "./broken.js";
                export { Missing } from "./values";
                export * from "./absent";
                export { Outside } from "../outside";
                export { External } from "external";
                export type { TypeOnly } from "./type-only";
                export { type InlineTypeOnly, Visible } from "./values";
            "#,
            ),
            ("src/broken.tsx", "export const Broken = ("),
            (
                "src/values.tsx",
                r#"
                export function InlineTypeOnly() { return <p />; }
                export function Visible() { return <p />; }
            "#,
            ),
            ("outside.tsx", "export function Outside() { return <p />; }"),
        ],
    )?;

    assert_eq!(result.symbols(), ["Visible"]);
    let diagnostics: Vec<_> = result
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.code.as_str(),
                diagnostic.location.as_ref().unwrap().file.as_str(),
            )
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            ("parse_failed", "src/broken.tsx"),
            ("discover_export_unresolved", "src/index.ts"),
            ("discover_export_unresolved", "src/index.ts"),
            ("discover_export_unresolved", "src/index.ts"),
            ("discover_export_unresolved", "src/index.ts"),
        ]
    );
    assert!(result.diagnostics[1].message.contains("src/broken.tsx"));
    assert!(result.diagnostics[2].message.contains("Missing"));
    Ok(())
}

#[test]
fn discover_registry_details_uses_the_public_publisher_and_implementation_evidence()
-> io::Result<()> {
    let result = details_for_files(
        &["publisher/src", "implementation/src"],
        &[
            ("publisher/package.json", r#"{"name":"publisher"}"#),
            (
                "publisher/src/index.ts",
                r#"export * as Dialog from "../../implementation/src/dialog.js";"#,
            ),
            (
                "implementation/package.json",
                r#"{"name":"implementation"}"#,
            ),
            (
                "implementation/src/dialog.tsx",
                r#"/** Controls the dialog. */
function DialogRoot({ modal = true }: { modal?: boolean }) {
    return <dialog open={modal} />;
}
export { DialogRoot as Root };
"#,
            ),
        ],
        serde_json::json!([{"id":"dialog-root","symbol":"Dialog.Root","package":"publisher"}]),
    )?;

    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(
        serde_json::to_value(details).unwrap(),
        serde_json::json!({
            "status": "complete",
            "source_evidence": {
                "path": "implementation/src/dialog.tsx",
                "start_line": 2,
                "end_line": 4
            },
            "documentation": "Controls the dialog.",
            "signature": {
                "type_text": "function DialogRoot({ modal = true }: { modal?: boolean })",
                "parameters": [{
                    "name": "modal", "type_text": "boolean", "type_kind": "boolean",
                    "default": "true", "required": false
                }]
            }
        })
    );
    Ok(())
}

#[test]
fn discover_registry_details_falls_back_to_unique_direct_exports() -> io::Result<()> {
    let files = [
        ("src/index.ts", "export {};"),
        (
            "src/one.tsx",
            r#"
                export function Curated() { return <p />; }
                export function Duplicate() { return <p />; }
            "#,
        ),
        (
            "src/two.tsx",
            "export function Duplicate() { return <aside />; }",
        ),
    ];
    assert!(discover_files(&["src"], &files)?.symbols().is_empty());
    let result = details_for_files(
        &["src"],
        &files,
        serde_json::json!([
            {"id":"curated","symbol":"Curated"},
            {"id":"duplicate","symbol":"Duplicate"}
        ]),
    )?;

    let evidence: Vec<_> = result
        .document
        .components
        .iter()
        .map(|component| {
            component
                .details
                .as_ref()
                .unwrap()
                .source_evidence
                .as_ref()
                .map(|source| source.path.as_str())
        })
        .collect();
    assert_eq!(evidence, [Some("src/one.tsx"), None]);
    Ok(())
}

#[test]
fn discover_registry_details_attaches_evidence_for_a_renamed_default_class() -> io::Result<()> {
    let result = details_for_files(
        &["src"],
        &[
            (
                "src/index.ts",
                r#"export { default as Card } from "./card";"#,
            ),
            (
                "src/card.tsx",
                "/** Shows card content. */\nexport default class { render() { return <article />; } }",
            ),
        ],
        serde_json::json!([{"id": "card", "symbol": "Card"}]),
    )?;

    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(
        details.documentation.as_deref(),
        Some("Shows card content.")
    );
    let evidence = details.source_evidence.as_ref().unwrap();
    assert_eq!(
        (evidence.path.as_str(), evidence.start_line),
        ("src/card.tsx", Some(2))
    );
    Ok(())
}

fn details_for_files(
    roots: &[&str],
    files: &[(&str, &str)],
    components: serde_json::Value,
) -> io::Result<wax_lang_api::DiscoverRegistryResult> {
    let repo = tempfile::tempdir()?;
    write_sources(repo.path(), files)?;
    Ok(discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo.path().to_string_lossy().into_owned(),
        roots: roots.iter().map(|root| (*root).to_owned()).collect(),
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": components
        }))
        .unwrap(),
    })
    .expect("rich discover should succeed"))
}

fn discover_files(
    roots: &[&str],
    files: &[(&str, &str)],
) -> io::Result<wax_lang_react::DiscoverSymbolsResult> {
    let repo = tempfile::tempdir()?;
    write_sources(repo.path(), files)?;
    Ok(ReactLanguage::new()
        .discover(&DiscoverRequest {
            request_type: DiscoverRequestType::Discover,
            api_version: WIRE_API_VERSION,
            language_id: "react".try_into().unwrap(),
            repo_root: repo.path().to_string_lossy().into_owned(),
            roots: roots.iter().map(|root| (*root).to_owned()).collect(),
        })
        .expect("discover should succeed"))
}

fn write_sources(root: &std::path::Path, files: &[(&str, &str)]) -> io::Result<()> {
    for (path, source) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, source)?;
    }
    Ok(())
}

#[test]
fn discover_registry_symbols_bounds_shared_star_export_traversal() -> io::Result<()> {
    let repo = tempfile::tempdir()?;
    let src = repo.path().join("src");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("button.tsx"),
        "export function Button() { return <button />; }\n",
    )?;

    let mut previous_a = "./button".to_owned();
    let mut previous_b = "./button".to_owned();
    for layer in 0..20 {
        let a = format!("layer-{layer}-a");
        let b = format!("layer-{layer}-b");
        fs::write(
            src.join(format!("{a}.ts")),
            format!("export * from '{previous_a}';\nexport * from '{previous_b}';\n"),
        )?;
        fs::write(
            src.join(format!("{b}.ts")),
            format!("export * from '{previous_a}';\nexport * from '{previous_b}';\n"),
        )?;
        previous_a = format!("./{a}");
        previous_b = format!("./{b}");
    }
    fs::write(
        src.join("index.ts"),
        format!("export * from '{previous_a}';\nexport * from '{previous_b}';\n"),
    )?;

    let started = std::time::Instant::now();
    let result = ReactLanguage::new()
        .discover(&DiscoverRequest {
            request_type: DiscoverRequestType::Discover,
            api_version: WIRE_API_VERSION,
            language_id: "react".try_into().unwrap(),
            repo_root: repo.path().to_string_lossy().into_owned(),
            roots: vec!["src".to_owned()],
        })
        .expect("discovery should complete");

    assert_eq!(result.symbols(), vec!["Button"]);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "shared star-export graph took {:?}",
        started.elapsed()
    );
    Ok(())
}

#[test]
fn discovers_literal_palettes_through_public_exports_in_package_order() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    for (path, source) in [
        (
            "a/package.json",
            r#"{"name":"@example/colors","exports":"./src/index.ts"}"#,
        ),
        (
            "a/src/index.ts",
            r#"
export * from './palette.js';
export { blue as renamed } from './palette.js';
export * as theme from './palette.js';
export * from './left';
export * from './right';
"#,
        ),
        (
            "a/src/palette.ts",
            r#"const privatePalette = { hidden: '#aaa' };
export const blue = ({
  blue9: '#0090ff',
  'alpha': '#0090ff80',
  wide: 'color(display-p3 0 .5 1)',
  wideAlpha: 'color(display-p3 0.1 0.5 1 / .25)',
  invalidHex: '#abcde',
  invalidChannel: 'color(display-p3 0 1.01 1)',
  invalidAlpha: 'color(display-p3 0 1 1 / NaN)',
  dynamic: privatePalette.hidden
} as const) satisfies Record<string, string>;
export let mutable = { color: '#aaa' };
export const spread = { ...blue, color: '#aaa' };
export const computed = { ['color']: '#aaa' };
export const duplicate = { color: '#aaa', 'color': '#bbb' };
export const method = { color: '#aaa', value() {} };
const color = '#aaa';
export const shorthand = { color, other: '#bbb' };
export const cast = <Record<string, string>>{ color: '#abcd' };
"#,
        ),
        ("a/src/loose.ts", "export const hidden = { color: '#abc' };"),
        (
            "a/src/left.ts",
            "export const ambiguous = { color: '#abc' };",
        ),
        (
            "a/src/right.ts",
            "export const ambiguous = { color: '#def' };",
        ),
        ("b/package.json", r#"{"name":"other-colors"}"#),
        ("b/src/index.ts", "export const blue = { blue9: '#123' };"),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, source)?;
    }
    let mut request = palette_request(root, &["a/src", "b/src"]);
    let result = discover_registry_details(&request).unwrap();
    let mut expected = Vec::new();
    for prefix in ["blue", "renamed", "theme.blue"] {
        for (key, value, line) in [
            ("alpha", "#0090ff80", 4),
            ("blue9", "#0090ff", 3),
            ("wide", "color(display-p3 0 .5 1)", 5),
            ("wideAlpha", "color(display-p3 0.1 0.5 1 / .25)", 6),
        ] {
            expected.push((
                format!("token:@example/colors#{prefix}.{key}"),
                value,
                "a/src/palette.ts",
                line,
            ));
        }
    }
    for key in ["cast.color", "theme.cast.color"] {
        expected.push((
            format!("token:@example/colors#{key}"),
            "#abcd",
            "a/src/palette.ts",
            19,
        ));
    }
    expected.push((
        "token:other-colors#blue.blue9".to_owned(),
        "#123",
        "b/src/index.ts",
        1,
    ));
    expected.sort_unstable();
    let observed = result
        .document
        .tokens
        .iter()
        .map(|token| {
            let details = token.details.as_ref().unwrap();
            let evidence = details.source_evidence.as_ref().unwrap();
            assert_eq!(
                details.extra["discovered_literal_value"],
                token.value.as_deref().unwrap()
            );
            assert_eq!(evidence.start_line, evidence.end_line);
            (
                token.id.clone(),
                token.value.as_deref().unwrap(),
                evidence.path.as_str(),
                evidence.start_line.unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(observed, expected);
    assert!(result.document.components.is_empty());
    request.roots.reverse();
    assert_eq!(
        discover_registry_details(&request).unwrap().document,
        result.document
    );
    Ok(())
}

#[test]
fn discovers_numeric_and_named_shades_with_property_evidence() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::write(root.join("package.json"), r#"{"name":"colors"}"#)?;
    fs::write(
        root.join("index.ts"),
        r#"export const named = { light: '#000' };
export const indexed = {
  500:
    '#123456',
  A100: '#654321',
  0x64: '#abc',
  '0500': '#def',
};
export const duplicate = { 5e2: '#aaa', '500': '#bbb' };
export const computed = { 500: '#aaa', [shade]: '#bbb' };
export const fractional = { 5.5: '#aaa', 500: '#bbb' };
"#,
    )?;

    let result = discover_registry_details(&palette_request(root, &["."])).unwrap();
    let shades: Vec<_> = result
        .document
        .tokens
        .iter()
        .map(|token| {
            let evidence = token
                .details
                .as_ref()
                .unwrap()
                .source_evidence
                .as_ref()
                .unwrap();
            assert_eq!(token.package.as_deref(), Some("colors"));
            assert_eq!(token.category, wax_contract::TokenCategory::Color);
            assert_eq!(evidence.path, "index.ts");
            (
                token.key.as_str(),
                token.id.as_str(),
                token.value.as_deref().unwrap(),
                evidence.start_line.unwrap(),
                evidence.end_line.unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shades,
        [
            ("indexed.0500", "token:colors#indexed.0500", "#def", 7, 7),
            ("indexed.100", "token:colors#indexed.100", "#abc", 6, 6),
            ("indexed.500", "token:colors#indexed.500", "#123456", 3, 4),
            ("indexed.A100", "token:colors#indexed.A100", "#654321", 5, 5),
            ("named.light", "token:colors#named.light", "#000", 1, 1),
        ]
    );
    Ok(())
}

#[test]
fn discovers_wrapped_palette_tuples_at_their_original_indices() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::write(root.join("package.json"), r#"{"name":"colors"}"#)?;
    fs::write(
        root.join("index.ts"),
        r#"export const tuple = ['#abc', '#def'] as const;
export const sparse = ([
  ,
  '#123',
  42,
  '#456',
] as const) satisfies readonly unknown[];
export const spread = ['#aaa', ...tuple, '#bbb'];
"#,
    )?;

    let result = discover_registry_details(&palette_request(root, &["."])).unwrap();
    let shades: Vec<_> = result
        .document
        .tokens
        .iter()
        .map(|token| {
            let evidence = token
                .details
                .as_ref()
                .unwrap()
                .source_evidence
                .as_ref()
                .unwrap();
            assert_eq!(evidence.path, "index.ts");
            assert_eq!(evidence.start_line, evidence.end_line);
            (
                token.id.as_str(),
                token.value.as_deref().unwrap(),
                evidence.start_line.unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shades,
        [
            ("token:colors#sparse.1", "#123", 4),
            ("token:colors#sparse.3", "#456", 6),
            ("token:colors#tuple.0", "#abc", 1),
            ("token:colors#tuple.1", "#def", 1),
        ]
    );
    Ok(())
}

#[test]
fn unscoped_palette_discovery_preserves_legacy_bracket_keys() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::write(
        root.join("index.ts"),
        "export const tuple = ['#abc'] as const;\n",
    )?;
    let mut request = palette_request(root, &["."]);
    request.registry = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "tokens": [{"id": "legacy-tuple", "key": "tuple[0]", "category": "color"}]
    }))?;
    let discovered = discover_registry_details(&request).expect("discover unscoped palette");
    let palette_token = discovered
        .document
        .tokens
        .iter()
        .find(|token| token.id == "token:tuple.0")
        .expect("palette token should be discovered");
    assert_eq!(palette_token.key, "tuple.0");
    fs::write(
        root.join("registry.json"),
        serde_json::to_vec(&discovered.document)?,
    )?;
    fs::write(
        root.join("App.tsx"),
        "import { tuple } from './index';\nexport const App = () => <div style={{ color: tuple[0] }} />;\n",
    )?;

    let facts = ReactLanguage::new()
        .scan(&wax_lang_api::ScanRequest {
            request_type: wax_lang_api::ScanRequestType::Scan,
            api_version: WIRE_API_VERSION,
            language_id: "react".try_into().unwrap(),
            repo_root: root.display().to_string(),
            snapshot_id: "unscoped-palette-legacy-key".to_owned(),
            config: serde_json::from_value(serde_json::json!({
                "registry": "registry.json",
                "roots": ["."]
            }))
            .unwrap(),
        })
        .expect("discovered registry should scan despite legacy exact key");

    assert_eq!(facts.counts.tokens.token_references_by_category.color, 1);
    assert_eq!(facts.token_sites[0].token_id, "legacy-tuple");
    Ok(())
}

#[test]
fn duplicate_palette_observations_from_root_entries_are_deduplicated() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::create_dir(root.join("src"))?;
    fs::write(
        root.join("src/palette.ts"),
        "export const blue = { blue9: '#0090ff' };",
    )?;
    fs::write(
        root.join("src/barrel.ts"),
        "export { blue } from './palette';",
    )?;
    let request = palette_request(root, &["src"]);

    let result = discover_registry_details(&request).expect("duplicate exports are valid");

    assert_eq!(result.document.tokens.len(), 1);
    assert_eq!(result.document.tokens[0].id, "token:blue.blue9");
    Ok(())
}

fn palette_request(root: &std::path::Path, roots: &[&str]) -> DiscoverRegistryRequest {
    DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: root.display().to_string(),
        roots: roots.iter().map(|root| (*root).to_owned()).collect(),
        registry: serde_json::from_value(serde_json::json!({"schema_version":1})).unwrap(),
    }
}

#[test]
fn rediscovery_prefers_scoped_seeds_and_preserves_creator_values() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    for (dir, palette) in [
        (
            "a",
            "export const blue = { shared: '#def', 600: '#def', cleared: '#def', legacy: '#def', conflict: '#def' };",
        ),
        (
            "b",
            "export const blue = { shared: '#456', multi: '#456' };",
        ),
        ("c", "export const blue = { multi: '#789' };"),
    ] {
        fs::create_dir(root.join(dir))?;
        fs::write(
            root.join(dir).join("package.json"),
            format!(r#"{{"name":"{dir}"}}"#),
        )?;
        fs::write(root.join(dir).join("index.ts"), palette)?;
    }
    let mut request = palette_request(root, &["a", "b", "c"]);
    request.registry = serde_json::from_str(r##"{
      "schema_version":1,
      "tokens":[
        {"id":"scoped","key":"blue.shared","package":"a","category":"color","value":"#abc","aliases":["brand.blue"],
         "metadata":{"description":"Owner","sources":[{"kind":"declaration","path":"a/index.ts"}]},"custom":"entry",
         "details":{"status":"complete","documentation":"Keep me","custom":"detail","discovered_literal_value":"#abc"}},
        {"id":"unscoped","key":"blue.shared","category":"color","value":"#fff"},
        {"id":"edited","key":"blue.600","package":"a","category":"color","value":"#fff",
         "details":{"status":"complete","discovered_literal_value":"#abc"}},
        {"id":"cleared","key":"blue.cleared","package":"a","category":"color",
         "details":{"status":"complete","discovered_literal_value":"#abc"}},
        {"id":"legacy","key":"blue.legacy","category":"unknown","value":"#123"},
        {"id":"legacy-conflict","key":"blue.conflict","category":"color","value":"#fff"},
        {"id":"scoped-conflict","key":"blue.conflict","package":"c","category":"color","value":"#fff"},
        {"id":"legacy-multi","key":"blue.multi","category":"color","value":"#fff"}
      ]
    }"##).unwrap();
    let observed = discover_registry_details(&request).unwrap().document;
    let token = &observed.tokens[0];
    assert_eq!(
        (token.id.as_str(), token.value.as_deref()),
        ("scoped", Some("#def"))
    );
    assert_eq!(token.package.as_deref(), Some("a"));
    assert_eq!(token.aliases, ["brand.blue"]);
    assert_eq!(token.metadata, request.registry.tokens[0].metadata);
    assert_eq!(token.extra["custom"], "entry");
    let details = token.details.as_ref().unwrap();
    assert_eq!(details.documentation.as_deref(), Some("Keep me"));
    assert_eq!(details.extra["custom"], "detail");
    assert_eq!(details.extra["discovered_literal_value"], "#def");
    assert_eq!(observed.tokens[1], request.registry.tokens[1]);
    assert!(
        observed.tokens[2]
            .details
            .as_ref()
            .unwrap()
            .source_evidence
            .is_some()
    );
    for (index, value) in [(2, Some("#fff")), (3, None), (4, Some("#123"))] {
        let token = &observed.tokens[index];
        assert_eq!(token.value.as_deref(), value);
        assert!(
            !token
                .details
                .as_ref()
                .unwrap()
                .extra
                .contains_key("discovered_literal_value")
        );
    }
    assert_eq!(observed.tokens[4].package, None);
    assert_eq!(
        observed.tokens[4].category,
        wax_contract::TokenCategory::Unknown
    );
    assert_eq!(&observed.tokens[5..8], &request.registry.tokens[5..]);
    assert_eq!(
        observed.tokens[8..]
            .iter()
            .map(|token| token.id.as_str())
            .collect::<Vec<_>>(),
        [
            "token:a#blue.conflict",
            "token:b#blue.multi",
            "token:b#blue.shared",
            "token:c#blue.multi"
        ]
    );
    Ok(())
}

#[test]
fn palette_rediscovery_preserves_evidence_on_damage_and_reports_clean_absence() -> io::Result<()> {
    use wax_contract::RegistryExtractionStatus::{Complete, NotObserved, Stale};

    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::write(
        root.join("package.json"),
        r#"{"name":"colors","exports":"./index.ts"}"#,
    )?;
    let index = root.join("index.ts");
    let barrel = root.join("barrel.ts");
    let palette = root.join("palette.ts");
    let unrelated = root.join("unrelated.ts");
    fs::write(&index, "export { blue } from './barrel';")?;
    fs::write(&barrel, "export * from './palette';")?;
    fs::write(&palette, "export const blue = { 500: '#abc' };")?;
    fs::write(&unrelated, "export const loose = { red: '#abc' };")?;
    let mut request = palette_request(root, &["."]);
    request.registry = discover_registry_details(&request).unwrap().document;
    let updated_palette = "export const blue = {\n  500: '#def'\n};";
    fs::write(&palette, updated_palette)?;
    let refreshed = discover_registry_details(&request).unwrap().document;
    let token = &refreshed.tokens[0];
    let details = token.details.as_ref().unwrap();
    let evidence = details.source_evidence.as_ref().unwrap();
    assert_eq!(token.id, request.registry.tokens[0].id);
    assert_eq!(token.value.as_deref(), Some("#def"));
    assert_eq!(details.extra["discovered_literal_value"], "#def");
    assert_eq!((evidence.start_line, evidence.end_line), (Some(2), Some(2)));
    request.registry = refreshed;
    let previous = request.registry.tokens[0].details.as_ref().unwrap();
    for (path, valid_source) in [
        (&palette, updated_palette),
        (&barrel, "export * from './palette';"),
        (&index, "export { blue } from './barrel';"),
    ] {
        fs::write(path, "export const broken = @;")?;
        let result = discover_registry_details(&request).unwrap();
        assert_eq!(result.document.tokens.len(), 1);
        let token = &result.document.tokens[0];
        let details = token.details.as_ref().unwrap();
        assert_eq!(details.status, Stale, "{}", path.display());
        assert_eq!(details.source_evidence, previous.source_evidence);
        assert_eq!(details.extra["discovered_literal_value"], "#def");
        assert_eq!(token.value.as_deref(), Some("#def"));
        assert!(!result.diagnostics.is_empty());
        fs::write(path, valid_source)?;
    }
    fs::write(&index, "export {};")?;
    fs::write(&unrelated, "export const broken = @;")?;
    let uncertain = discover_registry_details(&request).unwrap().document;
    assert_eq!(
        uncertain.tokens[0].details.as_ref().unwrap().status,
        Complete
    );
    assert_eq!(uncertain.tokens, request.registry.tokens);

    fs::write(&unrelated, "export {};")?;
    let absent = discover_registry_details(&request).unwrap().document;
    let mut expected = request.registry.tokens.clone();
    expected[0].details.as_mut().unwrap().status = NotObserved;
    assert_eq!(absent.tokens, expected);
    Ok(())
}
#[test]
fn discovers_portal_returns_through_a_barrel() -> io::Result<()> {
    let files = [
        ("src/index.ts", "export * from './portal';"),
        (
            "src/portal.tsx",
            r#"import { forwardRef as wrap, memo, cloneElement as clone } from 'react';
import * as DOM from 'react-dom';
import { createPortal as mount } from 'react-dom';
import { createPortal as foreign } from 'other';
import type { createPortal as typeOnly } from 'react-dom';
export const Portal = wrap(({ label }: { label: string }) =>
    ready ? DOM.createPortal(<div>{label}</div>, node) : null
);
export const Aliased = wrap(() => {
    const content = <span />;
    if (ready) return mount(content, node);
    return null;
});
export const PortalLocal = wrap(() => {
    const result = DOM.createPortal(<div />, node);
    return result;
});
export const CloneLocal = wrap(() => {
    const result = clone(child, {});
    return result;
});
export const Wrapped = memo(wrap(() => <input />));
export const Shadowed = wrap((DOM) => DOM.createPortal(<div />, node));
export const ShadowedAlias = wrap(() => {
    const mount = foreign;
    return mount(<div />, node);
});
export const Foreign = wrap(() => foreign(<div />, node));
export const TypeOnly = wrap(() => typeOnly(<div />, node));
export const NoElement = wrap(() => mount(value, node));
export const Nested = wrap(() => {
    work(() => mount(<div />, node));
    return null;
});
"#,
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Aliased", "CloneLocal", "Portal", "PortalLocal", "Wrapped"]
    );
    Ok(())
}

#[test]
fn discovers_clone_element_only_in_verified_render_callbacks() -> io::Result<()> {
    let files = [(
        "src/clone.tsx",
        r#"import React, { cloneElement as clone, memo } from 'react';
import { cloneElement as foreign } from 'other';
export const Cloned = memo(() => clone(child, {}));
export const Namespace = React.forwardRef(function (props, ref) {
    if (!props.ready) return null;
    return React.cloneElement(props.child, { ref });
});
export const Bare = () => clone(child, {});
export const Shadowed = React.forwardRef((React) => React.cloneElement(child));
export const Foreign = React.forwardRef(() => foreign(child));
export const Nested = React.forwardRef(() => {
    work(() => { return clone(child); });
    return null;
});
"#,
    )];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Cloned", "Namespace"]
    );
    Ok(())
}

#[test]
fn discovers_factory_values_with_explicit_component_types() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        r#"import type React, { FC as ReactComponent, ReactElement } from 'react';
import type { OverridableComponent as Overridable } from '@mui/types';
import { make } from 'factory';
type Props = { label: string };
type Renderer = (props: Props) => ReactElement | null;
interface Callable { (props: Props): React.JSX.Element; }
type FakeComponent = (config: Props) => number;
type OverridableComponent = { value: number };
export const Annotated: ReactComponent<Props> = make('config');
export const Asserted = (make('config') as Renderer);
export const CallableValue: Callable = make('config');
export const Grid = make('config') as Overridable<GridTypeMap>;
export const Utility = make('config');
export const Misleading = make('config') as FakeComponent;
export const WrongPackage = make('config') as OverridableComponent;
export type { Callable as TypesOnly };
const Private: ReactComponent<Props> = make('config');
"#,
    )];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Annotated", "Asserted", "CallableValue", "Grid"]
    );
    Ok(())
}

#[test]
fn type_and_enum_reexports_do_not_emit_unresolved_export_diagnostics() -> io::Result<()> {
    let result = details_for_files(
        &["src"],
        &[
            (
                "src/index.ts",
                "export { Button, ButtonProps, Size } from './button';",
            ),
            (
                "src/button.tsx",
                "export function Button() { return <button />; } export interface ButtonProps { label: string } export enum Size { Small, Large }",
            ),
        ],
        serde_json::json!([{"id": "button", "symbol": "Button"}]),
    )?;
    assert!(result.diagnostics.is_empty());
    Ok(())
}

#[test]
fn callable_types_require_react_jsx_element_evidence() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        r#"import type * as JSX from 'other';
import type { JSX as ReactJSX } from 'react';
type Foreign = () => JSX.Element;
type ReactRenderer = () => ReactJSX.Element;
export const ForeignValue: Foreign = make();
export const ReactValue: ReactRenderer = make();
"#,
    )];
    assert_eq!(discover_files(&["src"], &files)?.symbols(), ["ReactValue"]);
    Ok(())
}

#[test]
fn rich_discovery_uses_the_factory_result_type_for_props() -> io::Result<()> {
    let result = details_for_files(
        &["src"],
        &[(
            "src/index.tsx",
            r#"import type { ReactElement } from 'react';
import type { OverridableComponent } from '@mui/types';
import { make } from 'factory';
interface Renderer { (props: { label: string }): ReactElement; }
export const Panel = make({ setting: true }) as Renderer;
export const Grid = make({ setting: true }) as OverridableComponent<GridTypeMap>;
"#,
        )],
        serde_json::json!([{"id": "panel", "symbol": "Panel"}, {"id": "grid", "symbol": "Grid"}]),
    )?;
    let panel = result.document.components[0].details.as_ref().unwrap();
    let signature = panel.signature.as_ref().unwrap();
    assert_eq!(signature.type_text.as_deref(), Some("Renderer"));
    assert_eq!(signature.parameters[0].name, "label");
    assert_eq!(panel.source_evidence.as_ref().unwrap().start_line, Some(5));
    let grid = result.document.components[1].details.as_ref().unwrap();
    assert_eq!(grid.status, wax_contract::RegistryExtractionStatus::Partial);
    assert!(grid.signature.as_ref().unwrap().parameters.is_empty());
    assert_eq!(grid.source_evidence.as_ref().unwrap().start_line, Some(6));
    Ok(())
}

#[test]
fn discovers_runtime_exports_proven_by_public_sibling_declarations() -> io::Result<()> {
    let files = [
        (
            "src/index.js",
            "export { default as Stack, Hidden, Other } from './stack';",
        ),
        (
            "src/stack.js",
            "const Stack = make({ option: true }); export default Stack; export const Hidden = make(); export const Other = make();",
        ),
        (
            "src/stack.d.ts",
            r#"import type { Renderer } from './renderer';
declare const LocalStack: Renderer;
export default LocalStack;
declare const Hidden: Renderer;
declare const Other: Renderer;
export type { Other };
export declare const DeclarationOnly: Renderer;
"#,
        ),
        (
            "src/renderer.ts",
            "import type * as React from 'react'; export interface Renderer { (props: { direction: string }): React.JSX.Element | null }",
        ),
        (
            "src/unrelated.d.ts",
            "import type { FC } from 'react'; export declare const Hidden: FC;",
        ),
    ];
    assert_eq!(discover_files(&["src"], &files)?.symbols(), ["Stack"]);
    Ok(())
}

#[test]
fn rich_discovery_reads_public_props_from_a_sibling_declaration() -> io::Result<()> {
    let files = [
        (
            "src/index.js",
            "export { default as Panel } from './widget.js';",
        ),
        ("src/widget.js", "export default make({ setting: true });"),
        (
            "src/widget.d.ts",
            r#"import type { FC } from 'react';
/** Displays an alert. */
declare const Widget: FC<{ message: string }>;
export default Widget;
"#,
        ),
    ];
    assert_eq!(discover_files(&["src"], &files)?.symbols(), ["Panel"]);
    let result = details_for_files(
        &["src"],
        &files,
        serde_json::json!([{"id": "panel", "symbol": "Panel"}]),
    )?;
    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(details.documentation.as_deref(), Some("Displays an alert."));
    assert_eq!(
        details.source_evidence.as_ref().unwrap().path,
        "src/widget.d.ts"
    );
    let signature = details.signature.as_ref().unwrap();
    assert_eq!(signature.parameters[0].name, "message");
    Ok(())
}

#[test]
fn rich_discovery_keeps_runtime_props_with_unsupported_or_missing_type_evidence() -> io::Result<()>
{
    let files = [
        ("src/index.ts", "export { Panel } from './panel';"),
        (
            "src/panel.tsx",
            "export const Panel = ({ label }: { label: string }) => <div>{label}</div>;",
        ),
        (
            "src/panel.d.ts",
            "import type { OverridableComponent } from '@mui/types'; export declare const Panel: OverridableComponent<PanelTypeMap>;",
        ),
    ];
    for sources in [files.as_slice(), &files[..2]] {
        assert_eq!(discover_files(&["src"], sources)?.symbols(), ["Panel"]);
        let result = details_for_files(
            &["src"],
            sources,
            serde_json::json!([{"id": "panel", "symbol": "Panel"}]),
        )?;
        let details = result.document.components[0].details.as_ref().unwrap();
        let signature = details.signature.as_ref().unwrap();
        assert_eq!(signature.parameters[0].name, "label");
        assert_eq!(
            details.source_evidence.as_ref().unwrap().path,
            "src/panel.tsx"
        );
    }
    Ok(())
}

#[test]
fn discovers_manifest_mapped_types_only_for_matching_runtime_exports() -> io::Result<()> {
    let files = [
        (
            "pkg/package.json",
            r#"{"name":"pkg","exports":{".":{"types":"./types/api.d.ts","import":"./src/api.ts"}}}"#,
        ),
        (
            "pkg/src/api.ts",
            "export { default as Grid } from './grid.js'; export type { Phantom } from './ghost';",
        ),
        ("pkg/src/grid.js", "export default make({ setting: true });"),
        (
            "pkg/types/api.d.ts",
            "export { Widget as Grid } from './widget.js'; export { Phantom } from './ghost';",
        ),
        (
            "pkg/types/widget.d.ts",
            "import type { ComponentType as Render } from 'react'; export declare const Widget: Render<{ label: string }>;",
        ),
        (
            "pkg/types/ghost.d.ts",
            "import type { FC } from 'react'; export declare const Phantom: FC;",
        ),
    ];
    assert_eq!(discover_files(&["pkg"], &files)?.symbols(), ["Grid"]);
    assert!(discover_files(&["pkg/src"], &files)?.symbols().is_empty());
    let seed = serde_json::json!([{"id":"grid","symbol":"Grid","package":"pkg"}]);
    let result = details_for_files(&["pkg"], &files, seed.clone())?;
    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(
        details.source_evidence.as_ref().unwrap().path,
        "pkg/types/widget.d.ts"
    );
    assert_eq!(
        details.signature.as_ref().unwrap().parameters[0].name,
        "label"
    );

    let result = details_for_files(&["pkg/src"], &files, seed)?;
    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(details.status, RegistryExtractionStatus::Unavailable);
    Ok(())
}

#[test]
fn discovers_jsx_callbacks_returned_by_source_resolved_wrappers() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        r#"import { forwardRef, memo } from 'react';
import { factory as foreign } from 'other';
function create(setting: string, render) {
    const Component = memo(forwardRef(render));
    return Component;
}
const wrap = (render) => memo(render);
function replace(render) {
    render = utility;
    return memo(render);
}
function ignore(render) { return () => 42; }
export const Panel = create('debug', ({ label }: { label: string }) => <div>{label}</div>);
export const Arrow = wrap(() => <div />);
export const Reassigned = replace(() => <div />);
export const Utility = create('debug', () => 42);
export const Ignored = ignore(() => <div />);
export const Foreign = foreign(() => <div />);
"#,
    )];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Arrow", "Panel"]
    );
    let result = details_for_files(
        &["src"],
        &files,
        serde_json::json!([{"id": "panel", "symbol": "Panel"}]),
    )?;
    let details = result.document.components[0].details.as_ref().unwrap();
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Partial
    );
    let signature = details.signature.as_ref().unwrap();
    let names: Vec<_> = signature
        .parameters
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    assert_eq!(names, ["label"]);
    Ok(())
}

#[test]
fn excludes_type_evidence_from_unreachable_barrels() -> io::Result<()> {
    let files = [
        ("src/index.js", "export { Panel } from './panel';"),
        ("src/panel.js", "export const Panel = make();"),
        ("src/private.js", "export { Panel } from './panel';"),
        (
            "src/private.d.ts",
            "import type { FC } from 'react'; export declare const Panel: FC;",
        ),
    ];
    assert!(discover_files(&["src"], &files)?.symbols().is_empty());
    Ok(())
}

#[test]
fn excludes_declared_values_without_a_runtime_binding() -> io::Result<()> {
    let files = [
        (
            "src/index.tsx",
            "export { Phantom, Overloaded } from './module';",
        ),
        (
            "src/module.ts",
            "export declare const Phantom: unknown; export declare function Overloaded(): unknown;",
        ),
        (
            "src/module.d.ts",
            "import type { FC } from 'react'; export declare const Phantom: FC; export declare const Overloaded: FC;",
        ),
    ];
    assert!(discover_files(&["src"], &files)?.symbols().is_empty());
    Ok(())
}

#[test]
fn discovers_factory_exports_with_one_statically_known_return() -> io::Result<()> {
    let files = [
        ("src/index.ts", "export * from './slot';"),
        (
            "src/slot.tsx",
            r#"import React, { forwardRef } from 'react';
import { makeForeign } from 'other';
export const Slot = createSlot('Slot');
export function createSlot(ownerName: string) {
    const Inner = React.forwardRef((props) => React.cloneElement(props.child));
    Inner.displayName = ownerName;
    return Inner;
}
const Inner = () => <div />;
const makeArrow = () => { return Inner; };
export const FromOuter = makeArrow();
function makeDirect() { return forwardRef(() => <span />); }
export const Direct = makeDirect();

export const Foreign = makeForeign();
export const Cycle = cycle();
function cycle() { return other(); }
function other() { return cycle(); }
const alias = createSlot;
export const Indirect = alias();
function createDynamic(render) { return render; }
export const Dynamic = createDynamic(Inner);
function createConflict() { if (ready) return null; return Inner; }
export const Conflict = createConflict();
function createMutable() {
    let Target = Inner;
    Target = foreign;
    return Target;
}
export const Mutable = createMutable();
function reassigned() { return Inner; }
reassigned = makeForeign;
export const Reassigned = reassigned();
function createReassignedTarget() {
    function Target() { return <div />; }
    ({ Target } = foreign);
    return Target;
}
export const ReassignedTarget = createReassignedTarget();
function createShadowed(React) {
    const Inner = React.forwardRef(() => <div />);
    return Inner;
}
export const Shadowed = createShadowed(React);
function createShadowedTarget(Inner) { return Inner; }
export const ShadowedTarget = createShadowedTarget(Inner);
function createTooLate() {
    return Target;
    const Target = () => <div />;
}
export const TooLate = createTooLate();
"#,
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Direct", "FromOuter", "Slot"]
    );
    Ok(())
}

#[test]
fn rich_discovery_preserves_callback_facts_and_factory_signature_gaps() -> io::Result<()> {
    let result = details_for_files(
        &["src"],
        &[
            (
                "src/index.ts",
                "export { Portal, Slot, UnknownSlot } from './components';",
            ),
            (
                "src/components.tsx",
                r#"import { forwardRef, cloneElement } from 'react';
import { createPortal } from 'react-dom';
const Portal = forwardRef(({ label }: { label: string }) =>
    createPortal(<div>{label}</div>, node)
);
const Slot = createSlot('Slot');
const UnknownSlot = createUnknownSlot();
function createSlot(ownerName: string) {
    const Inner = forwardRef(({ child }: { child: React.ReactElement }) => cloneElement(child));
    return Inner;
}
function createUnknownSlot() {
    return forwardRef((props) => cloneElement(props.child));
}
export { Portal, Slot, UnknownSlot };
"#,
            ),
        ],
        serde_json::json!([
            {"id": "portal", "symbol": "Portal"},
            {"id": "slot", "symbol": "Slot"},
            {"id": "unknown-slot", "symbol": "UnknownSlot"}
        ]),
    )?;

    for (entry, (line, status, expected_parameters)) in result.document.components.iter().zip([
        (
            3,
            wax_contract::RegistryExtractionStatus::Complete,
            &["label"][..],
        ),
        (
            6,
            wax_contract::RegistryExtractionStatus::Partial,
            &["child"][..],
        ),
        (7, wax_contract::RegistryExtractionStatus::Partial, &[][..]),
    ]) {
        let details = entry
            .details
            .as_ref()
            .unwrap_or_else(|| panic!("missing {}", entry.symbol));
        let evidence = details.source_evidence.as_ref().unwrap();
        assert_eq!(
            (evidence.path.as_str(), evidence.start_line),
            ("src/components.tsx", Some(line))
        );
        assert_eq!(details.status, status);
        let signature = details.signature.as_ref().unwrap();
        let names: Vec<_> = signature
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect();
        assert_eq!(names, expected_parameters);
        if entry.symbol.ends_with("Slot") {
            assert!(signature.type_text.is_none());
            assert!(
                details
                    .field_gaps
                    .iter()
                    .any(|gap| gap.field.starts_with("signature."))
            );
        }
    }
    Ok(())
}

#[test]
fn excludes_factories_that_yield_a_promise_or_iterator() -> io::Result<()> {
    let files = [(
        "src/factory.tsx",
        r#"const Component = () => <div />;
async function makeAsync() { return Component; }
function* makeIterator() { return Component; }
const makeAsyncArrow = async () => { return Component; };
export const Async = makeAsync();
export const Iterator = makeIterator();
export const AsyncArrow = makeAsyncArrow();
"#,
    )];
    assert!(discover_files(&["src"], &files)?.symbols().is_empty());
    Ok(())
}

#[test]
fn rich_factory_discovery_respects_callback_props_type_scope() -> io::Result<()> {
    let result = details_for_files(
        &["src"],
        &[(
            "src/slot.tsx",
            r#"import { cloneElement, forwardRef } from 'react';
type Props = { wrong: string };
function makeSlot<Props>() {
    return forwardRef((props: Props) => cloneElement(child));
}
export const Slot = makeSlot();
"#,
        )],
        serde_json::json!([{"id": "slot", "symbol": "Slot"}]),
    )?;
    let details = result.document.components[0].details.as_ref().unwrap();
    assert!(details.signature.as_ref().unwrap().parameters.is_empty());
    assert!(
        details
            .field_gaps
            .iter()
            .any(|gap| gap.field == "signature.parameters")
    );
    Ok(())
}

fn theme_request(root: &std::path::Path, roots: &[&str]) -> DiscoverRegistryRequest {
    palette_request(root, roots)
}

#[test]
fn discovers_top_level_tailwind_theme_tokens_with_evidence() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    fs::write(
        fixture.path().join("globals.css"),
        r#":root {
  --main: hsl(217, 100%, 66%);
  --shadow: var(--box-shadow-x) var(--box-shadow-y) 0px 0px var(--border);
}
@theme inline {
  --color-main: var(--main);
  --radius-base: 5px;
  --font-weight-base: 500;
  --shadow-shadow: var(--shadow);
  --text-shadow-nav: 1px 2px black;
  @keyframes spin { to { --color-nested: red; } }
}
"#,
    )?;
    let result = discover_registry_details(&theme_request(fixture.path(), &["."])).unwrap();

    use wax_contract::TokenCategory::{Color, Elevation, Radius, Typography};
    let expected = [
        ("color-main", Color, "hsl(217, 100%, 66%)", 6),
        ("radius-base", Radius, "5px", 7),
        ("font-weight-base", Typography, "500", 8),
        (
            "shadow-shadow",
            Elevation,
            "var(--box-shadow-x) var(--box-shadow-y) 0px 0px var(--border)",
            9,
        ),
        ("text-shadow-nav", Elevation, "1px 2px black", 10),
    ];
    assert_eq!(result.document.tokens.len(), expected.len());
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for (name, category, value, line) in expected {
        let token = result
            .document
            .tokens
            .iter()
            .find(|token| token.id == format!("css.{name}"))
            .unwrap();
        assert_eq!(
            (
                &*token.key,
                &token.package,
                token.category,
                token.value.as_deref()
            ),
            (
                format!("var(--{name})").as_str(),
                &None,
                category,
                Some(value)
            )
        );
        let details = token.details.as_ref().unwrap();
        assert_eq!(
            details.status,
            wax_contract::RegistryExtractionStatus::Complete
        );
        let evidence = details.source_evidence.as_ref().unwrap();
        assert_eq!(
            (evidence.path.as_str(), evidence.start_line),
            ("globals.css", Some(line))
        );
    }
    Ok(())
}

#[test]
fn resolves_whole_value_theme_references_with_bounded_root_first_lookup() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    fs::write(
        fixture.path().join("a.css"),
        r#":root {
  --first: var(--color-literal);
  --color-literal: purple;
  --loop-a: var(--loop-b);
  --loop-b: var(--loop-a);
  --hop-1: var(--hop-2); --hop-2: var(--hop-3); --hop-3: var(--hop-4);
  --hop-4: var(--hop-5); --hop-5: var(--hop-6); --hop-6: var(--hop-7);
  --hop-7: var(--hop-8); --hop-8: var(--hop-9); --hop-9: blue;
}
@theme inline {
  --color-main: var(--first);
  --color-literal: red;
  --color-cycle: var(--loop-a);
  --color-fallback: var(--missing, rgb(1, 2, 3)) !important;
  --color-missing: var(--missing);
  --color-theme-ref: var(--color-fallback);
  --shadow-multiple: var(--color-literal) var(--missing);
  --color-bound: var(--hop-1);
  --color-commented: /* keep */ blue /* source */ !important;
}
"#,
    )?;
    fs::write(
        fixture.path().join("z.css"),
        ":root { --color-literal: orange; --color-literal: green; }",
    )?;
    let result = discover_registry_details(&theme_request(fixture.path(), &["."])).unwrap();
    let values: std::collections::BTreeMap<_, _> = result
        .document
        .tokens
        .iter()
        .map(|token| (token.id.as_str(), token.value.as_deref().unwrap()))
        .collect();
    assert_eq!(
        values,
        [
            ("css.color-main", "green"),
            ("css.color-literal", "red"),
            ("css.color-cycle", "var(--loop-a)"),
            ("css.color-fallback", "rgb(1, 2, 3)"),
            ("css.color-missing", "var(--missing)"),
            ("css.color-theme-ref", "rgb(1, 2, 3)"),
            ("css.shadow-multiple", "var(--color-literal) var(--missing)"),
            ("css.color-bound", "var(--hop-9)"),
            ("css.color-commented", "/* keep */ blue /* source */"),
        ]
        .into()
    );
    Ok(())
}

#[test]
fn discovers_only_supported_top_level_namespaces_under_css_roots() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::create_dir(root.join("styles"))?;
    fs::write(root.join("outside.css"), "@theme { --color-outside: red; }")?;
    for dir in ["node_modules", "generated", "__generated__"] {
        fs::create_dir(root.join("styles").join(dir))?;
        fs::write(
            root.join("styles").join(dir).join("theme.css"),
            "@theme { --color-ignored: red; }",
        )?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("outside.css"), root.join("styles/link.css"))?;

    fs::write(
        root.join("styles/theme.css"),
        r#"div { --main: red; }
@media screen { @theme inline { --color-media: red; } }
@theme {
    --color-*: initial;
    --color-: red;
    --font-weight-: 500;
    --text-shadow-: 1px 2px black;
    --unknown-name: red;
    --text-xl--line-height: 2;
    --color-main: var(--main);
}
@theme /* mode */ static { --spacing: 4px; }
@theme default { --container-s: 10rem; }
@theme reference { --animate-spin: spin 1s linear; }
@theme invalid { --color-invalid: red; }
"#,
    )?;
    let result = discover_registry_details(&theme_request(
        root,
        &["styles", "styles", "styles/generated"],
    ))
    .unwrap();
    let values: std::collections::BTreeMap<_, _> = result
        .document
        .tokens
        .iter()
        .map(|token| (token.id.as_str(), token.value.as_deref().unwrap()))
        .collect();
    assert_eq!(
        values,
        [
            ("css.color-main", "var(--main)"),
            ("css.spacing", "4px"),
            ("css.container-s", "10rem"),
            ("css.animate-spin", "spin 1s linear"),
        ]
        .into()
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    Ok(())
}

#[test]
fn keeps_first_tailwind_declaration_and_warns_on_conflicting_values() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    for (file, css) in [
        ("b.css", "@theme { --color-main: blue; }"),
        ("a.css", "@theme { --color-main: red; --color-main: red; }"),
    ] {
        fs::write(fixture.path().join(file), css)?;
    }
    let result = discover_registry_details(&theme_request(fixture.path(), &["."])).unwrap();

    assert_eq!(result.document.tokens.len(), 1);
    assert_eq!(result.document.tokens[0].value.as_deref(), Some("red"));
    let [warning] = result.diagnostics.as_slice() else {
        panic!(
            "expected one duplicate warning, got {:?}",
            result.diagnostics
        );
    };
    assert_eq!(warning.code, "tailwind_theme_duplicate");
    assert_eq!(warning.severity, wax_contract::DiagnosticSeverity::Warning);
    assert_eq!(warning.location.as_ref().unwrap().file, "b.css");
    Ok(())
}

#[test]
fn rediscovery_preserves_authored_theme_fields_and_logical_css_variants() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    fs::write(
        fixture.path().join("theme.css"),
        "@theme inline { --color-main: blue; --color-logical: green; --color-authored: red; }",
    )?;
    let mut request = theme_request(fixture.path(), &["."]);
    request.registry = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "tokens": [
            {
                "id": "brand.primary", "key": "var(--color-main)", "category": "color",
                "aliases": ["brand"], "metadata": {"description": "Primary brand color"},
                "value": "red",
                "details": {"status": "complete", "discovered_literal_value": "red"}
            },
            {
                "id": "brand.logical", "key": "var(--color-logical)", "category": "color",
                "css_variants": ["brand.primary"],
                "details": {"status": "complete", "discovered_literal_value": "red"}
            },
            {
                "id": "brand.custom", "key": "var(--color-authored)", "category": "unknown",
                "value": "black"
            }
        ]
    }))
    .unwrap();
    let result = discover_registry_details(&request).unwrap();
    result.document.validate().unwrap();

    let [main, logical, authored] = result.document.tokens.as_slice() else {
        panic!("expected exactly the three seed tokens");
    };
    assert_eq!(main.id, "brand.primary");
    assert_eq!(main.aliases, ["brand"]);
    assert_eq!(main.metadata, request.registry.tokens[0].metadata);
    assert_eq!(main.value.as_deref(), Some("blue"));
    let details = main.details.as_ref().unwrap();
    assert_eq!(details.extra["discovered_literal_value"], "blue");
    assert_eq!(details.source_evidence.as_ref().unwrap().path, "theme.css");

    assert_eq!(logical.id, "brand.logical");
    assert_eq!(logical.css_variants, ["brand.primary"]);
    assert_eq!(logical.value, None);
    let details = logical.details.as_ref().unwrap();
    assert!(!details.extra.contains_key("discovered_literal_value"));
    assert_eq!(details.source_evidence.as_ref().unwrap().path, "theme.css");

    assert_eq!(authored.value.as_deref(), Some("black"));
    assert_eq!(authored.category, wax_contract::TokenCategory::Unknown);
    Ok(())
}

#[test]
fn rediscovery_tracks_removed_and_damaged_tailwind_declarations() -> io::Result<()> {
    use wax_contract::RegistryExtractionStatus::{Complete, NotObserved, Stale};

    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::write(root.join("removed.css"), "@theme { --color-removed: red; }")?;
    fs::write(
        root.join("damaged.css"),
        "@theme { --color-damaged: blue; }",
    )?;
    let mut request = theme_request(root, &["."]);
    request.registry = discover_registry_details(&request).unwrap().document;
    fs::remove_file(root.join("removed.css"))?;
    fs::write(root.join("damaged.css"), "@theme { --color-damaged: ; }")?;
    fs::write(root.join("clean.css"), "@theme { --color-clean: green; }")?;
    let result = discover_registry_details(&request).unwrap();

    let tokens: std::collections::BTreeMap<_, _> = result
        .document
        .tokens
        .iter()
        .map(|token| {
            (
                token.id.as_str(),
                (
                    token.details.as_ref().unwrap().status,
                    token.value.as_deref(),
                ),
            )
        })
        .collect();
    assert_eq!(
        tokens,
        [
            ("css.color-clean", (Complete, Some("green"))),
            ("css.color-damaged", (Stale, Some("blue"))),
            ("css.color-removed", (NotObserved, Some("red"))),
        ]
        .into()
    );
    let [error] = result.diagnostics.as_slice() else {
        panic!(
            "expected one CSS parse failure, got {:?}",
            result.diagnostics
        );
    };
    assert_eq!(error.code, "parse_failed");
    let location = error.location.as_ref().unwrap();
    assert_eq!((location.file.as_str(), location.line), ("damaged.css", 1));

    request.registry = result.document;
    fs::remove_file(root.join("clean.css"))?;
    fs::remove_file(root.join("damaged.css"))?;
    let result = discover_registry_details(&request).unwrap();
    assert!(
        result
            .document
            .tokens
            .iter()
            .all(|token| token.details.as_ref().unwrap().status == NotObserved)
    );
    assert!(result.diagnostics.is_empty());
    Ok(())
}

#[test]
fn rediscovery_tracks_tailwind_tokens_after_generated_value_marker_is_cleared() -> io::Result<()> {
    use wax_contract::RegistryExtractionStatus::{NotObserved, Stale};

    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    fs::write(root.join("removed.css"), "@theme { --color-removed: red; }")?;
    fs::write(
        root.join("damaged.css"),
        "@theme { --color-damaged: blue; }",
    )?;
    let mut request = theme_request(root, &["."]);
    request.registry = discover_registry_details(&request).unwrap().document;
    for token in &mut request.registry.tokens {
        token
            .details
            .as_mut()
            .unwrap()
            .extra
            .remove("discovered_literal_value");
    }

    fs::remove_file(root.join("removed.css"))?;
    fs::write(root.join("damaged.css"), "@theme { --color-damaged: ; }")?;
    let result = discover_registry_details(&request).unwrap();
    let status_by_id: std::collections::BTreeMap<_, _> = result
        .document
        .tokens
        .iter()
        .map(|token| (token.id.as_str(), token.details.as_ref().unwrap().status))
        .collect();
    assert_eq!(
        status_by_id,
        [
            ("css.color-damaged", Stale),
            ("css.color-removed", NotObserved)
        ]
        .into()
    );
    Ok(())
}

#[test]
fn css_without_tailwind_theme_leaves_discovery_output_unchanged() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let request = theme_request(fixture.path(), &["."]);
    let before = discover_registry_details(&request).unwrap();
    fs::write(
        fixture.path().join("ordinary.css"),
        ":root { --color-main: blue; } .button { color: ; }",
    )?;
    let after = discover_registry_details(&request).unwrap();
    assert_eq!(
        serde_json::to_vec(&before).unwrap(),
        serde_json::to_vec(&after).unwrap()
    );
    Ok(())
}

#[test]
fn discover_intersection_preserves_inline_props_and_destructured_defaults() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import * as React from "react";
export function Button({ size = "default", ...props }:
    React.ComponentProps<"div"> & ({ size?: "default" | "sm" })) {
    return <div {...props} />;
}"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    let [base, size] = parameters.as_slice() else {
        panic!("expected inherited base and size, got {parameters:?}");
    };
    assert_eq!(
        serde_json::to_value(base).unwrap(),
        serde_json::json!({
            "name": "...", "type_text": "React.ComponentProps<\"div\">", "package": "react"
        })
    );
    assert_eq!(size.name, "size");
    assert_eq!(size.type_kind, Some(RegistryParameterTypeKind::Enum));
    assert_eq!(size.allowed_values, ["default", "sm"]);
    assert_eq!(size.default.as_deref(), Some(r#""default""#));
    assert!(details.field_gaps.is_empty());
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    Ok(())
}

#[test]
fn discover_interface_preserves_own_props_with_native_base() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import React from "react";
interface ButtonProps extends React.ComponentPropsWithoutRef<"button"> {
    label: string;
    tone?: "quiet" | "loud";
}
export function Button(props: ButtonProps) { return <button />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "label", "type_text": "string", "type_kind": "string", "required": true},
            {"name": "tone", "type_text": "\"quiet\" | \"loud\"", "type_kind": "enum",
             "allowed_values": ["quiet", "loud"], "required": false},
            {"name": "...", "type_text": "React.ComponentPropsWithoutRef<\"button\">", "package": "react"}
        ])
    );
    assert!(details.field_gaps.is_empty());
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    Ok(())
}

#[test]
fn discover_intersection_keeps_distinct_native_bases() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import type { ComponentPropsWithRef as NativeProps, AnchorHTMLAttributes } from "react";
type Base = NativeProps<"a"> & AnchorHTMLAttributes<HTMLAnchorElement>;
export function Button(props: Base & NativeProps<"a">) { return <a />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "...", "type_text": "NativeProps<\"a\">", "package": "react"},
            {"name": "...", "type_text": "AnchorHTMLAttributes<HTMLAnchorElement>", "package": "react"}
        ])
    );
    assert!(details.field_gaps.is_empty());
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    Ok(())
}

#[test]
fn discover_intersection_preserves_local_component_props() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import type * as Other from "other";
import type { ComponentProps as NativeProps } from "react";
type ComponentProps<Tag> = { label: string };
export function Button(props:
    ComponentProps<"div"> & Other.ComponentProps<"div"> & NativeProps<"div" | "span">
) { return <div />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "label", "type_text": "string", "type_kind": "string", "required": true}
        ])
    );
    assert_eq!(
        details
            .field_gaps
            .into_iter()
            .map(|gap| gap.reason)
            .collect::<Vec<_>>(),
        [
            r#"props intersection member `Other.ComponentProps<"div">` requires type resolution"#,
            r#"props intersection member `NativeProps<"div" | "span">` requires type resolution"#
        ]
    );
    Ok(())
}

#[test]
fn discover_intersection_omits_package_for_in_root_imported_base() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import * as React from "react";
import { ButtonPrimitive } from "./button-primitive";
export function Button(props: React.ComponentProps<typeof ButtonPrimitive> & { label: string }) {
    return <button />;
}"#,
        &[(
            "src/button-primitive.tsx",
            "export function ButtonPrimitive() { return null; }",
        )],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        serde_json::to_value(parameters).unwrap(),
        serde_json::json!([
            {"name": "...", "type_text": "React.ComponentProps<typeof ButtonPrimitive>"},
            {"name": "label", "type_text": "string", "type_kind": "string", "required": true}
        ])
    );
    Ok(())
}

#[test]
fn discover_intersection_records_qualified_imported_component_props_bases() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import * as React from "react";
import * as DialogPrimitive from "@radix-ui/react-dialog";
export function Button(props:
    React.ComponentPropsWithoutRef<typeof DialogPrimitive.Root> &
    React.ComponentPropsWithRef<typeof DialogPrimitive.Content> & { label: string }
) { return <button />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "...", "type_text": "React.ComponentPropsWithoutRef<typeof DialogPrimitive.Root>", "package": "@radix-ui/react-dialog"},
            {"name": "...", "type_text": "React.ComponentPropsWithRef<typeof DialogPrimitive.Content>", "package": "@radix-ui/react-dialog"},
            {"name": "label", "type_text": "string", "type_kind": "string", "required": true}
        ])
    );
    assert_eq!(details.field_gaps.len(), 2);
    Ok(())
}

#[test]
fn discover_button_intersection_extracts_cva_variants() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import * as React from "react";
import { Button as ButtonPrimitive } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
const buttonVariants = cva("button", {
    variants: {
        /** Visual emphasis. */
        variant: { default: "", noShadow: "", neutral: "", reverse: "" },
        size: { default: "", xs: "", sm: "", lg: "", icon: "",
                "icon-xs": "", "icon-sm": "", "icon-lg": "" },
    },
    defaultVariants: { variant: "default", size: "default" },
});
export function Button({ variant, size, ...props }:
    React.ComponentProps<typeof ButtonPrimitive> & VariantProps<typeof buttonVariants>) {
    return <ButtonPrimitive {...props} />;
}"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "...", "type_text": "React.ComponentProps<typeof ButtonPrimitive>",
             "package": "@base-ui/react/button"},
            {
                "name": "variant", "type_kind": "enum",
                "allowed_values": ["default", "noShadow", "neutral", "reverse"],
                "description": "Visual emphasis.", "default": "\"default\"", "required": false
            },
            {
                "name": "size", "type_kind": "enum",
                "allowed_values": ["default", "xs", "sm", "lg", "icon", "icon-xs", "icon-sm", "icon-lg"],
                "default": "\"default\"", "required": false
            }
        ])
    );
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Partial
    );
    assert_eq!(details.field_gaps.len(), 1);
    assert_eq!(
        details.field_gaps[0].reason,
        "props intersection member `React.ComponentProps<typeof ButtonPrimitive>` requires type resolution"
    );
    Ok(())
}

#[test]
fn discover_intersection_alias_resolves_local_members_and_keeps_gap_evidence() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
const v = cva("", { variants: { size: { sm: "", lg: "" } }, defaultVariants: { size: "lg" } });
type ButtonProps = A & (VariantProps<typeof v> & MoreProps) & { loading?: boolean };
type MoreProps = React.ComponentProps<"button"> & { label: string };
interface A extends NativeProps {
    size: number;
    /** An inherited interface's own prop. */
    disabled?: boolean;
}
export function Button({ size = "sm" }: ButtonProps) { return <button />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "size", "type_kind": "enum", "allowed_values": ["sm", "lg"],
             "default": "\"sm\"", "required": false},
            {"name": "disabled", "type_text": "boolean", "required": false,
             "description": "An inherited interface's own prop."},
            {"name": "...", "type_text": "React.ComponentProps<\"button\">", "package": "react"},
            {"name": "label", "type_text": "string", "type_kind": "string", "required": true},
            {"name": "loading", "type_text": "boolean", "type_kind": "boolean", "required": false}
        ])
    );
    assert_eq!(
        details
            .field_gaps
            .into_iter()
            .map(|gap| gap.reason)
            .collect::<Vec<_>>(),
        ["props type `A` inherits fields that require type resolution"]
    );
    Ok(())
}

#[test]
fn discover_badge_intersection_extracts_boolean_variant_from_renamed_cva() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { cva as variants } from "class-variance-authority";
import type { VariantProps as StyleProps } from "class-variance-authority";
export const badgeVariants = variants("", {
    variants: { highlighted: { true: "", false: "" } },
    defaultVariants: { highlighted: false },
});
function Badge(props: useRender.ComponentProps<"span"> & StyleProps<typeof badgeVariants>) {
    return <span {...props} />;
}
export { Badge as Button };"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        serde_json::to_value(parameters).unwrap(),
        serde_json::json!([
            {"name": "highlighted", "type_kind": "boolean", "default": "false", "required": false}
        ])
    );
    assert_eq!(details.field_gaps.len(), 1);
    assert_eq!(
        details.field_gaps[0].reason,
        r#"props intersection member `useRender.ComponentProps<"span">` requires type resolution"#
    );
    Ok(())
}

#[test]
fn discover_intersection_extracts_tv_values_in_first_seen_order() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { tv as define, type VariantProps } from "tailwind-variants";
const v = define({
    variants: { "density": { 2: "", compact: "", "2": "", 1: "" } },
    defaultVariants: { density: 2 },
});
export function Button(props: (VariantProps<typeof v> & {})) { return <button />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "density", "type_kind": "enum", "allowed_values": ["2", "compact", "1"],
             "default": "2", "required": false}
        ])
    );
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Complete
    );
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn discover_intersection_does_not_claim_variant_facts_before_trailing_spreads() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { cva, type VariantProps } from "class-variance-authority";
const config = cva("", {
    variants: { size: { sm: "" } },
    defaultVariants: { size: "sm" },
    ...overrides,
});
export function Button(props: {} & VariantProps<typeof config>) { return <button />; }"#,
    )?;
    assert!(details.signature.unwrap().parameters.is_empty());
    Ok(())
}

#[test]
fn discover_intersection_does_not_claim_defaults_before_trailing_spreads() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { cva, type VariantProps } from "class-variance-authority";
const config = cva("", {
    variants: { size: { sm: "", lg: "" } },
    defaultVariants: { size: "sm", ...defaults },
});
export function Button(props: {} & VariantProps<typeof config>) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters[0].allowed_values, ["sm", "lg"]);
    assert_eq!(parameters[0].default, None);
    Ok(())
}

#[test]
fn discover_intersection_reports_nonliteral_variant_entries() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { cva, type VariantProps } from "class-variance-authority";
const v = cva("", {
    variants: {
        ...extra,
        [dynamic]: { one: "" },
        external: values,
        empty: {},
        indirect: { known: "", ...more },
        computed: { [dynamic]: "" },
        known: { one: "", two: "" }
    },
    defaultVariants: { known: theme.defaultVariant },
});
export function Button(props: {} & VariantProps<typeof v>) { return <button />; }"#,
    )?;
    assert_eq!(
        serde_json::to_value(details.signature.unwrap().parameters).unwrap(),
        serde_json::json!([
            {"name": "known", "type_kind": "enum", "allowed_values": ["one", "two"], "required": false}
        ])
    );
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Partial
    );
    assert_eq!(
        details
            .field_gaps
            .into_iter()
            .map(|gap| gap.reason)
            .collect::<Vec<_>>(),
        [
            "variant `...extra` is not a literal object",
            "variant `[dynamic]` is not a literal object",
            "variant `external` is not a literal object",
            "variant `empty` is not a literal object",
            "variant `indirect` is not a literal object",
            "variant `computed` is not a literal object"
        ]
    );
    Ok(())
}

#[test]
fn discover_intersection_keeps_unproven_variant_bindings_opaque() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { cva, type VariantProps } from "class-variance-authority";
import type { VariantProps as OtherProps } from "other";
import { cva as otherCva } from "other";
import { unrelated as notCva } from "class-variance-authority";
const proven = cva("", { variants: { size: { sm: "" } } });
const wrongPackage = otherCva("", { variants: { size: { sm: "" } } });
const wrongExport = notCva("", { variants: { size: { sm: "" } } });
const indirect = cva("", config);
const spreadBase = cva(...base, { variants: { size: { sm: "" } } });
function localCva() {}
const local = localCva("", { variants: { size: { sm: "" } } });
export function Button(props:
    React.ComponentProps<"button"> & OtherProps<typeof proven> &
    VariantProps<typeof wrongPackage> & VariantProps<typeof wrongExport> &
    VariantProps<typeof indirect> & VariantProps<typeof spreadBase> &
    VariantProps<typeof local>
) { return <button />; }"#,
    )?;
    assert!(details.signature.unwrap().parameters.is_empty());
    assert_eq!(
        details.status,
        wax_contract::RegistryExtractionStatus::Partial
    );
    assert_eq!(
        details
            .field_gaps
            .into_iter()
            .map(|gap| gap.reason)
            .collect::<Vec<_>>(),
        [
            r#"props intersection member `React.ComponentProps<"button">` requires type resolution"#,
            "props intersection member `OtherProps<typeof proven>` requires type resolution",
            "props intersection member `VariantProps<typeof wrongPackage>` requires type resolution",
            "props intersection member `VariantProps<typeof wrongExport>` requires type resolution",
            "props intersection member `VariantProps<typeof indirect>` requires type resolution",
            "props intersection member `VariantProps<typeof spreadBase>` requires type resolution",
            "props intersection member `VariantProps<typeof local>` requires type resolution",
        ]
    );
    Ok(())
}

#[test]
fn discovers_and_counts_tailwind_aspect_ratio_tokens() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::write(
        root.join("theme.css"),
        "@theme { --aspect-16x9: 16 / 9; }\n.video { aspect-ratio: var(--aspect-16x9); }",
    )
    .unwrap();
    fs::write(
        root.join("Card.tsx"),
        r#"export const Card = () => <div className="aspect-16x9" />;"#,
    )
    .unwrap();
    let discovered = discover_registry_details(&theme_request(root, &["."])).unwrap();
    let [token] = discovered.document.tokens.as_slice() else {
        panic!("expected one discovered aspect ratio token");
    };
    assert_eq!(
        (
            token.id.as_str(),
            token.key.as_str(),
            token.category,
            token.value.as_deref()
        ),
        (
            "css.aspect-16x9",
            "var(--aspect-16x9)",
            wax_contract::TokenCategory::AspectRatio,
            Some("16 / 9")
        ),
    );
    fs::write(
        root.join("registry.json"),
        serde_json::to_vec(&discovered.document).unwrap(),
    )
    .unwrap();

    let facts = ReactLanguage::new()
        .scan(&wax_lang_api::ScanRequest {
            request_type: wax_lang_api::ScanRequestType::Scan,
            api_version: WIRE_API_VERSION,
            language_id: "react".try_into().unwrap(),
            repo_root: root.display().to_string(),
            snapshot_id: "aspect-theme".to_owned(),
            config: serde_json::from_value(serde_json::json!({
                "registry": "registry.json",
                "roots": ["."]
            }))
            .unwrap(),
        })
        .unwrap();

    assert_eq!(
        facts
            .counts
            .tokens
            .token_references_by_category
            .aspect_ratio,
        2
    );
}

#[test]
fn discovers_only_public_subpaths_with_proven_default_bindings() {
    let repo = tempfile::tempdir().unwrap();
    for (path, source) in [
        (
            "package.json",
            r#"{"name":"@acme/ui","exports":{
              ".":"./src/index.js",
              "./Exact":"./src/Wild/index.js",
              "./Blocked":null,
              "./Shadowed":"./src/Private.tsx",
              "./hidden/*":null,
              "./Foreign":"./src/nested/index.js",
              "./ForeignBridge":"./src/ForeignBridge.tsx",
              "./Outside":"./outside/index.js",
              "./Compatible":{"types":"./outside/index.d.ts","import":"./src/Wild/index.js","default":"./src/other.ts"},
              "./Conflict":{"import":"./src/Wild/index.js","default":"./src/Private.tsx"},
              "./Unsupported":{"browser":"./src/Wild/index.js","default":"./src/other.ts"},
              "./Ambiguous":"./src/ambiguous.ts",
              "./*":"./src/*/index.js"
            }}"#,
        ),
        (
            "src/index.ts",
            "export { Implementation as Button } from './Button'; export { Bridge as ForeignBridge } from './nested';",
        ),
        (
            "src/Button.tsx",
            "export const Implementation = () => <button />;",
        ),
        (
            "src/Wild/index.ts",
            "export { Implementation as default } from '../Button';",
        ),
        (
            "src/Blocked/index.ts",
            "export { Implementation as default } from '../Button';",
        ),
        (
            "src/Shadowed/index.ts",
            "export { Implementation as default } from '../Button';",
        ),
        (
            "src/hidden/Deep/index.ts",
            "export { Implementation as default } from '../../Button';",
        ),
        ("src/nested/package.json", r#"{"name":"nested"}"#),
        (
            "src/nested/index.ts",
            "export { Implementation as default } from '../Button'; export { default as Bridge } from '../ForeignBridge';",
        ),
        (
            "src/ForeignBridge.tsx",
            "export default function ForeignBridge() { return <button />; }",
        ),
        (
            "outside/index.ts",
            "export { Implementation as default } from '../src/Button';",
        ),
        (
            "src/Private.tsx",
            "export default function Button() { return <button />; }",
        ),
        (
            "src/other.ts",
            "import { Implementation as Local } from './Button'; export default Local;",
        ),
        (
            "src/ambiguous.ts",
            "export { Choice as default } from './stars';",
        ),
        (
            "src/stars.ts",
            "export * from './one'; export * from './two';",
        ),
        (
            "src/one.ts",
            "export { Implementation as Choice } from './Button';",
        ),
        (
            "src/two.ts",
            "export { default as Choice } from './Private';",
        ),
    ] {
        let path = repo.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: repo.path().display().to_string(),
        roots: vec!["src".into()],
        registry: serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "components": [
                {"id": "button", "symbol": "Button", "package": "@acme/ui"},
                {"id": "bridge", "symbol": "ForeignBridge", "package": "@acme/ui"}
            ]
        }))
        .unwrap(),
    })
    .unwrap();

    assert_eq!(
        result
            .document
            .components
            .iter()
            .flat_map(|component| &component.react_default_imports)
            .collect::<Vec<_>>(),
        ["@acme/ui/Compatible", "@acme/ui/Exact", "@acme/ui/Wild"]
    );
    assert_eq!(
        result
            .document
            .components
            .iter()
            .map(|component| component.id.as_str())
            .collect::<Vec<_>>(),
        ["button", "bridge"]
    );
    assert_eq!(
        result.document.components[0].react_default_imports,
        ["@acme/ui/Compatible", "@acme/ui/Exact", "@acme/ui/Wild"]
    );
    assert!(
        result.document.components[1]
            .react_default_imports
            .is_empty()
    );
}

#[test]
fn nested_nameless_manifest_keeps_outer_package_ownership() {
    let result = discover_files(
        &["src"],
        &[
            (
                "package.json",
                r#"{"name":"@acme/ui","exports":{".":"./src/index.ts"}}"#,
            ),
            ("src/index.ts", "export { Button } from './esm/Button';"),
            ("src/esm/package.json", r#"{"type":"module"}"#),
            (
                "src/esm/Button.tsx",
                "export function Button() { return <button />; }",
            ),
        ],
    )
    .unwrap();

    assert_eq!(result.components.len(), 1);
    assert_eq!(result.components[0].symbol, "Button");
    assert_eq!(result.components[0].package.as_deref(), Some("@acme/ui"));
}

#[test]
fn discovers_static_members_under_the_public_parent_name() -> io::Result<()> {
    let files = [
        (
            "src/index.ts",
            "export { InternalInput as Input } from './input';",
        ),
        (
            "src/input.tsx",
            r#"
import { Search } from './members';
export function InternalInput() { return <input />; }
InternalInput['Search'] = Search;
InternalInput['Other.Nested'] = Search;
InternalInput.Size = 12;
function Private() { return <div />; }
Private.Search = Search;
"#,
        ),
        ("src/members.ts", "export { Search } from './search';"),
        (
            "src/search.tsx",
            "export function Search() { return <input type='search' />; }",
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Input", "Input.Search"]
    );
    Ok(())
}

#[test]
fn invalidates_compound_members_written_through_block_local_aliases() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        "const Search = () => <input />; export function Input() { return <input />; } Input.Search = Search; { const Alias = Input; Alias.Search = 12; }",
    )];
    assert_eq!(discover_files(&["src"], &files)?.symbols(), ["Input"]);
    Ok(())
}

#[test]
fn invalidates_compound_members_after_untracked_member_writes() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        "const Search = () => <input />; export function Input() { return <input />; } Input.Search = Search; function mutate() { Input.Search = 12; }",
    )];
    assert_eq!(discover_files(&["src"], &files)?.symbols(), ["Input"]);
    Ok(())
}

#[test]
fn discovers_compound_members_attached_in_a_reexporting_barrel() -> io::Result<()> {
    let files = [
        ("src/index.ts", "export * from './barrel';"),
        (
            "src/barrel.tsx",
            "import { InternalInput as LocalInput } from './input'; const Search = () => <input />; LocalInput.Search = Search; export { LocalInput as Input };",
        ),
        (
            "src/input.tsx",
            "export function InternalInput() { return <input />; } InternalInput.Clear = () => <button />;",
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Input", "Input.Clear", "Input.Search"]
    );
    Ok(())
}

#[test]
fn rejects_conflicting_compound_writes_along_a_reexport_chain() -> io::Result<()> {
    let files = [
        (
            "src/index.tsx",
            "import { Input } from './input'; Input.Conflict = () => <span />; delete Input.Removed; export { Input };",
        ),
        (
            "src/input.tsx",
            "export function Input() { return <input />; } Input.Conflict = () => <input />; Input.Removed = () => <input />; Input.Keep = () => <input />;",
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Input", "Input.Keep"]
    );
    Ok(())
}

#[test]
fn enriches_compound_members_with_the_initializer_for_their_public_binding() -> io::Result<()> {
    let files = [
        (
            "package.json",
            r#"{"name":"@acme/ui","exports":{".":"./src/index.ts","./alternate":"./src/alternate.ts"}}"#,
        ),
        (
            "src/index.ts",
            "export { Primary as Input } from './inputs';",
        ),
        (
            "src/alternate.ts",
            "export { Alternate as Input } from './inputs';",
        ),
        (
            "src/inputs.tsx",
            r#"const Primary = () => <input />;
Primary.Search = ({ term }: { term: string }) => <input value={term} />;
const Alternate = () => <input />;
Alternate.Search = ({ query }: { query: string }) => <input value={query} />;
Alternate.Filter = ({ label }: { label: string }) => <input value={label} />;
export { Primary, Alternate };
"#,
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Input", "Input.Search"]
    );
    let result = details_for_files(
        &["src"],
        &files,
        serde_json::json!([
            {"id":"primary.search","symbol":"Input.Search","package":"@acme/ui"},
            {"id":"alternate.search","symbol":"Input.Search","package":"@acme/ui/alternate"},
            {"id":"alternate.filter","symbol":"Input.Filter","package":"@acme/ui/alternate"}
        ]),
    )?;
    let observed: Vec<_> = result
        .document
        .components
        .iter()
        .map(|component| {
            let details = component.details.as_ref().unwrap();
            let evidence = details.source_evidence.as_ref().unwrap();
            let parameter = &details.signature.as_ref().unwrap().parameters[0];
            (
                component.id.as_str(),
                evidence.path.as_str(),
                evidence.start_line,
                parameter.name.as_str(),
            )
        })
        .collect();
    assert_eq!(
        observed,
        [
            ("primary.search", "src/inputs.tsx", Some(2), "term"),
            ("alternate.search", "src/inputs.tsx", Some(4), "query"),
            ("alternate.filter", "src/inputs.tsx", Some(5), "label"),
        ]
    );
    Ok(())
}

#[test]
fn enriches_renamed_compound_members_from_their_own_declaration() -> io::Result<()> {
    let files = [
        ("package.json", r#"{"name":"@acme/ui"}"#),
        (
            "src/index.ts",
            "export { Compound as Input } from './compound';",
        ),
        (
            "src/compound.tsx",
            r#"
import { Search as SearchImpl } from './search';
import { InternalInput } from './input';
type CompoundShape = typeof InternalInput & { Search: typeof SearchImpl };
export const Compound = InternalInput as CompoundShape;
Compound.Search = SearchImpl;
"#,
        ),
        (
            "src/input.tsx",
            "export const InternalInput = () => <input />;",
        ),
        (
            "src/search.tsx",
            r#"
/** Searches the catalog. */
export function Search(props: { term: string }) {
    return <input value={props.term} />;
}
"#,
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Input", "Input.Search"]
    );
    let result = details_for_files(
        &["src"],
        &files,
        serde_json::json!([{
            "id": "catalog.search",
            "symbol": "Input.Search",
            "package": "@acme/ui",
            "aliases": ["Legacy.Search"]
        }]),
    )?;
    let entry = &result.document.components[0];
    let details = entry.details.as_ref().unwrap();
    let evidence = details.source_evidence.as_ref().unwrap();
    assert_eq!(
        (
            entry.id.as_str(),
            entry.package.as_deref(),
            entry.aliases.as_slice(),
            evidence.path.as_str(),
            evidence.start_line,
            details.documentation.as_deref()
        ),
        (
            "catalog.search",
            Some("@acme/ui"),
            &["Legacy.Search".to_owned()][..],
            "src/search.tsx",
            Some(3),
            Some("Searches the catalog.")
        )
    );
    assert_eq!(
        details.signature.as_ref().unwrap().parameters[0].name,
        "term"
    );
    Ok(())
}

#[test]
fn discovers_static_object_assign_members_with_runtime_or_type_evidence() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        r#"
import type { FC } from 'react';
import { opaqueOption } from 'factory';
const Option: FC<{ label: string }> = opaqueOption;
const Main = () => <main />;
const InternalSelect = () => <select />;
export const Select = Object.assign(InternalSelect, { Option, Limit: 12 });
export function AppShell() { return <section />; }
Object.assign(AppShell, { Main });
const localObject = { assign: (...args: unknown[]) => args };
export function Layout() { return <div />; }
{
    const Object = localObject;
    Object.assign(Layout, { Main });
}
"#,
    )];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        [
            "AppShell",
            "AppShell.Main",
            "Layout",
            "Select",
            "Select.Option"
        ]
    );
    Ok(())
}

#[test]
fn omits_members_when_static_writes_cannot_prove_their_value() -> io::Result<()> {
    let files = [(
        "src/index.tsx",
        r#"
const Search = () => <input />;
const Other = () => <span />;
let Reassigned = () => <div />;
Reassigned = () => 7;
export function Input() { return <div />; }
const Alias = Input as typeof Input;
Input.Search = Search;
Alias.Search = Other;
Input.Reassigned = Reassigned;
Input.Valid = Search;
Input.Nested = Search;
if (condition) Input.Nested = Other;
function shadow(Input: any) { Input.Valid = Other; }
Input.Removed = Search;
delete Input.Removed;
export function Table() { return <table />; }
Table.Column = Search;
Table[key] = Other;
export let Select = () => <select />;
Select.Option = Search;
Select = () => <select />;
export function Layout() { return <main />; }
Object.assign(Layout, { Main: Search, ...unknownMembers });
"#,
    )];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Input", "Input.Valid", "Layout", "Select", "Table"]
    );
    Ok(())
}

#[test]
fn uses_static_member_types_from_a_public_compound_assertion() -> io::Result<()> {
    let result = details_for_files(
        &["src"],
        &[(
            "src/index.tsx",
            r#"
import type { FC } from 'react';
import { createOption } from 'other';
type Props = { label: string };
interface Slots { Option: FC<Props>; Count: number; Unwritten: FC<Props> }
function InternalSelect() { return <select />; }
export const Select = InternalSelect as typeof InternalSelect & Slots;
Select.Option = createOption();
Select.Count = 12;
"#,
        )],
        serde_json::json!([
            {"id": "select.option", "symbol": "Select.Option"},
            {"id": "select.count", "symbol": "Select.Count"},
            {"id": "select.unwritten", "symbol": "Select.Unwritten"}
        ]),
    )?;
    let mut details = result
        .document
        .components
        .iter()
        .map(|entry| entry.details.as_ref().unwrap());
    let option = details.next().unwrap();
    assert_eq!(option.source_evidence.as_ref().unwrap().start_line, Some(8));
    assert_eq!(
        option.signature.as_ref().unwrap().parameters[0].name,
        "label"
    );
    assert!(details.all(|detail| detail.status == RegistryExtractionStatus::Unavailable));
    Ok(())
}

#[test]
fn discovers_compound_members_returned_by_a_local_imported_factory() -> io::Result<()> {
    let files = [
        ("src/index.ts", "export { AppShell } from './shell';"),
        (
            "src/shell.tsx",
            r#"
import { factory } from './core';
import { Main } from './main';
export const AppShell = factory(() => <section />);
AppShell.Main = Main;
"#,
        ),
        (
            "src/main.tsx",
            r#"
import { factory } from './core';
export const Main = factory(() => <main />);
"#,
        ),
        ("src/core/index.ts", "export * from './factory';"),
        (
            "src/core/factory.tsx",
            r#"
export function factory(render: unknown) {
    const Component = render as any;
    Component.extend = () => {};
    return Component as unknown;
}
"#,
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["AppShell", "AppShell.Main"]
    );
    Ok(())
}

#[test]
fn discovers_typed_compound_wrappers_and_null_rendering_members() -> io::Result<()> {
    let files = [
        (
            "src/index.ts",
            "export { default as Table } from './table';",
        ),
        (
            "src/table.tsx",
            r#"
import * as React from 'react';
import { Column } from './column';
const InternalTable = () => <table />;
type TableComponent = () => React.ReactElement;
const Table = React.forwardRef(InternalTable) as unknown as TableComponent & {
    Column: typeof Column;
    Helper: typeof helper;
};
const helper = () => null;
Table.Column = Column;
Table.Helper = helper;
export default Table;
"#,
        ),
        (
            "src/column.ts",
            "export const Column = (_: { title: string }) => null;",
        ),
    ];
    assert_eq!(
        discover_files(&["src"], &files)?.symbols(),
        ["Table", "Table.Column"]
    );
    Ok(())
}

#[test]
fn rediscovery_matches_components_at_their_exported_package_subpaths() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/package-subpaths");
    let listing = discover_registry_symbols(&root, &[root.join("design-system/src")]).unwrap();
    assert_eq!(listing.symbols(), ["Badge", "Button", "Panel"]);

    let mut registry: RegistryDocument = serde_json::from_str(
        &fs::read_to_string(root.join("design-system/registry.json")).unwrap(),
    )
    .unwrap();
    registry
        .components
        .iter_mut()
        .find(|component| component.id == "ui.button")
        .unwrap()
        .package = Some("@acme/ui/button".to_owned());

    let result = discover_registry_details(&DiscoverRegistryRequest {
        api_version: WIRE_API_VERSION,
        language_id: "react".try_into().unwrap(),
        repo_root: root.display().to_string(),
        roots: vec!["design-system/src".to_owned()],
        registry,
    })
    .unwrap();

    let observed: Vec<_> = result
        .document
        .components
        .iter()
        .map(|component| {
            let details = component.details.as_ref().unwrap();
            (
                component.id.as_str(),
                component.package.as_deref().unwrap(),
                details.status,
                details
                    .source_evidence
                    .as_ref()
                    .map(|evidence| evidence.path.as_str()),
            )
        })
        .collect();
    assert_eq!(
        observed,
        [
            (
                "ui.badge",
                "@acme/ui/badge",
                RegistryExtractionStatus::Complete,
                Some("design-system/src/badge.tsx"),
            ),
            (
                "ui.button",
                "@acme/ui/button",
                RegistryExtractionStatus::Complete,
                Some("design-system/src/button.tsx"),
            ),
            (
                "ui.panel",
                "@acme/ui/panel",
                RegistryExtractionStatus::Complete,
                Some("design-system/src/panel.tsx"),
            ),
            (
                "wrong.panel",
                "@acme/ui/button",
                RegistryExtractionStatus::Unavailable,
                None,
            ),
        ]
    );
}

#[test]
fn discovers_props_from_a_same_file_definition_object() -> io::Result<()> {
    let details = discover_documented_button(
        r#"const sizes = ['small', 'large'] as const;
const defs = {
  size: { type: 'enum', values: sizes, default: 'small' },
  tone: { type: 'enum', values: ['solid', 'soft'] as const },
  mixed: { type: 'enum', values: [1, '1', 2, true, false, true] },
  enabled: { type: 'boolean', required: true },
  label: { type: 'string', responsive: true },
  count: { type: 'number', default: -2 },
  custom: { type: 'custom-value' },
} as const satisfies Record<string, unknown>;
type Props = Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        serde_json::to_value(parameters).unwrap(),
        serde_json::json!([
            {
                "name": "size", "type_kind": "enum", "type_text": "\"small\" | \"large\"",
                "allowed_values": ["small", "large"], "default": "'small'", "required": false
            },
            {
                "name": "tone", "type_kind": "enum", "type_text": "\"solid\" | \"soft\"",
                "allowed_values": ["solid", "soft"], "required": false
            },
            {
                "name": "mixed", "type_kind": "enum", "type_text": "1 | \"1\" | 2 | true | false",
                "allowed_values": ["1", "2", "true", "false"], "required": false
            },
            {"name": "enabled", "type_kind": "boolean", "type_text": "boolean", "required": true},
            {"name": "label", "type_kind": "string", "type_text": "string", "required": false},
            {"name": "count", "type_kind": "number", "type_text": "number", "default": "-2", "required": false},
            {"name": "custom", "type_text": "custom-value", "required": false}
        ])
    );
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn discovers_imported_definitions_spreads_and_values_in_source_order() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import { buttonDefs as defs } from './button-props.js';
type Props = Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
        &[
            (
                "src/button-props.ts",
                r#"import { shared, sizes } from './shared';
export const buttonDefs = {
  label: { type: 'string' },
  ...shared,
  size: { type: 'enum', values: sizes },
  enabled: { type: 'boolean', default: true },
};"#,
            ),
            (
                "src/shared/index.ts",
                r#"const common = { enabled: { type: 'boolean', default: false } };
export { common as shared };
export const sizes = ['large', 'small'] as const;"#,
            ),
        ],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["label", "enabled", "size"]
    );
    assert_eq!(parameters[1].default.as_deref(), Some("true"));
    assert_eq!(parameters[2].allowed_values, ["large", "small"]);
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn discovers_definition_object_aliases_extended_by_props_with_a_native_base() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import * as React from 'react';
const defs = { enabled: { type: 'boolean' } };
interface Props extends React.ComponentPropsWithoutRef<'button'>, OwnProps, Shape<typeof extra> {}
type OwnProps = Anything<typeof defs>;
const extra = { label: { type: 'string' } };
export const Button = React.forwardRef<HTMLButtonElement, Props>((props, ref) =>
  <button ref={ref} />
);"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["...", "enabled", "label"]
    );
    assert_eq!(parameters[0].package.as_deref(), Some("react"));
    assert_eq!(
        parameters[1].type_kind,
        Some(RegistryParameterTypeKind::Boolean)
    );
    assert_eq!(
        parameters[2].type_kind,
        Some(RegistryParameterTypeKind::String)
    );
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn discovers_definition_objects_and_aliases_in_props_intersections() -> io::Result<()> {
    let details = discover_documented_button(
        r#"type Shape<T> = { helperField: T };
type Props = OwnProps & Shape<typeof second> & {count: number};
type OwnProps = Anything<typeof first>;
const first = { enabled: { type: 'boolean' } };
const second = { label: { type: 'string' } };
export function Button(props: Props) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["enabled", "label", "count"]
    );
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn discovers_a_direct_definition_object_props_annotation() -> io::Result<()> {
    let details = discover_documented_button(
        r#"const defs = { enabled: { type: 'boolean', required: true } };
export function Button(props: Types.Shape<typeof defs>) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "enabled");
    assert_eq!(parameters[0].required, Some(true));
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn keeps_resolved_props_when_definition_imports_are_unavailable() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import { externalDefs } from 'external-package';
import { shared, sizes } from '../outside';
const defs = {
  enabled: { type: 'boolean' },
  stale: { type: 'string', default: 'old', required: true },
  ...shared,
  size: { type: 'enum', values: sizes },
  enabled: { type: 'number' },
  label: { type: 'string' },
};
type Props = Anything<typeof externalDefs> & Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
        &[(
            "outside.ts",
            r#"export const shared = { outside: { type: 'string' } };
export const sizes = ['small', 'large'];"#,
        )],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["enabled", "label"]
    );
    assert_eq!(
        parameters[0].type_kind,
        Some(RegistryParameterTypeKind::Number)
    );
    let gaps: Vec<_> = details
        .field_gaps
        .iter()
        .map(|gap| gap.reason.as_str())
        .collect();
    assert_eq!(gaps.len(), 3);
    assert!(
        gaps.iter()
            .any(|reason| reason
                .contains("props intersection member `Anything<typeof externalDefs>`")),
        "{gaps:?}"
    );
    assert!(
        gaps.iter()
            .any(|reason| reason.contains("definition object `defs` spread `shared`")),
        "{gaps:?}"
    );
    assert!(
        gaps.iter()
            .any(|reason| reason.contains("definition object `defs` entry `size`")),
        "{gaps:?}"
    );
    Ok(())
}

#[test]
fn keeps_valid_entries_when_a_definition_key_cannot_be_resolved() -> io::Result<()> {
    let details = discover_documented_button(
        r#"const defs = {
  [getName()]: { type: 'number' },
  label: { type: 'string' },
};
type Props = Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "label");
    assert_eq!(details.field_gaps.len(), 1);
    assert!(
        details.field_gaps[0]
            .reason
            .contains("definition object `defs`")
    );
    Ok(())
}

#[test]
fn keeps_the_inherited_gap_for_objects_without_definition_shape() -> io::Result<()> {
    let details = discover_documented_button(
        r#"const ordinary = { enabled: { type: 'boolean' }, label: { value: 'text' } };
type OwnProps = Anything<typeof ordinary>;
interface Props extends OwnProps { count: number }
export function Button(props: Props) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "count");
    assert_eq!(parameters[0].type_kind, None);
    assert_eq!(details.field_gaps.len(), 1);
    assert_eq!(
        details.field_gaps[0].reason,
        "props type `Props` inherits fields that require type resolution"
    );
    Ok(())
}

#[test]
fn keeps_entries_after_a_cyclic_spread() -> io::Result<()> {
    let details = discover_documented_button(
        r#"const defs = { enabled: { type: 'boolean' }, ...shared };
const shared = { ...defs, label: { type: 'string' } };
type Props = Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["label"]
    );
    assert_eq!(details.field_gaps.len(), 1);
    assert!(
        details.field_gaps[0]
            .reason
            .contains("definition object `shared` spread `defs`")
    );
    Ok(())
}

#[test]
fn discovers_definition_objects_forwarded_by_a_relative_module() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import type { defs } from './props';
type Props = Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
        &[
            (
                "src/props.ts",
                "export { localDefs as defs } from './definitions';",
            ),
            (
                "src/definitions.ts",
                "export const localDefs = { label: { type: 'string' } };",
            ),
        ],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "label");
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn keeps_existing_props_facts_when_the_typeof_import_is_opaque() -> io::Result<()> {
    let imports = "import { VariantProps } from 'class-variance-authority';\n\
                   import { buttonVariants } from '@/variants';\n";
    let inherited = discover_documented_button(&format!(
        "{imports}
interface Props extends VariantProps<typeof buttonVariants> {{ count: number }}
export function Button(props: Props) {{ return <button />; }}"
    ))?;
    let parameters = inherited.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "count");
    assert_eq!(parameters[0].type_kind, None);
    assert_eq!(inherited.field_gaps.len(), 1);
    assert_eq!(
        inherited.field_gaps[0].reason,
        "props type `Props` inherits fields that require type resolution"
    );

    let direct = discover_documented_button(&format!(
        "{imports}
export function Button(props: VariantProps<typeof buttonVariants>) {{ return <button />; }}"
    ))?;
    let parameters = direct.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "props");
    assert_eq!(
        parameters[0].package.as_deref(),
        Some("class-variance-authority")
    );
    assert!(direct.field_gaps.is_empty());
    Ok(())
}

#[test]
fn invalidates_overridden_parameters_through_nested_definition_spreads() -> io::Result<()> {
    let details = discover_documented_button(
        r#"import { externalSizes, responsive } from 'external-package';
const base = {
  size: { type: 'enum', values: ['1', '2'], default: '1' },
  width: { type: 'number', default: 100 },
  enabled: { type: 'boolean' },
};
const shared = {
  size: { type: 'enum', values: externalSizes, default: '9' },
  width: { type: 'string', ...responsive },
};
const left = { ...shared };
const right = { ...shared };
const defs = { ...base, ...left, ...right, label: { type: 'string' } };
type Props = Anything<typeof defs>;
export function Button(props: Props) { return <button />; }"#,
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["enabled", "label"]
    );
    let gaps: Vec<_> = details
        .field_gaps
        .iter()
        .map(|gap| gap.reason.as_str())
        .collect();
    assert_eq!(
        gaps,
        [
            "definition object `shared` entry `size` requires value resolution",
            "definition object `shared` entry `width` requires value resolution",
        ]
    );
    Ok(())
}

#[test]
fn resolves_star_exports_with_cycles_and_explicit_export_precedence() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import { defs, shared, sizes } from './props';
const own = { ...shared, size: { type: 'enum', values: sizes } };
type Props = Shape<typeof defs> & Shape<typeof own>;
export function Button(props: Props) { return <button />; }"#,
        &[
            (
                "src/props/index.ts",
                r#"
export * from '../barrel';
export * from '../definitions';
export { selected as defs } from '../definitions';
"#,
            ),
            (
                "src/barrel.ts",
                "export * from './props'; export * from './definitions';",
            ),
            (
                "src/definitions.ts",
                r#"
export const defs = { ignored: { type: 'number' } };
export const selected = { label: { type: 'string' } };
export const shared = { enabled: { type: 'boolean' } };
export const sizes = ['small', 'large'];
"#,
            ),
        ],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(
        parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["label", "enabled", "size"]
    );
    assert_eq!(parameters[2].allowed_values, ["small", "large"]);
    assert!(details.field_gaps.is_empty());
    Ok(())
}

#[test]
fn skips_ambiguous_names_and_defaults_from_star_exports() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import defaultDefs, { shared } from './props';
const defs = { ...shared, ...defaultDefs, label: { type: 'string' } };
export function Button(props: Shape<typeof defs>) { return <button />; }"#,
        &[
            (
                "src/props.ts",
                "export * from './one'; export * from './two';",
            ),
            (
                "src/one.ts",
                "export const shared = { one: { type: 'string' } }; export default shared;",
            ),
            (
                "src/two.ts",
                "export const shared = { two: { type: 'string' } };",
            ),
        ],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "label");
    let gaps: Vec<_> = details
        .field_gaps
        .iter()
        .map(|gap| gap.reason.as_str())
        .collect();
    assert_eq!(
        gaps,
        [
            "definition object `defs` spread `shared` requires value resolution",
            "definition object `defs` spread `defaultDefs` requires value resolution",
        ]
    );
    Ok(())
}

#[test]
fn explicit_namespace_export_shadows_definition_from_star_export() -> io::Result<()> {
    let details = discover_button_with_sources(
        r#"import { shared } from './props';
const defs = { ...shared, label: { type: 'string' } };
export function Button(props: Shape<typeof defs>) { return <button />; }"#,
        &[
            (
                "src/props.ts",
                "export * as shared from './one'; export * from './one';",
            ),
            (
                "src/one.ts",
                "export const shared = { extra: { type: 'string' } };",
            ),
        ],
    )?;
    let parameters = details.signature.unwrap().parameters;
    assert_eq!(parameters.len(), 1);
    assert_eq!(parameters[0].name, "label");
    assert_eq!(details.field_gaps.len(), 1);
    assert_eq!(
        details.field_gaps[0].reason,
        "definition object `defs` spread `shared` requires value resolution"
    );
    Ok(())
}
