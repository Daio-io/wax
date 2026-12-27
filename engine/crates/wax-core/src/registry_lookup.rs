//! Registry snapshot selection across app, publisher, remembered, and explicit sources.

use std::path::{Path, PathBuf};

use serde_json::Map;
use wax_contract::{LanguageId, RegistryLookupError, RegistryLookupErrorCode, RegistrySnapshotRef};

use crate::config::lockfile::{LockedRegistry, load_lockfile};
use crate::config::repo_files::discover_repo_files;
use crate::config::waxrc::{LanguageEntry, LanguageRegistrySource, load_waxrc};
use crate::global_state::load_global_state;
use crate::paths::WaxHome;
use crate::registry_cache::{
    RegistryCache, RegistryCacheError, RegistryDigestLookup, RegistryReadPolicy, RegistrySnapshot,
    RegistrySourceSpec,
};
use crate::registry_memory::{resolve_remembered_registry, show_remembered_design_system};

/// Inputs used to select immutable registry snapshots.
#[derive(Debug, Clone)]
pub struct RegistryLookupOptions {
    /// Repository or standalone directory establishing lookup context.
    pub repo_root: PathBuf,
    /// Remembered id, app/publisher id, or explicit path/URL.
    pub selector: Option<String>,
    /// Optional language filter.
    pub language: Option<LanguageId>,
    /// Optional Git tag or commit for an explicit Git selector.
    pub tag: Option<String>,
    /// Optional exact immutable snapshot requested by the caller.
    pub snapshot: Option<RegistrySnapshotRef>,
    /// Refuse source I/O and resolve only already cached bytes.
    pub offline: bool,
    /// Global state path override. Its parent also owns the registry cache.
    pub state_path: Option<PathBuf>,
}

/// Resolves registry snapshots using repository context and explicit selection precedence.
///
/// An explicit selector matching an app upstream id resolves the app's locked inputs.
/// Otherwise a selector is resolved as a remembered id before publisher defaults.
/// Without a selector, app inputs take precedence over publisher inputs. Explicit
/// path/URL selectors remain independent lookups. `state_path` overrides the default
/// global state file used for remembered ids.
///
/// # Errors
///
/// Returns a stable [`RegistryLookupError`] when context is missing, configuration is
/// invalid, or an exact locked snapshot cannot be reproduced.
pub fn resolve_lookup_snapshots(
    options: &RegistryLookupOptions,
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    resolve_lookup(options, None)
}

/// Resolves a digest against the selected registry's immutable references.
///
/// # Errors
///
/// Returns a typed lookup error when the digest cannot be verified for the
/// selected source, or when the verified snapshot cannot be loaded.
pub fn resolve_lookup_snapshots_by_digest(
    options: &RegistryLookupOptions,
    digest: &str,
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    if let Some(snapshot) = &options.snapshot {
        if snapshot.digest != digest {
            return Err(digest_mismatch(digest));
        }
        return resolve_lookup_snapshots(options);
    }
    resolve_lookup(options, Some(digest))
}

fn resolve_lookup(
    options: &RegistryLookupOptions,
    digest: Option<&str>,
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    if options
        .selector
        .as_deref()
        .is_some_and(|s| s.starts_with("public:"))
    {
        return resolve_public_lookup_snapshots(
            options,
            digest.or_else(|| options.snapshot.as_ref().map(|s| s.digest.as_str())),
        );
    }
    let repo_files = discover_repo_files(&options.repo_root);
    let waxrc = if repo_files.config_path.is_file() {
        Some(load_waxrc(&repo_files.config_path).map_err(invalid_registry)?)
    } else {
        None
    };
    if let Some(waxrc) = waxrc.as_ref()
        && repo_files.lockfile_path.is_file()
    {
        let lock = load_lockfile(&repo_files.lockfile_path).map_err(invalid_registry)?;
        let remembered_for_selector =
            load_remembered_for_selector(options, options.selector.as_deref())?;
        let matching_app_entries: Vec<_> = waxrc
            .languages
            .iter()
            .filter(|entry| options.language.as_ref().is_none_or(|id| id == &entry.id))
            .filter(|entry| {
                app_selector_matches(
                    entry,
                    options.selector.as_deref(),
                    remembered_for_selector.as_ref(),
                )
            })
            .filter_map(|entry| lock.registries.get(&entry.id).map(|locked| (entry, locked)))
            .collect();
        if !matching_app_entries.is_empty() {
            return resolve_app_entries(options, &matching_app_entries, digest);
        }
    }

    if let Some(selector) = options.selector.as_deref()
        && let Some(snapshots) = resolve_remembered_selector(options, selector, digest)?
    {
        return Ok(snapshots);
    }

    if let Some(waxrc) = waxrc.as_ref() {
        let publisher_id = options
            .selector
            .as_ref()
            .filter(|selector| waxrc.design_systems.contains_key(selector.as_str()))
            .cloned();
        if (options.selector.is_none() && !waxrc.design_systems.is_empty())
            || publisher_id.is_some()
        {
            return resolve_source(
                options,
                &RegistrySourceSpec::PublisherRepository {
                    root: options.repo_root.clone(),
                    system_id: publisher_id,
                    language: options.language.clone(),
                },
                digest,
                &[],
            );
        }
    }

    let Some(selector) = options.selector.as_deref() else {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidArgument,
            "registry lookup outside app or publisher context requires a selector",
        ));
    };
    resolve_explicit_source(options, selector, digest)
}

fn resolve_remembered_selector(
    options: &RegistryLookupOptions,
    selector: &str,
    digest: Option<&str>,
) -> Result<Option<Vec<RegistrySnapshot>>, RegistryLookupError> {
    let Some(remembered) = load_remembered_for_selector(options, Some(selector))? else {
        return Ok(None);
    };
    let local_source;
    let published_source;
    let source = if let Some(source) = remembered.source.as_ref() {
        source
    } else {
        let state_path = match &options.state_path {
            Some(path) => path.clone(),
            None => WaxHome::from_env().map_err(invalid_registry)?.state_file(),
        };
        let summary =
            show_remembered_design_system(&state_path, selector).map_err(invalid_registry)?;
        let resolved = resolve_remembered_registry(
            &summary,
            options.language.as_ref().ok_or_else(|| {
                RegistryLookupError::new(
                    RegistryLookupErrorCode::InvalidArgument,
                    "remembered publisher lookup requires a language",
                )
            })?,
        )
        .map_err(invalid_registry)?;
        if resolved.design_system_local_source.is_none() {
            published_source =
                RegistrySourceSpec::parse(&resolved.config_source, options.language.clone())
                    .map_err(map_cache_error)?;
            &published_source
        } else {
            local_source = RegistrySourceSpec::PublisherRepository {
                root: remembered.repo_root.clone(),
                system_id: Some(selector.to_owned()),
                language: options.language.clone(),
            };
            &local_source
        }
    };
    let mut snapshots = if digest.is_some() || options.snapshot.is_some() {
        resolve_source(options, source, digest, &remembered.snapshots)?
    } else if !remembered.snapshots.is_empty() {
        let cache = lookup_cache(options)?;
        let mut pinned = Vec::new();
        for expected in remembered.snapshots.iter().filter(|snapshot| {
            options
                .language
                .as_ref()
                .is_none_or(|language| language == &snapshot.language)
        }) {
            pinned.extend(
                cache
                    .resolve(
                        source,
                        &RegistryReadPolicy {
                            offline: options.offline,
                            expected_snapshot: Some(expected.clone()),
                        },
                    )
                    .map_err(map_cache_error)?,
            );
        }
        pinned
    } else {
        resolve_source(options, source, None, &[])?
    };
    if let Some(language) = &options.language {
        snapshots.retain(|snapshot| &snapshot.reference.language == language);
    }
    if snapshots.is_empty() {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::SourceNotFound,
            format!("remembered design system `{selector}` has no matching registry"),
        ));
    }
    Ok(Some(snapshots))
}

fn load_remembered_for_selector(
    options: &RegistryLookupOptions,
    selector: Option<&str>,
) -> Result<Option<crate::global_state::RememberedDesignSystem>, RegistryLookupError> {
    let Some(selector) = selector else {
        return Ok(None);
    };
    let state_path = match &options.state_path {
        Some(path) => path.clone(),
        None => WaxHome::from_env().map_err(invalid_registry)?.state_file(),
    };
    if !state_path.is_file() {
        return Ok(None);
    }
    let state = load_global_state(&state_path).map_err(invalid_registry)?;
    Ok(state.design_systems.get(selector).cloned())
}

fn app_selector_matches(
    entry: &LanguageEntry,
    selector: Option<&str>,
    remembered: Option<&crate::global_state::RememberedDesignSystem>,
) -> bool {
    match selector {
        None => true,
        Some(selector) => {
            if let Some(LanguageRegistrySource::Git {
                system: Some(system),
                ..
            }) = &entry.registry_source
                && system == selector
            {
                return true;
            }
            if entry
                .registry_source
                .as_ref()
                .and_then(LanguageRegistrySource::upstream)
                .and_then(|upstream| upstream.split_once('/'))
                .is_some_and(|(system_id, _)| system_id == selector)
            {
                return true;
            }
            match (
                entry.registry_source.as_ref(),
                remembered.and_then(|entry| entry.source.as_ref()),
            ) {
                (
                    Some(LanguageRegistrySource::Git { git, .. }),
                    Some(RegistrySourceSpec::Git { url, .. }),
                ) => git == url,
                _ => false,
            }
        }
    }
}

fn resolve_app_entries(
    options: &RegistryLookupOptions,
    entries: &[(&LanguageEntry, &LockedRegistry)],
    digest: Option<&str>,
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    let cache = lookup_cache(options)?;
    let mut snapshots = Vec::new();
    for (entry, locked) in entries {
        if digest.is_some_and(|digest| digest != locked.sha256) {
            continue;
        }
        let source = app_source_spec(&options.repo_root, entry, locked)?;
        let expected = app_snapshot_ref(entry, locked, &source);
        reject_conflicting_request(options, &expected, entry)?;
        let app_cache = matches!(&source, RegistrySourceSpec::GitSystem { .. }).then(|| {
            RegistryCache::open(
                options
                    .repo_root
                    .join(crate::config::repo_files::REGISTRY_CACHE_RELATIVE_DIR),
            )
        });
        let policy = RegistryReadPolicy {
            offline: options.offline,
            expected_snapshot: Some(expected),
        };
        let mut resolved = match app_cache {
            Some(app_cache) => match app_cache.resolve(&source, &policy) {
                Ok(snapshots) => snapshots,
                Err(RegistryCacheError::SnapshotUnavailable { .. }) => {
                    cache.resolve(&source, &policy).map_err(map_cache_error)?
                }
                Err(error) => return Err(map_cache_error(error)),
            },
            None => cache.resolve(&source, &policy).map_err(map_cache_error)?,
        };
        snapshots.append(&mut resolved);
    }
    if let Some(digest) = digest
        && snapshots.is_empty()
    {
        return Err(digest_mismatch(digest));
    }
    Ok(snapshots)
}

fn app_source_spec(
    repo_root: &Path,
    entry: &LanguageEntry,
    locked: &LockedRegistry,
) -> Result<RegistrySourceSpec, RegistryLookupError> {
    match entry.registry_source.as_ref() {
        Some(LanguageRegistrySource::Git {
            git,
            tag,
            subdir: Some(subdir),
            system: Some(system),
        }) => Ok(RegistrySourceSpec::GitSystem {
            url: git.clone(),
            tag: tag.clone(),
            subdir: subdir.clone(),
            system_id: system.clone(),
        }),
        Some(LanguageRegistrySource::Git {
            git, tag, subdir, ..
        }) => Ok(RegistrySourceSpec::Git {
            subdir: subdir.clone(),
            url: git.clone(),
            tag: Some(tag.clone()),
            language: entry.id.clone(),
        }),
        Some(LanguageRegistrySource::PathOrUrl { source, .. }) => {
            let source = if source.contains("://") {
                source.clone()
            } else {
                repo_root.join(source).display().to_string()
            };
            RegistrySourceSpec::parse(&source, Some(entry.id.clone())).map_err(map_cache_error)
        }
        None => {
            let source = repo_root.join(&locked.source).display().to_string();
            RegistrySourceSpec::parse(&source, Some(entry.id.clone())).map_err(map_cache_error)
        }
    }
}

fn app_snapshot_ref(
    entry: &LanguageEntry,
    locked: &LockedRegistry,
    source: &RegistrySourceSpec,
) -> RegistrySnapshotRef {
    let system_id = entry
        .registry_source
        .as_ref()
        .and_then(LanguageRegistrySource::upstream)
        .and_then(|upstream| upstream.split_once('/'))
        .map(|(system_id, _)| system_id.to_owned());
    let mut extra = Map::new();
    if let Some(subdir) = &locked.subdir {
        extra.insert("subdir".into(), subdir.clone().into());
    }
    if let Some(definition) = &locked.definition {
        extra.insert("definition".into(), serde_json::json!(definition));
    }
    RegistrySnapshotRef {
        source: source.identity(),
        language: entry.id.clone(),
        digest: locked.sha256.clone(),
        system_id: locked
            .definition
            .as_ref()
            .map(|pin| pin.system_id.clone())
            .or(system_id),
        git_commit: locked.commit.clone(),
        extra,
    }
}

fn reject_conflicting_request(
    options: &RegistryLookupOptions,
    expected: &RegistrySnapshotRef,
    entry: &LanguageEntry,
) -> Result<(), RegistryLookupError> {
    if let Some(snapshot) = &options.snapshot
        && snapshot != expected
    {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::SnapshotMismatch,
            format!(
                "requested snapshot conflicts with the app lock for {}",
                entry.id
            ),
        ));
    }
    if let Some(tag) = options.tag.as_deref() {
        let configured = entry
            .registry_source
            .as_ref()
            .and_then(LanguageRegistrySource::git_parts)
            .map(|(_, tag)| tag);
        if configured != Some(tag) {
            return Err(RegistryLookupError::new(
                RegistryLookupErrorCode::SnapshotMismatch,
                format!(
                    "requested tag `{tag}` conflicts with the app lock for {}",
                    entry.id
                ),
            ));
        }
    }
    Ok(())
}

fn resolve_explicit_source(
    options: &RegistryLookupOptions,
    selector: &str,
    digest: Option<&str>,
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    let mut source =
        RegistrySourceSpec::parse_for_repo(selector, options.language.clone(), &options.repo_root)
            .map_err(map_cache_error)?;
    if let Some(tag) = &options.tag {
        source = source.with_tag(tag.clone()).map_err(map_cache_error)?;
    }
    resolve_source(options, &source, digest, &[])
}

fn resolve_source(
    options: &RegistryLookupOptions,
    source: &RegistrySourceSpec,
    digest: Option<&str>,
    pinned: &[RegistrySnapshotRef],
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    let cache = lookup_cache(options)?;
    if let Some(digest) = digest {
        let outcome = cache
            .resolve_digest(
                source,
                options.language.as_ref(),
                digest,
                options.offline,
                pinned,
            )
            .map_err(map_cache_error)?;
        return match outcome {
            RegistryDigestLookup::Verified(snapshots) => Ok(snapshots),
            RegistryDigestLookup::Unverified => Err(digest_mismatch(digest)),
            RegistryDigestLookup::Ambiguous => Err(RegistryLookupError::new(
                RegistryLookupErrorCode::SnapshotMismatch,
                format!(
                    "requested snapshot digest `{digest}` matches multiple registry identities"
                ),
            )),
        };
    }
    cache
        .resolve(
            source,
            &RegistryReadPolicy {
                offline: options.offline,
                expected_snapshot: options.snapshot.clone(),
            },
        )
        .map_err(map_cache_error)
}

fn digest_mismatch(digest: &str) -> RegistryLookupError {
    RegistryLookupError::new(
        RegistryLookupErrorCode::SnapshotMismatch,
        format!(
            "requested snapshot digest `{digest}` could not be verified for the selected source"
        ),
    )
}

fn lookup_cache(options: &RegistryLookupOptions) -> Result<RegistryCache, RegistryLookupError> {
    let home = if let Some(state_path) = &options.state_path {
        let Some(root) = state_path.parent() else {
            return Err(RegistryLookupError::new(
                RegistryLookupErrorCode::InvalidArgument,
                "global state path must have a parent directory",
            ));
        };
        WaxHome::new(root)
    } else {
        WaxHome::from_env().map_err(invalid_registry)?
    };
    Ok(RegistryCache::open(home.registry_cache_dir()))
}

fn invalid_registry(error: impl std::fmt::Display) -> RegistryLookupError {
    RegistryLookupError::new(RegistryLookupErrorCode::InvalidRegistry, error.to_string())
}

fn map_cache_error(error: RegistryCacheError) -> RegistryLookupError {
    let code = match error {
        RegistryCacheError::OfflineCacheMiss { .. } => RegistryLookupErrorCode::OfflineCacheMiss,
        RegistryCacheError::SnapshotUnavailable { .. } => {
            RegistryLookupErrorCode::LockedSnapshotUnavailable
        }
        RegistryCacheError::SnapshotMismatch { .. }
        | RegistryCacheError::DigestMismatch { .. }
        | RegistryCacheError::LanguageMismatch { .. } => RegistryLookupErrorCode::SnapshotMismatch,
        RegistryCacheError::ReadSource { .. }
        | RegistryCacheError::PublisherNotFound { .. }
        | RegistryCacheError::MissingPublishedRegistry { .. } => {
            RegistryLookupErrorCode::SourceNotFound
        }
        RegistryCacheError::InvalidSourceSpec { .. }
        | RegistryCacheError::MissingLanguage { .. }
        | RegistryCacheError::InvalidLanguage { .. }
        | RegistryCacheError::InvalidSourceUrl { .. } => RegistryLookupErrorCode::InvalidArgument,
        _ => RegistryLookupErrorCode::InvalidRegistry,
    };
    RegistryLookupError::new(code, error.to_string())
}

/// Resolves an explicit public selector, optionally from exact digest history.
/// Shared by search, component/token detail, and explicit configless scans.
///
/// # Errors
/// Returns typed lookup errors for malformed selectors, unavailable bundles, or wrong snapshots.
pub fn resolve_public_lookup_snapshots(
    options: &RegistryLookupOptions,
    digest: Option<&str>,
) -> Result<Vec<RegistrySnapshot>, RegistryLookupError> {
    let selector = options
        .selector
        .as_deref()
        .and_then(|s| s.strip_prefix("public:"))
        .ok_or_else(|| {
            RegistryLookupError::new(
                RegistryLookupErrorCode::InvalidArgument,
                "expected public:<id>@<positive-revision>",
            )
        })?;
    let (id, revision) = selector.rsplit_once('@').ok_or_else(|| {
        RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidArgument,
            "public selector requires an exact revision: public:<id>@<positive-revision>",
        )
    })?;
    let revision = revision
        .parse::<u64>()
        .ok()
        .filter(|r| *r > 0)
        .filter(|_| LanguageId::try_from(id).is_ok())
        .ok_or_else(|| {
            RegistryLookupError::new(
                RegistryLookupErrorCode::InvalidArgument,
                "invalid public id or revision",
            )
        })?;
    if options.tag.is_some() {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::InvalidArgument,
            "public selectors use bundle revisions, not --tag",
        ));
    }
    let state_path = match &options.state_path {
        Some(path) => path.clone(),
        None => WaxHome::from_env().map_err(invalid_registry)?.state_file(),
    };
    let mut catalog =
        crate::registry_catalog::CatalogOptions::new(options.repo_root.clone(), state_path);
    catalog.offline = options.offline;
    let snapshots = crate::registry_catalog::resolve_catalog_snapshots_with_reference(
        &catalog,
        id,
        revision,
        options.language.as_ref(),
        digest,
        options.snapshot.as_ref(),
    )
    .map_err(|error| {
        use crate::registry_catalog::CatalogError;
        match error {
            CatalogError::Cache(error) => map_cache_error(error),
            CatalogError::SnapshotMismatch => RegistryLookupError::new(
                RegistryLookupErrorCode::SnapshotMismatch,
                error.to_string(),
            ),
            CatalogError::OfflineCacheMiss => RegistryLookupError::new(
                RegistryLookupErrorCode::OfflineCacheMiss,
                error.to_string(),
            ),
            CatalogError::RevisionNotFound { .. } => {
                RegistryLookupError::new(RegistryLookupErrorCode::SourceNotFound, error.to_string())
            }
            other => invalid_registry(other),
        }
    })?;
    if let Some(expected) = &options.snapshot
        && !snapshots.iter().any(|s| s.reference == *expected)
    {
        return Err(RegistryLookupError::new(
            RegistryLookupErrorCode::SnapshotMismatch,
            "public snapshot metadata does not match immutable history",
        ));
    }
    Ok(snapshots)
}
