use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::Map;
use swc_common::Spanned;
use swc_ecma_ast::{
    Decl, ExportSpecifier, Expr, Id, Ident, ImportSpecifier, Lit, ModuleDecl, ModuleExportName,
    ModuleItem, ObjectLit, PropName, PropOrSpread, TsEntityName, TsType, TsTypeParamInstantiation,
    TsTypeQueryExpr, UnaryOp, VarDeclKind,
};
use wax_contract::{RegistryFieldGap, RegistryParameter, RegistryParameterTypeKind};

use super::{
    PropsDefinition, module_declarations, parameter_gap, resolve_registry_module,
    unparenthesized_type,
    variants::{literal_property_name, object_property, property_name},
};
use crate::{
    component_detect::module_export_name, component_scope::peel_expr,
    discover::ParsedReactSourceFile, module_graph::declared_names,
    public_exports::relative_module_path, swc_parse::ParsedReactModule,
};

fn definition_reference(args: Option<&TsTypeParamInstantiation>) -> Option<&Ident> {
    let [arg] = args?.params.as_slice() else {
        return None;
    };
    let TsType::TsTypeQuery(query) = unparenthesized_type(arg) else {
        return None;
    };
    let TsTypeQueryExpr::TsEntityName(TsEntityName::Ident(ident)) = &query.expr_name else {
        return None;
    };
    query.type_args.is_none().then_some(ident)
}

#[derive(Default)]
struct ModuleBindings<'a> {
    constants: HashMap<Id, &'a Expr>,
    exports: HashMap<String, ExportBinding>,
    imports: HashMap<Id, ImportBinding>,
    star_exports: Vec<Option<PathBuf>>,
}

struct ImportBinding {
    path: Option<PathBuf>,
    name: String,
}

enum ExportBinding {
    Local(Id),
    Forwarded(ImportBinding),
    Opaque,
}

type ExportOrigin<'a> = (&'a ParsedReactModule, Id);
type ActiveExports<'a> = BTreeSet<(&'a Path, String)>;
type ActiveObjects<'a> = BTreeSet<(&'a Path, swc_common::BytePos)>;

#[derive(Default)]
struct ObjectFacts {
    parameters: Vec<RegistryParameter>,
    gaps: Vec<RegistryFieldGap>,
}

impl ObjectFacts {
    fn add_gap(&mut self, gap: RegistryFieldGap) {
        if !self.gaps.contains(&gap) {
            self.gaps.push(gap);
        }
    }
}

pub(super) struct DefinitionObjects<'a> {
    modules: BTreeMap<&'a Path, (&'a ParsedReactModule, ModuleBindings<'a>)>,
}

impl<'a> DefinitionObjects<'a> {
    pub(super) fn new(files: &'a [ParsedReactSourceFile], known_files: &BTreeSet<PathBuf>) -> Self {
        let modules = files
            .iter()
            .map(|file| {
                let parsed = &file.parsed;
                (
                    parsed.file.as_path(),
                    (parsed, collect_bindings(parsed, known_files)),
                )
            })
            .collect();
        Self { modules }
    }

    fn resolve_const(
        &self,
        parsed: &ParsedReactModule,
        ident: &Ident,
    ) -> Option<(&'a ParsedReactModule, &'a Expr)> {
        let (module, bindings) = self.modules.get(parsed.file.as_path())?;
        let id = ident.to_id();
        if let Some(expr) = bindings.constants.get(&id) {
            return Some((module, expr));
        }
        let import = bindings.imports.get(&id)?;
        let (module, id) = self
            .resolve_export(import.path.as_deref(), &import.name, &mut BTreeSet::new())
            .ok()??;
        let (_, bindings) = self.modules.get(module.file.as_path())?;
        Some((module, bindings.constants.get(&id)?))
    }

    // A missing name or a cycle can be skipped when following stars. An
    // unavailable module or conflicting origin makes the result uncertain.
    fn resolve_export(
        &self,
        path: Option<&Path>,
        name: &str,
        active: &mut ActiveExports<'a>,
    ) -> Result<Option<ExportOrigin<'a>>, ()> {
        let (module, bindings) = self.modules.get(path.ok_or(())?).ok_or(())?;
        let key = (module.file.as_path(), name.to_owned());
        if !active.insert(key.clone()) {
            return Ok(None);
        }
        let result = match bindings.exports.get(name) {
            Some(ExportBinding::Local(id)) => match bindings.imports.get(id) {
                Some(import) => self.resolve_export(import.path.as_deref(), &import.name, active),
                None => Ok(Some((*module, id.clone()))),
            },
            Some(ExportBinding::Forwarded(import)) => {
                self.resolve_export(import.path.as_deref(), &import.name, active)
            }
            Some(ExportBinding::Opaque) => Err(()),
            None if name != "default" => self.resolve_star_export(bindings, name, active),
            None => Ok(None),
        };
        active.remove(&key);
        result
    }

    fn resolve_star_export(
        &self,
        bindings: &ModuleBindings<'a>,
        name: &str,
        active: &mut ActiveExports<'a>,
    ) -> Result<Option<ExportOrigin<'a>>, ()> {
        let mut resolved: Option<ExportOrigin<'_>> = None;
        for path in &bindings.star_exports {
            if let Some((module, id)) = self.resolve_export(path.as_deref(), name, active)? {
                if resolved.as_ref().is_some_and(|(previous, previous_id)| {
                    previous.file != module.file || *previous_id != id
                }) {
                    return Err(());
                }
                resolved = Some((module, id));
            }
        }
        Ok(resolved)
    }

    pub(super) fn evaluate(
        &self,
        parsed: &ParsedReactModule,
        args: Option<&TsTypeParamInstantiation>,
    ) -> Option<PropsDefinition> {
        let reference = definition_reference(args)?;
        let (parsed, Expr::Object(object)) = self.resolve_const(parsed, reference)? else {
            return None;
        };
        let mut facts = ObjectFacts::default();
        self.evaluate_object(parsed, object, reference, &mut BTreeSet::new(), &mut facts)?;
        Some(PropsDefinition {
            parameters: facts.parameters,
            inherited: false,
            gaps: facts.gaps,
        })
    }

    fn evaluate_object(
        &self,
        parsed: &'a ParsedReactModule,
        object: &'a ObjectLit,
        reference: &Ident,
        active: &mut ActiveObjects<'a>,
        facts: &mut ObjectFacts,
    ) -> Option<()> {
        let entries = object
            .props
            .iter()
            .map(|entry| match entry {
                PropOrSpread::Prop(_) => Some(DefinitionEntry::Field(entry_fields(entry)?)),
                PropOrSpread::Spread(spread) => Some(DefinitionEntry::Spread(&spread.expr)),
            })
            .collect::<Option<Vec<_>>>()?;
        let key = (parsed.file.as_path(), object.span.lo);
        if !active.insert(key) {
            return None;
        }
        for entry in entries {
            match entry {
                DefinitionEntry::Field((key, fields, kind)) => {
                    let name = literal_property_name(key);
                    let parameter = name.as_ref().zip(kind).and_then(|(name, kind)| {
                        self.entry_parameter(parsed, name.clone(), fields, kind)
                    });
                    if let Some(parameter) = parameter {
                        insert_parameter(&mut facts.parameters, parameter);
                    } else {
                        if let Some(name) = &name {
                            facts.parameters.retain(|parameter| parameter.name != *name);
                        } else {
                            facts.parameters.clear();
                        }
                        let name = name
                            .or_else(|| parsed.source_slice_from_span(key.span()))
                            .unwrap_or_default();
                        facts.add_gap(definition_gap(reference, format!("entry `{name}`")));
                    }
                }
                DefinitionEntry::Spread(expr) => {
                    let spread = match peel_expr(expr) {
                        Expr::Ident(ident) => self.resolve_const(parsed, ident).and_then(
                            |(module, expr)| match expr {
                                Expr::Object(object) => {
                                    self.evaluate_object(module, object, ident, active, facts)
                                }
                                _ => None,
                            },
                        ),
                        _ => None,
                    };
                    if spread.is_none() {
                        facts.parameters.clear();
                        let source = parsed
                            .source_slice_from_span(expr.span())
                            .unwrap_or_default();
                        facts.add_gap(definition_gap(reference, format!("spread `{source}`")));
                    }
                }
            }
        }
        active.remove(&key);
        Some(())
    }

    fn entry_parameter(
        &self,
        parsed: &ParsedReactModule,
        name: String,
        fields: &ObjectLit,
        kind: String,
    ) -> Option<RegistryParameter> {
        use RegistryParameterTypeKind::{Boolean, Enum, Number, String};

        let (type_kind, type_text, allowed_values) = match kind.as_str() {
            "enum" => {
                let (union, values) =
                    self.enum_values(parsed, object_property(fields, "values")?)?;
                (Some(Enum), union, values)
            }
            "boolean" => (Some(Boolean), kind, Vec::new()),
            "string" => (Some(String), kind, Vec::new()),
            "number" => (Some(Number), kind, Vec::new()),
            _ => (None, kind, Vec::new()),
        };
        if type_text.trim().is_empty() {
            return None;
        }
        let default =
            object_property(fields, "default").and_then(|expr| literal_source(parsed, expr));
        let required = object_property(fields, "required").is_some_and(
            |expr| matches!(peel_expr(expr), Expr::Lit(Lit::Bool(value)) if value.value),
        );
        Some(RegistryParameter {
            name,
            type_text: Some(type_text),
            package: None,
            type_kind,
            allowed_values,
            description: None,
            default,
            required: Some(required),
            extra: Map::new(),
        })
    }

    fn enum_values(
        &self,
        parsed: &ParsedReactModule,
        expr: &Expr,
    ) -> Option<(String, Vec<String>)> {
        let expr = peel_expr(expr);
        let (parsed, expr) = match expr {
            Expr::Ident(ident) => self.resolve_const(parsed, ident)?,
            _ => (parsed, expr),
        };
        let Expr::Array(array) = expr else {
            return None;
        };
        let mut seen = BTreeSet::new();
        let mut union = Vec::new();
        let mut values = Vec::new();
        for element in &array.elems {
            let element = element.as_ref()?;
            if element.spread.is_some() {
                return None;
            }
            let (value, member) = match peel_expr(&element.expr) {
                Expr::Lit(Lit::Str(value)) => {
                    let value = value.value.to_string_lossy().into_owned();
                    let member = serde_json::Value::String(value.clone()).to_string();
                    (value, member)
                }
                expr => {
                    let source = literal_source(parsed, expr)?;
                    (source.clone(), source)
                }
            };
            if value.trim().is_empty() {
                return None;
            }
            if seen.insert(value.clone()) {
                values.push(value);
            }
            if !union.contains(&member) {
                union.push(member);
            }
        }
        (!values.is_empty()).then(|| (union.join(" | "), values))
    }
}

enum DefinitionEntry<'a> {
    Field((&'a PropName, &'a ObjectLit, Option<String>)),
    Spread(&'a Expr),
}

fn definition_gap(reference: &Ident, entry: String) -> RegistryFieldGap {
    parameter_gap(format!(
        "definition object `{}` {entry} requires value resolution",
        reference.sym
    ))
}

fn insert_parameter(parameters: &mut Vec<RegistryParameter>, parameter: RegistryParameter) {
    if let Some(previous) = parameters
        .iter_mut()
        .find(|previous| previous.name == parameter.name)
    {
        *previous = parameter;
    } else {
        parameters.push(parameter);
    }
}

fn const_bindings(decl: &Decl) -> impl Iterator<Item = (&Ident, &Expr)> {
    let decls = match decl {
        Decl::Var(var) if var.kind == VarDeclKind::Const => var.decls.as_slice(),
        _ => &[],
    };
    decls
        .iter()
        .filter_map(|decl| Some((&decl.name.as_ident()?.id, peel_expr(decl.init.as_deref()?))))
}

fn collect_bindings<'a>(
    parsed: &'a ParsedReactModule,
    known_files: &BTreeSet<PathBuf>,
) -> ModuleBindings<'a> {
    let mut bindings = ModuleBindings::default();
    bindings.constants.extend(
        module_declarations(parsed)
            .flat_map(const_bindings)
            .map(|(ident, expr)| (ident.to_id(), expr)),
    );
    for item in &parsed.module.body {
        let ModuleItem::ModuleDecl(decl) = item else {
            continue;
        };
        match decl {
            ModuleDecl::ExportDecl(export) => {
                if !matches!(export.decl, Decl::TsInterface(_) | Decl::TsTypeAlias(_)) {
                    bindings.exports.extend(
                        declared_names(&export.decl)
                            .into_iter()
                            .map(|name| (name, ExportBinding::Opaque)),
                    );
                }
                bindings
                    .exports
                    .extend(const_bindings(&export.decl).map(|(ident, _)| {
                        (ident.sym.to_string(), ExportBinding::Local(ident.to_id()))
                    }));
            }
            ModuleDecl::ExportAll(export) if !export.type_only => {
                let path = relative_module_path(&parsed.file, &export.src.value.to_string_lossy())
                    .and_then(|path| resolve_registry_module(&path, known_files));
                bindings.star_exports.push(path);
            }
            ModuleDecl::ExportNamed(export) if !export.type_only => {
                let target = export.src.as_ref().map(|source| {
                    relative_module_path(&parsed.file, &source.value.to_string_lossy())
                        .and_then(|path| resolve_registry_module(&path, known_files))
                });
                for specifier in &export.specifiers {
                    if let ExportSpecifier::Namespace(namespace) = specifier {
                        bindings
                            .exports
                            .insert(module_export_name(&namespace.name), ExportBinding::Opaque);
                        continue;
                    }
                    let ExportSpecifier::Named(named) = specifier else {
                        continue;
                    };
                    if named.is_type_only {
                        continue;
                    }
                    let binding = match &target {
                        Some(path) => ExportBinding::Forwarded(ImportBinding {
                            path: path.clone(),
                            name: module_export_name(&named.orig),
                        }),
                        None => {
                            let ModuleExportName::Ident(ident) = &named.orig else {
                                continue;
                            };
                            ExportBinding::Local(ident.to_id())
                        }
                    };
                    let name = module_export_name(named.exported.as_ref().unwrap_or(&named.orig));
                    bindings.exports.insert(name, binding);
                }
            }
            ModuleDecl::ExportDefaultExpr(export) => {
                if let Expr::Ident(ident) = peel_expr(&export.expr) {
                    bindings
                        .exports
                        .insert("default".to_owned(), ExportBinding::Local(ident.to_id()));
                }
            }
            ModuleDecl::Import(import) => {
                let target =
                    relative_module_path(&parsed.file, &import.src.value.to_string_lossy())
                        .and_then(|path| resolve_registry_module(&path, known_files));
                for specifier in &import.specifiers {
                    let (local, name) = match specifier {
                        ImportSpecifier::Named(named) => {
                            let name = named
                                .imported
                                .as_ref()
                                .map_or_else(|| named.local.sym.to_string(), module_export_name);
                            (&named.local, name)
                        }
                        ImportSpecifier::Default(default) => (&default.local, "default".to_owned()),
                        _ => continue,
                    };
                    bindings.imports.insert(
                        local.to_id(),
                        ImportBinding {
                            path: target.clone(),
                            name,
                        },
                    );
                }
            }
            _ => {}
        }
    }
    bindings
}

fn entry_fields(entry: &PropOrSpread) -> Option<(&PropName, &ObjectLit, Option<String>)> {
    let prop = entry.as_prop()?.as_key_value()?;
    let Expr::Object(fields) = peel_expr(&prop.value) else {
        return None;
    };
    let visible_type = fields
        .props
        .iter()
        .rev()
        .filter_map(PropOrSpread::as_prop)
        .find(|prop| property_name(prop).as_deref() == Some("type"))?
        .as_key_value()?;
    let Expr::Lit(Lit::Str(kind)) = peel_expr(&visible_type.value) else {
        return None;
    };
    let kind = object_property(fields, "type").map(|_| kind.value.to_string_lossy().into_owned());
    Some((&prop.key, fields, kind))
}

fn literal_source(parsed: &ParsedReactModule, expr: &Expr) -> Option<String> {
    let expr = peel_expr(expr);
    match expr {
        Expr::Lit(_) => {}
        Expr::Unary(unary)
            if matches!(unary.op, UnaryOp::Minus | UnaryOp::Plus)
                && matches!(unary.arg.as_ref(), Expr::Lit(Lit::Num(_) | Lit::BigInt(_))) => {}
        _ => return None,
    }
    parsed.source_slice_from_span(expr.span())
}
