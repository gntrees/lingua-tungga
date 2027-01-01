//! Manifest, dependency resolution, lockfile, cache, registry publishing, and
//! vendoring.
//!
//! Dependency v2 rules:
//! - external dependencies live in `lt.toml`; import specifiers name a key;
//! - versions are semver ranges, exact tags, or 40-hex commits;
//! - one version per source per build, chosen by a deterministic backtracking
//!   resolver;
//! - `build`/`check` are read-only; only `add`/`remove`/`update` write the lock;
//! - path dependencies are live; git and registry dependencies are pinned.

mod config_overlay;
pub mod registry;
#[path = "semver.rs"]
mod version_semver;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lt_hir::{normalize, BoundaryMode, DependencyResolver, ResolvedDependency};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use version_semver::{Version, VersionReq};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Verify the lock and fetch only pinned commits.
    Locked,
    /// Re-resolve ranges and rewrite the lock.
    Update,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepSpec {
    #[serde(default)]
    pub git: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub registry: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub root: Option<String>,
}

/// `[build]` settings shared by `lt build`, `lt test`, and the playground.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildConfig {
    /// Directory that receives `<out>/<target>/…`. Relative to the project
    /// root; `--out` on the command line wins.
    #[serde(default)]
    pub out: Option<String>,
    /// Default Target for an entry when `-t`/`--target` is not given.
    #[serde(default)]
    pub target: Option<String>,
    /// Entry Package identity (`pkg` or `dep/pkg`) to Target mapping.
    #[serde(default)]
    pub packages: BTreeMap<String, String>,
}

/// One build entry Package resolved to the `.lt` file that declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildEntry {
    /// Package name as declared in the source file.
    pub package: String,
    /// Direct dependency key for dependency entries; `None` for root entries.
    pub dependency: Option<String>,
    /// `.lt` file declaring the package.
    pub path: PathBuf,
    /// Root directory of the owning project or dependency.
    pub root: PathBuf,
    /// Canonical source identity for dependency entries.
    pub source: Option<String>,
}

impl BuildEntry {
    /// Entry Package identity as written in `[build.packages]`.
    pub fn identity(&self) -> String {
        match &self.dependency {
            Some(dependency) => format!("{dependency}/{}", self.package),
            None => self.package.clone(),
        }
    }
}

/// One valid project-profile name: `[a-z][a-z0-9_-]*`.
pub fn is_valid_profile_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
}

fn validate_profile_name(name: &str) -> Result<(), String> {
    if is_valid_profile_name(name) {
        Ok(())
    } else {
        Err(format!(
            "invalid project profile name `{name}`: profile names must match [a-z][a-z0-9_-]*"
        ))
    }
}

/// Resolve the selected project profiles from repeated CLI names, the
/// comma-separated `LT_PROFILE` fallback, and the root manifest default.
/// CLI selection replaces env/default selection rather than stacking on it.
pub fn resolve_profile_selection(
    cli_profiles: &[String],
    env_profile: Option<&str>,
    default_profile: Option<&str>,
) -> Result<Vec<String>, String> {
    let selected = if !cli_profiles.is_empty() {
        cli_profiles.to_vec()
    } else if let Some(env) = env_profile.filter(|value| !value.trim().is_empty()) {
        let mut names = Vec::new();
        for raw in env.split(',') {
            let name = raw.trim();
            if name.is_empty() {
                return Err(format!(
                    "`LT_PROFILE` contains an empty project profile name in `{env}`"
                ));
            }
            names.push(name.to_string());
        }
        names
    } else if let Some(default) = default_profile {
        vec![default.to_string()]
    } else {
        Vec::new()
    };
    for name in &selected {
        validate_profile_name(name)?;
    }
    Ok(selected)
}

/// Explicit inputs passed to a pure-LT config overlay (`lt.config.lt`).
///
/// `profile` is the current profile name: the last active profile, or the
/// empty string when no profile is selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigContext {
    pub command: String,
    pub profiles: Vec<String>,
    pub profile: String,
    pub project_root: String,
    pub vars: BTreeMap<String, String>,
}

impl ConfigContext {
    pub fn new(
        command: &str,
        profiles: &[String],
        project_root: &str,
        vars: &BTreeMap<String, String>,
    ) -> Self {
        Self {
            command: command.to_string(),
            profiles: profiles.to_vec(),
            profile: profiles.last().cloned().unwrap_or_default(),
            project_root: project_root.to_string(),
            vars: vars.clone(),
        }
    }
}

#[derive(Debug, Clone)]
enum ProfileSource {
    Inline,
    File(PathBuf),
    LtFile(PathBuf),
}

impl ProfileSource {
    fn location(&self, manifest_path: &Path) -> String {
        match self {
            Self::Inline => manifest_path.display().to_string(),
            Self::File(path) | Self::LtFile(path) => path.display().to_string(),
        }
    }
}

#[derive(Debug, Clone)]
struct ProfileLayer {
    extends: Vec<String>,
    remove: Vec<String>,
    remove_paths: Vec<Vec<String>>,
    overlay: toml::Table,
    source: ProfileSource,
}

impl ProfileLayer {
    fn set_dependency(&mut self, key: &str, spec: &DepSpec) -> Result<(), String> {
        let dependencies = self
            .overlay
            .entry("dependencies".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let table = dependencies
            .as_table_mut()
            .ok_or_else(|| "project profile `[dependencies]` must be a table".to_string())?;
        table.insert(key.to_string(), dep_spec_to_toml(spec));
        let mut kept_remove = Vec::new();
        let mut kept_paths = Vec::new();
        for (raw, path) in self.remove.iter().zip(self.remove_paths.iter()) {
            let conflicts = path.first().map(String::as_str) == Some("dependencies")
                && (path.len() == 1 || path.get(1).map(String::as_str) == Some(key));
            if !conflicts {
                kept_remove.push(raw.clone());
                kept_paths.push(path.clone());
            }
        }
        self.remove = kept_remove;
        self.remove_paths = kept_paths;
        Ok(())
    }

    fn remove_dependency(&mut self, key: &str) -> bool {
        let Some(dependencies) = self.overlay.get_mut("dependencies") else {
            return false;
        };
        let Some(table) = dependencies.as_table_mut() else {
            return false;
        };
        table.remove(key).is_some()
    }

    fn has_dependency_remove_path(&self, key: &str) -> bool {
        self.remove_paths
            .iter()
            .any(|path| path.len() == 2 && path[0] == "dependencies" && path[1] == key)
    }

    fn add_dependency_remove_path(&mut self, key: &str) {
        if self.has_dependency_remove_path(key) {
            return;
        }
        self.remove.push(format!("dependencies.{key}"));
        self.remove_paths
            .push(vec!["dependencies".to_string(), key.to_string()]);
    }

    fn clear_dependency_remove_paths(&mut self, key: &str) -> bool {
        let before = self.remove.len();
        let mut kept_remove = Vec::new();
        let mut kept_paths = Vec::new();
        for (raw, path) in self.remove.iter().zip(self.remove_paths.iter()) {
            let matches = path.len() == 2 && path[0] == "dependencies" && path[1] == key;
            if !matches {
                kept_remove.push(raw.clone());
                kept_paths.push(path.clone());
            }
        }
        self.remove = kept_remove;
        self.remove_paths = kept_paths;
        self.remove.len() != before
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ApiConfigFile {
    #[serde(default)]
    boundary: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ApiConfig {
    pub boundary: BoundaryMode,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageConfig {
    pub name: String,
    pub version: String,
    pub license: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceConfig {
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RawPackage {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    license: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RawWorkspace {
    #[serde(default)]
    members: Vec<String>,
}

/// Targets that may carry a native package provider in the root `lt.toml`.
pub const NATIVE_TARGETS: [&str; 5] = ["ts", "py", "go", "c", "rs"];

/// Identity of a native package in the root `lt.toml` `[native]` table.
///
/// Root project packages have no dependency prefix; dependency packages use
/// `"<dependency_key>/<package>"`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NativePackageId {
    pub dependency: Option<String>,
    pub package: String,
}

impl NativePackageId {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut segments = text.split('/');
        let first = segments.next().unwrap_or_default();
        let second = segments.next();
        let invalid = || {
            format!(
                "native package identity `{text}` must be `<package>` or `<dependency>/<package>` with segments matching [a-z][a-z0-9_]*"
            )
        };
        if segments.next().is_some() {
            return Err(invalid());
        }
        match second {
            None => {
                if !is_dependency_key(first) {
                    return Err(invalid());
                }
                Ok(Self {
                    dependency: None,
                    package: first.to_string(),
                })
            }
            Some(package) => {
                if !is_dependency_key(first) || !is_dependency_key(package) {
                    return Err(invalid());
                }
                Ok(Self {
                    dependency: Some(first.to_string()),
                    package: package.to_string(),
                })
            }
        }
    }
}

impl std::fmt::Display for NativePackageId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(dependency) = &self.dependency {
            write!(formatter, "{dependency}/{}", self.package)
        } else {
            formatter.write_str(&self.package)
        }
    }
}

impl std::str::FromStr for NativePackageId {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Working directory of a native provider command.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NativeCwd {
    #[default]
    Root,
    Dependency,
}

/// Provider command for one target of a native package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeProviderCommand {
    pub argv: Vec<String>,
    pub cwd: NativeCwd,
    pub managed: bool,
}

/// Provider commands for one native package, keyed by target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeProvider {
    commands: BTreeMap<String, NativeProviderCommand>,
}

impl NativeProvider {
    pub fn get(&self, target: &str) -> Option<&[String]> {
        self.commands
            .get(target)
            .map(|command| command.argv.as_slice())
    }

    pub fn command(&self, target: &str) -> Option<&NativeProviderCommand> {
        self.commands.get(target)
    }

    pub fn insert(&mut self, target: String, command: NativeProviderCommand) {
        self.commands.insert(target, command);
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &NativeProviderCommand)> {
        self.commands
            .iter()
            .map(|(target, command)| (target.as_str(), command))
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }
}

/// A project workflow command declared under `[scripts]` in `lt.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// Executable and arguments passed directly to the OS (never via a shell).
    pub argv: Vec<String>,
    /// Optional working directory relative to the manifest directory.
    pub cwd: Option<String>,
    /// Optional description shown by `lt run` / `lt run --list`.
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ManifestFile {
    #[serde(default)]
    package: Option<RawPackage>,
    #[serde(default)]
    workspace: Option<RawWorkspace>,
    #[serde(default)]
    dependencies: BTreeMap<String, DepSpec>,
    #[serde(default)]
    native: Option<toml::Value>,
    #[serde(default)]
    scripts: Option<toml::Value>,
    #[serde(default)]
    build: BuildConfig,
    #[serde(default)]
    api: ApiConfigFile,
}

#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub dependencies: BTreeMap<String, DepSpec>,
    pub native: BTreeMap<NativePackageId, NativeProvider>,
    pub scripts: BTreeMap<String, Script>,
    pub build: BuildConfig,
    pub api: ApiConfig,
    pub package: Option<PackageConfig>,
    pub workspace: Option<WorkspaceConfig>,
    profiles: BTreeMap<String, ProfileLayer>,
    default_profile: Option<String>,
    base_overlay: toml::Table,
    source_path: Option<PathBuf>,
    allow_native: bool,
    allow_scripts: bool,
}

impl Manifest {
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::load_with_config(path, true, true, true)
    }

    /// Load a dependency manifest. Its `[native]` and `[scripts]` tables are
    /// ignored (never validated or executed); only local project manifests
    /// configure providers and scripts.
    fn load_ignoring_native(path: &Path) -> Result<Self, String> {
        Self::load_with_config(path, false, false, false)
    }

    fn load_with_config(
        path: &Path,
        allow_native: bool,
        allow_scripts: bool,
        discover_profiles: bool,
    ) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut manifest = Self::parse_text(&text, allow_native, allow_scripts)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        manifest.source_path = Some(path.to_path_buf());
        if discover_profiles {
            let files = discover_profile_files(path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            for (name, layer) in files {
                if let Some(existing) = manifest.profiles.get(&name) {
                    let existing_location = existing.source.location(path);
                    let new_location = layer.source.location(path);
                    return Err(format!(
                        "{}: duplicate project profile `{name}` defined in {} and {}",
                        path.display(),
                        existing_location,
                        new_location
                    ));
                }
                manifest.profiles.insert(name, layer);
            }
            manifest
                .validate_profile_graph()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            manifest
                .validate_default_profile()
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        if let Some(workspace) = &manifest.workspace {
            let base = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            for member in &workspace.members {
                let member_path = normalize_path(base.join(member));
                if !member_path.join("lt.toml").is_file() {
                    return Err(format!(
                        "{}: workspace member `{member}` has no `lt.toml`",
                        path.display()
                    ));
                }
            }
        }
        Ok(manifest)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest = Self::parse_text(text, true, true)?;
        manifest.validate_profile_graph()?;
        manifest.validate_default_profile()?;
        Ok(manifest)
    }

    fn parse_text(text: &str, allow_native: bool, allow_scripts: bool) -> Result<Self, String> {
        let value: toml::Value =
            toml::from_str(text).map_err(|error| format!("invalid lt.toml: {error}"))?;
        let root = value
            .as_table()
            .ok_or_else(|| "invalid lt.toml: top-level must be a table".to_string())?;
        Self::parse_table(root, allow_native, allow_scripts)
    }

    fn parse_table(
        root: &toml::Table,
        allow_native: bool,
        allow_scripts: bool,
    ) -> Result<Self, String> {
        validate_manifest_table(root)?;
        let file: ManifestFile = toml::Value::Table(root.clone())
            .try_into()
            .map_err(|error| format!("invalid lt.toml: {error}"))?;
        let package = match file.package {
            Some(raw) => Some(validate_package(raw)?),
            None => None,
        };
        let workspace = match file.workspace {
            Some(raw) => Some(validate_workspace(raw)?),
            None => None,
        };
        for (key, spec) in &file.dependencies {
            validate_spec(key, spec)?;
        }
        validate_build_config(&file.build)?;
        let boundary = match file.api.boundary.as_deref() {
            None => BoundaryMode::Convert,
            Some(raw) => BoundaryMode::from_name(raw).ok_or_else(|| {
                format!("`api.boundary` must be `convert` or `trap`, found `{raw}`")
            })?,
        };
        let native = if allow_native {
            parse_native_providers(root.get("native").cloned())?
        } else {
            BTreeMap::new()
        };
        let scripts = if allow_scripts {
            parse_scripts(root.get("scripts").cloned())?
        } else {
            BTreeMap::new()
        };
        let profiles = parse_inline_profiles(root)?;
        let default_profile = parse_profile_selector(root)?;
        let base_overlay = extract_base_overlay(root);
        Ok(Self {
            dependencies: file.dependencies,
            native,
            scripts,
            build: file.build,
            api: ApiConfig { boundary },
            package,
            workspace,
            profiles,
            default_profile,
            base_overlay,
            source_path: None,
            allow_native,
            allow_scripts,
        })
    }

    /// Load a manifest and apply the selected project profiles in order.
    pub fn load_with_profiles(path: &Path, selected: &[String]) -> Result<Self, String> {
        let manifest = Self::load(path)?;
        manifest.effective_with_profiles(selected)
    }

    /// Load a manifest and resolve selection from CLI/env/default precedence.
    pub fn load_with_profile_args(
        path: &Path,
        cli_profiles: &[String],
        env_profile: Option<&str>,
    ) -> Result<Self, String> {
        let manifest = Self::load(path)?;
        let selected = resolve_profile_selection(
            cli_profiles,
            env_profile,
            manifest.default_profile.as_deref(),
        )?;
        manifest.effective_with_profiles(&selected)
    }

    /// Load a manifest, resolve profile selection, and evaluate the pure-LT
    /// `lt.config.lt` overlay with an explicit command and `--config-var` map.
    pub fn load_with_profile_config(
        path: &Path,
        cli_profiles: &[String],
        env_profile: Option<&str>,
        command: &str,
        config_vars: &BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let manifest = Self::load(path)?;
        let selected = resolve_profile_selection(
            cli_profiles,
            env_profile,
            manifest.default_profile.as_deref(),
        )?;
        let root = manifest.default_project_root();
        let context = ConfigContext::new(command, &selected, &root, config_vars);
        manifest.effective_with_profiles_and_context(&selected, &context)
    }

    /// Names of all project profiles defined by this manifest.
    pub fn profile_names(&self) -> Vec<&str> {
        self.profiles.keys().map(String::as_str).collect()
    }

    fn set_base_dependency(&mut self, key: &str, spec: &DepSpec) {
        self.dependencies.insert(key.to_string(), spec.clone());
        let dependencies = self
            .base_overlay
            .entry("dependencies".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let Some(table) = dependencies.as_table_mut() {
            table.insert(key.to_string(), dep_spec_to_toml(spec));
        }
    }

    fn remove_base_dependency(&mut self, key: &str) -> bool {
        let removed = self.dependencies.remove(key).is_some();
        if let Some(toml::Value::Table(table)) = self.base_overlay.get_mut("dependencies") {
            table.remove(key);
        }
        removed
    }

    /// Root `[profile] default` selector, if any.
    pub fn default_profile(&self) -> Option<&str> {
        self.default_profile.as_deref()
    }

    /// Source path of a profile defined in `lt.profiles/<name>.lt`, if any.
    pub fn profile_lt_path(&self, name: &str) -> Option<&Path> {
        match &self.profiles.get(name)?.source {
            ProfileSource::LtFile(path) => Some(path.as_path()),
            ProfileSource::Inline | ProfileSource::File(_) => None,
        }
    }

    /// Root path derived from the manifest file, made absolute and normalized.
    fn default_project_root(&self) -> String {
        let base = self
            .source_path
            .as_deref()
            .and_then(Path::parent)
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        absolute_path(base).display().to_string()
    }

    /// Apply selected project profiles on top of the base manifest config,
    /// evaluating the root `lt.config.lt` overlay last with a default context.
    pub fn effective_with_profiles(&self, selected: &[String]) -> Result<Self, String> {
        let root = self.default_project_root();
        let context = ConfigContext::new("", selected, &root, &BTreeMap::new());
        self.effective_with_profiles_and_context(selected, &context)
    }

    /// Apply selected project profiles and then the root `lt.config.lt` overlay
    /// with an explicit [`ConfigContext`].
    pub fn effective_with_profiles_and_context(
        &self,
        selected: &[String],
        context: &ConfigContext,
    ) -> Result<Self, String> {
        for name in selected {
            validate_profile_name(name)?;
        }
        let eval_context = self.normalized_config_context(selected, context);
        let mut overlay = self.overlay_with_profiles(selected, &eval_context)?;
        self.apply_config_overlay(&mut overlay, &eval_context)?;
        self.manifest_from_overlay(overlay)
    }

    fn normalized_config_context(
        &self,
        selected: &[String],
        context: &ConfigContext,
    ) -> ConfigContext {
        let mut eval_context = context.clone();
        if eval_context.profiles.is_empty() && !selected.is_empty() {
            eval_context.profiles = selected.to_vec();
        }
        if eval_context.profile.is_empty() {
            eval_context.profile = eval_context.profiles.last().cloned().unwrap_or_default();
        }
        if eval_context.project_root.is_empty() {
            eval_context.project_root = self.default_project_root();
        }
        eval_context
    }

    fn overlay_with_profiles(
        &self,
        selected: &[String],
        context: &ConfigContext,
    ) -> Result<toml::Table, String> {
        for name in selected {
            validate_profile_name(name)?;
        }
        let order = self.resolve_profile_order(selected)?;
        let mut overlay = self.base_overlay.clone();
        for name in &order {
            let layer = self
                .profiles
                .get(name)
                .expect("resolved profile must exist");
            match &layer.source {
                ProfileSource::LtFile(path) => {
                    let raw = config_overlay::evaluate_profile_overlay(path, context)?;
                    let subject = format!("project profile `{name}`");
                    let evaluated = parse_profile_layer(
                        &subject,
                        &toml::Value::Table(raw),
                        ProfileSource::LtFile(path.clone()),
                        &path.display().to_string(),
                    )
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                    deep_merge_table(&mut overlay, &evaluated.overlay);
                    apply_remove_paths(&mut overlay, &evaluated.remove_paths, &subject)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                }
                _ => {
                    deep_merge_table(&mut overlay, &layer.overlay);
                    apply_remove_paths(
                        &mut overlay,
                        &layer.remove_paths,
                        &format!("project profile `{name}`"),
                    )?;
                }
            }
        }
        Ok(overlay)
    }

    fn apply_config_overlay(
        &self,
        overlay: &mut toml::Table,
        context: &ConfigContext,
    ) -> Result<BTreeSet<String>, String> {
        let mut dependency_keys = BTreeSet::new();
        let config_path = self
            .source_path
            .as_deref()
            .and_then(Path::parent)
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .join("lt.config.lt");
        if !config_path.is_file() {
            return Ok(dependency_keys);
        }
        let raw = config_overlay::evaluate_config_overlay(&config_path, context)?;
        let label = config_path.display().to_string();
        let layer = parse_profile_layer(
            "config overlay",
            &toml::Value::Table(raw),
            ProfileSource::File(config_path.clone()),
            &label,
        )
        .map_err(|error| format!("{label}: {error}"))?;
        if let Some(toml::Value::Table(dependencies)) = layer.overlay.get("dependencies") {
            dependency_keys.extend(dependencies.keys().cloned());
        }
        deep_merge_table(overlay, &layer.overlay);
        apply_remove_paths(overlay, &layer.remove_paths, "config overlay")
            .map_err(|error| format!("{label}: {error}"))?;
        Ok(dependency_keys)
    }

    fn manifest_from_overlay(&self, overlay: toml::Table) -> Result<Self, String> {
        let mut root = toml::Table::new();
        if let Some(package) = &self.package {
            let mut table = toml::Table::new();
            table.insert(
                "name".to_string(),
                toml::Value::String(package.name.clone()),
            );
            table.insert(
                "version".to_string(),
                toml::Value::String(package.version.clone()),
            );
            table.insert(
                "license".to_string(),
                toml::Value::String(package.license.clone()),
            );
            root.insert("package".to_string(), toml::Value::Table(table));
        }
        if let Some(workspace) = &self.workspace {
            let members = workspace
                .members
                .iter()
                .map(|member| toml::Value::String(member.clone()))
                .collect();
            let mut table = toml::Table::new();
            table.insert("members".to_string(), toml::Value::Array(members));
            root.insert("workspace".to_string(), toml::Value::Table(table));
        }
        for (key, value) in &overlay {
            root.insert(key.clone(), value.clone());
        }
        let mut manifest = Self::parse_table(&root, self.allow_native, self.allow_scripts)?;
        manifest.profiles = self.profiles.clone();
        manifest.default_profile = self.default_profile.clone();
        manifest.base_overlay = overlay;
        manifest.source_path = self.source_path.clone();
        Ok(manifest)
    }

    fn resolve_profile_order(&self, selected: &[String]) -> Result<Vec<String>, String> {
        for name in selected {
            if !self.profiles.contains_key(name) {
                let mut defined: Vec<&str> = self.profile_names();
                defined.sort_unstable();
                let suffix = if defined.is_empty() {
                    "no project profiles are defined".to_string()
                } else {
                    format!("defined project profiles: {}", defined.join(", "))
                };
                return Err(format!("unknown project profile `{name}` ({suffix})"));
            }
        }
        let mut states: BTreeMap<String, u8> = BTreeMap::new();
        let mut order = Vec::new();
        for name in selected {
            visit_profile(
                name,
                &self.profiles,
                &mut states,
                &mut Vec::new(),
                &mut order,
            )?;
        }
        Ok(order)
    }

    fn validate_profile_graph(&self) -> Result<(), String> {
        let mut states: BTreeMap<String, u8> = BTreeMap::new();
        let names: Vec<String> = self.profiles.keys().cloned().collect();
        for name in &names {
            visit_profile(
                name,
                &self.profiles,
                &mut states,
                &mut Vec::new(),
                &mut Vec::new(),
            )?;
        }
        Ok(())
    }

    fn validate_default_profile(&self) -> Result<(), String> {
        if self.workspace.is_some() {
            // Workspace roots defer default-profile existence to workspace
            // composition, where root and member profile names are both known.
            return Ok(());
        }
        if let Some(default) = &self.default_profile {
            if !self.profiles.contains_key(default) {
                return Err(format!(
                    "`profile.default` names unknown project profile `{default}`"
                ));
            }
        }
        Ok(())
    }

    /// Provider argv for a native package and target, if configured.
    pub fn provider(&self, package: &NativePackageId, target: &str) -> Option<&[String]> {
        self.native.get(package)?.get(target)
    }

    /// Provider command for a native package and target, if configured.
    pub fn provider_command(
        &self,
        package: &NativePackageId,
        target: &str,
    ) -> Option<&NativeProviderCommand> {
        self.native.get(package)?.command(target)
    }

    /// Load the `[native]` declarations a dependency publishes for its own
    /// packages. Dependency-prefixed entries are that project's own root
    /// provider configuration (for its dependencies), not declarations for its
    /// consumers, and are ignored. Local declarations must leave `cwd` at
    /// `"root"`/omitted and `managed` false/omitted, and every key must name a
    /// native package declared in the dependency's `.lt` files.
    pub fn load_dependency_native_providers(
        path: &Path,
    ) -> Result<BTreeMap<NativePackageId, NativeProvider>, String> {
        let manifest = Self::load_with_config(path, true, false, false)?;
        let root = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut providers = BTreeMap::new();
        for (id, provider) in manifest.native {
            if id.dependency.is_some() {
                continue;
            }
            for (target, command) in provider.iter() {
                if command.cwd != NativeCwd::Root || command.managed {
                    return Err(format!(
                        "`{}`: dependency `[native.\"{id}\"]` target `{target}` must not set `cwd = \"dependency\"` or `managed = true`",
                        path.display()
                    ));
                }
            }
            providers.insert(id, provider);
        }
        validate_native_provider_keys(root, path, providers.keys())?;
        Ok(providers)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut out = String::from("# Generated by `lt add`. Edit by hand if you prefer.\n");
        for comment in preserved_comment_lines(path) {
            out.push_str(&comment);
            out.push('\n');
        }
        out.push('\n');
        if let Some(package) = &self.package {
            out.push_str(&format!(
                "[package]\nname = \"{}\"\nversion = \"{}\"\nlicense = \"{}\"\n\n",
                escape(&package.name),
                escape(&package.version),
                escape(&package.license)
            ));
        }
        if let Some(workspace) = &self.workspace {
            let members = workspace
                .members
                .iter()
                .map(|member| format!("\"{}\"", escape(member)))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("[workspace]\nmembers = [{members}]\n\n"));
        }
        if self.build.out.is_some()
            || self.build.target.is_some()
            || !self.build.packages.is_empty()
        {
            out.push_str("[build]\n");
            if let Some(out_dir) = &self.build.out {
                out.push_str(&format!("out = \"{}\"\n", escape(out_dir)));
            }
            if let Some(target) = &self.build.target {
                out.push_str(&format!("target = \"{}\"\n", escape(target)));
            }
            out.push('\n');
            if !self.build.packages.is_empty() {
                out.push_str("[build.packages]\n");
                for (entry, target) in &self.build.packages {
                    out.push_str(&format!("{} = \"{}\"\n", toml_key(entry), escape(target)));
                }
                out.push('\n');
            }
        }
        if let Some(default) = &self.default_profile {
            out.push_str(&format!("[profile]\ndefault = \"{}\"\n\n", escape(default)));
        }
        if self.api.boundary != BoundaryMode::Convert {
            out.push_str(&format!(
                "[api]\nboundary = \"{}\"\n\n",
                self.api.boundary.name()
            ));
        }
        if !self.scripts.is_empty() {
            out.push_str("[scripts]\n");
            for (name, script) in &self.scripts {
                let rendered = script
                    .argv
                    .iter()
                    .map(|arg| format!("\"{}\"", escape(arg)))
                    .collect::<Vec<_>>()
                    .join(", ");
                if script.cwd.is_none() && script.description.is_none() {
                    out.push_str(&format!("{} = [{rendered}]\n", toml_key(name)));
                } else {
                    let mut fields = vec![format!("argv = [{rendered}]")];
                    if let Some(cwd) = &script.cwd {
                        fields.push(format!("cwd = \"{}\"", escape(cwd)));
                    }
                    if let Some(description) = &script.description {
                        fields.push(format!("description = \"{}\"", escape(description)));
                    }
                    out.push_str(&format!(
                        "{} = {{ {} }}\n",
                        toml_key(name),
                        fields.join(", ")
                    ));
                }
            }
            out.push('\n');
        }
        for (package, provider) in &self.native {
            out.push_str(&format!("[native.\"{}\"]\n", escape(&package.to_string())));
            for (target, command) in provider.iter() {
                let rendered = command
                    .argv
                    .iter()
                    .map(|arg| format!("\"{}\"", escape(arg)))
                    .collect::<Vec<_>>()
                    .join(", ");
                if command.cwd == NativeCwd::Root && !command.managed {
                    out.push_str(&format!("{target} = [{rendered}]\n"));
                } else {
                    let mut fields = vec![format!("argv = [{rendered}]")];
                    if command.cwd == NativeCwd::Dependency {
                        fields.push("cwd = \"dependency\"".to_string());
                    }
                    if command.managed {
                        fields.push("managed = true".to_string());
                    }
                    out.push_str(&format!("{target} = {{ {} }}\n", fields.join(", ")));
                }
            }
            out.push('\n');
        }
        out.push_str("[dependencies]\n");
        for (key, spec) in &self.dependencies {
            out.push_str(&format!("{key} = {{ "));
            let mut fields: Vec<String> = Vec::new();
            if let Some(git) = &spec.git {
                fields.push(format!("git = \"{}\"", escape(git)));
            }
            if let Some(path) = &spec.path {
                fields.push(format!("path = \"{}\"", escape(path)));
            }
            if let Some(registry) = &spec.registry {
                fields.push(format!("registry = \"{}\"", escape(registry)));
            }
            if let Some(version) = &spec.version {
                fields.push(format!("version = \"{}\"", escape(version)));
            }
            if let Some(root) = &spec.root {
                fields.push(format!("root = \"{}\"", escape(root)));
            }
            out.push_str(&fields.join(", "));
            out.push_str(" }\n");
        }
        for (name, layer) in &self.profiles {
            if !matches!(layer.source, ProfileSource::Inline) {
                continue;
            }
            out.push('\n');
            out.push_str(&format!("[profiles.{}]\n", toml_key(name)));
            if !layer.extends.is_empty() {
                let extends = layer
                    .extends
                    .iter()
                    .map(|parent| format!("\"{}\"", escape(parent)))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("extends = [{extends}]\n"));
            }
            if !layer.remove.is_empty() {
                let remove = layer
                    .remove
                    .iter()
                    .map(|path| format!("\"{}\"", escape(path)))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("remove = [{remove}]\n"));
            }
            render_profile_sections(
                layer,
                |section| format!("profiles.{}.{}", toml_key(name), section),
                &mut out,
            );
        }
        std::fs::write(path, out).map_err(|error| format!("{}: {error}", path.display()))
    }
}

fn is_script_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| {
        ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == ':' || ch == '-'
    })
}

fn toml_key(key: &str) -> String {
    if !key.is_empty()
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        key.to_string()
    } else {
        format!("\"{}\"", escape(key))
    }
}

fn toml_inline_value(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => format!("\"{}\"", escape(text)),
        toml::Value::Integer(value) => value.to_string(),
        toml::Value::Float(value) => value.to_string(),
        toml::Value::Boolean(value) => value.to_string(),
        toml::Value::Datetime(value) => value.to_string(),
        toml::Value::Array(values) => {
            let rendered = values
                .iter()
                .map(toml_inline_value)
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{rendered}]")
        }
        toml::Value::Table(table) => {
            let rendered = table
                .iter()
                .map(|(key, value)| format!("{} = {}", toml_key(key), toml_inline_value(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{ {rendered} }}")
        }
    }
}

fn render_toml_table(prefix: &str, table: &toml::Table, out: &mut String) {
    let mut scalars = Vec::new();
    let mut subtables = Vec::new();
    for (key, value) in table {
        match value {
            toml::Value::Table(child) => subtables.push((key, child)),
            _ => scalars.push((key, value)),
        }
    }
    if !scalars.is_empty() || subtables.is_empty() {
        out.push_str(&format!("[{prefix}]\n"));
        for (key, value) in scalars {
            out.push_str(&format!(
                "{} = {}\n",
                toml_key(key),
                toml_inline_value(value)
            ));
        }
        out.push('\n');
    }
    for (key, child) in subtables {
        let prefix = format!("{prefix}.{}", toml_key(key));
        render_toml_table(&prefix, child, out);
    }
}

fn render_profile_sections(
    layer: &ProfileLayer,
    prefix: impl Fn(&str) -> String,
    out: &mut String,
) {
    for section in ["build", "dependencies", "native", "scripts", "api"] {
        if let Some(toml::Value::Table(table)) = layer.overlay.get(section) {
            let prefix = prefix(section);
            if section == "dependencies" {
                render_dependency_section(&prefix, table, out);
            } else {
                render_toml_table(&prefix, table, out);
            }
        }
    }
}

fn render_dependency_section(prefix: &str, table: &toml::Table, out: &mut String) {
    out.push_str(&format!("[{prefix}]\n"));
    for (key, value) in table {
        if let Some(spec) = value.as_table() {
            let mut fields: Vec<String> = Vec::new();
            for field in ["git", "path", "registry", "version", "root"] {
                if let Some(value) = spec.get(field) {
                    fields.push(format!("{field} = {}", toml_inline_value(value)));
                }
            }
            out.push_str(&format!(
                "{} = {{ {} }}\n",
                toml_key(key),
                fields.join(", ")
            ));
        } else {
            out.push_str(&format!(
                "{} = {}\n",
                toml_key(key),
                toml_inline_value(value)
            ));
        }
    }
    out.push('\n');
}

fn dep_spec_to_toml(spec: &DepSpec) -> toml::Value {
    let mut table = toml::Table::new();
    let fields = [
        ("git", &spec.git),
        ("path", &spec.path),
        ("registry", &spec.registry),
        ("version", &spec.version),
        ("root", &spec.root),
    ];
    for (field, value) in fields {
        if let Some(value) = value {
            table.insert(field.to_string(), toml::Value::String(value.clone()));
        }
    }
    toml::Value::Table(table)
}

fn preserved_comment_lines(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with('#')
                && !trimmed.starts_with("# Generated by `lt add`")
                && !trimmed.starts_with("# Generated by lt.")
        })
        .map(str::to_string)
        .collect()
}

fn save_profile_layer(path: &Path, layer: &ProfileLayer) -> Result<(), String> {
    let comments = preserved_comment_lines(path);
    let mut out = String::new();
    for comment in &comments {
        out.push_str(comment);
        out.push('\n');
    }
    if !comments.is_empty() {
        out.push('\n');
    }
    if !layer.extends.is_empty() {
        let extends = layer
            .extends
            .iter()
            .map(|parent| format!("\"{}\"", escape(parent)))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("extends = [{extends}]\n"));
    }
    if !layer.remove.is_empty() {
        let remove = layer
            .remove
            .iter()
            .map(|path| format!("\"{}\"", escape(path)))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("remove = [{remove}]\n"));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    render_profile_sections(layer, |section| section.to_string(), &mut out);
    std::fs::write(path, out).map_err(|error| format!("{}: {error}", path.display()))
}

fn parse_scripts(raw: Option<toml::Value>) -> Result<BTreeMap<String, Script>, String> {
    let Some(raw) = raw else {
        return Ok(BTreeMap::new());
    };
    let table = raw
        .as_table()
        .ok_or_else(|| "`[scripts]` must be a table of scripts".to_string())?;
    let mut scripts = BTreeMap::new();
    for (name, value) in table {
        if !is_script_name(name) {
            return Err(format!(
                "invalid `[scripts]` script name `{name}`: script names must match [a-z][a-z0-9:_-]*"
            ));
        }
        scripts.insert(name.clone(), parse_script(name, value)?);
    }
    Ok(scripts)
}

fn parse_script(name: &str, value: &toml::Value) -> Result<Script, String> {
    match value {
        toml::Value::Array(_) => Ok(Script {
            argv: parse_script_argv(name, value, false)?,
            cwd: None,
            description: None,
        }),
        toml::Value::String(_) => Err(format!(
            "`[scripts.{name}]` must be an argv array, not a bare string command"
        )),
        toml::Value::Table(table) => {
            for field in table.keys() {
                if !matches!(field.as_str(), "argv" | "cwd" | "description") {
                    return Err(format!(
                        "`[scripts.{name}]` has unknown field `{field}`; expected `argv`, `cwd`, or `description`"
                    ));
                }
            }
            let argv_value = table.get("argv").ok_or_else(|| {
                format!("`[scripts.{name}]` table requires an `argv` array")
            })?;
            let argv = parse_script_argv(name, argv_value, true)?;
            let cwd = match table.get("cwd") {
                None => None,
                Some(toml::Value::String(value)) => {
                    if value.trim().is_empty() {
                        return Err(format!("`[scripts.{name}]` `cwd` must not be empty"));
                    }
                    if !is_portable_relative_script_cwd(value) {
                        return Err(format!(
                            "`[scripts.{name}]` `cwd` must be a relative path, found `{value}`"
                        ));
                    }
                    Some(value.clone())
                }
                Some(other) => {
                    return Err(format!(
                        "`[scripts.{name}]` `cwd` must be a string, found {other}"
                    ));
                }
            };
            let description = match table.get("description") {
                None => None,
                Some(toml::Value::String(value)) => Some(value.clone()),
                Some(other) => {
                    return Err(format!(
                        "`[scripts.{name}]` `description` must be a string, found {other}"
                    ));
                }
            };
            Ok(Script {
                argv,
                cwd,
                description,
            })
        }
        _ => Err(format!(
            "`[scripts.{name}]` must be an argv array or a table with `argv`, `cwd`, and `description`"
        )),
    }
}

fn is_portable_relative_script_cwd(value: &str) -> bool {
    let bytes = value.as_bytes();
    if value.starts_with('/') || value.starts_with('\\') {
        return false;
    }
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    let path = Path::new(value);
    !path.is_absolute()
        && !path.has_root()
        && !path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
}

fn parse_script_argv(
    name: &str,
    value: &toml::Value,
    in_table: bool,
) -> Result<Vec<String>, String> {
    let label = if in_table { " `argv`" } else { "" };
    let array = match value {
        toml::Value::Array(array) => array,
        toml::Value::String(_) => {
            return Err(format!(
                "`[scripts.{name}]`{label} must be an argv array, not a bare string command"
            ));
        }
        _ => {
            return Err(format!(
                "`[scripts.{name}]`{label} must be an argv array of non-empty strings"
            ));
        }
    };
    if array.is_empty() {
        return Err(format!("`[scripts.{name}]`{label} must not be empty"));
    }
    let mut argv = Vec::with_capacity(array.len());
    for (index, value) in array.iter().enumerate() {
        match value {
            toml::Value::String(arg) if arg.is_empty() => {
                return Err(format!(
                    "`[scripts.{name}]`{label} argv[{index}] must not be empty"
                ));
            }
            toml::Value::String(arg) => argv.push(arg.clone()),
            _ => {
                return Err(format!(
                    "`[scripts.{name}]`{label} argv[{index}] must be a string"
                ));
            }
        }
    }
    Ok(argv)
}

fn parse_native_providers(
    raw: Option<toml::Value>,
) -> Result<BTreeMap<NativePackageId, NativeProvider>, String> {
    let Some(raw) = raw else {
        return Ok(BTreeMap::new());
    };
    let table = raw
        .as_table()
        .ok_or_else(|| "`[native]` must be a table of package providers".to_string())?;
    let mut providers = BTreeMap::new();
    for (key, value) in table {
        let id = NativePackageId::parse(key)
            .map_err(|error| format!("invalid `[native]` package identity `{key}`: {error}"))?;
        let entries = value.as_table().ok_or_else(|| {
            format!("`[native.\"{key}\"]` must map target names to argv arrays or provider tables")
        })?;
        let mut provider = NativeProvider::default();
        for (target, value) in entries {
            if !NATIVE_TARGETS.contains(&target.as_str()) {
                return Err(format!(
                    "`[native.\"{key}\"]` has unknown target `{target}`; expected one of {}",
                    NATIVE_TARGETS.join(", ")
                ));
            }
            let command = parse_native_command(&id, key, target, value)?;
            provider.commands.insert(target.clone(), command);
        }
        if providers.insert(id.clone(), provider).is_some() {
            return Err(format!("duplicate `[native]` provider for `{id}`"));
        }
    }
    Ok(providers)
}

fn parse_native_command(
    id: &NativePackageId,
    key: &str,
    target: &str,
    value: &toml::Value,
) -> Result<NativeProviderCommand, String> {
    match value {
        toml::Value::Array(_) => {
            let argv = parse_native_argv_array(key, target, value)?;
            Ok(NativeProviderCommand {
                argv,
                cwd: NativeCwd::Root,
                managed: false,
            })
        }
        toml::Value::String(_) => Err(format!(
            "`[native.\"{key}\"]` target `{target}` must be an argv array, not a bare string command"
        )),
        toml::Value::Table(table) => {
            for field in table.keys() {
                if !matches!(field.as_str(), "argv" | "cwd" | "managed") {
                    return Err(format!(
                        "`[native.\"{key}\"]` target `{target}` must be an argv array or a provider table with `argv`, `cwd`, and `managed` (unknown field `{field}`)"
                    ));
                }
            }
            let argv_value = table.get("argv").ok_or_else(|| {
                format!(
                    "`[native.\"{key}\"]` target `{target}` provider table requires an argv array"
                )
            })?;
            let argv = parse_native_argv_array_value(key, target, "argv", argv_value)?;
            let cwd = match table.get("cwd") {
                None => NativeCwd::Root,
                Some(toml::Value::String(value)) => match value.as_str() {
                    "root" => NativeCwd::Root,
                    "dependency" => NativeCwd::Dependency,
                    other => {
                        return Err(format!(
                            "`[native.\"{key}\"]` target `{target}` cwd must be `root` or `dependency`, found `{other}`"
                        ));
                    }
                },
                Some(other) => {
                    return Err(format!(
                        "`[native.\"{key}\"]` target `{target}` cwd must be `root` or `dependency`, found {other}"
                    ));
                }
            };
            let managed = match table.get("managed") {
                None => false,
                Some(toml::Value::Boolean(value)) => *value,
                Some(other) => {
                    return Err(format!(
                        "`[native.\"{key}\"]` target `{target}` managed must be a boolean, found {other}"
                    ));
                }
            };
            if cwd == NativeCwd::Dependency && id.dependency.is_none() {
                return Err(format!(
                    "`[native.\"{key}\"]` target `{target}` cannot use cwd `dependency` for a root package; cwd `dependency` requires a `<dependency>/<package>` key"
                ));
            }
            Ok(NativeProviderCommand {
                argv,
                cwd,
                managed,
            })
        }
        _ => Err(format!(
            "`[native.\"{key}\"]` target `{target}` must be an argv array of non-empty strings"
        )),
    }
}

fn parse_native_argv_array(
    key: &str,
    target: &str,
    value: &toml::Value,
) -> Result<Vec<String>, String> {
    let array = match value {
        toml::Value::Array(array) => array,
        toml::Value::String(_) => {
            return Err(format!(
                "`[native.\"{key}\"]` target `{target}` must be an argv array, not a bare string command"
            ));
        }
        _ => {
            return Err(format!(
                "`[native.\"{key}\"]` target `{target}` must be an argv array of non-empty strings"
            ));
        }
    };
    parse_native_argv_elements(key, target, array)
}

fn parse_native_argv_array_value(
    key: &str,
    target: &str,
    field: &str,
    value: &toml::Value,
) -> Result<Vec<String>, String> {
    let array = match value {
        toml::Value::Array(array) => array,
        toml::Value::String(_) => {
            return Err(format!(
                "`[native.\"{key}\"]` target `{target}` `{field}` must be an argv array, not a bare string command"
            ));
        }
        _ => {
            return Err(format!(
                "`[native.\"{key}\"]` target `{target}` `{field}` must be an argv array of non-empty strings"
            ));
        }
    };
    parse_native_argv_elements(key, target, array)
}

fn parse_native_argv_elements(
    key: &str,
    target: &str,
    array: &[toml::Value],
) -> Result<Vec<String>, String> {
    if array.is_empty() {
        return Err(format!(
            "`[native.\"{key}\"]` target `{target}` argv must not be empty"
        ));
    }
    let mut argv = Vec::with_capacity(array.len());
    for (index, value) in array.iter().enumerate() {
        match value {
            toml::Value::String(arg) if arg.is_empty() => {
                return Err(format!(
                    "`[native.\"{key}\"]` target `{target}` argv[{index}] must not be empty"
                ));
            }
            toml::Value::String(arg) => argv.push(arg.clone()),
            _ => {
                return Err(format!(
                    "`[native.\"{key}\"]` target `{target}` argv[{index}] must be a string"
                ));
            }
        }
    }
    Ok(argv)
}

fn reject_unknown_fields(
    table: &toml::Table,
    allowed: &[&str],
    context: &str,
) -> Result<(), String> {
    for key in table.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!(
                "{context} has unknown field `{key}`; expected one of {}",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn validate_target_name(target: &str, context: &str) -> Result<(), String> {
    if matches!(target, "ts" | "py" | "go" | "c" | "rs") {
        Ok(())
    } else {
        Err(format!(
            "{context} has unknown target `{target}`; expected one of ts, py, go, c, rs"
        ))
    }
}

fn validate_entry_package_key(key: &str, context: &str) -> Result<(), String> {
    let mut parts = key.split('/');
    let first = parts.next().unwrap_or_default();
    let second = parts.next();
    let extra = parts.next().is_some();
    let valid = if extra {
        false
    } else if let Some(package) = second {
        is_dependency_key(first) && is_dependency_key(package) && first != "std" && package != "std"
    } else {
        is_dependency_key(first) && first != "std"
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "{context} entry `{key}` must be a package identity `<package>` or `<dependency>/<package>` (and not `std`)"
        ))
    }
}

fn validate_build_value(value: &toml::Value) -> Result<(), String> {
    let table = value
        .as_table()
        .ok_or_else(|| "`[build]` must be a table".to_string())?;
    reject_unknown_fields(table, &["out", "target", "packages"], "`[build]`")?;
    if let Some(out) = table.get("out") {
        let out = out
            .as_str()
            .ok_or_else(|| "`build.out` must be a string".to_string())?;
        validate_out(out)?;
    }
    if let Some(target) = table.get("target") {
        let target = target
            .as_str()
            .ok_or_else(|| "`build.target` must be a target string".to_string())?;
        validate_target_name(target, "`build.target`")?;
    }
    if let Some(packages) = table.get("packages") {
        let packages = packages
            .as_table()
            .ok_or_else(|| "`[build.packages]` must be a table".to_string())?;
        for (entry, target) in packages {
            validate_entry_package_key(entry, "`[build.packages]`")?;
            let target = target
                .as_str()
                .ok_or_else(|| format!("`build.packages.{entry}` must be a target string"))?;
            validate_target_name(target, &format!("`build.packages.{entry}`"))?;
        }
    }
    Ok(())
}

fn split_build_entry_identity(identity: &str) -> Result<(Option<String>, String), String> {
    let mut parts = identity.split('/');
    let first = parts.next().unwrap_or_default();
    let second = parts.next();
    if parts.next().is_some() {
        return Err(format!(
            "build entry `{identity}` must be a package identity `<package>` or `<dependency>/<package>` with names matching [a-z][a-z0-9_]*"
        ));
    }
    if first == "std" || second == Some("std") {
        return Err(format!(
            "build entry `{identity}`: `std` packages cannot be build entries"
        ));
    }
    match second {
        None => {
            if !is_dependency_key(first) {
                return Err(format!(
                    "build entry `{identity}` must be a package identity `<package>` or `<dependency>/<package>` with names matching [a-z][a-z0-9_]*"
                ));
            }
            Ok((None, first.to_string()))
        }
        Some(package) => {
            if !is_dependency_key(first) || !is_dependency_key(package) {
                return Err(format!(
                    "build entry `{identity}` must be a package identity `<package>` or `<dependency>/<package>` with names matching [a-z][a-z0-9_]*"
                ));
            }
            Ok((Some(first.to_string()), package.to_string()))
        }
    }
}

fn validate_build_config(build: &BuildConfig) -> Result<(), String> {
    if let Some(out) = &build.out {
        validate_out(out)?;
    }
    if let Some(target) = &build.target {
        validate_target_name(target, "`build.target`")?;
    }
    for (entry, target) in &build.packages {
        validate_entry_package_key(entry, "`[build.packages]`")?;
        validate_target_name(target, &format!("`build.packages.{entry}`"))?;
    }
    Ok(())
}

fn validate_api_value(value: &toml::Value) -> Result<(), String> {
    let table = value
        .as_table()
        .ok_or_else(|| "`[api]` must be a table".to_string())?;
    reject_unknown_fields(table, &["boundary"], "`[api]`")?;
    if let Some(boundary) = table.get("boundary") {
        let raw = boundary
            .as_str()
            .ok_or_else(|| "`api.boundary` must be a string".to_string())?;
        if BoundaryMode::from_name(raw).is_none() {
            return Err(format!(
                "`api.boundary` must be `convert` or `trap`, found `{raw}`"
            ));
        }
    }
    Ok(())
}

fn dep_spec_from_table(table: &toml::Table, key: &str) -> Result<DepSpec, String> {
    let string_field = |field: &str| -> Result<Option<String>, String> {
        match table.get(field) {
            None => Ok(None),
            Some(toml::Value::String(value)) => Ok(Some(value.clone())),
            Some(other) => Err(format!(
                "dependency `{key}` field `{field}` must be a string, found {other}"
            )),
        }
    };
    Ok(DepSpec {
        git: string_field("git")?,
        path: string_field("path")?,
        registry: string_field("registry")?,
        version: string_field("version")?,
        root: string_field("root")?,
    })
}

fn validate_dependency_table(table: &toml::Table, context: &str) -> Result<(), String> {
    for (key, value) in table {
        let spec_table = value
            .as_table()
            .ok_or_else(|| format!("{context}: dependency `{key}` must be a table"))?;
        reject_unknown_fields(
            spec_table,
            &["git", "path", "registry", "version", "root"],
            &format!("{context} dependency `{key}`"),
        )?;
        let spec = dep_spec_from_table(spec_table, key)?;
        validate_spec(key, &spec)?;
    }
    Ok(())
}

fn validate_manifest_table(root: &toml::Table) -> Result<(), String> {
    reject_unknown_fields(
        root,
        &[
            "package",
            "workspace",
            "dependencies",
            "native",
            "scripts",
            "build",
            "api",
            "profiles",
            "profile",
        ],
        "`lt.toml`",
    )?;
    if let Some(package) = root.get("package") {
        let table = package
            .as_table()
            .ok_or_else(|| "`[package]` must be a table".to_string())?;
        reject_unknown_fields(table, &["name", "version", "license"], "`[package]`")?;
    }
    if let Some(workspace) = root.get("workspace") {
        let table = workspace
            .as_table()
            .ok_or_else(|| "`[workspace]` must be a table".to_string())?;
        reject_unknown_fields(table, &["members"], "`[workspace]`")?;
    }
    if let Some(dependencies) = root.get("dependencies") {
        let table = dependencies
            .as_table()
            .ok_or_else(|| "`[dependencies]` must be a table".to_string())?;
        validate_dependency_table(table, "`[dependencies]`")?;
    }
    if let Some(build) = root.get("build") {
        validate_build_value(build)?;
    }
    if let Some(api) = root.get("api") {
        validate_api_value(api)?;
    }
    Ok(())
}

fn parse_profile_selector(root: &toml::Table) -> Result<Option<String>, String> {
    let Some(value) = root.get("profile") else {
        return Ok(None);
    };
    let table = value
        .as_table()
        .ok_or_else(|| "`[profile]` must be a table".to_string())?;
    reject_unknown_fields(table, &["default"], "`[profile]`")?;
    match table.get("default") {
        None => Ok(None),
        Some(toml::Value::String(default)) => {
            validate_profile_name(default)?;
            Ok(Some(default.clone()))
        }
        Some(other) => Err(format!(
            "`profile.default` must be a profile name string, found {other}"
        )),
    }
}

fn extract_base_overlay(root: &toml::Table) -> toml::Table {
    let mut overlay = toml::Table::new();
    for section in ["build", "dependencies", "native", "scripts", "api"] {
        if let Some(value) = root.get(section) {
            overlay.insert(section.to_string(), value.clone());
        }
    }
    overlay
}

fn parse_inline_profiles(root: &toml::Table) -> Result<BTreeMap<String, ProfileLayer>, String> {
    let Some(value) = root.get("profiles") else {
        return Ok(BTreeMap::new());
    };
    let table = value
        .as_table()
        .ok_or_else(|| "`[profiles]` must be a table of project profiles".to_string())?;
    let mut profiles = BTreeMap::new();
    for (name, value) in table {
        validate_profile_name(name)?;
        let subject = format!("project profile `{name}`");
        let layer = parse_profile_layer(&subject, value, ProfileSource::Inline, "`lt.toml`")?;
        profiles.insert(name.clone(), layer);
    }
    Ok(profiles)
}

fn parse_profile_layer(
    subject: &str,
    value: &toml::Value,
    source: ProfileSource,
    context: &str,
) -> Result<ProfileLayer, String> {
    let table = value
        .as_table()
        .ok_or_else(|| format!("{subject} in {context} must be a table of config sections"))?;
    for key in table.keys() {
        match key.as_str() {
            "extends" | "remove" | "build" | "dependencies" | "native" | "scripts" | "api" => {}
            "package" | "workspace" => {
                return Err(format!(
                    "{subject} cannot override identity section `[{key}]`"
                ));
            }
            other => {
                return Err(format!(
                    "{subject} has unknown field `{other}`; expected extends, remove, build, dependencies, native, scripts, or api"
                ));
            }
        }
    }
    let extends = match table.get("extends") {
        None => Vec::new(),
        Some(toml::Value::String(parent)) => vec![parent.clone()],
        Some(toml::Value::Array(parents)) => {
            let mut out = Vec::new();
            for parent in parents {
                let parent = parent.as_str().ok_or_else(|| {
                    format!("{subject} `extends` entries must be profile name strings")
                })?;
                out.push(parent.to_string());
            }
            out
        }
        Some(other) => {
            return Err(format!(
                "{subject} `extends` must be a profile name or array of profile names, found {other}"
            ));
        }
    };
    for parent in &extends {
        validate_profile_name(parent)
            .map_err(|error| format!("{subject} extends invalid name: {error}"))?;
    }
    let mut remove = Vec::new();
    let mut remove_paths = Vec::new();
    match table.get("remove") {
        None => {}
        Some(toml::Value::Array(paths)) => {
            for (index, raw) in paths.iter().enumerate() {
                let raw = raw.as_str().ok_or_else(|| {
                    format!("{subject} `remove[{index}]` must be a dotted path string")
                })?;
                let segments = parse_dotted_path(raw)
                    .map_err(|error| format!("{subject} has invalid remove path: {error}"))?;
                if matches!(
                    segments.first().map(String::as_str),
                    Some("package" | "workspace")
                ) {
                    return Err(format!("{subject} cannot remove identity path `{raw}`"));
                }
                remove.push(raw.to_string());
                remove_paths.push(segments);
            }
        }
        Some(other) => {
            return Err(format!(
                "{subject} `remove` must be an array of dotted path strings, found {other}"
            ));
        }
    }
    let mut overlay = toml::Table::new();
    for section in ["build", "dependencies", "native", "scripts", "api"] {
        let Some(value) = table.get(section) else {
            continue;
        };
        let section_table = value
            .as_table()
            .ok_or_else(|| format!("{subject} section `[{section}]` must be a table"))?;
        match section {
            "build" => validate_build_value(value)?,
            "dependencies" => {
                validate_dependency_table(section_table, &format!("{subject} `[dependencies]`"))?
            }
            "native" => {
                parse_native_providers(Some(value.clone()))
                    .map_err(|error| format!("{subject}: {error}"))?;
            }
            "scripts" => {
                parse_scripts(Some(value.clone()))
                    .map_err(|error| format!("{subject}: {error}"))?;
            }
            "api" => validate_api_value(value)?,
            _ => unreachable!(),
        }
        overlay.insert(section.to_string(), value.clone());
    }
    let mut set_paths = Vec::new();
    collect_set_paths(&overlay, &mut Vec::new(), &mut set_paths);
    for (raw, remove_path) in remove.iter().zip(remove_paths.iter()) {
        for set_path in &set_paths {
            if path_is_prefix(remove_path, set_path) || path_is_prefix(set_path, remove_path) {
                return Err(format!(
                    "{subject} sets and removes the same path `{raw}` in one layer"
                ));
            }
        }
    }
    Ok(ProfileLayer {
        extends,
        remove,
        remove_paths,
        overlay,
        source,
    })
}

fn collect_set_paths(table: &toml::Table, prefix: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    for (key, value) in table {
        prefix.push(key.clone());
        match value {
            toml::Value::Table(child) if !child.is_empty() => {
                collect_set_paths(child, prefix, out);
            }
            toml::Value::Table(_) => {}
            _ => out.push(prefix.clone()),
        }
        prefix.pop();
    }
}

fn path_is_prefix(prefix: &[String], path: &[String]) -> bool {
    path.len() >= prefix.len() && path[..prefix.len()] == *prefix
}

fn discover_profile_files(manifest_path: &Path) -> Result<Vec<(String, ProfileLayer)>, String> {
    let base = manifest_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let profiles_dir = base.join("lt.profiles");
    if !profiles_dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = std::fs::read_dir(&profiles_dir)
        .map_err(|error| format!("{}: {error}", profiles_dir.display()))?;
    let mut entries: Vec<_> = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("{}: {error}", profiles_dir.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    let mut out = Vec::new();
    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !file_type.is_file() {
            continue;
        }
        let extension = path.extension().and_then(|ext| ext.to_str());
        if !matches!(extension, Some("toml") | Some("lt")) {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| format!("{}: profile file name is not valid UTF-8", path.display()))?;
        validate_profile_name(name).map_err(|error| format!("{}: {error}", path.display()))?;
        if extension == Some("lt") {
            out.push((
                name.to_string(),
                ProfileLayer {
                    extends: Vec::new(),
                    remove: Vec::new(),
                    remove_paths: Vec::new(),
                    overlay: toml::Table::new(),
                    source: ProfileSource::LtFile(path.clone()),
                },
            ));
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: toml::Value = toml::from_str(&text).map_err(|error| {
            format!("{}: invalid project profile file: {error}", path.display())
        })?;
        let subject = format!("project profile `{name}`");
        let layer = parse_profile_layer(
            &subject,
            &value,
            ProfileSource::File(path.clone()),
            &path.display().to_string(),
        )?;
        out.push((name.to_string(), layer));
    }
    Ok(out)
}

fn parse_dotted_path(path: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = path.chars().collect();
    if chars.is_empty() {
        return Err("dotted path must not be empty".to_string());
    }
    let mut index = 0;
    let mut segments = Vec::new();
    loop {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            return Err(format!("dotted path `{path}` has an empty segment"));
        }
        let segment = if chars[index] == '"' {
            let mut raw = String::from("\"");
            index += 1;
            let mut escaped = false;
            let mut closed = false;
            while index < chars.len() {
                let ch = chars[index];
                raw.push(ch);
                index += 1;
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                    continue;
                }
                if ch == '"' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(format!(
                    "dotted path `{path}` has an unterminated string segment"
                ));
            }
            let parsed: toml::Value = toml::from_str(&format!("v = {raw}")).map_err(|error| {
                format!("dotted path `{path}` has invalid quoted segment: {error}")
            })?;
            parsed
                .get("v")
                .and_then(|value| value.as_str())
                .ok_or_else(|| format!("dotted path `{path}` has invalid quoted segment"))?
                .to_string()
        } else if chars[index] == '\'' {
            let mut raw = String::from("'");
            index += 1;
            let mut closed = false;
            while index < chars.len() {
                let ch = chars[index];
                raw.push(ch);
                index += 1;
                if ch == '\'' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(format!(
                    "dotted path `{path}` has an unterminated literal segment"
                ));
            }
            raw[1..raw.len() - 1].to_string()
        } else {
            let start = index;
            while index < chars.len() && chars[index] != '.' && !chars[index].is_whitespace() {
                index += 1;
            }
            let segment: String = chars[start..index].iter().collect();
            if segment.is_empty()
                || !segment
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            {
                return Err(format!(
                    "dotted path `{path}` has invalid bare segment `{segment}`"
                ));
            }
            segment
        };
        if segment.is_empty() {
            return Err(format!("dotted path `{path}` has an empty segment"));
        }
        segments.push(segment);
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        if chars[index] != '.' {
            return Err(format!(
                "dotted path `{path}` expected `.` between segments"
            ));
        }
        index += 1;
    }
    Ok(segments)
}

fn visit_profile(
    name: &str,
    profiles: &BTreeMap<String, ProfileLayer>,
    states: &mut BTreeMap<String, u8>,
    stack: &mut Vec<String>,
    order: &mut Vec<String>,
) -> Result<(), String> {
    match states.get(name).copied() {
        Some(2) => return Ok(()),
        Some(1) => {
            let start = stack.iter().position(|entry| entry == name).unwrap_or(0);
            let mut cycle = stack[start..].to_vec();
            cycle.push(name.to_string());
            return Err(format!(
                "cyclic project profile extends: {}",
                cycle.join(" -> ")
            ));
        }
        _ => {}
    }
    let Some(layer) = profiles.get(name) else {
        return Err(format!("project profile `{name}` is not defined"));
    };
    states.insert(name.to_string(), 1);
    stack.push(name.to_string());
    for parent in &layer.extends {
        if !profiles.contains_key(parent) {
            return Err(format!(
                "project profile `{name}` extends missing project profile `{parent}`"
            ));
        }
        visit_profile(parent, profiles, states, stack, order)?;
    }
    stack.pop();
    states.insert(name.to_string(), 2);
    order.push(name.to_string());
    Ok(())
}

fn deep_merge_table(base: &mut toml::Table, overlay: &toml::Table) {
    for (key, value) in overlay {
        match (base.get_mut(key), value) {
            (Some(toml::Value::Table(base_table)), toml::Value::Table(overlay_table)) => {
                deep_merge_table(base_table, overlay_table);
            }
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

fn apply_remove_paths(
    overlay: &mut toml::Table,
    paths: &[Vec<String>],
    subject: &str,
) -> Result<(), String> {
    for path in paths {
        apply_remove_path(overlay, path, subject)?;
    }
    Ok(())
}

fn apply_remove_path(
    table: &mut toml::Table,
    path: &[String],
    subject: &str,
) -> Result<(), String> {
    let segment = &path[0];
    let full = format_dotted_path(path);
    if path.len() == 1 {
        if table.remove(segment).is_none() {
            return Err(format!("{subject} cannot remove missing path `{full}`"));
        }
        return Ok(());
    }
    match table.get_mut(segment) {
        Some(toml::Value::Table(child)) => apply_remove_path(child, &path[1..], subject),
        Some(toml::Value::Array(_)) => Err(format!(
            "{subject} cannot remove array elements with path `{full}`"
        )),
        Some(_) => Err(format!(
            "{subject} cannot remove nested path `{full}`: `{segment}` is not a table"
        )),
        None => Err(format!("{subject} cannot remove missing path `{full}`")),
    }
}

fn format_dotted_path(path: &[String]) -> String {
    path.iter()
        .map(|segment| toml_key(segment))
        .collect::<Vec<_>>()
        .join(".")
}

fn scan_lt_packages(root: &Path) -> Result<BTreeMap<String, bool>, String> {
    fn visit(directory: &Path, packages: &mut BTreeMap<String, bool>) -> Result<(), String> {
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        let mut entries: Vec<_> = entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if file_type.is_dir() {
                if matches!(
                    name.as_ref(),
                    ".git" | "target" | "out" | "node_modules" | "vendor"
                ) {
                    continue;
                }
                if path.join("lt.toml").is_file() {
                    continue;
                }
                visit(&path, packages)?;
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("lt")
                && !lt_hir::is_config_lt_path(&path)
            {
                if let Ok(source) = std::fs::read_to_string(&path) {
                    let parsed = lt_syntax::parse(&source);
                    for package in parsed.file.packages {
                        let is_native = package.is_native();
                        packages
                            .entry(package.name)
                            .and_modify(|known_native| *known_native |= is_native)
                            .or_insert(is_native);
                    }
                }
            }
        }
        Ok(())
    }
    let mut packages = BTreeMap::new();
    visit(root, &mut packages)?;
    Ok(packages)
}

/// Scan every root project `.lt` file (skipping nested manifests and generated
/// output trees) for package declarations.
fn scan_lt_package_declarations(
    root: &Path,
) -> Result<BTreeMap<String, Vec<(PathBuf, bool)>>, String> {
    fn visit(
        directory: &Path,
        packages: &mut BTreeMap<String, Vec<(PathBuf, bool)>>,
    ) -> Result<(), String> {
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        let mut entries: Vec<_> = entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if file_type.is_dir() {
                if matches!(
                    name.as_ref(),
                    ".git" | "target" | "out" | "node_modules" | "vendor" | "_deps" | "lt.profiles"
                ) {
                    continue;
                }
                if path.join("lt.toml").is_file() {
                    continue;
                }
                visit(&path, packages)?;
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("lt")
                && !lt_hir::is_config_lt_path(&path)
            {
                if let Ok(source) = std::fs::read_to_string(&path) {
                    let parsed = lt_syntax::parse(&source);
                    for package in parsed.file.packages {
                        let is_native = package.is_native();
                        packages
                            .entry(package.name)
                            .or_default()
                            .push((path.clone(), is_native));
                    }
                }
            }
        }
        Ok(())
    }
    let mut packages = BTreeMap::new();
    visit(root, &mut packages)?;
    Ok(packages)
}

fn validate_native_provider_keys<'a>(
    root: &Path,
    manifest_path: &Path,
    ids: impl Iterator<Item = &'a NativePackageId>,
) -> Result<(), String> {
    let ids: Vec<&NativePackageId> = ids.filter(|id| id.dependency.is_none()).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let packages = scan_lt_packages(root)?;
    for id in ids {
        match packages.get(&id.package) {
            Some(true) => {}
            Some(false) => {
                return Err(format!(
                    "`{}`: `[native.\"{id}\"]` names package `{}` which is not declared `native`",
                    manifest_path.display(),
                    id.package
                ));
            }
            None => {
                return Err(format!(
                    "`{}`: `[native.\"{id}\"]` does not name a native package `{}` in `{}`",
                    manifest_path.display(),
                    id.package,
                    root.display()
                ));
            }
        }
    }
    Ok(())
}

fn validate_package(raw: RawPackage) -> Result<PackageConfig, String> {
    let (Some(name), Some(version), Some(license)) = (raw.name, raw.version, raw.license) else {
        return Err("`[package]` requires `name`, `version`, and `license`".to_string());
    };
    if !is_dependency_key(&name) {
        return Err(format!(
            "`package.name` must match [a-z][a-z0-9_]*, found `{name}`"
        ));
    }
    let version = version.trim().to_string();
    if version.is_empty() || ::semver::Version::parse(&version).is_err() {
        return Err(format!(
            "`package.version` must be a semver version, found `{version}`"
        ));
    }
    let license = license.trim().to_string();
    if license.is_empty() {
        return Err("`package.license` must not be empty".to_string());
    }
    Ok(PackageConfig {
        name,
        version,
        license,
    })
}

fn validate_workspace(raw: RawWorkspace) -> Result<WorkspaceConfig, String> {
    let mut members = Vec::new();
    let mut seen = HashSet::new();
    for member in raw.members {
        let trimmed = member.trim();
        if trimmed.is_empty() {
            return Err("`workspace.members` entries must not be empty".to_string());
        }
        let path = Path::new(trimmed);
        if path.is_absolute() {
            return Err(format!(
                "workspace member `{member}` must be a relative path"
            ));
        }
        if path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir
            )
        }) {
            return Err(format!(
                "workspace member `{member}` must stay inside the workspace root"
            ));
        }
        let normalized = normalize_subdir(trimmed);
        if normalized == "." {
            return Err(format!(
                "workspace member `{member}` must name a member directory"
            ));
        }
        if !seen.insert(normalized.clone()) {
            return Err(format!("duplicate workspace member `{member}`"));
        }
        members.push(normalized);
    }
    Ok(WorkspaceConfig { members })
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ch if (ch as u32) < 0x20 || ch as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out
}

fn is_dependency_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

fn is_registry_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
}

/// Rules every dependency spec must satisfy, wherever it enters the manager
/// (parsed manifest or `add` call). Nothing may be written for a spec that
/// fails here.
fn validate_spec(key: &str, spec: &DepSpec) -> Result<(), String> {
    if key == "std" {
        return Err(
            "dependency key `std` is reserved for the built-in standard library".to_string(),
        );
    }
    if !is_dependency_key(key) {
        return Err(format!("dependency key `{key}` must match [a-z][a-z0-9_]*"));
    }
    let sources = [
        ("git", spec.git.is_some()),
        ("path", spec.path.is_some()),
        ("registry", spec.registry.is_some()),
    ];
    let count = sources.iter().filter(|(_, present)| *present).count();
    if count == 0 {
        return Err(format!(
            "dependency `{key}` needs `git`, `path`, or `registry`"
        ));
    }
    if count > 1 {
        let labels: Vec<&str> = sources
            .iter()
            .filter_map(|(label, present)| present.then_some(*label))
            .collect();
        return Err(format!(
            "dependency `{key}` may not have both `{}` and `{}`",
            labels[0], labels[1]
        ));
    }
    if let Some(version) = &spec.version {
        if version.trim().is_empty() {
            return Err(format!(
                "dependency `{key}` has an empty version requirement"
            ));
        }
        VersionReq::parse(version).map_err(|error| format!("dependency `{key}`: {error}"))?;
    }
    if spec.git.is_some() && spec.version.is_none() {
        return Err(format!(
            "dependency `{key}` needs `version` when it uses `git`"
        ));
    }
    if let Some(registry) = &spec.registry {
        if !is_registry_name(registry) {
            return Err(format!(
                "dependency `{key}` has invalid registry name `{registry}`"
            ));
        }
        if spec.version.is_none() {
            return Err(format!(
                "dependency `{key}` needs `version` when it uses `registry`"
            ));
        }
        if let Some(root) = &spec.root {
            if normalize_subdir(root) != "." {
                return Err(format!(
                    "dependency `{key}` uses a registry source; `root` must be `.`"
                ));
            }
        }
    }
    Ok(())
}

/// `build.out` is a directory under the project root. An absolute path or a
/// `..` component would let a manifest write outside the project, so both are
/// rejected at parse time rather than at write time.
fn validate_out(out: &str) -> Result<(), String> {
    if out.trim().is_empty() {
        return Err("`build.out` must not be empty".to_string());
    }
    let path = Path::new(out);
    if path.is_absolute() {
        return Err("`build.out` must be relative to the project root".to_string());
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("`build.out` must not contain `..`".to_string());
    }
    Ok(())
}

pub const LOCK_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LockFile {
    version: u32,
    #[serde(default)]
    graph: Vec<LockGraphFile>,
    #[serde(default)]
    package: Vec<LockPackage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LockGraphFile {
    #[serde(default)]
    profiles: Vec<String>,
    #[serde(default)]
    root: Vec<LockRoot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LockRoot {
    key: String,
    id: String,
}

/// One resolved dependency graph for an ordered effective profile stack.
/// The empty `profiles` stack is the base graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockGraph {
    pub profiles: Vec<String>,
    pub roots: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockPackage {
    pub id: String,
    pub source: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<String>,
    #[serde(default = "default_root")]
    pub root: String,
    #[serde(default)]
    pub yanked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attestation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_checkpoint: Option<String>,
    #[serde(default)]
    pub files: Vec<LockFileHash>,
    #[serde(default)]
    pub dependencies: Vec<LockEdge>,
}

fn default_root() -> String {
    ".".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockFileHash {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockEdge {
    pub key: String,
    pub id: String,
    #[serde(default)]
    pub requirement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Lockfile {
    pub version: u32,
    /// Base graph direct dependencies (empty profile stack), kept for
    /// compatibility with callers that inspect the default graph directly.
    pub roots: BTreeMap<String, String>,
    /// Package nodes shared by every profile graph.
    pub packages: BTreeMap<String, LockPackage>,
    /// Resolved graphs keyed by ordered effective profile stack.
    pub graphs: BTreeMap<Vec<String>, LockGraph>,
}

impl Default for Lockfile {
    fn default() -> Self {
        Self {
            version: LOCK_VERSION,
            roots: BTreeMap::new(),
            packages: BTreeMap::new(),
            graphs: BTreeMap::new(),
        }
    }
}

impl Lockfile {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            // No lock is the only state that means "not locked yet". Any
            // other read failure is a real error and must not masquerade as
            // a missing lock.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let value: toml::Value = toml::from_str(&text)
            .map_err(|error| format!("{}: invalid lock: {error}", path.display()))?;
        let table = value
            .as_table()
            .ok_or_else(|| format!("{}: invalid lock", path.display()))?;
        let Some(version_value) = table.get("version") else {
            return Err(format!(
                "{}: lt.lock has no version; run `lt update --all`",
                path.display()
            ));
        };
        let Some(version) = version_value.as_integer() else {
            return Err(format!(
                "{}: invalid lock version; run `lt update --all`",
                path.display()
            ));
        };
        if version != i64::from(LOCK_VERSION) {
            return Err(format!(
                "{}: unsupported lock version {version}; lt.lock version {LOCK_VERSION} is required (no migration path; run `lt update --all` to regenerate)",
                path.display()
            ));
        }
        let file: LockFile = value
            .try_into()
            .map_err(|error| format!("{}: invalid lock: {error}", path.display()))?;
        validate_lock(&file, path)?;
        let packages = file
            .package
            .into_iter()
            .map(|package| (package.id.clone(), package))
            .collect();
        let mut graphs = BTreeMap::new();
        for graph in file.graph {
            let profiles = graph.profiles;
            let roots = graph
                .root
                .into_iter()
                .map(|root| (root.key, root.id))
                .collect();
            graphs.insert(profiles.clone(), LockGraph { profiles, roots });
        }
        let roots = graphs
            .get(&Vec::new())
            .map(|graph| graph.roots.clone())
            .unwrap_or_default();
        Ok(Self {
            version: LOCK_VERSION,
            roots,
            packages,
            graphs,
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut graphs = self.graphs.clone();
        if graphs.is_empty() {
            graphs.insert(
                Vec::new(),
                LockGraph {
                    profiles: Vec::new(),
                    roots: self.roots.clone(),
                },
            );
        }
        let graph_files: Vec<LockGraphFile> = graphs
            .iter()
            .map(|(profiles, graph)| LockGraphFile {
                profiles: profiles.clone(),
                root: graph
                    .roots
                    .iter()
                    .map(|(key, id)| LockRoot {
                        key: key.clone(),
                        id: id.clone(),
                    })
                    .collect(),
            })
            .collect();
        let file = LockFile {
            version: LOCK_VERSION,
            graph: graph_files,
            package: self.packages.values().cloned().collect(),
        };
        let text = toml::to_string_pretty(&file)
            .map_err(|error| format!("cannot serialize lock: {error}"))?;
        std::fs::write(
            path,
            format!("# Generated by lt. Do not edit by hand.\n{text}"),
        )
        .map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Direct dependency roots for one effective profile stack.
    pub fn roots_for(&self, profiles: &[String]) -> Option<&BTreeMap<String, String>> {
        if let Some(graph) = self.graphs.get(profiles) {
            return Some(&graph.roots);
        }
        if self.graphs.is_empty() && profiles.is_empty() {
            return Some(&self.roots);
        }
        None
    }

    /// Replace the graph for an ordered profile stack.
    pub fn set_graph(&mut self, profiles: &[String], roots: BTreeMap<String, String>) {
        let profiles = profiles.to_vec();
        if profiles.is_empty() {
            self.roots = roots.clone();
        }
        self.graphs
            .insert(profiles.clone(), LockGraph { profiles, roots });
    }

    /// Keep the compatibility base-roots field aligned with the base graph.
    pub fn sync_roots(&mut self) {
        if let Some(graph) = self.graphs.get(&Vec::new()) {
            self.roots = graph.roots.clone();
        } else if self.graphs.is_empty() {
            // Leave roots as-is for locks constructed via the legacy fields.
        }
    }

    fn all_root_ids(&self) -> Vec<String> {
        if self.graphs.is_empty() {
            return self.roots.values().cloned().collect();
        }
        self.graphs
            .values()
            .flat_map(|graph| graph.roots.values().cloned())
            .collect()
    }
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn safe_relative_lock_path(path: &str, allow_dot: bool) -> bool {
    if path.is_empty() {
        return false;
    }
    let normalized = path.replace('\\', "/");
    if normalized.starts_with('/') {
        return false;
    }
    if normalized.len() >= 2 && normalized.as_bytes()[1] == b':' {
        return false;
    }
    if allow_dot && normalized == "." {
        return true;
    }
    let mut any = false;
    for component in normalized.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return false;
        }
        any = true;
    }
    any
}

fn validate_lock(file: &LockFile, path: &Path) -> Result<(), String> {
    let fail = |message: String| {
        Err(format!(
            "{}: {}; run `lt update --all`",
            path.display(),
            redact_urls(&message)
        ))
    };
    let mut ids: HashSet<String> = HashSet::new();
    for package in &file.package {
        if package.id.is_empty() {
            return fail("lock package has an empty id".to_string());
        }
        if !ids.insert(package.id.clone()) {
            return fail(format!("duplicate lock package id `{}`", package.id));
        }
    }
    for package in &file.package {
        if let Some(commit) = &package.commit {
            if !is_commit(commit) {
                return fail(format!(
                    "package `{}` has invalid commit `{commit}`",
                    package.source
                ));
            }
        }
        if !safe_relative_lock_path(&package.root, true) {
            return fail(format!(
                "package `{}` has unsafe root `{}`",
                package.id, package.root
            ));
        }
        match package.kind.as_str() {
            "git" => {
                if !package.source.starts_with("git+") {
                    return fail(format!(
                        "git package `{}` has invalid source `{}`",
                        package.id, package.source
                    ));
                }
                if let Err(error) = validate_lock_git_source(&package.source) {
                    return fail(format!("git package `{}`: {error}", package.id));
                }
                if let Some(url) = &package.url {
                    if let Err(error) = validate_lock_git_url(&package.source, url) {
                        return fail(format!("git package `{}`: {error}", package.id));
                    }
                }
                let Some(commit) = &package.commit else {
                    return fail(format!("git package `{}` has no commit", package.id));
                };
                let expected = format!("{}#{}", package.source, commit);
                if package.id != expected {
                    return fail(format!(
                        "git package id `{}` does not match its source and commit",
                        package.id
                    ));
                }
            }
            "path" => {
                if !package.source.starts_with("path+") {
                    return fail(format!(
                        "path package `{}` has invalid source `{}`",
                        package.id, package.source
                    ));
                }
                if package.id != package.source {
                    return fail(format!(
                        "path package id `{}` does not match its source",
                        package.id
                    ));
                }
            }
            "registry" => {
                let Some(rest) = package.source.strip_prefix("registry+") else {
                    return fail(format!(
                        "registry package `{}` has invalid source `{}`",
                        package.id, package.source
                    ));
                };
                let Some((source_index, name)) = rest.rsplit_once('#') else {
                    return fail(format!(
                        "registry package `{}` has invalid source `{}`",
                        package.id, package.source
                    ));
                };
                if !is_dependency_key(name) {
                    return fail(format!(
                        "registry package `{}` has invalid package name `{name}`",
                        package.id
                    ));
                }
                let canonical_source_index = match registry::canonical_index_url(source_index) {
                    Ok(index) => index,
                    Err(error) => {
                        return fail(format!(
                            "registry package `{}` has invalid registry index: {error}",
                            package.id
                        ));
                    }
                };
                if rest.rsplit_once('#').map(|(index, _)| index)
                    != Some(canonical_source_index.as_str())
                {
                    return fail(format!(
                        "registry package `{}` has non-canonical registry index",
                        package.id
                    ));
                }
                let source_index = canonical_source_index;
                let Some(version) = &package.version else {
                    return fail(format!("registry package `{}` has no version", package.id));
                };
                if version.is_empty() {
                    return fail(format!(
                        "registry package `{}` has an empty version",
                        package.id
                    ));
                }
                let expected = format!("{}@{}", package.source, version);
                if package.id != expected {
                    return fail(format!(
                        "registry package id `{}` does not match its source and version",
                        package.id
                    ));
                }
                let Some(registry) = package
                    .registry
                    .as_deref()
                    .filter(|value| !value.is_empty())
                else {
                    return fail(format!(
                        "registry package `{}` has no registry index",
                        package.id
                    ));
                };
                let canonical_registry = match registry::canonical_index_url(registry) {
                    Ok(index) => index,
                    Err(error) => {
                        return fail(format!(
                            "registry package `{}` has invalid registry index `{registry}`: {error}",
                            package.id
                        ));
                    }
                };
                if canonical_registry != registry || registry != source_index {
                    return fail(format!(
                        "registry package `{}` registry `{registry}` does not match its source index `{source_index}`",
                        package.id
                    ));
                }
                let Some(checksum) = &package.checksum else {
                    return fail(format!("registry package `{}` has no checksum", package.id));
                };
                if !is_sha256_hex(checksum) {
                    return fail(format!(
                        "registry package `{}` has invalid checksum `{checksum}`",
                        package.id
                    ));
                }
            }
            other => {
                return fail(format!(
                    "package `{}` has unknown kind `{other}`",
                    package.id
                ));
            }
        }
        if let Some(attestation) = &package.attestation {
            if !is_sha256_hex(attestation) {
                return fail(format!(
                    "package `{}` has invalid attestation digest `{attestation}`",
                    package.id
                ));
            }
        }
        if let Some(checkpoint) = &package.log_checkpoint {
            if let Err(error) = registry::parse_checkpoint(checkpoint) {
                return fail(format!(
                    "package `{}` has invalid log_checkpoint: {error}",
                    package.id
                ));
            }
        }
        let mut seen_files = HashSet::new();
        for file in &package.files {
            if !safe_relative_lock_path(&file.path, false) {
                return fail(format!(
                    "package `{}` has unsafe file path `{}`",
                    package.id, file.path
                ));
            }
            if !is_sha256_hex(&file.sha256) {
                return fail(format!(
                    "package `{}` file `{}` has invalid sha256",
                    package.id, file.path
                ));
            }
            let normalized = file.path.replace('\\', "/");
            if !seen_files.insert(normalized) {
                return fail(format!(
                    "package `{}` lists file `{}` more than once",
                    package.id, file.path
                ));
            }
        }
        for edge in &package.dependencies {
            if !is_dependency_key(&edge.key) {
                return fail(format!(
                    "package `{}` has invalid dependency key `{}`",
                    package.id, edge.key
                ));
            }
            if let Some(registry) = &edge.registry {
                let canonical = match registry::canonical_index_url(registry) {
                    Ok(index) => index,
                    Err(error) => {
                        return fail(format!(
                            "package `{}` edge `{}` has invalid registry `{registry}`: {error}",
                            package.id, edge.key
                        ));
                    }
                };
                if canonical != *registry {
                    return fail(format!(
                        "package `{}` edge `{}` has non-canonical registry `{registry}`",
                        package.id, edge.key
                    ));
                }
            }
            if !ids.contains(&edge.id) {
                return fail(format!(
                    "package `{}` edge `{}` points to missing id `{}`",
                    package.id, edge.key, edge.id
                ));
            }
        }
    }
    let packages_by_id: HashMap<&str, &LockPackage> = file
        .package
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect();
    let mut seen_graphs: HashSet<Vec<String>> = HashSet::new();
    for graph in &file.graph {
        if !seen_graphs.insert(graph.profiles.clone()) {
            let label = if graph.profiles.is_empty() {
                "base".to_string()
            } else {
                graph.profiles.join(",")
            };
            return fail(format!("duplicate lock graph for profile stack `{label}`"));
        }
        for profile in &graph.profiles {
            if !is_valid_profile_name(profile) {
                return fail(format!(
                    "lock graph contains invalid project profile name `{profile}`"
                ));
            }
        }
        let label = if graph.profiles.is_empty() {
            "base".to_string()
        } else {
            graph.profiles.join(",")
        };
        let mut root_keys = HashSet::new();
        let mut roots = BTreeMap::new();
        for root in &graph.root {
            if !is_dependency_key(&root.key) {
                return fail(format!("lock root key `{}` is invalid", root.key));
            }
            if !root_keys.insert(root.key.clone()) {
                return fail(format!(
                    "duplicate lock root key `{}` in graph `{label}`",
                    root.key
                ));
            }
            if !ids.contains(&root.id) {
                return fail(format!(
                    "lock root `{}` points to missing id `{}`",
                    root.key, root.id
                ));
            }
            roots.insert(root.key.clone(), root.id.clone());
        }
        let mut source_to_id: HashMap<&str, &str> = HashMap::new();
        let mut stack: Vec<&str> = roots.values().map(String::as_str).collect();
        let mut visited: HashSet<&str> = HashSet::new();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let Some(package) = packages_by_id.get(id) else {
                return fail(format!(
                    "graph `{label}` points to missing package id `{id}`"
                ));
            };
            if let Some(existing) = source_to_id.get(package.source.as_str()) {
                if *existing != package.id.as_str() {
                    return fail(format!(
                        "lock graph `{label}` resolves source `{}` to multiple versions `{existing}` and `{}`",
                        package.source, package.id
                    ));
                }
            } else {
                source_to_id.insert(package.source.as_str(), package.id.as_str());
            }
            for edge in &package.dependencies {
                stack.push(edge.id.as_str());
            }
        }
    }
    Ok(())
}

fn overlay_dependencies(
    overlay: &toml::Table,
    context: &str,
) -> Result<BTreeMap<String, DepSpec>, String> {
    let Some(value) = overlay.get("dependencies") else {
        return Ok(BTreeMap::new());
    };
    let table = value
        .as_table()
        .ok_or_else(|| format!("{context}: `dependencies` must be a table"))?;
    let mut dependencies = BTreeMap::new();
    for (key, value) in table {
        let spec: DepSpec = value
            .clone()
            .try_into()
            .map_err(|error| format!("{context}: dependency `{key}` is invalid: {error}"))?;
        dependencies.insert(key.clone(), spec);
    }
    Ok(dependencies)
}

fn insert_overlay_dependency(
    overlay: &mut toml::Table,
    source: &Manifest,
    key: &str,
) -> Result<(), String> {
    let raw = source
        .base_overlay
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .and_then(|dependencies| dependencies.get(key))
        .cloned()
        .ok_or_else(|| format!("dependency `{key}` is missing from effective dependency table"))?;
    let dependencies = overlay
        .entry("dependencies".to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let table = dependencies
        .as_table_mut()
        .ok_or_else(|| "`dependencies` must be a table".to_string())?;
    table.insert(key.to_string(), raw);
    Ok(())
}

type WorkspaceComposition = (
    Manifest,
    Vec<(PathBuf, Manifest)>,
    HashMap<String, PathBuf>,
    HashMap<PathBuf, Manifest>,
);

fn compose_workspace(
    root_manifest: &Manifest,
    root_dir: &Path,
    root_manifest_path: &Path,
    member_bases: &[(PathBuf, Manifest)],
    selected: &[String],
    context: &ConfigContext,
) -> Result<WorkspaceComposition, String> {
    let mut known_profiles: BTreeSet<String> = root_manifest.profiles.keys().cloned().collect();
    for (_, member_base) in member_bases {
        known_profiles.extend(member_base.profiles.keys().cloned());
    }
    if let Some(default) = root_manifest.default_profile() {
        if !known_profiles.contains(default) {
            return Err(format!(
                "`profile.default` names unknown project profile `{default}`"
            ));
        }
    }
    for name in selected {
        if !known_profiles.contains(name) {
            let suffix = if known_profiles.is_empty() {
                "no project profiles are defined".to_string()
            } else {
                format!(
                    "defined project profiles: {}",
                    known_profiles
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            return Err(format!("unknown project profile `{name}` ({suffix})"));
        }
    }

    let root_selected: Vec<String> = selected
        .iter()
        .filter(|name| root_manifest.profiles.contains_key(*name))
        .cloned()
        .collect();
    let mut root_overlay = root_manifest.overlay_with_profiles(&root_selected, context)?;
    let mut workspace_dependencies = overlay_dependencies(&root_overlay, "workspace root")?;
    let mut dep_origin = HashMap::new();
    for key in workspace_dependencies.keys() {
        dep_origin.insert(key.clone(), root_dir.to_path_buf());
    }

    let mut members = Vec::new();
    for (member_dir, member_base) in member_bases {
        let member_manifest_path = member_dir.join("lt.toml");
        if let Some(default) = member_base.default_profile() {
            return Err(format!(
                "{}: workspace member manifests must not set `[profile] default` (`{default}`); only the workspace root may set a default project profile",
                normalize_path(member_manifest_path.clone()).display()
            ));
        }
        let member_selected: Vec<String> = selected
            .iter()
            .filter(|name| member_base.profiles.contains_key(*name))
            .cloned()
            .collect();
        let member_root = absolute_path(member_dir);
        let member_context = ConfigContext::new(
            &context.command,
            selected,
            &member_root.display().to_string(),
            &context.vars,
        );
        let member_manifest = member_base
            .effective_with_profiles_and_context(&member_selected, &member_context)
            .map_err(|error| {
                format!(
                    "{}: {error}",
                    normalize_path(member_dir.join("lt.toml")).display()
                )
            })?;
        for (key, spec) in &member_manifest.dependencies {
            if let Some(existing) = workspace_dependencies.get(key) {
                if existing != spec {
                    let existing_manifest = normalize_path(
                        dep_origin
                            .get(key)
                            .map(|dir| dir.join("lt.toml"))
                            .unwrap_or_else(|| root_manifest_path.to_path_buf()),
                    );
                    return Err(format!(
                        "dependency `{key}` has different specs in `{}` and `{}`",
                        existing_manifest.display(),
                        normalize_path(member_manifest_path.clone()).display()
                    ));
                }
            } else {
                workspace_dependencies.insert(key.clone(), spec.clone());
                dep_origin.insert(key.clone(), member_dir.clone());
                insert_overlay_dependency(&mut root_overlay, &member_manifest, key)?;
            }
        }
        members.push((member_dir.clone(), member_manifest));
    }

    let overlay_dependency_keys = root_manifest.apply_config_overlay(&mut root_overlay, context)?;
    for key in overlay_dependency_keys {
        if root_overlay
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .is_some_and(|dependencies| dependencies.contains_key(&key))
        {
            dep_origin.insert(key, root_dir.to_path_buf());
        }
    }
    let effective = root_manifest.manifest_from_overlay(root_overlay)?;
    let mut manifests = HashMap::new();
    manifests.insert(root_dir.to_path_buf(), effective.clone());
    for (member_dir, member_manifest) in &members {
        manifests.insert(member_dir.clone(), member_manifest.clone());
    }
    Ok((effective, members, dep_origin, manifests))
}

fn fallback_workspace(
    root_manifest: &Manifest,
    root_dir: &Path,
    member_bases: &[(PathBuf, Manifest)],
) -> (Manifest, Vec<(PathBuf, Manifest)>, HashMap<String, PathBuf>) {
    let effective = root_manifest.clone();
    let mut dep_origin = HashMap::new();
    for key in effective.dependencies.keys() {
        dep_origin.insert(key.clone(), root_dir.to_path_buf());
    }
    (effective, member_bases.to_vec(), dep_origin)
}

pub struct Manager {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub lock_path: PathBuf,
    pub lock: Lockfile,
    pub cache_dir: PathBuf,
    pub vendor_dir: PathBuf,
    pub mode: Mode,
    pub offline: bool,
    pub fetched: Vec<String>,
    pub load_error: Option<String>,
    /// Manifest/workspace composition error, independent of lock errors.
    manifest_error: Option<String>,
    /// Lock read/version errors are fatal for commands other than `update --all`.
    lock_load_error: Option<String>,
    pub warnings: Vec<String>,
    /// Directory passed to `Manager::new` before workspace-root discovery.
    origin_root: PathBuf,
    /// Root manifest's own dependency table (without workspace members).
    root_manifest: Manifest,
    /// Workspace member directories and their selected effective manifests.
    members: Vec<(PathBuf, Manifest)>,
    /// Workspace member directories and their base manifests.
    member_bases: Vec<(PathBuf, Manifest)>,
    /// Selected effective profile stack for this manager.
    selected_profiles: Vec<String>,
    /// Command name supplied to pure-LT config overlays.
    config_command: String,
    /// Explicit `--config-var` values supplied to pure-LT config overlays.
    config_vars: BTreeMap<String, String>,
    /// Effective root dependency key -> directory of the manifest declaring it.
    dep_origin: HashMap<String, PathBuf>,
    manifests: HashMap<PathBuf, Manifest>,
    resolved_keys: HashMap<(PathBuf, String), ResolvedDependency>,
    root_sources: HashMap<PathBuf, String>,
    root_ids: HashMap<PathBuf, String>,
    package_keys: HashMap<PathBuf, String>,
    /// Package root -> (fetched git/registry source, fetched package root)
    /// for path dependencies that live inside fetched packages.
    fetched_anchors: HashMap<PathBuf, (String, PathBuf)>,
    /// Effective root dependency key -> resolved package root.
    root_dependency_roots: HashMap<String, PathBuf>,
    tags: HashMap<String, Vec<(Version, String, String)>>,
    tag_commits: HashMap<String, HashMap<String, String>>,
    dirty: bool,
    /// True while resolving an update: never trust vendored copies; fetch or
    /// verify from the source before re-hashing them into a new lock.
    updating: bool,
}

enum ProfileRequest<'a> {
    Base,
    Explicit(&'a [String]),
    Args {
        cli: &'a [String],
        env: Option<&'a str>,
    },
}

struct PublishProfileContext {
    label: String,
    command: String,
    root_manifest: Manifest,
    members: Vec<(PathBuf, Manifest)>,
}

#[derive(PartialEq, Eq)]
struct PublishManifestSignature {
    dependencies: BTreeMap<String, DepSpec>,
    native: BTreeMap<NativePackageId, NativeProvider>,
    scripts: BTreeMap<String, Script>,
    build: BuildConfig,
    api_boundary: BoundaryMode,
    package: Option<PackageConfig>,
    workspace: Option<WorkspaceConfig>,
}

fn publish_manifest_signature(manifest: &Manifest) -> PublishManifestSignature {
    PublishManifestSignature {
        dependencies: manifest.dependencies.clone(),
        native: manifest.native.clone(),
        scripts: manifest.scripts.clone(),
        build: manifest.build.clone(),
        api_boundary: manifest.api.boundary,
        package: manifest.package.clone(),
        workspace: manifest.workspace.clone(),
    }
}

fn publish_context_signature(
    root: &Manifest,
    members: &[(PathBuf, Manifest)],
) -> (
    PublishManifestSignature,
    Vec<(PathBuf, PublishManifestSignature)>,
) {
    (
        publish_manifest_signature(root),
        members
            .iter()
            .map(|(dir, manifest)| (dir.clone(), publish_manifest_signature(manifest)))
            .collect(),
    )
}

enum DependencyEditTarget {
    Base {
        member_index: Option<usize>,
        target_dir: PathBuf,
    },
    Profile {
        owner: Option<usize>,
        name: String,
        owner_dir: PathBuf,
        save_path: PathBuf,
    },
}

#[allow(clippy::large_enum_variant)]
enum DependencyWrite {
    Manifest(PathBuf, Manifest),
    Profile(PathBuf, ProfileLayer),
}

fn save_dependency_writes(writes: &[DependencyWrite]) -> Result<(), String> {
    let backups: Vec<(PathBuf, Option<Vec<u8>>)> = writes
        .iter()
        .map(|write| {
            let path = match write {
                DependencyWrite::Manifest(path, _) => path.clone(),
                DependencyWrite::Profile(path, _) => path.clone(),
            };
            let backup = std::fs::read(&path).ok();
            (path, backup)
        })
        .collect();
    for write in writes {
        let result = match write {
            DependencyWrite::Manifest(path, manifest) => manifest.save(path),
            DependencyWrite::Profile(path, layer) => save_profile_layer(path, layer),
        };
        if let Err(error) = result {
            for (path, backup) in &backups {
                match backup {
                    Some(bytes) => {
                        let _ = std::fs::write(path, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
            let label = match write {
                DependencyWrite::Manifest(..) => "lt.toml".to_string(),
                DependencyWrite::Profile(path, _) => path.display().to_string(),
            };
            return Err(format!("cannot write {label}: {error}"));
        }
    }
    Ok(())
}

impl Manager {
    pub fn new(project_root: &Path, mode: Mode) -> Self {
        Self::new_with_request(
            project_root,
            mode,
            ProfileRequest::Base,
            "",
            &BTreeMap::new(),
        )
    }

    /// Construct a manager with an explicit list of selected project profiles.
    pub fn new_with_profiles(project_root: &Path, mode: Mode, profiles: &[String]) -> Self {
        Self::new_with_request(
            project_root,
            mode,
            ProfileRequest::Explicit(profiles),
            "",
            &BTreeMap::new(),
        )
    }

    /// Construct a base-selected manager with explicit command context for
    /// `lt.config.lt`; profiles are not selected even when the manifest has a
    /// default or `LT_PROFILE` is set.
    pub fn new_with_base_config(
        project_root: &Path,
        mode: Mode,
        command: &str,
        config_vars: &BTreeMap<String, String>,
    ) -> Self {
        Self::new_with_request(
            project_root,
            mode,
            ProfileRequest::Base,
            command,
            config_vars,
        )
    }

    /// Construct a manager with profile selection plus the explicit command
    /// name and `--config-var` values passed to `lt.config.lt`.
    pub fn new_with_profile_config(
        project_root: &Path,
        mode: Mode,
        cli_profiles: &[String],
        env_profile: Option<&str>,
        command: &str,
        config_vars: &BTreeMap<String, String>,
    ) -> Self {
        Self::new_with_request(
            project_root,
            mode,
            ProfileRequest::Args {
                cli: cli_profiles,
                env: env_profile,
            },
            command,
            config_vars,
        )
    }

    /// Construct a manager with an explicit profile selection (including the
    /// empty base selection), command name, and config variables.
    pub fn new_with_profiles_and_config(
        project_root: &Path,
        mode: Mode,
        profiles: &[String],
        command: &str,
        config_vars: &BTreeMap<String, String>,
    ) -> Self {
        Self::new_with_request(
            project_root,
            mode,
            ProfileRequest::Explicit(profiles),
            command,
            config_vars,
        )
    }

    fn new_with_request(
        project_root: &Path,
        mode: Mode,
        request: ProfileRequest<'_>,
        command: &str,
        config_vars: &BTreeMap<String, String>,
    ) -> Self {
        let origin_root = absolute_path(if project_root.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            project_root.to_path_buf()
        });
        let root = discover_workspace_root(&origin_root).unwrap_or_else(|| origin_root.clone());
        let lock_path = if root == Path::new(".") {
            PathBuf::from("lt.lock")
        } else {
            root.join("lt.lock")
        };
        let (lock, lock_error) = match Lockfile::load(&lock_path) {
            Ok(lock) => (lock, None),
            Err(error) => (Lockfile::default(), Some(error)),
        };
        let root_manifest_path = if root == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            root.join("lt.toml")
        };
        let mut manifest_error = None;
        let root_manifest = if root_manifest_path.is_file() {
            match Manifest::load(&root_manifest_path) {
                Ok(manifest) => manifest,
                Err(error) => {
                    manifest_error = Some(error);
                    Manifest::default()
                }
            }
        } else {
            Manifest::default()
        };
        let selected = match request {
            ProfileRequest::Base => Ok(Vec::new()),
            ProfileRequest::Explicit(profiles) => resolve_profile_selection(profiles, None, None),
            ProfileRequest::Args { cli, env } => {
                resolve_profile_selection(cli, env, root_manifest.default_profile())
            }
        };
        let selected = match selected {
            Ok(selected) => selected,
            Err(error) => {
                if manifest_error.is_none() {
                    manifest_error = Some(error);
                }
                Vec::new()
            }
        };
        let root_dir = if root == Path::new(".") {
            PathBuf::from(".")
        } else {
            root.clone()
        };
        let mut member_bases = Vec::new();
        if manifest_error.is_none() {
            if let Some(workspace) = &root_manifest.workspace {
                for member in &workspace.members {
                    let member_dir = normalize_path(if root == Path::new(".") {
                        PathBuf::from(member)
                    } else {
                        root.join(member)
                    });
                    let member_manifest_path = member_dir.join("lt.toml");
                    match Manifest::load(&member_manifest_path) {
                        Ok(member_base) => member_bases.push((member_dir, member_base)),
                        Err(error) => {
                            if manifest_error.is_none() {
                                manifest_error = Some(error);
                            }
                        }
                    }
                }
            }
        }
        let context =
            ConfigContext::new(command, &selected, &root.display().to_string(), config_vars);
        let (effective, members, dep_origin) = if manifest_error.is_none() {
            match compose_workspace(
                &root_manifest,
                &root_dir,
                &root_manifest_path,
                &member_bases,
                &selected,
                &context,
            ) {
                Ok((effective, members, dep_origin, _manifests)) => {
                    (effective, members, dep_origin)
                }
                Err(error) => {
                    manifest_error = Some(error);
                    fallback_workspace(&root_manifest, &root_dir, &member_bases)
                }
            }
        } else {
            fallback_workspace(&root_manifest, &root_dir, &member_bases)
        };
        let mut manifests = HashMap::new();
        manifests.insert(root.clone(), effective.clone());
        for (member_dir, member_manifest) in &members {
            manifests.insert(member_dir.clone(), member_manifest.clone());
        }
        let lock_load_error = lock_error.clone();
        // Update commands are the repair path for an unreadable/old lock, so
        // they start from an empty lock instead of refusing to run. `add`,
        // `remove`, and `update <key>` still check `lock_load_error` below.
        let manifest_error_value = manifest_error.clone();
        let load_error = if mode == Mode::Update {
            manifest_error
        } else {
            lock_error.or(manifest_error)
        };
        let vendor_dir = root.join("vendor");
        Self {
            root,
            manifest: effective,
            lock_path,
            lock,
            cache_dir: cache_dir(),
            vendor_dir,
            mode,
            offline: false,
            fetched: Vec::new(),
            load_error,
            manifest_error: manifest_error_value,
            lock_load_error,
            warnings: Vec::new(),
            origin_root,
            root_manifest,
            members,
            member_bases,
            selected_profiles: selected,
            config_command: command.to_string(),
            config_vars: config_vars.clone(),
            dep_origin,
            manifests,
            resolved_keys: HashMap::new(),
            root_sources: HashMap::new(),
            root_ids: HashMap::new(),
            package_keys: HashMap::new(),
            fetched_anchors: HashMap::new(),
            root_dependency_roots: HashMap::new(),
            tags: HashMap::new(),
            tag_commits: HashMap::new(),
            dirty: false,
            updating: false,
        }
    }

    fn compose_for_context(
        &self,
        selected: &[String],
        context: &ConfigContext,
    ) -> Result<WorkspaceComposition, String> {
        let root_manifest_path = if self.root == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            self.root.join("lt.toml")
        };
        let root_dir = if self.root == Path::new(".") {
            PathBuf::from(".")
        } else {
            self.root.clone()
        };
        compose_workspace(
            &self.root_manifest,
            &root_dir,
            &root_manifest_path,
            &self.member_bases,
            selected,
            context,
        )
    }

    fn effective_workspace_for(&self, selected: &[String]) -> Result<WorkspaceComposition, String> {
        let context = ConfigContext::new(
            &self.config_command,
            selected,
            &self.root.display().to_string(),
            &self.config_vars,
        );
        self.compose_for_context(selected, &context)
    }

    fn validate_publish_profiles(&self) -> Result<Vec<PublishProfileContext>, String> {
        let mut names: BTreeSet<String> = self
            .root_manifest
            .profile_names()
            .into_iter()
            .map(str::to_string)
            .collect();
        for (_, member_base) in &self.member_bases {
            names.extend(member_base.profile_names().into_iter().map(str::to_string));
        }
        let mut selections: Vec<(String, Vec<String>)> =
            vec![("base config".to_string(), Vec::new())];
        for name in &names {
            selections.push((format!("project profile `{name}`"), vec![name.clone()]));
        }
        if self.selected_profiles.len() > 1 {
            selections.push((
                format!("project profiles `{}`", self.selected_profiles.join(", ")),
                self.selected_profiles.clone(),
            ));
        }
        let commands = [
            "build",
            "test",
            "check",
            "run",
            "api",
            "verify",
            "call",
            "add",
            "remove",
            "update",
            "vendor",
            "publish",
            "playground",
            "lsp",
            "migrate",
        ];
        let mut contexts = Vec::new();
        for command in commands {
            for (label, selected) in &selections {
                let context = ConfigContext::new(
                    command,
                    selected,
                    &self.root.display().to_string(),
                    &self.config_vars,
                );
                let wrap = |error: String| {
                    format!("cannot publish {label} for command `{command}`: {error}")
                };
                let first = self.compose_for_context(selected, &context).map_err(wrap)?;
                let second = self.compose_for_context(selected, &context).map_err(wrap)?;
                if publish_context_signature(&first.0, &first.1)
                    != publish_context_signature(&second.0, &second.1)
                {
                    return Err(format!(
                        "cannot publish {label} for command `{command}`: config evaluation is not deterministic"
                    ));
                }
                contexts.push(PublishProfileContext {
                    label: label.clone(),
                    command: command.to_string(),
                    root_manifest: first.0,
                    members: first.1,
                });
            }
        }
        Ok(contexts)
    }

    /// Names of the profiles defined in the root manifest (excluding members).
    pub fn root_profile_names(&self) -> Vec<String> {
        self.root_manifest
            .profile_names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// Manifest/workspace composition error, independent of lock errors.
    pub fn manifest_error(&self) -> Option<&str> {
        self.manifest_error.as_deref()
    }

    /// Workspace-composed effective manifest when `manifest_root` is the
    /// workspace root or a declared member; `None` for a nested/foreign
    /// manifest that is not part of the workspace.
    pub fn workspace_manifest_for_dir(&self, manifest_root: &Path) -> Option<Manifest> {
        let dir = absolute_path(manifest_root);
        self.manifests
            .contains_key(&dir)
            .then(|| self.manifest.clone())
    }

    /// Names of every profile defined in the workspace (root and members).
    pub fn workspace_profile_names(&self) -> Vec<String> {
        let mut names: BTreeSet<String> = self
            .root_manifest
            .profile_names()
            .into_iter()
            .map(str::to_string)
            .collect();
        for (_, member_base) in &self.member_bases {
            names.extend(member_base.profile_names().into_iter().map(str::to_string));
        }
        names.into_iter().collect()
    }

    /// Validate schema/values for the base config and every defined profile in
    /// the root and workspace member manifests, including pure-LT config
    /// overlay evaluation. This does not resolve dependencies or check source.
    pub fn validate_all_profiles(&self) -> Result<(), String> {
        let mut names: BTreeSet<String> = self
            .root_manifest
            .profile_names()
            .into_iter()
            .map(str::to_string)
            .collect();
        for (_, member_base) in &self.member_bases {
            names.extend(member_base.profile_names().into_iter().map(str::to_string));
        }
        self.effective_workspace_for(&[])?;
        for name in names {
            self.effective_workspace_for(&[name])?;
        }
        Ok(())
    }

    /// Path of the `.lt` profile definition for `name`, preferring the manifest
    /// containing the invocation directory when names collide across manifests.
    pub fn profile_lt_path(&self, name: &str) -> Option<PathBuf> {
        let local_member = self
            .member_bases
            .iter()
            .find(|(dir, _)| normalize_path(dir.clone()) == self.origin_root)
            .map(|(_, base)| base);
        if self.origin_root == self.root {
            if let Some(path) = self.root_manifest.profile_lt_path(name) {
                return Some(path.to_path_buf());
            }
        } else if let Some(base) = local_member {
            if let Some(path) = base.profile_lt_path(name) {
                return Some(path.to_path_buf());
            }
        }
        if let Some(path) = self.root_manifest.profile_lt_path(name) {
            return Some(path.to_path_buf());
        }
        self.member_bases
            .iter()
            .find_map(|(_, base)| base.profile_lt_path(name).map(Path::to_path_buf))
    }

    fn apply_selected_profiles(&mut self, selected: &[String]) -> Result<(), String> {
        let (effective, members, dep_origin, manifests) = self.effective_workspace_for(selected)?;
        self.manifest = effective;
        self.members = members;
        self.dep_origin = dep_origin;
        self.manifests = manifests;
        self.selected_profiles = selected.to_vec();
        Ok(())
    }

    /// Resolve an entry Package identity (`pkg` or direct `dep/pkg`) to the
    /// `.lt` file that declares it in the owning manifest or dependency.
    pub fn resolve_build_entry(&mut self, identity: &str) -> Result<BuildEntry, String> {
        let (dependency, package) = split_build_entry_identity(identity)?;
        let (root, source) = match &dependency {
            None => (self.root.clone(), None),
            Some(key) => {
                if !self.manifest.dependencies.contains_key(key) {
                    return Err(format!(
                        "build entry `{identity}`: dependency `{key}` is not a direct dependency in lt.toml"
                    ));
                }
                let from = self.root.clone();
                let resolved = <Self as DependencyResolver>::resolve(self, &from, key)
                    .map_err(|error| format!("build entry `{identity}`: {error}"))?;
                (resolved.root, Some(resolved.source))
            }
        };
        let declarations = scan_lt_package_declarations(&root)?;
        let matches = declarations.get(&package).map(Vec::as_slice).unwrap_or(&[]);
        match matches {
            [] => Err(format!(
                "build entry package `{identity}` was not found in `{}`",
                root.display()
            )),
            [(_, true), ..] => Err(format!(
                "build entry `{identity}` names Native package `{package}`; Native packages cannot be build entries"
            )),
            [(path, false)] => Ok(BuildEntry {
                package,
                dependency,
                path: path.clone(),
                root,
                source,
            }),
            _ => {
                let paths = matches
                    .iter()
                    .map(|(path, _)| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(format!(
                    "build entry package `{identity}` is declared in multiple files ({paths}); package names must be unique within one project or dependency"
                ))
            }
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        if self.dirty {
            self.lock.save(&self.lock_path)?;
            self.dirty = false;
        }
        Ok(())
    }

    fn push_warning(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn sync_native_providers(&mut self, keys: &[String]) -> Result<(), String> {
        for key in keys {
            let Some(dep_root) = self.root_dependency_roots.get(key).cloned() else {
                return Err(format!(
                    "dependency `{key}` was not resolved; cannot sync native providers"
                ));
            };
            let manifest_path = dep_root.join("lt.toml");
            let declared = Manifest::load_dependency_native_providers(&manifest_path)?;
            let existing_ids: Vec<NativePackageId> = self
                .root_manifest
                .native
                .keys()
                .filter(|id| id.dependency.as_deref() == Some(key.as_str()))
                .cloned()
                .collect();
            for id in existing_ids {
                let declared_provider = declared.get(&NativePackageId {
                    dependency: None,
                    package: id.package.clone(),
                });
                let provider = self
                    .root_manifest
                    .native
                    .get_mut(&id)
                    .expect("existing native provider");
                // Managed entries are owned by the dependency declaration and
                // refreshed/removed below; manual entries always win.
                provider.commands.retain(|_, command| !command.managed);
                if let Some(declared_provider) = declared_provider {
                    for (target, command) in declared_provider.iter() {
                        provider
                            .commands
                            .entry(target.to_string())
                            .or_insert_with(|| NativeProviderCommand {
                                argv: command.argv.clone(),
                                cwd: NativeCwd::Dependency,
                                managed: true,
                            });
                    }
                }
                if provider.is_empty() {
                    self.root_manifest.native.remove(&id);
                }
            }
            for (declared_id, declared_provider) in &declared {
                let id = NativePackageId {
                    dependency: Some(key.to_string()),
                    package: declared_id.package.clone(),
                };
                let provider = self.root_manifest.native.entry(id).or_default();
                for (target, command) in declared_provider.iter() {
                    provider
                        .commands
                        .entry(target.to_string())
                        .or_insert_with(|| NativeProviderCommand {
                            argv: command.argv.clone(),
                            cwd: NativeCwd::Dependency,
                            managed: true,
                        });
                }
            }
            self.root_manifest.native.retain(|id, provider| {
                id.dependency.as_deref() != Some(key.as_str()) || !provider.is_empty()
            });
        }
        self.manifest.native = self.root_manifest.native.clone();
        self.manifests
            .insert(self.root.clone(), self.manifest.clone());
        Ok(())
    }

    /// Remove managed provider entries for dependencies that are no longer in
    /// the effective dependency table (for example after a hand edit removed a
    /// dependency declaration). Manual entries are always preserved.
    fn cleanup_stale_managed_providers(&mut self, active_keys: &[String]) {
        let active: BTreeSet<&str> = active_keys.iter().map(String::as_str).collect();
        self.root_manifest.native.retain(|id, provider| {
            let Some(dependency) = &id.dependency else {
                return true;
            };
            if active.contains(dependency.as_str()) {
                return true;
            }
            provider.commands.retain(|_, command| !command.managed);
            !provider.is_empty()
        });
        self.manifest.native = self.root_manifest.native.clone();
        self.manifests
            .insert(self.root.clone(), self.manifest.clone());
    }

    fn save_root_manifest_if_native_changed(
        &mut self,
        previous_native: &BTreeMap<NativePackageId, NativeProvider>,
    ) -> Result<(), String> {
        if &self.root_manifest.native == previous_native {
            return Ok(());
        }
        let path = self.root.join("lt.toml");
        save_manifest_writes(&[(path, self.root_manifest.clone())])
    }

    /// Re-resolve one root dependency and its transitive movable closure while
    /// all other locked sources stay pinned.
    pub fn update_key(&mut self, key: &str) -> Result<(), String> {
        if let Some(error) = &self.lock_load_error {
            return Err(error.clone());
        }
        if !self.manifest.dependencies.contains_key(key) {
            return Err(format!(
                "dependency `{key}` is not declared in `{}/lt.toml`",
                self.root.display()
            ));
        }
        let previous_effective = self.manifest.clone();
        let previous_root = self.root_manifest.clone();
        let previous_manifests = self.manifests.clone();
        let previous_lock = self.lock.clone();
        let previous_dirty = self.dirty;
        let previous_roots = self.root_dependency_roots.clone();
        let mut keys: Vec<String> = self.manifest.dependencies.keys().cloned().collect();
        keys.retain(|other| other != key);
        keys.insert(0, key.to_string());
        self.warnings.clear();
        let synced = (|| -> Result<(), String> {
            let (graph, packages) = self.resolve_selected_graph(&keys, false, Some(key))?;
            self.merge_graph_into_lock(graph, packages);
            self.sync_native_providers(&[key.to_string()])?;
            self.save_root_manifest_if_native_changed(&previous_root.native)?;
            Ok(())
        })();
        if let Err(error) = synced {
            self.manifest = previous_effective;
            self.root_manifest = previous_root;
            self.manifests = previous_manifests;
            self.lock = previous_lock;
            self.dirty = previous_dirty;
            self.root_dependency_roots = previous_roots;
            self.resolved_keys.clear();
            self.root_sources.clear();
            self.root_ids.clear();
            self.package_keys.clear();
            self.fetched_anchors.clear();
            return Err(error);
        }
        self.dirty = true;
        Ok(())
    }

    pub fn update_all(&mut self) -> Result<(), String> {
        let previous_effective = self.manifest.clone();
        let previous_root = self.root_manifest.clone();
        let previous_members = self.members.clone();
        let previous_origin = self.dep_origin.clone();
        let previous_manifests = self.manifests.clone();
        let previous_selected = self.selected_profiles.clone();
        let previous_lock = self.lock.clone();
        let previous_dirty = self.dirty;
        let previous_roots = self.root_dependency_roots.clone();
        let previous_warnings = self.warnings.clone();
        let previous_lock_load_error = self.lock_load_error.clone();
        let original_selected = self.selected_profiles.clone();
        let original_keys: Vec<String> = self.manifest.dependencies.keys().cloned().collect();
        let mut known_profiles: BTreeSet<String> = BTreeSet::new();
        for name in self.root_manifest.profile_names() {
            known_profiles.insert(name.to_string());
        }
        for (_, member_base) in &self.member_bases {
            for name in member_base.profile_names() {
                known_profiles.insert(name.to_string());
            }
        }
        let mut stacks: BTreeSet<Vec<String>> = BTreeSet::new();
        stacks.insert(Vec::new());
        for name in &known_profiles {
            stacks.insert(vec![name.clone()]);
        }
        for profiles in self.lock.graphs.keys() {
            if profiles.iter().all(|name| known_profiles.contains(name)) {
                stacks.insert(profiles.clone());
            }
        }
        if original_selected
            .iter()
            .all(|name| known_profiles.contains(name))
        {
            stacks.insert(original_selected.clone());
        }
        let synced = (|| -> Result<(), String> {
            self.warnings.clear();
            let mut graphs = BTreeMap::new();
            let mut packages = BTreeMap::new();
            let mut captured_roots = HashMap::new();
            for stack in &stacks {
                self.apply_selected_profiles(stack)?;
                let keys: Vec<String> = self.manifest.dependencies.keys().cloned().collect();
                let (graph, graph_packages) = self.resolve_selected_graph(&keys, true, None)?;
                packages.extend(graph_packages);
                graphs.insert(stack.clone(), graph);
                if stack == &original_selected {
                    captured_roots = self.root_dependency_roots.clone();
                }
            }
            self.lock.graphs = graphs;
            self.lock.packages = packages;
            self.lock.sync_roots();
            self.apply_selected_profiles(&original_selected)?;
            self.root_dependency_roots = captured_roots;
            self.sync_native_providers(&original_keys)?;
            self.cleanup_stale_managed_providers(&original_keys);
            self.save_root_manifest_if_native_changed(&previous_root.native)?;
            Ok(())
        })();
        if let Err(error) = synced {
            self.manifest = previous_effective;
            self.root_manifest = previous_root;
            self.members = previous_members;
            self.dep_origin = previous_origin;
            self.manifests = previous_manifests;
            self.selected_profiles = previous_selected;
            self.lock = previous_lock;
            self.dirty = previous_dirty;
            self.root_dependency_roots = previous_roots;
            self.warnings = previous_warnings;
            self.lock_load_error = previous_lock_load_error;
            self.resolved_keys.clear();
            self.root_sources.clear();
            self.root_ids.clear();
            self.package_keys.clear();
            self.fetched_anchors.clear();
            return Err(error);
        }
        // Only the lock-derived error is repaired by `update --all`; a
        // malformed manifest error must stay visible.
        self.lock_load_error = None;
        self.dirty = true;
        Ok(())
    }

    fn resolve_selected_graph(
        &mut self,
        keys: &[String],
        all_movable: bool,
        target_key: Option<&str>,
    ) -> Result<(LockGraph, BTreeMap<String, LockPackage>), String> {
        let previous_updating = self.updating;
        self.updating = true;
        let result = (|| -> Result<(LockGraph, BTreeMap<String, LockPackage>), String> {
            self.fetched_anchors.clear();
            self.root_dependency_roots.clear();
            let mut solver = Solver::new(self, all_movable, target_key.map(str::to_string));
            let solution = solver.solve(keys)?;
            let profiles = self.selected_profiles.clone();
            let (graph, packages) = self.materialize_solution(&solution, &profiles)?;
            for edge in &solution.root_edges {
                let Some(decision) = solution.decisions.get(&edge.source) else {
                    continue;
                };
                let root = match &decision.candidate {
                    Candidate::Path { root } => Some(root.clone()),
                    Candidate::Git { root, .. } => Some(root.clone()),
                    Candidate::Registry {
                        version,
                        checksum,
                        entry,
                        package,
                        ..
                    } => Some(self.ensure_registry_tree(entry, package, version, checksum)?),
                };
                if let Some(root) = root {
                    self.root_dependency_roots.insert(edge.key.clone(), root);
                }
            }
            self.resolved_keys.clear();
            self.root_sources.clear();
            self.root_ids.clear();
            self.package_keys.clear();
            self.fetched_anchors.clear();
            Ok((graph, packages))
        })();
        self.updating = previous_updating;
        result
    }

    fn merge_graph_into_lock(&mut self, graph: LockGraph, packages: BTreeMap<String, LockPackage>) {
        let profiles = graph.profiles.clone();
        for (id, package) in packages {
            self.lock.packages.insert(id, package);
        }
        self.lock.set_graph(&profiles, graph.roots);
        self.prune_lock();
        self.lock.sync_roots();
    }

    fn dependency_edit_stacks(&self) -> BTreeSet<Vec<String>> {
        let mut known_profiles: BTreeSet<String> = BTreeSet::new();
        for name in self.root_manifest.profile_names() {
            known_profiles.insert(name.to_string());
        }
        for (_, member_base) in &self.member_bases {
            for name in member_base.profile_names() {
                known_profiles.insert(name.to_string());
            }
        }
        let mut stacks: BTreeSet<Vec<String>> = BTreeSet::new();
        stacks.insert(Vec::new());
        for name in &known_profiles {
            stacks.insert(vec![name.clone()]);
        }
        for profiles in self.lock.graphs.keys() {
            if profiles.iter().all(|name| known_profiles.contains(name)) {
                stacks.insert(profiles.clone());
            }
        }
        if self
            .selected_profiles
            .iter()
            .all(|name| known_profiles.contains(name))
        {
            stacks.insert(self.selected_profiles.clone());
        }
        stacks
    }

    fn dependency_specs_for_stacks(
        &self,
        stacks: &BTreeSet<Vec<String>>,
        key: &str,
    ) -> BTreeMap<Vec<String>, Option<DepSpec>> {
        let mut specs = BTreeMap::new();
        for stack in stacks {
            let spec = self
                .effective_workspace_for(stack)
                .ok()
                .and_then(|(manifest, _, _, _)| manifest.dependencies.get(key).cloned());
            specs.insert(stack.clone(), spec);
        }
        specs
    }

    fn dependency_edit_target(&self, operation: &str) -> Result<DependencyEditTarget, String> {
        if self.selected_profiles.len() > 1 {
            return Err(format!(
                "`lt {operation}` cannot edit multiple project profiles ({}); pass a single `--profile` or `--base`",
                self.selected_profiles.join(", ")
            ));
        }
        if let Some(name) = self.selected_profiles.first() {
            let member_owner = self
                .member_bases
                .iter()
                .position(|(dir, _)| dir == &self.origin_root && dir != &self.root);
            let root_dir = if self.root == Path::new(".") {
                PathBuf::from(".")
            } else {
                self.root.clone()
            };
            let matching_members: Vec<usize> = self
                .member_bases
                .iter()
                .enumerate()
                .filter(|(_, (_, member_base))| member_base.profiles.contains_key(name))
                .map(|(index, _)| index)
                .collect();
            let owner = match member_owner {
                Some(index) if self.member_bases[index].1.profiles.contains_key(name) => {
                    Some(index)
                }
                _ if self.root_manifest.profiles.contains_key(name) => None,
                _ => match matching_members.as_slice() {
                    [index] => Some(*index),
                    [] => {
                        let mut bases = self
                            .member_bases
                            .iter()
                            .map(|(dir, _)| dir.clone())
                            .collect::<Vec<_>>();
                        if let Some(index) = member_owner {
                            bases.insert(0, self.member_bases[index].0.clone());
                        }
                        bases.push(root_dir.clone());
                        for base in &bases {
                            let lt_path = base.join("lt.profiles").join(format!("{name}.lt"));
                            if lt_path.is_file() {
                                return Err(format!(
                                    "cannot edit project profile `{name}`: generated profile file `{}` cannot be rewritten; edit it directly",
                                    lt_path.display()
                                ));
                            }
                        }
                        return Err(format!("unknown project profile `{name}`"));
                    }
                    multiple => {
                        let locations = multiple
                            .iter()
                            .map(|index| {
                                self.member_bases[*index]
                                    .0
                                    .join("lt.toml")
                                    .display()
                                    .to_string()
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(format!(
                            "project profile `{name}` is defined in multiple workspace manifests ({locations}); run from the owning member or edit the definition directly"
                        ));
                    }
                },
            };
            let owner_dir = match owner {
                Some(index) => self.member_bases[index].0.clone(),
                None => root_dir,
            };
            let lt_path = owner_dir.join("lt.profiles").join(format!("{name}.lt"));
            if lt_path.is_file() {
                return Err(format!(
                    "cannot edit project profile `{name}`: generated profile file `{}` cannot be rewritten; edit it directly",
                    lt_path.display()
                ));
            }
            let layer = match owner {
                Some(index) => self.member_bases[index].1.profiles.get(name),
                None => self.root_manifest.profiles.get(name),
            }
            .ok_or_else(|| format!("unknown project profile `{name}`"))?;
            let save_path = match &layer.source {
                ProfileSource::Inline => owner_dir.join("lt.toml"),
                ProfileSource::File(path)
                    if path.extension().and_then(|ext| ext.to_str()) == Some("lt") =>
                {
                    return Err(format!(
                        "cannot edit project profile `{name}`: generated profile file `{}` cannot be rewritten; edit it directly",
                        path.display()
                    ));
                }
                ProfileSource::LtFile(path) => {
                    return Err(format!(
                        "cannot edit project profile `{name}`: generated profile file `{}` cannot be rewritten; edit it directly",
                        path.display()
                    ));
                }
                ProfileSource::File(path) => path.clone(),
            };
            return Ok(DependencyEditTarget::Profile {
                owner,
                name: name.clone(),
                owner_dir,
                save_path,
            });
        }
        let member_index = self
            .members
            .iter()
            .position(|(dir, _)| dir == &self.origin_root && dir != &self.root);
        let target_dir = match member_index {
            Some(index) => self.members[index].0.clone(),
            None => {
                if self.root == Path::new(".") {
                    PathBuf::from(".")
                } else {
                    self.root.clone()
                }
            }
        };
        Ok(DependencyEditTarget::Base {
            member_index,
            target_dir,
        })
    }

    fn refresh_lock_after_dependency_edit(
        &mut self,
        stacks: &BTreeSet<Vec<String>>,
        key: &str,
        before: &BTreeMap<Vec<String>, Option<DepSpec>>,
        force_resolve_selected: bool,
    ) -> Result<(), String> {
        let original_selected = self.selected_profiles.clone();
        let mut new_graphs = BTreeMap::new();
        let mut packages = self.lock.packages.clone();
        let mut captured_roots = HashMap::new();
        for stack in stacks {
            self.apply_selected_profiles(stack)?;
            let after_spec = self.manifest.dependencies.get(key).cloned();
            let before_spec = before.get(stack).cloned().flatten();
            let has_graph = self.lock.graphs.contains_key(stack);
            let force_selected = force_resolve_selected && stack == &original_selected;
            let changed = before_spec != after_spec;
            if !changed && has_graph && !force_selected {
                if let Some(graph) = self.lock.graphs.get(stack) {
                    new_graphs.insert(stack.clone(), graph.clone());
                }
                continue;
            }
            let keys: Vec<String> = self.manifest.dependencies.keys().cloned().collect();
            let target_key = if after_spec.is_some() && (changed || force_selected) {
                Some(key)
            } else {
                None
            };
            let (graph, graph_packages) = self.resolve_selected_graph(&keys, false, target_key)?;
            packages.extend(graph_packages);
            new_graphs.insert(stack.clone(), graph);
            if stack == &original_selected {
                captured_roots = self.root_dependency_roots.clone();
            }
        }
        self.lock.graphs = new_graphs;
        self.lock.packages = packages;
        self.prune_lock();
        self.lock.sync_roots();
        self.apply_selected_profiles(&original_selected)?;
        self.root_dependency_roots = captured_roots;
        Ok(())
    }

    pub fn add(&mut self, key: &str, spec: DepSpec) -> Result<(), String> {
        validate_spec(key, &spec)?;
        if let Some(error) = &self.lock_load_error {
            return Err(error.clone());
        }
        let previous_effective = self.manifest.clone();
        let previous_root = self.root_manifest.clone();
        let previous_members = self.members.clone();
        let previous_bases = self.member_bases.clone();
        let previous_origin = self.dep_origin.clone();
        let previous_manifests = self.manifests.clone();
        let previous_lock = self.lock.clone();
        let previous_dirty = self.dirty;
        let previous_mode = self.mode;
        let previous_roots = self.root_dependency_roots.clone();
        let previous_selected = self.selected_profiles.clone();
        let previous_warnings = self.warnings.clone();

        let target = self.dependency_edit_target("add")?;
        let target_dir = match &target {
            DependencyEditTarget::Base { target_dir, .. } => target_dir.clone(),
            DependencyEditTarget::Profile { owner_dir, .. } => owner_dir.clone(),
        };
        if let Some(owner) = self.dep_origin.get(key) {
            if owner != &target_dir {
                return Err(format!(
                    "dependency `{key}` is already declared in `{}`; remove it there before adding it from `{}`",
                    owner.join("lt.toml").display(),
                    target_dir.join("lt.toml").display()
                ));
            }
        }

        let stacks = self.dependency_edit_stacks();
        let before = self.dependency_specs_for_stacks(&stacks, key);
        let written = (|| -> Result<(), String> {
            self.mode = Mode::Update;
            match &target {
                DependencyEditTarget::Base { member_index, .. } => match member_index {
                    Some(index) => {
                        self.members[*index]
                            .1
                            .dependencies
                            .insert(key.to_string(), spec.clone());
                        if let Some((_, base)) = self
                            .member_bases
                            .iter_mut()
                            .find(|(dir, _)| dir == &self.members[*index].0)
                        {
                            base.set_base_dependency(key, &spec);
                        }
                    }
                    None => {
                        self.root_manifest.set_base_dependency(key, &spec);
                    }
                },
                DependencyEditTarget::Profile { owner, name, .. } => {
                    let layer = match owner {
                        Some(index) => self.member_bases[*index].1.profiles.get_mut(name),
                        None => self.root_manifest.profiles.get_mut(name),
                    }
                    .ok_or_else(|| format!("unknown project profile `{name}`"))?;
                    layer.set_dependency(key, &spec)?;
                }
            }
            self.warnings.clear();
            self.refresh_lock_after_dependency_edit(&stacks, key, &before, true)?;
            self.sync_native_providers(&[key.to_string()])?;
            let mut writes: Vec<DependencyWrite> = Vec::new();
            match &target {
                DependencyEditTarget::Base {
                    member_index,
                    target_dir,
                } => match member_index {
                    Some(index) => {
                        let manifest = self
                            .member_bases
                            .iter()
                            .find(|(dir, _)| dir == &self.members[*index].0)
                            .map(|(_, manifest)| manifest.clone())
                            .unwrap_or_else(|| self.member_bases[*index].1.clone());
                        writes.push(DependencyWrite::Manifest(
                            target_dir.join("lt.toml"),
                            manifest,
                        ));
                        if self.root_manifest.native != previous_root.native {
                            writes.push(DependencyWrite::Manifest(
                                self.root.join("lt.toml"),
                                self.root_manifest.clone(),
                            ));
                        }
                    }
                    None => writes.push(DependencyWrite::Manifest(
                        self.root.join("lt.toml"),
                        self.root_manifest.clone(),
                    )),
                },
                DependencyEditTarget::Profile {
                    owner,
                    name,
                    owner_dir,
                    save_path,
                } => {
                    let source = match owner {
                        Some(index) => self.member_bases[*index]
                            .1
                            .profiles
                            .get(name)
                            .map(|layer| layer.source.clone()),
                        None => self
                            .root_manifest
                            .profiles
                            .get(name)
                            .map(|layer| layer.source.clone()),
                    };
                    match source {
                        Some(ProfileSource::Inline) => {
                            let manifest = match owner {
                                Some(index) => self.member_bases[*index].1.clone(),
                                None => self.root_manifest.clone(),
                            };
                            writes.push(DependencyWrite::Manifest(
                                owner_dir.join("lt.toml"),
                                manifest,
                            ));
                        }
                        Some(ProfileSource::LtFile(path)) => {
                            return Err(format!(
                                "cannot edit project profile `{name}`: generated profile file `{}` cannot be rewritten; edit it directly",
                                path.display()
                            ));
                        }
                        Some(ProfileSource::File(_)) => {
                            let layer = match owner {
                                Some(index) => {
                                    self.member_bases[*index].1.profiles.get(name).cloned()
                                }
                                None => self.root_manifest.profiles.get(name).cloned(),
                            }
                            .ok_or_else(|| format!("unknown project profile `{name}`"))?;
                            writes.push(DependencyWrite::Profile(save_path.clone(), layer));
                        }
                        None => {
                            return Err(format!("unknown project profile `{name}`"));
                        }
                    }
                    if self.root_manifest.native != previous_root.native {
                        let root_path = self.root.join("lt.toml");
                        if !writes.iter().any(
                            |write| matches!(write, DependencyWrite::Manifest(path, _) if path == &root_path),
                        ) {
                            writes.push(DependencyWrite::Manifest(
                                root_path,
                                self.root_manifest.clone(),
                            ));
                        }
                    }
                }
            }
            save_dependency_writes(&writes)
        })();
        if let Err(error) = written {
            self.manifest = previous_effective;
            self.root_manifest = previous_root;
            self.members = previous_members;
            self.member_bases = previous_bases;
            self.dep_origin = previous_origin;
            self.manifests = previous_manifests;
            self.lock = previous_lock;
            self.dirty = previous_dirty;
            self.mode = previous_mode;
            self.root_dependency_roots = previous_roots;
            self.selected_profiles = previous_selected;
            self.warnings = previous_warnings;
            self.resolved_keys.clear();
            self.root_sources.clear();
            self.root_ids.clear();
            self.package_keys.clear();
            self.fetched_anchors.clear();
            return Err(error);
        }
        self.dirty = true;
        Ok(())
    }

    pub fn remove(&mut self, key: &str) -> Result<(), String> {
        if let Some(error) = &self.lock_load_error {
            return Err(error.clone());
        }
        let previous_effective = self.manifest.clone();
        let previous_root = self.root_manifest.clone();
        let previous_members = self.members.clone();
        let previous_bases = self.member_bases.clone();
        let previous_origin = self.dep_origin.clone();
        let previous_manifests = self.manifests.clone();
        let previous_lock = self.lock.clone();
        let previous_dirty = self.dirty;
        let previous_mode = self.mode;
        let previous_roots = self.root_dependency_roots.clone();
        let previous_selected = self.selected_profiles.clone();
        let previous_warnings = self.warnings.clone();

        let target = self.dependency_edit_target("remove")?;
        if matches!(target, DependencyEditTarget::Base { .. })
            && !self.manifest.dependencies.contains_key(key)
        {
            return Err(format!("`{key}` is not a dependency"));
        }
        let stacks = self.dependency_edit_stacks();
        let before = self.dependency_specs_for_stacks(&stacks, key);
        let written = (|| -> Result<(), String> {
            let mut writes: Vec<DependencyWrite> = Vec::new();
            let mut base_root_changed = false;
            let mut base_native_changed = false;
            let mut changed_members: Vec<PathBuf> = Vec::new();
            let mut changed_profile_files: Vec<PathBuf> = Vec::new();
            match &target {
                DependencyEditTarget::Base { .. } => {
                    base_root_changed = self.root_manifest.remove_base_dependency(key);
                    let native_before = self.root_manifest.native.len();
                    self.root_manifest
                        .native
                        .retain(|id, _| id.dependency.as_deref() != Some(key));
                    base_native_changed = self.root_manifest.native.len() != native_before;
                    for (dir, member_base) in &mut self.member_bases {
                        if member_base.remove_base_dependency(key) {
                            changed_members.push(dir.clone());
                        }
                    }
                    if !base_root_changed && changed_members.is_empty() && !base_native_changed {
                        return Err(format!("`{key}` is not declared in a workspace manifest"));
                    }
                    for layer in self.root_manifest.profiles.values_mut() {
                        if layer.clear_dependency_remove_paths(key) {
                            match &layer.source {
                                ProfileSource::Inline => {
                                    base_root_changed = true;
                                }
                                ProfileSource::File(path) => {
                                    changed_profile_files.push(path.clone())
                                }
                                ProfileSource::LtFile(_) => {}
                            }
                        }
                    }
                    for (dir, member_base) in &mut self.member_bases {
                        for layer in member_base.profiles.values_mut() {
                            if layer.clear_dependency_remove_paths(key) {
                                match &layer.source {
                                    ProfileSource::Inline => {
                                        if !changed_members.iter().any(|member| member == dir) {
                                            changed_members.push(dir.clone());
                                        }
                                    }
                                    ProfileSource::File(path) => {
                                        changed_profile_files.push(path.clone())
                                    }
                                    ProfileSource::LtFile(_) => {}
                                }
                            }
                        }
                    }
                    self.manifest.dependencies.remove(key);
                    self.manifest.native = self.root_manifest.native.clone();
                }
                DependencyEditTarget::Profile { owner, name, .. } => {
                    let effective_has_key = self.manifest.dependencies.contains_key(key);
                    let layer = match owner {
                        Some(index) => self.member_bases[*index].1.profiles.get_mut(name),
                        None => self.root_manifest.profiles.get_mut(name),
                    }
                    .ok_or_else(|| format!("unknown project profile `{name}`"))?;
                    if !layer.remove_dependency(key) {
                        if layer.has_dependency_remove_path(key) || !effective_has_key {
                            return Err(format!(
                                "`{key}` is not declared in project profile `{name}` dependencies"
                            ));
                        }
                        layer.add_dependency_remove_path(key);
                    }
                }
            }
            self.refresh_lock_after_dependency_edit(&stacks, key, &before, false)?;
            match &target {
                DependencyEditTarget::Base { .. } => {
                    if base_root_changed || base_native_changed {
                        writes.push(DependencyWrite::Manifest(
                            self.root.join("lt.toml"),
                            self.root_manifest.clone(),
                        ));
                    }
                    for dir in &changed_members {
                        if let Some((_, member_base)) = self
                            .member_bases
                            .iter()
                            .find(|(member_dir, _)| member_dir == dir)
                        {
                            writes.push(DependencyWrite::Manifest(
                                dir.join("lt.toml"),
                                member_base.clone(),
                            ));
                        }
                    }
                    for path in &changed_profile_files {
                        let layer = self
                            .root_manifest
                            .profiles
                            .values()
                            .find(|layer| matches!(&layer.source, ProfileSource::File(p) if p == path))
                            .or_else(|| {
                                self.member_bases.iter().find_map(|(_, manifest)| {
                                    manifest.profiles.values().find(|layer| {
                                        matches!(&layer.source, ProfileSource::File(p) if p == path)
                                    })
                                })
                            })
                            .cloned()
                            .ok_or_else(|| {
                                format!("cannot find changed project profile `{}`", path.display())
                            })?;
                        writes.push(DependencyWrite::Profile(path.clone(), layer));
                    }
                }
                DependencyEditTarget::Profile {
                    owner,
                    name,
                    owner_dir,
                    save_path,
                } => {
                    let source = match owner {
                        Some(index) => self.member_bases[*index]
                            .1
                            .profiles
                            .get(name)
                            .map(|layer| layer.source.clone()),
                        None => self
                            .root_manifest
                            .profiles
                            .get(name)
                            .map(|layer| layer.source.clone()),
                    };
                    match source {
                        Some(ProfileSource::Inline) => {
                            let manifest = match owner {
                                Some(index) => self.member_bases[*index].1.clone(),
                                None => self.root_manifest.clone(),
                            };
                            writes.push(DependencyWrite::Manifest(
                                owner_dir.join("lt.toml"),
                                manifest,
                            ));
                        }
                        Some(ProfileSource::LtFile(path)) => {
                            return Err(format!(
                                "cannot edit project profile `{name}`: generated profile file `{}` cannot be rewritten; edit it directly",
                                path.display()
                            ));
                        }
                        Some(ProfileSource::File(_)) => {
                            let layer = match owner {
                                Some(index) => {
                                    self.member_bases[*index].1.profiles.get(name).cloned()
                                }
                                None => self.root_manifest.profiles.get(name).cloned(),
                            }
                            .ok_or_else(|| format!("unknown project profile `{name}`"))?;
                            writes.push(DependencyWrite::Profile(save_path.clone(), layer));
                        }
                        None => {
                            return Err(format!("unknown project profile `{name}`"));
                        }
                    }
                }
            }
            save_dependency_writes(&writes)
        })();
        if let Err(error) = written {
            self.manifest = previous_effective;
            self.root_manifest = previous_root;
            self.members = previous_members;
            self.member_bases = previous_bases;
            self.dep_origin = previous_origin;
            self.manifests = previous_manifests;
            self.lock = previous_lock;
            self.dirty = previous_dirty;
            self.mode = previous_mode;
            self.root_dependency_roots = previous_roots;
            self.selected_profiles = previous_selected;
            self.warnings = previous_warnings;
            self.resolved_keys.clear();
            self.root_sources.clear();
            self.root_ids.clear();
            self.package_keys.clear();
            self.fetched_anchors.clear();
            return Err(error);
        }
        self.dirty = true;
        Ok(())
    }

    fn prune_lock(&mut self) {
        let mut live: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = self.lock.all_root_ids();
        while let Some(id) = stack.pop() {
            if !live.insert(id.clone()) {
                continue;
            }
            if let Some(package) = self.lock.packages.get(&id) {
                for edge in &package.dependencies {
                    stack.push(edge.id.clone());
                }
            }
        }
        self.lock.packages.retain(|id, _| live.contains(id));
    }

    fn collect_package_ids(&self, roots: impl IntoIterator<Item = String>) -> HashSet<String> {
        let mut live: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = roots.into_iter().collect();
        while let Some(id) = stack.pop() {
            if !live.insert(id.clone()) {
                continue;
            }
            if let Some(package) = self.lock.packages.get(&id) {
                for edge in &package.dependencies {
                    stack.push(edge.id.clone());
                }
            }
        }
        live
    }

    fn vendor_selected_ids(&self) -> Result<HashSet<String>, String> {
        let Some(roots) = self.lock.roots_for(&self.selected_profiles) else {
            if self.manifest.dependencies.is_empty() {
                return Ok(HashSet::new());
            }
            let label = if self.selected_profiles.is_empty() {
                "base dependency graph".to_string()
            } else {
                format!(
                    "dependency graph for project profile `{}`",
                    self.selected_profiles.join(",")
                )
            };
            return Err(format!("{label} is not locked; run `lt update --all`"));
        };
        Ok(self.collect_package_ids(roots.values().cloned()))
    }

    fn vendor_all_ids(&self) -> HashSet<String> {
        if self.lock.graphs.is_empty() {
            self.collect_package_ids(self.lock.roots.values().cloned())
        } else {
            self.collect_package_ids(
                self.lock
                    .graphs
                    .values()
                    .flat_map(|graph| graph.roots.values().cloned()),
            )
        }
    }

    fn vendor_package_ids(&mut self, ids: &HashSet<String>) -> Result<usize, String> {
        let packages = self
            .lock
            .packages
            .values()
            .filter(|package| ids.contains(&package.id))
            .cloned()
            .collect::<Vec<_>>();
        let mut count = 0;
        for package in packages {
            match package.kind.as_str() {
                "git" => {
                    let Some(commit) = package.commit.clone() else {
                        continue;
                    };
                    let target = self.vendor_path(&package.source, &commit);
                    if !target.is_dir() {
                        let url = package_clone_url(&package)?;
                        let checkout = self.ensure_checkout(&package.source, &url, &commit)?;
                        copy_dir_atomic(&checkout, &target)?;
                    }
                    self.verify_files(
                        &target.join(&package.root),
                        &package.source,
                        &package.files,
                    )?;
                    count += 1;
                }
                "registry" => {
                    let Some(checksum) = package.checksum.clone() else {
                        continue;
                    };
                    let target = self.vendor_registry_path(&checksum);
                    if !target.is_dir() {
                        let (entry, name, version) =
                            self.registry_identity_for_package(&package)?;
                        let extracted = registry::fetch_archive(
                            &entry,
                            &name,
                            &version,
                            &checksum,
                            &self.cache_dir,
                            self.offline,
                        )?;
                        copy_dir_atomic(&extracted, &target)?;
                    }
                    self.verify_files(&target, &package.source, &package.files)?;
                    count += 1;
                }
                _ => {}
            }
        }
        Ok(count)
    }

    /// Copy locked git and registry packages reachable from the selected
    /// effective profile graph into `vendor/`.
    pub fn vendor(&mut self) -> Result<usize, String> {
        let ids = self.vendor_selected_ids()?;
        self.vendor_package_ids(&ids)
    }

    /// Copy locked git and registry packages reachable from every locked
    /// profile graph into `vendor/`.
    pub fn vendor_all_profiles(&mut self) -> Result<usize, String> {
        let ids = self.vendor_all_ids();
        self.vendor_package_ids(&ids)
    }

    pub fn publish(
        &mut self,
        registry: Option<&str>,
        attestation: Option<&Path>,
        oidc: bool,
    ) -> Result<(), String> {
        let origin_root = self.origin_root.clone();
        let origin_manifest_path = origin_root.join("lt.toml");
        let package_manifest = if origin_root == self.root {
            self.root_manifest.clone()
        } else if origin_manifest_path.is_file() {
            Manifest::load(&origin_manifest_path)?
        } else {
            return Err(format!("`{}` has no `lt.toml`", origin_root.display()));
        };
        let Some(package) = package_manifest.package.clone() else {
            return Err("`[package]` metadata is required to publish".to_string());
        };
        validate_publish_native_providers(&origin_root, &origin_manifest_path, &package_manifest)?;
        let contexts = self.validate_publish_profiles()?;
        let config = registry::RegistryConfig::load()?;
        for (key, spec) in &package_manifest.dependencies {
            if spec.path.is_some() {
                return Err(format!(
                    "cannot publish dependency `{key}`: path dependencies are not allowed in registry packages"
                ));
            }
            if spec.git.is_some() {
                return Err(format!(
                    "cannot publish dependency `{key}`: git dependencies are not allowed in registry packages"
                ));
            }
            let Some(alias) = &spec.registry else {
                return Err(format!(
                    "cannot publish dependency `{key}`: missing registry"
                ));
            };
            config
                .resolve(alias)
                .map_err(|error| format!("cannot publish dependency `{key}`: {error}"))?;
        }
        let mut out_dirs: BTreeSet<String> = BTreeSet::new();
        if let Some(out) = &package_manifest.build.out {
            let normalized = normalize_subdir(out);
            if normalized != "." {
                out_dirs.insert(normalized);
            }
        }
        for context in &contexts {
            validate_publish_effective_dependencies(
                &context.root_manifest,
                &config,
                &context.label,
                &context.command,
            )?;
            let effective_origin = if origin_root == self.root {
                Some(&context.root_manifest)
            } else {
                context
                    .members
                    .iter()
                    .find(|(dir, _)| normalize_path(dir.clone()) == origin_root)
                    .map(|(_, manifest)| manifest)
            };
            if let Some(effective) = effective_origin {
                if let Some(out) = &effective.build.out {
                    let normalized = normalize_subdir(out);
                    if normalized != "." {
                        out_dirs.insert(normalized);
                    }
                }
                if let Err(error) = validate_publish_native_providers(
                    &origin_root,
                    &origin_manifest_path,
                    effective,
                ) {
                    return Err(format!(
                        "cannot publish {} for command `{}`: {error}",
                        context.label, context.command
                    ));
                }
            }
            for (member_dir, member_manifest) in &context.members {
                let Some(out) = &member_manifest.build.out else {
                    continue;
                };
                let normalized = normalize_subdir(out);
                if normalized == "." {
                    continue;
                }
                let relative_dir = normalize_path(member_dir.clone());
                let Ok(relative) = relative_dir.strip_prefix(&origin_root) else {
                    continue;
                };
                let out_path = if relative.as_os_str().is_empty() {
                    normalized
                } else {
                    lock_path(&relative.join(normalized))
                };
                out_dirs.insert(out_path);
            }
        }
        let (registry_name, entry) = match registry {
            Some(name) => (name.to_string(), config.resolve(name)?),
            None => config.default_entry()?,
        };
        let token = if oidc {
            let oidc_token = oidc_source_token()?;
            Some(registry::exchange_oidc(&entry, &oidc_token)?)
        } else {
            config.token(&registry_name)?
        };
        // Read and validate local inputs before mutating registry state.
        let attestation_bytes = match attestation {
            Some(path) => {
                Some(std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?)
            }
            None => None,
        };
        let out_dirs: Vec<String> = out_dirs.into_iter().collect();
        let archive = build_publish_archive_with_out_dirs(
            &origin_root,
            &package_manifest,
            &package.name,
            &package.version,
            &out_dirs,
        )?;
        let published = registry::publish_archive(
            &entry,
            &package.name,
            &package.version,
            &archive,
            token.as_deref(),
        );
        if let Err(error) = published {
            // Retrying with an attestation after a successful publish hits
            // 409; only continue if the published archive is byte-identical
            // to the one built locally.
            if attestation_bytes.is_none() || !error.contains("already published") {
                return Err(error);
            }
            verify_published_archive_checksum(
                &entry,
                &package.name,
                &package.version,
                &archive,
                &self.cache_dir,
            )
            .map_err(|checksum_error| format!("{error}; {checksum_error}"))?;
        }
        if let Some(bytes) = attestation_bytes {
            registry::upload_attestation(
                &entry,
                &package.name,
                &package.version,
                &bytes,
                token.as_deref(),
            )?;
        }
        Ok(())
    }

    pub fn yank(
        &mut self,
        package: &str,
        version: &str,
        registry: Option<&str>,
        yanked: bool,
    ) -> Result<(), String> {
        let config = registry::RegistryConfig::load()?;
        let (registry_name, entry) = match registry {
            Some(name) => (name.to_string(), config.resolve(name)?),
            None => config.default_entry()?,
        };
        let token = config.token(&registry_name)?;
        registry::yank_version(&entry, package, version, yanked, token.as_deref())
    }

    fn is_workspace_package_root(&self, root: &Path) -> bool {
        if root == self.root {
            return true;
        }
        self.members
            .iter()
            .any(|(member_dir, _)| member_dir == root)
    }

    fn manifest_at(&mut self, root: &Path, required: bool) -> Result<Manifest, String> {
        let root = normalize_path(root.to_path_buf());
        if let Some(manifest) = self.manifests.get(&root) {
            return Ok(manifest.clone());
        }
        let path = if root == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            root.join("lt.toml")
        };
        let manifest = if path.is_file() {
            Manifest::load_ignoring_native(&path)?
        } else if required {
            return Err(format!(
                "`{}` has no `lt.toml`; a dependency must declare its own manifest",
                root.display()
            ));
        } else {
            Manifest::default()
        };
        self.manifests.insert(root, manifest.clone());
        Ok(manifest)
    }

    fn tags(&mut self, url: &str) -> Result<Vec<(Version, String, String)>, String> {
        if self.offline {
            return Err(format!(
                "offline: cannot list tags of `{url}`; run `lt update` online first"
            ));
        }
        if !self.tags.contains_key(url) {
            let output = run_git(
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .as_path(),
                &["ls-remote", "--tags", url],
            )?;
            let mut peeled: HashMap<String, String> = HashMap::new();
            let mut direct: HashMap<String, String> = HashMap::new();
            for line in output.lines() {
                let mut parts = line.split_whitespace();
                let (Some(sha), Some(reference)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let Some(tag) = reference.strip_prefix("refs/tags/") else {
                    continue;
                };
                if let Some(name) = tag.strip_suffix("^{}") {
                    peeled.insert(name.to_string(), sha.to_string());
                } else {
                    direct.insert(tag.to_string(), sha.to_string());
                }
            }
            let mut tags: Vec<(Version, String, String)> = Vec::new();
            let mut commits: HashMap<String, String> = HashMap::new();
            for (tag, sha) in direct {
                let commit = peeled.get(&tag).cloned().unwrap_or(sha);
                commits.insert(tag.clone(), commit.clone());
                if let Some(version) = Version::parse_tag(&tag) {
                    tags.push((version, commit, tag));
                }
            }
            tags.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
            self.tag_commits.insert(url.to_string(), commits);
            self.tags.insert(url.to_string(), tags);
        }
        Ok(self.tags.get(url).cloned().unwrap_or_default())
    }

    fn tag_commit(&mut self, url: &str, tag: &str) -> Result<Option<String>, String> {
        if self.offline {
            return Err(format!(
                "offline: cannot inspect tags of `{url}`; run `lt update` online first"
            ));
        }
        if !self.tag_commits.contains_key(url) {
            self.tags(url)?;
        }
        Ok(self
            .tag_commits
            .get(url)
            .and_then(|commits| commits.get(tag))
            .cloned())
    }

    fn checkout(
        &mut self,
        source: &str,
        url: &str,
        commit: &str,
        subdir: &str,
    ) -> Result<PathBuf, String> {
        let base = if !self.updating && self.vendor_path(source, commit).is_dir() {
            self.vendor_path(source, commit)
        } else {
            self.ensure_checkout(source, url, commit)?
        };
        let root = if subdir.is_empty() || subdir == "." {
            base
        } else {
            normalize_path(base.join(subdir))
        };
        if !root.is_dir() {
            return Err(format!(
                "dependency `{source}` has no package root `{subdir}`"
            ));
        }
        Ok(root)
    }

    fn ensure_checkout(
        &mut self,
        source: &str,
        url: &str,
        commit: &str,
    ) -> Result<PathBuf, String> {
        let target = self
            .cache_dir
            .join("checkouts")
            .join(source_hash(source))
            .join(commit);
        if target.is_dir() {
            sanitize_symlinks(&target)?;
            return Ok(target);
        }
        if self.offline {
            return Err(format!(
                "offline: `{source}` at {commit} is not cached; run `lt update` or `lt vendor` online first"
            ));
        }
        let parent = target.parent().expect("checkout has a parent");
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
        let temporary = parent.join(format!(".{}", temporary_name()));
        let _ = std::fs::remove_dir_all(&temporary);
        let prepared = (|| {
            run_git(
                parent,
                &[
                    "clone",
                    "--quiet",
                    "--no-checkout",
                    url,
                    temporary
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(".tmp"),
                ],
            )?;
            run_git(&temporary, &["fetch", "--quiet", "origin", commit])?;
            // Lock checksums must be byte-identical on every platform. Without
            // this, a Windows checkout with `core.autocrlf=true` writes CRLF and
            // a lock written on Linux no longer verifies.
            run_git(
                &temporary,
                &[
                    "-c",
                    "core.autocrlf=false",
                    "-c",
                    "core.eol=lf",
                    "checkout",
                    "--quiet",
                    commit,
                ],
            )?;
            sanitize_symlinks(&temporary)?;
            Ok::<(), String>(())
        })();
        if let Err(error) = prepared {
            let _ = std::fs::remove_dir_all(&temporary);
            return Err(error);
        }
        // Two processes may race to populate the same checkout. The loser's
        // target already exists and is complete, so accept it instead of
        // failing the build on `Directory not empty`.
        finish_move(&temporary, &target)?;
        self.fetched.push(source.to_string());
        Ok(target)
    }

    fn vendor_path(&self, source: &str, commit: &str) -> PathBuf {
        self.vendor_dir.join(source_hash(source)).join(commit)
    }

    fn vendor_registry_path(&self, checksum: &str) -> PathBuf {
        self.vendor_dir.join("registry").join("src").join(checksum)
    }

    fn ensure_registry_tree(
        &mut self,
        entry: &registry::RegistryEntry,
        package: &str,
        version: &str,
        checksum: &str,
    ) -> Result<PathBuf, String> {
        let vendor = self.vendor_registry_path(checksum);
        if !self.updating && vendor.is_dir() {
            return Ok(vendor);
        }
        registry::fetch_archive(
            entry,
            package,
            version,
            checksum,
            &self.cache_dir,
            self.offline,
        )
    }

    fn registry_identity_for_package(
        &self,
        package: &LockPackage,
    ) -> Result<(registry::RegistryEntry, String, String), String> {
        let index = package
            .registry
            .clone()
            .ok_or_else(|| format!("lock package `{}` has no registry index", package.id))?;
        let name = package
            .source
            .rsplit_once('#')
            .map(|(_, name)| name.to_string())
            .ok_or_else(|| format!("lock package `{}` has invalid source", package.id))?;
        let version = package
            .version
            .clone()
            .ok_or_else(|| format!("lock package `{}` has no version", package.id))?;
        let entry = registry_entry_for_index(&index)?;
        Ok((entry, name, version))
    }

    fn verify_files(
        &self,
        root: &Path,
        source: &str,
        files: &[LockFileHash],
    ) -> Result<(), String> {
        reject_symlinks(root, source)?;
        let mut expected: BTreeMap<String, String> = BTreeMap::new();
        for file in files {
            // Lock paths are `/`-separated on every platform. A lock written on
            // Windows historically stored `\`; read both forms so it verifies
            // on Unix and vice versa.
            let relative = file.path.replace('\\', "/");
            let path = Path::new(&relative);
            if path.is_absolute()
                || path
                    .components()
                    .any(|component| matches!(component, std::path::Component::ParentDir))
            {
                return Err(format!(
                    "lock path `{}` escapes the package root; run `lt update`",
                    file.path
                ));
            }
            expected.insert(relative, file.sha256.clone());
        }
        let actual = hash_files(root)?;
        for file in &actual {
            let Some(lock_sum) = expected.get(&file.path) else {
                return Err(format!(
                    "unexpected file `{}` in `{source}` is not listed in the lock; run `lt update`",
                    file.path
                ));
            };
            if lock_sum != &file.sha256 {
                return Err(format!(
                    "checksum mismatch for `{}`: lock says {}, found {}; run `lt update`",
                    root.join(&file.path).display(),
                    lock_sum,
                    file.sha256
                ));
            }
        }
        for path in expected.keys() {
            if !actual.iter().any(|file| &file.path == path) {
                return Err(format!(
                    "locked file `{path}` is missing from `{source}`; run `lt update`"
                ));
            }
        }
        Ok(())
    }

    fn materialize_solution(
        &mut self,
        solution: &SolveState,
        profiles: &[String],
    ) -> Result<(LockGraph, BTreeMap<String, LockPackage>), String> {
        struct NodeInfo {
            id: String,
            source: String,
            kind: String,
            url: Option<String>,
            registry: Option<String>,
            version: Option<String>,
            commit: Option<String>,
            checksum: Option<String>,
            root: String,
            yanked: bool,
            attestation: Option<String>,
            log_checkpoint: Option<String>,
            files: Vec<LockFileHash>,
        }
        let mut nodes: BTreeMap<String, NodeInfo> = BTreeMap::new();
        for (source, decision) in &solution.decisions {
            match &decision.candidate {
                Candidate::Path { root } => {
                    let id = source.clone();
                    nodes.insert(
                        source.clone(),
                        NodeInfo {
                            id,
                            source: source.clone(),
                            kind: "path".to_string(),
                            url: None,
                            registry: None,
                            version: None,
                            commit: None,
                            checksum: None,
                            root: ".".to_string(),
                            yanked: false,
                            attestation: None,
                            log_checkpoint: None,
                            files: Vec::new(),
                        },
                    );
                    let _ = root;
                }
                Candidate::Git {
                    root,
                    commit,
                    version,
                    clone_url,
                    subdir,
                } => {
                    let files = hash_files(root)?;
                    let id = format!("{source}#{commit}");
                    nodes.insert(
                        source.clone(),
                        NodeInfo {
                            id,
                            source: source.clone(),
                            kind: "git".to_string(),
                            url: Some(clone_url.clone()),
                            registry: None,
                            version: version.clone(),
                            commit: Some(commit.clone()),
                            checksum: None,
                            root: subdir.clone(),
                            yanked: false,
                            attestation: None,
                            log_checkpoint: None,
                            files,
                        },
                    );
                }
                Candidate::Registry {
                    version,
                    checksum,
                    yanked,
                    attestation,
                    attestation_url,
                    entry,
                    package,
                    index,
                } => {
                    match (attestation_url, attestation) {
                        (Some(url), Some(digest)) => {
                            registry::verify_attestation(
                                entry,
                                url,
                                digest,
                                &self.cache_dir,
                                self.offline,
                            )?;
                        }
                        (None, Some(digest)) => {
                            registry::verify_cached_attestation(digest, &self.cache_dir)?;
                        }
                        _ => {}
                    }
                    let root = self.ensure_registry_tree(entry, package, version, checksum)?;
                    let files = hash_files(&root)?;
                    let id = format!("{source}@{version}");
                    let mut log_checkpoint = None;
                    if entry.transparency_log.is_some() {
                        let previous = self
                            .lock
                            .packages
                            .get(&id)
                            .and_then(|package| package.log_checkpoint.clone());
                        // The configured checkpoint is the trust anchor; a
                        // checkpoint recorded in the previous lock must not
                        // override it.
                        let checkpoint = entry
                            .transparency_checkpoint
                            .as_deref()
                            .or(previous.as_deref());
                        let returned = registry::verify_transparency(
                            entry, package, version, checksum, checkpoint,
                        )?;
                        log_checkpoint = Some(returned);
                    }
                    if *yanked {
                        self.push_warning(format!(
                            "registry package `{package}@{version}` is yanked"
                        ));
                    }
                    nodes.insert(
                        source.clone(),
                        NodeInfo {
                            id,
                            source: source.clone(),
                            kind: "registry".to_string(),
                            url: None,
                            registry: Some(index.clone()),
                            version: Some(version.clone()),
                            commit: None,
                            checksum: Some(checksum.clone()),
                            root: ".".to_string(),
                            yanked: *yanked,
                            attestation: attestation.clone(),
                            log_checkpoint,
                            files,
                        },
                    );
                }
            }
        }
        let mut packages: BTreeMap<String, LockPackage> = BTreeMap::new();
        for (source, decision) in &solution.decisions {
            let node = nodes
                .get(source)
                .ok_or_else(|| format!("missing materialized node for `{source}`"))?;
            let mut edges: Vec<LockEdge> = Vec::new();
            for child in &decision.children {
                let child_node = nodes
                    .get(&child.source)
                    .ok_or_else(|| format!("missing materialized node for `{}`", child.source))?;
                let registry_edge = if child_node.kind == "registry" {
                    if node.registry.as_deref() == child_node.registry.as_deref() {
                        None
                    } else {
                        child_node.registry.clone()
                    }
                } else {
                    None
                };
                edges.push(LockEdge {
                    key: child.key.clone(),
                    id: child_node.id.clone(),
                    requirement: child.requirement.clone(),
                    registry: registry_edge,
                });
            }
            edges.sort_by(|a, b| {
                a.key
                    .cmp(&b.key)
                    .then_with(|| a.id.cmp(&b.id))
                    .then_with(|| a.requirement.cmp(&b.requirement))
            });
            packages.insert(
                node.id.clone(),
                LockPackage {
                    id: node.id.clone(),
                    source: node.source.clone(),
                    kind: node.kind.clone(),
                    url: node.url.clone(),
                    registry: node.registry.clone(),
                    version: node.version.clone(),
                    commit: node.commit.clone(),
                    checksum: node.checksum.clone(),
                    root: node.root.clone(),
                    yanked: node.yanked,
                    attestation: node.attestation.clone(),
                    log_checkpoint: node.log_checkpoint.clone(),
                    files: node.files.clone(),
                    dependencies: edges,
                },
            );
        }
        let mut roots = BTreeMap::new();
        for edge in &solution.root_edges {
            let node = nodes
                .get(&edge.source)
                .ok_or_else(|| format!("missing root node for `{}`", edge.source))?;
            roots.insert(edge.key.clone(), node.id.clone());
        }
        Ok((
            LockGraph {
                profiles: profiles.to_vec(),
                roots,
            },
            packages,
        ))
    }
}

fn save_manifest_writes(writes: &[(PathBuf, Manifest)]) -> Result<(), String> {
    let backups: Vec<(PathBuf, Option<Vec<u8>>)> = writes
        .iter()
        .map(|(path, _)| (path.clone(), std::fs::read(path).ok()))
        .collect();
    for (path, manifest) in writes {
        if let Err(error) = manifest.save(path) {
            for (path, backup) in &backups {
                match backup {
                    Some(bytes) => {
                        let _ = std::fs::write(path, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
            return Err(format!("cannot write lt.toml: {error}"));
        }
    }
    Ok(())
}

fn normalized_root(value: &str) -> String {
    normalize_subdir(value)
}

fn registry_entry_for_index(index: &str) -> Result<registry::RegistryEntry, String> {
    let canonical = registry::canonical_index_url(index)
        .map_err(|error| format!("lock registry index `{index}`: {error}"))?;
    if let Ok(config) = registry::RegistryConfig::load() {
        if let Some((_, entry)) = config.find_by_index(&canonical) {
            return Ok(entry);
        }
    }
    Ok(registry::RegistryEntry {
        index: canonical,
        transparency_log: None,
        transparency_checkpoint: None,
    })
}

impl DependencyResolver for Manager {
    fn project_root(&mut self, entry: &Path) -> Result<PathBuf, String> {
        let parent = entry
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let parent = if parent.is_absolute() {
            parent
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(parent)
        };
        let mut directory = normalize(parent);
        let start = directory.clone();
        loop {
            let candidate = if directory == Path::new(".") {
                PathBuf::from("lt.toml")
            } else {
                directory.join("lt.toml")
            };
            if candidate.is_file() {
                return Ok(directory);
            }
            if !directory.pop() {
                return Ok(start);
            }
        }
    }

    fn resolve(&mut self, from: &Path, key: &str) -> Result<ResolvedDependency, String> {
        if self.mode == Mode::Update && !self.dirty && !self.manifest.dependencies.is_empty() {
            self.update_all()?;
        }
        let from = absolute_path(from);
        if let Some(cached) = self
            .resolved_keys
            .get(&(from.clone(), key.to_string()))
            .cloned()
        {
            return Ok(cached);
        }
        let workspace_root = self.is_workspace_package_root(&from);
        // Workspace members see the merged workspace dependency table; any
        // other package root uses only its own manifest.
        let manifest = if workspace_root {
            self.manifest.clone()
        } else {
            self.manifest_at(&from, true)?
        };
        let parent_key = if workspace_root {
            "root".to_string()
        } else {
            self.package_keys
                .get(&from)
                .cloned()
                .unwrap_or_else(|| from.display().to_string())
        };
        let spec = manifest.dependencies.get(key).cloned().ok_or_else(|| {
            format!(
                "dependency `{key}` is not declared in `{}/lt.toml`",
                from.display()
            )
        })?;
        let origin = if workspace_root {
            self.dep_origin
                .get(key)
                .cloned()
                .unwrap_or_else(|| from.clone())
        } else {
            from.clone()
        };
        let selected_roots = self
            .lock
            .roots_for(&self.selected_profiles)
            .cloned()
            .unwrap_or_default();
        let resolved = if let Some(path) = &spec.path {
            if Path::new(path).is_absolute() {
                return Err(format!(
                    "dependency `{key}` uses an absolute path `{path}`; path dependencies must be relative"
                ));
            }
            let raw_subdir = spec.root.as_deref().unwrap_or(".");
            if !safe_subdir(raw_subdir) {
                return Err(format!(
                    "dependency `{key}` has root `{raw_subdir}`; root must stay inside the dependency"
                ));
            }
            let subdir = normalize_subdir(raw_subdir);
            let base = if origin == Path::new(".") {
                PathBuf::from(path)
            } else {
                origin.join(path)
            };
            let base = normalize_path(base);
            let root = if subdir == "." {
                base
            } else {
                normalize_path(base.join(&subdir))
            };
            self.manifest_at(&root, true)?;
            let own_key = if workspace_root {
                key.to_string()
            } else {
                format!("{parent_key}/{key}")
            };
            self.package_keys.insert(root.clone(), own_key);
            let from_norm = normalize_path(from.clone());
            let root_norm = normalize_path(root.clone());
            let anchor = self.fetched_anchors.get(&from_norm).cloned();
            let source = path_dependency_source(
                &self.root,
                anchor
                    .as_ref()
                    .map(|(source, anchor_root)| (source.as_str(), anchor_root.as_path())),
                &root,
                key,
            )?;
            if let Some(anchor) = anchor {
                self.fetched_anchors.insert(root_norm, anchor);
            }
            self.root_sources.insert(root.clone(), source.clone());
            self.root_ids.insert(root.clone(), source.clone());
            if workspace_root {
                self.root_dependency_roots
                    .insert(key.to_string(), root.clone());
            }
            ResolvedDependency {
                key: key.to_string(),
                source,
                root,
            }
        } else if let Some(git) = &spec.git {
            let (source, clone_url) = canonical_git_source(git)?;
            let requirement = spec.version.clone().unwrap_or_else(|| "*".to_string());
            let package = if let Some(target) = self.lock_parent_edge_target(&from, key) {
                target
            } else if workspace_root {
                let id = selected_roots.get(key).ok_or_else(|| {
                    format!("dependency `{key}` is not locked; run `lt update {key}`")
                })?;
                self.lock.packages.get(id).cloned().ok_or_else(|| {
                    format!("dependency `{key}` is not locked; run `lt update {key}`")
                })?
            } else {
                return Err(format!(
                    "dependency `{key}` is not locked for this package; run `lt update {key}`"
                ));
            };
            if package.kind != "git" || package.source != source {
                return Err(format!(
                    "locked source `{}` does not satisfy dependency `{key}` (`{source}`); run `lt update {key}`",
                    package.source
                ));
            }
            if package.kind != "git" {
                return Err(format!(
                    "dependency `{key}` is not a git package in the lock; run `lt update {key}`"
                ));
            }
            let commit = package
                .commit
                .clone()
                .ok_or_else(|| format!("lock package `{}` has no commit", package.id))?;
            if !git_requirement_matches(&requirement, &commit, package.version.as_deref())? {
                return Err(format!(
                    "locked version `{}` does not satisfy `{requirement}`; run `lt update`",
                    package.version.as_deref().unwrap_or(&commit)
                ));
            }
            let raw_subdir = spec.root.as_deref().unwrap_or(".");
            if !safe_subdir(raw_subdir) {
                return Err(format!(
                    "dependency `{key}` has root `{raw_subdir}`; root must stay inside the checkout"
                ));
            }
            let subdir = normalize_subdir(raw_subdir);
            if normalized_root(&package.root) != subdir {
                return Err(format!(
                    "lock root `{}` does not match manifest root `{subdir}`; run `lt update`",
                    package.root
                ));
            }
            let root = self.checkout(&source, &clone_url, &commit, &subdir)?;
            self.verify_files(&root, &source, &package.files)?;
            self.manifest_at(&root, true)?;
            let root_norm = normalize_path(root.clone());
            self.fetched_anchors
                .insert(root_norm.clone(), (source.clone(), root_norm));
            let own_key = if workspace_root {
                key.to_string()
            } else {
                format!("{parent_key}/{key}")
            };
            self.package_keys.insert(root.clone(), own_key);
            self.root_sources.insert(root.clone(), source.clone());
            self.root_ids.insert(root.clone(), package.id.clone());
            if workspace_root {
                self.root_dependency_roots
                    .insert(key.to_string(), root.clone());
            }
            ResolvedDependency {
                key: key.to_string(),
                source,
                root,
            }
        } else if let Some(alias) = &spec.registry {
            let config = registry::RegistryConfig::load()?;
            let entry = config.resolve(alias)?;
            let source = format!("registry+{}#{}", entry.index, key);
            let package = if let Some(target) = self.lock_parent_edge_target(&from, key) {
                target
            } else if workspace_root {
                let id = selected_roots.get(key).ok_or_else(|| {
                    format!("dependency `{key}` is not locked; run `lt update {key}`")
                })?;
                self.lock.packages.get(id).cloned().ok_or_else(|| {
                    format!("dependency `{key}` is not locked; run `lt update {key}`")
                })?
            } else {
                return Err(format!(
                    "dependency `{key}` is not locked for this package; run `lt update {key}`"
                ));
            };
            if package.kind != "registry" || package.source != source {
                return Err(format!(
                    "locked source `{}` does not match dependency `{key}` (`{source}`); run `lt update {key}`",
                    package.source
                ));
            }
            let version = package
                .version
                .clone()
                .ok_or_else(|| format!("lock package `{}` has no version", package.id))?;
            let requirement = spec.version.clone().unwrap_or_else(|| "*".to_string());
            if !registry_requirement_matches(&requirement, &version)? {
                return Err(format!(
                    "locked version `{version}` does not satisfy `{requirement}`; run `lt update`"
                ));
            }
            let checksum = package
                .checksum
                .clone()
                .ok_or_else(|| format!("lock package `{}` has no checksum", package.id))?;
            if normalized_root(&package.root) != "." {
                return Err(format!(
                    "lock root `{}` does not match registry root `.`; run `lt update`",
                    package.root
                ));
            }
            let index = package.registry.clone().unwrap_or_default();
            if index != entry.index {
                return Err(format!(
                    "lock package `{}` has registry `{index}`, expected `{}`; run `lt update`",
                    package.id, entry.index
                ));
            }
            if let Some(digest) = &package.attestation {
                registry::verify_cached_attestation(digest, &self.cache_dir)?;
            }
            let name = source
                .rsplit_once('#')
                .map(|(_, name)| name.to_string())
                .unwrap_or_else(|| key.to_string());
            let root = self.ensure_registry_tree(&entry, &name, &version, &checksum)?;
            self.verify_files(&root, &source, &package.files)?;
            if package.yanked {
                self.push_warning(format!("registry package `{name}@{version}` is yanked"));
            }
            self.manifest_at(&root, true)?;
            let root_norm = normalize_path(root.clone());
            self.fetched_anchors
                .insert(root_norm.clone(), (source.clone(), root_norm));
            let own_key = if workspace_root {
                key.to_string()
            } else {
                format!("{parent_key}/{key}")
            };
            self.package_keys.insert(root.clone(), own_key);
            self.root_sources.insert(root.clone(), source.clone());
            self.root_ids.insert(root.clone(), package.id.clone());
            if workspace_root {
                self.root_dependency_roots
                    .insert(key.to_string(), root.clone());
            }
            ResolvedDependency {
                key: key.to_string(),
                source,
                root,
            }
        } else {
            return Err(format!(
                "dependency `{key}` needs `git`, `path`, or `registry`"
            ));
        };
        self.resolved_keys
            .insert((from, key.to_string()), resolved.clone());
        Ok(resolved)
    }
}

impl Manager {
    fn graph_package_ids(&self, profiles: &[String]) -> HashSet<String> {
        let Some(roots) = self.lock.roots_for(profiles) else {
            return HashSet::new();
        };
        self.collect_package_ids(roots.values().cloned())
    }

    fn locked_package_for_source(&self, source: &str, kind: &str) -> Option<LockPackage> {
        let ids = self.graph_package_ids(&self.selected_profiles);
        self.lock
            .packages
            .values()
            .find(|package| {
                ids.contains(&package.id) && package.source == source && package.kind == kind
            })
            .cloned()
    }

    fn lock_parent_edge_target(&self, from: &Path, key: &str) -> Option<LockPackage> {
        let parent_id = self.root_ids.get(from)?;
        let parent = self.lock.packages.get(parent_id)?;
        let edge = parent.dependencies.iter().find(|edge| edge.key == key)?;
        self.lock.packages.get(&edge.id).cloned()
    }
}

fn structural_workspace_members(text: &str) -> Option<Option<Vec<String>>> {
    if let Ok(value) = toml::from_str::<toml::Value>(text) {
        let table = value.as_table()?;
        if !table.contains_key("workspace") {
            return None;
        }
        if let Ok(file) = toml::from_str::<ManifestFile>(text) {
            if let Some(workspace) = file.workspace {
                return Some(Some(workspace.members));
            }
        }
        let members = table
            .get("workspace")
            .and_then(|workspace| workspace.get("members"))
            .and_then(|members| members.as_array())
            .map(|members| {
                members
                    .iter()
                    .filter_map(|member| member.as_str().map(str::to_string))
                    .collect()
            });
        return Some(members);
    }
    let has_workspace = text.lines().any(|line| {
        let line = line.split('#').next().unwrap_or("").trim();
        line == "[workspace]" || line.starts_with("[workspace.") || line.starts_with("workspace.")
    });
    has_workspace.then_some(None)
}

/// Locate the workspace root manifest directory governing `start`, if any.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let start = absolute_path(start);
    discover_workspace_root(&start)
}

fn discover_workspace_root(start: &Path) -> Option<PathBuf> {
    let start = normalize_path(start.to_path_buf());
    let mut directory = start.clone();
    loop {
        let manifest_path = if directory == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            directory.join("lt.toml")
        };
        if manifest_path.is_file() {
            if let Ok(text) = std::fs::read_to_string(&manifest_path) {
                if let Some(members) = structural_workspace_members(&text) {
                    if directory == start {
                        return Some(directory);
                    }
                    match members {
                        Some(members) => {
                            for member in members {
                                let member_dir = normalize_path(if directory == Path::new(".") {
                                    PathBuf::from(&member)
                                } else {
                                    directory.join(&member)
                                });
                                if start == member_dir || start.starts_with(&member_dir) {
                                    return Some(directory);
                                }
                            }
                        }
                        None => return Some(directory),
                    }
                }
            }
        }
        if directory == Path::new(".") || !directory.pop() {
            return None;
        }
    }
}

fn normalize_path(path: PathBuf) -> PathBuf {
    normalize(path)
}

/// Resolve a relative path against the process working directory. Manager
/// state is kept absolute so workspace discovery can walk past a relative `"."`
/// and loader/member roots compare reliably.
fn absolute_path(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    normalize_path(joined)
}

fn normalize_subdir(value: &str) -> String {
    let mut value = value.trim();
    while let Some(rest) = value.strip_prefix("./") {
        value = rest;
    }
    let value = value.trim_end_matches('/');
    if value.is_empty() {
        ".".to_string()
    } else {
        value.to_string()
    }
}

fn safe_subdir(value: &str) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        && path.components().all(|component| {
            !matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir
            )
        })
}

fn path_dependency_source(
    manager_root: &Path,
    anchor: Option<(&str, &Path)>,
    target_root: &Path,
    key: &str,
) -> Result<String, String> {
    if let Some((anchor_source, anchor_root)) = anchor {
        let anchor_root = normalize_path(anchor_root.to_path_buf());
        let target_root = normalize_path(target_root.to_path_buf());
        let relative = target_root.strip_prefix(&anchor_root).map_err(|_| {
            format!(
                "dependency `{key}` path escapes its owning package `{}`; path dependencies of fetched packages must stay inside the fetched package root",
                anchor_root.display()
            )
        })?;
        let relative = lock_path(relative);
        let relative = if relative.is_empty() {
            ".".to_string()
        } else {
            relative
        };
        return Ok(format!("path+{anchor_source}/{relative}"));
    }
    Ok(format!(
        "path+{}",
        relative_source(manager_root, target_root)
    ))
}

fn relative_source(root: &Path, target: &Path) -> String {
    let root = normalize_path(root.to_path_buf());
    let target = normalize_path(target.to_path_buf());
    if root == Path::new(".") {
        return lock_path(&target);
    }
    if target == Path::new(".") {
        return ".".to_string();
    }
    let from: Vec<String> = root
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();
    let to: Vec<String> = target
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();
    let mut common = 0;
    while common < from.len() && common < to.len() && from[common] == to[common] {
        common += 1;
    }
    let mut parts: Vec<String> = vec!["..".to_string(); from.len() - common];
    parts.extend(to[common..].iter().cloned());
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn cache_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("LT_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(dir) = std::env::var("XDG_CACHE_HOME") {
        return PathBuf::from(dir).join("lt");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".cache").join("lt")
}

fn is_skipped_package_dir(name: &str) -> bool {
    matches!(name, ".git" | "target" | "out" | "node_modules")
}

fn hash_files(root: &Path) -> Result<Vec<LockFileHash>, String> {
    let mut files = Vec::new();
    let manifest = root.join("lt.toml");
    if manifest.is_file() {
        let bytes =
            std::fs::read(&manifest).map_err(|error| format!("{}: {error}", manifest.display()))?;
        files.push(LockFileHash {
            path: "lt.toml".to_string(),
            sha256: sha256_hex(&bytes),
        });
    }
    walk(root, root, &mut files)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn walk(base: &Path, directory: &Path, files: &mut Vec<LockFileHash>) -> Result<(), String> {
    walk_package_dir(base, directory, files, false)
}

fn walk_package_dir(
    base: &Path,
    directory: &Path,
    files: &mut Vec<LockFileHash>,
    in_native: bool,
) -> Result<(), String> {
    let entries = std::fs::read_dir(directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if in_native && name.starts_with('.') {
            continue;
        }
        if file_type.is_symlink() {
            return Err(format!(
                "package contains symlink `{}`; remove it or run `lt update`",
                path.strip_prefix(base).unwrap_or(&path).display()
            ));
        }
        if file_type.is_dir() {
            if is_skipped_package_dir(name.as_ref()) {
                continue;
            }
            if in_native {
                walk_package_dir(base, &path, files, true)?;
                continue;
            }
            let relative_dir = directory.strip_prefix(base).unwrap_or(directory);
            let top_level = relative_dir.as_os_str().is_empty();
            if top_level && name.as_ref() == "native" {
                walk_package_dir(base, &path, files, true)?;
            } else {
                walk_package_dir(base, &path, files, false)?;
            }
        } else if in_native || path.extension().and_then(|ext| ext.to_str()) == Some("lt") {
            let bytes =
                std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let relative = path.strip_prefix(base).unwrap_or(&path);
            files.push(LockFileHash {
                path: lock_path(relative),
                sha256: sha256_hex(&bytes),
            });
        }
    }
    Ok(())
}

/// Paths inside the lock always use `/`, so a lock written on Windows reads
/// back identically on Unix.
fn lock_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

fn temporary_nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

/// Unique even for threads of one process that start in the same clock tick.
fn temporary_name() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    format!(
        "tmp-{}-{}-{}",
        std::process::id(),
        temporary_nonce(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

/// Rename a finished temporary tree onto its final path. If another process
/// won the race and the target already exists, the existing tree is complete,
/// so drop the temporary copy and succeed.
fn finish_move(temporary: &Path, target: &Path) -> Result<(), String> {
    match std::fs::rename(temporary, target) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_dir_all(temporary);
            if target.is_dir() {
                Ok(())
            } else {
                Err(format!("{}: {error}", target.display()))
            }
        }
    }
}

fn copy_dir_atomic(from: &Path, to: &Path) -> Result<(), String> {
    let parent = to
        .parent()
        .ok_or_else(|| format!("{}: no parent directory", to.display()))?;
    std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    let temporary = parent.join(format!(".{}", temporary_name()));
    let _ = std::fs::remove_dir_all(&temporary);
    let result = copy_dir(from, &temporary)
        .and_then(|()| sanitize_symlinks(&temporary))
        .and_then(|()| finish_move(&temporary, to));
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&temporary);
    }
    result
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|error| format!("{}: {error}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))? {
        let entry = entry.map_err(|error| format!("{}: {error}", from.display()))?;
        let path = entry.path();
        if entry.file_name() == std::ffi::OsStr::new(".git") {
            continue;
        }
        let target = to.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if file_type.is_symlink() {
            // Symlinks are never copied into vendored trees: a link could
            // escape the package root and be followed by the source loader.
            continue;
        }
        if file_type.is_dir() {
            copy_dir(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn remove_symlink(path: &Path) -> Result<(), String> {
    let is_dir = std::fs::metadata(path)
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false);
    let result = if is_dir {
        std::fs::remove_dir(path)
    } else {
        std::fs::remove_file(path)
    };
    result.map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(not(windows))]
fn remove_symlink(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn sanitize_symlinks(root: &Path) -> Result<(), String> {
    fn visit(directory: &Path) -> Result<(), String> {
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if file_type.is_symlink() {
                remove_symlink(&path)?;
            } else if file_type.is_dir() {
                let name = entry.file_name();
                if is_skipped_package_dir(name.to_string_lossy().as_ref()) {
                    continue;
                }
                visit(&path)?;
            }
        }
        Ok(())
    }
    visit(root)
}

fn reject_symlinks(root: &Path, source: &str) -> Result<(), String> {
    fn visit(base: &Path, directory: &Path, source: &str) -> Result<(), String> {
        let entries = std::fs::read_dir(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if file_type.is_symlink() {
                return Err(format!(
                    "package `{source}` contains symlink `{}`; symlinks are not allowed inside packages",
                    path.strip_prefix(base).unwrap_or(&path).display()
                ));
            }
            if file_type.is_dir() {
                let name = entry.file_name();
                if is_skipped_package_dir(name.to_string_lossy().as_ref()) {
                    continue;
                }
                visit(base, &path, source)?;
            }
        }
        Ok(())
    }
    visit(root, root, source)
}

fn redact_urls(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if let Some(relative) = text[index..].find("://") {
            let marker = index + relative;
            out.push_str(&text[index..marker + 3]);
            let mut authority_end = marker + 3;
            while authority_end < bytes.len()
                && !matches!(
                    bytes[authority_end],
                    b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\'' | b'"' | b')' | b',' | b';'
                )
            {
                authority_end += 1;
            }
            let authority = &text[marker + 3..authority_end];
            if let Some((userinfo, host)) = authority.rsplit_once('@') {
                let _ = userinfo;
                out.push_str("***@");
                out.push_str(host);
            } else {
                out.push_str(authority);
            }
            index = authority_end;
        } else {
            out.push_str(&text[index..]);
            break;
        }
    }
    out
}

fn run_git(directory: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(directory)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            redact_urls(&args.join(" ")),
            redact_urls(String::from_utf8_lossy(&output.stderr).trim())
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn canonical_git_source(url: &str) -> Result<(String, String), String> {
    let url = url.trim().trim_end_matches('/');
    if url.starts_with("http://") && !is_loopback_http(url) {
        return Err(format!(
            "`{url}` uses plain http; git dependencies must use https or ssh"
        ));
    }

    let (clone, identity) = if let Some(rest) = url.strip_prefix("git@") {
        match rest.split_once(':') {
            Some((host, path)) => {
                let path = path.trim_end_matches('/');
                (format!("ssh://git@{host}/{path}"), format!("{host}/{path}"))
            }
            None => return Err(format!("invalid git source `{url}`")),
        }
    } else if let Some(rest) = url.strip_prefix("ssh://") {
        let (authority, path) = rest
            .split_once('/')
            .ok_or_else(|| format!("invalid git source `{url}`"))?;
        let path = path.trim_end_matches('/');
        let host = host_without_user(authority);
        let clone_authority = authority_without_password(authority);
        (
            format!("ssh://{clone_authority}/{path}"),
            format!("{host}/{path}"),
        )
    } else if let Some(rest) = url.strip_prefix("https://") {
        let (authority, path) = rest
            .split_once('/')
            .ok_or_else(|| format!("invalid git source `{url}`"))?;
        let path = path.trim_end_matches('/');
        let host = host_without_user(authority);
        (format!("https://{host}/{path}"), format!("{host}/{path}"))
    } else if let Some(rest) = url.strip_prefix("http://") {
        let (authority, path) = rest
            .split_once('/')
            .ok_or_else(|| format!("invalid git source `{url}`"))?;
        let path = path.trim_end_matches('/');
        let host = host_without_user(authority);
        (
            format!("http://{host}/{path}"),
            format!("http://{host}/{path}"),
        )
    } else if url.starts_with("file://") {
        (url.to_string(), url.to_string())
    } else {
        return Err(format!(
            "`{url}` is not a supported git source; git dependencies must use https or ssh"
        ));
    };

    let identity = identity.trim_end_matches(".git").to_string();
    Ok((format!("git+{identity}"), clone))
}

fn host_without_user(authority: &str) -> &str {
    authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority)
}

/// Keep the ssh user (the server may require it) and drop any password.
fn authority_without_password(authority: &str) -> String {
    match authority.rsplit_once('@') {
        Some((userinfo, host)) => {
            let user = userinfo.split(':').next().unwrap_or("");
            if user.is_empty() {
                host.to_string()
            } else {
                format!("{user}@{host}")
            }
        }
        None => authority.to_string(),
    }
}

fn is_loopback_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if authority.starts_with('[') {
        authority
            .split_once(']')
            .map(|(host, _)| format!("{host}]"))
            .unwrap_or_else(|| authority.to_string())
    } else {
        authority.split(':').next().unwrap_or(authority).to_string()
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

fn git_source_candidate_url(source: &str) -> Result<String, String> {
    let identity = source
        .strip_prefix("git+")
        .ok_or_else(|| format!("invalid git source `{source}`"))?;
    if identity.is_empty() {
        return Err(format!("invalid git source `{source}`"));
    }
    Ok(if identity.contains("://") {
        identity.to_string()
    } else {
        format!("https://{identity}")
    })
}

fn url_has_forbidden_userinfo(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return false;
    };
    if host.is_empty() || userinfo.is_empty() {
        return true;
    }
    if scheme == "ssh" {
        !userinfo
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    } else {
        true
    }
}

fn validate_lock_git_source(source: &str) -> Result<(), String> {
    let shown = redact_urls(source);
    let candidate = git_source_candidate_url(source).map_err(|error| redact_urls(&error))?;
    if url_has_forbidden_userinfo(&candidate) {
        return Err(format!("source `{shown}` contains credentials or userinfo"));
    }
    let (canonical, _) = canonical_git_source(&candidate).map_err(|error| redact_urls(&error))?;
    if canonical != source {
        return Err(format!(
            "source `{shown}` is not canonical (expected `{}`)",
            redact_urls(&canonical)
        ));
    }
    Ok(())
}

fn validate_lock_git_url(source: &str, url: &str) -> Result<String, String> {
    let shown_url = redact_urls(url);
    let shown_source = redact_urls(source);
    if url_has_forbidden_userinfo(url) {
        return Err(format!(
            "url `{shown_url}` contains credentials or userinfo"
        ));
    }
    let (canonical_source, clone_url) =
        canonical_git_source(url).map_err(|error| redact_urls(&error))?;
    if canonical_source != source {
        return Err(format!(
            "url `{shown_url}` resolves to `{}`, expected `{shown_source}`",
            redact_urls(&canonical_source)
        ));
    }
    if url.trim().trim_end_matches('/') != clone_url {
        return Err(format!(
            "url `{shown_url}` is not canonical (credentials or userinfo are not allowed)"
        ));
    }
    Ok(clone_url)
}

fn package_clone_url(package: &LockPackage) -> Result<String, String> {
    if let Some(url) = &package.url {
        return validate_lock_git_url(&package.source, url);
    }
    let shown = redact_urls(&package.source);
    let candidate =
        git_source_candidate_url(&package.source).map_err(|error| redact_urls(&error))?;
    let (source, clone_url) =
        canonical_git_source(&candidate).map_err(|error| redact_urls(&error))?;
    if source != package.source {
        return Err(format!("git source `{shown}` is not canonical"));
    }
    Ok(clone_url)
}

fn source_hash(source: &str) -> String {
    sha256_hex(source.as_bytes())[..16].to_string()
}

fn is_commit(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn git_requirement_matches(
    requirement: &str,
    commit: &str,
    version: Option<&str>,
) -> Result<bool, String> {
    let requirement = requirement.trim();
    if is_commit(requirement) {
        return Ok(requirement.eq_ignore_ascii_case(commit));
    }
    let req = if requirement.is_empty() {
        VersionReq::Any
    } else {
        VersionReq::parse(requirement)?
    };
    match &req {
        VersionReq::ExactTag(tag) => Ok(version == Some(tag.as_str())),
        VersionReq::Any | VersionReq::Semver { .. } => {
            let Some(version) = version else {
                return Ok(false);
            };
            let Some(parsed) = Version::parse_tag(version) else {
                return Ok(false);
            };
            Ok(req.matches(&parsed))
        }
    }
}

fn registry_requirement_matches(requirement: &str, version: &str) -> Result<bool, String> {
    let requirement = requirement.trim();
    if is_commit(requirement) {
        return Ok(false);
    }
    let req = if requirement.is_empty() {
        VersionReq::Any
    } else {
        VersionReq::parse(requirement)?
    };
    let Some(parsed) = Version::parse_tag(version) else {
        return Ok(false);
    };
    Ok(req.matches(&parsed))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SourceKind {
    Git,
    Path,
    Registry,
}

#[derive(Debug, Clone)]
struct SourceMeta {
    kind: SourceKind,
    clone_url: Option<String>,
    path_root: Option<PathBuf>,
    registry_entry: Option<registry::RegistryEntry>,
    registry_package: Option<String>,
    registry_index: Option<String>,
    subdir: String,
    key_path: Option<String>,
    path_chain: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
struct EdgeReq {
    key: String,
    key_path: String,
    parent_key: String,
    source: String,
    requirement: String,
    subdir: String,
    origin_dir: PathBuf,
    clone_url: Option<String>,
    path_root: Option<PathBuf>,
    registry_entry: Option<registry::RegistryEntry>,
    registry_package: Option<String>,
    registry_index: Option<String>,
    path_chain: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
struct Constraint {
    parent_key: String,
    requirement: String,
}

#[derive(Debug, Clone)]
enum Candidate {
    Path {
        root: PathBuf,
    },
    Git {
        root: PathBuf,
        commit: String,
        version: Option<String>,
        clone_url: String,
        subdir: String,
    },
    Registry {
        version: String,
        checksum: String,
        yanked: bool,
        attestation: Option<String>,
        attestation_url: Option<String>,
        entry: registry::RegistryEntry,
        package: String,
        index: String,
    },
}

#[derive(Debug, Clone)]
struct Decision {
    candidate: Candidate,
    pinned: bool,
    children: Vec<EdgeReq>,
}

#[derive(Debug, Clone, Default)]
struct SolveState {
    constraints: BTreeMap<String, Vec<Constraint>>,
    meta: BTreeMap<String, SourceMeta>,
    decisions: BTreeMap<String, Decision>,
    movable: BTreeSet<String>,
    order: Vec<String>,
    root_edges: Vec<EdgeReq>,
}

impl SolveState {
    fn add_edge(&mut self, edge: EdgeReq, movable: bool) -> Result<(), String> {
        if let Some(meta) = self.meta.get(&edge.source) {
            if meta.subdir != edge.subdir {
                return Err(format!(
                    "source `{}` is already resolved with root `{}`, not `{}`; one source may expose one package root per build",
                    edge.source, meta.subdir, edge.subdir
                ));
            }
        } else {
            let kind = if edge.source.starts_with("git+") {
                SourceKind::Git
            } else if edge.source.starts_with("path+") {
                SourceKind::Path
            } else {
                SourceKind::Registry
            };
            self.meta.insert(
                edge.source.clone(),
                SourceMeta {
                    kind,
                    clone_url: edge.clone_url.clone(),
                    path_root: edge.path_root.clone(),
                    registry_entry: edge.registry_entry.clone(),
                    registry_package: edge.registry_package.clone(),
                    registry_index: edge.registry_index.clone(),
                    subdir: edge.subdir.clone(),
                    key_path: Some(edge.key_path.clone()),
                    path_chain: edge.path_chain.clone(),
                },
            );
        }
        if let Some(meta) = self.meta.get_mut(&edge.source) {
            if meta.clone_url.is_none() {
                meta.clone_url = edge.clone_url.clone();
            }
            if meta.path_root.is_none() {
                meta.path_root = edge.path_root.clone();
            }
            if meta.registry_entry.is_none() {
                meta.registry_entry = edge.registry_entry.clone();
            }
            if meta.registry_package.is_none() {
                meta.registry_package = edge.registry_package.clone();
            }
            if meta.registry_index.is_none() {
                meta.registry_index = edge.registry_index.clone();
            }
        }
        self.constraints
            .entry(edge.source.clone())
            .or_default()
            .push(Constraint {
                parent_key: edge.parent_key.clone(),
                requirement: edge.requirement.clone(),
            });
        if !self.order.contains(&edge.source) {
            self.order.push(edge.source.clone());
        }
        if movable {
            self.movable.insert(edge.source.clone());
        }
        let origin = edge.origin_dir;
        let _ = origin;
        Ok(())
    }
}

#[derive(Debug, Clone)]
enum SolveError {
    Conflict(String),
    Hard(String),
}

struct Solver<'a> {
    manager: &'a mut Manager,
    all_movable: bool,
    target_key: Option<String>,
    steps: usize,
    registry_config: Option<registry::RegistryConfig>,
    index_cache: HashMap<String, registry::IndexFile>,
}

const MAX_SEARCH_STEPS: usize = 50_000;

impl<'a> Solver<'a> {
    fn new(manager: &'a mut Manager, all_movable: bool, target_key: Option<String>) -> Self {
        Self {
            manager,
            all_movable,
            target_key,
            steps: 0,
            registry_config: None,
            index_cache: HashMap::new(),
        }
    }

    fn load_config(&mut self) -> Result<(), String> {
        if self.registry_config.is_none() {
            self.registry_config = Some(registry::RegistryConfig::load()?);
        }
        Ok(())
    }

    fn config(&self) -> &registry::RegistryConfig {
        self.registry_config
            .as_ref()
            .expect("registry config loaded before use")
    }

    fn default_origin(&self) -> PathBuf {
        if self.manager.root == Path::new(".") {
            PathBuf::from(".")
        } else {
            self.manager.root.clone()
        }
    }

    fn build_edge(
        &mut self,
        key: &str,
        spec: &DepSpec,
        parent_key: &str,
        key_path: &str,
        origin_dir: &Path,
        path_chain: &[PathBuf],
    ) -> Result<EdgeReq, String> {
        validate_spec(key, spec)?;
        if let Some(path) = &spec.path {
            if Path::new(path).is_absolute() {
                return Err(format!(
                    "dependency `{key}` uses an absolute path `{path}`; path dependencies must be relative"
                ));
            }
            let raw_root = spec.root.as_deref().unwrap_or(".");
            if !safe_subdir(raw_root) {
                return Err(format!(
                    "dependency `{key}` has root `{raw_root}`; root must stay inside the dependency"
                ));
            }
            let subdir = normalize_subdir(raw_root);
            let base = normalize_path(origin_dir.join(path));
            let root = if subdir == "." {
                base
            } else {
                normalize_path(base.join(&subdir))
            };
            let target_root = normalize_path(root.clone());
            if path_chain
                .iter()
                .any(|ancestor| normalize_path(ancestor.clone()) == target_root)
            {
                return Err(format!(
                    "path dependency cycle: `{key}` resolves to `{}`",
                    target_root.display()
                ));
            }
            let origin_norm = normalize_path(origin_dir.to_path_buf());
            let anchor = self.manager.fetched_anchors.get(&origin_norm).cloned();
            let source = path_dependency_source(
                &self.manager.root,
                anchor
                    .as_ref()
                    .map(|(source, anchor_root)| (source.as_str(), anchor_root.as_path())),
                &root,
                key,
            )?;
            if let Some((anchor_source, anchor_root)) = anchor {
                self.manager
                    .fetched_anchors
                    .insert(target_root.clone(), (anchor_source, anchor_root));
            }
            let mut child_chain = path_chain.to_vec();
            child_chain.push(target_root);
            return Ok(EdgeReq {
                key: key.to_string(),
                key_path: key_path.to_string(),
                parent_key: parent_key.to_string(),
                source,
                requirement: spec.version.clone().unwrap_or_default(),
                subdir: ".".to_string(),
                origin_dir: origin_dir.to_path_buf(),
                clone_url: None,
                path_root: Some(root),
                registry_entry: None,
                registry_package: None,
                registry_index: None,
                path_chain: child_chain,
            });
        }
        if let Some(git) = &spec.git {
            let (source, clone_url) = canonical_git_source(git)?;
            let raw_root = spec.root.as_deref().unwrap_or(".");
            if !safe_subdir(raw_root) {
                return Err(format!(
                    "dependency `{key}` has root `{raw_root}`; root must stay inside the checkout"
                ));
            }
            let subdir = normalize_subdir(raw_root);
            return Ok(EdgeReq {
                key: key.to_string(),
                key_path: key_path.to_string(),
                parent_key: parent_key.to_string(),
                source,
                requirement: spec.version.clone().unwrap_or_else(|| "*".to_string()),
                subdir,
                origin_dir: origin_dir.to_path_buf(),
                clone_url: Some(clone_url),
                path_root: None,
                registry_entry: None,
                registry_package: None,
                registry_index: None,
                path_chain: Vec::new(),
            });
        }
        if let Some(alias) = &spec.registry {
            self.load_config()?;
            let entry = self.config().resolve(alias)?;
            let index = entry.index.clone();
            let source = format!("registry+{index}#{key}");
            let raw_root = spec.root.as_deref().unwrap_or(".");
            if normalize_subdir(raw_root) != "." {
                return Err(format!(
                    "dependency `{key}` uses a registry source; `root` must be `.`"
                ));
            }
            return Ok(EdgeReq {
                key: key.to_string(),
                key_path: key_path.to_string(),
                parent_key: parent_key.to_string(),
                source,
                requirement: spec.version.clone().unwrap_or_else(|| "*".to_string()),
                subdir: ".".to_string(),
                origin_dir: origin_dir.to_path_buf(),
                clone_url: None,
                path_root: None,
                registry_entry: Some(entry),
                registry_package: Some(key.to_string()),
                registry_index: Some(index),
                path_chain: Vec::new(),
            });
        }
        Err(format!(
            "dependency `{key}` needs `git`, `path`, or `registry`"
        ))
    }

    fn build_registry_child_edge(
        &mut self,
        parent_key: &str,
        parent_path: &str,
        parent_index: &str,
        parent_entry: &registry::RegistryEntry,
        dependency: &registry::IndexDependency,
    ) -> Result<EdgeReq, String> {
        let key = dependency.name.trim();
        if !is_dependency_key(key) {
            return Err(format!(
                "registry metadata has invalid dependency name `{}`",
                dependency.name
            ));
        }
        let requirement = dependency.requirement.trim();
        if requirement.is_empty() {
            return Err(format!(
                "registry metadata dependency `{key}` has an empty requirement"
            ));
        }
        VersionReq::parse(requirement)
            .map_err(|error| format!("registry metadata dependency `{key}`: {error}"))?;
        self.load_config()?;
        let dep_index = match &dependency.registry {
            Some(value) => match registry::canonical_index_url(value) {
                Ok(index) => index,
                Err(_) => self.config().resolve(value)?.index,
            },
            None => parent_index.to_string(),
        };
        let entry = if dep_index == parent_index {
            parent_entry.clone()
        } else {
            self.config()
                .find_by_index(&dep_index)
                .map(|(_, entry)| entry)
                .ok_or_else(|| {
                    format!("registry `{dep_index}` is not configured; add it to the user config `[registries]`")
                })?
        };
        let source = format!("registry+{dep_index}#{key}");
        let key_path = format!("{parent_path}/{key}");
        Ok(EdgeReq {
            key: key.to_string(),
            key_path,
            parent_key: parent_key.to_string(),
            source,
            requirement: requirement.to_string(),
            subdir: ".".to_string(),
            origin_dir: PathBuf::from("."),
            clone_url: None,
            path_root: None,
            registry_entry: Some(entry),
            registry_package: Some(key.to_string()),
            registry_index: Some(dep_index),
            path_chain: Vec::new(),
        })
    }

    fn solve(&mut self, keys: &[String]) -> Result<SolveState, String> {
        let dependencies = self.manager.manifest.dependencies.clone();
        let mut state = SolveState::default();
        for key in keys {
            let Some(spec) = dependencies.get(key) else {
                return Err(format!(
                    "dependency `{key}` is not declared in `{}/lt.toml`",
                    self.manager.root.display()
                ));
            };
            let origin = self
                .manager
                .dep_origin
                .get(key)
                .cloned()
                .unwrap_or_else(|| self.default_origin());
            let edge = self.build_edge(
                key,
                spec,
                "root",
                key,
                &origin,
                &[normalize_path(origin.clone())],
            )?;
            let movable = self.all_movable || self.target_key.as_deref() == Some(key);
            state.add_edge(edge.clone(), movable)?;
            state.root_edges.push(edge);
        }
        match self.search(&state) {
            Ok(solution) => Ok(solution),
            Err(SolveError::Conflict(message)) | Err(SolveError::Hard(message)) => Err(message),
        }
    }

    fn search(&mut self, state: &SolveState) -> Result<SolveState, SolveError> {
        self.steps += 1;
        if self.steps > MAX_SEARCH_STEPS {
            return Err(SolveError::Hard(
                "dependency resolution exceeded the search limit; simplify conflicting requirements"
                    .to_string(),
            ));
        }
        // Every decided package must still satisfy every constraint gathered
        // so far, and pinned decisions must not have become movable.
        for (source, decision) in &state.decisions {
            if decision.pinned && state.movable.contains(source) {
                return Err(SolveError::Conflict(format!(
                    "locked pin for `{source}` is inside the movable update closure"
                )));
            }
            let constraints = state.constraints.get(source).cloned().unwrap_or_default();
            for constraint in &constraints {
                let matches = match &decision.candidate {
                    Candidate::Path { .. } => true,
                    Candidate::Git {
                        commit, version, ..
                    } => {
                        git_requirement_matches(&constraint.requirement, commit, version.as_deref())
                            .map_err(SolveError::Hard)?
                    }
                    Candidate::Registry { version, .. } => {
                        registry_requirement_matches(&constraint.requirement, version)
                            .map_err(SolveError::Hard)?
                    }
                };
                if !matches {
                    let candidate_version = match &decision.candidate {
                        Candidate::Git {
                            version, commit, ..
                        } => version.clone().unwrap_or_else(|| commit.clone()),
                        Candidate::Registry { version, .. } => version.clone(),
                        Candidate::Path { .. } => "path".to_string(),
                    };
                    return Err(SolveError::Conflict(format!(
                        "candidate `{candidate_version}` for `{source}` does not satisfy `{}`: {}; requirements: {}",
                        constraint.parent_key,
                        constraint.requirement,
                        describe_constraints(&constraints)
                    )));
                }
            }
        }
        let next_source = state
            .order
            .iter()
            .find(|source| {
                !state.decisions.contains_key(*source) && state.movable.contains(*source)
            })
            .or_else(|| {
                state
                    .order
                    .iter()
                    .find(|source| !state.decisions.contains_key(*source))
            })
            .cloned();
        let Some(source) = next_source else {
            return Ok(state.clone());
        };
        let constraints = state.constraints.get(&source).cloned().unwrap_or_default();
        let choices = self.candidates_for(&source, state, &constraints)?;
        if choices.is_empty() {
            return Err(SolveError::Conflict(format!(
                "no version of `{source}` satisfies {}",
                describe_constraints(&constraints)
            )));
        }
        let mut last_conflict: Option<String> = None;
        for choice in choices {
            let mut next = state.clone();
            let decision = match self.make_decision(&source, state, &choice) {
                Ok(decision) => decision,
                Err(SolveError::Hard(error)) => return Err(SolveError::Hard(error)),
                Err(SolveError::Conflict(error)) => {
                    last_conflict = Some(error);
                    continue;
                }
            };
            let source_movable = self.all_movable || state.movable.contains(&source);
            let propagate_movable = self.all_movable || source_movable || !decision.pinned;
            for child in &decision.children {
                next.add_edge(child.clone(), propagate_movable)
                    .map_err(SolveError::Hard)?;
            }
            if !decision.pinned {
                next.movable.insert(source.clone());
            }
            next.decisions.insert(source.clone(), decision);
            match self.search(&next) {
                Ok(solution) => return Ok(solution),
                Err(SolveError::Hard(error)) => return Err(SolveError::Hard(error)),
                Err(SolveError::Conflict(error)) => last_conflict = Some(error),
            }
        }
        Err(SolveError::Conflict(last_conflict.unwrap_or_else(|| {
            format!(
                "no candidate for `{source}` satisfies {}",
                describe_constraints(&constraints)
            )
        })))
    }

    fn candidates_for(
        &mut self,
        source: &str,
        state: &SolveState,
        constraints: &[Constraint],
    ) -> Result<Vec<CandidateChoice>, SolveError> {
        let meta = state
            .meta
            .get(source)
            .cloned()
            .ok_or_else(|| SolveError::Hard(format!("missing metadata for `{source}`")))?;
        let movable = self.all_movable || state.movable.contains(source);
        match meta.kind {
            SourceKind::Path => {
                let root = meta.path_root.clone().ok_or_else(|| {
                    SolveError::Hard(format!("path source `{source}` has no root"))
                })?;
                Ok(vec![CandidateChoice::Path {
                    root,
                    pinned: !movable,
                }])
            }
            SourceKind::Git => self.git_candidates(source, &meta, constraints, movable),
            SourceKind::Registry => self.registry_candidates(source, &meta, constraints, movable),
        }
    }

    fn git_candidates(
        &mut self,
        source: &str,
        meta: &SourceMeta,
        constraints: &[Constraint],
        movable: bool,
    ) -> Result<Vec<CandidateChoice>, SolveError> {
        let reqs: Vec<&str> = constraints
            .iter()
            .map(|constraint| constraint.requirement.trim())
            .collect();
        let commits: Vec<&str> = reqs
            .iter()
            .copied()
            .filter(|requirement| is_commit(requirement))
            .collect();
        if !commits.is_empty() {
            let first = commits[0];
            if commits
                .iter()
                .any(|commit| !commit.eq_ignore_ascii_case(first))
            {
                return Err(SolveError::Conflict(format!(
                    "conflicting commit requirements for `{source}`: {}",
                    describe_constraints(constraints)
                )));
            }
            let incompatible = reqs.iter().any(|requirement| {
                !is_commit(requirement) && *requirement != "*" && !requirement.is_empty()
            });
            if incompatible {
                return Err(SolveError::Conflict(format!(
                    "a commit requirement for `{source}` cannot satisfy {}",
                    describe_constraints(constraints)
                )));
            }
            let commit = first.to_ascii_lowercase();
            if !movable {
                if let Some(package) = self.locked_git_package(source) {
                    if package
                        .commit
                        .as_deref()
                        .is_some_and(|locked| locked.eq_ignore_ascii_case(&commit))
                    {
                        return Ok(vec![CandidateChoice::Git {
                            commit,
                            version: package.version.clone(),
                            pinned: true,
                        }]);
                    }
                }
            }
            return Ok(vec![CandidateChoice::Git {
                commit,
                version: None,
                pinned: false,
            }]);
        }
        let parsed: Vec<VersionReq> = reqs
            .iter()
            .map(|requirement| {
                if requirement.is_empty() {
                    Ok(VersionReq::Any)
                } else {
                    VersionReq::parse(requirement)
                }
            })
            .collect::<Result<_, _>>()
            .map_err(SolveError::Hard)?;
        let exact_tags: Vec<String> = parsed
            .iter()
            .filter_map(|requirement| match requirement {
                VersionReq::ExactTag(tag) => Some(tag.clone()),
                _ => None,
            })
            .collect();
        if exact_tags
            .iter()
            .any(|tag| exact_tags.first().is_some_and(|first| first != tag))
        {
            return Err(SolveError::Conflict(format!(
                "conflicting exact tags for `{source}`: {}",
                describe_constraints(constraints)
            )));
        }
        if let Some(tag) = exact_tags.first().cloned() {
            let clone_url = meta
                .clone_url
                .clone()
                .ok_or_else(|| SolveError::Hard(format!("git source `{source}` has no URL")))?;
            if !movable {
                if let Some(package) = self.locked_git_package(source) {
                    if constraint_matches_git(
                        &parsed,
                        package.commit.as_deref(),
                        package.version.as_deref(),
                    )? {
                        let commit = package.commit.clone().ok_or_else(|| {
                            SolveError::Hard(format!("lock package `{}` has no commit", package.id))
                        })?;
                        return Ok(vec![CandidateChoice::Git {
                            commit,
                            version: package.version.clone(),
                            pinned: true,
                        }]);
                    }
                }
            }
            let commit = self
                .manager
                .tag_commit(&clone_url, &tag)
                .map_err(SolveError::Hard)?
                .ok_or_else(|| SolveError::Conflict(format!("`{clone_url}` has no tag `{tag}`")))?;
            // Other requirements must still be satisfied by the tag's version.
            let version = Version::parse_tag(&tag);
            for requirement in &parsed {
                match requirement {
                    VersionReq::Any | VersionReq::ExactTag(_) => {}
                    VersionReq::Semver { .. } => match &version {
                        Some(version) if requirement.matches(version) => {}
                        _ => {
                            return Err(SolveError::Conflict(format!(
                                "`{clone_url}` tag `{tag}` does not satisfy {}",
                                describe_constraints(constraints)
                            )));
                        }
                    },
                }
            }
            return Ok(vec![CandidateChoice::Git {
                commit,
                version: Some(tag),
                pinned: false,
            }]);
        }

        if !movable {
            if let Some(package) = self.locked_git_package(source) {
                if constraint_matches_git(
                    &parsed,
                    package.commit.as_deref(),
                    package.version.as_deref(),
                )? {
                    let commit = package.commit.clone().ok_or_else(|| {
                        SolveError::Hard(format!("lock package `{}` has no commit", package.id))
                    })?;
                    return Ok(vec![CandidateChoice::Git {
                        commit,
                        version: package.version.clone(),
                        pinned: true,
                    }]);
                }
            }
        }

        let clone_url = meta
            .clone_url
            .clone()
            .ok_or_else(|| SolveError::Hard(format!("git source `{source}` has no URL")))?;
        let tags = self.manager.tags(&clone_url).map_err(SolveError::Hard)?;
        let mut choices = Vec::new();
        for (version, commit, tag) in tags.iter().rev() {
            if parsed
                .iter()
                .all(|requirement| requirement.matches(version))
            {
                choices.push(CandidateChoice::Git {
                    commit: commit.clone(),
                    version: Some(tag.clone()),
                    pinned: false,
                });
            }
        }
        if choices.is_empty() {
            let mut message = format!(
                "no version of `{source}` satisfies {}",
                describe_constraints(constraints)
            );
            let pre: Vec<String> = tags
                .iter()
                .filter(|(version, _, _)| {
                    !version.as_semver().pre.is_empty()
                        && parsed
                            .iter()
                            .all(|requirement| requirement.matches_ignoring_prerelease(version))
                })
                .map(|(_, _, tag)| tag.clone())
                .collect();
            if !pre.is_empty() {
                message.push_str(&format!(
                    "; pre-release version(s) would match if enabled: {}",
                    pre.join(", ")
                ));
            }
            return Err(SolveError::Conflict(message));
        }
        Ok(choices)
    }

    fn locked_git_package(&self, source: &str) -> Option<LockPackage> {
        self.manager.locked_package_for_source(source, "git")
    }

    fn registry_candidates(
        &mut self,
        source: &str,
        meta: &SourceMeta,
        constraints: &[Constraint],
        movable: bool,
    ) -> Result<Vec<CandidateChoice>, SolveError> {
        let entry = meta
            .registry_entry
            .clone()
            .ok_or_else(|| SolveError::Hard(format!("registry source `{source}` has no entry")))?;
        let package = meta.registry_package.clone().ok_or_else(|| {
            SolveError::Hard(format!("registry source `{source}` has no package"))
        })?;
        let index = meta
            .registry_index
            .clone()
            .unwrap_or_else(|| entry.index.clone());
        let parsed: Vec<VersionReq> = constraints
            .iter()
            .map(|constraint| {
                let requirement = constraint.requirement.trim();
                if requirement.is_empty() {
                    Ok(VersionReq::Any)
                } else {
                    VersionReq::parse(requirement)
                }
            })
            .collect::<Result<_, _>>()
            .map_err(SolveError::Hard)?;
        let locked = self.manager.locked_package_for_source(source, "registry");
        if !movable {
            if let Some(locked_package) = &locked {
                if let Some(version) = &locked_package.version {
                    let matches = Version::parse_tag(version).is_some_and(|parsed_version| {
                        parsed
                            .iter()
                            .all(|requirement| requirement.matches(&parsed_version))
                    });
                    if matches {
                        let checksum = locked_package.checksum.clone().ok_or_else(|| {
                            SolveError::Hard(format!(
                                "lock package `{}` has no checksum",
                                locked_package.id
                            ))
                        })?;
                        let mut dependencies = Vec::new();
                        for edge in &locked_package.dependencies {
                            let mut dep_registry = edge.registry.clone();
                            if dep_registry.is_none() {
                                if let Some(target) = self.manager.lock.packages.get(&edge.id) {
                                    if target.registry != locked_package.registry {
                                        dep_registry = target.registry.clone();
                                    }
                                }
                            }
                            dependencies.push(registry::IndexDependency {
                                name: edge.key.clone(),
                                requirement: edge.requirement.clone(),
                                registry: dep_registry,
                            });
                        }
                        let metadata = registry::IndexVersion {
                            version: version.clone(),
                            checksum: checksum.clone(),
                            yanked: locked_package.yanked,
                            dependencies,
                            attestation: None,
                            attestation_sha256: locked_package.attestation.clone(),
                        };
                        return Ok(vec![CandidateChoice::Registry {
                            version: version.clone(),
                            checksum,
                            yanked: locked_package.yanked,
                            attestation: locked_package.attestation.clone(),
                            metadata: Box::new(metadata),
                            entry,
                            package,
                            index,
                            pinned: true,
                        }]);
                    }
                }
            }
        }
        let cache_key = format!("{index}#{package}");
        let index_file = if let Some(index_file) = self.index_cache.get(&cache_key) {
            index_file.clone()
        } else {
            let fetched = registry::fetch_index(
                &entry,
                &package,
                &self.manager.cache_dir,
                self.manager.offline,
            )
            .map_err(SolveError::Hard)?;
            self.index_cache.insert(cache_key, fetched.clone());
            fetched
        };
        let mut versions: Vec<(Version, registry::IndexVersion)> = Vec::new();
        for entry in &index_file.versions {
            let Some(version) = Version::parse_tag(&entry.version) else {
                continue;
            };
            versions.push((version, entry.clone()));
        }
        versions.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.version.cmp(&b.1.version)));
        let mut choices = Vec::new();
        let mut yanked_matches = Vec::new();
        let mut prerelease_matches = Vec::new();
        for (version, metadata) in versions.iter().rev() {
            let matches = parsed
                .iter()
                .all(|requirement| requirement.matches(version));
            if metadata.yanked {
                if matches {
                    yanked_matches.push(metadata.version.clone());
                    let exact_locked = locked.as_ref().is_some_and(|package| {
                        package.version.as_deref() == Some(metadata.version.as_str())
                            && parsed
                                .iter()
                                .any(|requirement| requirement.is_exact_pin(version))
                    });
                    if exact_locked {
                        choices.push(CandidateChoice::Registry {
                            version: metadata.version.clone(),
                            checksum: metadata.checksum.clone(),
                            yanked: true,
                            attestation: metadata.attestation_sha256.clone(),
                            metadata: Box::new(metadata.clone()),
                            entry: entry.clone(),
                            package: package.clone(),
                            index: index.clone(),
                            pinned: false,
                        });
                    }
                }
                continue;
            }
            if matches {
                choices.push(CandidateChoice::Registry {
                    version: metadata.version.clone(),
                    checksum: metadata.checksum.clone(),
                    yanked: false,
                    attestation: metadata.attestation_sha256.clone(),
                    metadata: Box::new(metadata.clone()),
                    entry: entry.clone(),
                    package: package.clone(),
                    index: index.clone(),
                    pinned: false,
                });
            } else if !version.as_semver().pre.is_empty()
                && parsed
                    .iter()
                    .all(|requirement| requirement.matches_ignoring_prerelease(version))
            {
                prerelease_matches.push(metadata.version.clone());
            }
        }
        if choices.is_empty() {
            let mut message = format!(
                "no version of `{source}` satisfies {}",
                describe_constraints(constraints)
            );
            if !yanked_matches.is_empty() {
                message.push_str(&format!(
                    "; yanked version(s) would match: {}",
                    yanked_matches.join(", ")
                ));
            }
            if !prerelease_matches.is_empty() {
                message.push_str(&format!(
                    "; pre-release version(s) would match if enabled: {}",
                    prerelease_matches.join(", ")
                ));
            }
            return Err(SolveError::Conflict(message));
        }
        Ok(choices)
    }

    fn make_decision(
        &mut self,
        source: &str,
        state: &SolveState,
        choice: &CandidateChoice,
    ) -> Result<Decision, SolveError> {
        let meta = state
            .meta
            .get(source)
            .cloned()
            .ok_or_else(|| SolveError::Hard(format!("missing metadata for `{source}`")))?;
        let key_path = meta.key_path.clone().unwrap_or_else(|| source.to_string());
        match choice {
            CandidateChoice::Path { root, pinned } => {
                let manifest = self
                    .manager
                    .manifest_at(root, true)
                    .map_err(SolveError::Hard)?;
                let path_chain = state
                    .meta
                    .get(source)
                    .map(|meta| meta.path_chain.clone())
                    .unwrap_or_default();
                let mut children = Vec::new();
                for (key, spec) in &manifest.dependencies {
                    let child_path = format!("{key_path}/{key}");
                    let child = self
                        .build_edge(key, spec, &key_path, &child_path, root, &path_chain)
                        .map_err(SolveError::Hard)?;
                    children.push(child);
                }
                Ok(Decision {
                    candidate: Candidate::Path { root: root.clone() },
                    pinned: *pinned,
                    children,
                })
            }
            CandidateChoice::Git {
                commit,
                version,
                pinned,
            } => {
                let clone_url = meta
                    .clone_url
                    .clone()
                    .ok_or_else(|| SolveError::Hard(format!("git source `{source}` has no URL")))?;
                let subdir = meta.subdir.clone();
                let root = self
                    .manager
                    .checkout(source, &clone_url, commit, &subdir)
                    .map_err(SolveError::Hard)?;
                let manifest = self
                    .manager
                    .manifest_at(&root, true)
                    .map_err(SolveError::Hard)?;
                let root_norm = normalize_path(root.clone());
                self.manager
                    .fetched_anchors
                    .insert(root_norm.clone(), (source.to_string(), root_norm.clone()));
                let path_chain = vec![root_norm];
                let mut children = Vec::new();
                for (key, spec) in &manifest.dependencies {
                    let child_path = format!("{key_path}/{key}");
                    let child = self
                        .build_edge(key, spec, &key_path, &child_path, &root, &path_chain)
                        .map_err(SolveError::Hard)?;
                    children.push(child);
                }
                Ok(Decision {
                    candidate: Candidate::Git {
                        root,
                        commit: commit.clone(),
                        version: version.clone(),
                        clone_url,
                        subdir,
                    },
                    pinned: *pinned,
                    children,
                })
            }
            CandidateChoice::Registry {
                version,
                checksum,
                yanked,
                attestation,
                metadata,
                entry,
                package,
                index,
                pinned,
            } => {
                let mut children = Vec::new();
                for dependency in &metadata.dependencies {
                    let child = self
                        .build_registry_child_edge(&key_path, &key_path, index, entry, dependency)
                        .map_err(SolveError::Hard)?;
                    children.push(child);
                }
                Ok(Decision {
                    candidate: Candidate::Registry {
                        version: version.clone(),
                        checksum: checksum.clone(),
                        yanked: *yanked,
                        attestation: attestation.clone(),
                        attestation_url: metadata.attestation.clone(),
                        entry: entry.clone(),
                        package: package.clone(),
                        index: index.clone(),
                    },
                    pinned: *pinned,
                    children,
                })
            }
        }
    }
}

#[derive(Debug, Clone)]
enum CandidateChoice {
    Path {
        root: PathBuf,
        pinned: bool,
    },
    Git {
        commit: String,
        version: Option<String>,
        pinned: bool,
    },
    Registry {
        version: String,
        checksum: String,
        yanked: bool,
        attestation: Option<String>,
        metadata: Box<registry::IndexVersion>,
        entry: registry::RegistryEntry,
        package: String,
        index: String,
        pinned: bool,
    },
}

fn constraint_matches_git(
    parsed: &[VersionReq],
    commit: Option<&str>,
    version: Option<&str>,
) -> Result<bool, SolveError> {
    let Some(commit) = commit else {
        return Ok(false);
    };
    for requirement in parsed {
        match requirement {
            VersionReq::Any => {
                let Some(version) = version else {
                    return Ok(false);
                };
                let Some(parsed_version) = Version::parse_tag(version) else {
                    return Ok(false);
                };
                if !requirement.matches(&parsed_version) {
                    return Ok(false);
                }
            }
            VersionReq::ExactTag(tag) => {
                if version != Some(tag.as_str()) {
                    return Ok(false);
                }
            }
            VersionReq::Semver { .. } => {
                let Some(version) = version else {
                    return Ok(false);
                };
                let Some(parsed_version) = Version::parse_tag(version) else {
                    return Ok(false);
                };
                if !requirement.matches(&parsed_version) {
                    return Ok(false);
                }
            }
        }
    }
    let _ = commit;
    Ok(true)
}

fn describe_constraints(constraints: &[Constraint]) -> String {
    if constraints.is_empty() {
        return "(no requirements)".to_string();
    }
    constraints
        .iter()
        .map(|constraint| {
            let requirement = if constraint.requirement.trim().is_empty() {
                "*".to_string()
            } else {
                constraint.requirement.trim().to_string()
            };
            format!("{}: {}", constraint.parent_key, requirement)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(target_arch = "wasm32")]
fn oidc_source_token() -> Result<String, String> {
    Err("OIDC token fetch is not supported in wasm builds".to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn oidc_source_token() -> Result<String, String> {
    if let Ok(token) = std::env::var("LT_OIDC_TOKEN") {
        let token = token.trim();
        if !token.is_empty() {
            return Ok(token.to_string());
        }
        return Err("`LT_OIDC_TOKEN` is empty".to_string());
    }
    let (Ok(url), Ok(request_token)) = (
        std::env::var("ACTIONS_ID_TOKEN_REQUEST_URL"),
        std::env::var("ACTIONS_ID_TOKEN_REQUEST_TOKEN"),
    ) else {
        return Err(
            "`--oidc` requires `LT_OIDC_TOKEN` or GitHub Actions `ACTIONS_ID_TOKEN_REQUEST_URL`/`ACTIONS_ID_TOKEN_REQUEST_TOKEN` in the environment"
                .to_string(),
        );
    };
    if request_token.trim().is_empty() {
        return Err("`ACTIONS_ID_TOKEN_REQUEST_TOKEN` is empty".to_string());
    }
    let separator = if url.contains('?') { '&' } else { '?' };
    let request_url = format!("{url}{separator}audience=lt-registry");
    let response = ureq::get(&request_url)
        .header("Authorization", &format!("Bearer {}", request_token.trim()))
        .header("Accept", "application/json")
        .call()
        .map_err(|error| format!("OIDC token request failed: {error}"))?;
    let mut response = response;
    let body: serde_json::Value = response
        .body_mut()
        .read_json()
        .map_err(|error| format!("OIDC token response is not valid JSON: {error}"))?;
    body.get("value")
        .and_then(|value| value.as_str())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "OIDC token response did not include a non-empty `value`".to_string())
}

fn validate_publish_native_providers(
    root: &Path,
    manifest_path: &Path,
    manifest: &Manifest,
) -> Result<(), String> {
    let local: Vec<(&NativePackageId, &NativeProvider)> = manifest
        .native
        .iter()
        .filter(|(id, _)| id.dependency.is_none())
        .collect();
    if local.is_empty() {
        return Ok(());
    }
    validate_native_provider_keys(root, manifest_path, local.iter().map(|(id, _)| *id))?;
    let canonical_root = root.canonicalize().ok();
    let canonical_native = canonical_root
        .as_ref()
        .and_then(|root| root.join("native").canonicalize().ok());
    for (id, provider) in local {
        for (target, command) in provider.iter() {
            for arg in &command.argv {
                let arg_path = Path::new(arg);
                if arg_path.is_absolute() {
                    continue;
                }
                let normalized = normalize(arg_path.to_path_buf());
                let full = root.join(&normalized);
                let Ok(metadata) = std::fs::symlink_metadata(&full) else {
                    continue;
                };
                // Walk every component so a symlink anywhere below the project
                // root is rejected: symlink assets are not archived, and a link
                // escaping `native/` would otherwise pass the lexical check.
                let mut cursor = root.to_path_buf();
                let mut symlink = false;
                for component in normalized.components() {
                    cursor.push(component.as_os_str());
                    if std::fs::symlink_metadata(&cursor)
                        .map(|metadata| metadata.file_type().is_symlink())
                        .unwrap_or(false)
                    {
                        symlink = true;
                        break;
                    }
                }
                if symlink || metadata.file_type().is_symlink() {
                    return Err(format!(
                        "`{}`: native provider `{id}` target `{target}` references `{arg}`; plugin assets must be regular files under `native/` without symlinks",
                        manifest_path.display()
                    ));
                }
                let under_native = matches!(
                    normalized.components().next(),
                    Some(std::path::Component::Normal(part)) if part == "native"
                );
                if !under_native {
                    return Err(format!(
                        "`{}`: native provider `{id}` target `{target}` references `{arg}`; plugin files must live under `native/`",
                        manifest_path.display()
                    ));
                }
                if let (Some(native), Ok(canonical_full)) = (&canonical_native, full.canonicalize())
                {
                    if !canonical_full.starts_with(native) {
                        return Err(format!(
                            "`{}`: native provider `{id}` target `{target}` references `{arg}`; plugin files must resolve under `native/`",
                            manifest_path.display()
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn validate_publish_effective_dependencies(
    manifest: &Manifest,
    config: &registry::RegistryConfig,
    label: &str,
    command: &str,
) -> Result<(), String> {
    for (key, spec) in &manifest.dependencies {
        let prefix = format!("cannot publish {label} dependency `{key}` (command `{command}`)");
        if spec.path.is_some() {
            return Err(format!(
                "{prefix}: path dependencies are not allowed in registry packages"
            ));
        }
        if spec.git.is_some() {
            return Err(format!(
                "{prefix}: git dependencies are not allowed in registry packages"
            ));
        }
        let Some(alias) = &spec.registry else {
            return Err(format!("{prefix}: missing registry"));
        };
        config
            .resolve(alias)
            .map_err(|error| format!("{prefix}: {error}"))?;
    }
    Ok(())
}

#[cfg(test)]
fn build_publish_archive(
    root: &Path,
    manifest: &Manifest,
    package: &str,
    version: &str,
) -> Result<Vec<u8>, String> {
    let out_dirs: Vec<String> = manifest
        .build
        .out
        .as_deref()
        .map(normalize_subdir)
        .filter(|out| out != ".")
        .into_iter()
        .collect();
    build_publish_archive_with_out_dirs(root, manifest, package, version, &out_dirs)
}

fn build_publish_archive_with_out_dirs(
    root: &Path,
    _manifest: &Manifest,
    package: &str,
    version: &str,
    out_dirs: &[String],
) -> Result<Vec<u8>, String> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let manifest_path = root.join("lt.toml");
    let manifest_bytes = std::fs::read(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    files.insert("lt.toml".to_string(), manifest_bytes);
    collect_publish_files(root, root, out_dirs, &mut files)?;
    let mut directories: BTreeSet<String> = BTreeSet::new();
    for path in files.keys() {
        let mut current = Path::new(path);
        while let Some(parent) = current.parent() {
            if parent.as_os_str().is_empty() {
                break;
            }
            let text = parent
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if !text.is_empty() {
                directories.insert(text);
            }
            current = parent;
        }
    }
    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);
        for directory in &directories {
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_mode(0o755);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_entry_type(tar::EntryType::Directory);
            builder
                .append_data(&mut header, format!("{directory}/"), std::io::empty())
                .map_err(|error| format!("cannot build archive: {error}"))?;
        }
        for (path, bytes) in &files {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_entry_type(tar::EntryType::Regular);
            builder
                .append_data(&mut header, path, bytes.as_slice())
                .map_err(|error| format!("cannot build archive: {error}"))?;
        }
        builder
            .finish()
            .map_err(|error| format!("cannot build archive: {error}"))?;
    }
    let encoder = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::default());
    let mut encoder = encoder;
    use std::io::Write;
    encoder
        .write_all(&tar_bytes)
        .map_err(|error| format!("cannot compress archive for `{package}@{version}`: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("cannot compress archive for `{package}@{version}`: {error}"))
}

fn verify_published_archive_checksum(
    entry: &registry::RegistryEntry,
    package: &str,
    version: &str,
    archive: &[u8],
    cache_dir: &Path,
) -> Result<(), String> {
    let local_checksum = sha256_hex(archive);
    let index = registry::fetch_index(entry, package, cache_dir, false)
        .map_err(|error| format!("cannot verify existing version checksum: {error}"))?;
    let Some(existing) = index
        .versions
        .iter()
        .find(|candidate| candidate.version == version)
    else {
        return Err(format!(
            "published version `{package}@{version}` is missing from the registry index"
        ));
    };
    if !existing.checksum.eq_ignore_ascii_case(&local_checksum) {
        return Err(format!(
            "local archive checksum {local_checksum} differs from published {}",
            existing.checksum
        ));
    }
    Ok(())
}

fn is_publish_out_path(relative: &str, out_dirs: &[String]) -> bool {
    out_dirs
        .iter()
        .any(|out_dir| relative == out_dir || relative.starts_with(&format!("{out_dir}/")))
}

fn collect_publish_files(
    base: &Path,
    directory: &Path,
    out_dirs: &[String],
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut entries: Vec<_> = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if name.starts_with('.') || name == "vendor" || is_skipped_package_dir(name.as_ref()) {
                continue;
            }
            let relative = path.strip_prefix(base).unwrap_or(&path);
            let relative = lock_path(relative);
            if is_publish_out_path(&relative, out_dirs) {
                continue;
            }
            if relative == "native" {
                collect_native_files(base, &path, out_dirs, files)?;
            } else {
                collect_publish_files(base, &path, out_dirs, files)?;
            }
        } else if name.starts_with('.') {
            continue;
        } else {
            let relative = path.strip_prefix(base).unwrap_or(&path);
            let relative = lock_path(relative);
            let extension = path.extension().and_then(|ext| ext.to_str());
            let in_profiles_dir = Path::new(&relative).parent().is_some_and(|parent| {
                parent
                    .components()
                    .any(|component| component.as_os_str() == "lt.profiles")
            });
            let include = extension == Some("lt") || (extension == Some("toml") && in_profiles_dir);
            if include && relative != "lt.toml" {
                let bytes =
                    std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                files.insert(relative, bytes);
            }
        }
    }
    Ok(())
}

fn collect_native_files(
    base: &Path,
    directory: &Path,
    out_dirs: &[String],
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut entries: Vec<_> = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if is_skipped_package_dir(name.as_ref()) {
                continue;
            }
            let relative = path.strip_prefix(base).unwrap_or(&path);
            let relative = lock_path(relative);
            if is_publish_out_path(&relative, out_dirs) {
                continue;
            }
            collect_native_files(base, &path, out_dirs, files)?;
        } else if file_type.is_file() {
            let relative = path.strip_prefix(base).unwrap_or(&path);
            let relative = lock_path(relative);
            let bytes =
                std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            files.insert(relative, bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn build_out_parses_and_round_trips() {
        let manifest = Manifest::parse(
            "[build]\nout = \"dist/packages\"\n\n[dependencies]\nutil = { path = \"../util\" }\n",
        )
        .unwrap();
        assert_eq!(manifest.build.out.as_deref(), Some("dist/packages"));
        assert_eq!(manifest.dependencies.len(), 1);
        let dir = std::env::temp_dir().join(format!("lt-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lt.toml");
        manifest.save(&path).unwrap();
        let reloaded = Manifest::load(&path).unwrap();
        assert_eq!(reloaded.build.out.as_deref(), Some("dist/packages"));
        assert!(std::fs::read_to_string(&path).unwrap().contains("[build]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn native_argv(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    fn write_test_file(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn manifest_native_parses_providers_for_root_and_dependency_packages() {
        let manifest = Manifest::parse(
            r#"
[native."fs"]
ts = ["node", "tools/fs-plugin.mjs"]
py = ["python", "tools/fs_plugin.py"]
go = ["go", "run", "./tools/fs"]
c = ["/usr/bin/env", "sh", "tools/fs-plugin.sh"]
rs = ["cargo", "run", "--quiet", "--manifest-path", "tools/fs-plugin/Cargo.toml", "--"]

[native."acme/fs"]
ts = ["node", "tools/fs-plugin.mjs"]
py = ["python", "tools/fs_plugin.py"]
"#,
        )
        .unwrap();
        let root = NativePackageId::parse("fs").unwrap();
        assert_eq!(root.dependency, None);
        assert_eq!(root.package, "fs");
        assert_eq!(root.to_string(), "fs");
        for (target, expected) in [
            ("ts", &["node", "tools/fs-plugin.mjs"][..]),
            ("py", &["python", "tools/fs_plugin.py"][..]),
            ("go", &["go", "run", "./tools/fs"][..]),
            ("c", &["/usr/bin/env", "sh", "tools/fs-plugin.sh"][..]),
            (
                "rs",
                &[
                    "cargo",
                    "run",
                    "--quiet",
                    "--manifest-path",
                    "tools/fs-plugin/Cargo.toml",
                    "--",
                ][..],
            ),
        ] {
            let expected = native_argv(expected);
            assert_eq!(
                manifest.provider(&root, target),
                Some(expected.as_slice()),
                "target {target}"
            );
        }
        let dep = NativePackageId::parse("acme/fs").unwrap();
        assert_eq!(
            dep,
            NativePackageId {
                dependency: Some("acme".to_string()),
                package: "fs".to_string(),
            }
        );
        assert_eq!(dep.to_string(), "acme/fs");
        assert_eq!(dep.to_string().parse::<NativePackageId>().unwrap(), dep);
        let expected = native_argv(&["node", "tools/fs-plugin.mjs"]);
        assert_eq!(manifest.provider(&dep, "ts"), Some(expected.as_slice()));
        let expected = native_argv(&["python", "tools/fs_plugin.py"]);
        assert_eq!(manifest.provider(&dep, "py"), Some(expected.as_slice()));
        assert_eq!(manifest.provider(&dep, "go"), None);
        assert_eq!(
            manifest.provider(&NativePackageId::parse("other").unwrap(), "ts"),
            None
        );
        assert_eq!(manifest.provider(&root, "js"), None);
    }

    #[test]
    fn native_providers_can_share_argv_and_omit_targets() {
        let manifest = Manifest::parse(
            r#"
[native."one"]
ts = ["node", "tools/plugin.mjs"]

[native."two"]
ts = ["node", "tools/plugin.mjs"]

[native."acme/one"]
ts = ["node", "tools/plugin.mjs"]
"#,
        )
        .unwrap();
        let expected = native_argv(&["node", "tools/plugin.mjs"]);
        for key in ["one", "two", "acme/one"] {
            let id = NativePackageId::parse(key).unwrap();
            assert_eq!(
                manifest.provider(&id, "ts"),
                Some(expected.as_slice()),
                "{key}"
            );
            assert_eq!(manifest.provider(&id, "py"), None, "{key}");
            assert!(manifest.provider(&id, "c").is_none(), "{key}");
        }
        assert_eq!(manifest.native.len(), 3);
        let provider = manifest
            .native
            .get(&NativePackageId::parse("one").unwrap())
            .unwrap();
        assert_eq!(provider.len(), 1);
        assert!(!provider.is_empty());
        assert_eq!(provider.iter().count(), 1);
        assert_eq!(provider.get("ts"), Some(expected.as_slice()));
        assert_eq!(provider.get("py"), None);
    }

    #[test]
    fn manifest_native_rejects_malformed_package_identities() {
        for key in [
            "",
            "/fs",
            "fs/",
            "acme/fs/extra",
            "acme//fs",
            "Fs",
            "fs-name",
            "_fs",
            "1fs",
            "acme/Fs",
            "acme/fs-name",
            "acme/_fs",
            "acme/1fs",
            "acme.fs",
        ] {
            let text = format!("[native.\"{key}\"]\nts = [\"node\"]\n");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(error.contains("native package identity"), "{key}: {error}");
        }
        for valid in ["fs", "fs2", "fs_2", "acme/fs", "acme_2/fs_3"] {
            assert!(NativePackageId::parse(valid).is_ok(), "{valid}");
        }
    }

    #[test]
    fn manifest_native_rejects_invalid_targets_and_argv() {
        for target in ["js", "rust", "TS", "node"] {
            let text = format!("[native.\"fs\"]\n{target} = [\"node\"]\n");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(error.contains("unknown target"), "{target}: {error}");
        }
        for (body, needle) in [
            ("ts = \"node tools/plugin.mjs\"\n", "bare string"),
            ("ts = 1\n", "argv array"),
            ("ts = true\n", "argv array"),
            ("ts = { cmd = \"node\" }\n", "argv array"),
            ("ts = []\n", "must not be empty"),
            ("ts = [\"node\", 1]\n", "must be a string"),
            ("ts = [\"node\", [\"x\"]]\n", "must be a string"),
            ("ts = [\"node\", \"\"]\n", "argv[1]"),
            ("ts = [\"\"]\n", "argv[0]"),
        ] {
            let text = format!("[native.\"fs\"]\n{body}");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(error.contains(needle), "{body:?}: {error}");
        }
        for body in ["native = \"fs\"\n", "native = []\n"] {
            let error = Manifest::parse(body).unwrap_err();
            assert!(
                error.contains("table of package providers"),
                "{body}: {error}"
            );
        }
        for body in ["[native]\nfs = [\"node\"]\n", "[native]\nfs = \"node\"\n"] {
            let error = Manifest::parse(body).unwrap_err();
            assert!(
                error.contains("map target names to argv arrays"),
                "{body}: {error}"
            );
        }
    }

    #[test]
    fn manifest_native_rejects_duplicate_entries() {
        for text in [
            "[native.\"fs\"]\nts = [\"node\"]\nts = [\"other\"]\n",
            "[native.\"fs\"]\nts = [\"node\"]\n[native.\"fs\"]\npy = [\"python\"]\n",
            "[native.\"acme/fs\"]\nts = [\"node\"]\n[native.\"acme/fs\"]\npy = [\"python\"]\n",
        ] {
            let error = Manifest::parse(text).unwrap_err();
            assert!(error.contains("invalid lt.toml"), "{text}: {error}");
            let lower = error.to_lowercase();
            assert!(
                lower.contains("duplicate") || lower.contains("already"),
                "{text}: {error}"
            );
        }
    }

    #[test]
    fn manifest_native_save_round_trips_escaping() {
        let source = r#"
[package]
name = "demo"
version = "1.0.0"
license = "MIT"

[native."fs"]
ts = ["node", "tools/fs-plugin.mjs"]
c = ["tool \"quoted\"", "back\\slash", "line\nbreak", "tab\targ", "café"]
rs = ["cargo", "run", "--", "--flag=hello world"]

[native."acme/fs"]
py = ["python", "tools/fs_plugin.py"]
"#;
        let manifest = Manifest::parse(source).unwrap();
        let directory =
            std::env::temp_dir().join(format!("lt-manifest-native-{}", temporary_name()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lt.toml");
        manifest.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[native.\"acme/fs\"]"), "{saved}");
        assert!(saved.contains("[native.\"fs\"]"), "{saved}");
        assert!(saved.contains(r#""line\nbreak""#), "{saved}");
        assert!(saved.contains(r#""tool \"quoted\"""#), "{saved}");
        let reloaded = Manifest::load(&path).unwrap();
        assert_eq!(reloaded.native, manifest.native);
        let root = NativePackageId::parse("fs").unwrap();
        let expected = native_argv(&[
            "tool \"quoted\"",
            "back\\slash",
            "line\nbreak",
            "tab\targ",
            "café",
        ]);
        assert_eq!(reloaded.provider(&root, "c"), Some(expected.as_slice()));
        let dep = NativePackageId::parse("acme/fs").unwrap();
        let expected = native_argv(&["python", "tools/fs_plugin.py"]);
        assert_eq!(reloaded.provider(&dep, "py"), Some(expected.as_slice()));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn manifests_without_native_are_unchanged() {
        let manifest = Manifest::parse(
            "[build]\nout = \"dist\"\n\n[dependencies]\nutil = { path = \"../util\" }\n",
        )
        .unwrap();
        assert!(manifest.native.is_empty());
        assert_eq!(
            manifest.provider(&NativePackageId::parse("util").unwrap(), "ts"),
            None
        );
        let directory =
            std::env::temp_dir().join(format!("lt-manifest-no-native-{}", temporary_name()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lt.toml");
        manifest.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("native"), "{saved}");
        let reloaded = Manifest::load(&path).unwrap();
        assert!(reloaded.native.is_empty());
        assert_eq!(reloaded.build.out.as_deref(), Some("dist"));
        assert!(reloaded.dependencies.contains_key("util"));
        assert!(Manifest::parse("[native]\n[dependencies]\n")
            .unwrap()
            .native
            .is_empty());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn manager_add_and_remove_preserve_native_providers() {
        let root =
            std::env::temp_dir().join(format!("lt-manifest-native-manager-{}", temporary_name()));
        let dep = root.join("dep");
        std::fs::create_dir_all(&dep).unwrap();
        std::fs::write(
            root.join("lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"tools/plugin.mjs\"]\n\n[dependencies]\n",
        )
        .unwrap();
        std::fs::write(
            dep.join("lt.toml"),
            "[dependencies]\n\n[native.\"dep\"]\nts = [\"node\", \"native/plugin.mjs\"]\n",
        )
        .unwrap();
        std::fs::write(
            dep.join("dep.lt"),
            "dep :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        )
        .unwrap();
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        assert!(manager.load_error.is_none(), "{:?}", manager.load_error);
        manager
            .add(
                "dep",
                DepSpec {
                    path: Some("dep".to_string()),
                    ..DepSpec::default()
                },
            )
            .unwrap();
        manager.save().unwrap();
        let id = NativePackageId::parse("fs").unwrap();
        let expected_root = native_argv(&["node", "tools/plugin.mjs"]);
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        assert_eq!(manifest.provider(&id, "ts"), Some(expected_root.as_slice()));
        let dep_id = NativePackageId::parse("dep/dep").unwrap();
        let expected_dep = native_argv(&["node", "native/plugin.mjs"]);
        assert_eq!(
            manifest.provider(&dep_id, "ts"),
            Some(expected_dep.as_slice())
        );
        let command = manifest.provider_command(&dep_id, "ts").unwrap();
        assert_eq!(command.cwd, NativeCwd::Dependency);
        assert!(command.managed);
        manager.remove("dep").unwrap();
        manager.save().unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        assert_eq!(manifest.provider(&id, "ts"), Some(expected_root.as_slice()));
        assert!(!manifest.native.contains_key(&dep_id));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn native_provider_commands_round_trip_and_validate_fields() {
        let manifest = Manifest::parse(
            r#"
[native."acme/fs"]
ts = { argv = ["node", "native/plugin.mjs"], cwd = "dependency", managed = true }
py = { argv = ["python", "native/plugin.py"], managed = true }
"#,
        )
        .unwrap();
        let dep = NativePackageId::parse("acme/fs").unwrap();
        let ts = manifest.provider_command(&dep, "ts").unwrap();
        assert_eq!(
            ts,
            &NativeProviderCommand {
                argv: native_argv(&["node", "native/plugin.mjs"]),
                cwd: NativeCwd::Dependency,
                managed: true,
            }
        );
        let py = manifest.provider_command(&dep, "py").unwrap();
        assert_eq!(py.cwd, NativeCwd::Root);
        assert!(py.managed);
        assert_eq!(
            manifest.provider(&dep, "py"),
            Some(native_argv(&["python", "native/plugin.py"]).as_slice())
        );
        let directory =
            std::env::temp_dir().join(format!("lt-native-command-{}", temporary_name()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lt.toml");
        manifest.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("cwd = \"dependency\""), "{saved}");
        assert!(saved.contains("managed = true"), "{saved}");
        let reloaded = Manifest::load(&path).unwrap();
        assert_eq!(reloaded.native, manifest.native);
        let _ = std::fs::remove_dir_all(&directory);

        let error =
            Manifest::parse("[native.\"fs\"]\nts = { argv = [\"node\"], cwd = \"dependency\" }\n")
                .unwrap_err();
        assert!(
            error.contains("dependency") && error.contains("root"),
            "{error}"
        );
        for (body, needle) in [
            ("ts = { argv = [\"node\"], shell = true }\n", "argv array"),
            (
                "ts = { argv = [\"node\"], cwd = \"elsewhere\" }\n",
                "`root` or `dependency`",
            ),
            ("ts = { argv = [\"node\"], managed = \"yes\" }\n", "boolean"),
            ("ts = { cwd = \"root\" }\n", "argv array"),
        ] {
            let text = format!("[native.\"fs\"]\n{body}");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(error.contains(needle), "{body:?}: {error}");
        }
    }

    #[test]
    fn manager_add_syncs_dependency_native_providers_and_preserves_manual() {
        let root = std::env::temp_dir().join(format!("lt-native-add-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[native.\"dep/fs\"]\nts = [\"manual\", \"native/manual.py\"]\n\n[dependencies]\n",
        );
        write_test_file(
            &root.join("dep/lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"native/plugin.mjs\"]\npy = [\"python\", \"native/plugin.py\"]\n",
        );
        write_test_file(
            &root.join("dep/src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        assert!(manager.load_error.is_none(), "{:?}", manager.load_error);
        manager
            .add(
                "dep",
                DepSpec {
                    path: Some("dep".to_string()),
                    ..DepSpec::default()
                },
            )
            .unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        let id = NativePackageId::parse("dep/fs").unwrap();
        let manual = manifest.provider_command(&id, "ts").unwrap();
        assert_eq!(manual.argv, native_argv(&["manual", "native/manual.py"]));
        assert_eq!(manual.cwd, NativeCwd::Root);
        assert!(!manual.managed);
        let py = manifest.provider_command(&id, "py").unwrap();
        assert_eq!(py.argv, native_argv(&["python", "native/plugin.py"]));
        assert_eq!(py.cwd, NativeCwd::Dependency);
        assert!(py.managed);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manager_add_rejects_invalid_dependency_native_declarations_without_writes() {
        for (tag, dep_manifest, dep_source, needle) in [
            (
                "missing",
                "[native.\"ghost\"]\nts = [\"node\"]\n",
                "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
                "does not name a native package",
            ),
            (
                "non-native",
                "[native.\"dep\"]\nts = [\"node\"]\n",
                "dep :: package {\n  value :: () -> I64 {\n    1\n  }\n\n  expose { value }\n}\n",
                "not declared `native`",
            ),
        ] {
            let root = std::env::temp_dir()
                .join(format!("lt-native-add-invalid-{tag}-{}", temporary_name()));
            let root_before = "[dependencies]\n";
            write_test_file(&root.join("lt.toml"), root_before);
            write_test_file(&root.join("dep/lt.toml"), dep_manifest);
            write_test_file(&root.join("dep/src/dep.lt"), dep_source);
            let mut manager = Manager::new(&root, Mode::Update);
            manager.cache_dir = root.join("cache");
            let error = manager
                .add(
                    "dep",
                    DepSpec {
                        path: Some("dep".to_string()),
                        ..DepSpec::default()
                    },
                )
                .unwrap_err();
            assert!(error.contains(needle), "{tag}: {error}");
            assert_eq!(
                std::fs::read_to_string(root.join("lt.toml")).unwrap(),
                root_before
            );
            assert!(!manager.manifest.dependencies.contains_key("dep"));
            assert!(!root.join("lt.lock").exists());
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn manager_update_key_syncs_only_targeted_dependency_providers() {
        let root = std::env::temp_dir().join(format!("lt-native-update-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[native.\"depa/fs\"]\nc = [\"manual-c\"]\n\n[dependencies]\n",
        );
        write_test_file(
            &root.join("depa/lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"native/v1.mjs\"]\ngo = [\"go\", \"run\", \".\"]\n",
        );
        write_test_file(
            &root.join("depa/src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        write_test_file(
            &root.join("depb/lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"native/b.mjs\"]\n",
        );
        write_test_file(
            &root.join("depb/src/fs.lt"),
            "fs :: native {\n  two :: () -> I64\n\n  expose { two }\n}\n",
        );
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        for key in ["depa", "depb"] {
            manager
                .add(
                    key,
                    DepSpec {
                        path: Some(key.to_string()),
                        ..DepSpec::default()
                    },
                )
                .unwrap();
        }
        write_test_file(
            &root.join("depa/lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"native/v2.mjs\"]\npy = [\"python\", \"native/v2.py\"]\n\n[native.\"net\"]\nts = [\"node\", \"native/net.mjs\"]\n",
        );
        write_test_file(
            &root.join("depa/src/net.lt"),
            "net :: native {\n  two :: () -> I64\n\n  expose { two }\n}\n",
        );
        manager.update_key("depa").unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        let fs = NativePackageId::parse("depa/fs").unwrap();
        let ts = manifest.provider_command(&fs, "ts").unwrap();
        assert_eq!(ts.argv, native_argv(&["node", "native/v2.mjs"]));
        assert_eq!(ts.cwd, NativeCwd::Dependency);
        assert!(ts.managed);
        assert!(manifest.provider(&fs, "go").is_none());
        assert_eq!(
            manifest.provider(&fs, "py"),
            Some(native_argv(&["python", "native/v2.py"]).as_slice())
        );
        let manual = manifest.provider_command(&fs, "c").unwrap();
        assert_eq!(manual.argv, native_argv(&["manual-c"]));
        assert!(!manual.managed);
        let net = NativePackageId::parse("depa/net").unwrap();
        assert_eq!(
            manifest.provider(&net, "ts"),
            Some(native_argv(&["node", "native/net.mjs"]).as_slice())
        );
        let depb = NativePackageId::parse("depb/fs").unwrap();
        let depb_ts = manifest.provider_command(&depb, "ts").unwrap();
        assert_eq!(depb_ts.argv, native_argv(&["node", "native/b.mjs"]));
        assert!(depb_ts.managed);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manager_update_all_syncs_all_effective_dependencies() {
        let root = std::env::temp_dir().join(format!("lt-native-update-all-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\ndepa = { path = \"depa\" }\n",
        );
        write_test_file(
            &root.join("app/lt.toml"),
            "[dependencies]\ndepb = { path = \"../depb\" }\n",
        );
        for key in ["depa", "depb"] {
            write_test_file(
                &root.join(format!("{key}/lt.toml")),
                "[native.\"fs\"]\nts = [\"node\", \"native/v1.mjs\"]\n",
            );
            write_test_file(
                &root.join(format!("{key}/src/fs.lt")),
                &format!("fs :: native {{\n  {key} :: () -> I64\n\n  expose {{ {key} }}\n}}\n"),
            );
        }
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        assert!(manager.load_error.is_none(), "{:?}", manager.load_error);
        manager.update_all().unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        for key in ["depa", "depb"] {
            let id = NativePackageId::parse(&format!("{key}/fs")).unwrap();
            assert_eq!(
                manifest.provider(&id, "ts"),
                Some(native_argv(&["node", "native/v1.mjs"]).as_slice()),
                "{key}"
            );
        }
        for key in ["depa", "depb"] {
            write_test_file(
                &root.join(format!("{key}/lt.toml")),
                "[native.\"fs\"]\nts = [\"node\", \"native/v2.mjs\"]\n",
            );
        }
        manager.update_all().unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        for key in ["depa", "depb"] {
            let id = NativePackageId::parse(&format!("{key}/fs")).unwrap();
            let command = manifest.provider_command(&id, "ts").unwrap();
            assert_eq!(command.argv, native_argv(&["node", "native/v2.mjs"]));
            assert_eq!(command.cwd, NativeCwd::Dependency);
            assert!(command.managed);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn workspace_member_add_and_remove_sync_workspace_root_native_providers() {
        let root = std::env::temp_dir().join(format!("lt-native-workspace-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[workspace]\nmembers = [\"app\"]\n\n[native.\"dep/manual\"]\nts = [\"manual\"]\n\n[native.\"local\"]\nts = [\"local\"]\n\n[dependencies]\n",
        );
        write_test_file(&root.join("app/lt.toml"), "[dependencies]\n");
        write_test_file(
            &root.join("dep/lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"native/plugin.mjs\"]\n",
        );
        write_test_file(
            &root.join("dep/src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        let app = root.join("app");
        let mut manager = Manager::new(&app, Mode::Update);
        assert_eq!(manager.root, root);
        manager.cache_dir = root.join("cache");
        manager
            .add(
                "dep",
                DepSpec {
                    path: Some("../dep".to_string()),
                    ..DepSpec::default()
                },
            )
            .unwrap();
        let app_manifest = Manifest::load(&app.join("lt.toml")).unwrap();
        assert!(app_manifest.dependencies.contains_key("dep"));
        let root_manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        let dep_fs = NativePackageId::parse("dep/fs").unwrap();
        let command = root_manifest.provider_command(&dep_fs, "ts").unwrap();
        assert_eq!(command.argv, native_argv(&["node", "native/plugin.mjs"]));
        assert_eq!(command.cwd, NativeCwd::Dependency);
        assert!(command.managed);
        assert!(root_manifest
            .native
            .contains_key(&NativePackageId::parse("dep/manual").unwrap()));
        assert!(root_manifest
            .native
            .contains_key(&NativePackageId::parse("local").unwrap()));
        manager.remove("dep").unwrap();
        let app_manifest = Manifest::load(&app.join("lt.toml")).unwrap();
        assert!(!app_manifest.dependencies.contains_key("dep"));
        let root_manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        assert!(!root_manifest
            .native
            .keys()
            .any(|id| id.dependency.as_deref() == Some("dep")));
        assert!(root_manifest
            .native
            .contains_key(&NativePackageId::parse("local").unwrap()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_clears_all_native_entries_for_dependency() {
        let root = std::env::temp_dir().join(format!("lt-native-remove-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[native.\"local\"]\nts = [\"local\"]\n\n[dependencies]\n",
        );
        write_test_file(
            &root.join("dep/lt.toml"),
            "[native.\"fs\"]\nts = [\"node\", \"native/plugin.mjs\"]\n",
        );
        write_test_file(
            &root.join("dep/src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        manager
            .add(
                "dep",
                DepSpec {
                    path: Some("dep".to_string()),
                    ..DepSpec::default()
                },
            )
            .unwrap();
        let manifest_path = root.join("lt.toml");
        let mut text = std::fs::read_to_string(&manifest_path).unwrap();
        text.push_str("\n[native.\"dep/manual\"]\nts = [\"manual\"]\n");
        std::fs::write(&manifest_path, text).unwrap();
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        manager.remove("dep").unwrap();
        let manifest = Manifest::load(&manifest_path).unwrap();
        assert!(!manifest
            .native
            .keys()
            .any(|id| id.dependency.as_deref() == Some("dep")));
        assert!(manifest
            .native
            .contains_key(&NativePackageId::parse("local").unwrap()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn publish_archive_includes_native_files_and_rejects_paths_outside_native() {
        let root = std::env::temp_dir().join(format!("lt-native-publish-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
        );
        write_test_file(
            &root.join("src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        write_test_file(&root.join("native/plugin.py"), "print('native')");
        write_test_file(&root.join("native/sub/data.txt"), "data");
        write_test_file(&root.join("native/.secret"), "secret");
        write_test_file(&root.join("native/.hidden/file.txt"), "hidden");
        write_test_file(&root.join("native/target/gen.txt"), "build output");
        write_test_file(&root.join("native/out/gen.txt"), "out");
        write_test_file(&root.join("native/node_modules/pkg/index.js"), "deps");
        write_test_file(
            &root.join("node_modules/pkg/other.lt"),
            "other :: package {\n}\n",
        );
        write_test_file(&root.join("tools/plugin.py"), "print('tools')");
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        let archive = build_publish_archive(&root, &manifest, "demo", "1.0.0").unwrap();
        let decoder = flate2::read::GzDecoder::new(&archive[..]);
        let mut archive_reader = tar::Archive::new(decoder);
        let mut entries: Vec<String> = archive_reader
            .entries()
            .unwrap()
            .map(|entry| {
                entry
                    .unwrap()
                    .path()
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        entries.sort();
        assert!(
            entries.contains(&"native/plugin.py".to_string()),
            "{entries:?}"
        );
        assert!(
            entries.contains(&"native/sub/data.txt".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"tools/plugin.py".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"native/.secret".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"native/.hidden/file.txt".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"native/target/gen.txt".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"native/out/gen.txt".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"native/node_modules/pkg/index.js".to_string()),
            "{entries:?}"
        );
        assert!(
            !entries.contains(&"node_modules/pkg/other.lt".to_string()),
            "{entries:?}"
        );

        let bad_root =
            std::env::temp_dir().join(format!("lt-native-publish-bad-{}", temporary_name()));
        write_test_file(
            &bad_root.join("lt.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[native.\"fs\"]\nts = [\"python3\", \"tools/plugin.py\"]\n",
        );
        write_test_file(
            &bad_root.join("src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        write_test_file(&bad_root.join("tools/plugin.py"), "print('tools')");
        let mut manager = Manager::new(&bad_root, Mode::Update);
        manager.cache_dir = bad_root.join("cache");
        let error = manager.publish(None, None, false).unwrap_err();
        assert!(error.contains("native/"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&bad_root);
    }

    #[test]
    fn dependency_declarations_ignore_dependency_prefixed_keys() {
        let root =
            std::env::temp_dir().join(format!("lt-native-dep-prefixed-{}", temporary_name()));
        let manifest_path = root.join("lt.toml");
        write_test_file(
            &manifest_path,
            "[native.\"fs\"]\nts = [\"node\", \"native/local.mjs\"]\n\n[native.\"ghost/fs\"]\nts = [\"node\", \"native/plugin.mjs\"]\n",
        );
        write_test_file(
            &root.join("src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        let providers = Manifest::load_dependency_native_providers(&manifest_path).unwrap();
        assert!(providers.contains_key(&NativePackageId::parse("fs").unwrap()));
        assert!(!providers.contains_key(&NativePackageId::parse("ghost/fs").unwrap()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn update_all_removes_managed_entries_for_removed_dependency() {
        let root =
            std::env::temp_dir().join(format!("lt-native-update-all-stale-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[native.\"dep/fs\"]\nts = { argv = [\"node\", \"native/v1.mjs\"], cwd = \"dependency\", managed = true }\n\n[native.\"dep/manual\"]\nts = [\"manual\"]\n\n[dependencies]\n",
        );
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        manager.update_all().unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        assert!(!manifest
            .native
            .contains_key(&NativePackageId::parse("dep/fs").unwrap()));
        assert!(manifest
            .native
            .contains_key(&NativePackageId::parse("dep/manual").unwrap()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn publish_rejects_symlink_provider_assets() {
        let root =
            std::env::temp_dir().join(format!("lt-native-publish-symlink-{}", temporary_name()));
        write_test_file(
            &root.join("lt.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[native.\"fs\"]\nts = [\"python3\", \"native/plugin.py\"]\n",
        );
        write_test_file(
            &root.join("src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        write_test_file(&root.join("tools/real.py"), "print('outside')");
        std::fs::create_dir_all(root.join("native")).unwrap();
        std::os::unix::fs::symlink("../tools/real.py", root.join("native/plugin.py")).unwrap();
        let manifest_path = root.join("lt.toml");
        let manifest = Manifest::load(&manifest_path).unwrap();
        let error =
            validate_publish_native_providers(&root, &manifest_path, &manifest).unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hash_files_includes_native_assets_without_hidden_or_other_files() {
        let root = std::env::temp_dir().join(format!("lt-native-hash-{}", temporary_name()));
        write_test_file(&root.join("lt.toml"), "[dependencies]\n");
        write_test_file(
            &root.join("src/fs.lt"),
            "fs :: native {\n  one :: () -> I64\n\n  expose { one }\n}\n",
        );
        write_test_file(&root.join("native/plugin.py"), "print('native')");
        write_test_file(&root.join("native/sub/data.txt"), "data");
        write_test_file(&root.join("native/.hidden"), "hidden");
        write_test_file(&root.join("native/.hidden_dir/file.txt"), "hidden");
        write_test_file(&root.join("native/target/gen.txt"), "build");
        write_test_file(&root.join("native/sub/out/gen.txt"), "out");
        write_test_file(&root.join("native/node_modules/pkg/index.js"), "deps");
        write_test_file(&root.join("tools/notes.txt"), "notes");
        let files = hash_files(&root).unwrap();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert!(paths.contains(&"native/plugin.py"), "{paths:?}");
        assert!(paths.contains(&"native/sub/data.txt"), "{paths:?}");
        assert!(paths.contains(&"src/fs.lt"), "{paths:?}");
        assert!(!paths.contains(&"native/.hidden"), "{paths:?}");
        assert!(!paths.contains(&"native/.hidden_dir/file.txt"), "{paths:?}");
        assert!(!paths.contains(&"native/target/gen.txt"), "{paths:?}");
        assert!(!paths.contains(&"native/sub/out/gen.txt"), "{paths:?}");
        assert!(
            !paths.contains(&"native/node_modules/pkg/index.js"),
            "{paths:?}"
        );
        assert!(!paths.contains(&"tools/notes.txt"), "{paths:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn build_out_must_stay_inside_the_project() {
        assert!(Manifest::parse("[build]\nout = \"../elsewhere\"\n").is_err());
        let absolute = std::env::temp_dir()
            .join("lt-out")
            .to_string_lossy()
            .replace('\\', "/");
        assert!(Manifest::parse(&format!("[build]\nout = \"{absolute}\"\n")).is_err());
        assert!(Manifest::parse("[build]\nout = \"\"\n").is_err());
    }

    #[test]
    fn package_metadata_is_all_or_nothing() {
        let manifest = Manifest::parse(
            "[package]\nname = \"money\"\nversion = \"1.2.0\"\nlicense = \"MIT\"\n",
        )
        .unwrap();
        let package = manifest.package.unwrap();
        assert_eq!(package.name, "money");
        assert!(Manifest::parse("[package]\nname = \"money\"\nversion = \"1.2.0\"\n").is_err());
        assert!(Manifest::parse(
            "[package]\nname = \"Money\"\nversion = \"1.2.0\"\nlicense = \"MIT\"\n"
        )
        .is_err());
        assert!(Manifest::parse(
            "[package]\nname = \"money\"\nversion = \"v1.2\"\nlicense = \"MIT\"\n"
        )
        .is_err());
        assert!(Manifest::parse(
            "[package]\nname = \"money\"\nversion = \"1.2.0\"\nlicense = \"  \"\n"
        )
        .is_err());
    }

    #[test]
    fn https_and_ssh_share_one_source_identity() {
        let (https, https_clone) = canonical_git_source("https://github.com/acme/lib.git").unwrap();
        let (ssh, ssh_clone) = canonical_git_source("git@github.com:acme/lib").unwrap();
        assert_eq!(https, "git+github.com/acme/lib");
        assert_eq!(ssh, https);
        assert_eq!(https_clone, "https://github.com/acme/lib.git");
        assert_eq!(ssh_clone, "ssh://git@github.com/acme/lib");
    }

    #[test]
    fn credentials_never_reach_the_source_or_clone_url() {
        let (https, https_clone) =
            canonical_git_source("https://user:secret@example.test/a.git").unwrap();
        assert_eq!(
            https,
            canonical_git_source("https://example.test/a").unwrap().0
        );
        assert_eq!(https_clone, "https://example.test/a.git");
        assert!(!https_clone.contains("secret"));
        assert!(!https.contains("user"));

        let (ssh, ssh_clone) = canonical_git_source("ssh://alice:secret@example.test/a").unwrap();
        assert_eq!(ssh, "git+example.test/a");
        assert_eq!(ssh_clone, "ssh://alice@example.test/a");
    }

    #[test]
    fn finishing_a_raced_move_accepts_an_existing_target() {
        let directory = std::env::temp_dir().join(temporary_name());
        let temporary = directory.join("temporary");
        let target = directory.join("target");
        std::fs::create_dir_all(&temporary).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(temporary.join("loser"), "loser").unwrap();
        std::fs::write(target.join("winner"), "winner").unwrap();

        finish_move(&temporary, &target).unwrap();
        assert!(!temporary.exists());
        assert!(target.join("winner").is_file());
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn dependency_roots_are_normalized() {
        assert_eq!(normalize_subdir("."), ".");
        assert_eq!(normalize_subdir("./ui/"), "ui");
        assert_eq!(normalize_subdir("ui"), "ui");
    }

    #[test]
    fn wildcard_git_requirement_rejects_a_versionless_commit_pin() {
        let parsed = vec![VersionReq::parse("*").unwrap()];
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert!(!constraint_matches_git(&parsed, Some(commit), None).unwrap());
        assert!(!git_requirement_matches("*", commit, None).unwrap());
    }

    #[test]
    fn manifest_save_escapes_control_characters() {
        let manifest = Manifest::parse(
            r#"[package]
name = "demo"
version = "1.0.0"
license = "MIT \u0007\r\n x"

[build]
out = "dist\u000b\r/x"
"#,
        )
        .unwrap();
        let directory =
            std::env::temp_dir().join(format!("lt-manifest-escape-{}", temporary_name()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lt.toml");
        manifest.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        for ch in ['\r', '\u{0007}', '\u{000b}'] {
            assert!(!saved.contains(ch), "raw control char {ch:?} in {saved:?}");
        }
        let reloaded = Manifest::load(&path).unwrap();
        assert_eq!(
            reloaded.package.as_ref().unwrap().license,
            manifest.package.as_ref().unwrap().license
        );
        assert_eq!(reloaded.build.out, manifest.build.out);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn git_errors_and_lock_clone_urls_redact_or_reject_credentials() {
        let redacted =
            redact_urls("fatal: unable to access 'https://user:secret@example.test/a.git/'");
        assert!(!redacted.contains("secret"), "{redacted}");
        assert!(!redacted.contains("user:"), "{redacted}");
        assert!(
            redacted.contains("https://***@example.test/a.git/"),
            "{redacted}"
        );

        let package = LockPackage {
            id: "git+example.test/a#0123456789abcdef0123456789abcdef01234567".to_string(),
            source: "git+example.test/a".to_string(),
            kind: "git".to_string(),
            url: Some("https://user:secret@example.test/a".to_string()),
            registry: None,
            version: None,
            commit: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
            checksum: None,
            root: ".".to_string(),
            yanked: false,
            attestation: None,
            log_checkpoint: None,
            files: Vec::new(),
            dependencies: Vec::new(),
        };
        let error = package_clone_url(&package).unwrap_err();
        assert!(!error.contains("secret"), "{error}");
        assert!(!error.contains("user:"), "{error}");
        let encoded = LockPackage {
            url: Some("ssh://alice%3Asecret@example.test/a".to_string()),
            ..package.clone()
        };
        let error = package_clone_url(&encoded).unwrap_err();
        assert!(!error.contains("secret"), "{error}");
        assert!(!error.contains("alice"), "{error}");
        assert!(registry_entry_for_index("http://example.test/index").is_err());

        let directory = std::env::temp_dir().join(format!("lt-git-redact-{}", temporary_name()));
        std::fs::create_dir_all(&directory).unwrap();
        let error = run_git(
            &directory,
            &["ls-remote", "https://user:secret@127.0.0.1:1/repo"],
        )
        .unwrap_err();
        assert!(!error.contains("secret"), "{error}");
        assert!(!error.contains("user:"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn plain_http_is_only_allowed_on_loopback() {
        assert!(canonical_git_source("http://localhost/repo").is_ok());
        assert!(canonical_git_source("http://127.0.0.1:8080/repo").is_ok());
        assert!(canonical_git_source("http://localhost.evil/repo").is_err());
        assert!(canonical_git_source("http://evil/?x=localhost").is_err());
        assert!(canonical_git_source("http://127.0.0.1.evil/repo").is_err());
        assert!(canonical_git_source("git://127.0.0.1/repo").is_err());
        assert!(canonical_git_source("alice@example.test:repo").is_err());
        assert!(canonical_git_source("file:///tmp/repo").is_ok());
    }
    #[test]
    fn manifest_scripts_parse_array_and_table_forms() {
        let manifest = Manifest::parse(
            r#"
[scripts]
check = ["lt", "check", "src"]
fmt = { argv = ["lt", "fmt", "src"], description = "format sources" }
ci = { argv = ["sh", "-c", "lt fmt --check src && lt check src"], cwd = "tools", description = "fmt + check" }
"#,
        )
        .unwrap();
        assert_eq!(manifest.scripts.len(), 3);
        assert_eq!(
            manifest.scripts.get("check"),
            Some(&Script {
                argv: native_argv(&["lt", "check", "src"]),
                cwd: None,
                description: None,
            })
        );
        assert_eq!(
            manifest.scripts.get("fmt"),
            Some(&Script {
                argv: native_argv(&["lt", "fmt", "src"]),
                cwd: None,
                description: Some("format sources".to_string()),
            })
        );
        assert_eq!(
            manifest.scripts.get("ci"),
            Some(&Script {
                argv: native_argv(&["sh", "-c", "lt fmt --check src && lt check src"]),
                cwd: Some("tools".to_string()),
                description: Some("fmt + check".to_string()),
            })
        );
    }

    #[test]
    fn manifest_scripts_reject_invalid_names() {
        for name in [
            "",
            "Upper",
            "bad.name",
            "-dash",
            "1start",
            "has space",
            "a/b",
            "a.b",
        ] {
            let text = format!("[scripts]\n\"{name}\" = [\"tool\"]\n");
            let error = Manifest::parse(&text).unwrap_err();
            assert!(error.contains("script name"), "{name:?}: {error}");
            assert!(error.contains("[scripts]"), "{name:?}: {error}");
        }
        for name in [
            "a",
            "build2",
            "build_release",
            "build:release",
            "build-release",
        ] {
            let text = format!("[scripts]\n\"{name}\" = [\"tool\"]\n");
            let manifest = Manifest::parse(&text).unwrap();
            assert!(manifest.scripts.contains_key(name), "{name}");
        }
    }

    #[test]
    fn manifest_scripts_reject_invalid_values_naming_script_and_field() {
        for (body, needles) in [
            ("check = \"lt check\"\n", vec!["check", "bare string"]),
            ("check = 1\n", vec!["check", "argv array"]),
            ("check = true\n", vec!["check", "argv array"]),
            ("check = []\n", vec!["check", "must not be empty"]),
            ("check = [\"ok\", 2]\n", vec!["check", "argv[1]", "string"]),
            (
                "check = [\"ok\", [\"x\"]]\n",
                vec!["check", "argv[1]", "string"],
            ),
            ("check = [\"ok\", \"\"]\n", vec!["check", "argv[1]"]),
            ("check = [\"\"]\n", vec!["check", "argv[0]"]),
            (
                "check = { argv = \"lt check\" }\n",
                vec!["check", "argv", "bare string"],
            ),
            (
                "check = { argv = [] }\n",
                vec!["check", "argv", "must not be empty"],
            ),
            (
                "check = { argv = [1] }\n",
                vec!["check", "argv[0]", "string"],
            ),
            ("check = { cwd = \"src\" }\n", vec!["check", "argv"]),
            (
                "check = { argv = [\"tool\"], shell = true }\n",
                vec!["check", "unknown field", "shell"],
            ),
            (
                "check = { argv = [\"tool\"], cwd = \"\" }\n",
                vec!["check", "cwd", "empty"],
            ),
            (
                "check = { argv = [\"tool\"], cwd = \"/abs\" }\n",
                vec!["check", "cwd", "relative"],
            ),
            (
                "check = { argv = [\"tool\"], cwd = \"\\\\abs\" }\n",
                vec!["check", "cwd", "relative"],
            ),
            (
                "check = { argv = [\"tool\"], cwd = \"C:/abs\" }\n",
                vec!["check", "cwd", "relative"],
            ),
            (
                "check = { argv = [\"tool\"], cwd = \"../outside\" }\n",
                vec!["check", "cwd", "relative"],
            ),
            (
                "check = { argv = [\"tool\"], cwd = 1 }\n",
                vec!["check", "cwd", "string"],
            ),
            (
                "check = { argv = [\"tool\"], description = 1 }\n",
                vec!["check", "description", "string"],
            ),
        ] {
            let text = format!("[scripts]\n{body}");
            let error = Manifest::parse(&text).unwrap_err();
            for needle in needles {
                assert!(
                    error.contains(needle),
                    "{body:?} missing {needle:?}: {error}"
                );
            }
        }
        for body in ["scripts = \"check\"\n", "scripts = []\n"] {
            let error = Manifest::parse(body).unwrap_err();
            assert!(
                error.contains("[scripts]") && error.contains("table"),
                "{body:?}: {error}"
            );
        }
    }

    #[test]
    fn manifest_scripts_save_round_trips_escaping_and_colon_names() {
        let manifest = Manifest::parse(
            r#"
[scripts]
"check:all" = ["tool", "with space", "quote\"", "line\nbreak", "café"]
ci = { argv = ["sh", "-c", "true"], cwd = "tools/sub", description = "desc \"quoted\"" }
"#,
        )
        .unwrap();
        let directory =
            std::env::temp_dir().join(format!("lt-manifest-scripts-{}", temporary_name()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lt.toml");
        manifest.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("[scripts]"), "{saved}");
        assert!(saved.contains("\"check:all\""), "{saved}");
        assert!(saved.contains(r#""line\nbreak""#), "{saved}");
        let reloaded = Manifest::load(&path).unwrap();
        assert_eq!(reloaded.scripts, manifest.scripts);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn manager_add_remove_and_update_preserve_scripts() {
        let root = std::env::temp_dir().join(format!("lt-scripts-manager-{}", temporary_name()));
        let dep = root.join("dep");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(dep.join("src")).unwrap();
        let root_manifest = r#"
[scripts]
check = ["tool", "check"]
ci = { argv = ["sh", "-c", "true"], cwd = "src", description = "ci" }

[dependencies]
"#;
        std::fs::write(root.join("lt.toml"), root_manifest).unwrap();
        std::fs::write(
            root.join("src/app.lt"),
            "app :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
        )
        .unwrap();
        std::fs::write(dep.join("lt.toml"), "[dependencies]\n").unwrap();
        std::fs::write(
            dep.join("src/dep.lt"),
            "dep :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
        )
        .unwrap();
        let before = Manifest::parse(
            r#"
[scripts]
check = ["tool", "check"]
ci = { argv = ["sh", "-c", "true"], cwd = "src", description = "ci" }
"#,
        )
        .unwrap()
        .scripts;
        let mut manager = Manager::new(&root, Mode::Update);
        manager.cache_dir = root.join("cache");
        assert!(manager.load_error.is_none(), "{:?}", manager.load_error);
        manager
            .add(
                "dep",
                DepSpec {
                    path: Some("dep".to_string()),
                    ..DepSpec::default()
                },
            )
            .unwrap();
        manager.save().unwrap();
        assert_eq!(
            Manifest::load(&root.join("lt.toml")).unwrap().scripts,
            before
        );
        manager.update_key("dep").unwrap();
        manager.save().unwrap();
        assert_eq!(
            Manifest::load(&root.join("lt.toml")).unwrap().scripts,
            before
        );
        manager.remove("dep").unwrap();
        manager.save().unwrap();
        assert_eq!(
            Manifest::load(&root.join("lt.toml")).unwrap().scripts,
            before
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn publish_archive_keeps_scripts_in_lt_toml() {
        use std::io::Read;
        let root = std::env::temp_dir().join(format!("lt-scripts-publish-{}", temporary_name()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        let manifest_text = r#"
[package]
name = "demo"
version = "1.2.0"
license = "MIT"

[scripts]
check = ["lt", "check", "src"]
"#;
        std::fs::write(root.join("lt.toml"), manifest_text).unwrap();
        std::fs::write(
            root.join("src/demo.lt"),
            "demo :: package {\n  id :: (x: I64) -> I64 { x }\n\n  expose { id }\n}\n",
        )
        .unwrap();
        let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
        let archive = build_publish_archive(&root, &manifest, "demo", "1.2.0").unwrap();
        let decoder = flate2::read::GzDecoder::new(archive.as_slice());
        let mut tar = tar::Archive::new(decoder);
        let mut found = None;
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            if entry.path().unwrap().to_string_lossy() == "lt.toml" {
                let mut bytes = String::new();
                entry.read_to_string(&mut bytes).unwrap();
                found = Some(bytes);
            }
        }
        assert_eq!(found.as_deref(), Some(manifest_text));
        let _ = std::fs::remove_dir_all(&root);
    }
}
