use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::Map;
use swc_common::Spanned;
use swc_ecma_ast::{
    Decl, ExportSpecifier, Expr, Id, Ident, ImportSpecifier, Lit, ModuleDecl, ModuleExportName,
    ModuleItem, ObjectLit, PropName, PropOrSpread, TsEntityName, TsType, TsTypeParamInstantiation,
    TsTypeQueryExpr, UnaryOp, VarDeclKind,
};
use wax_contract::{RegistryParameter, RegistryParameterTypeKind};

use super::{
    PropsDefinition, module_declarations, parameter_gap, resolve_registry_module,
    unparenthesized_type,
    variants::{literal_property_name, object_property},
};
use crate::{
    component_detect::module_export_name, component_scope::peel_expr,
    discover::ParsedReactSourceFile, public_exports::relative_module_path,
    swc_parse::ParsedReactModule,
};

pub(super) fn definition_reference(args: Option<&TsTypeParamInstantiation>) -> Option<&Ident> {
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
}

struct ImportBinding {
    path: Option<PathBuf>,
    name: String,
}

enum ExportBinding {
    Local(Id),
    Forwarded(ImportBinding),
}

enum ConstantLookup {
    NotConstant,
    UnavailableImport,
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
    ) -> Result<(&'a ParsedReactModule, &'a Expr), ConstantLookup> {
        use ConstantLookup::{NotConstant, UnavailableImport};

        let (module, bindings) = self.modules.get(parsed.file.as_path()).ok_or(NotConstant)?;
        let (mut parsed, mut bindings) = (*module, bindings);
        let mut id = ident.to_id();
        let mut visited = BTreeSet::new();
        loop {
            if let Some(expr) = bindings.constants.get(&id) {
                return Ok((parsed, *expr));
            }
            let mut import = bindings.imports.get(&id).ok_or(NotConstant)?;
            loop {
                let path = import.path.as_deref().ok_or(UnavailableImport)?;
                if !visited.insert((path, import.name.as_str())) {
                    return Err(UnavailableImport);
                }
                let (target, target_bindings) = self.modules.get(path).ok_or(UnavailableImport)?;
                parsed = target;
                bindings = target_bindings;
                match bindings.exports.get(&import.name).ok_or(NotConstant)? {
                    ExportBinding::Local(local) => {
                        id = local.clone();
                        break;
                    }
                    ExportBinding::Forwarded(target) => import = target,
                }
            }
        }
    }

    pub(super) fn evaluate(
        &self,
        parsed: &ParsedReactModule,
        reference: &Ident,
    ) -> Option<PropsDefinition> {
        let (parsed, Expr::Object(object)) = self.resolve_const(parsed, reference).ok()? else {
            return None;
        };
        self.evaluate_object(parsed, object, reference, &mut BTreeSet::new())
    }

    pub(super) fn unresolved_import(
        &self,
        parsed: &ParsedReactModule,
        reference: &Ident,
    ) -> Option<PropsDefinition> {
        if !matches!(
            self.resolve_const(parsed, reference),
            Err(ConstantLookup::UnavailableImport)
        ) {
            return None;
        }
        Some(PropsDefinition {
            parameters: Vec::new(),
            inherited: false,
            gaps: vec![parameter_gap(format!(
                "definition object `{}` requires import resolution",
                reference.sym
            ))],
        })
    }

    fn evaluate_object(
        &self,
        parsed: &'a ParsedReactModule,
        object: &'a ObjectLit,
        reference: &Ident,
        active: &mut BTreeSet<(&'a Path, swc_common::BytePos)>,
    ) -> Option<PropsDefinition> {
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
        let mut parameters = Vec::<RegistryParameter>::new();
        let mut gaps = Vec::new();
        for entry in entries {
            match entry {
                DefinitionEntry::Field((key, fields, kind)) => {
                    let parameter = literal_property_name(key)
                        .and_then(|name| self.entry_parameter(parsed, name, fields, kind));
                    if let Some(parameter) = parameter {
                        insert_parameter(&mut parameters, parameter);
                    } else {
                        let name = literal_property_name(key)
                            .or_else(|| parsed.source_slice_from_span(key.span()))
                            .unwrap_or_default();
                        gaps.push(definition_gap(reference, format!("entry `{name}`")));
                    }
                }
                DefinitionEntry::Spread(expr) => {
                    let spread = match peel_expr(expr) {
                        Expr::Ident(ident) => {
                            self.resolve_const(parsed, ident)
                                .ok()
                                .and_then(|(module, expr)| match expr {
                                    Expr::Object(object) => {
                                        self.evaluate_object(module, object, ident, active)
                                    }
                                    _ => None,
                                })
                        }
                        _ => None,
                    };
                    if let Some(spread) = spread {
                        gaps.extend(spread.gaps);
                        for parameter in spread.parameters {
                            insert_parameter(&mut parameters, parameter);
                        }
                    } else {
                        let source = parsed
                            .source_slice_from_span(expr.span())
                            .unwrap_or_default();
                        gaps.push(definition_gap(reference, format!("spread `{source}`")));
                    }
                }
            }
        }
        active.remove(&key);
        Some(PropsDefinition {
            parameters,
            inherited: false,
            gaps,
        })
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
                let values = self.enum_values(parsed, object_property(fields, "values")?)?;
                let union = values
                    .iter()
                    .map(|value| serde_json::Value::String(value.clone()).to_string())
                    .collect::<Vec<_>>()
                    .join(" | ");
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

    fn enum_values(&self, parsed: &ParsedReactModule, expr: &Expr) -> Option<Vec<String>> {
        let expr = peel_expr(expr);
        let (parsed, expr) = match expr {
            Expr::Ident(ident) => self.resolve_const(parsed, ident).ok()?,
            _ => (parsed, expr),
        };
        let Expr::Array(array) = expr else {
            return None;
        };
        let mut seen = BTreeSet::new();
        let mut values = Vec::new();
        for element in &array.elems {
            let element = element.as_ref()?;
            if element.spread.is_some() {
                return None;
            }
            let value = match peel_expr(&element.expr) {
                Expr::Lit(Lit::Str(value)) => value.value.to_string_lossy().into_owned(),
                expr => literal_source(parsed, expr)?,
            };
            if value.trim().is_empty() {
                return None;
            }
            if seen.insert(value.clone()) {
                values.push(value);
            }
        }
        (!values.is_empty()).then_some(values)
    }
}

enum DefinitionEntry<'a> {
    Field((&'a PropName, &'a ObjectLit, String)),
    Spread(&'a Expr),
}

fn definition_gap(reference: &Ident, entry: String) -> wax_contract::RegistryFieldGap {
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
                bindings
                    .exports
                    .extend(const_bindings(&export.decl).map(|(ident, _)| {
                        (ident.sym.to_string(), ExportBinding::Local(ident.to_id()))
                    }));
            }
            ModuleDecl::ExportNamed(export) if !export.type_only => {
                let target = export.src.as_ref().map(|source| {
                    relative_module_path(&parsed.file, &source.value.to_string_lossy())
                        .and_then(|path| resolve_registry_module(&path, known_files))
                });
                for specifier in &export.specifiers {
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

fn entry_fields(entry: &PropOrSpread) -> Option<(&PropName, &ObjectLit, String)> {
    let prop = entry.as_prop()?.as_key_value()?;
    let Expr::Object(fields) = peel_expr(&prop.value) else {
        return None;
    };
    let Expr::Lit(Lit::Str(kind)) = peel_expr(object_property(fields, "type")?) else {
        return None;
    };
    Some((&prop.key, fields, kind.value.to_string_lossy().into_owned()))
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
