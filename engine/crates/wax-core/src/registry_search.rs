//! In-memory search and exact lookup over validated registry snapshots.

use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use wax_contract::{
    LanguageId, REGISTRY_LOOKUP_SCHEMA_VERSION, RegistryComponent, RegistryDetailResponse,
    RegistryDetails, RegistryEntryKind, RegistryLookupError, RegistryLookupErrorCode,
    RegistryMetadata, RegistryParameterTypeKind, RegistrySearchFilters, RegistrySearchResponse,
    RegistrySearchResult, RegistryToken,
};

use crate::registry_cache::RegistrySnapshot;

const DEFAULT_RESULT_LIMIT: u32 = 20;
const MAX_SUMMARY_CHARS: usize = 240;
const FUZZY_MATCH_THRESHOLD: f64 = 0.72;
const SCORE_EXACT: u16 = 0;
const SCORE_PREFIX: u16 = 20;
const SCORE_CONTAINS: u16 = 40;
const SCORE_FUZZY_BASE: u16 = 60;
const PRIORITY_NAME: u16 = 0;
const PRIORITY_ALIAS: u16 = 1;
const PRIORITY_SECONDARY: u16 = 2;
const PRIORITY_DESCRIPTIVE: u16 = 100;
const PRIORITY_DOCS: u16 = 120;

/// Filters and bounds applied to an in-memory registry search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistrySearchOptions {
    /// Restricts results to components or tokens.
    pub kind: Option<RegistryEntryKind>,
    /// Restricts results to snapshots for one language.
    pub language: Option<LanguageId>,
    /// Maximum results across every selected snapshot. Defaults to 20.
    pub limit: Option<u32>,
}

/// Searches validated registry snapshots without performing I/O or pack execution.
///
/// Results are ranked by match quality and then by stable snapshot and entry identity.
/// Entries matching only some words of a multi-word query rank below every entry matching
/// the whole query, ordered by how many words they match. One-character words are ignored.
/// Separator-only or punctuation-only queries normalize to an empty identifier and succeed
/// with an empty result set.
///
/// # Errors
///
/// Returns [`RegistryLookupErrorCode::InvalidArgument`] when `query` is empty (after trim)
/// or the requested limit is zero.
pub fn search_registry_entries(
    snapshots: &[RegistrySnapshot],
    query: &str,
    options: &RegistrySearchOptions,
) -> Result<RegistrySearchResponse, RegistryLookupError> {
    if query.trim().is_empty() {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidArgument,
            "registry search query must not be empty",
        ));
    }

    let limit = options.limit.unwrap_or(DEFAULT_RESULT_LIMIT);
    validate_result_limit(Some(limit))?;

    let search_query = SearchQuery::new(query);
    let mut selected_snapshots = snapshots
        .iter()
        .filter(|snapshot| {
            options
                .language
                .as_ref()
                .is_none_or(|language| snapshot.reference.language == *language)
        })
        .collect::<Vec<_>>();
    selected_snapshots.sort_by(|left, right| snapshot_key(left).cmp(&snapshot_key(right)));

    let results = if search_query.whole.compact.is_empty() {
        Vec::new()
    } else {
        let mut matches = Vec::new();
        for snapshot in &selected_snapshots {
            if options.kind != Some(RegistryEntryKind::Token) {
                for component in &snapshot.document.components {
                    if let Some(rank) = component_rank(component, &search_query) {
                        matches.push(RankedResult {
                            rank,
                            result: component_result(snapshot, component),
                        });
                    }
                }
            }
            if options.kind != Some(RegistryEntryKind::Component) {
                for token in &snapshot.document.tokens {
                    if let Some(rank) = token_rank(token, &search_query) {
                        matches.push(RankedResult {
                            rank,
                            result: token_result(snapshot, token),
                        });
                    }
                }
            }
        }

        matches.sort_by(|left, right| {
            left.rank
                .cmp(&right.rank)
                .then_with(|| result_key(&left.result).cmp(&result_key(&right.result)))
        });
        matches
            .into_iter()
            .take(limit as usize)
            .map(|ranked| ranked.result)
            .collect()
    };

    Ok(RegistrySearchResponse {
        schema_version: REGISTRY_LOOKUP_SCHEMA_VERSION,
        query: query.to_owned(),
        filters: RegistrySearchFilters {
            kind: options.kind,
            language: options.language.clone(),
            limit,
            extra: Map::new(),
        },
        snapshots: selected_snapshots
            .into_iter()
            .map(|snapshot| snapshot.reference.clone())
            .collect(),
        results,
        diagnostics: Vec::new(),
        extra: Map::new(),
    })
}

/// Counts of entries and token categories across selected snapshots.
#[derive(Debug, Default)]
pub struct RegistryInventory {
    /// Total component entries.
    pub components: usize,
    /// Total token entries.
    pub tokens: usize,
    /// Token counts by registry category name.
    pub token_categories: BTreeMap<&'static str, usize>,
}

/// Summarizes the supplied snapshots before applying entry filters.
pub fn registry_inventory(snapshots: &[RegistrySnapshot]) -> RegistryInventory {
    let mut inventory = RegistryInventory::default();
    for snapshot in snapshots {
        inventory.components += snapshot.document.components.len();
        inventory.tokens += snapshot.document.tokens.len();
        for token in &snapshot.document.tokens {
            *inventory
                .token_categories
                .entry(token_category_name(token))
                .or_default() += 1;
        }
    }
    inventory
}

/// Lists entries from the supplied snapshots in id order, optionally restricted by kind.
///
/// A category restricts the listing to tokens with that exact registry category name.
/// An omitted limit returns every matching entry.
///
/// # Errors
///
/// Returns [`RegistryLookupErrorCode::InvalidArgument`] when the limit is zero.
pub fn list_registry_entries(
    snapshots: &[RegistrySnapshot],
    kind: Option<RegistryEntryKind>,
    category: Option<&str>,
    limit: Option<u32>,
) -> Result<Vec<RegistrySearchResult>, RegistryLookupError> {
    validate_result_limit(limit)?;
    let mut results = Vec::new();
    for snapshot in snapshots {
        if category.is_none() && kind != Some(RegistryEntryKind::Token) {
            results.extend(
                snapshot
                    .document
                    .components
                    .iter()
                    .map(|entry| component_result(snapshot, entry)),
            );
        }
        if kind != Some(RegistryEntryKind::Component) {
            results.extend(
                snapshot
                    .document
                    .tokens
                    .iter()
                    .filter(|entry| {
                        category.is_none_or(|category| token_category_name(entry) == category)
                    })
                    .map(|entry| token_result(snapshot, entry)),
            );
        }
    }
    results.sort_by(|left, right| {
        left.id
            .cmp(&right.id)
            .then_with(|| result_key(left).cmp(&result_key(right)))
    });
    if let Some(limit) = limit {
        results.truncate(limit as usize);
    }
    Ok(results)
}

fn validate_result_limit(limit: Option<u32>) -> Result<(), RegistryLookupError> {
    if limit == Some(0) {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidArgument,
            "registry search limit must be positive",
        ));
    }
    Ok(())
}

/// Retrieves one complete registry entry by its exact kind and id.
///
/// # Errors
///
/// Returns [`RegistryLookupErrorCode::EntryNotFound`] when no entry has the exact
/// id, [`RegistryLookupErrorCode::AmbiguousEntry`] when multiple snapshots do,
/// or [`RegistryLookupErrorCode::InvalidRegistry`] if serialization fails.
pub fn lookup_registry_entry(
    snapshots: &[RegistrySnapshot],
    kind: RegistryEntryKind,
    id: &str,
) -> Result<RegistryDetailResponse, RegistryLookupError> {
    select_registry_entry(snapshots.iter(), kind, id)?.to_detail()
}

/// An exact entry and the snapshot it was selected from.
#[derive(Debug)]
pub struct RegistryEntryMatch<'a> {
    snapshot: &'a RegistrySnapshot,
    entry: EntryRef<'a>,
}

impl<'a> RegistryEntryMatch<'a> {
    /// Returns the snapshot containing this entry.
    pub fn snapshot(&self) -> &'a RegistrySnapshot {
        self.snapshot
    }

    /// Returns the typed component, if this match is a component.
    pub fn component(&self) -> Option<&'a RegistryComponent> {
        match self.entry {
            EntryRef::Component(component) => Some(component),
            EntryRef::Token(_) => None,
        }
    }

    /// Serializes the complete entry, including extensions, for a detail response.
    ///
    /// # Errors
    ///
    /// Returns [`RegistryLookupErrorCode::InvalidRegistry`] if serialization fails.
    pub fn to_detail(&self) -> Result<RegistryDetailResponse, RegistryLookupError> {
        let (kind, entry) = match self.entry {
            EntryRef::Component(component) => {
                (RegistryEntryKind::Component, serialize_entry(component)?)
            }
            EntryRef::Token(token) => (RegistryEntryKind::Token, serialize_entry(token)?),
        };
        Ok(RegistryDetailResponse {
            schema_version: REGISTRY_LOOKUP_SCHEMA_VERSION,
            snapshot: self.snapshot.reference.clone(),
            kind,
            entry,
            extra: Map::new(),
        })
    }
}

/// Selects one exact entry from borrowed snapshots without performing I/O.
///
/// # Errors
///
/// Returns [`RegistryLookupErrorCode::EntryNotFound`] when there is no exact
/// match, or [`RegistryLookupErrorCode::AmbiguousEntry`] when there are multiple.
pub fn select_registry_entry<'a>(
    snapshots: impl IntoIterator<Item = &'a RegistrySnapshot>,
    kind: RegistryEntryKind,
    id: &str,
) -> Result<RegistryEntryMatch<'a>, RegistryLookupError> {
    let mut matches = snapshots
        .into_iter()
        .flat_map(|snapshot| exact_matches(snapshot, kind, id));

    let entry = matches.next().ok_or_else(|| {
        RegistryLookupError::new(
            RegistryLookupErrorCode::EntryNotFound,
            format!("no {kind:?} registry entry has exact id `{id}`"),
        )
    })?;
    if matches.next().is_some() {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::AmbiguousEntry,
            format!("multiple {kind:?} registry entries have exact id `{id}`"),
        ));
    }
    Ok(entry)
}

#[derive(Debug)]
struct RankedResult {
    rank: MatchRank,
    result: RegistrySearchResult,
}

/// Match quality, best first. Variant order keeps partial matches below whole-query matches.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MatchRank {
    WholeQuery(u16),
    /// `unmatched` precedes `priority` so matching more words beats matching better fields.
    Words {
        unmatched: usize,
        priority: usize,
    },
}

#[derive(Debug)]
enum EntryRef<'a> {
    Component(&'a RegistryComponent),
    Token(&'a RegistryToken),
}

fn exact_matches<'a>(
    snapshot: &'a RegistrySnapshot,
    kind: RegistryEntryKind,
    id: &str,
) -> impl Iterator<Item = RegistryEntryMatch<'a>> {
    let (components, tokens): (&[_], &[_]) = match kind {
        RegistryEntryKind::Component => (&snapshot.document.components, &[]),
        RegistryEntryKind::Token => (&[], &snapshot.document.tokens),
    };
    components
        .iter()
        .filter(move |entry| entry.id == id)
        .map(EntryRef::Component)
        .chain(
            tokens
                .iter()
                .filter(move |entry| entry.id == id)
                .map(EntryRef::Token),
        )
        .map(move |entry| RegistryEntryMatch { snapshot, entry })
}

fn serialize_entry(entry: &impl Serialize) -> Result<Value, RegistryLookupError> {
    serde_json::to_value(entry).map_err(|error| {
        RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidRegistry,
            format!("failed to serialize validated registry entry: {error}"),
        )
    })
}

fn component_rank(component: &RegistryComponent, query: &SearchQuery) -> Option<MatchRank> {
    let names = [component.id.as_str(), component.symbol.as_str()];
    let aliases = aliases_and_tags(&component.aliases, component.metadata.as_ref());
    let fields = with_priority(PRIORITY_NAME, names)
        .chain(with_priority(PRIORITY_ALIAS, aliases))
        .chain(with_priority(
            PRIORITY_SECONDARY,
            component.package.as_deref(),
        ))
        .chain(descriptive_fields(
            component.metadata.as_ref(),
            component.details.as_ref(),
            &component.extra,
        ));
    entry_rank(fields, query)
}

fn token_rank(token: &RegistryToken, query: &SearchQuery) -> Option<MatchRank> {
    let names = [token.id.as_str(), token.key.as_str()];
    let aliases = aliases_and_tags(&token.aliases, token.metadata.as_ref());
    let value_and_category = token
        .value
        .as_deref()
        .into_iter()
        .chain(std::iter::once(token_category_name(token)));
    let fields = with_priority(PRIORITY_NAME, names)
        .chain(with_priority(PRIORITY_ALIAS, aliases))
        .chain(with_priority(PRIORITY_SECONDARY, value_and_category))
        .chain(descriptive_fields(
            token.metadata.as_ref(),
            token.details.as_ref(),
            &token.extra,
        ));
    entry_rank(fields, query)
}

fn aliases_and_tags<'a>(
    aliases: &'a [String],
    metadata: Option<&'a RegistryMetadata>,
) -> impl Iterator<Item = &'a str> {
    aliases
        .iter()
        .map(String::as_str)
        .chain(metadata_tags(metadata).iter().map(String::as_str))
}

fn with_priority<'a>(
    priority: u16,
    fields: impl IntoIterator<Item = &'a str>,
) -> impl Iterator<Item = (u16, &'a str)> {
    fields.into_iter().map(move |field| (priority, field))
}

/// Yields descriptive and documentation text, best priority first.
fn descriptive_fields<'a>(
    metadata: Option<&'a RegistryMetadata>,
    details: Option<&'a RegistryDetails>,
    extra: &'a Map<String, Value>,
) -> impl Iterator<Item = (u16, &'a str)> {
    let parameters = details
        .into_iter()
        .flat_map(|details| details.signature.iter())
        .flat_map(|signature| signature.parameters.iter());
    let parameter_facts = parameters.clone().flat_map(|parameter| {
        std::iter::once(parameter.name.as_str())
            .chain(parameter.type_text.as_deref())
            .chain(parameter.package.as_deref())
            .chain(parameter.type_kind.map(parameter_type_kind_name))
            .chain(parameter.allowed_values.iter().map(String::as_str))
            .chain(parameter.default.as_deref())
    });
    let descriptive = metadata
        .and_then(|metadata| metadata.description.as_deref())
        .into_iter()
        .chain(extra.get("summary").and_then(Value::as_str))
        .chain(parameter_facts);
    let docs = details
        .and_then(|details| details.documentation.as_deref())
        .into_iter()
        .chain(parameters.filter_map(|parameter| parameter.description.as_deref()))
        .chain(details.into_iter().flat_map(|details| {
            details
                .best_practices
                .iter()
                .map(|best_practice| best_practice.description.as_str())
                .chain(
                    details
                        .attachments
                        .iter()
                        .map(|attachment| attachment.content.as_str()),
                )
        }));
    with_priority(PRIORITY_DESCRIPTIVE, descriptive).chain(with_priority(PRIORITY_DOCS, docs))
}

/// Ranks one entry, falling back to word matches when no field matches the whole query.
///
/// `fields` must yield the best priority first, so each word keeps its best field.
fn entry_rank<'a>(
    fields: impl Iterator<Item = (u16, &'a str)>,
    query: &SearchQuery,
) -> Option<MatchRank> {
    let mut whole_score: Option<u16> = None;
    let mut word_priorities: Vec<Option<u16>> = vec![None; query.words.len()];
    for (priority, text) in fields {
        let field = Normalized::new(text);
        if let Some(score) = match_score(&field, &query.whole) {
            let score = score + priority;
            whole_score = Some(whole_score.map_or(score, |best| best.min(score)));
        }
        if whole_score.is_some() {
            continue;
        }
        for (word, word_priority) in query.words.iter().zip(&mut word_priorities) {
            if word_priority.is_none() && has_matching_word(&field, word) {
                *word_priority = Some(priority);
            }
        }
    }
    if let Some(score) = whole_score {
        return Some(MatchRank::WholeQuery(score));
    }

    let unmatched = word_priorities
        .iter()
        .filter(|priority| priority.is_none())
        .count();
    (unmatched < word_priorities.len()).then(|| MatchRank::Words {
        unmatched,
        priority: word_priorities.into_iter().flatten().map(usize::from).sum(),
    })
}

fn has_matching_word(field: &Normalized, query_word: &str) -> bool {
    field.spaced.split(' ').any(|field_word| {
        field_word.starts_with(query_word)
            || normalized_levenshtein(field_word, query_word) >= FUZZY_MATCH_THRESHOLD
    })
}

fn match_score(field: &Normalized, query: &Normalized) -> Option<u16> {
    if field.compact.is_empty() {
        return None;
    }
    if field.spaced == query.spaced || field.compact == query.compact {
        return Some(SCORE_EXACT);
    }
    if field.spaced.starts_with(&query.spaced) || field.compact.starts_with(&query.compact) {
        return Some(SCORE_PREFIX);
    }
    if field.spaced.contains(&query.spaced) || field.compact.contains(&query.compact) {
        return Some(SCORE_CONTAINS);
    }
    let similarity = normalized_levenshtein(&field.compact, &query.compact);
    (similarity >= FUZZY_MATCH_THRESHOLD)
        .then(|| SCORE_FUZZY_BASE + ((1.0 - similarity) * 100.0).round() as u16)
}

fn component_result(
    snapshot: &RegistrySnapshot,
    component: &RegistryComponent,
) -> RegistrySearchResult {
    search_result(
        snapshot,
        RegistryEntryKind::Component,
        SearchResultIdentity {
            id: &component.id,
            label: &component.symbol,
            aliases: &component.aliases,
            tags: metadata_tags(component.metadata.as_ref()),
        },
        component.metadata.as_ref(),
        component.details.as_ref(),
        &component.extra,
    )
}

fn token_result(snapshot: &RegistrySnapshot, token: &RegistryToken) -> RegistrySearchResult {
    search_result(
        snapshot,
        RegistryEntryKind::Token,
        SearchResultIdentity {
            id: &token.id,
            label: &token.key,
            aliases: &token.aliases,
            tags: metadata_tags(token.metadata.as_ref()),
        },
        token.metadata.as_ref(),
        token.details.as_ref(),
        &token.extra,
    )
}

fn metadata_tags(metadata: Option<&RegistryMetadata>) -> &[String] {
    metadata.map_or(&[], |metadata| metadata.tags.as_slice())
}

struct SearchResultIdentity<'a> {
    id: &'a str,
    label: &'a str,
    aliases: &'a [String],
    tags: &'a [String],
}

fn search_result(
    snapshot: &RegistrySnapshot,
    kind: RegistryEntryKind,
    identity: SearchResultIdentity<'_>,
    metadata: Option<&RegistryMetadata>,
    details: Option<&RegistryDetails>,
    extra: &Map<String, Value>,
) -> RegistrySearchResult {
    RegistrySearchResult {
        snapshot: snapshot.reference.clone(),
        kind,
        id: identity.id.to_owned(),
        label: identity.label.to_owned(),
        summary: entry_summary(metadata, details, extra),
        aliases: identity.aliases.to_vec(),
        tags: identity.tags.to_vec(),
        extraction_status: details.map(|details| details.status),
        extra: Map::new(),
    }
}

fn entry_summary(
    metadata: Option<&RegistryMetadata>,
    details: Option<&RegistryDetails>,
    extra: &Map<String, Value>,
) -> String {
    let text = extra
        .get("summary")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| metadata.and_then(|metadata| metadata.description.clone()))
        .or_else(|| details.and_then(|details| details.documentation.clone()))
        .unwrap_or_default();
    text.chars().take(MAX_SUMMARY_CHARS).collect()
}

fn parameter_type_kind_name(kind: RegistryParameterTypeKind) -> &'static str {
    match kind {
        RegistryParameterTypeKind::Boolean => "boolean",
        RegistryParameterTypeKind::String => "string",
        RegistryParameterTypeKind::Number => "number",
        RegistryParameterTypeKind::Enum => "enum",
        RegistryParameterTypeKind::Function => "function",
        RegistryParameterTypeKind::Collection => "collection",
        RegistryParameterTypeKind::Object => "object",
    }
}

fn token_category_name(token: &RegistryToken) -> &'static str {
    use wax_contract::TokenCategory;

    match token.category {
        TokenCategory::Color => "color",
        TokenCategory::Spacing => "spacing",
        TokenCategory::Typography => "typography",
        TokenCategory::Radius => "radius",
        TokenCategory::Elevation => "elevation",
        TokenCategory::AspectRatio => "aspect_ratio",
        TokenCategory::Unknown => "unknown",
    }
}

fn snapshot_key(snapshot: &RegistrySnapshot) -> (&str, &str, &str) {
    (
        &snapshot.reference.source,
        snapshot.reference.language.as_str(),
        &snapshot.reference.digest,
    )
}

fn result_key(result: &RegistrySearchResult) -> (&str, &str, RegistryEntryKind, &str) {
    (
        &result.snapshot.source,
        result.snapshot.language.as_str(),
        result.kind,
        &result.id,
    )
}

fn normalized_levenshtein(left: &str, right: &str) -> f64 {
    if left.is_empty() && right.is_empty() {
        return 1.0;
    }
    let left_len = left.chars().count();
    let right_len = right.chars().count();
    let max_len = left_len.max(right_len);
    if max_len == 0 {
        return 1.0;
    }
    1.0 - (levenshtein(left, right) as f64 / max_len as f64)
}

fn levenshtein(left: &str, right: &str) -> usize {
    let left_chars = left.chars().collect::<Vec<_>>();
    let right_chars = right.chars().collect::<Vec<_>>();
    let left_len = left_chars.len();
    let right_len = right_chars.len();
    if left_len == 0 {
        return right_len;
    }
    if right_len == 0 {
        return left_len;
    }

    let mut previous = (0..=right_len).collect::<Vec<_>>();
    let mut current = vec![0; right_len + 1];
    for (i, left_char) in left_chars.iter().enumerate() {
        current[0] = i + 1;
        for (j, right_char) in right_chars.iter().enumerate() {
            let substitution = usize::from(left_char != right_char);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right_len]
}

#[derive(Debug)]
struct SearchQuery {
    whole: Normalized,
    /// Words to match individually; empty for single-word queries.
    words: Vec<String>,
}

impl SearchQuery {
    fn new(input: &str) -> Self {
        let whole = Normalized::new(input);
        let words = if whole.spaced.contains(' ') {
            whole
                .spaced
                .split(' ')
                .filter(|word| word.chars().nth(1).is_some())
                .map(str::to_owned)
                .collect()
        } else {
            Vec::new()
        };
        Self { whole, words }
    }
}

#[derive(Debug)]
struct Normalized {
    spaced: String,
    compact: String,
}

impl Normalized {
    fn new(input: &str) -> Self {
        let characters = input.chars().collect::<Vec<_>>();
        let mut spaced = String::new();
        let mut previous_was_separator = true;

        for (index, character) in characters.iter().copied().enumerate() {
            if !character.is_alphanumeric() {
                if !spaced.is_empty() {
                    previous_was_separator = true;
                }
                continue;
            }

            let previous = index.checked_sub(1).and_then(|index| characters.get(index));
            let next = characters.get(index + 1);
            let identifier_boundary = character.is_uppercase()
                && (previous
                    .is_some_and(|previous| previous.is_lowercase() || previous.is_numeric())
                    || (previous.is_some_and(|previous| previous.is_uppercase())
                        && next.is_some_and(|next| next.is_lowercase())));
            if !spaced.is_empty() && (previous_was_separator || identifier_boundary) {
                spaced.push(' ');
            }
            spaced.extend(character.to_lowercase());
            previous_was_separator = false;
        }

        let compact = spaced
            .chars()
            .filter(|character| *character != ' ')
            .collect();
        Self { spaced, compact }
    }
}
