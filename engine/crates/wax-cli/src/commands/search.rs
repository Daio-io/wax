//! Registry search and exact entry detail commands.

use super::wax_home::resolve_wax_home;
use serde::Serialize;
use serde_json::Map;
use std::io::{self, Write};
use std::path::PathBuf;
use thiserror::Error;
use wax_contract::{
    LanguageId, RegistryDetailResponse, RegistryEntryKind, RegistryExtractionStatus,
    RegistryLookupError, RegistryLookupErrorCode, RegistrySearchResponse, RegistrySnapshotRef,
};
use wax_core::paths::{PathsError, WaxHome};
use wax_core::registry_lookup::{RegistryLookupOptions, resolve_lookup_snapshots};
use wax_core::registry_search::{
    RegistrySearchOptions, lookup_registry_entry, search_registry_entries,
};

use crate::cli::LookupStdoutFormat;

/// Shared options for search and detail lookup commands.
#[derive(Debug, Clone)]
pub struct LookupCommandOptions {
    /// Repository or standalone directory establishing lookup context.
    pub repo_root: PathBuf,
    /// Remembered id, app/publisher id, or explicit path/URL.
    pub design_system: Option<String>,
    /// Optional language filter.
    pub language: Option<LanguageId>,
    /// Optional Git tag or commit for an explicit Git selector.
    pub tag: Option<String>,
    /// Refuse source I/O and resolve only already cached bytes.
    pub offline: bool,
    /// Stdout format.
    pub format: LookupStdoutFormat,
    /// Wax home to use for global state and registry caches.
    pub wax_home: Option<WaxHome>,
}

/// Options for `wax search`.
#[derive(Debug, Clone)]
pub struct SearchCommandOptions {
    /// Shared lookup selection options.
    pub lookup: LookupCommandOptions,
    /// Fuzzy search queries. More than one requires `compact`.
    pub queries: Vec<String>,
    /// Optional entry-kind filter.
    pub kind: Option<RegistryEntryKind>,
    /// Maximum results across every selected snapshot.
    pub limit: u32,
    /// Whether to emit the terse agent-oriented shortlist.
    pub compact: bool,
    /// Whether compact output also prints each query's top result as detail.
    pub details: bool,
}

/// Options for `wax component` and `wax token`.
#[derive(Debug, Clone)]
pub struct DetailCommandOptions {
    /// Shared lookup selection options.
    pub lookup: LookupCommandOptions,
    /// Exact entry kind.
    pub kind: RegistryEntryKind,
    /// Exact entry id.
    pub id: String,
    /// Optional immutable snapshot digest from a prior search result.
    pub snapshot_digest: Option<String>,
    /// Whether to emit terse agent-oriented facts instead of the full entry.
    pub compact: bool,
}

/// Errors returned by search and detail CLI commands.
#[derive(Debug, Error)]
pub enum SearchCommandError {
    /// Registry lookup or search failed with a stable machine-readable code.
    #[error(transparent)]
    Lookup(#[from] RegistryLookupError),
    /// Global path resolution failed.
    #[error(transparent)]
    Paths(#[from] PathsError),
    /// Output writing failed.
    #[error("failed to write search command output: {source}")]
    Io {
        /// Underlying write error.
        #[source]
        source: io::Error,
    },
}

impl SearchCommandError {
    /// Returns a stable lookup error envelope when one can be emitted as JSON.
    #[must_use]
    pub fn to_lookup_error(&self) -> Option<RegistryLookupError> {
        match self {
            Self::Lookup(error) => Some(error.clone()),
            Self::Paths(error) => Some(paths_to_lookup_error(error)),
            Self::Io { .. } => None,
        }
    }
}

/// Runs `wax search`.
///
/// # Errors
///
/// Returns a typed lookup error for invalid arguments or selected-source failure.
/// An empty result set is success.
pub fn run_search(
    options: SearchCommandOptions,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    if options.queries.len() > 1 && !options.compact {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidArgument,
            "several queries require --compact; the text and JSON formats describe one query",
        )
        .into());
    }
    let snapshots = resolve_snapshots(&options.lookup, None)?;
    let search_options = RegistrySearchOptions {
        kind: options.kind,
        language: options.lookup.language.clone(),
        limit: Some(options.limit),
    };
    let several = options.queries.len() > 1;
    for query in &options.queries {
        let response = search_registry_entries(&snapshots, query, &search_options)?;
        if !options.compact {
            return write_search_output(options.lookup.format, &response, writer);
        }
        if several {
            writeln!(writer, "query={}", compact_field(query)).map_err(write_error)?;
        }
        write_search_compact(&response, writer)?;
        if options.details
            && let Some(top) = response.results.first()
        {
            write_top_result_detail(&snapshots, top, writer)?;
        }
    }
    Ok(())
}

/// Writes `detail<TAB><id>` and the compact detail body for a search result,
/// read from the same snapshot that produced the result so the handoff stays
/// snapshot-pinned without a separate `--snapshot` call.
fn write_top_result_detail(
    snapshots: &[wax_core::registry_cache::RegistrySnapshot],
    top: &wax_contract::RegistrySearchResult,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    let pinned = snapshots
        .iter()
        .filter(|snapshot| {
            snapshot.reference.digest == top.snapshot.digest
                && snapshot.reference.source == top.snapshot.source
                && snapshot.reference.language == top.snapshot.language
        })
        .cloned()
        .collect::<Vec<_>>();
    let detail = lookup_registry_entry(&pinned, top.kind, &top.id)?;
    let (siblings, more) = same_file_siblings(snapshots, &detail);
    writeln!(writer, "detail\t{}", compact_field(&top.id)).map_err(write_error)?;
    for line in compact_detail_body(&detail, &siblings, more) {
        writeln!(writer, "{line}").map_err(write_error)?;
    }
    Ok(())
}

/// Runs `wax component` or `wax token`.
///
/// # Errors
///
/// Returns a typed lookup error for absence, ambiguity, snapshot mismatch, or
/// selected-source failure.
pub fn run_detail(
    options: DetailCommandOptions,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    let snapshots = resolve_snapshots(&options.lookup, options.snapshot_digest.as_deref())?;
    let response = lookup_registry_entry(&snapshots, options.kind, &options.id)?;
    if options.compact {
        let (siblings, more) = same_file_siblings(&snapshots, &response);
        write_detail_compact(&response, &siblings, more, writer)
    } else {
        write_detail_output(options.lookup.format, &response, writer)
    }
}

/// Writes a typed lookup failure for `--format json`.
///
/// # Errors
///
/// Returns [`SearchCommandError::Io`] when stdout cannot be written.
pub fn write_lookup_error_json(
    error: &RegistryLookupError,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    write_json(error, writer)
}

fn resolve_snapshots(
    options: &LookupCommandOptions,
    snapshot_digest: Option<&str>,
) -> Result<Vec<wax_core::registry_cache::RegistrySnapshot>, SearchCommandError> {
    let state_path = resolve_wax_home(options.wax_home.as_ref())?.state_file();
    let base = RegistryLookupOptions {
        repo_root: options.repo_root.clone(),
        selector: options.design_system.clone(),
        language: options.language.clone(),
        tag: options.tag.clone(),
        snapshot: None,
        offline: options.offline,
        state_path: Some(state_path),
    };

    if options
        .design_system
        .as_deref()
        .is_some_and(|s| s.starts_with("public:"))
    {
        return Ok(wax_core::registry_lookup::resolve_public_lookup_snapshots(
            &base,
            snapshot_digest,
        )?);
    }

    let Some(digest) = snapshot_digest else {
        return Ok(resolve_lookup_snapshots(&base)?);
    };

    let current = resolve_lookup_snapshots(&base)?;
    let matching = current
        .iter()
        .filter(|snapshot| snapshot.reference.digest == digest)
        .cloned()
        .collect::<Vec<_>>();
    if !matching.is_empty() {
        return Ok(matching);
    }

    if current.is_empty() {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::SnapshotMismatch,
            format!("requested snapshot digest `{digest}` was not found in the selected sources"),
        )
        .into());
    }

    // Digest is absent from the refreshed selection. Probe each selected source
    // identity so multi-language / multi-source selections do not pin `current[0]`.
    // Prefer offline cache hits first (search-to-detail after refresh), then allow
    // online reproduction when the caller did not request `--offline`.
    let offline_modes: &[bool] = if base.offline {
        &[true]
    } else {
        &[true, false]
    };
    let mut last_error = None;
    for &offline in offline_modes {
        let mut recovered = Vec::new();
        for template in &current {
            if options
                .language
                .as_ref()
                .is_some_and(|language| language != &template.reference.language)
            {
                continue;
            }
            let expected = RegistrySnapshotRef {
                source: template.reference.source.clone(),
                language: template.reference.language.clone(),
                digest: digest.to_owned(),
                system_id: template.reference.system_id.clone(),
                // Historical blob reads do not require the current selection's commit.
                git_commit: None,
                extra: Map::new(),
            };
            match resolve_lookup_snapshots(&RegistryLookupOptions {
                snapshot: Some(expected),
                offline,
                ..base.clone()
            }) {
                Ok(snapshots) if snapshots.iter().all(snapshot_language_matches_document) => {
                    recovered.push(snapshots);
                }
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.code,
                        RegistryLookupErrorCode::SnapshotMismatch
                            | RegistryLookupErrorCode::LockedSnapshotUnavailable
                            | RegistryLookupErrorCode::OfflineCacheMiss
                    ) =>
                {
                    last_error = Some(error);
                }
                Err(error) => return Err(error.into()),
            }
        }
        match recovered.len() {
            1 => return Ok(recovered.remove(0)),
            0 => {}
            _ => {
                return Err(RegistryLookupError::new(
                    RegistryLookupErrorCode::SnapshotMismatch,
                    format!(
                        "requested snapshot digest `{digest}` matched multiple selected sources"
                    ),
                )
                .into());
            }
        }
    }

    Err(last_error
        .unwrap_or_else(|| {
            RegistryLookupError::new(
                RegistryLookupErrorCode::SnapshotMismatch,
                format!(
                    "requested snapshot digest `{digest}` was not found in the selected sources"
                ),
            )
        })
        .into())
}

fn snapshot_language_matches_document(
    snapshot: &wax_core::registry_cache::RegistrySnapshot,
) -> bool {
    match snapshot
        .document
        .extra
        .get("language")
        .and_then(|value| value.as_str())
    {
        Some(language) => language == snapshot.reference.language.as_str(),
        None => true,
    }
}

fn write_search_output(
    format: LookupStdoutFormat,
    response: &RegistrySearchResponse,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    match format {
        LookupStdoutFormat::Json => write_json(response, writer),
        LookupStdoutFormat::Text => write_search_text(response, writer),
    }
}

/// Writes `results=N`, then one `snapshot` line per run of results from the same
/// snapshot followed by `kind<TAB>id<TAB>label` lines, so snapshot identity is
/// printed once instead of on every result. `source=` is added to snapshot
/// lines only when the results come from more than one source.
fn write_search_compact(
    response: &RegistrySearchResponse,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    writeln!(writer, "results={}", response.results.len()).map_err(write_error)?;
    // Detail calls reuse the search's source selectors, so the source is only
    // needed to tell snapshots apart when results come from several sources.
    let multiple_sources = response
        .results
        .iter()
        .any(|result| result.snapshot.source != response.results[0].snapshot.source);
    let mut current: Option<(&str, &str, &str)> = None;
    for result in &response.results {
        let snapshot = (
            result.snapshot.source.as_str(),
            result.snapshot.language.as_str(),
            result.snapshot.digest.as_str(),
        );
        if current != Some(snapshot) {
            write!(
                writer,
                "snapshot\tlanguage={}\tdigest={}",
                snapshot.1, snapshot.2
            )
            .map_err(write_error)?;
            if multiple_sources {
                write!(writer, "\tsource={}", compact_field(snapshot.0)).map_err(write_error)?;
            }
            writeln!(writer).map_err(write_error)?;
            current = Some(snapshot);
        }
        writeln!(
            writer,
            "{}\t{}\t{}",
            entry_kind_label(result.kind),
            compact_field(&result.id),
            compact_field(&result.label),
        )
        .map_err(write_error)?;
    }
    Ok(())
}

/// Writes the facts an agent needs to use one entry: a `kind<TAB>id<TAB>label`
/// header, then one `name: value` line per present fact. Source evidence, the
/// raw signature text (when parameters exist), and snapshot identity are
/// omitted; `--format json` keeps the lossless entry.
fn write_detail_compact(
    response: &RegistryDetailResponse,
    siblings: &[serde_json::Value],
    more_siblings: usize,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    let entry = &response.entry;
    let label = entry_str(entry, "symbol")
        .or_else(|| entry_str(entry, "key"))
        .unwrap_or_default();
    writeln!(
        writer,
        "{}\t{}\t{}",
        entry_kind_label(response.kind),
        compact_field(entry_str(entry, "id").unwrap_or_default()),
        compact_field(label),
    )
    .map_err(write_error)?;
    for line in compact_detail_body(response, siblings, more_siblings) {
        writeln!(writer, "{line}").map_err(write_error)?;
    }
    Ok(())
}

/// The `name: value` fact lines of compact detail, without the header line.
fn compact_detail_body(
    response: &RegistryDetailResponse,
    siblings: &[serde_json::Value],
    more_siblings: usize,
) -> Vec<String> {
    let entry = &response.entry;
    let mut lines = Vec::new();
    if let Some(package) = entry_str(entry, "package") {
        lines.push(format!("package: {}", exact_fact(package)));
    }
    if let Some(value) = entry_str(entry, "value") {
        lines.push(format!("value: {}", code_fact(value)));
    }
    if let Some(category) = entry_str(entry, "category") {
        lines.push(format!("category: {}", exact_fact(category)));
    }
    for (key, name) in [("aliases", "aliases"), ("css_variants", "variants")] {
        let values = entry_str_list(entry.get(key));
        if !values.is_empty() {
            let rendered = values.into_iter().map(exact_fact).collect::<Vec<_>>();
            lines.push(format!("{name}: {}", rendered.join(", ")));
        }
    }
    if let Some(summary) = entry
        .get("metadata")
        .and_then(|metadata| metadata.get("description"))
        .and_then(serde_json::Value::as_str)
    {
        lines.push(format!("summary: {}", prose_line(summary)));
    }
    if let Some(details) = entry.get("details").filter(|value| value.is_object()) {
        compact_detail_lines(details, &mut lines);
    }
    for sibling in siblings {
        lines.push(compact_sibling(sibling));
    }
    if more_siblings > 0 {
        lines.push(format!(
            "sibling +{more_siblings} more (search to list them)"
        ));
    }
    lines
}

fn compact_detail_lines(details: &serde_json::Value, lines: &mut Vec<String>) {
    if let Some(status) = entry_str(details, "status").filter(|status| *status != "complete") {
        lines.push(format!("status: {status}"));
    }
    if let Some(documentation) = entry_str(details, "documentation") {
        lines.push(format!("doc: {}", prose_line(documentation)));
    }
    if let Some(deprecation) = deprecation_text(details) {
        lines.push(format!("deprecated: {deprecation}"));
    }
    let signature = details.get("signature");
    let parameters = signature
        .and_then(|value| value.get("parameters"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if parameters.is_empty()
        && let Some(type_text) = signature.and_then(|value| entry_str(value, "type_text"))
    {
        lines.push(format!("signature: {}", code_fact(type_text)));
    }
    for parameter in parameters {
        lines.push(compact_parameter(parameter));
    }
    for practice in details
        .get("best_practices")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        if let Some(description) = entry_str(practice, "description") {
            lines.push(format!("practice: {}", prose_line(description)));
        }
    }
    for gap in details
        .get("field_gaps")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        lines.push(format!(
            "gap: {}: {}",
            entry_str(gap, "field").unwrap_or_default(),
            prose_line(entry_str(gap, "reason").unwrap_or_default()),
        ));
    }
    let attachments = details
        .get("attachments")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    if attachments > 0 {
        lines.push(format!("attachments: {attachments} (use --format json)"));
    }
}

/// `message; replaced by id; since version` from a details `deprecation` object.
fn deprecation_text(details: &serde_json::Value) -> Option<String> {
    let deprecation = details
        .get("deprecation")
        .filter(|value| value.is_object())?;
    let mut parts =
        vec![entry_str(deprecation, "message").map_or_else(|| "yes".to_owned(), prose_line)];
    if let Some(replaced_by) = entry_str(deprecation, "replaced_by") {
        parts.push(format!("replaced by {}", exact_fact(replaced_by)));
    }
    if let Some(since) = entry_str(deprecation, "since") {
        parts.push(format!("since {}", exact_fact(since)));
    }
    Some(parts.join("; "))
}

/// Components declared in the same source file as a component entry, such as
/// `CardHeader` next to `Card`. Matching on the file rather than the package
/// keeps single-package libraries from listing every export. Returns at most
/// `MAX_SIBLINGS` siblings and the count left out.
fn same_file_siblings(
    snapshots: &[wax_core::registry_cache::RegistrySnapshot],
    response: &RegistryDetailResponse,
) -> (Vec<serde_json::Value>, usize) {
    const MAX_SIBLINGS: usize = 12;
    let source_path = |value: &serde_json::Value| {
        value
            .get("details")
            .and_then(|details| details.get("source_evidence"))
            .and_then(|evidence| entry_str(evidence, "path"))
            .map(str::to_owned)
    };
    if response.kind != RegistryEntryKind::Component {
        return (Vec::new(), 0);
    }
    let (Some(path), Some(id)) = (
        source_path(&response.entry),
        entry_str(&response.entry, "id"),
    ) else {
        return (Vec::new(), 0);
    };
    let package = entry_str(&response.entry, "package");
    let Some(snapshot) = snapshots.iter().find(|snapshot| {
        snapshot.reference.digest == response.snapshot.digest
            && snapshot.reference.language == response.snapshot.language
            && snapshot.reference.source == response.snapshot.source
    }) else {
        return (Vec::new(), 0);
    };
    let mut siblings = snapshot
        .document
        .components
        .iter()
        .filter(|component| component.id != id && component.package.as_deref() == package)
        .filter_map(|component| serde_json::to_value(component).ok())
        .filter(|value| source_path(value).as_deref() == Some(path.as_str()))
        .collect::<Vec<_>>();
    siblings.sort_by(|left, right| entry_str(left, "id").cmp(&entry_str(right, "id")));
    let more = siblings.len().saturating_sub(MAX_SIBLINGS);
    siblings.truncate(MAX_SIBLINGS);
    (siblings, more)
}

/// `sibling id Symbol: param; param`, with ` [deprecated: ...]` when the
/// registry records a deprecation and ` [status]` when extraction was not
/// complete. Fetch the sibling for its full facts.
fn compact_sibling(sibling: &serde_json::Value) -> String {
    let mut line = format!(
        "sibling {} {}",
        compact_field(entry_str(sibling, "id").unwrap_or_default()),
        compact_field(entry_str(sibling, "symbol").unwrap_or_default()),
    );
    let details = sibling.get("details");
    let parameters = details
        .and_then(|details| details.get("signature"))
        .and_then(|signature| signature.get("parameters"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if !parameters.is_empty() {
        let rendered = parameters
            .iter()
            .map(|parameter| {
                compact_parameter(parameter)
                    .trim_start_matches("param ")
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("; ");
        line.push_str(&format!(": {rendered}"));
    }
    if let Some(deprecation) = details.and_then(deprecation_text) {
        line.push_str(&format!(" [deprecated: {deprecation}]"));
    }
    if let Some(status) = details
        .and_then(|details| entry_str(details, "status"))
        .filter(|status| *status != "complete")
    {
        line.push_str(&format!(" [{status}]"));
    }
    line
}

/// `param name?: Type(a|b) = default (from package) - description`, with `?`
/// only when the registry records the parameter as optional.
fn compact_parameter(parameter: &serde_json::Value) -> String {
    let name = entry_str(parameter, "name").unwrap_or_default();
    let optional = parameter
        .get("required")
        .and_then(serde_json::Value::as_bool)
        == Some(false);
    let allowed = entry_str_list(parameter.get("allowed_values"))
        .into_iter()
        .map(exact_fact)
        .collect::<Vec<_>>();
    let type_kind = entry_str(parameter, "type_kind");
    let type_text = entry_str(parameter, "type_text").map(code_fact);
    // `type_text` is authoritative. Allowed values are appended unless the type
    // text already spells out the union.
    let rendered_type = match (type_text, allowed.is_empty()) {
        (Some(text), true) => Some(text),
        (Some(text), false) if text.contains('|') => Some(text),
        (Some(text), false) => Some(format!("{text}({})", allowed.join("|"))),
        (None, false) => Some(format!(
            "{}({})",
            type_kind.unwrap_or("values"),
            allowed.join("|")
        )),
        (None, true) => type_kind.map(str::to_owned),
    };
    let mut line = format!("param {name}{}", if optional { "?" } else { "" });
    if let Some(rendered_type) = rendered_type {
        line.push_str(&format!(": {rendered_type}"));
    }
    if let Some(default) = entry_str(parameter, "default") {
        line.push_str(&format!(" = {}", code_fact(default)));
    }
    if let Some(package) = entry_str(parameter, "package") {
        line.push_str(&format!(" (from {})", exact_fact(package)));
    }
    if let Some(description) = entry_str(parameter, "description") {
        line.push_str(&format!(" - {}", prose_line(description)));
    }
    line
}

fn entry_str<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(serde_json::Value::as_str)
}

fn entry_str_list(value: Option<&serde_json::Value>) -> Vec<&str> {
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| items.iter().filter_map(serde_json::Value::as_str).collect())
        .unwrap_or_default()
}

/// Shown instead of a source-facing fact that cannot be printed on one line
/// without changing it.
const MULTILINE_FACT: &str = "<multi-line literal: use --format json>";

/// Collapses whitespace in prose (documentation, summaries, guidance, reasons),
/// where line breaks and runs of spaces are formatting only.
fn prose_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Renders source code facts (types, default expressions, token values).
/// ASCII whitespace outside quoted literals is formatting and collapses to one
/// space. Literal contents are kept exactly, including non-breaking spaces and
/// repeated spaces; a literal that contains a line break or tab cannot be shown
/// on one line, so the whole fact is replaced with [`MULTILINE_FACT`].
fn code_fact(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut quote: Option<char> = None;
    let mut pending_space = false;
    let mut chars = value.chars();
    while let Some(character) = chars.next() {
        if let Some(open) = quote {
            if matches!(character, '\n' | '\r' | '\t') {
                return MULTILINE_FACT.to_owned();
            }
            out.push(character);
            if character == '\\' {
                match chars.next() {
                    Some('\n' | '\r' | '\t') => return MULTILINE_FACT.to_owned(),
                    Some(escaped) => out.push(escaped),
                    None => {}
                }
            } else if character == open {
                quote = None;
            }
        } else if matches!(character, ' ' | '\n' | '\r' | '\t') {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(character);
            if matches!(character, '"' | '\'' | '`') {
                quote = Some(character);
            }
        }
    }
    out
}

/// Renders identifiers and values that are not code (packages, allowed values,
/// aliases) exactly, or [`MULTILINE_FACT`] when they contain a line break or tab.
fn exact_fact(value: &str) -> String {
    if value.contains(['\n', '\r', '\t']) {
        MULTILINE_FACT.to_owned()
    } else {
        value.to_owned()
    }
}

fn compact_field(value: &str) -> String {
    value
        .chars()
        .map(|character| match character {
            '\r' | '\n' | '\t' => ' ',
            other => other,
        })
        .collect()
}

fn write_detail_output(
    format: LookupStdoutFormat,
    response: &RegistryDetailResponse,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    match format {
        LookupStdoutFormat::Json => write_json(response, writer),
        LookupStdoutFormat::Text => write_detail_text(response, writer),
    }
}

fn write_json(value: &impl Serialize, writer: &mut impl Write) -> Result<(), SearchCommandError> {
    serde_json::to_writer(&mut *writer, value).map_err(|source| SearchCommandError::Io {
        source: io::Error::new(io::ErrorKind::InvalidData, source),
    })?;
    writeln!(writer).map_err(|source| SearchCommandError::Io { source })?;
    Ok(())
}

fn write_search_text(
    response: &RegistrySearchResponse,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    writeln!(writer, "query: {}", response.query).map_err(write_error)?;
    writeln!(writer, "results: {}", response.results.len()).map_err(write_error)?;
    if let Some(kind) = response.filters.kind {
        writeln!(writer, "kind: {}", entry_kind_label(kind)).map_err(write_error)?;
    }
    if let Some(language) = &response.filters.language {
        writeln!(writer, "language: {}", language.as_str()).map_err(write_error)?;
    }
    writeln!(writer, "limit: {}", response.filters.limit).map_err(write_error)?;
    writeln!(writer).map_err(write_error)?;

    if response.results.is_empty() {
        writeln!(writer, "No matching registry entries.").map_err(write_error)?;
        return Ok(());
    }

    for result in &response.results {
        writeln!(
            writer,
            "{:<9}  {}  {}",
            entry_kind_label(result.kind),
            result.id,
            result.label
        )
        .map_err(write_error)?;
        if !result.summary.is_empty() {
            writeln!(writer, "  summary: {}", result.summary).map_err(write_error)?;
        }
        if !result.aliases.is_empty() {
            writeln!(writer, "  aliases: {}", result.aliases.join(", ")).map_err(write_error)?;
        }
        if !result.tags.is_empty() {
            writeln!(writer, "  tags: {}", result.tags.join(", ")).map_err(write_error)?;
        }
        if let Some(status) = result.extraction_status {
            writeln!(writer, "  extraction: {}", extraction_status_label(status))
                .map_err(write_error)?;
        }
        write_snapshot_lines(writer, &result.snapshot, "  ")?;
        writeln!(writer).map_err(write_error)?;
    }
    Ok(())
}

fn write_detail_text(
    response: &RegistryDetailResponse,
    writer: &mut impl Write,
) -> Result<(), SearchCommandError> {
    // Detail responses keep a lossless JSON entry object so unknown fields survive
    // round-trips; text rendering therefore reads presentation keys from that map.
    writeln!(writer, "kind: {}", entry_kind_label(response.kind)).map_err(write_error)?;
    write_optional_entry_str(writer, &response.entry, "id")?;
    write_snapshot_lines(writer, &response.snapshot, "")?;
    writeln!(writer).map_err(write_error)?;

    for key in ["symbol", "key", "package", "value", "category"] {
        write_optional_entry_str(writer, &response.entry, key)?;
    }
    if let Some(aliases) = response
        .entry
        .get("aliases")
        .and_then(|value| value.as_array())
        && !aliases.is_empty()
    {
        let rendered = aliases
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(writer, "aliases: {rendered}").map_err(write_error)?;
    }

    write_pretty_entry_section(writer, &response.entry, "metadata")?;
    write_pretty_entry_section(writer, &response.entry, "details")?;

    writeln!(writer, "\nentry:").map_err(write_error)?;
    writeln!(
        writer,
        "{}",
        serde_json::to_string_pretty(&response.entry).map_err(|source| SearchCommandError::Io {
            source: io::Error::new(io::ErrorKind::InvalidData, source),
        })?
    )
    .map_err(write_error)?;
    Ok(())
}

fn write_optional_entry_str(
    writer: &mut impl Write,
    entry: &serde_json::Value,
    key: &str,
) -> Result<(), SearchCommandError> {
    if let Some(value) = entry.get(key).and_then(serde_json::Value::as_str) {
        writeln!(writer, "{key}: {value}").map_err(write_error)?;
    }
    Ok(())
}

fn write_pretty_entry_section(
    writer: &mut impl Write,
    entry: &serde_json::Value,
    key: &str,
) -> Result<(), SearchCommandError> {
    writeln!(writer, "\n{key}:").map_err(write_error)?;
    match entry.get(key) {
        Some(value) if !value.is_null() => {
            writeln!(
                writer,
                "{}",
                serde_json::to_string_pretty(value).map_err(|source| SearchCommandError::Io {
                    source: io::Error::new(io::ErrorKind::InvalidData, source),
                })?
            )
            .map_err(write_error)?;
        }
        _ => {
            writeln!(writer, "  <missing>").map_err(write_error)?;
        }
    }
    Ok(())
}

fn write_snapshot_lines(
    writer: &mut impl Write,
    snapshot: &RegistrySnapshotRef,
    indent: &str,
) -> Result<(), SearchCommandError> {
    writeln!(
        writer,
        "{indent}source: {}  language: {}  digest: {}",
        snapshot.source,
        snapshot.language.as_str(),
        snapshot.digest
    )
    .map_err(write_error)?;
    if let Some(system_id) = &snapshot.system_id {
        writeln!(writer, "{indent}system: {system_id}").map_err(write_error)?;
    }
    if let Some(commit) = &snapshot.git_commit {
        writeln!(writer, "{indent}git_commit: {commit}").map_err(write_error)?;
    }
    Ok(())
}

fn entry_kind_label(kind: RegistryEntryKind) -> &'static str {
    match kind {
        RegistryEntryKind::Component => "component",
        RegistryEntryKind::Token => "token",
    }
}

fn extraction_status_label(status: RegistryExtractionStatus) -> &'static str {
    match status {
        RegistryExtractionStatus::Complete => "complete",
        RegistryExtractionStatus::Partial => "partial",
        RegistryExtractionStatus::Unavailable => "unavailable",
        RegistryExtractionStatus::Stale => "stale",
        RegistryExtractionStatus::NotObserved => "not_observed",
    }
}

fn write_error(source: io::Error) -> SearchCommandError {
    SearchCommandError::Io { source }
}

fn paths_to_lookup_error(error: &PathsError) -> RegistryLookupError {
    RegistryLookupError::new(RegistryLookupErrorCode::InvalidArgument, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(source: &str, digest: &str, id: &str) -> serde_json::Value {
        serde_json::json!({
            "snapshot": { "source": source, "language": "react", "digest": digest },
            "kind": "component",
            "id": id,
            "label": id,
            "summary": ""
        })
    }

    #[test]
    fn code_fact_keeps_literal_contents_and_collapses_formatting() {
        assert_eq!(code_fact("\"A  B\""), "\"A  B\"");
        assert_eq!(code_fact("\"a\u{a0}b\" | 'c  d'"), "\"a\u{a0}b\" | 'c  d'");
        assert_eq!(
            code_fact("Array<{\n  message?: string\n}>"),
            "Array<{ message?: string }>"
        );
        assert_eq!(code_fact("  \"x\\\"  y\"  "), "\"x\\\"  y\"");
        assert_eq!(code_fact("`line\nbreak`"), MULTILINE_FACT);
        assert_eq!(code_fact("\"tab\there\""), MULTILINE_FACT);
        assert_eq!(code_fact("oklch(0.205   0 0)"), "oklch(0.205 0 0)");
    }

    #[test]
    fn exact_fact_keeps_values_unchanged() {
        assert_eq!(exact_fact("icon  sm"), "icon  sm");
        assert_eq!(exact_fact("two\nlines"), MULTILINE_FACT);
    }

    #[test]
    fn compact_search_names_sources_only_when_results_span_several() {
        let response: RegistrySearchResponse = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "query": "button",
            "filters": { "limit": 20 },
            "snapshots": [],
            "results": [
                result("file:a.json", "aaa", "a.button"),
                result("file:a.json", "aaa", "a.icon-button"),
                result("file:b.json", "bbb", "b.button")
            ]
        }))
        .unwrap();
        let mut out = Vec::new();
        write_search_compact(&response, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            concat!(
                "results=3\n",
                "snapshot\tlanguage=react\tdigest=aaa\tsource=file:a.json\n",
                "component\ta.button\ta.button\n",
                "component\ta.icon-button\ta.icon-button\n",
                "snapshot\tlanguage=react\tdigest=bbb\tsource=file:b.json\n",
                "component\tb.button\tb.button\n",
            )
        );
    }
}
