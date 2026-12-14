//! Merging and replacing discovered registry facts in authored registries.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use wax_contract::{
    RegistryComponent, RegistryDetails, RegistryDocument, RegistryError, RegistryExtractionStatus,
    RegistryToken,
};

use wax_lang_api::{
    discover::DISCOVERED_REACT_DEFAULT_IMPORTS, discovered_token_marker,
    refresh_discovered_token_value,
};

/// Result of merging discovered facts into an optional authored registry.
#[derive(Debug, Clone, PartialEq)]
pub struct RegistryMerge {
    /// Resulting registry document after merging or replacement.
    pub document: RegistryDocument,
    /// Entry-level changes suitable for a preview UI.
    pub changes: Vec<RegistryMergeChange>,
    /// Non-fatal identity conflicts encountered during the merge.
    pub diagnostics: Vec<RegistryMergeDiagnostic>,
}

/// Kind of registry entry affected by a merge.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegistryMergeEntryKind {
    /// Component registry entry.
    Component,
    /// Token registry entry.
    Token,
}

/// Kind of observable entry-level merge change.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegistryMergeChangeKind {
    /// A newly discovered entry was added.
    Added,
    /// Generated facts or observation status changed on an existing entry.
    Updated,
    /// An entry absent from a replacement document was removed.
    Removed,
}

/// Structured entry-level change returned for merge previews.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryMergeChange {
    /// Registry entry kind.
    pub entry_kind: RegistryMergeEntryKind,
    /// Stable id in the merged document.
    pub id: String,
    /// Change applied to the entry.
    pub kind: RegistryMergeChangeKind,
}

/// Stable diagnostic code emitted by registry merging.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegistryMergeDiagnosticCode {
    /// Available identity evidence points at multiple authored entries.
    IdentityConflict,
}

/// Non-fatal merge diagnostic that preserves ambiguous authored entries.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryMergeDiagnostic {
    /// Stable machine-readable diagnostic code.
    pub code: RegistryMergeDiagnosticCode,
    /// Registry entry kind involved in the conflict.
    pub entry_kind: RegistryMergeEntryKind,
    /// Id supplied by the discovered entry.
    pub discovered_id: String,
    /// Human-readable conflict explanation.
    pub message: String,
}

/// Typed failures returned by [`merge_registry`] and [`replace_registry`].
#[derive(Debug, Error)]
pub enum RegistryMergeError {
    /// The existing registry violates the public registry contract.
    #[error("existing registry is invalid: {0}")]
    InvalidExisting(#[source] RegistryError),
    /// The discovered registry violates the public registry contract.
    #[error("discovered registry is invalid: {0}")]
    InvalidDiscovered(#[source] RegistryError),
    /// The merged registry violates the public registry contract.
    #[error("merged registry is invalid: {0}")]
    InvalidMerged(#[source] RegistryError),
}

/// Merges generated discovery facts without replacing creator-owned content.
///
/// `complete` describes whether discovery enumerated the full source scope. It
/// is accepted for API/spec compatibility and never authorizes pruning; entries
/// absent from discovery are retained with a `not_observed` extraction status
/// whether `complete` is `true` or `false`.
///
/// # Errors
///
/// Returns [`RegistryMergeError`] when an input or the merged output violates
/// the registry contract.
pub fn merge_registry(
    existing: Option<&RegistryDocument>,
    discovered: &RegistryDocument,
    complete: bool,
) -> Result<RegistryMerge, RegistryMergeError> {
    // Enumeration completeness is intentionally unused today: limited roots
    // never authorize deletion, and retention/`not_observed` is identical for
    // both values. Keep the parameter so callers can pass the discovery signal
    // without a future API break.
    let _ = complete;
    validate_inputs(existing, discovered)?;

    let Some(existing) = existing else {
        return Ok(RegistryMerge {
            document: discovered.clone(),
            changes: discovered_changes(discovered),
            diagnostics: Vec::new(),
        });
    };

    let mut document = existing.clone();
    let mut changes = Vec::new();
    let mut diagnostics = Vec::new();
    let existing_component_count = document.components.len();
    let existing_token_count = document.tokens.len();

    merge_entries(
        &mut document.components,
        existing_component_count,
        &discovered.components,
        RegistryMergeEntryKind::Component,
        resolve_component_identity,
        &mut changes,
        &mut diagnostics,
    );
    merge_entries(
        &mut document.tokens,
        existing_token_count,
        &discovered.tokens,
        RegistryMergeEntryKind::Token,
        resolve_token_identity,
        &mut changes,
        &mut diagnostics,
    );

    document
        .validate()
        .map_err(RegistryMergeError::InvalidMerged)?;
    Ok(RegistryMerge {
        document,
        changes,
        diagnostics,
    })
}

/// Replaces an existing registry and reports stable-id entry changes.
///
/// Removals follow existing document order. Additions and updates follow the
/// replacement document order, with components preceding tokens in both cases.
///
/// # Errors
///
/// Returns [`RegistryMergeError`] when either input violates the registry
/// contract.
pub fn replace_registry(
    existing: Option<&RegistryDocument>,
    replacement: &RegistryDocument,
) -> Result<RegistryMerge, RegistryMergeError> {
    validate_inputs(existing, replacement)?;

    let Some(existing) = existing else {
        return Ok(RegistryMerge {
            document: replacement.clone(),
            changes: discovered_changes(replacement),
            diagnostics: Vec::new(),
        });
    };

    let mut changes = Vec::new();
    append_removed_changes(
        &existing.components,
        &replacement.components,
        RegistryMergeEntryKind::Component,
        &mut changes,
    );
    append_removed_changes(
        &existing.tokens,
        &replacement.tokens,
        RegistryMergeEntryKind::Token,
        &mut changes,
    );
    append_replacement_changes(
        &existing.components,
        &replacement.components,
        RegistryMergeEntryKind::Component,
        &mut changes,
    );
    append_replacement_changes(
        &existing.tokens,
        &replacement.tokens,
        RegistryMergeEntryKind::Token,
        &mut changes,
    );

    Ok(RegistryMerge {
        document: replacement.clone(),
        changes,
        diagnostics: Vec::new(),
    })
}

fn validate_inputs(
    existing: Option<&RegistryDocument>,
    discovered: &RegistryDocument,
) -> Result<(), RegistryMergeError> {
    if let Some(existing) = existing {
        existing
            .validate()
            .map_err(RegistryMergeError::InvalidExisting)?;
    }
    discovered
        .validate()
        .map_err(RegistryMergeError::InvalidDiscovered)?;
    Ok(())
}

trait MergeEntry: Clone + PartialEq {
    fn id(&self) -> &str;
    fn details(&self) -> Option<&RegistryDetails>;
    fn set_details(&mut self, details: Option<RegistryDetails>);

    fn merge_observation(&mut self, observed: &Self) -> bool {
        let details = merge_details(self.details(), observed.details(), false);
        if self.details() == details.as_ref() {
            return false;
        }
        self.set_details(details);
        true
    }
}

fn append_removed_changes<T: MergeEntry>(
    existing: &[T],
    replacement: &[T],
    entry_kind: RegistryMergeEntryKind,
    changes: &mut Vec<RegistryMergeChange>,
) {
    changes.extend(
        existing
            .iter()
            .filter(|entry| {
                !replacement
                    .iter()
                    .any(|replacement| replacement.id() == entry.id())
            })
            .map(|entry| RegistryMergeChange {
                entry_kind,
                id: entry.id().to_owned(),
                kind: RegistryMergeChangeKind::Removed,
            }),
    );
}

fn append_replacement_changes<T: MergeEntry>(
    existing: &[T],
    replacement: &[T],
    entry_kind: RegistryMergeEntryKind,
    changes: &mut Vec<RegistryMergeChange>,
) {
    changes.extend(replacement.iter().filter_map(|entry| {
        let kind = match existing.iter().find(|existing| existing.id() == entry.id()) {
            Some(existing) if existing == entry => return None,
            Some(_) => RegistryMergeChangeKind::Updated,
            None => RegistryMergeChangeKind::Added,
        };
        Some(RegistryMergeChange {
            entry_kind,
            id: entry.id().to_owned(),
            kind,
        })
    }));
}

impl MergeEntry for RegistryComponent {
    fn id(&self) -> &str {
        &self.id
    }

    fn details(&self) -> Option<&RegistryDetails> {
        self.details.as_ref()
    }

    fn set_details(&mut self, details: Option<RegistryDetails>) {
        self.details = details;
    }

    fn merge_observation(&mut self, observed: &Self) -> bool {
        let previous = discovery_owned_imports(self);
        let fresh = discovery_owned_imports(observed);
        let mut details = merge_details(self.details.as_ref(), observed.details.as_ref(), false);
        let mut imports_changed = false;
        if let Some(fresh) = fresh.and_then(serde_json::Value::as_array)
            && self.package == observed.package
        {
            let previous: BTreeSet<_> = previous
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .collect();
            let mut imports = self.react_default_imports.clone();
            imports.retain(|specifier| !previous.contains(specifier.as_str()));
            for specifier in &observed.react_default_imports {
                if fresh.iter().any(|value| value.as_str() == Some(specifier))
                    && !imports.contains(specifier)
                {
                    imports.push(specifier.clone());
                }
            }
            imports_changed = imports != self.react_default_imports;
            self.react_default_imports = imports;
        } else if let Some(details) = &mut details {
            // An older pack may refresh other details without observing React bindings.
            if let Some(previous) = previous {
                details.extra.insert(
                    DISCOVERED_REACT_DEFAULT_IMPORTS.to_owned(),
                    previous.clone(),
                );
            } else {
                details.extra.remove(DISCOVERED_REACT_DEFAULT_IMPORTS);
            }
        }
        if self.details == details && !imports_changed {
            return false;
        }
        self.details = details;
        true
    }
}

fn discovery_owned_imports(component: &RegistryComponent) -> Option<&serde_json::Value> {
    component
        .details
        .as_ref()?
        .extra
        .get(DISCOVERED_REACT_DEFAULT_IMPORTS)
}

impl MergeEntry for RegistryToken {
    fn id(&self) -> &str {
        &self.id
    }

    fn details(&self) -> Option<&RegistryDetails> {
        self.details.as_ref()
    }

    fn set_details(&mut self, details: Option<RegistryDetails>) {
        self.details = details;
    }

    fn merge_observation(&mut self, observed: &Self) -> bool {
        let prior_marker = discovered_token_marker(self.details.as_ref());
        let fresh_literal = discovered_token_marker(observed.details.as_ref()).filter(|marker| {
            observed.value.as_deref() == Some(*marker)
                && observed
                    .details
                    .as_ref()
                    .is_some_and(|details| details.status == RegistryExtractionStatus::Complete)
        });
        let mut details = merge_details(self.details.as_ref(), observed.details.as_ref(), true);
        let value_changed = refresh_discovered_token_value(
            &mut self.value,
            prior_marker,
            details.as_mut(),
            fresh_literal,
        );
        if value_changed || self.details != details {
            self.details = details;
            return true;
        }
        false
    }
}

fn merge_entries<T: MergeEntry>(
    entries: &mut Vec<T>,
    existing_count: usize,
    discovered_entries: &[T],
    entry_kind: RegistryMergeEntryKind,
    resolve: impl Fn(&[T], &T) -> IdentityResolution,
    changes: &mut Vec<RegistryMergeChange>,
    diagnostics: &mut Vec<RegistryMergeDiagnostic>,
) {
    let mut retain_details = vec![false; existing_count];
    let kind_label = entry_kind_label(entry_kind);

    for discovered in discovered_entries {
        match resolve(&entries[..existing_count], discovered) {
            IdentityResolution::Match(index) => {
                retain_details[index] = true;
                let entry = &mut entries[index];
                if entry.merge_observation(discovered) {
                    changes.push(updated_change(entry_kind, entry.id()));
                }
            }
            IdentityResolution::NoMatch => {
                changes.push(RegistryMergeChange {
                    entry_kind,
                    id: discovered.id().to_owned(),
                    kind: RegistryMergeChangeKind::Added,
                });
                entries.push(discovered.clone());
            }
            IdentityResolution::Conflict(candidate_indices) => {
                // Diagnostics only: leave candidate extraction untouched.
                for &index in &candidate_indices {
                    retain_details[index] = true;
                }
                let candidate_ids = candidate_indices
                    .iter()
                    .map(|&index| entries[index].id().to_owned())
                    .collect::<Vec<_>>();
                diagnostics.push(RegistryMergeDiagnostic {
                    code: RegistryMergeDiagnosticCode::IdentityConflict,
                    entry_kind,
                    discovered_id: discovered.id().to_owned(),
                    message: format!(
                        "discovered {kind_label} `{}` has ambiguous identity candidates: {}",
                        discovered.id(),
                        candidate_ids.join(", ")
                    ),
                });
                if !entries.iter().any(|entry| entry.id() == discovered.id()) {
                    changes.push(RegistryMergeChange {
                        entry_kind,
                        id: discovered.id().to_owned(),
                        kind: RegistryMergeChangeKind::Added,
                    });
                    entries.push(discovered.clone());
                }
            }
        }
    }

    for (index, retain) in retain_details.into_iter().enumerate() {
        if retain {
            continue;
        }
        let entry = &mut entries[index];
        let details = Some(not_observed(entry.details()));
        if entry.details() != details.as_ref() {
            let id = entry.id().to_owned();
            entry.set_details(details);
            changes.push(updated_change(entry_kind, &id));
        }
    }
}

fn merge_details(
    existing: Option<&RegistryDetails>,
    discovered: Option<&RegistryDetails>,
    preserve_token_details: bool,
) -> Option<RegistryDetails> {
    let Some(discovered) = discovered else {
        return existing.cloned().map(|mut details| {
            details.status = RegistryExtractionStatus::Stale;
            details
        });
    };
    let Some(existing) = existing else {
        return Some(discovered.clone());
    };
    if existing == discovered {
        return Some(existing.clone());
    }
    let mut merged = existing.clone();
    merged.status = match discovered.status {
        RegistryExtractionStatus::Complete if !preserve_token_details => {
            return Some(discovered.clone());
        }
        RegistryExtractionStatus::Complete => RegistryExtractionStatus::Complete,
        RegistryExtractionStatus::Partial => RegistryExtractionStatus::Partial,
        RegistryExtractionStatus::Unavailable | RegistryExtractionStatus::Stale => {
            RegistryExtractionStatus::Stale
        }
        RegistryExtractionStatus::NotObserved => RegistryExtractionStatus::NotObserved,
    };
    if let Some(evidence) = &discovered.source_evidence {
        let mut evidence = evidence.clone();
        if preserve_token_details && let Some(previous) = &merged.source_evidence {
            evidence.extra.extend(previous.extra.clone());
        }
        merged.source_evidence = Some(evidence);
    }
    if discovered.documentation.is_some() {
        merged.documentation.clone_from(&discovered.documentation);
    }
    if discovered.signature.is_some() {
        merged.signature.clone_from(&discovered.signature);
    }
    if discovered.deprecation.is_some() {
        merged.deprecation.clone_from(&discovered.deprecation);
    }
    if !discovered.attachments.is_empty() {
        merged.attachments.clone_from(&discovered.attachments);
    }
    if !discovered.field_gaps.is_empty() {
        merged.field_gaps.clone_from(&discovered.field_gaps);
    }
    if !discovered.best_practices.is_empty() {
        merged.best_practices.clone_from(&discovered.best_practices);
    }
    for (key, value) in &discovered.extra {
        if !preserve_token_details || !merged.extra.contains_key(key) {
            merged.extra.insert(key.clone(), value.clone());
        }
    }
    Some(merged)
}

fn not_observed(existing: Option<&RegistryDetails>) -> RegistryDetails {
    let mut details = existing.cloned().unwrap_or_else(|| RegistryDetails {
        status: RegistryExtractionStatus::NotObserved,
        source_evidence: None,
        documentation: None,
        signature: None,
        deprecation: None,
        attachments: Vec::new(),
        field_gaps: Vec::new(),
        best_practices: Vec::new(),
        extra: serde_json::Map::new(),
    });
    details.status = RegistryExtractionStatus::NotObserved;
    details
}

enum IdentityResolution {
    Match(usize),
    NoMatch,
    Conflict(Vec<usize>),
}

fn resolve_component_identity(
    existing: &[RegistryComponent],
    discovered: &RegistryComponent,
) -> IdentityResolution {
    let id_match = existing
        .iter()
        .position(|component| component.id == discovered.id);
    let candidates = existing
        .iter()
        .enumerate()
        .filter(|(_, component)| match &discovered.package {
            Some(package) => {
                component.package.as_ref() == Some(package) && component.symbol == discovered.symbol
            }
            None => component.symbol == discovered.symbol,
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();

    resolve_identity(id_match, &candidates)
}

pub(crate) fn retain_css_variant_groups(
    seed: &[RegistryToken],
    discovered: &mut Vec<RegistryToken>,
) -> Result<(), RegistryMergeError> {
    let mut retained_ids = BTreeSet::new();
    for token in seed.iter().filter(|token| !token.css_variants.is_empty()) {
        retained_ids.insert(token.id.as_str());
        retained_ids.extend(token.css_variants.iter().map(String::as_str));
    }
    if retained_ids.is_empty() {
        return Ok(());
    }

    let retained_identities: BTreeSet<_> = seed
        .iter()
        .filter(|token| retained_ids.contains(token.id.as_str()))
        .map(|token| (token.key.as_str(), token.package.as_deref()))
        .collect();
    let invalid = |index, message| {
        RegistryMergeError::InvalidDiscovered(RegistryError::ContractViolation {
            field: format!("tokens[{index}]"),
            message,
        })
    };

    // Validate IDs before replacing any generated ID with an authored one.
    let mut discovered_ids = BTreeSet::new();
    for (index, token) in discovered.iter().enumerate() {
        if !discovered_ids.insert(token.id.as_str()) {
            return Err(invalid(index, format!("duplicate token ID `{}`", token.id)));
        }
    }

    let mut matched = BTreeSet::new();
    for (index, token) in discovered.iter_mut().enumerate() {
        if !retained_ids.contains(token.id.as_str())
            && !retained_identities.contains(&(token.key.as_str(), token.package.as_deref()))
        {
            continue;
        }
        let IdentityResolution::Match(seed_index) = resolve_token_identity(seed, token) else {
            return Err(invalid(
                index,
                format!("conflicting CSS variant identity for `{}`", token.id),
            ));
        };
        let authored = &seed[seed_index];
        if !retained_ids.contains(authored.id.as_str())
            || authored.key != token.key
            || authored.package != token.package
        {
            return Err(invalid(
                index,
                format!("conflicting CSS variant identity for `{}`", token.id),
            ));
        }
        if !matched.insert(authored.id.as_str()) {
            return Err(invalid(
                index,
                format!(
                    "multiple discoveries match retained CSS token `{}`",
                    authored.id
                ),
            ));
        }
        let mut retained = authored.clone();
        if let Some(details) = &token.details {
            retained.details = merge_details(retained.details.as_ref(), Some(details), true);
        }
        *token = retained;
    }
    discovered.extend(seed.iter().filter_map(|token| {
        if !retained_ids.contains(token.id.as_str()) || matched.contains(token.id.as_str()) {
            return None;
        }
        let mut retained = token.clone();
        retained.details = token.details.as_ref().map(|details| {
            let mut details = details.clone();
            details.status = RegistryExtractionStatus::NotObserved;
            details
        });
        Some(retained)
    }));
    Ok(())
}

fn resolve_token_identity(
    existing: &[RegistryToken],
    discovered: &RegistryToken,
) -> IdentityResolution {
    let id_match = existing.iter().position(|token| token.id == discovered.id);
    let candidates = existing
        .iter()
        .enumerate()
        .filter(|(_, token)| token.key == discovered.key && token.package == discovered.package)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();

    resolve_identity(id_match, &candidates)
}

fn resolve_identity(id_match: Option<usize>, candidates: &[usize]) -> IdentityResolution {
    if let Some(id_index) = id_match {
        // Exact IDs disambiguate ambiguous fallbacks; only conflict when a
        // unique fallback points at a different entry than the ID. Include both
        // indices so conflict retention covers the id hit as well as the
        // fallback match (diagnostics only — neither becomes not_observed).
        if candidates.len() == 1 && candidates[0] != id_index {
            return IdentityResolution::Conflict(vec![id_index, candidates[0]]);
        }
        return IdentityResolution::Match(id_index);
    }

    match candidates {
        [] => IdentityResolution::NoMatch,
        [index] => IdentityResolution::Match(*index),
        _ => IdentityResolution::Conflict(candidates.to_vec()),
    }
}

fn entry_kind_label(entry_kind: RegistryMergeEntryKind) -> &'static str {
    match entry_kind {
        RegistryMergeEntryKind::Component => "component",
        RegistryMergeEntryKind::Token => "token",
    }
}

fn updated_change(entry_kind: RegistryMergeEntryKind, id: &str) -> RegistryMergeChange {
    RegistryMergeChange {
        entry_kind,
        id: id.to_owned(),
        kind: RegistryMergeChangeKind::Updated,
    }
}

fn discovered_changes(discovered: &RegistryDocument) -> Vec<RegistryMergeChange> {
    discovered
        .components
        .iter()
        .map(|component| RegistryMergeChange {
            entry_kind: RegistryMergeEntryKind::Component,
            id: component.id.clone(),
            kind: RegistryMergeChangeKind::Added,
        })
        .chain(discovered.tokens.iter().map(|token| RegistryMergeChange {
            entry_kind: RegistryMergeEntryKind::Token,
            id: token.id.clone(),
            kind: RegistryMergeChangeKind::Added,
        }))
        .collect()
}
