//! Static writes to component values, indexed by resolved JavaScript binding.

use std::collections::{BTreeMap, BTreeSet};

use swc_common::{Span, SyntaxContext};
use swc_ecma_ast::{
    AssignExpr, AssignOp, CallExpr, Decl, Expr, Id, Ident, Lit, MemberExpr, MemberProp, ModuleDecl,
    ModuleItem, Pat, Prop, PropName, Stmt, UnaryExpr, UnaryOp, UpdateExpr, VarDeclKind,
};
use swc_ecma_visit::{Visit, VisitWith};

use crate::component_scope::peel_expr;
use crate::discover::{ParsedReactSourceFile, ReactWrapperCallees};

#[derive(Clone, Copy)]
pub(crate) enum MemberValue<'a> {
    Shorthand(&'a Ident),
    Expression(&'a Expr),
}

pub(crate) enum MemberWrites<T> {
    None,
    Uncertain,
    Static { assignments: bool, writes: T },
}

impl MemberValue<'_> {
    pub(crate) fn reference(&self) -> Option<&Ident> {
        match self {
            Self::Shorthand(ident) => Some(ident),
            Self::Expression(expr) => peel_expr(expr).as_ident(),
        }
    }
}

pub(crate) struct CompoundMembers<'a> {
    top_level: SyntaxContext,
    unresolved: SyntaxContext,
    aliases: BTreeMap<Id, &'a Ident>,
    reassigned: BTreeSet<Id>,
    owners: BTreeMap<Id, BTreeMap<&'a str, Option<MemberValue<'a>>>>,
    invalidated: BTreeMap<Id, BTreeSet<String>>,
    dynamic: BTreeSet<Id>,
}

impl<'a> CompoundMembers<'a> {
    pub(crate) fn new(file: &'a ParsedReactSourceFile) -> Self {
        let (unresolved, top_level) = file.binding_contexts;
        let mut members = Self {
            top_level,
            unresolved,
            aliases: BTreeMap::new(),
            reassigned: BTreeSet::new(),
            owners: BTreeMap::new(),
            invalidated: BTreeMap::new(),
            dynamic: BTreeSet::new(),
        };
        let mut assignments = Vec::new();
        for item in &file.parsed.module.body {
            match item {
                ModuleItem::Stmt(Stmt::Decl(Decl::Var(var)))
                | ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(swc_ecma_ast::ExportDecl {
                    decl: Decl::Var(var),
                    ..
                })) if var.kind == VarDeclKind::Const && !var.declare => {
                    for declaration in &var.decls {
                        let (Pat::Ident(binding), Some(init)) =
                            (&declaration.name, &declaration.init)
                        else {
                            continue;
                        };
                        let target = match peel_expr(init) {
                            Expr::Ident(target) => Some(target),
                            Expr::Call(call) => members.object_assign(call).map(|(target, _)| {
                                assignments.push(peel_expr(init));
                                target
                            }),
                            _ => None,
                        };
                        if let Some(target) = target {
                            members.aliases.insert(binding.id.to_id(), target);
                        }
                    }
                }
                ModuleItem::Stmt(Stmt::Expr(statement)) => {
                    assignments.push(peel_expr(&statement.expr))
                }
                _ => {}
            }
        }
        let mut accepted = BTreeSet::new();
        for expr in assignments {
            match expr {
                Expr::Assign(assign) if assign.op == AssignOp::Assign => {
                    if let Some(member) = assign.left.as_simple().and_then(|left| left.as_member())
                    {
                        members.write_member(member, Some(MemberValue::Expression(&assign.right)));
                        accepted.insert(assign.span);
                    }
                }
                Expr::Call(call) => {
                    if let Some((parent, sources)) = members.object_assign(call) {
                        members.write_object(parent, sources);
                        accepted.insert(call.span);
                    }
                }
                _ => {}
            }
        }
        let aliases = module_aliases(&file.parsed.module);
        file.parsed.module.visit_with(&mut OtherWrites {
            members: &mut members,
            accepted,
            aliases,
        });
        members
    }

    pub(crate) fn mark_reassigned<'name>(
        &mut self,
        names: impl Iterator<Item = &'name String>,
        wrappers: &ReactWrapperCallees<'_>,
    ) {
        self.reassigned.extend(
            names
                .map(|name| (name.as_str().into(), self.top_level))
                .filter(|id| wrappers.binding_is_written(id)),
        );
    }

    pub(crate) fn is_reassigned(&self, name: &str) -> bool {
        self.reassigned.contains(&(name.into(), self.top_level))
    }

    pub(crate) fn alias_root<'name>(&'name self, name: &'name str) -> Option<&'name str> {
        match self.alias_target((name.into(), self.top_level)).ok()? {
            Some(target) if target.ctxt == self.top_level => Some(target.sym.as_ref()),
            Some(_) => None,
            None => Some(name),
        }
    }

    pub(crate) fn writes(
        &self,
        name: &str,
    ) -> MemberWrites<impl Iterator<Item = (&str, Option<MemberValue<'a>>)>> {
        let Some(root) = self.alias_root(name) else {
            return MemberWrites::Uncertain;
        };
        let root = (root.into(), self.top_level);
        if self.dynamic.contains(&root) {
            return MemberWrites::Uncertain;
        }
        let assignments = self.owners.get(&root);
        let invalidated = self.invalidated.get(&root);
        if assignments.is_none() && invalidated.is_none() {
            return MemberWrites::None;
        }
        let values = assignments.into_iter().flatten().map(|(&name, value)| {
            let value = value.filter(|value| {
                value
                    .reference()
                    .is_none_or(|reference| self.alias_target(reference.to_id()).is_ok())
            });
            (name, value)
        });
        MemberWrites::Static {
            assignments: assignments.is_some(),
            writes: values.chain(
                invalidated
                    .into_iter()
                    .flatten()
                    .map(|name| (name.as_str(), None)),
            ),
        }
    }

    fn alias_target(&self, mut id: Id) -> Result<Option<&'a Ident>, ()> {
        let mut last = None;
        let mut visited = BTreeSet::new();
        loop {
            if self.reassigned.contains(&id) {
                return Err(());
            }
            let Some(target) = self.aliases.get(&id) else {
                return Ok(last);
            };
            if !visited.insert(id) {
                return Err(());
            }
            last = Some(*target);
            id = target.to_id();
        }
    }

    fn owner(&self, parent: &Ident) -> Option<Id> {
        let parent = self.alias_target(parent.to_id()).ok()?.unwrap_or(parent);
        (parent.ctxt == self.top_level).then(|| parent.to_id())
    }

    fn write_member(&mut self, member: &'a MemberExpr, value: Option<MemberValue<'a>>) {
        let Some(owner) = peel_expr(&member.obj)
            .as_ident()
            .and_then(|parent| self.owner(parent))
        else {
            return;
        };
        if let Some(property) = member_property_key(member) {
            self.write(owner, property, value);
        } else if member_is_dynamic(member) {
            self.dynamic.insert(owner);
        }
    }

    fn object_assign<'call>(
        &self,
        call: &'call CallExpr,
    ) -> Option<(&'call Ident, &'call [swc_ecma_ast::ExprOrSpread])> {
        let method = peel_expr(call.callee.as_expr()?).as_member()?;
        let object = peel_expr(&method.obj).as_ident()?;
        let (target, sources) = call.args.split_first()?;
        (object.sym == "Object"
            && object.ctxt == self.unresolved
            && method.prop.is_ident_with("assign")
            && target.spread.is_none())
        .then_some((peel_expr(&target.expr).as_ident()?, sources))
    }

    fn write_object(&mut self, parent: &'a Ident, sources: &'a [swc_ecma_ast::ExprOrSpread]) {
        let Some(owner) = self.owner(parent) else {
            return;
        };
        if let [source] = sources
            && source.spread.is_none()
            && let Expr::Object(object) = peel_expr(&source.expr)
        {
            for property in &object.props {
                match property.as_prop().map(Box::as_ref) {
                    Some(Prop::Shorthand(value)) => {
                        self.write(
                            owner.clone(),
                            value.sym.as_ref(),
                            Some(MemberValue::Shorthand(value)),
                        );
                    }
                    Some(Prop::KeyValue(entry)) => {
                        let name = match &entry.key {
                            PropName::Ident(key) => Some(key.sym.as_ref()),
                            PropName::Str(key) => key.value.as_str(),
                            PropName::Computed(key) => string_key(&key.expr),
                            _ => None,
                        };
                        if let Some(name) = name {
                            self.write(
                                owner.clone(),
                                name,
                                Some(MemberValue::Expression(&entry.value)),
                            );
                        } else {
                            self.dynamic.insert(owner);
                            return;
                        }
                    }
                    _ => {
                        self.dynamic.insert(owner);
                        return;
                    }
                }
            }
            return;
        }
        self.dynamic.insert(owner);
    }

    fn write(&mut self, owner: Id, name: &'a str, value: Option<MemberValue<'a>>) {
        self.owners
            .entry(owner)
            .or_default()
            .entry(name)
            .and_modify(|previous| *previous = None)
            .or_insert(value);
    }
}

fn module_aliases(module: &swc_ecma_ast::Module) -> BTreeMap<Id, Id> {
    struct AliasCollector(BTreeMap<Id, Id>);
    impl Visit for AliasCollector {
        fn visit_var_declarator(&mut self, declaration: &swc_ecma_ast::VarDeclarator) {
            if let (Pat::Ident(binding), Some(init)) = (&declaration.name, &declaration.init)
                && let Expr::Ident(target) = peel_expr(init)
            {
                self.0.insert(binding.id.to_id(), target.to_id());
            }
            declaration.visit_children_with(self);
        }
    }
    let mut collector = AliasCollector(BTreeMap::new());
    module.visit_with(&mut collector);
    collector.0
}

fn string_key(expr: &Expr) -> Option<&str> {
    let Expr::Lit(Lit::Str(key)) = peel_expr(expr) else {
        return None;
    };
    key.value.as_str()
}

fn member_property_key(member: &MemberExpr) -> Option<&str> {
    match &member.prop {
        MemberProp::Ident(property) => Some(property.sym.as_ref()),
        MemberProp::Computed(property) => string_key(&property.expr),
        MemberProp::PrivateName(_) => None,
    }
}

fn member_is_dynamic(member: &MemberExpr) -> bool {
    matches!(member.prop, MemberProp::Computed(_)) && member_property_key(member).is_none()
}

struct OtherWrites<'a, 'index> {
    members: &'index mut CompoundMembers<'a>,
    accepted: BTreeSet<Span>,
    aliases: BTreeMap<Id, Id>,
}

impl OtherWrites<'_, '_> {
    fn invalidate(&mut self, member: &MemberExpr) {
        let Some(parent) = peel_expr(&member.obj).as_ident() else {
            return;
        };
        let mut id = parent.to_id();
        let mut visited = BTreeSet::new();
        while let Some(target) = self.aliases.get(&id) {
            if !visited.insert(id) {
                return;
            }
            id = target.clone();
        }
        let Some(owner) = self.members.owner(&Ident {
            span: parent.span,
            ctxt: id.1,
            sym: id.0,
            optional: false,
        }) else {
            return;
        };
        if let Some(property) = member_property_key(member) {
            self.members
                .invalidated
                .entry(owner)
                .or_default()
                .insert(property.to_owned());
        } else if member_is_dynamic(member) {
            self.members.dynamic.insert(owner);
        }
    }
}

impl Visit for OtherWrites<'_, '_> {
    fn visit_assign_expr(&mut self, assign: &AssignExpr) {
        if !self.accepted.contains(&assign.span)
            && let Some(member) = assign.left.as_simple().and_then(|left| left.as_member())
        {
            self.invalidate(member);
        }
        assign.visit_children_with(self);
    }

    fn visit_update_expr(&mut self, update: &UpdateExpr) {
        if let Some(member) = peel_expr(&update.arg).as_member() {
            self.invalidate(member);
        }
        update.visit_children_with(self);
    }

    fn visit_unary_expr(&mut self, unary: &UnaryExpr) {
        if unary.op == UnaryOp::Delete
            && let Some(member) = peel_expr(&unary.arg).as_member()
        {
            self.invalidate(member);
        }
        unary.visit_children_with(self);
    }

    fn visit_pat(&mut self, pattern: &Pat) {
        if let Pat::Expr(expr) = pattern
            && let Some(member) = peel_expr(expr).as_member()
        {
            self.invalidate(member);
        }
        pattern.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &CallExpr) {
        if !self.accepted.contains(&call.span)
            && let Some((parent, _)) = self.members.object_assign(call)
            && let Some(owner) = self.members.owner(parent)
        {
            self.members.dynamic.insert(owner);
        }
        call.visit_children_with(self);
    }
}
