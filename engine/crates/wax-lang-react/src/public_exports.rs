//! Public entry points and export traversal for React registry discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;
use swc_common::{Span, Spanned};
use swc_ecma_ast::{
    BlockStmtOrExpr, Decl, DefaultDecl, ExportSpecifier, Expr, Ident, ImportSpecifier, Lit,
    ModuleDecl, ModuleItem, Stmt, TsTypeQueryExpr, VarDeclarator,
};
use wax_contract::{Diagnostic, DiagnosticSeverity, react_default_import_package};

use crate::component_detect::{class_returns_jsx, is_pascal_case, module_export_name};

use crate::component_scope::peel_expr;
use crate::compound_members::{CompoundMembers, MemberValue, MemberWrites};
use crate::discover::{
    ComponentType, DamagedReactSources, ParsedReactSourceFile, ReactWrapperCallees,
    default_expression_component, local_component_bindings, react_wrapper_callees,
};
use crate::files::is_declaration_file;
use crate::module_graph::{
    SOURCE_EXTENSIONS, declared_names, match_wildcard_pattern, normalize_relative_path,
    resolve_path_candidates, resolve_path_with_extensions_and_index,
};
use crate::swc_parse::ParsedReactModule;

#[derive(Debug)]
pub(crate) struct PackageManifest {
    pub name: String,
    directory: PathBuf,
    json: Value,
}

pub(crate) enum ManifestLookup {
    Missing,
    Boundary(Option<Rc<PackageManifest>>),
    Damaged,
}

pub(crate) fn package_for_file<'a>(
    repo_root: &Path,
    file: &'a Path,
    manifests: &mut BTreeMap<PathBuf, ManifestLookup>,
) -> Result<Option<Rc<PackageManifest>>, &'a Path> {
    for directory in file.parent().into_iter().flat_map(Path::ancestors) {
        let manifest = manifests.entry(directory.to_path_buf()).or_insert_with(|| {
            let contents = match fs::read_to_string(repo_root.join(directory).join("package.json"))
            {
                Ok(contents) => contents,
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    return ManifestLookup::Missing;
                }
                Err(_) => return ManifestLookup::Damaged,
            };
            let Ok(json) = serde_json::from_str::<Value>(&contents) else {
                return ManifestLookup::Damaged;
            };
            if !json.is_object() {
                return ManifestLookup::Damaged;
            }
            let name = json
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty());
            match name {
                Some(name) => ManifestLookup::Boundary(Some(Rc::new(PackageManifest {
                    name: name.to_owned(),
                    directory: directory.to_path_buf(),
                    json,
                }))),
                None => ManifestLookup::Missing,
            }
        });
        match manifest {
            ManifestLookup::Missing => {}
            ManifestLookup::Boundary(package) => return Ok(package.clone()),
            ManifestLookup::Damaged => return Err(directory),
        }
    }
    Ok(None)
}

fn entry_modules<'a>(
    repo_root: &Path,
    roots: &[PathBuf],
    files: &'a [ParsedReactSourceFile],
    damaged: &'a DamagedReactSources,
) -> BTreeMap<&'a Path, (Option<&'a str>, bool)> {
    let roots: BTreeSet<_> = roots
        .iter()
        .filter_map(|root| normalize_relative_path(root.strip_prefix(repo_root).ok()?))
        .collect();
    let mut partitions = BTreeMap::<_, Vec<_>>::new();
    let sources = files
        .iter()
        .map(|file| (file.parsed.file.as_path(), file.package.as_deref()))
        .chain(
            damaged
                .iter()
                .map(|(path, package)| (Path::new(path), package.as_deref())),
        );
    for (path, package) in sources.filter(|(path, _)| !is_declaration_file(path)) {
        partitions
            .entry(package.map(|package| &package.directory))
            .or_default()
            .push((path, package));
    }
    let mut entries = BTreeMap::new();
    for partition in partitions.values() {
        let known_files = partition
            .iter()
            .map(|(path, _)| path.to_path_buf())
            .collect();
        let package = partition.first().and_then(|(_, package)| *package);
        let publisher = package.map(|package| package.name.as_str());
        if let Some(entry) = package.and_then(|package| package_entry(package, &known_files)) {
            if let Some((path, _)) = partition.iter().find(|(path, _)| *path == entry) {
                entries.insert(*path, (publisher, true));
            }
            continue;
        }
        for root in &roots {
            let root = package
                .filter(|package| package.directory.starts_with(root))
                .map_or(root, |package| &package.directory);
            let index = ["tsx", "ts", "jsx", "js"].iter().find_map(|extension| {
                let index = root.join("index").with_extension(extension);
                known_files.get(&index)
            });
            for &(path, _) in partition {
                if index.map_or_else(|| path.starts_with(root), |index| path == index) {
                    let entry = entries.entry(path).or_insert((publisher, false));
                    entry.1 |= index.is_some();
                }
            }
        }
    }
    entries
}

fn root_export(package: &PackageManifest) -> Option<&Value> {
    package.json.get("exports").and_then(|exports| {
        exports.get(".").or_else(|| {
            exports
                .as_object()
                .is_none_or(|object| object.keys().all(|key| !key.starts_with('.')))
                .then_some(exports)
        })
    })
}

fn package_entry(package: &PackageManifest, files: &BTreeSet<PathBuf>) -> Option<PathBuf> {
    root_export(package)
        .into_iter()
        .chain(
            ["source", "module", "main"]
                .iter()
                .filter_map(|key| package.json.get(key)),
        )
        .find_map(|target| entry_target(target, &package.directory, files))
}

fn entry_target(target: &Value, directory: &Path, files: &BTreeSet<PathBuf>) -> Option<PathBuf> {
    match target {
        Value::String(target) if !target.contains('*') => {
            let path = normalize_relative_path(&directory.join(target))?;
            resolve_discovery_path(&path, files)
        }
        Value::Array(targets) => targets
            .iter()
            .find_map(|target| entry_target(target, directory, files)),
        Value::Object(conditions) => ["source", "import", "default", "require"]
            .into_iter()
            .filter_map(|key| conditions.get(key))
            .chain(conditions.iter().filter_map(|(key, value)| {
                (!matches!(
                    key.as_str(),
                    "source" | "import" | "default" | "require" | "types"
                ))
                .then_some(value)
            }))
            .find_map(|target| entry_target(target, directory, files)),
        _ => None,
    }
}

fn export_types_target<'a>(
    target: &'a Value,
    path: &Path,
    package: &PackageManifest,
    runtime_files: &BTreeSet<PathBuf>,
) -> Option<&'a Value> {
    match target {
        Value::Object(conditions) => conditions.get("types").or_else(|| {
            conditions
                .values()
                .find(|target| {
                    entry_target(target, &package.directory, runtime_files).as_deref() == Some(path)
                })
                .and_then(|target| export_types_target(target, path, package, runtime_files))
        }),
        Value::Array(targets) => targets
            .iter()
            .find(|target| {
                entry_target(target, &package.directory, runtime_files).as_deref() == Some(path)
            })
            .and_then(|target| export_types_target(target, path, package, runtime_files)),
        _ => None,
    }
}

fn package_types_entry(
    file: &ParsedReactSourceFile,
    runtime_files: &BTreeSet<PathBuf>,
    declaration_files: &BTreeSet<PathBuf>,
) -> Option<PathBuf> {
    let package = file.package.as_deref()?;
    let path = &file.parsed.file;
    let resolve = |target: &Value| entry_target(target, &package.directory, declaration_files);
    root_export(package)
        .filter(|target| {
            entry_target(target, &package.directory, runtime_files).as_ref() == Some(path)
        })
        .and_then(|target| export_types_target(target, path, package, runtime_files))
        .and_then(resolve)
        .or_else(|| {
            ["types", "typings"]
                .into_iter()
                .filter_map(|key| package.json.get(key))
                .find_map(resolve)
        })
}

pub(crate) struct PublicBinding<'a> {
    pub symbol: String,
    pub component_symbol: Option<String>,
    pub package: Option<&'a str>,
    pub declaration_path: &'a Path,
    pub declaration_name: String,
    pub type_declaration: Option<(&'a Path, String)>,
    pub initializer: Option<BindingInitializer<'a>>,
}

#[derive(Clone, Copy)]
pub(crate) struct BindingInitializer<'a> {
    pub expr: &'a Expr,
    pub annotation: Option<ComponentType<'a>>,
}

impl BindingInitializer<'_> {
    // Inline members can share a public name in one file across entry points.
    pub fn key(self) -> (Span, Option<Span>) {
        (
            self.expr.span(),
            self.annotation.map(|annotation| annotation.span),
        )
    }
}

pub(crate) type FileRequirements<'a> = BTreeMap<&'a str, Vec<BindingInitializer<'a>>>;

enum Target {
    Local(String),
    Remote { edge: Edge, name: Option<String> },
}

struct Edge {
    source: String,
    span: Span,
    path: Option<PathBuf>,
}

impl Edge {
    fn new(
        record: &ModuleExports<'_>,
        source: String,
        span: Span,
        files: &BTreeSet<PathBuf>,
    ) -> Self {
        let path = relative_module_path(&record.parsed.file, &source).and_then(|path| {
            if is_declaration_file(&record.parsed.file) {
                resolve_declaration_path(&path, files)
            } else {
                resolve_discovery_path(&path, files)
            }
        });
        Self { source, span, path }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin<'files, 'graph> {
    Declaration {
        module: &'files Path,
        name: &'graph str,
    },
    Namespace(&'files Path),
}

struct ModuleExports<'a> {
    parsed: &'a ParsedReactModule,
    package_directory: Option<&'a Path>,
    locals: BTreeSet<String>,
    components: BTreeSet<String>,
    default_name: Option<String>,
    imports: BTreeMap<String, Target>,
    exports: BTreeMap<String, Target>,
    stars: Vec<Edge>,
    compound: CompoundMembers<'a>,
    wrappers: ReactWrapperCallees<'a>,
    variables: BTreeMap<&'a str, &'a VarDeclarator>,
    top_level: swc_common::SyntaxContext,
}

impl<'a> ModuleExports<'a> {
    fn new(
        file: &'a ParsedReactSourceFile,
        files: &BTreeSet<PathBuf>,
        sources: &DiscoverySources<'a>,
    ) -> Self {
        let items = &file.parsed.module.body;
        let wrappers = sources.callees(file);
        let ambient = is_declaration_file(&file.parsed.file);
        let mut record = Self {
            parsed: &file.parsed,
            package_directory: package_directory(file),
            locals: BTreeSet::new(),
            components: local_component_bindings(items, &wrappers, ambient),
            default_name: None,
            imports: BTreeMap::new(),
            exports: BTreeMap::new(),
            stars: Vec::new(),
            compound: CompoundMembers::new(file),
            wrappers,
            variables: BTreeMap::new(),
            top_level: file.binding_contexts.1,
        };
        let has_value = |decl: &Decl| {
            ambient
                || match decl {
                    Decl::Fn(function) => !function.declare && function.function.body.is_some(),
                    Decl::Class(class) => !class.declare,
                    Decl::Var(var) => !var.declare,
                    _ => false,
                }
        };
        for item in items {
            if let Some(Decl::Var(var)) = match item {
                ModuleItem::Stmt(Stmt::Decl(decl)) => Some(decl),
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => Some(&export.decl),
                _ => None,
            } {
                record.variables.extend(
                    var.decls
                        .iter()
                        .filter_map(|decl| Some((decl.name.as_ident()?.id.sym.as_ref(), decl))),
                );
            }
            match item {
                ModuleItem::Stmt(Stmt::Decl(decl)) if has_value(decl) => {
                    record.locals.extend(declared_names(decl));
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => {
                    let names = declared_names(&export.decl);
                    if has_value(&export.decl) {
                        record.locals.extend(names.iter().cloned());
                    }
                    for name in names {
                        record.exports.insert(name.clone(), Target::Local(name));
                    }
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(export)) => {
                    let (ident, component) = match &export.decl {
                        DefaultDecl::Fn(function)
                            if ambient || function.function.body.is_some() =>
                        {
                            (
                                &function.ident,
                                record
                                    .wrappers
                                    .returns_component_element(&function.function),
                            )
                        }
                        DefaultDecl::Class(class) => {
                            (&class.ident, class_returns_jsx(&class.class))
                        }
                        _ => continue,
                    };
                    let name = ident
                        .as_ref()
                        .map_or_else(|| "default".to_owned(), |ident| ident.sym.to_string());
                    record.locals.insert(name.clone());
                    if component {
                        record.components.insert(name.clone());
                    }
                    record
                        .exports
                        .insert("default".to_owned(), Target::Local(name));
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(export)) => {
                    let name = if let Expr::Ident(ident) = &*export.expr {
                        ident.sym.to_string()
                    } else {
                        record.locals.insert("default".to_owned());
                        record.default_name = default_expression_component(
                            &export.expr,
                            &record.components,
                            &record.wrappers,
                        );
                        if record.default_name.is_some() {
                            record.components.insert("default".to_owned());
                        }
                        "default".to_owned()
                    };
                    record
                        .exports
                        .insert("default".to_owned(), Target::Local(name));
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(export)) if !export.type_only => {
                    for specifier in &export.specifiers {
                        let (public_name, name) = match specifier {
                            ExportSpecifier::Named(named) if !named.is_type_only => {
                                let name = module_export_name(&named.orig);
                                let public_name = named
                                    .exported
                                    .as_ref()
                                    .map_or_else(|| name.clone(), module_export_name);
                                (public_name, Some(name))
                            }
                            ExportSpecifier::Namespace(namespace) => {
                                (module_export_name(&namespace.name), None)
                            }
                            ExportSpecifier::Default(default) => {
                                (default.exported.sym.to_string(), Some("default".to_owned()))
                            }
                            ExportSpecifier::Named(_) => continue,
                        };
                        let target = if let Some(src) = &export.src {
                            Target::Remote {
                                edge: Edge::new(
                                    &record,
                                    src.value.to_string_lossy().into_owned(),
                                    specifier.span(),
                                    files,
                                ),
                                name,
                            }
                        } else if let Some(name) = name {
                            Target::Local(name)
                        } else {
                            continue;
                        };
                        record.exports.insert(public_name, target);
                    }
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportAll(export)) if !export.type_only => {
                    record.stars.push(Edge::new(
                        &record,
                        export.src.value.to_string_lossy().into_owned(),
                        export.span,
                        files,
                    ));
                }
                ModuleItem::ModuleDecl(ModuleDecl::Import(import)) if !import.type_only => {
                    for specifier in &import.specifiers {
                        let (local, name) = match specifier {
                            ImportSpecifier::Named(named) if !named.is_type_only => {
                                let local = named.local.sym.to_string();
                                let name = named
                                    .imported
                                    .as_ref()
                                    .map_or_else(|| local.clone(), module_export_name);
                                (local, Some(name))
                            }
                            ImportSpecifier::Default(default) => {
                                (default.local.sym.to_string(), Some("default".to_owned()))
                            }
                            ImportSpecifier::Namespace(namespace) => {
                                (namespace.local.sym.to_string(), None)
                            }
                            _ => continue,
                        };
                        record.imports.insert(
                            local,
                            Target::Remote {
                                edge: Edge::new(
                                    &record,
                                    import.src.value.to_string_lossy().into_owned(),
                                    specifier.span(),
                                    files,
                                ),
                                name,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        record.compound.mark_reassigned(
            record.locals.iter().chain(record.imports.keys()),
            &record.wrappers,
        );
        record
    }
    fn is_typed_null_slot(&self, name: &str) -> bool {
        let Some(Expr::Arrow(arrow)) = self
            .variables
            .get(name)
            .and_then(|declaration| declaration.init.as_deref())
            .map(peel_expr)
        else {
            return false;
        };
        !arrow.is_async
            && arrow
                .params
                .first()
                .and_then(|param| param.as_ident())
                .is_some_and(|param| param.type_ann.is_some())
            && matches!(&*arrow.body, BlockStmtOrExpr::Expr(expr)
                if matches!(peel_expr(expr), Expr::Lit(Lit::Null(_))))
    }
}

pub(crate) struct PublicExports<'a> {
    pub bindings: Vec<PublicBinding<'a>>,
    pub subpath_bindings: BTreeMap<String, Vec<PublicBinding<'a>>>,
    pub default_subpaths: BTreeMap<String, DefaultSubpathOwner<'a>>,
    damaged_prefixes: BTreeSet<(Option<&'a str>, String)>,
}

pub(crate) struct DefaultSubpathOwner<'a> {
    pub package: &'a str,
    pub symbol: String,
}

impl PublicExports<'_> {
    pub fn declaration_requirements(&self) -> BTreeMap<&Path, FileRequirements<'_>> {
        let mut files = BTreeMap::<_, FileRequirements<'_>>::new();
        for binding in self
            .bindings
            .iter()
            .chain(self.subpath_bindings.values().flatten())
            .filter(|binding| binding.component_symbol.is_some())
        {
            files
                .entry(binding.declaration_path)
                .or_default()
                .entry(binding.declaration_name.as_str())
                .or_default()
                .extend(binding.initializer);
            if let Some((path, name)) = &binding.type_declaration {
                files.entry(*path).or_default().entry(name).or_default();
            }
        }
        files
    }

    pub fn is_damaged(&self, package: Option<&str>, key: &str) -> bool {
        self.damaged_prefixes.iter().any(|(publisher, prefix)| {
            (package.is_none() || package == *publisher) && key.starts_with(prefix)
        })
    }
}

pub(crate) struct DiscoverySources<'a> {
    files: &'a [ParsedReactSourceFile],
    damaged: &'a DamagedReactSources,
    by_path: BTreeMap<&'a Path, &'a ParsedReactSourceFile>,
    known_files: BTreeSet<PathBuf>,
}

impl<'a> DiscoverySources<'a> {
    pub(crate) fn new(
        files: &'a [ParsedReactSourceFile],
        damaged: &'a DamagedReactSources,
    ) -> Self {
        Self {
            files,
            damaged,
            by_path: files
                .iter()
                .map(|file| (file.parsed.file.as_path(), file))
                .collect(),
            known_files: files
                .iter()
                .map(|file| file.parsed.file.clone())
                .chain(damaged.keys().map(PathBuf::from))
                .collect(),
        }
    }

    pub(crate) fn known_files(&self) -> &BTreeSet<PathBuf> {
        &self.known_files
    }

    pub(crate) fn callees(&self, file: &'a ParsedReactSourceFile) -> ReactWrapperCallees<'a> {
        let items = &file.parsed.module.body;
        let mut wrappers = react_wrapper_callees(items);
        for item in items {
            let ModuleItem::ModuleDecl(ModuleDecl::Import(import)) = item else {
                continue;
            };
            let Some(path) =
                relative_module_path(&file.parsed.file, &import.src.value.to_string_lossy())
                    .and_then(|path| {
                        resolve_declaration_path(&path, &self.known_files)
                            .or_else(|| resolve_discovery_path(&path, &self.known_files))
                    })
            else {
                continue;
            };
            let Some(target) = self
                .by_path
                .get(path.as_path())
                .filter(|target| package_directory(target) == package_directory(file))
            else {
                continue;
            };
            for specifier in &import.specifiers {
                let ImportSpecifier::Named(named) = specifier else {
                    continue;
                };
                let name = named
                    .imported
                    .as_ref()
                    .map_or_else(|| named.local.sym.to_string(), module_export_name);
                if exported_component_interface(target, &name) {
                    wrappers.add_imported_component(named.local.to_id());
                }
            }
        }
        wrappers
    }
}

fn package_directory(file: &ParsedReactSourceFile) -> Option<&Path> {
    file.package
        .as_deref()
        .map(|package| package.directory.as_path())
}

fn exported_component_interface(file: &ParsedReactSourceFile, name: &str) -> bool {
    let items = &file.parsed.module.body;
    items.iter().any(|item| {
        let ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) = item else {
            return false;
        };
        let ident = match &export.decl {
            Decl::TsInterface(interface) => &interface.id,
            Decl::TsTypeAlias(alias) => &alias.id,
            _ => return false,
        };
        ident.sym == name && react_wrapper_callees(items).is_component_interface(&export.decl)
    })
}

pub(crate) fn public_bindings<'a>(
    repo_root: &Path,
    roots: &[PathBuf],
    sources: &DiscoverySources<'a>,
    diagnostics: &mut Vec<Diagnostic>,
) -> PublicExports<'a> {
    let files = sources.files;
    let (declaration_files, runtime_files): (BTreeSet<_>, BTreeSet<_>) = sources
        .known_files
        .iter()
        .cloned()
        .partition(|path| is_declaration_file(path));
    let ambient_modules = files
        .iter()
        .filter(|file| is_declaration_file(&file.parsed.file))
        .map(|file| {
            (
                file.parsed.file.as_path(),
                ModuleExports::new(file, &declaration_files, sources),
            )
        })
        .collect();
    let modules = files
        .iter()
        .filter(|file| !is_declaration_file(&file.parsed.file))
        .map(|file| {
            (
                file.parsed.file.as_path(),
                ModuleExports::new(file, &runtime_files, sources),
            )
        })
        .collect();

    let entries = entry_modules(repo_root, roots, files, sources.damaged);
    let mut traversal = ExportTraversal::new(&modules);
    for (&path, &(package, authoritative)) in &entries {
        if modules.contains_key(path) {
            traversal.expand_namespace(path, "", package);
        } else if authoritative {
            traversal.damaged_prefixes.insert((package, String::new()));
        }
    }

    // Follow the declaration graph only for export bindings reached by the runtime walk.
    let mut ambient = ExportTraversal::new(&ambient_modules);
    let mut paired = BTreeMap::new();
    let mut type_declarations = BTreeMap::new();
    for (&(path, export), &origin) in &traversal.resolved {
        let Origin::Declaration { module, name } = origin else {
            continue;
        };
        let file = sources.by_path[path];
        let candidates = paired.entry(path).or_insert_with(|| {
            let mapped = entries
                .get(path)
                .filter(|(_, authoritative)| *authoritative)
                .and_then(|_| package_types_entry(file, &runtime_files, &declaration_files));
            mapped
                .into_iter()
                .chain(std::iter::once(path.with_extension("d.ts")))
                .filter_map(|target| {
                    let (&path, &declaration) = sources.by_path.get_key_value(target.as_path())?;
                    (ambient_modules.contains_key(path)
                        && package_directory(declaration) == package_directory(file))
                    .then_some(path)
                })
                .collect::<Vec<_>>()
        });
        for &candidate in candidates.iter() {
            if let Ok(Some(Origin::Declaration {
                module: declaration,
                name: local,
            })) = ambient.resolve_export(candidate, export, &mut BTreeSet::new())
                && ambient_modules[declaration].components.contains(local)
                && package_directory(sources.by_path[declaration]) == package_directory(file)
                && package_directory(sources.by_path[module]) == package_directory(file)
            {
                type_declarations
                    .entry((module, name))
                    .or_insert((declaration, local));
                break;
            }
        }
    }
    let bindings = traversal.expand_component_members(&type_declarations);
    let (subpath_bindings, default_subpaths) = public_subpaths(
        &entries,
        sources,
        &runtime_files,
        &modules,
        &bindings,
        &type_declarations,
    );
    diagnostics.extend(traversal.diagnostics.into_values());
    PublicExports {
        bindings,
        subpath_bindings,
        default_subpaths,
        damaged_prefixes: traversal.damaged_prefixes,
    }
}

type SubpathBindings<'a> = BTreeMap<String, Vec<PublicBinding<'a>>>;
type DefaultSubpaths<'a> = BTreeMap<String, DefaultSubpathOwner<'a>>;
type TypeDeclarations<'a, 'graph> = BTreeMap<(&'a Path, &'graph str), (&'a Path, &'graph str)>;

fn public_subpaths<'a>(
    entries: &BTreeMap<&'a Path, (Option<&'a str>, bool)>,
    sources: &DiscoverySources<'a>,
    files: &BTreeSet<PathBuf>,
    modules: &BTreeMap<&'a Path, ModuleExports<'a>>,
    bindings: &[PublicBinding<'a>],
    types: &TypeDeclarations<'a, '_>,
) -> (SubpathBindings<'a>, DefaultSubpaths<'a>) {
    let mut subpath_bindings = BTreeMap::new();
    let mut default_subpaths = BTreeMap::new();
    let mut publishers = BTreeMap::new();
    for package in sources
        .by_path
        .values()
        .filter_map(|file| file.package.as_deref())
    {
        let owner = publishers
            .entry(package.name.as_str())
            .or_insert(Some(package));
        if owner.is_some_and(|owner| owner.directory != package.directory) {
            *owner = None;
        }
    }
    let mut traversal = ExportTraversal::new(modules);
    traversal.same_package_only = true;
    for package in publishers.into_values().flatten() {
        let Some(exports) = package.json.get("exports").and_then(Value::as_object) else {
            continue;
        };
        if let Some(entry) = root_export(package)
            .and_then(|target| entry_target(target, &package.directory, files))
            .and_then(|entry| entries.get_key_value(entry.as_path()))
            .filter(|&(_, &(_, authoritative))| authoritative)
            .map(|(&path, _)| path)
            .filter(|path| modules.contains_key(path))
        {
            traversal.expand_namespace(entry, "", Some(&package.name));
        }
        let root_bindings = std::mem::take(&mut traversal.bindings);
        let mut keys = BTreeSet::new();
        let mut patterns = Vec::new();
        for (key, target) in exports.iter().filter(|(key, _)| key.starts_with("./")) {
            match key.matches('*').count() {
                0 => {
                    keys.insert(key.clone());
                }
                1 => {
                    patterns.push((key.as_str(), target));
                    let Some(targets) = subpath_targets(target) else {
                        continue;
                    };
                    for target in targets
                        .into_iter()
                        .filter(|target| target.matches('*').count() == 1)
                    {
                        let paths = files.iter().filter_map(|path| {
                            path.strip_prefix(&package.directory).ok()?.to_str()
                        });
                        for path in paths {
                            extend_wildcard_keys(&mut keys, key, target, path);
                        }
                    }
                }
                _ => {}
            }
        }
        // Node selects the pattern with the longest prefix, then the longest key.
        patterns.sort_by_key(|(key, _)| std::cmp::Reverse((key.find('*'), key.len())));
        for key in keys {
            let Some(subpath) = key.strip_prefix("./") else {
                continue;
            };
            let specifier = format!("{}/{subpath}", package.name);
            if react_default_import_package(&specifier) != Some(&package.name) {
                continue;
            }
            let selected = exports.get(&key).map(|target| (target, None)).or_else(|| {
                patterns.iter().find_map(|(pattern, target)| {
                    Some((*target, Some(match_wildcard_pattern(pattern, &key)?)))
                })
            });
            let Some((target, capture)) = selected else {
                continue;
            };
            let Some(targets) = subpath_targets(target) else {
                continue;
            };
            if capture.is_some() && !targets.iter().any(|target| target.contains('*')) {
                continue;
            }
            let paths: Option<BTreeSet<_>> = targets
                .into_iter()
                .map(|target| {
                    let target = match capture {
                        Some(capture) if target.matches('*').count() == 1 => {
                            target.replace('*', capture)
                        }
                        _ if !target.contains('*') => target.to_owned(),
                        _ => return None,
                    };
                    let path = resolve_discovery_path(&package.directory.join(target), files)?;
                    let (&path, record) = modules.get_key_value(path.as_path())?;
                    (record.package_directory == Some(&package.directory)).then_some(path)
                })
                .collect();
            let Some(paths) = paths else {
                continue;
            };
            let mut common: Option<Vec<PublicBinding<'_>>> = None;
            for &path in &paths {
                traversal.expand_namespace(path, "", Some(&package.name));
                let observed = traversal.expand_component_members(types);
                if let Some(common) = &mut common {
                    common.retain(|binding| {
                        observed.iter().any(|other| {
                            binding.component_symbol == other.component_symbol
                                && binding.declaration_path == other.declaration_path
                                && binding.declaration_name == other.declaration_name
                        })
                    });
                } else {
                    common = Some(observed);
                }
            }
            if let Some(common) = common {
                subpath_bindings.insert(specifier.clone(), common);
            }

            let mut origins = paths.into_iter().map(|path| {
                traversal.blocked = false;
                let origin = traversal
                    .resolve_export(path, "default", &mut BTreeSet::new())
                    .ok()?;
                (!traversal.blocked).then_some(origin).flatten()
            });
            let Some(Some(origin @ Origin::Declaration { module, name })) = origins.next() else {
                continue;
            };
            if !origins.all(|other| other == Some(origin)) {
                continue;
            }
            let mut canonical =
                root_bindings
                    .iter()
                    .map(|entry| &entry.binding)
                    .filter_map(|binding| {
                        (binding.declaration_path == module
                            && binding.declaration_name == name
                            && bindings.iter().any(|observed| {
                                observed.component_symbol == binding.component_symbol
                                    && observed.symbol == binding.symbol
                                    && observed.package == binding.package
                                    && observed.declaration_path == module
                                    && observed.declaration_name == name
                            }))
                        .then_some(binding.component_symbol.as_deref())
                        .flatten()
                    });
            if let Some(symbol) = canonical.next()
                && canonical.all(|other| other == symbol)
            {
                default_subpaths.insert(
                    specifier,
                    DefaultSubpathOwner {
                        package: package.name.as_str(),
                        symbol: symbol.to_owned(),
                    },
                );
            }
        }
    }
    (subpath_bindings, default_subpaths)
}

fn package_subpath(target: &str) -> Option<&str> {
    let target = target.strip_prefix("./")?;
    (!target.contains('\\')
        && target
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".." | "node_modules")))
    .then_some(target)
}

// Require agreement across supported runtime branches. Types provide no runtime evidence.
fn subpath_targets(target: &Value) -> Option<Vec<&str>> {
    match target {
        Value::String(target) => Some(vec![package_subpath(target)?]),
        Value::Object(conditions)
            if conditions
                .keys()
                .any(|key| matches!(key.as_str(), "source" | "import" | "default")) =>
        {
            let mut targets = Vec::new();
            for (condition, value) in conditions {
                match condition.as_str() {
                    "types" => {}
                    "source" | "import" | "default" | "require" => {
                        targets.extend(subpath_targets(value)?)
                    }
                    _ => return None,
                }
            }
            Some(targets)
        }
        _ => None,
    }
}

// Invert the same extension and index candidates used by forward resolution.
fn extend_wildcard_keys(keys: &mut BTreeSet<String>, key: &str, target: &str, path: &str) {
    let mut add = |path: &str| {
        if let Some(capture) = match_wildcard_pattern(target, path) {
            keys.insert(key.replace('*', capture));
        }
    };
    add(path);
    if let Some(stem) = SOURCE_EXTENSIONS
        .iter()
        .find_map(|ext| path.strip_suffix(ext))
    {
        add(stem);
        if let Some(directory) = stem.strip_suffix("/index") {
            add(directory);
        }
        if path.ends_with(".ts") || path.ends_with(".tsx") {
            add(&format!("{stem}.js"));
            add(&format!("{stem}.jsx"));
        }
    }
}

type ExportKey<'graph, 'files> = (&'files Path, &'graph str);

struct ReachedBinding<'graph, 'files> {
    export: ExportKey<'graph, 'files>,
    binding: PublicBinding<'files>,
}

type StaticMember<'graph, 'files> = (ExportKey<'graph, 'files>, MemberValue<'files>);
type CompoundWrites<'graph, 'files> = BTreeMap<&'graph str, Option<StaticMember<'graph, 'files>>>;

struct ExportTraversal<'graph, 'files> {
    modules: &'graph BTreeMap<&'files Path, ModuleExports<'files>>,
    diagnostics: BTreeMap<(&'files Path, u32, String), Diagnostic>,
    bindings: Vec<ReachedBinding<'graph, 'files>>,
    active_namespaces: BTreeSet<&'files Path>,
    resolved: BTreeMap<(&'files Path, &'graph str), Origin<'files, 'graph>>,
    blocked: bool,
    same_package_only: bool,
    damaged_prefixes: BTreeSet<(Option<&'files str>, String)>,
}

#[derive(Debug)]
struct AmbiguousExport<'a> {
    module: &'a Path,
    name: &'a str,
}

impl<'graph, 'files> ExportTraversal<'graph, 'files> {
    fn new(modules: &'graph BTreeMap<&'files Path, ModuleExports<'files>>) -> Self {
        Self {
            modules,
            diagnostics: BTreeMap::new(),
            bindings: Vec::new(),
            active_namespaces: BTreeSet::new(),
            resolved: BTreeMap::new(),
            blocked: false,
            same_package_only: false,
            damaged_prefixes: BTreeSet::new(),
        }
    }

    fn expand_namespace(
        &mut self,
        module: &'files Path,
        prefix: &str,
        package: Option<&'files str>,
    ) {
        if !self.active_namespaces.insert(module) {
            return;
        }
        let mut names = BTreeSet::new();
        self.blocked = false;
        self.export_names(module, true, &mut names, &mut BTreeSet::new());
        if self.blocked {
            self.damaged_prefixes.insert((package, prefix.to_owned()));
        }
        for name in names {
            self.blocked = false;
            let origin = self.resolve_export(module, name, &mut BTreeSet::new());
            if self.blocked && !matches!(origin, Ok(Some(_))) {
                self.damaged_prefixes
                    .insert((package, format!("{prefix}{name}.")));
            }
            if self.same_package_only && self.blocked {
                continue;
            }
            match origin {
                Ok(Some(Origin::Namespace(target))) => {
                    self.expand_namespace(target, &format!("{prefix}{name}."), package);
                }
                Ok(Some(Origin::Declaration {
                    module: declaration_path,
                    name: local,
                })) => {
                    let origin_module = &self.modules[declaration_path];
                    // Standalone default exports keep the legacy component name.
                    let symbol = match (name, prefix.is_empty(), local) {
                        ("default", true, "default") => {
                            origin_module.default_name.as_deref().unwrap_or(local)
                        }
                        ("default", true, _) => local,
                        _ => name,
                    };
                    let component_symbol = (is_pascal_case(symbol)
                        || (name == "default" && !prefix.is_empty()))
                    .then(|| format!("{prefix}{symbol}"));
                    self.bindings.push(ReachedBinding {
                        export: (module, name),
                        binding: PublicBinding {
                            symbol: format!("{prefix}{name}"),
                            component_symbol,
                            package,
                            declaration_path,
                            declaration_name: local.to_owned(),
                            type_declaration: None,
                            initializer: None,
                        },
                    });
                }
                Err(ambiguity) => {
                    let parsed = self.modules[ambiguity.module].parsed;
                    self.warn(
                        parsed,
                        parsed.module.span,
                        "discover_export_ambiguous",
                        format!("star export '{}' has multiple origins", ambiguity.name),
                    );
                }
                Ok(None) => {}
            }
        }
        self.active_namespaces.remove(module);
    }

    fn compound_writes(
        &self,
        export: ExportKey<'graph, 'files>,
    ) -> Option<CompoundWrites<'graph, 'files>> {
        let &origin @ Origin::Declaration { module, name } = self.resolved.get(&export)? else {
            return None;
        };
        let package = self.modules[module].package_directory;
        let mut owners = BTreeSet::from([(module, name)]);
        let mut visited = BTreeSet::new();
        let mut pending = vec![export];
        // A local import that is re-exported can attach properties to the same value.
        // Follow the resolved route so unrelated imports cannot contribute writes.
        while let Some((path, name)) = pending.pop() {
            if self.resolved.get(&(path, name)) != Some(&origin) || !visited.insert((path, name)) {
                continue;
            }
            let record = &self.modules[path];
            let mut follow = |edge: &Edge, name| {
                if let Some((&path, _)) = edge
                    .path
                    .as_deref()
                    .and_then(|path| self.modules.get_key_value(path))
                {
                    pending.push((path, name));
                }
            };
            match record.exports.get(name) {
                Some(Target::Local(local)) => {
                    if let Some(Target::Remote {
                        edge,
                        name: Some(remote),
                    }) = record.imports.get(local)
                    {
                        if record.package_directory == package {
                            owners.insert((path, local.as_str()));
                        }
                        follow(edge, remote);
                    }
                }
                Some(Target::Remote {
                    edge,
                    name: Some(remote),
                }) => follow(edge, remote),
                None => {
                    for edge in &record.stars {
                        follow(edge, name);
                    }
                }
                _ => {}
            }
        }
        let mut properties = BTreeMap::new();
        let mut has_assignments = false;
        for (path, name) in owners {
            match self.modules[path].compound.writes(name) {
                MemberWrites::None => {}
                MemberWrites::Uncertain => return None,
                MemberWrites::Static {
                    assignments,
                    writes,
                } => {
                    has_assignments |= assignments;
                    for (property, value) in writes {
                        properties
                            .entry(property)
                            .and_modify(|previous| *previous = None)
                            .or_insert(value.map(|value| ((path, name), value)));
                    }
                }
            }
        }
        has_assignments.then_some(properties)
    }

    fn expand_component_members(
        &mut self,
        types: &BTreeMap<(&Path, &str), (&'files Path, &str)>,
    ) -> Vec<PublicBinding<'files>> {
        let mut bindings = Vec::with_capacity(self.bindings.len());
        let mut members = Vec::new();
        for ReachedBinding {
            export,
            mut binding,
        } in std::mem::take(&mut self.bindings)
        {
            let path = binding.declaration_path;
            let name = binding.declaration_name.as_str();
            let record = &self.modules[path];
            binding.type_declaration = types
                .get(&(path, name))
                .map(|&(path, name)| (path, name.to_owned()));
            let properties = binding
                .component_symbol
                .as_ref()
                .and_then(|_| self.compound_writes(export));
            let has_properties = properties.is_some();
            if binding.type_declaration.is_none() && !record.components.contains(name) {
                let factory = has_properties
                    .then(|| self.compound_factory_callback(path, name))
                    .flatten();
                let proven_alias = has_properties
                    && record
                        .compound
                        .alias_root(name)
                        .filter(|root| *root != name)
                        .and_then(|root| self.resolve_local_value(path, root))
                        .is_some_and(|origin| match origin {
                            Origin::Declaration { module, name } => {
                                !self.modules[module].compound.is_reassigned(name)
                                    && (self.modules[module].components.contains(name)
                                        || types.contains_key(&(module, name))
                                        || self.compound_factory_callback(module, name).is_some())
                            }
                            Origin::Namespace(_) => false,
                        });
                if let Some(callback) = factory {
                    binding.initializer = Some(BindingInitializer {
                        expr: callback,
                        annotation: None,
                    });
                } else if !proven_alias {
                    binding.component_symbol = None;
                }
            }
            if let (Some(parent), Some(properties)) = (&binding.component_symbol, properties) {
                for (property, value) in properties {
                    let Some(((path, name), value)) = value else {
                        continue;
                    };
                    let record = &self.modules[path];
                    if !is_pascal_case(property) || !property.chars().all(Ident::is_valid_continue)
                    {
                        continue;
                    }
                    let symbol = format!("{parent}.{property}");
                    let origin = value
                        .reference()
                        .and_then(|ident| self.resolve_local_value(path, ident.sym.as_ref()));
                    let public_type = record.variables.get(name).and_then(|declaration| {
                        record
                            .wrappers
                            .static_member_annotation(declaration, property)
                    });
                    // Configuration slots such as Table.Column may render null. Require
                    // typed props and a public type query for the actual assigned binding.
                    let typed_null_slot = public_type.and_then(|ty| ty.as_ts_type_query())
                        .zip(value.reference()).is_some_and(|(query, value)| {
                            matches!(&query.expr_name, TsTypeQueryExpr::TsEntityName(entity)
                                if entity.as_ident().is_some_and(|ident| ident.to_id() == value.to_id()))
                        });
                    let (declaration_path, declaration_name, type_declaration, initializer) =
                        match origin {
                            Some(Origin::Declaration { module, name })
                                if !self.modules[module].compound.is_reassigned(name)
                                    && (self.modules[module].components.contains(name)
                                        || types.contains_key(&(module, name))
                                        || (typed_null_slot
                                            && self.modules[module].is_typed_null_slot(name))) =>
                            {
                                let typed = types
                                    .get(&(module, name))
                                    .map(|&(path, name)| (path, name.to_owned()));
                                (module, name.to_owned(), typed, None)
                            }
                            Some(Origin::Declaration { module, name })
                                if let Some(callback) =
                                    self.compound_factory_callback(module, name) =>
                            {
                                (
                                    module,
                                    name.to_owned(),
                                    None,
                                    Some(BindingInitializer {
                                        expr: callback,
                                        annotation: None,
                                    }),
                                )
                            }
                            _ if let MemberValue::Expression(expr) = value => {
                                let public_type = record
                                    .wrappers
                                    .asserted_component_type(expr)
                                    .or_else(|| record.wrappers.component_type(public_type?));
                                if public_type.is_none()
                                    && default_expression_component(
                                        peel_expr(expr),
                                        &record.components,
                                        &record.wrappers,
                                    )
                                    .is_none()
                                    && !record
                                        .wrappers
                                        .expression_returns_component_element(peel_expr(expr))
                                {
                                    continue;
                                }
                                (
                                    path,
                                    symbol.clone(),
                                    None,
                                    Some(BindingInitializer {
                                        expr,
                                        annotation: public_type,
                                    }),
                                )
                            }
                            _ => continue,
                        };
                    members.push(PublicBinding {
                        component_symbol: Some(symbol.clone()),
                        symbol,
                        package: binding.package,
                        declaration_path,
                        declaration_name,
                        type_declaration,
                        initializer,
                    });
                }
            }
            bindings.push(binding);
        }
        bindings.extend(members);
        bindings
    }

    fn compound_factory_callback(
        &mut self,
        module: &'files Path,
        name: &str,
    ) -> Option<&'files Expr> {
        let record = &self.modules[module];
        if record.compound.is_reassigned(name) {
            return None;
        }
        let Expr::Call(call) = peel_expr(record.variables.get(name)?.init.as_deref()?) else {
            return None;
        };
        let callee = peel_expr(call.callee.as_expr()?).as_ident()?;
        if !record.imports.contains_key(callee.sym.as_ref()) {
            return None;
        }
        let Origin::Declaration {
            module: factory_module,
            name: factory_name,
        } = self.resolve_local_value(module, callee.sym.as_ref())?
        else {
            return None;
        };
        let factory = &self.modules[factory_module];
        if factory.package_directory != record.package_directory {
            return None;
        }
        let position = factory
            .wrappers
            .returned_factory_parameter(&(factory_name.into(), factory.top_level))?;
        let args = call.args.get(..=position)?;
        let argument = args.last()?;
        let callback = peel_expr(&argument.expr);
        (args.iter().all(|arg| arg.spread.is_none())
            && matches!(callback, Expr::Arrow(_) | Expr::Fn(_))
            && record
                .wrappers
                .expression_returns_component_element(callback))
        .then_some(callback)
    }

    fn resolve_local_value(
        &mut self,
        module: &'files Path,
        name: &str,
    ) -> Option<Origin<'files, 'graph>> {
        let record = &self.modules[module];
        let name = if record.components.contains(name) {
            name
        } else {
            record.compound.alias_root(name)?
        };
        match record.imports.get(name) {
            Some(Target::Remote { edge, name }) => self
                .follow_edge(record, edge, name.as_deref(), &mut BTreeSet::new())
                .ok()
                .flatten(),
            _ => record
                .locals
                .get(name)
                .map(|name| Origin::Declaration { module, name }),
        }
    }

    fn export_names(
        &mut self,
        module: &Path,
        include_default: bool,
        names: &mut BTreeSet<&'graph str>,
        visited: &mut BTreeSet<&'files Path>,
    ) {
        let record = &self.modules[module];
        if !visited.insert(record.parsed.file.as_path()) {
            return;
        }
        names.extend(
            record
                .exports
                .keys()
                .filter(|name| include_default || *name != "default")
                .map(String::as_str),
        );
        for edge in &record.stars {
            if let Some(path) = self.edge_target(record, edge) {
                self.export_names(path, false, names, visited);
            }
        }
    }

    fn resolve_export(
        &mut self,
        module: &'files Path,
        name: &'graph str,
        active: &mut BTreeSet<(&'files Path, &'graph str)>,
    ) -> Result<Option<Origin<'files, 'graph>>, AmbiguousExport<'graph>> {
        if let Some(origin) = self.resolved.get(&(module, name)) {
            return Ok(Some(*origin));
        }
        if !active.insert((module, name)) {
            return Ok(None);
        }
        let record = &self.modules[module];
        let result = if let Some(target) = record.exports.get(name) {
            let target = match target {
                Target::Local(local) => record.imports.get(local).unwrap_or(target),
                _ => target,
            };
            match target {
                Target::Local(name) if record.locals.contains(name) => {
                    Ok(Some(Origin::Declaration { module, name }))
                }
                Target::Local(_) => Ok(None),
                Target::Remote { edge, name } => {
                    self.follow_edge(record, edge, name.as_deref(), active)
                }
            }
        } else if name != "default" {
            self.resolve_star_export(record, name, active)
        } else {
            Ok(None)
        };
        active.remove(&(module, name));
        if let Ok(Some(origin)) = &result
            && !(self.same_package_only && self.blocked)
        {
            self.resolved.insert((module, name), *origin);
        }
        result
    }

    fn follow_edge(
        &mut self,
        record: &'graph ModuleExports<'files>,
        edge: &'graph Edge,
        name: Option<&'graph str>,
        active: &mut BTreeSet<(&'files Path, &'graph str)>,
    ) -> Result<Option<Origin<'files, 'graph>>, AmbiguousExport<'graph>> {
        let Some(path) = self.edge_target(record, edge) else {
            return Ok(None);
        };
        let Some(name) = name else {
            return Ok(Some(Origin::Namespace(path)));
        };
        let result = self.resolve_export(path, name, active)?;
        if result.is_none() && !self.modules[path].exports.contains_key(name) {
            self.warn(
                record.parsed,
                edge.span,
                "discover_export_unresolved",
                format!("export '{name}' was not found in '{}'", edge.source),
            );
        }
        Ok(result)
    }

    fn resolve_star_export(
        &mut self,
        record: &'graph ModuleExports<'files>,
        name: &'graph str,
        active: &mut BTreeSet<(&'files Path, &'graph str)>,
    ) -> Result<Option<Origin<'files, 'graph>>, AmbiguousExport<'graph>> {
        let mut resolved = None;
        for edge in &record.stars {
            if let Some(path) = self.edge_target(record, edge)
                && let Some(origin) = self.resolve_export(path, name, active)?
            {
                if resolved.is_some_and(|previous| previous != origin) {
                    return Err(AmbiguousExport {
                        module: &record.parsed.file,
                        name,
                    });
                }
                resolved = Some(origin);
            }
        }
        Ok(resolved)
    }

    fn edge_target(&mut self, record: &ModuleExports<'files>, edge: &Edge) -> Option<&'files Path> {
        let message = match &edge.path {
            Some(path) => {
                if let Some((path, target)) = self.modules.get_key_value(path.as_path()) {
                    if (self.same_package_only || is_declaration_file(&record.parsed.file))
                        && record.package_directory != target.package_directory
                    {
                        self.blocked |= self.same_package_only;
                        return None;
                    }
                    return Some(path);
                }
                format!(
                    "could not follow export from '{}' because '{}' failed to parse",
                    edge.source,
                    path.display()
                )
            }
            None if is_relative_specifier(&edge.source) => {
                format!("could not resolve local export source '{}'", edge.source)
            }
            None => {
                self.blocked |= self.same_package_only;
                return None;
            }
        };
        self.blocked = true;
        self.warn(
            record.parsed,
            edge.span,
            "discover_export_unresolved",
            message,
        );
        None
    }

    fn warn(&mut self, parsed: &'files ParsedReactModule, span: Span, code: &str, message: String) {
        self.diagnostics
            .entry((&parsed.file, span.lo.0, message.clone()))
            .or_insert_with(|| Diagnostic {
                severity: DiagnosticSeverity::Warning,
                code: code.to_owned(),
                message,
                location: parsed.source_location_from_span(span),
            });
    }
}

fn is_relative_specifier(source: &str) -> bool {
    matches!(source, "." | "..") || source.starts_with("./") || source.starts_with("../")
}

pub(crate) fn relative_module_path(importer: &Path, source: &str) -> Option<PathBuf> {
    if !is_relative_specifier(source) {
        return None;
    }
    normalize_relative_path(&importer.parent()?.join(source))
}

fn resolve_discovery_path(path: &Path, files: &BTreeSet<PathBuf>) -> Option<PathBuf> {
    resolve_path_with_extensions_and_index(path, files).or_else(|| {
        let extensions = match path.extension()?.to_str()? {
            "js" => ["ts", "tsx"],
            "jsx" => ["tsx", "ts"],
            _ => return None,
        };
        extensions
            .into_iter()
            .map(|extension| path.with_extension(extension))
            .find(|path| files.contains(path))
    })
}

fn resolve_declaration_path(path: &Path, files: &BTreeSet<PathBuf>) -> Option<PathBuf> {
    if matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("js" | "jsx" | "ts" | "tsx")
    ) && !is_declaration_file(path)
    {
        let path = path.with_extension("d.ts");
        return files.contains(&path).then_some(path);
    }
    resolve_path_candidates(path, files, &[".d.ts"])
}
