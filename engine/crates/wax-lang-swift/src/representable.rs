//! Source-backed discovery of SwiftUI platform representables.

use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use tree_sitter::Node;

use crate::component_detect::{
    DetectedComponent, collect_component_declarations, component_from_struct,
    is_private_for_discovery,
};
use crate::discover::DiscoverySource;
use crate::swift_ast::{collect_import_bindings, import_module_from_declaration};

pub(crate) struct RepresentableIndex<'tree> {
    structs: HashSet<Node<'tree>>,
}

impl<'tree> RepresentableIndex<'tree> {
    pub(crate) fn new(files: &'tree [DiscoverySource]) -> Self {
        // A repeated struct name remains a joinable candidate across platform branches.
        // Other duplicate declarations stay ambiguous and block extension joins.
        let mut declarations = BTreeMap::<(&Path, &str), Option<Node<'tree>>>::new();
        for file in files {
            let source = file.parsed.source.as_bytes();
            let root = file.parsed.tree.root_node();
            for node in root.named_children(&mut root.walk()) {
                let kind = declaration_kind(node);
                if !matches!(
                    node.kind(),
                    "class_declaration" | "protocol_declaration" | "typealias_declaration"
                ) || kind == Some("extension")
                {
                    continue;
                }
                let Some((None, name)) = node
                    .child_by_field_name("name")
                    .and_then(|name| type_name(name, source))
                else {
                    continue;
                };
                let key = (file.module_root.as_path(), name);
                declarations
                    .entry(key)
                    .and_modify(|existing| {
                        if kind != Some("struct") || existing.is_none() {
                            *existing = None;
                        }
                    })
                    .or_insert((kind == Some("struct")).then_some(node));
            }
        }

        let reexports = SwiftUiReexports::new(files);
        let mut structs = HashSet::new();
        for file in files {
            let source = file.parsed.source.as_bytes();
            let root = file.parsed.tree.root_node();
            let imports = LazyCell::new(|| collect_import_bindings(root, source));
            let module = file.module_root.as_path();
            for node in root.named_children(&mut root.walk()) {
                let kind = declaration_kind(node);
                if node.kind() != "class_declaration"
                    || !matches!(kind, Some("struct" | "extension"))
                    || kind == Some("extension") && node.has_error()
                    || is_private_for_discovery(node, source)
                {
                    continue;
                }
                let Some((qualifier, name)) = node
                    .child_by_field_name("name")
                    .and_then(|name| type_name(name, source))
                else {
                    continue;
                };
                if let Some(qualifier) = qualifier
                    && (Some(qualifier) != file.module.as_deref()
                        || declarations.contains_key(&(module, qualifier)))
                {
                    continue;
                }
                if let Some(Some(declaration)) = declarations.get(&(module, name))
                    && has_representable_conformance(node, source, |protocol| {
                        unqualified_swiftui_visible(
                            protocol,
                            &imports,
                            &reexports,
                            module,
                            &declarations,
                        )
                    })
                {
                    structs.insert(*declaration);
                }
            }
        }

        Self { structs }
    }

    pub(crate) fn components(&self, file: &DiscoverySource) -> Vec<DetectedComponent> {
        let root = file.parsed.tree.root_node();
        let source = file.parsed.source.as_bytes();
        let mut components = collect_component_declarations(root, source, true);
        for node in root.named_children(&mut root.walk()) {
            if self.structs.contains(&node)
                && let Some(component) = component_from_struct(node, source, true)
                && !components
                    .iter()
                    .any(|existing| existing.start_byte == component.start_byte)
            {
                components.push(component);
            }
        }
        components
    }
}

fn unqualified_swiftui_visible(
    protocol: &str,
    imports: &crate::swift_ast::ImportBindings,
    reexports: &SwiftUiReexports<'_>,
    module_root: &Path,
    declarations: &BTreeMap<(&Path, &str), Option<Node<'_>>>,
) -> bool {
    !declarations.contains_key(&(module_root, protocol))
        && if imports.symbol_packages.contains_key(protocol) {
            imports
                .token_origin(protocol)
                .is_some_and(|(origin, _)| origin == "SwiftUI")
        } else {
            reexports.roots.contains(module_root)
                || imports
                    .module_imports
                    .iter()
                    .any(|imported| imported == "SwiftUI" || reexports.exposes_swiftui(imported))
        }
}

struct SwiftUiReexports<'a> {
    modules: BTreeMap<&'a str, Option<&'a Path>>,
    roots: BTreeSet<&'a Path>,
}

impl<'a> SwiftUiReexports<'a> {
    fn new(files: &'a [DiscoverySource]) -> Self {
        let mut modules = BTreeMap::new();
        let mut exports = BTreeMap::<&Path, BTreeSet<String>>::new();
        for file in files {
            let module_root = file.module_root.as_path();
            if let Some(module) = file.module.as_deref() {
                modules
                    .entry(module)
                    .and_modify(|root| {
                        if *root != Some(module_root) {
                            *root = None;
                        }
                    })
                    .or_insert(Some(module_root));
            }
            let root = file.parsed.tree.root_node();
            let source = file.parsed.source.as_bytes();
            for node in root.named_children(&mut root.walk()) {
                if node.kind() == "import_declaration"
                    && !node.has_error()
                    && is_exported_import(node, source)
                    && let Some(module) = import_module_from_declaration(node, source)
                {
                    exports.entry(module_root).or_default().insert(module);
                }
            }
        }

        let mut reexports = Self {
            modules,
            roots: BTreeSet::new(),
        };
        loop {
            let before = reexports.roots.len();
            for (root, imports) in &exports {
                if imports
                    .iter()
                    .any(|module| module == "SwiftUI" || reexports.exposes_swiftui(module))
                {
                    reexports.roots.insert(root);
                }
            }
            if before == reexports.roots.len() {
                return reexports;
            }
        }
    }

    fn exposes_swiftui(&self, module: &str) -> bool {
        self.modules
            .get(module)
            .is_some_and(|root| root.is_some_and(|root| self.roots.contains(root)))
    }
}

fn is_exported_import(node: Node<'_>, source: &[u8]) -> bool {
    node.named_children(&mut node.walk())
        .find(|child| child.kind() == "modifiers")
        .is_some_and(|modifiers| {
            modifiers
                .named_children(&mut modifiers.walk())
                .any(|modifier| {
                    modifier.kind() == "attribute"
                        && modifier.utf8_text(source).ok() == Some("@_exported")
                })
        })
}

fn declaration_kind(node: Node<'_>) -> Option<&'static str> {
    node.child_by_field_name("declaration_kind")
        .map(|kind| kind.kind())
}

fn type_name<'src>(node: Node<'_>, source: &'src [u8]) -> Option<(Option<&'src str>, &'src str)> {
    if node.kind() == "type_identifier" {
        return Some((None, node.utf8_text(source).ok()?));
    }
    if node.kind() != "user_type" {
        return None;
    }
    let identifier = |child: Node<'_>| {
        (child.kind() == "type_identifier")
            .then(|| child.utf8_text(source).ok())
            .flatten()
    };
    let mut cursor = node.walk();
    let mut children = node
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra());
    let first = identifier(children.next()?)?;
    match children.next() {
        None => Some((None, first)),
        Some(second) if children.next().is_none() => Some((Some(first), identifier(second)?)),
        _ => None,
    }
}

fn has_representable_conformance(
    node: Node<'_>,
    source: &[u8],
    unqualified_visible: impl Fn(&str) -> bool,
) -> bool {
    node.named_children(&mut node.walk()).any(|child| {
        if child.kind() != "inheritance_specifier" || child.has_error() {
            return false;
        }
        let Some((qualifier, protocol)) = child
            .child_by_field_name("inherits_from")
            .and_then(|ty| type_name(ty, source))
        else {
            return false;
        };
        matches!(
            protocol,
            "UIViewRepresentable"
                | "NSViewRepresentable"
                | "UIViewControllerRepresentable"
                | "NSViewControllerRepresentable"
        ) && match qualifier {
            Some(module) => module == "SwiftUI",
            None => unqualified_visible(protocol),
        }
    })
}
