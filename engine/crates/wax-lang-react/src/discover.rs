//! React registry symbol discovery.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use swc_common::{GLOBALS, Globals, Mark, Span, Spanned, SyntaxContext};
use swc_ecma_ast::{
    Callee, Decl, DefaultDecl, Expr, Function, Id, ImportSpecifier, MemberProp, Module, ModuleDecl,
    ModuleItem, Pat, Stmt, TsEntityName, TsFnOrConstructorType, TsFnParam, TsKeywordTypeKind,
    TsType, TsTypeElement, TsUnionOrIntersectionType, VarDeclKind, VarDeclarator,
};
use swc_ecma_transforms_base::resolver;
use swc_ecma_visit::VisitMutWith;
use wax_contract::{Diagnostic, DiagnosticSeverity, SourceLocation};
use wax_lang_api::{DiscoveredRegistrySymbol, npm_import_package_root};

use crate::component_detect::{
    LocalValue, LocalValues, block_returns_element, class_returns_jsx, expression_returns_element,
    expression_returns_jsx, function_returns_jsx, is_jsx_expression, is_pascal_case,
    module_export_name, simple_binding_ident,
};
use crate::component_scope::peel_expr;
use crate::extract::is_path_like_import;
use crate::files::is_declaration_file;
use crate::public_exports::{DiscoverySources, PackageManifest, package_for_file, public_bindings};
use crate::swc_parse::{ParsedReactModule, ReactParseOutcome, parse_react_source_file};

pub(crate) const DAMAGED_PACKAGE_MANIFEST: &str = "discover_package_manifest_damaged";

/// Result of discovering React registry symbols from source roots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverSymbolsResult {
    /// Discovered design-system symbols with optional package identity.
    pub components: Vec<DiscoveredRegistrySymbol>,
    /// Structured diagnostics emitted while discovering symbols.
    pub diagnostics: Vec<Diagnostic>,
}

impl DiscoverSymbolsResult {
    /// Returns discovered symbol names in stable order.
    #[must_use]
    pub fn symbols(&self) -> Vec<String> {
        DiscoveredRegistrySymbol::symbol_names(&self.components)
    }
}

/// Errors produced while discovering React registry symbols or enriching
/// registry details from source.
#[derive(Debug)]
pub enum ReactDiscoverError {
    /// The request contains an invalid language id.
    InvalidLanguageId(String),
    /// A configured discovery root does not exist.
    MissingRoot(PathBuf),
    /// The input or enriched registry violates the shared registry contract.
    InvalidRegistry(wax_contract::RegistryError),
    /// A filesystem operation failed.
    Io {
        /// Human-readable context.
        context: String,
        /// Underlying I/O error.
        source: std::io::Error,
    },
}

impl std::fmt::Display for ReactDiscoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLanguageId(id) => write!(f, "invalid react language id: {id}"),
            Self::MissingRoot(path) => {
                write!(f, "discovery root does not exist: {}", path.display())
            }
            Self::InvalidRegistry(error) => write!(f, "invalid React registry: {error}"),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for ReactDiscoverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidLanguageId(_) | Self::MissingRoot(_) => None,
            Self::InvalidRegistry(error) => Some(error),
            Self::Io { source, .. } => Some(source),
        }
    }
}

pub(crate) type DamagedReactSources = BTreeMap<String, Option<Rc<PackageManifest>>>;

#[derive(Debug, Default)]
pub(crate) struct DamagedReactManifests(pub BTreeSet<PathBuf>);

/// Successfully parsed React source file with package metadata.
#[derive(Debug)]
pub(crate) struct ParsedReactSourceFile {
    /// Nearest named npm package, when available.
    pub package: Option<Rc<PackageManifest>>,
    /// Parsed module AST and source metadata (`parsed.file` is repo-relative).
    pub parsed: ParsedReactModule,
    /// SWC resolver contexts for unresolved references and module-level bindings.
    pub binding_contexts: (SyntaxContext, SyntaxContext),
}

/// Discovers likely public React design-system component symbols from source roots.
///
/// Files that fail to parse are skipped and reported as diagnostics so discovery can
/// continue with the remaining React sources.
///
/// # Errors
///
/// Returns [`ReactDiscoverError::MissingRoot`] for a nonexistent root or
/// [`ReactDiscoverError::Io`] when source discovery or reading fails.
pub fn discover_registry_symbols(
    parse_root: &Path,
    roots: &[PathBuf],
) -> Result<DiscoverSymbolsResult, ReactDiscoverError> {
    let mut diagnostics = Vec::new();
    let (parsed_files, damaged_paths, _) =
        collect_and_parse_react_sources(parse_root, roots, true, &mut diagnostics)?;

    let sources = DiscoverySources::new(&parsed_files, &damaged_paths);
    let mut components = BTreeMap::<String, Option<String>>::new();
    for binding in public_bindings(parse_root, roots, &sources, &mut diagnostics).bindings {
        if let Some(symbol) = binding.component_symbol {
            insert_discovered_symbol(
                &mut components,
                &mut diagnostics,
                symbol,
                binding.package.map(str::to_owned),
            );
        }
    }

    Ok(DiscoverSymbolsResult {
        components: components
            .into_iter()
            .map(|(symbol, package)| DiscoveredRegistrySymbol::new(symbol, package))
            .collect(),
        diagnostics,
    })
}

/// Walks React roots, parses each file, appends parse diagnostics, and returns
/// successful parses plus repo-relative paths that failed to parse.
///
/// # Errors
///
/// Returns [`ReactDiscoverError::MissingRoot`] for a nonexistent root or
/// [`ReactDiscoverError::Io`] when source discovery or reading fails.
pub(crate) fn collect_and_parse_react_sources(
    parse_root: &Path,
    roots: &[PathBuf],
    include_declarations: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<
    (
        Vec<ParsedReactSourceFile>,
        DamagedReactSources,
        DamagedReactManifests,
    ),
    ReactDiscoverError,
> {
    let mut source_files = Vec::new();
    for root in roots {
        if !root.exists() {
            return Err(ReactDiscoverError::MissingRoot(root.clone()));
        }
        collect_react_files(root, &mut source_files, include_declarations).map_err(|source| {
            ReactDiscoverError::Io {
                context: format!("read React root {}", root.display()),
                source,
            }
        })?;
    }
    source_files.sort();
    source_files.dedup();

    let mut parsed_files = Vec::new();
    let mut damaged_paths = BTreeMap::new();
    let mut manifests = BTreeMap::new();
    let mut damaged_manifests = BTreeSet::new();
    for file_path in source_files {
        let relative_path = repo_relative_path(parse_root, &file_path);
        let package = match package_for_file(parse_root, Path::new(&relative_path), &mut manifests)
        {
            Ok(package) => package,
            Err(directory) => {
                damaged_manifests.insert(directory.join("package.json"));
                None
            }
        };
        match parse_react_source_file(parse_root, Path::new(&relative_path)).map_err(|err| {
            let source = match err {
                crate::ReactParseError::Io { source, .. } => source,
                other => std::io::Error::other(other),
            };
            ReactDiscoverError::Io {
                context: format!("read React source {relative_path}"),
                source,
            }
        })? {
            ReactParseOutcome::Parsed(mut parsed) => {
                let binding_contexts = resolve_react_bindings(&mut parsed.module);
                parsed_files.push(ParsedReactSourceFile {
                    package,
                    parsed,
                    binding_contexts,
                });
            }
            ReactParseOutcome::Failed(diagnostic) => {
                damaged_paths.insert(relative_path, package);
                diagnostics.push(diagnostic);
            }
        }
    }

    diagnostics.extend(damaged_manifests.iter().map(|path| Diagnostic {
        severity: DiagnosticSeverity::Warning,
        code: DAMAGED_PACKAGE_MANIFEST.to_owned(),
        message: "could not read a valid package manifest".to_owned(),
        location: Some(SourceLocation {
            file: path.to_string_lossy().into_owned(),
            line: 1,
            column: None,
            root_group: None,
        }),
    }));
    Ok((
        parsed_files,
        damaged_paths,
        DamagedReactManifests(damaged_manifests),
    ))
}

pub(crate) fn resolve_react_bindings(module: &mut Module) -> (SyntaxContext, SyntaxContext) {
    GLOBALS.set(&Globals::new(), || {
        let unresolved = Mark::new();
        let top_level = Mark::new();
        module.visit_mut_with(&mut resolver(unresolved, top_level, true));
        (
            SyntaxContext::empty().apply_mark(unresolved),
            SyntaxContext::empty().apply_mark(top_level),
        )
    })
}

fn insert_discovered_symbol(
    components: &mut BTreeMap<String, Option<String>>,
    diagnostics: &mut Vec<Diagnostic>,
    symbol: String,
    package: Option<String>,
) {
    if let Some(existing) = components.get(&symbol) {
        if existing.as_ref() != package.as_ref() && existing.is_some() && package.is_some() {
            diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "discover_package_conflict".to_owned(),
                message: format!(
                    "symbol '{symbol}' was discovered in multiple packages; omitting package metadata"
                ),
                location: None,
            });
            components.insert(symbol, None);
        }
        return;
    }

    components.insert(symbol, package);
}

/// Returns `file_path` relative to `parse_root`, or the full path when it is not
/// under `parse_root`.
///
/// The fallback keeps the full path so the file can still be read; reducing it
/// to a bare file name would point at a different (usually missing) file.
pub(crate) fn repo_relative_path(parse_root: &Path, file_path: &Path) -> String {
    file_path
        .strip_prefix(parse_root)
        .unwrap_or(file_path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn collect_react_files(
    dir: &Path,
    files: &mut Vec<PathBuf>,
    include_declarations: bool,
) -> Result<(), std::io::Error> {
    collect_discovery_files(dir, files, &|path, _| {
        is_supported_react_source(path) || (include_declarations && is_declaration_file(path))
    })
}

pub(crate) fn collect_discovery_css_files(roots: &[PathBuf]) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for root in roots {
        if !is_ignored_discovery_dir(root) && !fs::symlink_metadata(root)?.is_symlink() {
            collect_discovery_files(root, &mut files, &|path, file_type| {
                file_type.is_file() && crate::files::is_css_file(path)
            })?;
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn collect_discovery_files(
    dir: &Path,
    files: &mut Vec<PathBuf>,
    accepts: &impl Fn(&Path, fs::FileType) -> bool,
) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = fs::symlink_metadata(&path)?.file_type();
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if is_ignored_discovery_dir(&path) {
                continue;
            }
            collect_discovery_files(&path, files, accepts)?;
        } else if accepts(&path, file_type) {
            files.push(path);
        }
    }
    Ok(())
}

fn is_ignored_discovery_dir(path: &Path) -> bool {
    path.components().any(|component| {
        ["node_modules", "generated", "__generated__"]
            .iter()
            .any(|name| component.as_os_str() == *name)
    })
}

fn is_supported_react_source(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if is_declaration_file(path)
        || name.ends_with(".stories.js")
        || name.ends_with(".stories.jsx")
        || name.ends_with(".stories.ts")
        || name.ends_with(".stories.tsx")
        || name.ends_with(".spec.js")
        || name.ends_with(".spec.jsx")
        || name.ends_with(".spec.ts")
        || name.ends_with(".spec.tsx")
        || name.ends_with(".test.js")
        || name.ends_with(".test.jsx")
        || name.ends_with(".test.ts")
        || name.ends_with(".test.tsx")
    {
        return false;
    }
    name.ends_with(".jsx")
        || name.ends_with(".tsx")
        || name.ends_with(".js")
        || name.ends_with(".ts")
}

#[derive(Debug, Default)]
pub(crate) struct ReactWrapperCallees<'a> {
    locals: LocalValues<'a>,
    imports: HashMap<Id, ReactDiscoveryImport>,
    types: HashMap<Id, &'a Decl>,
    imported_components: BTreeSet<Id>,
}

#[derive(Clone, Copy)]
pub(crate) struct ComponentType<'a> {
    pub(crate) span: Span,
    pub(crate) props: Option<&'a TsType>,
}

#[derive(Debug)]
struct ReactDiscoveryImport {
    package: ImportPackage,
    name: ImportName,
    type_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportPackage {
    React,
    ReactDom,
    MuiTypes,
    BaseUi,
    Relative,
    External,
}

#[derive(Debug)]
enum ImportName {
    Named(String),
    Default,
    Namespace,
}

pub(crate) fn is_base_ui_package(package: &str) -> bool {
    matches!(package, "@base-ui/react" | "@base-ui-components/react")
}

pub(crate) fn react_wrapper_callees(items: &[ModuleItem]) -> ReactWrapperCallees<'_> {
    let mut callees = ReactWrapperCallees {
        locals: LocalValues::collect(items),
        ..ReactWrapperCallees::default()
    };

    for item in items {
        let import = match item {
            ModuleItem::ModuleDecl(ModuleDecl::Import(import)) => import,
            ModuleItem::Stmt(Stmt::Decl(decl))
            | ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(swc_ecma_ast::ExportDecl {
                decl,
                ..
            })) => {
                let ident = match decl {
                    Decl::TsTypeAlias(alias) => Some(&alias.id),
                    Decl::TsInterface(interface) => Some(&interface.id),
                    Decl::TsModule(module) => module.id.as_ident(),
                    _ => None,
                };
                if let Some(ident) = ident {
                    callees.types.insert(ident.to_id(), decl);
                }
                continue;
            }
            _ => continue,
        };
        let source = import.src.value.to_string_lossy();
        let package = match source.as_ref() {
            "react" => ImportPackage::React,
            "react-dom" => ImportPackage::ReactDom,
            "@mui/types" => ImportPackage::MuiTypes,
            source if is_path_like_import(source) => ImportPackage::Relative,
            source => match npm_import_package_root(source).as_str() {
                package if is_base_ui_package(package) => ImportPackage::BaseUi,
                "react" | "react-dom" => continue,
                _ => ImportPackage::External,
            },
        };
        for specifier in &import.specifiers {
            let (local, name, type_only) = match specifier {
                ImportSpecifier::Named(named) => (
                    &named.local,
                    ImportName::Named(
                        named
                            .imported
                            .as_ref()
                            .map_or_else(|| named.local.sym.to_string(), module_export_name),
                    ),
                    import.type_only || named.is_type_only,
                ),
                ImportSpecifier::Default(default) => {
                    (&default.local, ImportName::Default, import.type_only)
                }
                ImportSpecifier::Namespace(namespace) => {
                    (&namespace.local, ImportName::Namespace, import.type_only)
                }
            };
            callees.imports.insert(
                local.to_id(),
                ReactDiscoveryImport {
                    package,
                    name,
                    type_only,
                },
            );
        }
    }

    callees
}

impl<'a> ReactWrapperCallees<'a> {
    pub(crate) fn component_annotation_props(&self, pattern: &'a Pat) -> Option<&'a TsType> {
        self.component_annotation(pattern)?.props
    }

    fn component_annotation(&self, pattern: &'a Pat) -> Option<ComponentType<'a>> {
        let Pat::Ident(binding) = pattern else {
            return None;
        };
        self.component_type(&binding.type_ann.as_ref()?.type_ann)
    }

    pub(crate) fn declared_component_type(
        &self,
        declarator: &'a VarDeclarator,
    ) -> Option<ComponentType<'a>> {
        self.component_annotation(&declarator.name)
            .or_else(|| self.asserted_component_type(declarator.init.as_deref()?))
    }

    pub(crate) fn asserted_component_type(&self, expr: &'a Expr) -> Option<ComponentType<'a>> {
        match expr.unwrap_parens() {
            Expr::TsAs(assertion) => self.component_type(&assertion.type_ann),
            Expr::TsTypeAssertion(assertion) => self.component_type(&assertion.type_ann),
            _ => None,
        }
    }

    pub(crate) fn static_member_annotation(
        &self,
        declarator: &'a VarDeclarator,
        name: &str,
    ) -> Option<&'a TsType> {
        let Pat::Ident(binding) = &declarator.name else {
            return None;
        };
        let annotation = binding
            .type_ann
            .as_ref()
            .map(|ann| ann.type_ann.as_ref())
            .or_else(|| match declarator.init.as_deref()?.unwrap_parens() {
                Expr::TsAs(assertion) => Some(assertion.type_ann.as_ref()),
                Expr::TsTypeAssertion(assertion) => Some(assertion.type_ann.as_ref()),
                _ => None,
            })?;
        let mut pending = vec![annotation];
        let mut visited = BTreeSet::new();
        let mut result = None;
        while let Some(ty) = pending.pop() {
            let members = match ty {
                TsType::TsParenthesizedType(paren) => {
                    pending.push(&paren.type_ann);
                    continue;
                }
                TsType::TsUnionOrIntersectionType(
                    TsUnionOrIntersectionType::TsIntersectionType(intersection),
                ) => {
                    pending.extend(intersection.types.iter().map(Box::as_ref));
                    continue;
                }
                TsType::TsTypeLit(literal) => &literal.members,
                TsType::TsTypeRef(reference) => {
                    let Some(ident) = reference.type_name.as_ident() else {
                        continue;
                    };
                    if !visited.insert(ident.to_id()) {
                        continue;
                    }
                    match self.types.get(&ident.to_id()) {
                        Some(Decl::TsTypeAlias(alias)) => {
                            pending.push(&alias.type_ann);
                            continue;
                        }
                        Some(Decl::TsInterface(interface)) => &interface.body.body,
                        _ => continue,
                    }
                }
                _ => continue,
            };
            for property in members
                .iter()
                .filter_map(TsTypeElement::as_ts_property_signature)
            {
                if !property.computed && property.key.is_ident_ref_to(name) {
                    if result.is_some() {
                        return None;
                    }
                    result = Some(&property.type_ann.as_ref()?.type_ann);
                }
            }
        }
        result.map(Box::as_ref)
    }

    pub(crate) fn add_imported_component(&mut self, id: Id) {
        self.imported_components.insert(id);
    }

    pub(crate) fn is_component_interface(&self, declaration: &Decl) -> bool {
        match declaration {
            Decl::TsTypeAlias(alias) => self.component_type(&alias.type_ann).is_some(),
            Decl::TsInterface(interface) => self.interface_props(&interface.body.body).is_some(),
            _ => false,
        }
    }

    pub(crate) fn component_type(&self, annotation: &'a TsType) -> Option<ComponentType<'a>> {
        self.component_type_with_visited(annotation, &mut BTreeSet::new())
    }

    fn component_type_with_visited(
        &self,
        annotation: &'a TsType,
        visited: &mut BTreeSet<Id>,
    ) -> Option<ComponentType<'a>> {
        let mut ty = annotation;
        let props = loop {
            match ty {
                TsType::TsParenthesizedType(paren) => ty = &paren.type_ann,
                TsType::TsUnionOrIntersectionType(
                    TsUnionOrIntersectionType::TsIntersectionType(intersection),
                ) => {
                    break intersection
                        .types
                        .iter()
                        .find_map(|part| {
                            self.component_type_with_visited(part, &mut visited.clone())
                        })?
                        .props;
                }
                TsType::TsFnOrConstructorType(TsFnOrConstructorType::TsFnType(function)) => {
                    break self.callable_props(&function.params, &function.type_ann.type_ann)?;
                }
                TsType::TsTypeLit(literal) => break self.interface_props(&literal.members)?,
                TsType::TsTypeRef(reference) => {
                    match self.imported_type(&reference.type_name) {
                        Some((
                            ImportPackage::React,
                            "FC"
                            | "FunctionComponent"
                            | "ComponentType"
                            | "ComponentClass"
                            | "ForwardRefExoticComponent"
                            | "NamedExoticComponent"
                            | "ExoticComponent",
                        )) => {
                            break reference
                                .type_params
                                .as_deref()
                                .and_then(|args| args.params.first())
                                .map(Box::as_ref);
                        }
                        Some((ImportPackage::MuiTypes, "OverridableComponent")) => break None,
                        _ => {}
                    }
                    let ident = reference.type_name.as_ident()?;
                    if self.imported_components.contains(&ident.to_id()) {
                        break None;
                    }
                    if !visited.insert(ident.to_id()) {
                        return None;
                    }
                    match self.types.get(&ident.to_id())? {
                        Decl::TsTypeAlias(alias) => ty = &alias.type_ann,
                        Decl::TsInterface(interface) => {
                            break self.interface_props(&interface.body.body)?;
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        };
        Some(ComponentType {
            span: annotation.span(),
            props,
        })
    }

    fn interface_props(&self, members: &'a [TsTypeElement]) -> Option<Option<&'a TsType>> {
        let mut calls = members
            .iter()
            .filter_map(TsTypeElement::as_ts_call_signature_decl);
        let first = calls.next()?;
        let props = self.callable_props(&first.params, &first.type_ann.as_ref()?.type_ann)?;
        // Overloads can prove eligibility while leaving the public props ambiguous.
        let mut overloaded = false;
        for call in calls {
            self.callable_props(&call.params, &call.type_ann.as_ref()?.type_ann)?;
            overloaded = true;
        }
        Some(if overloaded { None } else { props })
    }

    fn callable_props(
        &self,
        params: &'a [TsFnParam],
        result: &TsType,
    ) -> Option<Option<&'a TsType>> {
        if !self.element_type(result) {
            return None;
        }
        Some(
            match params.first() {
                Some(TsFnParam::Ident(ident)) => ident.type_ann.as_deref(),
                Some(TsFnParam::Object(object)) => object.type_ann.as_deref(),
                _ => None,
            }
            .map(|annotation| annotation.type_ann.as_ref()),
        )
    }

    fn element_type(&self, ty: &TsType) -> bool {
        match ty {
            TsType::TsParenthesizedType(paren) => self.element_type(&paren.type_ann),
            TsType::TsUnionOrIntersectionType(TsUnionOrIntersectionType::TsUnionType(union)) => {
                let mut results = union.types.iter().filter(|ty| {
                    !matches!(ty.as_ref(), TsType::TsKeywordType(keyword)
                        if matches!(keyword.kind, TsKeywordTypeKind::TsNullKeyword | TsKeywordTypeKind::TsUndefinedKeyword))
                }).peekable();
                results.peek().is_some() && results.all(|ty| self.element_type(ty))
            }
            TsType::TsTypeRef(reference) => {
                if matches!(
                    self.imported_type(&reference.type_name),
                    Some((ImportPackage::React, "ReactElement"))
                ) {
                    return true;
                }
                let Some(qualified) = reference.type_name.as_ts_qualified_name() else {
                    return false;
                };
                qualified.right.sym == "Element"
                    && match &qualified.left {
                        TsEntityName::Ident(jsx) => match self.imports.get(&jsx.to_id()) {
                            Some(import) => {
                                import.package == ImportPackage::React
                                    && matches!(&import.name, ImportName::Named(name) if name == "JSX")
                            }
                            None => jsx.sym == "JSX" && !self.types.contains_key(&jsx.to_id()),
                        },
                        TsEntityName::TsQualifiedName(jsx) => {
                            jsx.right.sym == "JSX"
                                && jsx
                                    .left
                                    .as_ident()
                                    .and_then(|root| self.imports.get(&root.to_id()))
                                    .is_some_and(|import| {
                                        import.package == ImportPackage::React
                                            && matches!(
                                                import.name,
                                                ImportName::Default | ImportName::Namespace
                                            )
                                    })
                        }
                    }
            }
            _ => false,
        }
    }

    fn imported_type<'name>(
        &'name self,
        name: &'name TsEntityName,
    ) -> Option<(ImportPackage, &'name str)> {
        match name {
            TsEntityName::Ident(ident) => {
                let import = self.imports.get(&ident.to_id())?;
                let ImportName::Named(name) = &import.name else {
                    return None;
                };
                Some((import.package, name))
            }
            TsEntityName::TsQualifiedName(qualified) => {
                let import = self.imports.get(&qualified.left.as_ident()?.to_id())?;
                matches!(import.name, ImportName::Default | ImportName::Namespace)
                    .then_some((import.package, qualified.right.sym.as_ref()))
            }
        }
    }

    pub(crate) fn binding_is_written(&self, id: &Id) -> bool {
        self.locals.is_written(id)
    }

    pub(crate) fn returns_component_element(&self, function: &Function) -> bool {
        function.body.as_ref().is_some_and(|block| {
            block_returns_element(block, &|call, _| self.is_render_hook(&call.callee))
        })
    }

    pub(crate) fn expression_returns_component_element(&self, expr: &Expr) -> bool {
        expression_returns_element(expr, &|call, _| self.is_render_hook(&call.callee))
    }

    fn is_render_hook(&self, callee: &Callee) -> bool {
        self.matches(callee, ImportPackage::BaseUi, "useRender")
    }

    pub(crate) fn callback_returns_element(&self, expr: &Expr) -> bool {
        expression_returns_element(expr, &|call, jsx_bindings| {
            let Some(first) = call.args.first().filter(|arg| arg.spread.is_none()) else {
                return false;
            };
            self.matches(&call.callee, ImportPackage::React, "cloneElement")
                || (self.matches(&call.callee, ImportPackage::ReactDom, "createPortal")
                    && is_jsx_expression(&first.expr, jsx_bindings))
        })
    }

    pub(crate) fn returned_factory_parameter(&self, id: &Id) -> Option<usize> {
        let factory = self.locals.get(id)?;
        let (block, returned) = factory.factory_return()?;
        let mut expr = returned;
        let mut used_at = returned.span().lo;
        while let Expr::Ident(ident) = peel_expr(expr) {
            let id = ident.to_id();
            if self.locals.is_written(&id) {
                return None;
            }
            if let Some(position) = factory.parameter_position(&id) {
                return Some(position);
            }
            let block = block?;
            let LocalValue::Constant(init) = self.locals.factory_binding(block, &id)? else {
                return None;
            };
            if !block.span.contains(init.span()) || init.span().hi > used_at {
                return None;
            }
            used_at = init.span().lo;
            expr = init;
        }
        None
    }

    pub(crate) fn factory_component(&self, expr: &'a Expr) -> Option<LocalValue<'a>> {
        let Expr::Call(call) = expr.unwrap_parens() else {
            return None;
        };
        let Callee::Expr(callee) = &call.callee else {
            return None;
        };
        let Expr::Ident(factory) = callee.unwrap_parens() else {
            return None;
        };
        let factory = self.locals.get(&factory.to_id())?;
        let (block, returned) = factory.factory_return()?;
        if !factory.initialized_before(block, returned, call) {
            return None;
        }
        let binding = |ident: &swc_ecma_ast::Ident| {
            let id = ident.to_id();
            let value = match block {
                Some(block) => self.locals.factory_binding(block, &id),
                None => self.locals.get(&id),
            }?;
            value
                .initialized_before(block, returned, call)
                .then_some(value)
        };
        let callback_argument = |expr: &'a Expr| {
            let Expr::Ident(ident) = expr else {
                return expr;
            };
            let id = ident.to_id();
            if !self.locals.is_written(&id)
                && let Some(position) = factory.parameter_position(&id)
                && let Some(args) = call.args.get(..=position)
                && args.iter().all(|arg| arg.spread.is_none())
                && let Some(arg) = args.last()
                && matches!(arg.expr.unwrap_parens(), Expr::Arrow(_) | Expr::Fn(_))
            {
                return arg.expr.unwrap_parens();
            }
            expr
        };
        let value = match returned.unwrap_parens() {
            Expr::Ident(ident) => binding(ident)?,
            expr @ (Expr::Call(_) | Expr::Arrow(_) | Expr::Fn(_)) => LocalValue::Constant(expr),
            _ => return None,
        };
        match value {
            LocalValue::Function(function) if function_returns_jsx(function) => Some(value),
            LocalValue::Class(class) if class_returns_jsx(class) => Some(value),
            LocalValue::Constant(expr) => {
                let expr = expr.unwrap_parens();
                if expression_returns_jsx(expr) {
                    return Some(LocalValue::Constant(expr));
                }
                match self.resolve_wrapper_target(expr, callback_argument)?.0 {
                    Expr::Ident(ident) => match binding(ident)? {
                        value @ LocalValue::Function(function)
                            if function_returns_jsx(function) =>
                        {
                            Some(value)
                        }
                        value @ LocalValue::Class(class) if class_returns_jsx(class) => Some(value),
                        value @ LocalValue::Constant(expr) if expression_returns_jsx(expr) => {
                            Some(value)
                        }
                        _ => None,
                    },
                    callback => Some(LocalValue::Constant(callback)),
                }
            }
            _ => None,
        }
    }

    pub(crate) fn wrapper_target<'expr>(&self, expr: &'expr Expr) -> Option<&'expr Expr> {
        self.wrapper_target_with_props(expr)
            .map(|(target, _)| target)
    }

    pub(crate) fn wrapper_target_with_props<'expr>(
        &self,
        expr: &'expr Expr,
    ) -> Option<(&'expr Expr, Option<&'expr TsType>)> {
        self.resolve_wrapper_target(expr, |target| target)
    }

    fn resolve_wrapper_target<'expr>(
        &self,
        mut expr: &'expr Expr,
        callback_argument: impl Fn(&'expr Expr) -> &'expr Expr,
    ) -> Option<(&'expr Expr, Option<&'expr TsType>)> {
        loop {
            let Expr::Call(call) = expr.unwrap_parens() else {
                return None;
            };
            let [arg] = call.args.as_slice() else {
                return None;
            };
            if arg.spread.is_some() {
                return None;
            }
            let memo = self.matches(&call.callee, ImportPackage::React, "memo");
            if !memo && !self.matches(&call.callee, ImportPackage::React, "forwardRef") {
                return None;
            }
            expr = callback_argument(arg.expr.unwrap_parens());
            match expr {
                Expr::Call(_) if memo => continue,
                Expr::Ident(_) if memo => return Some((expr, None)),
                _ => {
                    let props_type =
                        match call.type_args.as_deref().map(|args| args.params.as_slice()) {
                            Some([_, props]) if !memo => Some(props.as_ref()),
                            _ => None,
                        };
                    return self
                        .callback_returns_element(expr)
                        .then_some((expr, props_type));
                }
            }
        }
    }

    pub(crate) fn is_external_component_alias(
        &self,
        kind: VarDeclKind,
        declarator: &VarDeclarator,
    ) -> bool {
        if kind != VarDeclKind::Const
            || !matches!(&declarator.name, Pat::Ident(binding) if is_pascal_case(&binding.id.sym))
        {
            return false;
        }

        let Some(init) = declarator.init.as_deref().map(Expr::unwrap_parens) else {
            return false;
        };
        let is_member = match init {
            Expr::Ident(_) => false,
            Expr::Member(member) if matches!(&member.prop, MemberProp::Ident(prop) if is_pascal_case(&prop.sym)) => {
                true
            }
            _ => return false,
        };
        let mut root = init;
        while let Expr::Member(member) = root {
            if !matches!(member.prop, MemberProp::Ident(_)) {
                return false;
            }
            root = member.obj.unwrap_parens();
        }
        let Expr::Ident(root) = root else {
            return false;
        };
        self.value_import(&root.to_id()).is_some_and(|import| {
            matches!(
                import.package,
                ImportPackage::BaseUi | ImportPackage::External
            ) && (is_member || !matches!(import.name, ImportName::Namespace))
        })
    }

    fn value_import(&self, id: &Id) -> Option<&ReactDiscoveryImport> {
        self.imports.get(id).filter(|import| !import.type_only)
    }

    fn matches(&self, callee: &Callee, package: ImportPackage, expected: &str) -> bool {
        let Callee::Expr(expr) = callee else {
            return false;
        };
        match &**expr {
            Expr::Ident(ident) => self.value_import(&ident.to_id()).is_some_and(|import| {
                import.package == package
                    && matches!(&import.name, ImportName::Named(name) if name == expected)
            }),
            Expr::Member(member)
                if let Expr::Ident(object) = &*member.obj
                    && matches!(&member.prop, MemberProp::Ident(prop) if prop.sym == expected) =>
            {
                self.value_import(&object.to_id()).is_some_and(|import| {
                    import.package == package
                        && matches!(import.name, ImportName::Default | ImportName::Namespace)
                })
            }
            _ => false,
        }
    }
}

pub(crate) fn local_component_bindings(
    items: &[ModuleItem],
    wrapper_callees: &ReactWrapperCallees<'_>,
    ambient: bool,
) -> BTreeSet<String> {
    let mut detected = BTreeSet::new();

    for item in items {
        if ambient {
            let declaration = match item {
                ModuleItem::Stmt(Stmt::Decl(decl)) => decl,
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => &export.decl,
                _ => continue,
            };
            if let Decl::Var(var) = declaration {
                detected.extend(var.decls.iter().filter_map(|declarator| {
                    wrapper_callees.declared_component_type(declarator)?;
                    simple_binding_ident(declarator).map(|(name, _)| name)
                }));
            }
        } else {
            collect_jsx_returning_declaration(item, &mut detected, wrapper_callees);
        }
    }

    if ambient {
        return detected;
    }
    let mut changed = true;
    while changed {
        changed = false;
        for item in items {
            if collect_wrapper_declaration(item, &mut detected, wrapper_callees) {
                changed = true;
            }
        }
    }

    detected
}

fn collect_jsx_returning_declaration(
    item: &ModuleItem,
    detected: &mut BTreeSet<String>,
    wrapper_callees: &ReactWrapperCallees<'_>,
) {
    match item {
        ModuleItem::Stmt(Stmt::Decl(decl)) => {
            collect_decl_component(decl, detected, wrapper_callees);
        }
        ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export_decl)) => {
            collect_decl_component(&export_decl.decl, detected, wrapper_callees);
        }
        ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(default_decl)) => {
            match &default_decl.decl {
                DefaultDecl::Fn(fn_expr)
                    if let Some(ident) = &fn_expr.ident
                        && wrapper_callees.returns_component_element(&fn_expr.function) =>
                {
                    detected.insert(ident.sym.to_string());
                }
                DefaultDecl::Class(class_expr)
                    if let Some(ident) = &class_expr.ident
                        && class_returns_jsx(&class_expr.class) =>
                {
                    detected.insert(ident.sym.to_string());
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn collect_decl_component(
    decl: &Decl,
    detected: &mut BTreeSet<String>,
    wrapper_callees: &ReactWrapperCallees<'_>,
) {
    match decl {
        Decl::Fn(fn_decl) if wrapper_callees.returns_component_element(&fn_decl.function) => {
            detected.insert(fn_decl.ident.sym.to_string());
        }
        Decl::Class(class_decl) if class_returns_jsx(&class_decl.class) => {
            detected.insert(class_decl.ident.sym.to_string());
        }
        Decl::Var(var_decl) => {
            for declarator in &var_decl.decls {
                if let Some((name, _)) = simple_binding_ident(declarator)
                    && (wrapper_callees.is_external_component_alias(var_decl.kind, declarator)
                        || declarator.init.as_deref().is_some_and(|init| {
                            wrapper_callees
                                .declared_component_type(declarator)
                                .is_some()
                                || wrapper_callees.expression_returns_component_element(init)
                        }))
                {
                    detected.insert(name);
                }
            }
        }
        _ => {}
    }
}

fn collect_wrapper_declaration(
    item: &ModuleItem,
    detected: &mut BTreeSet<String>,
    wrapper_callees: &ReactWrapperCallees<'_>,
) -> bool {
    match item {
        ModuleItem::Stmt(Stmt::Decl(Decl::Var(var_decl)))
        | ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(swc_ecma_ast::ExportDecl {
            decl: Decl::Var(var_decl),
            ..
        })) => var_decl.decls.iter().any(|declarator| {
            collect_wrapper_var_declarator(declarator, detected, wrapper_callees)
        }),
        _ => false,
    }
}

fn collect_wrapper_var_declarator(
    declarator: &VarDeclarator,
    detected: &mut BTreeSet<String>,
    wrapper_callees: &ReactWrapperCallees<'_>,
) -> bool {
    let Some((binding_name, _)) = simple_binding_ident(declarator) else {
        return false;
    };
    if detected.contains(&binding_name) {
        return false;
    }

    let Some(init) = declarator.init.as_deref() else {
        return false;
    };

    if wrapper_callees.factory_component(init).is_some()
        || detected_wrapper_target(init, detected, wrapper_callees).is_some()
    {
        return detected.insert(binding_name);
    }

    false
}

fn detected_wrapper_target<'a>(
    expr: &'a Expr,
    detected: &BTreeSet<String>,
    wrapper_callees: &ReactWrapperCallees<'_>,
) -> Option<&'a Expr> {
    let target = wrapper_callees.wrapper_target(expr)?;
    if let Expr::Ident(ident) = target
        && !detected.contains(ident.sym.as_ref())
    {
        return None;
    }
    Some(target)
}

pub(crate) fn default_expression_component<'a>(
    expr: &'a Expr,
    detected: &BTreeSet<String>,
    wrapper_callees: &ReactWrapperCallees<'a>,
) -> Option<String> {
    if expression_returns_jsx(expr) {
        return Some(expression_component_name(expr));
    }
    if wrapper_callees.asserted_component_type(expr).is_some()
        || wrapper_callees.factory_component(expr).is_some()
    {
        return Some("default".to_owned());
    }
    detected_wrapper_target(expr, detected, wrapper_callees).map(expression_component_name)
}

fn expression_component_name(expr: &Expr) -> String {
    let ident = match expr {
        Expr::Fn(function) => function.ident.as_ref(),
        Expr::Ident(ident) => Some(ident),
        _ => None,
    };
    ident.map_or_else(|| "default".to_owned(), |ident| ident.sym.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io;
    use std::path::Path;

    #[test]
    fn is_supported_react_source_excludes_tests_stories_and_d_ts() {
        assert!(is_supported_react_source(Path::new("Button.tsx")));
        assert!(is_supported_react_source(Path::new("Button.jsx")));
        assert!(is_supported_react_source(Path::new("Button.js")));
        assert!(!is_supported_react_source(Path::new("Button.test.tsx")));
        assert!(!is_supported_react_source(Path::new("Button.spec.ts")));
        assert!(!is_supported_react_source(Path::new("Button.stories.tsx")));
        assert!(!is_supported_react_source(Path::new("types.d.ts")));
    }

    #[test]
    fn repo_relative_path_keeps_full_path_outside_parse_root() {
        assert_eq!(
            repo_relative_path(
                Path::new("."),
                Path::new("/repo/packages/ui/src/button.tsx")
            ),
            "/repo/packages/ui/src/button.tsx"
        );
        assert_eq!(
            repo_relative_path(Path::new("/repo"), Path::new("/repo/src/button.tsx")),
            "src/button.tsx"
        );
    }

    #[test]
    fn sources_under_absolute_root_parse_when_parse_root_does_not_prefix_them() -> io::Result<()> {
        let tempdir = tempfile::tempdir()?;
        let source_root = tempdir.path().join("packages/ui/src");
        fs::create_dir_all(&source_root)?;
        fs::write(
            source_root.join("button.tsx"),
            "export function Button() { return <button />; }",
        )?;

        let mut diagnostics = Vec::new();
        let (parsed, damaged, _) = collect_and_parse_react_sources(
            Path::new("."),
            &[fs::canonicalize(&source_root)?],
            false,
            &mut diagnostics,
        )
        .expect("sources outside the parse root prefix should still be read");

        assert_eq!(parsed.len(), 1);
        assert!(damaged.is_empty());
        assert!(diagnostics.is_empty());
        Ok(())
    }

    #[test]
    fn collect_react_files_skips_node_modules_and_generated_dirs() -> io::Result<()> {
        let tempdir = tempfile::tempdir()?;
        let root = tempdir.path();
        fs::create_dir_all(root.join("src"))?;
        fs::create_dir_all(root.join("node_modules/pkg"))?;
        fs::create_dir_all(root.join("generated"))?;
        fs::create_dir_all(root.join("__generated__"))?;
        fs::write(
            root.join("src/Button.tsx"),
            "export function Button() { return <button />; }",
        )?;
        fs::write(
            root.join("node_modules/pkg/Hidden.tsx"),
            "export function Hidden() { return <div />; }",
        )?;
        fs::write(
            root.join("generated/Gen.tsx"),
            "export function Gen() { return <div />; }",
        )?;
        fs::write(
            root.join("__generated__/Auto.tsx"),
            "export function Auto() { return <div />; }",
        )?;

        let mut files = Vec::new();
        collect_react_files(root, &mut files, false)?;
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("src/Button.tsx"));
        Ok(())
    }
}
