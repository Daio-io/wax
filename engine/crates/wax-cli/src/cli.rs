//! Clap argument definitions shared by the binary and unit tests.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use wax_contract::{LanguageId, TokenCategory};
use wax_lang_api::build_version;

use crate::commands::language::LanguageInstallSpec;

/// Root wax CLI parser.
#[derive(Debug, Parser)]
#[command(name = "wax")]
#[command(version = build_version(), about = "Design-system analysis engine")]
pub struct Cli {
    #[command(subcommand)]
    /// Selected command.
    pub command: Commands,
}

/// Top-level wax commands.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Manage language pack lifecycle.
    Language(LanguageCli),
    /// Initialize wax repository configuration.
    Init(InitArgs),
    /// Discover and manage design-system registries.
    Registry(RegistryCli),
    /// Search or list design-system registry components and tokens.
    Search(SearchArgs),
    /// Show one exact registry component by id.
    Component(DetailArgs),
    /// Show one exact registry token by id.
    Token(DetailArgs),
    /// Scan repository source with enabled language packs.
    Scan(ScanArgs),
    /// Refresh app registry inputs from remembered design systems.
    Sync(SyncArgs),
    /// Discover design-system registry components from source roots.
    Discover(DiscoverArgs),
    /// Validate repository wax inputs for CI usage.
    Validate(ValidateArgs),
    /// Uninstall wax global state and local binary paths.
    Uninstall(GlobalUninstallArgs),
}

/// Stdout format for registry search and detail commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LookupStdoutFormat {
    /// Human-readable summaries and detail sections (default).
    Text,
    /// Print a single schema-valid JSON envelope object.
    Json,
}

/// Entry-kind filter for `wax search --kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SearchEntryKind {
    /// Component registry entries.
    Component,
    /// Token registry entries.
    Token,
}

/// Token-category filter for `wax search --all`.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum SearchTokenCategory {
    /// Color tokens.
    Color,
    /// Spacing tokens.
    Spacing,
    /// Typography tokens.
    Typography,
    /// Radius tokens.
    Radius,
    /// Elevation tokens.
    Elevation,
    /// Aspect ratio tokens.
    #[value(name = "aspect_ratio")]
    AspectRatio,
    /// Unclassified tokens.
    Unknown,
}

impl From<SearchTokenCategory> for TokenCategory {
    fn from(category: SearchTokenCategory) -> Self {
        match category {
            SearchTokenCategory::Color => Self::Color,
            SearchTokenCategory::Spacing => Self::Spacing,
            SearchTokenCategory::Typography => Self::Typography,
            SearchTokenCategory::Radius => Self::Radius,
            SearchTokenCategory::Elevation => Self::Elevation,
            SearchTokenCategory::AspectRatio => Self::AspectRatio,
            SearchTokenCategory::Unknown => Self::Unknown,
        }
    }
}

/// Shared flags for search and detail lookup commands.
#[derive(Debug, Args)]
pub struct LookupCommonArgs {
    /// Remembered design-system id, publisher id, or explicit path/URL.
    ///
    /// Defaults to `WAX_DESIGN_SYSTEM` when the flag is absent, so agents and
    /// scripts can set the selector once instead of repeating it.
    #[arg(
        long = "design-system",
        value_name = "ID_OR_SOURCE",
        env = "WAX_DESIGN_SYSTEM"
    )]
    pub design_system: Option<String>,
    /// Restrict lookup to one language. Defaults to `WAX_LANGUAGE`.
    #[arg(long = "language", value_name = "ID", env = "WAX_LANGUAGE")]
    pub language: Option<LanguageId>,
    /// Resolve only already cached registry snapshots.
    #[arg(long)]
    pub offline: bool,
    /// Stdout format for lookup results and typed errors.
    #[arg(long, value_enum, default_value_t = LookupStdoutFormat::Text)]
    pub format: LookupStdoutFormat,
    /// Optional Git tag or commit for an explicit Git selector.
    #[arg(long)]
    pub tag: Option<String>,
    /// Repository or standalone directory establishing lookup context.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
}

/// Arguments for `wax search`.
#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Fuzzy search query. With `--compact`, pass several to search them in one call.
    #[arg(value_name = "QUERY", required_unless_present = "all", num_args = 1..)]
    pub queries: Vec<String>,
    /// List registry entries by snapshot and by ID within each snapshot. Requires `--compact`.
    #[arg(long, requires = "compact", conflicts_with = "queries")]
    pub all: bool,
    /// List only tokens in this registry category. Requires `--all`.
    #[arg(
        long,
        requires = "all",
        conflicts_with = "queries",
        value_enum,
        value_name = "CATEGORY"
    )]
    pub category: Option<SearchTokenCategory>,
    #[command(flatten)]
    /// Shared lookup selection flags.
    pub common: LookupCommonArgs,
    /// Restrict results to components or tokens.
    #[arg(long, value_enum)]
    pub kind: Option<SearchEntryKind>,
    /// Maximum results (default: 20 for a query, unlimited with `--all`).
    #[arg(long)]
    pub limit: Option<u32>,
    /// Emit a terse agent-oriented shortlist instead of rich text.
    #[arg(long, conflicts_with = "format")]
    pub compact: bool,
    /// With `--compact`, also print each query's top result as compact detail.
    #[arg(long, requires = "compact", conflicts_with = "all")]
    pub details: bool,
}

/// Arguments for `wax component` and `wax token`.
#[derive(Debug, Args)]
pub struct DetailArgs {
    /// Exact registry entry id.
    pub id: String,
    #[command(flatten)]
    /// Shared lookup selection flags.
    pub common: LookupCommonArgs,
    /// Immutable snapshot digest from a prior search result.
    #[arg(long = "snapshot", value_name = "DIGEST")]
    pub snapshot: Option<String>,
    /// Emit terse agent-oriented facts instead of the full entry.
    #[arg(long, conflicts_with = "format")]
    pub compact: bool,
}

/// Arguments for `wax init`.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// Run scriptable onboarding without prompts.
    #[arg(long = "non-interactive")]
    pub non_interactive: bool,
    /// Language pack id to enable. Repeat for multiple languages.
    #[arg(long = "language", value_name = "ID")]
    pub languages: Vec<LanguageId>,
    /// Remembered design-system id to bind during scriptable setup.
    #[arg(long, value_name = "ID", requires = "non_interactive")]
    pub design_system: Option<String>,
    /// Write config and lockfile without downloading language packs.
    #[arg(long)]
    pub no_install: bool,
    /// Pack index URL. Resolution precedence: --pack-index > WAX_PACK_INDEX > built-in default.
    #[arg(long = "pack-index", env = "WAX_PACK_INDEX")]
    pub pack_index: Option<String>,
    /// Repository root that will receive `.wax/wax.config.json` and `.wax/wax.lock.json`.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
    /// Target triple override, primarily for tests and cross-install workflows.
    #[arg(long)]
    pub target: Option<String>,
    /// Skip copying example design-system registry files.
    #[arg(long)]
    pub no_scaffold_registries: bool,
}

/// Arguments for `wax registry`.
#[derive(Debug, Args)]
pub struct RegistryCli {
    #[command(subcommand)]
    /// Registry subcommand.
    pub command: RegistrySubcommand,
}

/// Registry subcommands.
#[derive(Debug, Subcommand)]
pub enum RegistrySubcommand {
    /// Install all languages of an exact public bundle revision.
    Install(RegistryInstallArgs),
    /// Find public, configured, and remembered design systems.
    Find(RegistryFindArgs),
    /// Discover design-system registry components from source roots.
    Discover(DiscoverArgs),
    /// Remember and cache a registry source.
    Add(RegistryAddArgs),
    /// Refetch a remembered source and update its selected snapshots.
    Refresh(RegistryRefreshArgs),
    /// List remembered design systems.
    List(RegistryMemoryArgs),
    /// Show one remembered design system.
    Show(RegistryShowArgs),
    /// Update the remembered repository root for a design system.
    Update(RegistryUpdateArgs),
    /// Delete a remembered design system.
    Delete(RegistryDeleteArgs),
}

/// Arguments for `wax registry add`.
#[derive(Debug, Args)]
pub struct RegistryAddArgs {
    /// Design-system id used to remember the source.
    pub design_system_id: String,
    /// Local path, HTTP URL, or Git source.
    pub source: String,
    /// Display name. Defaults to the design-system id.
    #[arg(long)]
    pub name: Option<String>,
    /// Language identity when the registry JSON or source cannot supply it.
    #[arg(long)]
    pub language: Option<LanguageId>,
    /// Optional Git tag or commit.
    #[arg(long)]
    pub tag: Option<String>,
}

/// Arguments for `wax registry refresh`.
#[derive(Debug, Args)]
pub struct RegistryRefreshArgs {
    /// Remembered design-system id to refresh.
    pub design_system_id: String,
}

/// Arguments for `wax registry list`.
#[derive(Debug, Args)]
pub struct RegistryMemoryArgs {}

/// Arguments for `wax registry show`.
#[derive(Debug, Args)]
pub struct RegistryShowArgs {
    /// Design-system id to show.
    pub design_system_id: String,
}

/// Arguments for `wax registry update`.
#[derive(Debug, Args)]
pub struct RegistryUpdateArgs {
    /// Design-system id to update.
    pub design_system_id: String,
    /// New repository root for the remembered design system.
    #[arg(long)]
    pub repo_root: PathBuf,
}

/// Arguments for `wax registry delete`.
#[derive(Debug, Args)]
pub struct RegistryDeleteArgs {
    /// Design-system id to delete.
    pub design_system_id: String,
}

/// Arguments for registry discovery.
#[derive(Debug, Args)]
pub struct DiscoverArgs {
    /// Language pack id to discover registry components for.
    #[arg(long = "language", value_name = "ID")]
    pub language: LanguageId,
    /// Source root to inspect. Repeat for multiple roots.
    #[arg(long = "root", value_name = "PATH")]
    pub roots: Vec<PathBuf>,
    /// Print generated registry JSON to stdout without writing a file.
    #[arg(long)]
    pub dry_run: bool,
    /// Replace the current discovered component set, pruning symbols no longer found.
    #[arg(long)]
    pub force: bool,
    /// Design-system id to remember after discovery.
    #[arg(long = "design-system", value_name = "ID")]
    pub design_system: Option<String>,
    /// Display name for the remembered design system.
    #[arg(long)]
    pub name: Option<String>,
    /// Repository root where the registry should be written.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
}

/// Arguments for `wax language`.
#[derive(Debug, Args)]
pub struct LanguageCli {
    #[command(subcommand)]
    /// Language subcommand.
    pub command: LanguageSubcommand,
}

/// Language subcommands.
#[derive(Debug, Subcommand)]
pub enum LanguageSubcommand {
    /// List installed language packs.
    List(PackIndexArgs),
    /// Install the latest pack index version of a language pack.
    Install(InstallArgs),
    /// Uninstall one language pack version, or all versions when omitted.
    Uninstall(UninstallArgs),
    /// Install the latest pack index version and remove older local versions.
    Update(UpdateArgs),
    /// Check repository language configuration, lock pins, and installed binaries.
    Doctor(DoctorArgs),
}

/// Shared pack index flag for language list.
#[derive(Debug, Args)]
pub struct PackIndexArgs {
    /// Deprecated compatibility flag; installed-state listing ignores pack indexes.
    #[arg(long = "pack-index", env = "WAX_PACK_INDEX")]
    pub pack_index: Option<String>,
}

/// Arguments for `wax language install`.
#[derive(Debug, Args)]
pub struct InstallArgs {
    /// Language id to install, optionally pinned as `<id>@<version>`.
    pub language: LanguageInstallSpec,
    /// Pack index URL. Resolution precedence: --pack-index > WAX_PACK_INDEX > built-in default.
    #[arg(long = "pack-index", env = "WAX_PACK_INDEX")]
    pub pack_index: Option<String>,
    /// Target triple override, primarily for tests and cross-install workflows.
    #[arg(long)]
    pub target: Option<String>,
}

/// Arguments for `wax language update`.
#[derive(Debug, Args)]
pub struct UpdateArgs {
    /// Language id to update. Omit only when using --all.
    #[arg(required_unless_present = "all")]
    pub language_id: Option<LanguageId>,
    /// Update every installed language.
    #[arg(long, conflicts_with = "language_id")]
    pub all: bool,
    /// Pack index URL. Resolution precedence: --pack-index > WAX_PACK_INDEX > built-in default.
    #[arg(long = "pack-index", env = "WAX_PACK_INDEX")]
    pub pack_index: Option<String>,
    /// Target triple override, primarily for tests and cross-install workflows.
    #[arg(long)]
    pub target: Option<String>,
    /// Repository root containing wax config and lock files.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
}

/// Arguments for `wax language uninstall`.
#[derive(Debug, Args)]
pub struct UninstallArgs {
    /// Language id to uninstall.
    pub language_id: LanguageId,
    /// Specific version to uninstall. If omitted, all installed versions are removed.
    #[arg(long)]
    pub version: Option<String>,
}

/// Arguments for `wax language doctor`.
#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Repository root containing wax config and optionally lock files.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
}

/// Stdout format for `wax scan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ScanStdoutFormat {
    /// Human-readable summary (default).
    Summary,
    /// Print only the merged scan path.
    Quiet,
    /// Print a single schema-valid JSON summary object.
    #[value(name = "json-summary")]
    JsonSummary,
    /// Print a Markdown summary suitable for CI and pull-request comments.
    Markdown,
}

/// Arguments for `wax scan`.
#[derive(Debug, Args)]
#[group(
    id = "configless_scan",
    multiple = true,
    requires_all = ["design_system", "language", "roots"]
)]
pub struct ConfiglessScanArgs {
    /// Remembered design-system id or explicit local, HTTP, or Git source.
    #[arg(long = "design-system", value_name = "ID_OR_SOURCE")]
    pub design_system: Option<String>,
    /// Language pack id to scan.
    #[arg(long, value_name = "ID")]
    pub language: Option<LanguageId>,
    /// Repository-relative source root. Repeat for multiple roots.
    #[arg(long = "root", value_name = "PATH", action = clap::ArgAction::Append)]
    pub roots: Vec<PathBuf>,
    /// Optional Git tag or commit for an explicit Git selector.
    #[arg(long, requires = "design_system")]
    pub tag: Option<String>,
    /// Resolve only an already cached registry snapshot.
    #[arg(long, requires = "design_system")]
    pub offline: bool,
}

/// Arguments for `wax scan`.
#[derive(Debug, Args)]
pub struct ScanArgs {
    /// Repository root containing wax config and lock files.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
    #[command(flatten)]
    /// Explicit selections for a one-shot scan without repository config.
    pub configless: ConfiglessScanArgs,
    /// Exit nonzero when any language scan is partial or failed.
    #[arg(long)]
    pub strict: bool,
    /// Disable automatic install of missing language packs before scan.
    #[arg(long)]
    pub no_auto_install: bool,
    /// Override scan worker concurrency.
    #[arg(long = "concurrency", value_parser = clap::value_parser!(u32).range(1..))]
    pub scan_concurrency: Option<u32>,
    /// Scan only roots assigned to this repository-wide root group.
    #[arg(
        long = "root-group",
        value_name = "ID",
        conflicts_with = "configless_scan"
    )]
    pub root_group: Option<String>,
    /// Stdout format for scan results.
    #[arg(long, value_enum, default_value_t = ScanStdoutFormat::Summary)]
    pub format: ScanStdoutFormat,
    /// Emit one terse agent-oriented result line instead of the rich summary.
    #[arg(long, conflicts_with = "format")]
    pub compact: bool,
    /// Write an artifact as `FORMAT=PATH`. Repeatable; unions with config `outputs[]`.
    #[arg(long = "output", value_name = "FORMAT=PATH", action = clap::ArgAction::Append)]
    pub outputs: Vec<String>,
    /// Allow absolute artifact output paths.
    #[arg(long)]
    pub allow_absolute_output: bool,
    /// Prior JSON summary or merged scan used to compute output deltas.
    #[arg(long = "baseline", value_name = "PATH")]
    pub baseline: Option<PathBuf>,
}

/// Arguments for `wax sync`.
#[derive(Debug, Args)]
pub struct SyncArgs {
    /// Explicitly adopt a remembered revision of an already bound design system.
    #[arg(long, value_name = "ID", conflicts_with = "upgrade")]
    pub design_system: Option<String>,
    /// Repository root containing wax config and lock files.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
    /// Advance root Git tags; nested bundle revisions remain pinned.
    #[arg(long)]
    pub upgrade: bool,
}

/// Arguments for `wax validate`.
#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// Repository root containing wax config and lock files.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
}

/// Arguments for `wax uninstall`.
#[derive(Debug, Args)]
pub struct GlobalUninstallArgs {
    /// Remove global state (`~/.wax`) and best-effort binary install paths.
    #[arg(long)]
    pub full: bool,
}

/// Arguments for public and local catalogue discovery.
#[derive(Debug, Args)]
pub struct RegistryFindArgs {
    /// Repository supplying configured systems.
    #[arg(long, default_value = ".")]
    pub repo_root: PathBuf,
    /// Case-insensitive id/name substring (empty lists all).
    #[arg(default_value = "")]
    pub query: String,
    /// Only systems supporting this language.
    #[arg(long)]
    pub language: Option<LanguageId>,
    /// Use the selected cached public index without network access.
    #[arg(long)]
    pub offline: bool,
    /// Output format; JSON includes structured public completeness.
    #[arg(long, value_enum, default_value = "text")]
    pub format: LookupStdoutFormat,
}

/// Exact public bundle installation arguments.
#[derive(Debug, Args)]
pub struct RegistryInstallArgs {
    /// Public catalogue id (without public: prefix).
    pub public_id: String,
    /// Required positive bundle revision; never implicitly selects latest.
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    pub version: u64,
    /// Use only cached catalogue and bundle objects.
    #[arg(long)]
    pub offline: bool,
}
