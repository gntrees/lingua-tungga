//! `lt` — Lingua Tungga command line interface.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{exit, ExitStatus, Stdio};

mod call;
mod lsp;
mod native;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use lt_hir::types::substitute;
use lt_hir::{
    check_entries_with_dependencies, check_entries_with_dependency_entries, normalize,
    DependencyEntry, FsLoader, ResolvedDependency, TextType, Ty,
};
use lt_ir::IrProgram;
use lt_pkg::{
    find_workspace_root, resolve_profile_selection, ConfigContext, Manager, Manifest, Mode,
    NativeCwd, NativePackageId,
};
use lt_syntax::span::line_col_at;
use lt_syntax::{format_file_with_comments, parse, tokenize_full, Diagnostic};

use native::{
    fresh_staging_dir, run_provider, validate_result_json, Contract, ContractBinding,
    ContractFunction, ContractImport, ContractImportItem, ContractPackage, ContractParam,
    ContractSkeletonFile, ContractType, ContractTypeRef, Severity, SpanInfo,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    exit(run(&args));
}

fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        None => {
            usage();
            2
        }
        Some("help") | Some("--help") | Some("-h") => {
            usage();
            0
        }
        Some("init") => cmd_init(&args[1..]),
        Some("check") => cmd_check(&args[1..]),
        Some("run") => cmd_run(&args[1..]),
        Some("call") => call::run(&args[1..]),
        Some("fmt") => cmd_fmt(&args[1..]),
        Some("ast") => cmd_ast(&args[1..]),
        Some("build") => cmd_build(&args[1..]),
        Some("api") => cmd_api(&args[1..]),
        Some("test") => cmd_test(&args[1..]),
        Some("verify") => cmd_verify(&args[1..]),
        Some("ir") => cmd_ir(&args[1..]),
        Some("update") => cmd_update(&args[1..]),
        Some("vendor") => cmd_vendor(&args[1..]),
        Some("add") => cmd_add(&args[1..]),
        Some("remove") => cmd_remove(&args[1..]),
        Some("publish") => cmd_publish(&args[1..]),
        Some("yank") => cmd_yank(&args[1..]),
        Some("migrate") => cmd_migrate(&args[1..]),
        Some("playground") => cmd_playground(&args[1..]),
        Some("lsp") => {
            let (profiles, config_vars, rest) = match extract_profile_flags(&args[1..], false) {
                Ok(parsed) => parsed,
                Err(error) => {
                    eprintln!("lt: {error}");
                    return 2;
                }
            };
            if let Some(arg) = rest.first() {
                eprintln!("lt: `lsp` does not take arguments: `{arg}`");
                return 2;
            }
            lsp::run(profiles, config_vars)
        }
        Some(other) => {
            eprintln!("lt: unknown command `{other}`");
            usage();
            2
        }
    }
}

fn usage() {
    eprintln!(
        "lt — Lingua Tungga toolchain

usage:
  lt init [dir] [--name <pkg>] [--force]  create a package (cwd by default)
  lt check [--offline] <path>...  resolve imports and type check
  lt run [--list]           list scripts from the nearest lt.toml
  lt run <script> [-- <arg>...]
                            run one script (argv-only, no shell)
  lt call <selector> [--args <json|@file|->] [--arg name=<json>]...
          [--json] [--fuel N] [--entry <file>]... [--offline]
          [--target ts|py|go|c|rs] [--keep]
                            invoke a function or binding (interpreter by default;
                            --target runs the host backend)
  lt call --list [package]  list callable packages, functions, and bindings
  lt fmt [--check] <path>   format files in place (or check formatting)
  lt ast <path>             parse and dump the AST (debugging)
  lt build -t ts|py|go|c|rs [--offline] [--no-ownership] <entry>
                            compile to a package (default out/<target>)
  lt api [--offline] [--target ts|py|go|c|rs] <entry>  print the `api` manifest as JSON
  lt test -t ts|py|go|c|rs [--offline] [--no-ownership] <entry>...
                            emit + run the conformance suite
                            (--usage also emits the calling examples)
  lt verify [--level contracts|model|smt|all] [--json] <file.lt>...
                            verify contracts, models, refinements (see docs)
  lt ir <entry>             lower to IR and dump it (debugging)
  lt add <key> --git <url> --version <req> [--root <dir>]
  lt add <key> --path <dir> [--root <dir>]
  lt add <key> --registry <name> --version <req>
  lt remove <key>           remove a dependency from lt.toml + lt.lock
  lt publish [--registry <name>] [--attestation <file>] [--oidc]
                            package and publish the current project
  lt yank <pkg>@<version> [--registry <name>]
                            yank a published version from its registry
  lt update <key>|--all     re-resolve dependencies and rewrite lt.lock
  lt vendor [--offline]     copy locked sources into vendor/
  lt migrate [--write] [--split]  migrate v3 imports to current import syntax
  lt lsp                    LSP server over stdio (diagnostics, hover, definition)
  lt playground             write the playground corpus JSON (out/corpus.json)

paths may be files or directories (searched recursively for *.lt)"
    );
}

fn collect_paths(inputs: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for input in inputs {
        let path = PathBuf::from(input);
        if path.is_dir() {
            walk(&path, &mut out).map_err(|error| format!("{}: {error}", path.display()))?;
        } else if path.is_file() {
            out.push(path);
        } else {
            return Err(format!("{}: no such file or directory", path.display()));
        }
    }
    Ok(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        entries.push(path);
    }
    entries.sort();
    for path in entries {
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            walk(&path, out)?;
        } else if metadata.is_file()
            && path.extension().is_some_and(|ext| ext == OsStr::new("lt"))
            && !lt_hir::is_config_lt_path(&path)
        {
            out.push(path);
        }
    }
    Ok(())
}

fn report(path: &Path, src: &str, diagnostics: &[Diagnostic]) {
    let name = path.display().to_string();
    for diagnostic in diagnostics {
        eprintln!("{}", diagnostic.render(&name, src));
    }
}

fn read_source(path: &Path) -> Result<String, i32> {
    std::fs::read_to_string(path).map_err(|error| {
        eprintln!("lt: {}: {error}", path.display());
        1
    })
}

fn env_profile() -> Option<String> {
    std::env::var("LT_PROFILE").ok()
}

fn parse_config_var(raw: &str) -> Result<(String, String), String> {
    let Some((key, value)) = raw.split_once('=') else {
        return Err(format!("`--config-var` expects key=value, found `{raw}`"));
    };
    if key.is_empty() {
        return Err(format!(
            "`--config-var` expects a non-empty key before `=`, found `{raw}`"
        ));
    }
    Ok((key.to_string(), value.to_string()))
}

type ProfileFlags = (Vec<String>, BTreeMap<String, String>, Vec<String>);

fn extract_profile_flags(
    args: &[String],
    stop_at_double_dash: bool,
) -> Result<ProfileFlags, String> {
    let mut profiles = Vec::new();
    let mut config_vars = BTreeMap::new();
    let mut rest = Vec::new();
    let mut index = 0;
    let mut after_double_dash = false;
    while index < args.len() {
        let arg = &args[index];
        if after_double_dash {
            rest.push(arg.clone());
            index += 1;
            continue;
        }
        if stop_at_double_dash && arg == "--" {
            after_double_dash = true;
            rest.push(arg.clone());
            index += 1;
            continue;
        }
        if arg == "--profile" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("`--profile` needs a project profile name".to_string());
            };
            profiles.push(value.clone());
            index += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--profile=") {
            if value.is_empty() {
                return Err("`--profile` needs a project profile name".to_string());
            }
            profiles.push(value.to_string());
            index += 1;
            continue;
        }
        if arg == "--config-var" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("`--config-var` expects key=value".to_string());
            };
            let (key, value) = parse_config_var(value)?;
            config_vars.insert(key, value);
            index += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--config-var=") {
            let (key, value) = parse_config_var(value)?;
            config_vars.insert(key, value);
            index += 1;
            continue;
        }
        rest.push(arg.clone());
        index += 1;
    }
    Ok((profiles, config_vars, rest))
}

fn new_profile_manager(
    root: &Path,
    mode: Mode,
    profiles: &[String],
    command: &str,
    config_vars: &BTreeMap<String, String>,
) -> Manager {
    let env = env_profile();
    Manager::new_with_profile_config(root, mode, profiles, env.as_deref(), command, config_vars)
}

fn new_explicit_profile_manager(
    root: &Path,
    mode: Mode,
    profiles: &[String],
    command: &str,
    config_vars: &BTreeMap<String, String>,
) -> Manager {
    Manager::new_with_profiles_and_config(root, mode, profiles, command, config_vars)
}

fn cmd_verify(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let root = cwd_project_root();
    let mut manager = new_profile_manager(&root, Mode::Locked, &profiles, "verify", &config_vars);
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    let boundary = manager.manifest.api.boundary;
    let default_target = manager.manifest.build.target.clone();
    lt_verify::cli::run_with_context(&args, &mut manager, boundary, default_target.as_deref())
}

fn cmd_check(inputs: &[String]) -> i32 {
    let (profiles, config_vars, inputs) = match extract_profile_flags(inputs, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut offline = false;
    let mut all_profiles = false;
    let mut filtered: Vec<String> = Vec::new();
    for input in &inputs {
        if input == "--offline" {
            offline = true;
        } else if input == "--all-profiles" {
            all_profiles = true;
        } else if input.starts_with('-') {
            eprintln!("lt: unknown flag `{input}`");
            return 2;
        } else {
            filtered.push(input.clone());
        }
    }
    let paths = match collect_paths(&filtered) {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    if paths.is_empty() {
        eprintln!("lt: no .lt files found");
        return 2;
    }
    let paths = resolve_entries(&paths);

    let root = project_root(&paths);
    let mut manager = new_profile_manager(&root, Mode::Locked, &profiles, "check", &config_vars);
    manager.offline = offline;
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    if let Err(error) = manager.validate_all_profiles() {
        eprintln!("lt: {error}");
        return 1;
    }

    if all_profiles {
        let mut selections: Vec<Vec<String>> = vec![Vec::new()];
        for name in manager.workspace_profile_names() {
            selections.push(vec![name]);
        }
        for selected in selections {
            let mut manager =
                new_explicit_profile_manager(&root, Mode::Locked, &selected, "check", &config_vars);
            manager.offline = offline;
            if let Some(error) = &manager.load_error {
                eprintln!("lt: {error}");
                return 1;
            }
            let mut loader = FsLoader;
            let out = check_entries_with_dependencies(&paths, &mut loader, &mut manager);
            print_manager_warnings(&manager);
            if !out.diagnostics.is_empty() {
                print_file_diagnostics(&out);
                return 1;
            }
            if let Err(error) = validate_native_manifest(&out.program, &mut manager) {
                eprintln!("lt: {error}");
                return 1;
            }
        }
        for path in &paths {
            println!("ok  {}", display_path(path));
        }
        return 0;
    }

    let mut loader = FsLoader;
    let out = check_entries_with_dependencies(&paths, &mut loader, &mut manager);
    print_manager_warnings(&manager);

    if out.diagnostics.is_empty() {
        if let Err(error) = validate_native_manifest(&out.program, &mut manager) {
            eprintln!("lt: {error}");
            return 1;
        }
        for path in &paths {
            println!("ok  {}", display_path(path));
        }
        return 0;
    }

    print_file_diagnostics(&out);
    1
}

fn cmd_run(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, true) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let args = &args[..];
    if args.is_empty() || (args.len() == 1 && args[0] == "--list") {
        let (_, manifest, _) = match resolve_run_manifest(&profiles, "run", &config_vars) {
            Ok(resolved) => resolved,
            Err((code, error)) => {
                eprintln!("lt: {error}");
                return code;
            }
        };
        print_scripts(&manifest);
        return 0;
    }
    if args[0] == "--list" {
        eprintln!("lt: `--list` does not take arguments");
        return 2;
    }
    if args[0].starts_with('-') {
        eprintln!("lt: unknown flag `{}`", args[0]);
        return 2;
    }
    let script_name = &args[0];
    let mut extra_args: Vec<String> = Vec::new();
    if args.len() > 1 {
        if args[1] == "--" {
            extra_args.extend_from_slice(&args[2..]);
        } else if args[1].starts_with('-') {
            eprintln!("lt: unknown flag `{}`", args[1]);
            return 2;
        } else {
            eprintln!(
                "lt: unexpected argument `{}`; pass script arguments after `--`",
                args[1]
            );
            return 2;
        }
    }
    let (manifest_dir, manifest, selected_profiles) =
        match resolve_run_manifest(&profiles, "run", &config_vars) {
            Ok(resolved) => resolved,
            Err((code, error)) => {
                eprintln!("lt: {error}");
                return code;
            }
        };
    let Some(script) = manifest.scripts.get(script_name) else {
        eprintln!("lt: unknown script `{script_name}`");
        let names: Vec<&str> = manifest.scripts.keys().map(String::as_str).collect();
        if names.is_empty() {
            eprintln!("lt: available scripts: (none)");
        } else {
            eprintln!("lt: available scripts: {}", names.join(", "));
        }
        return 2;
    };
    let child_cwd = match &script.cwd {
        Some(cwd) => manifest_dir.join(cwd),
        None => manifest_dir.clone(),
    };
    let mut command = std::process::Command::new(&script.argv[0]);
    command.args(&script.argv[1..]);
    command.args(&extra_args);
    command.current_dir(&child_cwd);
    command.env("LT_ROOT", &manifest_dir);
    if selected_profiles.is_empty() {
        command.env_remove("LT_PROFILE");
    } else {
        command.env("LT_PROFILE", selected_profiles.join(","));
    }
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("lt: cannot run script `{script_name}`: {error}");
            return 1;
        }
    };
    match child.wait() {
        Ok(status) => exit_status_code(status),
        Err(error) => {
            eprintln!("lt: cannot wait for script `{script_name}`: {error}");
            1
        }
    }
}

fn validate_workspace_default_profile(
    known: &BTreeSet<String>,
    default_profile: Option<&str>,
) -> Result<(), String> {
    if let Some(default) = default_profile {
        if !known.contains(default) {
            return Err(format!(
                "`profile.default` names unknown project profile `{default}`"
            ));
        }
    }
    Ok(())
}

fn workspace_profile_names(
    root_dir: &Path,
    root_manifest: &Manifest,
    local_dir: &Path,
    local_manifest: &Manifest,
) -> Result<BTreeSet<String>, String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for name in root_manifest.profile_names() {
        names.insert(name.to_string());
    }
    let local_dir = normalize(local_dir.to_path_buf());
    if let Some(workspace) = &root_manifest.workspace {
        for member in &workspace.members {
            let member_dir = normalize(if root_dir == Path::new(".") {
                PathBuf::from(member)
            } else {
                root_dir.join(member)
            });
            let manifest = if member_dir == local_dir {
                local_manifest.clone()
            } else {
                Manifest::load(&member_dir.join("lt.toml"))?
            };
            if let Some(default) = manifest.default_profile() {
                return Err(format!(
                    "{}: workspace member manifests must not set `[profile] default` (`{default}`); only the workspace root may set a default project profile",
                    member_dir.join("lt.toml").display()
                ));
            }
            for name in manifest.profile_names() {
                names.insert(name.to_string());
            }
        }
    }
    for name in local_manifest.profile_names() {
        names.insert(name.to_string());
    }
    Ok(names)
}

fn resolve_run_manifest(
    profiles: &[String],
    command: &str,
    config_vars: &BTreeMap<String, String>,
) -> Result<(PathBuf, Manifest, Vec<String>), (i32, String)> {
    let cwd = std::env::current_dir()
        .map_err(|error| (1, format!("cannot determine current directory: {error}")))?;
    let mut directory = cwd.clone();
    loop {
        let candidate = directory.join("lt.toml");
        if candidate.is_file() {
            let env = env_profile();
            let base = Manifest::load(&candidate).map_err(|error| (1, error))?;
            let local_dir = normalize(directory.clone());
            let workspace_root = find_workspace_root(&local_dir);
            let is_member = workspace_root
                .as_ref()
                .is_some_and(|root| normalize(root.clone()) != local_dir);
            let (root_dir, root_manifest, default_profile) = if is_member {
                let root_dir = workspace_root.expect("member has workspace root");
                if let Some(default) = base.default_profile() {
                    return Err((
                        1,
                        format!(
                            "{}: workspace member manifests must not set `[profile] default` (`{default}`); only the workspace root may set a default project profile",
                            candidate.display()
                        ),
                    ));
                }
                let root_manifest =
                    Manifest::load(&root_dir.join("lt.toml")).map_err(|error| (1, error))?;
                let default = root_manifest.default_profile().map(str::to_string);
                (root_dir, root_manifest, default)
            } else {
                let root_dir = workspace_root.unwrap_or_else(|| local_dir.clone());
                let default = base.default_profile().map(str::to_string);
                (root_dir, base.clone(), default)
            };
            let selected =
                resolve_profile_selection(profiles, env.as_deref(), default_profile.as_deref())
                    .map_err(|error| (1, error))?;
            let known = workspace_profile_names(&root_dir, &root_manifest, &local_dir, &base)
                .map_err(|error| (1, error))?;
            validate_workspace_default_profile(&known, default_profile.as_deref())
                .map_err(|error| (1, error))?;
            for name in &selected {
                if !known.contains(name) {
                    let suffix = if known.is_empty() {
                        "no project profiles are defined".to_string()
                    } else {
                        format!(
                            "defined project profiles: {}",
                            known.iter().cloned().collect::<Vec<_>>().join(", ")
                        )
                    };
                    return Err((1, format!("unknown project profile `{name}` ({suffix})")));
                }
            }
            let local_selected: Vec<String> = selected
                .iter()
                .filter(|name| base.profile_names().contains(&name.as_str()))
                .cloned()
                .collect();
            let context = ConfigContext::new(
                command,
                &selected,
                &local_dir.display().to_string(),
                config_vars,
            );
            let manifest = base
                .effective_with_profiles_and_context(&local_selected, &context)
                .map_err(|error| (1, error))?;
            return Ok((directory, manifest, selected));
        }
        if !directory.pop() {
            break;
        }
    }
    Err((
        2,
        format!(
            "no `lt.toml` found in `{}` or any parent directory",
            cwd.display()
        ),
    ))
}

fn print_scripts(manifest: &Manifest) {
    for (name, script) in &manifest.scripts {
        match &script.description {
            Some(description) => println!("{name}  {description}"),
            None => println!("{name}"),
        }
    }
}

fn exit_status_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    1
}

/// Resolve entry paths against the current directory so relative and
/// absolute spellings share one module path space for roots and output names.
fn resolve_entries(entries: &[PathBuf]) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    entries
        .iter()
        .map(|entry| {
            normalize(if entry.is_absolute() {
                entry.clone()
            } else {
                cwd.join(entry)
            })
        })
        .collect()
}

/// Present paths under the current directory relative to it, keeping the
/// pre-fix `check` output shape while internal resolution stays absolute.
fn display_path(path: &Path) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    path.strip_prefix(&cwd)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// Root of the project that owns `entries`: the nearest ancestor with
/// `lt.toml`, or the deepest directory containing all entries when there is
/// no manifest.
fn project_root(entries: &[PathBuf]) -> PathBuf {
    let first = entries
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let parent = first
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
            return directory;
        }
        if !directory.pop() {
            break;
        }
    }
    let _ = start;
    common_root(entries)
}

/// Deepest directory that contains every entry, so output names stay relative.
fn common_root(entries: &[PathBuf]) -> PathBuf {
    let mut root: Option<PathBuf> = None;
    for entry in entries {
        let parent = normalize(
            entry
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(".")),
        );
        root = Some(match root {
            None => parent,
            Some(current) => {
                let parts: Vec<&std::ffi::OsStr> =
                    current.components().map(|c| c.as_os_str()).collect();
                let other: Vec<&std::ffi::OsStr> =
                    parent.components().map(|c| c.as_os_str()).collect();
                let mut prefix = PathBuf::new();
                for (left, right) in parts.iter().zip(other.iter()) {
                    if left == right {
                        prefix.push(left);
                    } else {
                        break;
                    }
                }
                prefix
            }
        });
    }
    let root = root.unwrap_or_else(|| PathBuf::from("."));
    if root == Path::new(".") {
        PathBuf::new()
    } else {
        root
    }
}

/// Checks every target needs before emitting code.
pub(crate) fn target_validation(target: &str, ir: &IrProgram) -> Option<String> {
    if target == "go" {
        return go_by_value_recursion_error(ir);
    }
    if target != "c" && target != "rs" {
        return None;
    }
    if target == "c" {
        for module in &ir.modules {
            if module.is_stdlib {
                continue;
            }
            for strukt in &module.structs {
                if strukt.is_api && !strukt.generics.is_empty() {
                    return Some(format!(
                        "target `c` cannot represent generic `api struct {}`; make it non-generic or target another language",
                        strukt.name
                    ));
                }
            }
            for enumeration in &module.enums {
                if enumeration.is_api && !enumeration.generics.is_empty() {
                    return Some(format!(
                        "target `c` cannot represent generic `api enum {}`; make it non-generic or target another language",
                        enumeration.name
                    ));
                }
            }
            for function in &module.functions {
                if function.is_api && !function.generics.is_empty() {
                    return Some(format!(
                        "target `c` cannot represent generic `api {} :: ...`; make it non-generic or target another language",
                        function.name
                    ));
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    for module in &ir.modules {
        if module.is_stdlib {
            continue;
        }
        let package = module.name.rsplit('/').next().unwrap_or(&module.name);
        if !seen.insert(package) {
            let namespace = if target == "c" {
                "C namespace"
            } else {
                "Rust crate"
            };
            return Some(format!(
                "target `{target}` emits every package into one {namespace}, but two packages are named `{package}`; rename one package"
            ));
        }
    }
    if target == "c" || target == "rs" {
        if let Some(cyclic) = by_value_recursion_error(ir, false) {
            return Some(format!(
                "target `{target}` lays `{}` out by value; a recursive non-`api` type would be infinite (put it behind a `List`/`Map`, or make it an `api` type with a pointer field)",
                cyclic.name
            ));
        }
    }
    None
}

fn go_by_value_recursion_error(ir: &IrProgram) -> Option<String> {
    by_value_recursion_error(ir, true).map(|name| {
        format!(
            "target `go` lays `{}` out by value; a recursive non-`api` type would be infinite (put it behind a `List`/`Map`, or make it an `api` type with a pointer field)",
            name.name
        )
    })
}

struct ByValueDef {
    generics: Vec<String>,
    fields: Vec<Ty>,
    variants: Vec<Vec<Ty>>,
    is_enum: bool,
}

fn by_value_defs(ir: &IrProgram) -> HashMap<lt_hir::TypeName, ByValueDef> {
    let mut defs = HashMap::new();
    for module in &ir.modules {
        for strukt in &module.structs {
            defs.insert(
                lt_hir::TypeName {
                    module: module.id,
                    name: strukt.name.clone(),
                },
                ByValueDef {
                    generics: strukt.generics.clone(),
                    fields: strukt.fields.iter().map(|field| field.ty.clone()).collect(),
                    variants: Vec::new(),
                    is_enum: false,
                },
            );
        }
        for enumeration in &module.enums {
            defs.insert(
                lt_hir::TypeName {
                    module: module.id,
                    name: enumeration.name.clone(),
                },
                ByValueDef {
                    generics: enumeration.generics.clone(),
                    fields: Vec::new(),
                    variants: enumeration
                        .variants
                        .iter()
                        .map(|variant| variant.payload.clone())
                        .collect(),
                    is_enum: true,
                },
            );
        }
    }
    defs
}

fn by_value_recursion_error(ir: &IrProgram, go: bool) -> Option<lt_hir::TypeName> {
    let defs = by_value_defs(ir);
    let mut visited = std::collections::HashSet::new();
    let mut names: Vec<lt_hir::TypeName> = defs.keys().cloned().collect();
    names.sort_by(|a, b| (a.module, &a.name).cmp(&(b.module, &b.name)));
    for name in names {
        let def = &defs[&name];
        let args: Vec<Ty> = def
            .generics
            .iter()
            .map(|generic| Ty::Generic(generic.clone()))
            .collect();
        let mut stack = Vec::new();
        if by_value_named_hits(&name, &args, &defs, go, &mut stack, &mut visited) {
            return Some(name);
        }
    }
    None
}

struct ByValueFrame {
    key: String,
    name: lt_hir::TypeName,
    args: Vec<Ty>,
}

/// Homeomorphic embedding over by-value type expressions: a generic variable
/// embeds any type, constructors couple argument-wise, and an older type also
/// embeds a newer one when it appears inside a newer argument (diving). An
/// ancestor occurrence embedding a descendant occurrence signals an infinite
/// recursive generic expansion.
fn by_value_ty_embeds(old: &Ty, new: &Ty) -> bool {
    if old == new || matches!(old, Ty::Generic(_)) {
        return true;
    }
    let coupled = match (old, new) {
        (Ty::List(a), Ty::List(b))
        | (Ty::Set(a), Ty::Set(b))
        | (Ty::Option(a), Ty::Option(b))
        | (Ty::Dict(a), Ty::Dict(b)) => by_value_ty_embeds(a, b),
        (Ty::Array(a, da), Ty::Array(b, db)) => da == db && by_value_ty_embeds(a, b),
        (Ty::Map(ak, av), Ty::Map(bk, bv)) | (Ty::Result(ak, av), Ty::Result(bk, bv)) => {
            by_value_ty_embeds(ak, bk) && by_value_ty_embeds(av, bv)
        }
        (Ty::Named(an, aa), Ty::Named(bn, ba)) => {
            an == bn
                && aa.len() == ba.len()
                && aa
                    .iter()
                    .zip(ba.iter())
                    .all(|(a, b)| by_value_ty_embeds(a, b))
        }
        (Ty::Fn(ap, ar), Ty::Fn(bp, br)) | (Ty::FnPtr(ap, ar), Ty::FnPtr(bp, br)) => {
            ap.len() == bp.len()
                && ap
                    .iter()
                    .zip(bp.iter())
                    .all(|(a, b)| by_value_ty_embeds(a, b))
                && by_value_ty_embeds(ar, br)
        }
        _ => false,
    };
    if coupled {
        return true;
    }
    match new {
        Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Option(inner)
        | Ty::Dict(inner)
        | Ty::Array(inner, _) => by_value_ty_embeds(old, inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            by_value_ty_embeds(old, key) || by_value_ty_embeds(old, value)
        }
        Ty::Named(_, args) => args.iter().any(|arg| by_value_ty_embeds(old, arg)),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            params.iter().any(|param| by_value_ty_embeds(old, param))
                || by_value_ty_embeds(old, ret)
        }
        _ => false,
    }
}

fn by_value_ty_size(ty: &Ty) -> usize {
    match ty {
        Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Option(inner)
        | Ty::Dict(inner)
        | Ty::Array(inner, _) => 1usize.saturating_add(by_value_ty_size(inner)),
        Ty::Map(key, value) | Ty::Result(key, value) => 1usize
            .saturating_add(by_value_ty_size(key))
            .saturating_add(by_value_ty_size(value)),
        Ty::Named(_, args) => args
            .iter()
            .fold(1usize, |sum, arg| sum.saturating_add(by_value_ty_size(arg))),
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => params
            .iter()
            .fold(1usize, |sum, param| {
                sum.saturating_add(by_value_ty_size(param))
            })
            .saturating_add(by_value_ty_size(ret)),
        _ => 1,
    }
}

fn by_value_named_hits(
    name: &lt_hir::TypeName,
    args: &[Ty],
    defs: &HashMap<lt_hir::TypeName, ByValueDef>,
    go: bool,
    stack: &mut Vec<ByValueFrame>,
    visited: &mut std::collections::HashSet<String>,
) -> bool {
    let Some(def) = defs.get(name) else {
        return false;
    };
    if go && def.is_enum {
        return false;
    }
    let key = format!("{name:?}|{args:?}");
    if stack.iter().any(|frame| frame.key == key) {
        return true;
    }
    if visited.contains(&key) {
        return false;
    }
    let arg_size = args
        .iter()
        .fold(0usize, |sum, arg| sum.saturating_add(by_value_ty_size(arg)));
    // A recursive nominal type whose substituted arguments strictly grow
    // (e.g. `K<T> { Next(K<List<T>>) }` or `Loop<T> { next:
    // Loop<Wrap2<T, T>> }`) can never terminate and would otherwise expand
    // exponentially/forever. Acyclic nested instantiations such as
    // `Pair<Pair<I64>>` only shrink their argument size.
    if arg_size > 4096
        || stack.iter().any(|frame| {
            frame.name == *name
                && frame.args.len() == args.len()
                && frame
                    .args
                    .iter()
                    .zip(args.iter())
                    .all(|(old, new)| by_value_ty_embeds(old, new))
        })
    {
        return true;
    }
    stack.push(ByValueFrame {
        key: key.clone(),
        name: name.clone(),
        args: args.to_vec(),
    });
    let subst: HashMap<String, Ty> = def
        .generics
        .iter()
        .cloned()
        .zip(args.iter().cloned())
        .collect();
    let mut hit = false;
    if def.is_enum {
        'variants: for variant in &def.variants {
            for payload in variant {
                let payload_ty = substitute(payload, &subst);
                if by_value_ty_hits(&payload_ty, defs, go, stack, visited) {
                    hit = true;
                    break 'variants;
                }
            }
        }
    } else {
        for field in &def.fields {
            let field_ty = substitute(field, &subst);
            if by_value_ty_hits(&field_ty, defs, go, stack, visited) {
                hit = true;
                break;
            }
        }
    }
    stack.pop();
    if !hit {
        visited.insert(key);
    }
    hit
}

fn by_value_ty_hits(
    ty: &Ty,
    defs: &HashMap<lt_hir::TypeName, ByValueDef>,
    go: bool,
    stack: &mut Vec<ByValueFrame>,
    visited: &mut std::collections::HashSet<String>,
) -> bool {
    match ty {
        Ty::Named(name, args) => by_value_named_hits(name, args, defs, go, stack, visited),
        Ty::Array(inner, _) => by_value_ty_hits(inner, defs, go, stack, visited),
        Ty::List(_) | Ty::Map(_, _) | Ty::Set(_) | Ty::Dict(_) => false,
        Ty::Option(inner) => {
            if go || matches!(**inner, Ty::FnPtr(..) | Ty::Handle(..)) {
                false
            } else {
                by_value_ty_hits(inner, defs, go, stack, visited)
            }
        }
        Ty::Result(ok, err) => {
            if go {
                false
            } else {
                by_value_ty_hits(ok, defs, go, stack, visited)
                    || by_value_ty_hits(err, defs, go, stack, visited)
            }
        }
        _ => false,
    }
}

/// Default output directory: `[build] out` from the owning `lt.toml`, else
/// `out`. A `--out` flag overrides it at the call site.
fn configured_out(manager: &Manager) -> PathBuf {
    match manager.manifest.build.out.as_deref() {
        Some(out) if manager.root == Path::new(".") => PathBuf::from(out),
        Some(out) => manager.root.join(out),
        None => PathBuf::from("out"),
    }
}

fn prepare(
    entries: &[PathBuf],
    mode: Mode,
    offline: bool,
    ownership: bool,
) -> Result<(lt_hir::CheckOutput, lt_ir::IrProgram, Manager), i32> {
    prepare_ex_with_profiles(
        entries,
        mode,
        offline,
        ownership,
        true,
        &[],
        "",
        &BTreeMap::new(),
    )
}

fn prepare_with_profiles(
    entries: &[PathBuf],
    mode: Mode,
    offline: bool,
    ownership: bool,
    profiles: &[String],
    command: &str,
    config_vars: &BTreeMap<String, String>,
) -> Result<(lt_hir::CheckOutput, lt_ir::IrProgram, Manager), i32> {
    prepare_ex_with_profiles(
        entries,
        mode,
        offline,
        ownership,
        true,
        profiles,
        command,
        config_vars,
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_ex_with_profiles(
    entries: &[PathBuf],
    mode: Mode,
    offline: bool,
    ownership: bool,
    save_lock: bool,
    profiles: &[String],
    command: &str,
    config_vars: &BTreeMap<String, String>,
) -> Result<(lt_hir::CheckOutput, lt_ir::IrProgram, Manager), i32> {
    let entries = resolve_entries(entries);
    let root = project_root(&entries);
    let mut manager = new_profile_manager(&root, mode, profiles, command, config_vars);
    manager.offline = offline;
    prepare_with_manager(manager, &entries, &[], ownership, save_lock)
}

fn prepare_with_manager(
    mut manager: Manager,
    entries: &[PathBuf],
    dependency_entries: &[DependencyEntry],
    ownership: bool,
    save_lock: bool,
) -> Result<(lt_hir::CheckOutput, lt_ir::IrProgram, Manager), i32> {
    // Output names mirror the entry tree, not the manifest root: a project at
    // `/proj` with `lt.toml` and `src/app.lt` emits `src/app.ts`, not
    // `src/src/app.ts`.
    let entry_root = if entries.is_empty() {
        PathBuf::from(".")
    } else {
        common_root(entries)
    };
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return Err(1);
    }
    let mut loader = FsLoader;
    let checked = check_entries_with_dependency_entries(
        entries,
        dependency_entries,
        &mut loader,
        &mut manager,
    );
    if save_lock {
        if let Err(error) = manager.save() {
            eprintln!("lt: {error}");
            return Err(1);
        }
    }
    print_manager_warnings(&manager);
    if !checked.is_ok() {
        print_file_diagnostics(&checked);
        return Err(1);
    }
    if let Err(error) = validate_native_manifest(&checked.program, &mut manager) {
        eprintln!("lt: {error}");
        return Err(1);
    }

    // One module per package. Root modules mirror their source path; external
    // packages live under `_deps/<key>/`. Package names inside one dependency
    // are unique, so paths never collide.
    let user_has_value_package = checked
        .program
        .modules
        .iter()
        .any(|module| module.path != Path::new(lt_hir::PRELUDE_PATH) && module.name == "value");
    let prelude_output_name = if user_has_value_package {
        let mut candidate = "lt_core".to_string();
        let mut suffix = 1;
        while checked.program.modules.iter().any(|module| {
            module.path != Path::new(lt_hir::PRELUDE_PATH) && module.name == candidate
        }) {
            candidate = format!("lt_core_{suffix}");
            suffix += 1;
        }
        candidate
    } else {
        "value".to_string()
    };
    let mut names = Vec::new();
    for module in &checked.program.modules {
        let dependency = &checked.program.dependencies[module.dependency];
        let name = if module.path == Path::new(lt_hir::PRELUDE_PATH) {
            prelude_output_name.clone()
        } else if dependency.is_root {
            let relative = if entry_root == Path::new(".") {
                module.path.clone()
            } else {
                match module.path.strip_prefix(&entry_root) {
                    Ok(relative) => relative.to_path_buf(),
                    Err(_) => {
                        eprintln!(
                            "lt: `{}` is outside the entry directory `{}`",
                            module.path.display(),
                            entry_root.display()
                        );
                        return Err(1);
                    }
                }
            };
            let name = output_name(&relative, &module.name);
            if name == "_deps" || name.starts_with("_deps/") {
                eprintln!(
                    "lt: `{}` is under the reserved `_deps` output namespace",
                    module.path.display()
                );
                return Err(1);
            }
            name
        } else {
            let relative = module
                .path
                .strip_prefix(&dependency.root)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| PathBuf::from(&module.name));
            format!(
                "_deps/{}/{}",
                dependency.key,
                output_name(&relative, &module.name)
            )
        };
        names.push(name);
    }

    let (ir, lower_diagnostics) = lt_ir::lower_program_with_ownership(
        &checked.program,
        &checked.types,
        names,
        manager.manifest.api.boundary,
        ownership,
    );
    if !lower_diagnostics.is_empty() {
        for (module, diagnostic) in &lower_diagnostics {
            let path = &checked.program.modules[*module].path;
            let source = &checked.program.modules[*module].source;
            eprintln!("{}", diagnostic.render(&path.display().to_string(), source));
        }
        return Err(1);
    }

    Ok((checked, ir, manager))
}

/// Output module name from a source path relative to its dependency root.
/// The file stem is free; the package name is the module name.
fn output_name(relative: &Path, package: &str) -> String {
    let directory = relative
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    match directory {
        Some(directory) => format!(
            "{}/{}",
            directory
                .components()
                .map(|component| component.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/"),
            package
        ),
        None => package.to_string(),
    }
}

fn cmd_ir(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("lt: `ir` needs an entry file");
        return 2;
    };
    match prepare(&[PathBuf::from(path)], Mode::Locked, false, true) {
        Ok((_, ir, _)) => {
            println!("{ir:#?}");
            0
        }
        Err(code) => code,
    }
}

fn cmd_test(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut target: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut run = false;
    let mut usage = false;
    let mut offline = false;
    let mut ownership = true;
    let mut entries: Vec<PathBuf> = Vec::new();

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-t" | "--target" => {
                index += 1;
                match args.get(index) {
                    Some(value) => target = Some(value.clone()),
                    None => {
                        eprintln!("lt: `-t` needs a target name");
                        return 2;
                    }
                }
            }
            "--out" => {
                index += 1;
                match args.get(index) {
                    Some(value) => out_dir = Some(PathBuf::from(value)),
                    None => {
                        eprintln!("lt: `--out` needs a directory");
                        return 2;
                    }
                }
            }
            "--run" => run = true,
            "--usage" => usage = true,
            "--offline" => offline = true,
            "--no-ownership" => ownership = false,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            path => entries.push(PathBuf::from(path)),
        }
        index += 1;
    }

    if let Some(target) = &target {
        if !matches!(target.as_str(), "ts" | "py" | "go" | "c" | "rs") {
            eprintln!("lt: unknown target `{target}`; available: ts, py, go, c, rs");
            return 2;
        }
    }
    if entries.is_empty() {
        eprintln!("lt: `test` needs at least one entry file");
        return 2;
    }

    let (checked, mut ir, mut manager) = match prepare_with_profiles(
        &entries,
        Mode::Locked,
        offline,
        ownership,
        &profiles,
        "test",
        &config_vars,
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let target = match target {
        Some(target) => target,
        None => manager
            .manifest
            .build
            .target
            .clone()
            .unwrap_or_else(|| "ts".to_string()),
    };

    if let Some(error) = target_validation(&target, &ir) {
        eprintln!("lt: {error}");
        return 1;
    }

    let out_dir = out_dir.unwrap_or_else(|| configured_out(&manager));
    let out_dir = out_dir.join(&target);
    let files = match emit_with_native(&target, &mut ir, &checked, &mut manager, true, usage) {
        Ok(files) => files,
        Err(error) => {
            eprintln!("lt: {error}");
            return 1;
        }
    };
    if let Err(error) = write_output_files(&out_dir, &files) {
        eprintln!("lt: {error}");
        return 1;
    }
    println!("emitted tests to {}", out_dir.display());

    if !run {
        let hint = match target.as_str() {
            "ts" => format!("cd {} && npm install && npm test", out_dir.display()),
            "py" => format!("cd {} && pytest", out_dir.display()),
            "c" => format!(
                "cd {} && cc -std=c11 -I. *.c -lm -o tests && ./tests",
                out_dir.display()
            ),
            "rs" => format!("cd {} && cargo test", out_dir.display()),
            _ => format!("cd {} && go test ./...", out_dir.display()),
        };
        println!("run with: {hint}");
        return 0;
    }

    if target == "rs" {
        let manifest = out_dir.join("Cargo.toml");
        return match std::process::Command::new("cargo")
            .arg("test")
            .arg("--manifest-path")
            .arg(&manifest)
            .status()
        {
            Ok(status) if status.success() => 0,
            Ok(_) => 1,
            Err(error) => {
                eprintln!("lt: cannot run cargo test ({error})");
                1
            }
        };
    }

    if target == "c" {
        let mut sources: Vec<PathBuf> = files
            .iter()
            .filter(|(path, _)| {
                path.extension().and_then(|ext| ext.to_str()) == Some("c")
                    && path
                        .components()
                        .next()
                        .is_none_or(|component| component.as_os_str() != "usage")
            })
            .map(|(path, _)| out_dir.join(path))
            .collect();
        sources.sort();
        sources.dedup();
        let binary = out_dir.join("tests");
        let build = std::process::Command::new("cc")
            .arg("-std=c11")
            .arg("-O2")
            .arg("-I")
            .arg(&out_dir)
            .args(&sources)
            .arg("-o")
            .arg(&binary)
            .arg("-lm")
            .status();
        match build {
            Ok(status) if status.success() => {}
            Ok(_) => return 1,
            Err(error) => {
                eprintln!("lt: cannot run the C compiler ({error})");
                return 1;
            }
        }
        return match std::process::Command::new(&binary).status() {
            Ok(status) if status.success() => 0,
            Ok(_) => 1,
            Err(error) => {
                eprintln!("lt: cannot run the C test binary ({error})");
                1
            }
        };
    }

    let status = if target == "go" {
        std::process::Command::new("go")
            .arg("test")
            .arg("./...")
            .current_dir(&out_dir)
            .status()
    } else if target == "ts" {
        let local = out_dir.join("node_modules/.bin/vitest");
        if local.is_file() {
            std::process::Command::new(&local)
                .arg("run")
                .current_dir(&out_dir)
                .status()
        } else {
            std::process::Command::new("npx")
                .arg("--no-install")
                .arg("vitest")
                .arg("run")
                .current_dir(&out_dir)
                .status()
        }
    } else {
        std::process::Command::new("python3")
            .arg("-m")
            .arg("pytest")
            .arg("-q")
            .current_dir(&out_dir)
            .status()
    };
    match status {
        Ok(status) if status.success() => 0,
        Ok(_) => 1,
        Err(error) => {
            eprintln!("lt: cannot run the test runner ({error})");
            1
        }
    }
}

fn cmd_init(args: &[String]) -> i32 {
    let mut directory: Option<PathBuf> = None;
    let mut package: Option<String> = None;
    let mut force = false;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--name" => {
                index += 1;
                match args.get(index) {
                    Some(value) => package = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--name` needs a package name");
                        return 2;
                    }
                }
            }
            "--force" => force = true,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            path => {
                if directory.is_some() {
                    eprintln!("lt: `init` takes at most one directory");
                    return 2;
                }
                directory = Some(PathBuf::from(path));
            }
        }
        index += 1;
    }

    let target = directory.unwrap_or_else(|| PathBuf::from("."));
    if target.exists() && !target.is_dir() {
        eprintln!("lt: {}: not a directory", target.display());
        return 1;
    }

    let package = match package {
        Some(name) => {
            if !is_package_name(&name) {
                eprintln!("lt: `{name}` is not a valid package name; use lowercase_snake_case");
                return 2;
            }
            name
        }
        None => {
            let Some(raw) = directory_name(&target) else {
                eprintln!(
                    "lt: cannot derive a package name from `{}`; pass --name",
                    target.display()
                );
                return 2;
            };
            let name = normalize_package_name(&raw);
            if !is_package_name(&name) {
                eprintln!(
                    "lt: cannot derive a package name from `{raw}`; pass --name <lowercase_snake_case>"
                );
                return 2;
            }
            if name != raw {
                println!("using package name `{name}` (from `{raw}`)");
            }
            name
        }
    };

    let files = [
        (target.join("lt.toml"), "[dependencies]\n".to_string()),
        (
            target.join("src").join(format!("{package}.lt")),
            init_source(&package),
        ),
        (target.join(".gitignore"), "/out\n".to_string()),
    ];

    if !force {
        let existing: Vec<&Path> = files
            .iter()
            .filter(|(path, _)| path.exists())
            .map(|(path, _)| path.as_path())
            .collect();
        if !existing.is_empty() {
            eprintln!("lt: refusing to overwrite existing file(s):");
            for path in existing {
                eprintln!("  {}", path.display());
            }
            eprintln!("lt: pass --force to overwrite");
            return 1;
        }
    }

    for (path, contents) in &files {
        if let Err(error) = write_init_file(path, contents) {
            eprintln!("lt: {error}");
            return 1;
        }
    }

    println!("initialized package `{package}` in {}", target.display());
    0
}

fn init_source(package: &str) -> String {
    format!(
        "{package} :: package {{\n  greet :: (name: Utf8) -> Utf8 {{\n    `Hello, ${{name}}!`\n  }}\n\n  expose {{ greet }}\n}}\n"
    )
}

fn write_init_file(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
    }
    std::fs::write(path, contents).map_err(|error| format!("{}: {error}", path.display()))
}

/// Directory base name, resolving `.` against the current directory.
fn directory_name(target: &Path) -> Option<String> {
    let resolved = if target == Path::new(".") {
        std::env::current_dir().ok()?
    } else if target.is_absolute() {
        target.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(target)
    };
    let name = resolved.file_name()?.to_string_lossy().into_owned();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

fn normalize_package_name(raw: &str) -> String {
    let mut name = String::new();
    for ch in raw.chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            name.push(ch);
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    while name.ends_with('_') {
        name.pop();
    }
    name
}

fn is_package_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(ch) if ch.is_ascii_lowercase())
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

#[derive(Debug, Clone)]
struct BuildEntrySource {
    dependency: Option<String>,
    path: PathBuf,
    root: PathBuf,
    source: Option<String>,
}

impl BuildEntrySource {
    fn from_package(entry: lt_pkg::BuildEntry) -> Self {
        Self {
            dependency: entry.dependency,
            path: entry.path,
            root: entry.root,
            source: entry.source,
        }
    }

    fn root_file(path: PathBuf, root: PathBuf) -> Self {
        Self {
            dependency: None,
            path,
            root,
            source: None,
        }
    }
}

#[derive(Debug, Clone)]
struct ConfiguredBuildEntry {
    identity: String,
    target: String,
    source: BuildEntrySource,
}

fn is_valid_build_target(target: &str) -> bool {
    matches!(target, "ts" | "py" | "go" | "c" | "rs")
}

fn resolve_configured_build_entries(
    manager: &mut Manager,
) -> Result<Vec<ConfiguredBuildEntry>, String> {
    let packages: Vec<(String, String)> = manager
        .manifest
        .build
        .packages
        .iter()
        .map(|(identity, target)| (identity.clone(), target.clone()))
        .collect();
    let mut entries = Vec::with_capacity(packages.len());
    for (identity, target) in packages {
        if !is_valid_build_target(&target) {
            return Err(format!(
                "`build.packages.{identity}` has unknown target `{target}`; expected one of ts, py, go, c, rs"
            ));
        }
        let resolved = manager.resolve_build_entry(&identity)?;
        entries.push(ConfiguredBuildEntry {
            identity,
            target,
            source: BuildEntrySource::from_package(resolved),
        });
    }
    Ok(entries)
}

fn cwd_manifest_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cwd = normalize(cwd);
    let mut directory = cwd.clone();
    loop {
        let candidate = if directory == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            directory.join("lt.toml")
        };
        if candidate.is_file() {
            return directory;
        }
        if directory == Path::new(".") || !directory.pop() {
            return cwd;
        }
    }
}

fn is_path_build_argument(arg: &str) -> bool {
    let path = Path::new(arg);
    if path.is_absolute() || arg.ends_with(".lt") || arg.starts_with("./") || arg.starts_with("../")
    {
        return true;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    cwd.join(path).is_file()
}

fn validate_build_package_targets(
    program: &lt_hir::Program,
    active_target: &str,
    configured: &BTreeMap<String, String>,
) -> Result<(), String> {
    for module in &program.modules {
        if module.is_stdlib || module.path == Path::new(lt_hir::PRELUDE_PATH) {
            continue;
        }
        let dependency = &program.dependencies[module.dependency];
        let identity = if dependency.is_root {
            module.name.clone()
        } else {
            format!("{}/{}", dependency.key, module.name)
        };
        let Some(configured_target) = configured.get(&identity) else {
            continue;
        };
        if configured_target != active_target {
            return Err(format!(
                "package `{identity}` is configured for target `{configured_target}` in [build.packages], but the active build target is `{active_target}`"
            ));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_target_group(
    project_root: &Path,
    target: &str,
    entries: &[ConfiguredBuildEntry],
    out_root: &Path,
    offline: bool,
    ownership: bool,
    target_overridden: bool,
    profiles: &[String],
    config_vars: &BTreeMap<String, String>,
) -> Result<(), i32> {
    let mut root_entries = Vec::new();
    let mut dependency_entries = Vec::new();
    for item in entries {
        let entry = &item.source;
        match &entry.dependency {
            Some(key) => {
                let Some(source) = entry.source.clone() else {
                    eprintln!(
                        "lt: build entry `{}` has no resolved dependency source",
                        item.identity
                    );
                    return Err(1);
                };
                dependency_entries.push(DependencyEntry {
                    dependency: ResolvedDependency {
                        key: key.clone(),
                        source,
                        root: entry.root.clone(),
                    },
                    path: normalize(entry.path.clone()),
                });
            }
            None => root_entries.push(normalize(entry.path.clone())),
        }
    }
    let mut manager =
        new_profile_manager(project_root, Mode::Locked, profiles, "build", config_vars);
    manager.offline = offline;
    let (checked, mut ir, mut manager) =
        prepare_with_manager(manager, &root_entries, &dependency_entries, ownership, true)?;
    if !target_overridden {
        if let Err(error) = validate_build_package_targets(
            &checked.program,
            target,
            &manager.manifest.build.packages,
        ) {
            eprintln!("lt: {error}");
            return Err(1);
        }
    }
    if let Some(error) = target_validation(target, &ir) {
        eprintln!("lt: {error}");
        return Err(1);
    }
    let out_dir = out_root.join(target);
    let files = match emit_with_native(target, &mut ir, &checked, &mut manager, false, false) {
        Ok(files) => files,
        Err(error) => {
            eprintln!("lt: {error}");
            return Err(1);
        }
    };
    if let Err(error) = write_output_files(&out_dir, &files) {
        eprintln!("lt: {error}");
        return Err(1);
    }
    println!(
        "built {} module(s) to {}",
        checked.program.modules.len(),
        out_dir.display()
    );
    Ok(())
}

fn cmd_build(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut target: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut entry_arg: Option<String> = None;
    let mut offline = false;
    let mut ownership = true;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-t" | "--target" => {
                index += 1;
                match args.get(index) {
                    Some(value) => target = Some(value.clone()),
                    None => {
                        eprintln!("lt: `-t` needs a target name");
                        return 2;
                    }
                }
            }
            "--out" => {
                index += 1;
                match args.get(index) {
                    Some(value) => out_dir = Some(PathBuf::from(value)),
                    None => {
                        eprintln!("lt: `--out` needs a directory");
                        return 2;
                    }
                }
            }
            "--offline" => offline = true,
            "--no-ownership" => ownership = false,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value => {
                if entry_arg.is_some() {
                    eprintln!("lt: `build` takes at most one entry file or package identity");
                    return 2;
                }
                entry_arg = Some(value.to_string());
            }
        }
        index += 1;
    }

    if let Some(target) = &target {
        if !is_valid_build_target(target) {
            eprintln!("lt: unknown target `{target}`; available: ts, py, go, c, rs");
            return 2;
        }
    }
    let target_overridden = target.is_some();

    match entry_arg {
        None => {
            let root = cwd_manifest_root();
            let mut manager =
                new_profile_manager(&root, Mode::Locked, &profiles, "build", &config_vars);
            manager.offline = offline;
            if let Some(error) = &manager.load_error {
                eprintln!("lt: {error}");
                return 1;
            }
            let mut configured = match resolve_configured_build_entries(&mut manager) {
                Ok(entries) => entries,
                Err(error) => {
                    eprintln!("lt: {error}");
                    return 1;
                }
            };
            if let Some(explicit) = &target {
                for item in &mut configured {
                    item.target = explicit.clone();
                }
            }
            if configured.is_empty() {
                eprintln!(
                    "lt: `build` needs an entry file, package identity, or non-empty `[build.packages]` configuration"
                );
                return 2;
            }
            let out_root = out_dir.unwrap_or_else(|| configured_out(&manager));
            let mut order: Vec<String> = Vec::new();
            let mut groups: BTreeMap<String, Vec<ConfiguredBuildEntry>> = BTreeMap::new();
            for item in configured {
                if !groups.contains_key(&item.target) {
                    order.push(item.target.clone());
                }
                groups.entry(item.target.clone()).or_default().push(item);
            }
            for group_target in order {
                let entries = groups.remove(&group_target).expect("group exists");
                if let Err(code) = build_target_group(
                    &root,
                    &group_target,
                    &entries,
                    &out_root,
                    offline,
                    ownership,
                    target_overridden,
                    &profiles,
                    &config_vars,
                ) {
                    return code;
                }
            }
            0
        }
        Some(arg) => {
            let (root, manager, item, configured_target) = if is_path_build_argument(&arg) {
                let entry_path = PathBuf::from(&arg);
                let resolved = resolve_entries(std::slice::from_ref(&entry_path));
                let path = resolved[0].clone();
                let root = project_root(std::slice::from_ref(&path));
                let mut manager =
                    new_profile_manager(&root, Mode::Locked, &profiles, "build", &config_vars);
                manager.offline = offline;
                if let Some(error) = &manager.load_error {
                    eprintln!("lt: {error}");
                    return 1;
                }
                let configured = match resolve_configured_build_entries(&mut manager) {
                    Ok(entries) => entries,
                    Err(error) => {
                        eprintln!("lt: {error}");
                        return 1;
                    }
                };
                let item = ConfiguredBuildEntry {
                    identity: arg.clone(),
                    target: String::new(),
                    source: BuildEntrySource::root_file(path.clone(), manager.root.clone()),
                };
                let mut matched: Vec<String> = configured
                    .iter()
                    .filter(|candidate| {
                        candidate.source.dependency.is_none()
                            && normalize(candidate.source.path.clone()) == normalize(path.clone())
                    })
                    .map(|candidate| candidate.target.clone())
                    .collect();
                matched.sort();
                matched.dedup();
                let configured_target = if matched.len() > 1 {
                    if target.is_none() {
                        eprintln!(
                                "lt: entry `{arg}` matches multiple `[build.packages]` entries with conflicting targets: {}",
                                matched.join(", ")
                            );
                        return 1;
                    }
                    None
                } else {
                    matched.into_iter().next()
                };
                (root, manager, item, configured_target)
            } else {
                let root = cwd_manifest_root();
                let mut manager =
                    new_profile_manager(&root, Mode::Locked, &profiles, "build", &config_vars);
                manager.offline = offline;
                if let Some(error) = &manager.load_error {
                    eprintln!("lt: {error}");
                    return 1;
                }
                let configured = match resolve_configured_build_entries(&mut manager) {
                    Ok(entries) => entries,
                    Err(error) => {
                        eprintln!("lt: {error}");
                        return 1;
                    }
                };
                let resolved = match manager.resolve_build_entry(&arg) {
                    Ok(entry) => entry,
                    Err(error) => {
                        eprintln!("lt: {error}");
                        return 1;
                    }
                };
                let identity = resolved.identity();
                let configured_target = configured
                    .iter()
                    .find(|candidate| candidate.identity == identity)
                    .map(|candidate| candidate.target.clone());
                let item = ConfiguredBuildEntry {
                    identity,
                    target: String::new(),
                    source: BuildEntrySource::from_package(resolved),
                };
                (root, manager, item, configured_target)
            };
            let target = match target {
                Some(target) => target,
                None => configured_target
                    .or_else(|| manager.manifest.build.target.clone())
                    .unwrap_or_else(|| "ts".to_string()),
            };
            let out_root = out_dir.unwrap_or_else(|| configured_out(&manager));
            let item = ConfiguredBuildEntry {
                target: target.clone(),
                ..item
            };
            match build_target_group(
                &root,
                &target,
                &[item],
                &out_root,
                offline,
                ownership,
                target_overridden,
                &profiles,
                &config_vars,
            ) {
                Ok(()) => 0,
                Err(code) => code,
            }
        }
    }
}

fn api_package(program: &lt_hir::Program, module: lt_hir::ModuleId) -> String {
    program
        .modules
        .iter()
        .find(|m| m.id == module)
        .map(|m| m.name.rsplit('/').next().unwrap_or(&m.name).to_string())
        .unwrap_or_default()
}

fn api_output_module_name(ir: &IrProgram, module: lt_hir::ModuleId) -> Option<String> {
    ir.modules
        .iter()
        .find(|candidate| candidate.id == module)
        .map(|candidate| candidate.name.clone())
        .or_else(|| ir.names.get(module).cloned())
}

fn api_c_package(program: &lt_hir::Program, ir: &IrProgram, module: lt_hir::ModuleId) -> String {
    api_output_module_name(ir, module)
        .map(|name| lt_emit_c::package_name_of(&name))
        .unwrap_or_else(|| api_package(program, module))
}

fn api_is_api_type(program: &lt_hir::Program, name: &lt_hir::TypeName) -> bool {
    program
        .modules
        .iter()
        .find(|m| m.id == name.module)
        .map(|m| {
            m.structs.iter().any(|s| s.name == name.name && s.is_api)
                || m.enums.iter().any(|e| e.name == name.name && e.is_api)
                || m.handles.iter().any(|h| h.name == name.name)
        })
        .unwrap_or(false)
}

fn api_is_enum(program: &lt_hir::Program, name: &lt_hir::TypeName) -> bool {
    program
        .modules
        .iter()
        .find(|m| m.id == name.module)
        .map(|m| m.enums.iter().any(|e| e.name == name.name))
        .unwrap_or(false)
}

fn api_member_name(name: &str, target: &str) -> String {
    match target {
        "ts" => lt_emit_ts::ts::field_name(name),
        "py" => lt_emit_py::py::field_member(name),
        "go" => lt_emit_go::go::field_name(name),
        "c" => lt_emit_c::field(name),
        _ => name.to_string(),
    }
}

fn api_param_name(name: &str, target: &str) -> String {
    match target {
        "ts" => lt_emit_ts::ts::camel(name),
        "py" => lt_emit_py::py::member(name),
        "go" => lt_emit_go::go::local_name(name),
        "c" => lt_emit_c::local(name),
        _ => name.to_string(),
    }
}

fn api_item_name(name: &str, target: &str, package: &str, is_fn: bool, is_abi: bool) -> String {
    match target {
        "ts" => lt_emit_ts::ts::camel(name),
        "py" => {
            if is_fn {
                lt_emit_py::py::snake(name)
            } else {
                name.to_string()
            }
        }
        "go" => lt_emit_go::go::export_name(name),
        "c" => {
            let base = if is_fn {
                lt_emit_c::function_base(package, name, true)
            } else {
                lt_emit_c::named_base(package, name, true)
            };
            if is_abi {
                format!("lt_abi_{base}")
            } else {
                base
            }
        }
        _ => name.to_string(),
    }
}

fn api_c_mangle(ty: &Ty, program: &lt_hir::Program) -> String {
    api_c_mangle_with(ty, program, false, None)
}

fn api_c_mangle_with(
    ty: &Ty,
    program: &lt_hir::Program,
    abi: bool,
    names: Option<&[String]>,
) -> String {
    match ty {
        Ty::Handle(name) => {
            if abi {
                let pkg = names
                    .and_then(|all| all.get(name.module))
                    .map(|name| lt_emit_c::package_name_of(name))
                    .unwrap_or_else(|| api_package(program, name.module));
                format!(
                    "h_{}_{}",
                    lt_emit_c::escape_component(&pkg),
                    lt_emit_c::escape_component(&name.name)
                )
            } else {
                format!("h_{}_{}", name.module, name.name)
            }
        }
        Ty::Int => "i".to_string(),
        Ty::Fixed(kind) => kind.name().to_lowercase(),
        Ty::Decimal => "dec".to_string(),
        Ty::DecimalFixed { scale, width } => {
            format!("dfx{}_{}", scale, width.name().to_lowercase())
        }
        Ty::JsonNumber => "jn".to_string(),
        Ty::Bool => "b".to_string(),
        Ty::Str => "s".to_string(),
        Ty::Text(kind) => match kind {
            TextType::Ascii => "asc".to_string(),
            TextType::Utf8 => "utf8".to_string(),
            TextType::Utf16 => "utf16".to_string(),
            TextType::Utf32 => "utf32".to_string(),
        },
        Ty::Bytes => "by".to_string(),
        Ty::Unit => "u".to_string(),
        Ty::List(inner) => format!("l_{}", api_c_mangle_with(inner, program, abi, names)),
        Ty::Map(k, v) => format!(
            "m_{}_{}",
            api_c_mangle_with(k, program, abi, names),
            api_c_mangle_with(v, program, abi, names)
        ),
        Ty::Set(inner) => format!("st_{}", api_c_mangle_with(inner, program, abi, names)),
        Ty::Dict(inner) => format!("d_{}", api_c_mangle_with(inner, program, abi, names)),
        Ty::Array(inner, dims) => {
            let mut out = format!("a_{}", api_c_mangle_with(inner, program, abi, names));
            for dim in dims {
                out.push('_');
                out.push_str(&dim.to_string());
            }
            out
        }
        Ty::Option(inner) => format!("o_{}", api_c_mangle_with(inner, program, abi, names)),
        Ty::Result(ok, err) => format!(
            "r_{}_{}",
            api_c_mangle_with(ok, program, abi, names),
            api_c_mangle_with(err, program, abi, names)
        ),
        Ty::Fn(params, ret) => {
            let mut out = String::from("fn_");
            for p in params {
                out.push_str(&api_c_mangle_with(p, program, abi, names));
                out.push('_');
            }
            out.push_str(&api_c_mangle_with(ret, program, abi, names));
            out
        }
        Ty::FnPtr(params, ret) => {
            let mut out = String::from("fp_");
            for p in params {
                out.push_str(&api_c_mangle_with(p, program, abi, names));
                out.push('_');
            }
            out.push_str(&api_c_mangle_with(ret, program, abi, names));
            out
        }
        Ty::Named(name, args) => {
            let pkg = names
                .and_then(|all| all.get(name.module))
                .map(|name| lt_emit_c::package_name_of(name))
                .unwrap_or_else(|| api_package(program, name.module));
            let mut out = format!(
                "n_{}_{}",
                lt_emit_c::escape_component(&pkg),
                lt_emit_c::escape_component(&name.name)
            );
            for arg in args {
                out.push('_');
                out.push_str(&api_c_mangle_with(arg, program, abi, names));
            }
            out
        }
        Ty::Generic(name) => format!("g_{}", lt_emit_c::c_ident(name)),
        Ty::Var(_) => "v".to_string(),
        Ty::Error => "e".to_string(),
    }
}

fn ts_native_key(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::JsonNumber
    )
}

fn py_native_key(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int | Ty::Fixed(_) | Ty::Bool | Ty::Str | Ty::Text(_) | Ty::Bytes | Ty::JsonNumber
    )
}

fn go_native_key(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Fixed(_)
            | Ty::Bool
            | Ty::Str
            | Ty::JsonNumber
            | Ty::Text(lt_hir::TextType::Ascii | lt_hir::TextType::Utf8)
    )
}

fn ts_list_element(text: String) -> String {
    if text.contains("=>") || text.contains(' ') || text.contains('[') {
        format!("({text})")
    } else {
        text
    }
}

#[allow(clippy::only_used_in_recursion)]
fn api_type(
    ty: &Ty,
    target: &str,
    package: &str,
    program: &lt_hir::Program,
    module: lt_hir::ModuleId,
) -> String {
    match ty {
        Ty::Int => match target {
            "ts" => "bigint",
            "py" => "int",
            "go" => "int64",
            "c" => "int64_t",
            _ => "i64",
        }
        .to_string(),
        Ty::Fixed(kind) => match target {
            "ts" => {
                if kind.bits() <= 32 {
                    "number"
                } else {
                    "bigint"
                }
            }
            "py" => "int",
            "go" => match kind {
                lt_hir::FixedInt::U8 => "uint8",
                lt_hir::FixedInt::U16 => "uint16",
                lt_hir::FixedInt::U32 => "uint32",
                lt_hir::FixedInt::U64 => "uint64",
                lt_hir::FixedInt::I8 => "int8",
                lt_hir::FixedInt::I16 => "int16",
                lt_hir::FixedInt::I32 => "int32",
                lt_hir::FixedInt::I64 => "int64",
                lt_hir::FixedInt::I128 => "lt.I128",
                lt_hir::FixedInt::U128 => "lt.U128",
            },
            "c" => match kind {
                lt_hir::FixedInt::U8 => "uint8_t",
                lt_hir::FixedInt::U16 => "uint16_t",
                lt_hir::FixedInt::U32 => "uint32_t",
                lt_hir::FixedInt::U64 => "uint64_t",
                lt_hir::FixedInt::I8 => "int8_t",
                lt_hir::FixedInt::I16 => "int16_t",
                lt_hir::FixedInt::I32 => "int32_t",
                lt_hir::FixedInt::I64 => "int64_t",
                lt_hir::FixedInt::I128 => "lt_i128",
                lt_hir::FixedInt::U128 => "lt_u128",
            },
            _ => match kind {
                lt_hir::FixedInt::U8 => "u8",
                lt_hir::FixedInt::U16 => "u16",
                lt_hir::FixedInt::U32 => "u32",
                lt_hir::FixedInt::U64 => "u64",
                lt_hir::FixedInt::I8 => "i8",
                lt_hir::FixedInt::I16 => "i16",
                lt_hir::FixedInt::I32 => "i32",
                lt_hir::FixedInt::I64 => "i64",
                lt_hir::FixedInt::I128 => "i128",
                lt_hir::FixedInt::U128 => "u128",
            },
        }
        .to_string(),
        Ty::Decimal => match target {
            "ts" => "lt.Decimal",
            "py" => "_lt.Decimal",
            "go" => "lt.Decimal",
            "c" => "lt_decimal",
            _ => "lt::DecimalDynamic",
        }
        .to_string(),
        Ty::DecimalFixed { scale, width } => match target {
            "ts" => "bigint".to_string(),
            "py" => "int".to_string(),
            "go" => format!("lt.Decimal{}{}", scale, width.name()),
            "c" => format!("lt_decimal_{}_{}", scale, width.name().to_lowercase()),
            _ => {
                let storage = match width {
                    lt_hir::DecimalWidth::I64 => "i64",
                    lt_hir::DecimalWidth::I128 => "i128",
                };
                format!("lt::Decimal<{scale}, {storage}>")
            }
        },
        Ty::JsonNumber => match target {
            "ts" => "lt.JsonNumber",
            "py" => "_lt.JsonNumber",
            "go" => "lt.JsonNumber",
            "c" => "lt_json_number",
            _ => "lt::JsonNumber",
        }
        .to_string(),
        Ty::Bool => if target == "ts" { "boolean" } else { "bool" }.to_string(),
        Ty::Str => unreachable!("legacy Str type removed"),
        Ty::Text(kind) => match target {
            "ts" => "string",
            "py" => match kind {
                TextType::Utf16 => "_lt.Utf16",
                _ => "str",
            },
            "go" => match kind {
                TextType::Ascii => "lt.Ascii",
                TextType::Utf8 => "lt.Utf8",
                TextType::Utf16 => "lt.Utf16",
                TextType::Utf32 => "lt.Utf32",
            },
            "c" => match kind {
                TextType::Ascii => "lt_ascii",
                TextType::Utf8 => "lt_utf8",
                TextType::Utf16 => "lt_utf16",
                TextType::Utf32 => "lt_utf32",
            },
            _ => match kind {
                TextType::Ascii => "lt::Ascii",
                TextType::Utf8 => "lt::Utf8",
                TextType::Utf16 => "lt::Utf16",
                TextType::Utf32 => "lt::Utf32",
            },
        }
        .to_string(),
        Ty::Bytes => match target {
            "ts" => "Uint8Array",
            "py" => "bytes",
            "go" => "[]byte",
            "c" => "lt_bytes",
            _ => "lt::Bytes",
        }
        .to_string(),
        Ty::Unit => match target {
            "ts" | "c" => "void",
            "py" => "None",
            "go" => "struct{}",
            _ => "()",
        }
        .to_string(),
        Ty::List(inner) => match target {
            "ts" => {
                let element = api_type(inner, target, package, program, module);
                format!("readonly {}[]", ts_list_element(element))
            }
            "py" => format!(
                "list[{}]",
                api_type(inner, target, package, program, module)
            ),
            "go" => format!("[]{}", api_type(inner, target, package, program, module)),
            "c" => "lt_list".to_string(),
            _ => format!("Vec<{}>", api_type(inner, target, package, program, module)),
        },
        Ty::Map(k, v) => match target {
            "ts" => {
                let key = api_type(k, target, package, program, module);
                let value = api_type(v, target, package, program, module);
                if ts_native_key(k) {
                    format!("Map<{key}, {value}>")
                } else {
                    format!("lt.LMap<{key}, {value}>")
                }
            }
            "py" => {
                let key = api_type(k, target, package, program, module);
                let value = api_type(v, target, package, program, module);
                if py_native_key(k) {
                    format!("dict[{key}, {value}]")
                } else {
                    format!("_lt.LMap[{key}, {value}]")
                }
            }
            "go" => {
                let key = api_type(k, target, package, program, module);
                let value = api_type(v, target, package, program, module);
                if go_native_key(k) {
                    format!("map[{key}]{value}")
                } else {
                    format!("lt.Map[{key}, {value}]")
                }
            }
            "c" => "lt_map".to_string(),
            _ => format!(
                "BTreeMap<{}, {}>",
                api_type(k, target, package, program, module),
                api_type(v, target, package, program, module)
            ),
        },
        Ty::Set(inner) => match target {
            "ts" => {
                let item = api_type(inner, target, package, program, module);
                if ts_native_key(inner) {
                    format!("Set<{item}>")
                } else {
                    format!("lt.LSet<{item}>")
                }
            }
            "py" => {
                let item = api_type(inner, target, package, program, module);
                if py_native_key(inner) {
                    format!("set[{item}]")
                } else {
                    format!("_lt.LSet[{item}]")
                }
            }
            "go" => {
                let item = api_type(inner, target, package, program, module);
                if go_native_key(inner) {
                    format!("map[{item}]struct{{}}")
                } else {
                    format!("lt.Set[{item}]")
                }
            }
            "c" => "lt_set".to_string(),
            _ => format!(
                "BTreeSet<{}>",
                api_type(inner, target, package, program, module)
            ),
        },
        Ty::Dict(inner) => match target {
            "ts" => format!(
                "Map<string, {}>",
                api_type(inner, target, package, program, module)
            ),
            "py" => format!(
                "dict[str, {}]",
                api_type(inner, target, package, program, module)
            ),
            "go" => format!(
                "lt.Dict[{}]",
                api_type(inner, target, package, program, module)
            ),
            "c" => "lt_dict".to_string(),
            _ => format!(
                "LtDict<{}>",
                api_type(inner, target, package, program, module)
            ),
        },
        Ty::Array(inner, dims) => match target {
            "ts" => {
                let mut text = api_type(inner, target, package, program, module);
                for _ in dims {
                    text = format!("ReadonlyArray<{text}>");
                }
                text
            }
            "py" => {
                let mut text = api_type(inner, target, package, program, module);
                for _ in dims {
                    text = format!("tuple[{text}, ...]");
                }
                text
            }
            "go" => {
                let mut text = api_type(inner, target, package, program, module);
                for dim in dims.iter().rev() {
                    text = format!("[{dim}]{text}");
                }
                text
            }
            "c" => format!("Lt_{}", api_c_mangle(ty, program)),
            _ => {
                let mut text = api_type(inner, target, package, program, module);
                for dim in dims.iter().rev() {
                    text = format!("[{text}; {dim}]");
                }
                text
            }
        },
        Ty::Option(inner) => match target {
            "ts" => format!(
                "lt.Opt<{}>",
                api_type(inner, target, package, program, module)
            ),
            "py" => format!(
                "_lt.Opt[{}]",
                api_type(inner, target, package, program, module)
            ),
            "go" => "lt.Variant".to_string(),
            "c" => {
                if matches!(**inner, Ty::Str | Ty::Handle(_) | Ty::FnPtr(..)) {
                    api_type(inner, target, package, program, module)
                } else {
                    format!("Lt_{}", api_c_mangle(ty, program))
                }
            }
            _ => format!(
                "Option<{}>",
                api_type(inner, target, package, program, module)
            ),
        },
        Ty::Result(ok, err) => match target {
            "ts" => format!(
                "lt.Res<{}, {}>",
                api_type(ok, target, package, program, module),
                api_type(err, target, package, program, module)
            ),
            "py" => format!(
                "_lt.Res[{}, {}]",
                api_type(ok, target, package, program, module),
                api_type(err, target, package, program, module)
            ),
            "go" => "lt.Variant".to_string(),
            "c" => format!("Lt_{}", api_c_mangle(ty, program)),
            _ => format!(
                "Result<{}, {}>",
                api_type(ok, target, package, program, module),
                api_type(err, target, package, program, module)
            ),
        },
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => match target {
            "ts" => {
                let rendered: Vec<String> = params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        format!("_p{i}: {}", api_type(p, target, package, program, module))
                    })
                    .collect();
                format!(
                    "({}) => {}",
                    rendered.join(", "),
                    api_type(ret, target, package, program, module)
                )
            }
            "py" => format!(
                "Callable[[{}], {}]",
                params
                    .iter()
                    .map(|p| api_type(p, target, package, program, module))
                    .collect::<Vec<_>>()
                    .join(", "),
                api_type(ret, target, package, program, module)
            ),
            "go" => format!(
                "func({}) {}",
                params
                    .iter()
                    .map(|p| api_type(p, target, package, program, module))
                    .collect::<Vec<_>>()
                    .join(", "),
                api_type(ret, target, package, program, module)
            ),
            "c" => format!("Lt_{}", api_c_mangle(ty, program)),
            _ => format!(
                "({}) -> {}",
                params
                    .iter()
                    .map(|p| api_type(p, target, package, program, module))
                    .collect::<Vec<_>>()
                    .join(", "),
                api_type(ret, target, package, program, module)
            ),
        },
        Ty::Named(name, args) => {
            if program.prelude() == Some(name.module)
                && matches!(name.name.as_str(), "NumError" | "Rounding")
            {
                return match target {
                    "ts" => format!("lt.{}", name.name),
                    "py" => format!("_lt.{}", name.name),
                    "go" => "lt.Variant".to_string(),
                    "c" => {
                        let pkg = api_package(program, name.module);
                        let mut base =
                            lt_emit_c::named_base(&pkg, &name.name, api_is_api_type(program, name));
                        for arg in args {
                            base.push('_');
                            base.push_str(&api_c_mangle(arg, program));
                        }
                        base
                    }
                    _ => format!("lt::{}", name.name),
                };
            }
            let is_enum = api_is_enum(program, name);
            match target {
                "go" => {
                    if is_enum {
                        return "lt.Variant".to_string();
                    }
                    let base = lt_emit_go::go::export_name(&name.name);
                    let base = if name.module == module {
                        base
                    } else {
                        format!("m{}.{}", name.module, base)
                    };
                    if args.is_empty() {
                        base
                    } else {
                        format!(
                            "{base}[{}]",
                            args.iter()
                                .map(|a| api_type(a, target, package, program, module))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                }
                "py" => {
                    let base = name.name.clone();
                    let _ = args;
                    if name.module == module {
                        base
                    } else {
                        format!("m{}.{}", name.module, base)
                    }
                }
                "ts" => {
                    let base = name.name.clone();
                    let base = if name.module == module {
                        base
                    } else {
                        format!("m{}.{}", name.module, base)
                    };
                    if args.is_empty() {
                        base
                    } else {
                        format!(
                            "{base}<{}>",
                            args.iter()
                                .map(|a| api_type(a, target, package, program, module))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                }
                "c" => {
                    let pkg = api_package(program, name.module);
                    let mut base =
                        lt_emit_c::named_base(&pkg, &name.name, api_is_api_type(program, name));
                    for arg in args {
                        base.push('_');
                        base.push_str(&api_c_mangle(arg, program));
                    }
                    base
                }
                _ => {
                    let base = if name.module == module {
                        name.name.clone()
                    } else {
                        format!("{}::{}", api_package(program, name.module), name.name)
                    };
                    if args.is_empty() {
                        base
                    } else {
                        format!(
                            "{base}<{}>",
                            args.iter()
                                .map(|a| api_type(a, target, package, program, module))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                }
            }
        }
        Ty::Handle(_) => match target {
            "c" => "void *",
            "go" => "any",
            "ts" => "unknown",
            "py" => "object",
            _ => "*mut core::ffi::c_void",
        }
        .to_string(),
        Ty::Generic(name) => name.clone(),
        Ty::Var(_) | Ty::Error => "()".to_string(),
    }
}

/// C ABI type spelling mirroring `lt-emit-c`'s ABI emitter (`lt_abi_` names
/// for user types/handles and structural wrappers, runtime names for prelude
/// enums and shared value types).
fn api_abi_c_type(ty: &Ty, program: &lt_hir::Program, names: &[String]) -> String {
    match ty {
        Ty::Int => "int64_t".to_string(),
        Ty::Fixed(kind) => match kind {
            lt_hir::FixedInt::U8 => "uint8_t",
            lt_hir::FixedInt::U16 => "uint16_t",
            lt_hir::FixedInt::U32 => "uint32_t",
            lt_hir::FixedInt::U64 => "uint64_t",
            lt_hir::FixedInt::I8 => "int8_t",
            lt_hir::FixedInt::I16 => "int16_t",
            lt_hir::FixedInt::I32 => "int32_t",
            lt_hir::FixedInt::I64 => "int64_t",
            lt_hir::FixedInt::I128 => "lt_i128",
            lt_hir::FixedInt::U128 => "lt_u128",
        }
        .to_string(),
        Ty::Decimal => "lt_decimal".to_string(),
        Ty::DecimalFixed { scale, width } => {
            format!("lt_decimal_{}_{}", scale, width.name().to_lowercase())
        }
        Ty::JsonNumber => "lt_json_number".to_string(),
        Ty::Bool => "bool".to_string(),
        Ty::Str => "void *".to_string(),
        Ty::Text(kind) => match kind {
            TextType::Ascii => "lt_ascii",
            TextType::Utf8 => "lt_utf8",
            TextType::Utf16 => "lt_utf16",
            TextType::Utf32 => "lt_utf32",
        }
        .to_string(),
        Ty::Bytes => "lt_bytes".to_string(),
        Ty::Unit => "void".to_string(),
        Ty::List(_) => "lt_list".to_string(),
        Ty::Map(_, _) => "lt_map".to_string(),
        Ty::Set(_) => "lt_set".to_string(),
        Ty::Dict(_) => "lt_dict".to_string(),
        Ty::Handle(name) => {
            let pkg = names
                .get(name.module)
                .map(|name| lt_emit_c::package_name_of(name))
                .unwrap_or_else(|| api_package(program, name.module));
            format!("lt_abi_{}", lt_emit_c::named_base(&pkg, &name.name, true))
        }
        Ty::Array(..) | Ty::Option(_) | Ty::Result(_, _) | Ty::Fn(_, _) | Ty::FnPtr(_, _) => {
            format!(
                "lt_abi_{}",
                api_c_mangle_with(ty, program, true, Some(names))
            )
        }
        Ty::Named(name, args) => {
            let is_runtime_enum = program
                .modules
                .iter()
                .find(|module| module.id == name.module)
                .is_some_and(|module| module.name == "value")
                && matches!(name.name.as_str(), "NumError" | "Rounding" | "Ordering");
            if is_runtime_enum {
                return match name.name.as_str() {
                    "NumError" => "lt_num_error",
                    "Rounding" => "lt_rounding",
                    _ => "lt_ordering",
                }
                .to_string();
            }
            let pkg = names
                .get(name.module)
                .map(|name| lt_emit_c::package_name_of(name))
                .unwrap_or_else(|| api_package(program, name.module));
            let mut base = format!(
                "lt_abi_{}",
                lt_emit_c::named_base(&pkg, &name.name, api_is_api_type(program, name))
            );
            for arg in args {
                base.push('_');
                base.push_str(&api_c_mangle_with(arg, program, true, Some(names)));
            }
            base
        }
        Ty::Generic(name) => lt_emit_c::c_ident(name),
        Ty::Var(_) | Ty::Error => "void *".to_string(),
    }
}

fn api_decl_type(
    ty: &Ty,
    target: &str,
    package: &str,
    program: &lt_hir::Program,
    module: lt_hir::ModuleId,
    is_abi: bool,
    ir: &IrProgram,
) -> String {
    if target == "c" && is_abi {
        return api_abi_c_type(ty, program, &ir.names);
    }
    if target == "c" && matches!(ty, Ty::Unit) {
        return "void".to_string();
    }
    if let Some(ir_module) = ir.modules.iter().find(|candidate| candidate.id == module) {
        return match target {
            "ts" => lt_emit_ts::native_contract_type(ir, ir_module, ty),
            "py" => lt_emit_py::native_contract_type(ir, ir_module, ty),
            "go" => lt_emit_go::native_contract_type(ir, ir_module, ty),
            "c" => lt_emit_c::native_contract_type(ir, ir_module, ty),
            "rs" => lt_emit_rs::native_contract_type(ir, ir_module, ty),
            _ => api_type(ty, target, package, program, module),
        };
    }
    api_type(ty, target, package, program, module)
}

/// `lt api`: the contract surface of the root packages, as deterministic JSON.
/// Only `api` declarations appear; `export` without `api` is ABI-internal.
fn cmd_api(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut entry: Option<PathBuf> = None;
    let mut offline = false;
    let mut target: Option<String> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--offline" => offline = true,
            "--target" => {
                let Some(value) = iter.next() else {
                    eprintln!("lt: `--target` needs one of ts, py, go, c, rs");
                    return 2;
                };
                target = Some(value.clone());
            }
            value if value.starts_with("--target=") => {
                target = Some(value["--target=".len()..].to_string());
            }
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            path => {
                if entry.is_some() {
                    eprintln!("lt: `api` takes exactly one entry file");
                    return 2;
                }
                entry = Some(PathBuf::from(path));
            }
        }
    }
    if let Some(t) = &target {
        if !matches!(t.as_str(), "ts" | "py" | "go" | "c" | "rs") {
            eprintln!("lt: unknown target `{t}` (expected ts, py, go, c, or rs)");
            return 2;
        }
    }
    let Some(entry) = entry else {
        eprintln!("lt: `api` needs an entry file");
        return 2;
    };
    let (checked, ir, manager) = match prepare_with_profiles(
        &[entry],
        Mode::Locked,
        offline,
        true,
        &profiles,
        "api",
        &config_vars,
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let target = target.or_else(|| manager.manifest.build.target.clone());

    let mut packages = Vec::new();
    let mut has_abi = false;
    for module in &checked.program.modules {
        if !checked.program.dependencies[module.dependency].is_root
            || module.path == Path::new(lt_hir::PRELUDE_PATH)
        {
            continue;
        }
        let mut items = Vec::new();
        let pkg = if target.as_deref() == Some("c") {
            api_c_package(&checked.program, &ir, module.id)
        } else {
            module
                .name
                .rsplit('/')
                .next()
                .unwrap_or(&module.name)
                .to_string()
        };
        let mut decl_items: Vec<(usize, serde_json::Value)> = Vec::new();
        for handle in &module.handles {
            let name = match target.as_deref() {
                Some(t) => api_item_name(&handle.name, t, &pkg, false, handle.is_abi),
                None => handle.name.clone(),
            };
            has_abi |= handle.is_abi;
            decl_items.push((
                handle.ast_index,
                abi_item(
                    serde_json::json!({ "kind": "handle", "name": name }),
                    handle.is_abi,
                ),
            ));
        }
        for strukt in &module.structs {
            if !strukt.is_api {
                continue;
            }
            let fields: Vec<serde_json::Value> = strukt
                .fields
                .iter()
                .map(|field| {
                    let name = match target.as_deref() {
                        Some(t) => api_member_name(&field.name, t),
                        None => field.name.clone(),
                    };
                    let ty = match target.as_deref() {
                        Some(t) => api_decl_type(
                            &field.ty,
                            t,
                            &pkg,
                            &checked.program,
                            module.id,
                            strukt.is_abi,
                            &ir,
                        ),
                        None => field.ty.to_string(),
                    };
                    serde_json::json!({ "name": name, "type": ty })
                })
                .collect();
            let name = match target.as_deref() {
                Some(t) => api_item_name(&strukt.name, t, &pkg, false, strukt.is_abi),
                None => strukt.name.clone(),
            };
            has_abi |= strukt.is_abi;
            decl_items.push((
                strukt.ast_index,
                abi_item(
                    serde_json::json!({ "kind": "struct", "name": name, "fields": fields }),
                    strukt.is_abi,
                ),
            ));
        }
        decl_items.sort_by_key(|(index, _)| *index);
        items.extend(decl_items.into_iter().map(|(_, item)| item));
        for enumeration in &module.enums {
            if !enumeration.is_api {
                continue;
            }
            let variants: Vec<serde_json::Value> = enumeration
                .variants
                .iter()
                .map(|variant| {
                    let payload: Vec<String> = variant
                        .payload
                        .iter()
                        .map(|ty| match target.as_deref() {
                            Some(t) => api_decl_type(
                                ty,
                                t,
                                &pkg,
                                &checked.program,
                                module.id,
                                enumeration.is_abi,
                                &ir,
                            ),
                            None => ty.to_string(),
                        })
                        .collect();
                    let variant_name = match target.as_deref() {
                        Some("py") => lt_emit_py::py::variant_member(&variant.name),
                        Some("go") => lt_emit_go::go::export_name(&format!(
                            "{}_{}",
                            enumeration.name, variant.name
                        )),
                        _ => variant.name.clone(),
                    };
                    serde_json::json!({ "name": variant_name, "payload": payload })
                })
                .collect();
            let name = match target.as_deref() {
                Some(t) => api_item_name(&enumeration.name, t, &pkg, false, enumeration.is_abi),
                None => enumeration.name.clone(),
            };
            has_abi |= enumeration.is_abi;
            items.push(abi_item(
                serde_json::json!({ "kind": "enum", "name": name, "variants": variants }),
                enumeration.is_abi,
            ));
        }
        for function in &module.functions {
            if !function.is_api {
                continue;
            }
            let params: Vec<serde_json::Value> = function
                .params
                .iter()
                .map(|(name, ty, _)| {
                    let n = match target.as_deref() {
                        Some(t) => api_param_name(name, t),
                        None => name.clone(),
                    };
                    let ty = match target.as_deref() {
                        Some(t) => api_decl_type(
                            ty,
                            t,
                            &pkg,
                            &checked.program,
                            module.id,
                            function.is_abi,
                            &ir,
                        ),
                        None => ty.to_string(),
                    };
                    serde_json::json!({ "name": n, "type": ty })
                })
                .collect();
            let name = match target.as_deref() {
                Some(t) => api_item_name(&function.name, t, &pkg, true, function.is_abi),
                None => function.name.clone(),
            };
            let ret = match target.as_deref() {
                Some(t) => api_decl_type(
                    &function.ret,
                    t,
                    &pkg,
                    &checked.program,
                    module.id,
                    function.is_abi,
                    &ir,
                ),
                None => function.ret.to_string(),
            };
            has_abi |= function.is_abi;
            items.push(abi_item(
                serde_json::json!({ "kind": "fn", "name": name, "params": params, "ret": ret }),
                function.is_abi,
            ));
        }
        packages.push(serde_json::json!({
            "name": module.name,
            "items": items,
        }));
    }

    let mut manifest = if let Some(t) = &target {
        serde_json::json!({ "version": 1, "target": t, "packages": packages })
    } else {
        serde_json::json!({ "version": 1, "packages": packages })
    };
    if has_abi {
        manifest
            .as_object_mut()
            .unwrap()
            .insert("abi_version".to_string(), serde_json::json!(1));
    }
    match serde_json::to_string_pretty(&manifest) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(error) => {
            eprintln!("lt: {error}");
            1
        }
    }
}

fn abi_item(mut item: serde_json::Value, is_abi: bool) -> serde_json::Value {
    if is_abi {
        if let Some(object) = item.as_object_mut() {
            object.insert("abi".to_string(), serde_json::json!(true));
        }
    }
    item
}

fn print_file_diagnostics(checked: &lt_hir::CheckOutput) {
    let sources: HashMap<PathBuf, (String, &str)> = checked
        .program
        .modules
        .iter()
        .map(|module| {
            let dependency = &checked.program.dependencies[module.dependency];
            let display = if dependency.is_root {
                display_path(&module.path)
            } else {
                format!("{}/{}", dependency.key, module.name)
            };
            (module.path.clone(), (display, module.source.as_str()))
        })
        .collect();
    for file in &checked.diagnostics {
        match sources.get(&file.path) {
            Some((display, source)) => eprintln!("{}", file.diagnostic.render(display, source)),
            None => eprintln!(
                "error: {}: {}",
                display_path(&file.path),
                file.diagnostic.message
            ),
        }
    }
}

fn backup_project_manifests(manager: &Manager) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut paths = vec![manager.root.join("lt.toml")];
    let mut dirs = vec![manager.root.clone()];
    if let Some(workspace) = &manager.manifest.workspace {
        for member in &workspace.members {
            let dir = manager.root.join(member);
            paths.push(dir.join("lt.toml"));
            dirs.push(dir);
        }
    }
    for dir in dirs {
        let profiles_dir = dir.join("lt.profiles");
        let Ok(entries) = std::fs::read_dir(profiles_dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths.push(manager.lock_path.clone());
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .map(|path| {
            let backup = std::fs::read(&path).ok();
            (path, backup)
        })
        .collect()
}

fn restore_project_manifests(backups: &[(PathBuf, Option<Vec<u8>>)]) {
    for (path, backup) in backups {
        match backup {
            Some(bytes) => {
                let _ = std::fs::write(path, bytes);
            }
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn cmd_update(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut all = false;
    let mut key: Option<String> = None;
    for arg in &args {
        match arg.as_str() {
            "--all" => all = true,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value if key.is_none() => key = Some(value.to_string()),
            value => {
                eprintln!("lt: unexpected argument `{value}`");
                return 2;
            }
        }
    }
    if !all && key.is_none() {
        eprintln!("lt: `update` needs a dependency key or `--all`");
        return 2;
    }
    let root = cwd_project_root();
    let mut manager = new_profile_manager(&root, Mode::Update, &profiles, "update", &config_vars);
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    let backups = backup_project_manifests(&manager);
    let result = if all {
        manager.update_all()
    } else {
        manager.update_key(key.as_deref().unwrap_or_default())
    };
    if let Err(error) = result {
        restore_project_manifests(&backups);
        eprintln!("lt: {error}");
        return 1;
    }
    if let Err(error) = manager.save() {
        restore_project_manifests(&backups);
        eprintln!("lt: {error}");
        return 1;
    }
    print_manager_warnings(&manager);
    println!(
        "updated lt.lock ({} package(s), {} fetched)",
        manager.lock.packages.len(),
        manager.fetched.len()
    );
    0
}

fn print_manager_warnings(manager: &Manager) {
    for warning in &manager.warnings {
        eprintln!("lt: warning: {warning}");
    }
}

fn cmd_vendor(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut offline = false;
    let mut all_profiles = false;
    for arg in &args {
        if arg == "--offline" {
            offline = true;
        } else if arg == "--all-profiles" {
            all_profiles = true;
        } else if arg.starts_with('-') {
            eprintln!("lt: unknown flag `{arg}`");
            return 2;
        } else {
            paths.push(PathBuf::from(arg));
        }
    }
    let root = if paths.is_empty() {
        cwd_project_root()
    } else {
        // A directory argument names the project itself, while a file names
        // its parent; `project_root` starts from an entry's parent.
        let entries: Vec<PathBuf> = paths
            .iter()
            .map(|path| {
                if path.is_dir() {
                    path.join("lt.toml")
                } else {
                    path.clone()
                }
            })
            .collect();
        project_root(&entries)
    };
    let mut manager = new_profile_manager(&root, Mode::Locked, &profiles, "vendor", &config_vars);
    manager.offline = offline;
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    let result = if all_profiles {
        manager.vendor_all_profiles()
    } else {
        manager.vendor()
    };
    match result {
        Ok(count) => {
            println!(
                "vendored {count} package(s) into {}",
                manager.vendor_dir.display()
            );
            0
        }
        Err(error) => {
            eprintln!("lt: {error}");
            1
        }
    }
}

fn cmd_add(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut key: Option<String> = None;
    let mut git: Option<String> = None;
    let mut path: Option<String> = None;
    let mut registry: Option<String> = None;
    let mut version: Option<String> = None;
    let mut root: Option<String> = None;
    let mut base = false;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--base" => {
                base = true;
            }
            "--git" => {
                index += 1;
                match args.get(index) {
                    Some(value) => git = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--git` needs a URL");
                        return 2;
                    }
                }
            }
            "--path" => {
                index += 1;
                match args.get(index) {
                    Some(value) => path = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--path` needs a directory");
                        return 2;
                    }
                }
            }
            "--registry" => {
                index += 1;
                match args.get(index) {
                    Some(value) => registry = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--registry` needs a configured registry name");
                        return 2;
                    }
                }
            }
            "--version" => {
                index += 1;
                match args.get(index) {
                    Some(value) => version = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--version` needs a range, tag, or commit");
                        return 2;
                    }
                }
            }
            "--root" => {
                index += 1;
                match args.get(index) {
                    Some(value) => root = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--root` needs a directory");
                        return 2;
                    }
                }
            }
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value if key.is_none() => key = Some(value.to_string()),
            value => {
                eprintln!("lt: unexpected argument `{value}`");
                return 2;
            }
        }
        index += 1;
    }

    let Some(key) = key else {
        eprintln!("lt: `add` needs a dependency key");
        return 2;
    };
    if git.is_none() && path.is_none() && registry.is_none() && version.is_some() {
        match lt_pkg::registry::RegistryConfig::load().and_then(|config| config.default_entry()) {
            Ok((name, _)) => registry = Some(name),
            Err(error) => {
                eprintln!("lt: {error}");
                return 1;
            }
        }
    }
    let sources =
        usize::from(git.is_some()) + usize::from(path.is_some()) + usize::from(registry.is_some());
    if sources != 1 {
        eprintln!("lt: `add` needs exactly one of `--git`, `--path`, or `--registry`");
        return 2;
    }
    if (git.is_some() || registry.is_some()) && version.is_none() {
        eprintln!("lt: `add --git` and `add --registry` need `--version`");
        return 2;
    }
    if registry.is_some() && root.is_some() {
        eprintln!("lt: `--root` is only supported with `--git` or `--path`");
        return 2;
    }
    let spec = lt_pkg::DepSpec {
        git,
        path,
        registry,
        version,
        root,
    };
    let root = cwd_project_root();
    let mut manager = if base {
        Manager::new_with_base_config(&root, Mode::Update, "add", &config_vars)
    } else {
        new_profile_manager(&root, Mode::Update, &profiles, "add", &config_vars)
    };
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    let backups = backup_project_manifests(&manager);
    if let Err(error) = manager.add(&key, spec) {
        restore_project_manifests(&backups);
        eprintln!("lt: {error}");
        return 1;
    }
    if let Err(error) = manager.save() {
        restore_project_manifests(&backups);
        eprintln!("lt: {error}");
        return 1;
    }
    println!("added `{key}`");
    0
}

fn cmd_remove(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut base = false;
    let mut key: Option<String> = None;
    for arg in &args {
        match arg.as_str() {
            "--base" => base = true,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value if key.is_none() => key = Some(value.to_string()),
            _ => {
                eprintln!("lt: `remove` takes one dependency key");
                return 2;
            }
        }
    }
    let Some(key) = key else {
        eprintln!("lt: `remove` needs a dependency key");
        return 2;
    };
    let root = cwd_project_root();
    let mut manager = if base {
        Manager::new_with_base_config(&root, Mode::Update, "remove", &config_vars)
    } else {
        new_profile_manager(&root, Mode::Update, &profiles, "remove", &config_vars)
    };
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    let backups = backup_project_manifests(&manager);
    if let Err(error) = manager.remove(&key) {
        restore_project_manifests(&backups);
        eprintln!("lt: {error}");
        return 1;
    }
    if let Err(error) = manager.save() {
        restore_project_manifests(&backups);
        eprintln!("lt: {error}");
        return 1;
    }
    println!("removed `{key}`");
    0
}

fn cmd_publish(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut registry: Option<String> = None;
    let mut attestation: Option<PathBuf> = None;
    let mut oidc = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--registry" => {
                index += 1;
                match args.get(index) {
                    Some(value) => registry = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--registry` needs a configured registry name");
                        return 2;
                    }
                }
            }
            "--attestation" => {
                index += 1;
                match args.get(index) {
                    Some(value) => attestation = Some(PathBuf::from(value)),
                    None => {
                        eprintln!("lt: `--attestation` needs a file");
                        return 2;
                    }
                }
            }
            "--oidc" => oidc = true,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value => {
                eprintln!("lt: unexpected argument `{value}`");
                return 2;
            }
        }
        index += 1;
    }
    let root = cwd_project_root();
    let mut manager = new_profile_manager(&root, Mode::Update, &profiles, "publish", &config_vars);
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    match manager.publish(registry.as_deref(), attestation.as_deref(), oidc) {
        Ok(()) => {
            println!("published package to registry");
            0
        }
        Err(error) => {
            eprintln!("lt: {error}");
            1
        }
    }
}

fn cmd_yank(args: &[String]) -> i32 {
    let mut registry: Option<String> = None;
    let mut spec: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--registry" => {
                index += 1;
                match args.get(index) {
                    Some(value) => registry = Some(value.clone()),
                    None => {
                        eprintln!("lt: `--registry` needs a configured registry name");
                        return 2;
                    }
                }
            }
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value if spec.is_none() => spec = Some(value.to_string()),
            value => {
                eprintln!("lt: unexpected argument `{value}`");
                return 2;
            }
        }
        index += 1;
    }
    let Some(spec) = spec else {
        eprintln!("lt: `yank` needs `<package>@<version>`");
        return 2;
    };
    let Some((package, version)) = spec.split_once('@') else {
        eprintln!("lt: `yank` needs `<package>@<version>`");
        return 2;
    };
    if package.is_empty() || version.is_empty() || version.contains('@') {
        eprintln!("lt: `yank` needs `<package>@<version>`");
        return 2;
    }
    let root = cwd_project_root();
    let mut manager = Manager::new(&root, Mode::Update);
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    match manager.yank(package, version, registry.as_deref(), true) {
        Ok(()) => {
            println!("yanked {package}@{version}");
            0
        }
        Err(error) => {
            eprintln!("lt: {error}");
            1
        }
    }
}

fn cwd_project_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    project_root(&[cwd.join("__lt__.lt")])
}

fn cmd_playground(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut root = PathBuf::from("playground");
    let mut out = PathBuf::from("out/corpus.json");
    let mut allow_stale = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                match args.get(index) {
                    Some(value) => root = PathBuf::from(value),
                    None => {
                        eprintln!("lt: `--root` needs a directory");
                        return 2;
                    }
                }
            }
            "--out" => {
                index += 1;
                match args.get(index) {
                    Some(value) => out = PathBuf::from(value),
                    None => {
                        eprintln!("lt: `--out` needs a file");
                        return 2;
                    }
                }
            }
            "--allow-stale" => allow_stale = true,
            flag => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
        }
        index += 1;
    }

    let start = if root.is_absolute() {
        root.clone()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(&root)
    };
    let manifest_root = {
        let mut directory = normalize(start);
        let mut found = None;
        loop {
            if directory.join("lt.toml").is_file() {
                found = Some(directory.clone());
                break;
            }
            if !directory.pop() {
                break;
            }
        }
        found
    };
    let manager_root = manifest_root.clone().unwrap_or_else(cwd_project_root);
    let manager = new_profile_manager(
        &manager_root,
        Mode::Locked,
        &profiles,
        "playground",
        &config_vars,
    );
    if let Some(error) = &manager.load_error {
        eprintln!("lt: {error}");
        return 1;
    }
    let config = lt_playground::Config {
        api_boundary: manager.manifest.api.boundary,
    };
    match lt_playground::generate_with_config(
        &lt_playground::Options {
            root,
            out,
            allow_stale,
        },
        &config,
    ) {
        Ok(summary) => {
            println!(
                "playground: {} cases ({} diagnostics), {} features -> {}",
                summary.cases,
                summary.diagnostics,
                summary.features,
                summary.output.display()
            );
            if summary.stale_evidence {
                eprintln!("lt: evidence.json is stale; run scripts/playground.sh --refresh");
            }
            0
        }
        Err(error) => {
            eprintln!("lt: {error}");
            1
        }
    }
}

fn cmd_ast(inputs: &[String]) -> i32 {
    if inputs.is_empty() {
        eprintln!("lt: expected a path");
        return 2;
    }
    let mut failed = false;
    for input in inputs {
        let path = PathBuf::from(input);
        let src = match read_source(&path) {
            Ok(src) => src,
            Err(code) => return code,
        };
        let out = parse(&src);
        if !out.diagnostics.is_empty() {
            failed = true;
            report(&path, &src, &out.diagnostics);
            continue;
        }
        println!("{:#?}", out.file);
    }
    if failed {
        1
    } else {
        0
    }
}

fn cmd_fmt(args: &[String]) -> i32 {
    let mut check = false;
    let mut inputs: Vec<String> = Vec::new();
    for arg in args {
        if arg == "--check" {
            check = true;
        } else if arg.starts_with('-') {
            eprintln!("lt: unknown flag `{arg}`");
            return 2;
        } else {
            inputs.push(arg.clone());
        }
    }
    if inputs.is_empty() {
        eprintln!("lt: expected at least one path");
        return 2;
    }

    let paths = match collect_paths(&inputs) {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    if paths.is_empty() {
        eprintln!("lt: no .lt files found");
        return 2;
    }

    let mut failed = false;
    for path in &paths {
        let src = match read_source(path) {
            Ok(src) => src,
            Err(code) => return code,
        };

        let lexed = tokenize_full(&src);
        if !lexed.errors.is_empty() {
            failed = true;
            report(path, &src, &lexed.errors);
            continue;
        }

        let out = parse(&src);
        if !out.diagnostics.is_empty() {
            failed = true;
            report(path, &src, &out.diagnostics);
            continue;
        }

        let formatted = match format_file_with_comments(&out.file, &src, &lexed.comments) {
            Ok(text) => text,
            Err(error) => {
                eprintln!(
                    "error: {}\n  --> {}:{}:{}",
                    error.message,
                    path.display(),
                    error.line,
                    error.col
                );
                failed = true;
                continue;
            }
        };
        if check {
            if src != formatted {
                eprintln!("would reformat {}", path.display());
                failed = true;
            }
        } else if src != formatted {
            if let Err(error) = std::fs::write(path, &formatted) {
                eprintln!("lt: {}: {error}", path.display());
                failed = true;
            } else {
                println!("formatted {}", path.display());
            }
        }
    }

    if failed {
        1
    } else {
        0
    }
}

fn cmd_migrate(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let mut write = false;
    let mut split = false;
    let mut inputs: Vec<String> = Vec::new();
    for arg in &args {
        match arg.as_str() {
            "--write" => write = true,
            "--split" => split = true,
            flag if flag.starts_with('-') => {
                eprintln!("lt: unknown flag `{flag}`");
                return 2;
            }
            value => inputs.push(value.to_string()),
        }
    }
    if inputs.is_empty() {
        inputs.push(".".to_string());
    }
    let mut paths = match collect_paths(&inputs) {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    paths.retain(|path| {
        !path.components().any(|component| {
            matches!(
                component.as_os_str().to_str(),
                Some("target" | "out" | "vendor" | ".git")
            )
        })
    });
    if paths.is_empty() {
        eprintln!("lt: no .lt files found");
        return 2;
    }
    let mut root = project_root(&paths);
    if !root.join("lt.toml").is_file() {
        root = cwd_project_root();
    }
    let manifest_path = if root == Path::new(".") {
        PathBuf::from("lt.toml")
    } else {
        root.join("lt.toml")
    };
    let base_manifest = if manifest_path.is_file() {
        match lt_pkg::Manifest::load(&manifest_path) {
            Ok(manifest) => manifest,
            Err(error) => {
                eprintln!("lt: {error}");
                return 1;
            }
        }
    } else {
        lt_pkg::Manifest::default()
    };
    let local_dir = normalize(if root == Path::new(".") {
        PathBuf::from(".")
    } else {
        root.clone()
    });
    let workspace_root = find_workspace_root(&local_dir);
    let is_member = workspace_root
        .as_ref()
        .is_some_and(|candidate| normalize(candidate.clone()) != normalize(local_dir.clone()));
    let (root_dir, root_manifest, default_profile) = if is_member {
        let root_dir = workspace_root.expect("member has workspace root");
        if let Some(default) = base_manifest.default_profile() {
            eprintln!(
                "{}: workspace member manifests must not set `[profile] default` (`{default}`); only the workspace root may set a default project profile",
                manifest_path.display()
            );
            return 1;
        }
        let root_manifest = match lt_pkg::Manifest::load(&root_dir.join("lt.toml")) {
            Ok(manifest) => manifest,
            Err(error) => {
                eprintln!("lt: {error}");
                return 1;
            }
        };
        let default = root_manifest.default_profile().map(str::to_string);
        (root_dir, root_manifest, default)
    } else {
        let root_dir = workspace_root.unwrap_or_else(|| normalize(local_dir.clone()));
        let default = base_manifest.default_profile().map(str::to_string);
        (root_dir, base_manifest.clone(), default)
    };
    let selected = match resolve_profile_selection(
        &profiles,
        env_profile().as_deref(),
        default_profile.as_deref(),
    ) {
        Ok(selected) => selected,
        Err(error) => {
            eprintln!("lt: {error}");
            return 1;
        }
    };
    let known = match workspace_profile_names(&root_dir, &root_manifest, &local_dir, &base_manifest)
    {
        Ok(names) => names,
        Err(error) => {
            eprintln!("lt: {error}");
            return 1;
        }
    };
    if let Err(error) = validate_workspace_default_profile(&known, default_profile.as_deref()) {
        eprintln!("lt: {error}");
        return 1;
    }
    for name in &selected {
        if !known.contains(name) {
            let suffix = if known.is_empty() {
                "no project profiles are defined".to_string()
            } else {
                format!(
                    "defined project profiles: {}",
                    known.iter().cloned().collect::<Vec<_>>().join(", ")
                )
            };
            eprintln!("unknown project profile `{name}` ({suffix})");
            return 1;
        }
    }
    let workspace_manager = lt_pkg::Manager::new_with_profiles_and_config(
        &local_dir,
        Mode::Locked,
        &selected,
        "migrate",
        &config_vars,
    );
    if let Some(error) = workspace_manager.manifest_error() {
        eprintln!("lt: {error}");
        return 1;
    }
    let mut effective_cache: BTreeMap<PathBuf, Manifest> = BTreeMap::new();
    let mut base_manifests: BTreeMap<PathBuf, Manifest> = BTreeMap::new();
    let mut base_before: BTreeMap<PathBuf, BTreeMap<String, lt_pkg::DepSpec>> = BTreeMap::new();
    let mut writes: Vec<(PathBuf, String)> = Vec::new();
    let mut removals: Vec<PathBuf> = Vec::new();
    for path in &paths {
        let mut owning = normalize(project_root(std::slice::from_ref(path)));
        let owning_manifest = if owning == Path::new(".") {
            PathBuf::from("lt.toml")
        } else {
            owning.join("lt.toml")
        };
        if !owning_manifest.is_file() {
            owning = local_dir.clone();
        }
        if !base_manifests.contains_key(&owning) {
            let manifest_file = if owning == Path::new(".") {
                PathBuf::from("lt.toml")
            } else {
                owning.join("lt.toml")
            };
            let base_doc = if manifest_file.is_file() {
                match lt_pkg::Manifest::load(&manifest_file) {
                    Ok(manifest) => manifest,
                    Err(error) => {
                        eprintln!("lt: {error}");
                        return 1;
                    }
                }
            } else {
                lt_pkg::Manifest::default()
            };
            base_before.insert(owning.clone(), base_doc.dependencies.clone());
            base_manifests.insert(owning.clone(), base_doc);
        }
        if !effective_cache.contains_key(&owning) {
            let effective =
                if let Some(manifest) = workspace_manager.workspace_manifest_for_dir(&owning) {
                    manifest
                } else {
                    let base_doc = base_manifests.get(&owning).expect("base manifest exists");
                    let selected_here: Vec<String> = selected
                        .iter()
                        .filter(|name| base_doc.profile_names().contains(&name.as_str()))
                        .cloned()
                        .collect();
                    let owning_abs = if owning.is_absolute() {
                        owning.clone()
                    } else {
                        std::env::current_dir()
                            .unwrap_or_else(|_| PathBuf::from("."))
                            .join(&owning)
                    };
                    let context = lt_pkg::ConfigContext::new(
                        "migrate",
                        &selected,
                        &owning_abs.display().to_string(),
                        &config_vars,
                    );
                    match base_doc.effective_with_profiles_and_context(&selected_here, &context) {
                        Ok(manifest) => manifest,
                        Err(error) => {
                            eprintln!("lt: {error}");
                            return 1;
                        }
                    }
                };
            effective_cache.insert(owning.clone(), effective);
        }
        let manifest_for_file = effective_cache
            .get_mut(&owning)
            .expect("effective manifest");
        let before = manifest_for_file.dependencies.clone();
        match migrate_file(path, split, manifest_for_file) {
            Ok(result) => {
                if result.remove_original {
                    removals.push(path.clone());
                }
                writes.extend(result.writes);
            }
            Err(error) => {
                eprintln!("lt: {error}");
                return 1;
            }
        }
        let added: Vec<(String, lt_pkg::DepSpec)> = manifest_for_file
            .dependencies
            .iter()
            .filter(|(key, _)| !before.contains_key(*key))
            .map(|(key, spec)| (key.clone(), spec.clone()))
            .collect();
        if let Some(base_doc) = base_manifests.get_mut(&owning) {
            for (key, spec) in added {
                base_doc.dependencies.insert(key, spec);
            }
        }
    }
    let changed_manifests: Vec<(PathBuf, Manifest)> = base_manifests
        .into_iter()
        .filter(|(dir, manifest)| {
            base_before
                .get(dir)
                .is_some_and(|before| before != &manifest.dependencies)
        })
        .map(|(dir, manifest)| {
            let path = if dir == Path::new(".") {
                PathBuf::from("lt.toml")
            } else {
                dir.join("lt.toml")
            };
            (path, manifest)
        })
        .collect();
    let dependencies_changed = !changed_manifests.is_empty();
    if writes.is_empty() && removals.is_empty() && !dependencies_changed {
        println!("nothing to migrate");
        return 0;
    }
    for (path, _) in &writes {
        println!("{}", path.display());
    }
    for path in &removals {
        println!("remove {}", path.display());
    }
    if dependencies_changed {
        for (path, _) in &changed_manifests {
            println!("{}", path.display());
        }
    }
    if !write {
        println!("dry run; pass --write to apply");
        return 0;
    }

    for (path, source) in &writes {
        if let Some(parent) = path.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!("lt: {}: {error}", parent.display());
                return 1;
            }
        }
        if let Err(error) = std::fs::write(path, source) {
            eprintln!("lt: {}: {error}", path.display());
            return 1;
        }
    }
    for path in &removals {
        if let Err(error) = std::fs::remove_file(path) {
            eprintln!("lt: {}: {error}", path.display());
            return 1;
        }
    }
    if dependencies_changed {
        for (path, manifest) in &changed_manifests {
            if let Err(error) = manifest.save(path) {
                eprintln!("lt: {error}");
                return 1;
            }
        }
    }
    println!("migrated {} file(s)", writes.len());
    0
}

struct Migration {
    writes: Vec<(PathBuf, String)>,
    remove_original: bool,
}

fn migrate_file(
    path: &Path,
    split: bool,
    manifest: &mut lt_pkg::Manifest,
) -> Result<Migration, String> {
    let source =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let parsed = parse(&source);
    let file = if parsed.diagnostics.is_empty() {
        parsed.file
    } else {
        match legacy_migration_file(&source) {
            Some(file) => file,
            None => {
                return Err(format!(
                    "{}: cannot migrate a file with syntax errors",
                    path.display()
                ));
            }
        }
    };
    if file.packages.len() > 1 && split {
        return migrate_multi_package(path, &source, &file, manifest);
    }
    if file.packages.is_empty() {
        return Ok(Migration {
            writes: Vec::new(),
            remove_original: false,
        });
    }
    let migrated = migrate_to_v5(path, &source, &file, manifest)?;
    let reparsed = parse(&migrated);
    if !reparsed.diagnostics.is_empty() {
        return Err(format!(
            "{}: cannot migrate a file with syntax errors",
            path.display()
        ));
    }
    if migrated == source {
        return Ok(Migration {
            writes: Vec::new(),
            remove_original: false,
        });
    }
    Ok(Migration {
        writes: vec![(path.to_path_buf(), migrated)],
        remove_original: false,
    })
}

/// Rewrite v3 file-level, path-based imports into package-scoped imports
/// rendered in v5 source-first syntax. `--split` still splits packages into
/// separate files.
fn migrate_to_v5(
    path: &Path,
    source: &str,
    file: &lt_syntax::File,
    manifest: &mut lt_pkg::Manifest,
) -> Result<String, String> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut removed: Vec<lt_syntax::Span> = Vec::new();

    for import in file.imports.iter() {
        let span = import.group_span.unwrap_or(import.span);
        if removed
            .iter()
            .any(|seen| seen.start == span.start && seen.end == span.end)
        {
            continue;
        }
        removed.push(span);
        let (start, end) = line_bounds(source, span);
        edits.push((start, end, String::new()));
    }

    for package in &file.packages {
        let slice = &source[package.span.start..package.span.end];
        let used = import_names_in(slice);
        let mut lines = Vec::new();
        let mut reexports: Vec<String> = Vec::new();
        for import in &file.imports {
            // Resolve/validate every legacy import first: a URL import also
            // records its dependency in the manifest.
            let (from, _) = legacy_target(import, manifest)?;
            let keep = used.contains(import.binding())
                || import
                    .items
                    .iter()
                    .any(|item| item.is_export || used.contains(item.binding()));
            if !keep {
                continue;
            }
            for item in &import.items {
                if item.is_export {
                    let binding = item.binding().to_string();
                    if !reexports.contains(&binding) {
                        reexports.push(binding);
                    }
                }
            }
            lines.push(render_import_decl(import, from.as_deref()));
        }
        if lines.is_empty() {
            continue;
        }
        let block = &source[package.span.start..package.span.end];
        let Some(offset) = block.find('{') else {
            return Err(format!(
                "{}: cannot locate the package body for `{}`",
                path.display(),
                package.name
            ));
        };
        let at = package.span.start + offset + 1;
        let mut text = String::new();
        for line in lines {
            text.push_str("\n  ");
            text.push_str(&line);
        }
        text.push('\n');
        edits.push((at, at, text));
        if !reexports.is_empty() {
            let end = package.span.end.min(source.len());
            let close_index = source[..end].rfind('}').unwrap_or(end);
            let close_line_start = source[..close_index]
                .rfind('\n')
                .map(|index| index + 1)
                .unwrap_or(close_index);
            let prefix = &source[close_line_start..close_index];
            let expose = format!("  expose {{ {} }}", reexports.join(", "));
            if prefix.trim().is_empty() {
                edits.push((
                    close_line_start,
                    close_line_start,
                    format!("{prefix}{expose}\n"),
                ));
            } else {
                edits.push((close_index, close_index, format!(" {expose} ")));
            }
        }
    }

    if edits.is_empty() {
        return Ok(source.to_string());
    }
    Ok(apply_edits(source, edits))
}

/// Which dependency key a legacy import belongs to, if any.
fn legacy_target(
    import: &lt_syntax::ImportDecl,
    manifest: &mut lt_pkg::Manifest,
) -> Result<(Option<String>, String), String> {
    if let Some(from) = &import.from {
        return Ok((Some(from.clone()), import.package.clone()));
    }
    if !import.path.is_empty() {
        if import.path.starts_with("./") || import.path.starts_with("../") {
            return Ok((None, import.package.clone()));
        }
        if !import
            .path
            .starts_with("https://raw.githubusercontent.com/")
        {
            let key = import.path.split('/').next().unwrap_or_default();
            if !key.is_empty() && manifest.dependencies.contains_key(key) {
                return Ok((Some(key.to_string()), import.package.clone()));
            }
        }
        let specifier = migrate_specifier(&import.path, manifest)?;
        let key = specifier.split('/').next().unwrap_or_default().to_string();
        if key.is_empty() {
            return Err(format!("cannot migrate import path `{}`", import.path));
        }
        return Ok((Some(key), import.package.clone()));
    }
    Ok((import.from.clone(), import.package.clone()))
}

fn migrate_multi_package(
    path: &Path,
    source: &str,
    file: &lt_syntax::File,
    manifest: &mut lt_pkg::Manifest,
) -> Result<Migration, String> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    let mut writes: Vec<(PathBuf, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();

    // Bytes outside the package spans (license headers, comments between
    // packages, trailing notes) must survive the split. Assign each gap to the
    // package that follows it, and the tail to the last package. File-level
    // imports are dropped here because they are re-rendered per package.
    let mut import_spans: Vec<lt_syntax::Span> = file
        .imports
        .iter()
        .map(|import| {
            let (start, end) = line_bounds(source, import.group_span.unwrap_or(import.span));
            lt_syntax::Span::new(start, end)
        })
        .collect();
    import_spans.sort_by_key(|span| span.start);
    import_spans.dedup();
    let trivia = |start: usize, end: usize| -> String {
        let mut text = String::new();
        let mut cursor = start;
        for span in &import_spans {
            if span.end <= start || span.start >= end {
                continue;
            }
            let from = span.start.max(start);
            let to = span.end.min(end);
            if from > cursor {
                text.push_str(&source[cursor..from]);
            }
            cursor = cursor.max(to);
        }
        if cursor < end {
            text.push_str(&source[cursor..end]);
        }
        text
    };

    for (index, package) in file.packages.iter().enumerate() {
        if names.contains(&package.name) {
            return Err(format!(
                "{}: package `{}` is declared more than once",
                path.display(),
                package.name
            ));
        }
        names.push(package.name.clone());

        let slice = &source[package.span.start..package.span.end];
        let used = import_names_in(slice);
        let mut lines = Vec::new();
        let mut reexports: Vec<String> = Vec::new();
        for import in &file.imports {
            let keep = used.contains(import.binding())
                || import
                    .items
                    .iter()
                    .any(|item| item.is_export || used.contains(item.binding()));
            if !keep {
                continue;
            }
            for item in &import.items {
                if item.is_export {
                    let binding = item.binding().to_string();
                    if !reexports.contains(&binding) {
                        reexports.push(binding);
                    }
                }
            }
            let (from, _) = legacy_target(import, manifest)?;
            lines.push(render_import_decl(import, from.as_deref()));
        }
        let block = &source[package.span.start..package.span.end];
        let Some(offset) = block.find('{') else {
            return Err(format!(
                "{}: cannot locate the package body for `{}`",
                path.display(),
                package.name
            ));
        };
        let mut out = String::new();
        let gap_start = if index == 0 {
            0
        } else {
            file.packages[index - 1].span.end
        };
        let prefix = trivia(gap_start, package.span.start);
        let prefix = prefix.trim();
        if !prefix.is_empty() {
            out.push_str(prefix);
            out.push('\n');
        }
        let (head, tail) = slice.split_at(offset + 1);
        out.push_str(head);
        for line in &lines {
            out.push_str("\n  ");
            out.push_str(line);
        }
        if !lines.is_empty() {
            out.push('\n');
        }
        let mut tail = tail.to_string();
        if !reexports.is_empty() {
            if let Some(close) = tail.rfind('}') {
                let line_start = tail[..close]
                    .rfind('\n')
                    .map(|index| index + 1)
                    .unwrap_or(close);
                let prefix = &tail[line_start..close];
                if prefix.trim().is_empty() {
                    let insert = format!("{prefix}  expose {{ {} }}\n", reexports.join(", "));
                    tail.insert_str(line_start, &insert);
                } else {
                    tail.insert_str(close, &format!(" expose {{ {} }} ", reexports.join(", ")));
                }
            }
        }
        out.push_str(&tail);
        out.push('\n');
        if index + 1 == file.packages.len() {
            let tail = trivia(package.span.end, source.len());
            let tail = tail.trim();
            if !tail.is_empty() {
                out.push('\n');
                out.push_str(tail);
                out.push('\n');
            }
        }

        let target = directory.join(format!("{}.lt", package.name));
        if target != path && target.exists() {
            return Err(format!(
                "{}: cannot split package `{}`; `{}` already exists",
                path.display(),
                package.name,
                target.display()
            ));
        }
        let parsed = parse(&out);
        if !parsed.diagnostics.is_empty() {
            return Err(format!(
                "{}: cannot migrate a package split with syntax errors",
                target.display()
            ));
        }
        let migrated = migrate_to_v5(&target, &out, &parsed.file, manifest)?;
        writes.push((target, migrated));
    }

    let original_stem = path.file_stem().and_then(|stem| stem.to_str());
    let remove_original = !writes
        .iter()
        .any(|(target, _)| Some(target.as_path()) == Some(path))
        && original_stem.is_some();
    Ok(Migration {
        writes,
        remove_original,
    })
}

fn migrate_specifier(specifier: &str, manifest: &mut lt_pkg::Manifest) -> Result<String, String> {
    if specifier.starts_with("./") || specifier.starts_with("../") {
        return Ok(specifier.trim_end_matches(".lt").to_string());
    }
    let rest = specifier
        .strip_prefix("https://raw.githubusercontent.com/")
        .ok_or_else(|| {
            format!(
                "cannot migrate `{specifier}`; only local paths and GitHub raw URLs are supported"
            )
        })?;
    let mut parts = rest.splitn(4, '/');
    let (Some(owner), Some(repo), Some(reference), Some(file)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(format!("cannot migrate malformed URL `{specifier}`"));
    };
    if !(is_commitish(reference) || looks_like_version(reference)) {
        return Err(format!(
            "cannot migrate `{specifier}`: ref `{reference}` is not a tag or commit; update the manifest by hand"
        ));
    }
    let git = format!("https://github.com/{owner}/{repo}");
    if let Some((key, spec)) = manifest
        .dependencies
        .iter()
        .find(|(_, spec)| spec.git.as_deref() == Some(git.as_str()))
    {
        if spec.version.as_deref() != Some(reference) {
            return Err(format!(
                "cannot migrate `{specifier}`: `{git}` is already pinned to `{}` as `{key}`",
                spec.version.as_deref().unwrap_or("*")
            ));
        }
    }
    let key = match manifest.dependencies.iter().find(|(_, spec)| {
        spec.git.as_deref() == Some(git.as_str()) && spec.version.as_deref() == Some(reference)
    }) {
        Some((key, _)) => key.clone(),
        None => {
            let key = dependency_key(repo);
            if let Some(existing) = manifest.dependencies.get(&key) {
                return Err(format!(
                    "cannot migrate `{specifier}`: key `{key}` is already used by `{}`",
                    existing.git.as_deref().unwrap_or("another dependency")
                ));
            }
            manifest.dependencies.insert(
                key.clone(),
                lt_pkg::DepSpec {
                    git: Some(git),
                    path: None,
                    registry: None,
                    version: Some(reference.to_string()),
                    root: None,
                },
            );
            key
        }
    };
    Ok(format!("{key}/{}", file.trim_end_matches(".lt")))
}

fn dependency_key(repo: &str) -> String {
    let mut out = String::new();
    for ch in repo.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() || !out.starts_with(|ch: char| ch.is_ascii_lowercase()) {
        format!("dep_{out}")
    } else {
        out
    }
}

fn looks_like_version(value: &str) -> bool {
    let value = value.trim_start_matches('v');
    !value.is_empty()
        && value.matches('.').count() >= 1
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()))
}

fn is_commitish(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn line_bounds(source: &str, span: lt_syntax::Span) -> (usize, usize) {
    let start = source[..span.start]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let end = source[span.end..]
        .find('\n')
        .map(|index| span.end + index + 1)
        .unwrap_or(source.len());
    (start, end)
}

fn apply_edits(source: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
    let mut out = source.to_string();
    for (start, end, text) in edits {
        out.replace_range(start..end, &text);
    }
    out
}

/// Render a migrated import in v6 source-first syntax:
/// `package [as binding] [{ item [as alias], ... }] :: use ["key"]`.
fn render_import_decl(import: &lt_syntax::ImportDecl, dependency: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str(&import.package);
    if let Some(alias) = &import.alias {
        out.push_str(" as ");
        out.push_str(alias);
    }
    if !import.items.is_empty() {
        let items: Vec<String> = import
            .items
            .iter()
            .map(|item| {
                let mut text = String::new();
                text.push_str(&item.name);
                if let Some(alias) = &item.alias {
                    text.push_str(" as ");
                    text.push_str(alias);
                }
                text
            })
            .collect();
        out.push_str(" { ");
        out.push_str(&items.join(", "));
        out.push_str(" }");
    }
    out.push_str(" :: use");
    if let Some(dependency) = dependency {
        out.push_str(" \"");
        out.push_str(dependency);
        out.push('"');
    }
    out
}

/// Legacy v3 prefix `export import` applies to every listed item; v5 spells
/// `export` per item.
fn export_items(items: Vec<lt_syntax::ImportItem>, is_export: bool) -> Vec<lt_syntax::ImportItem> {
    items
        .into_iter()
        .map(|mut item| {
            item.is_export = is_export;
            item
        })
        .collect()
}

/// Read the legacy v3 top-level imports and package headers that `lt migrate`
/// rewrites. The current parser intentionally has no old-syntax mode, so this
/// minimal extractor only recovers what migration needs: imports and package
/// spans. It returns `None` for files that are not legacy-shaped.
fn legacy_migration_file(source: &str) -> Option<lt_syntax::File> {
    use lt_syntax::{ImportDecl, ImportItem, PackageDecl, Span, Token, TokenKind};

    fn name_of(token: &Token) -> Option<String> {
        match &token.kind {
            TokenKind::Ident(name) => Some(name.clone()),
            kind if kind.is_keyword() => Some(kind.spelling().to_string()),
            _ => None,
        }
    }

    fn matching(
        tokens: &[Token],
        start: usize,
        open: TokenKind,
        close: TokenKind,
    ) -> Option<usize> {
        let mut depth = 0usize;
        for (index, token) in tokens.iter().enumerate().skip(start) {
            if std::mem::discriminant(&token.kind) == std::mem::discriminant(&open) {
                depth += 1;
            } else if std::mem::discriminant(&token.kind) == std::mem::discriminant(&close) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
            }
        }
        None
    }

    fn is_as(token: &Token) -> bool {
        matches!(&token.kind, TokenKind::Ident(name) if name == "as")
    }

    struct Entry {
        package: String,
        alias: Option<String>,
        items: Vec<ImportItem>,
        from: Option<String>,
        path: String,
        start: usize,
        end: usize,
        next: usize,
    }

    fn parse_entry(tokens: &[Token], mut pos: usize, limit: usize) -> Option<Entry> {
        if pos >= limit {
            return None;
        }
        let start = tokens[pos].span.start;
        let package = name_of(&tokens[pos])?;
        pos += 1;
        let mut alias = None;
        if pos < limit && is_as(&tokens[pos]) {
            pos += 1;
            if pos >= limit {
                return None;
            }
            alias = Some(name_of(&tokens[pos])?);
            pos += 1;
        }
        let mut items = Vec::new();
        if pos < limit && matches!(tokens[pos].kind, TokenKind::LBrace) {
            let close = matching(tokens, pos, TokenKind::LBrace, TokenKind::RBrace)?;
            if close >= limit {
                return None;
            }
            pos += 1;
            while pos < close {
                if matches!(tokens[pos].kind, TokenKind::Comma) {
                    pos += 1;
                    continue;
                }
                let name_start = tokens[pos].span.start;
                let name = name_of(&tokens[pos])?;
                pos += 1;
                let mut item_alias = None;
                let mut item_end = tokens[pos - 1].span.end;
                if pos < close && is_as(&tokens[pos]) {
                    pos += 1;
                    if pos >= close {
                        return None;
                    }
                    item_alias = Some(name_of(&tokens[pos])?);
                    item_end = tokens[pos].span.end;
                    pos += 1;
                }
                items.push(ImportItem {
                    name,
                    alias: item_alias,
                    is_export: false,
                    span: Span::new(name_start, item_end),
                });
            }
            pos = close + 1;
        }
        let mut from = None;
        let mut path = String::new();
        let is_from = pos < limit && name_of(&tokens[pos]).as_deref() == Some("from");
        if is_from {
            pos += 1;
            if pos >= limit {
                return None;
            }
            match &tokens[pos].kind {
                TokenKind::Str(value) => from = Some(value.clone()),
                _ => return None,
            }
            pos += 1;
        } else if pos < limit {
            if let TokenKind::Str(value) = &tokens[pos].kind {
                path = value.clone();
                pos += 1;
            }
        }
        let end = tokens[pos - 1].span.end;
        Some(Entry {
            package,
            alias,
            items,
            from,
            path,
            start,
            end,
            next: pos,
        })
    }

    let (tokens, _) = lt_syntax::tokenize(source);
    let mut imports = Vec::new();
    let mut packages = Vec::new();
    let mut saw_legacy = false;
    let mut index = 0usize;
    while index < tokens.len() && !matches!(tokens[index].kind, TokenKind::Eof) {
        // New package header: `name :: package { … }`.
        if index + 3 < tokens.len()
            && matches!(tokens[index].kind, TokenKind::Ident(_))
            && matches!(tokens[index + 1].kind, TokenKind::ColonColon)
            && matches!(tokens[index + 2].kind, TokenKind::Package)
            && matches!(tokens[index + 3].kind, TokenKind::LBrace)
        {
            if let Some(name) = name_of(&tokens[index]) {
                let close = matching(&tokens, index + 3, TokenKind::LBrace, TokenKind::RBrace)?;
                packages.push(PackageDecl {
                    name,
                    kind: lt_syntax::PackageKind::Package,
                    imports: Vec::new(),
                    items: Vec::new(),
                    exposures: Vec::new(),
                    span: Span::new(tokens[index].span.start, tokens[close].span.end),
                });
                index = close + 1;
                continue;
            }
        }
        // Old package header: `package name { … }`.
        if matches!(tokens[index].kind, TokenKind::Package)
            && index + 2 < tokens.len()
            && matches!(tokens[index + 2].kind, TokenKind::LBrace)
        {
            if let Some(name) = name_of(&tokens[index + 1]) {
                saw_legacy = true;
                let close = matching(&tokens, index + 2, TokenKind::LBrace, TokenKind::RBrace)?;
                packages.push(PackageDecl {
                    name,
                    kind: lt_syntax::PackageKind::Package,
                    imports: Vec::new(),
                    items: Vec::new(),
                    exposures: Vec::new(),
                    span: Span::new(tokens[index].span.start, tokens[close].span.end),
                });
                index = close + 1;
                continue;
            }
        }
        // Top-level legacy import: `[export] import …`.
        let is_export = matches!(&tokens[index].kind, TokenKind::Ident(name) if name == "export");
        let import_index = if is_export { index + 1 } else { index };
        if import_index < tokens.len()
            && matches!(&tokens[import_index].kind, TokenKind::Ident(name) if name == "import")
        {
            saw_legacy = true;
            let prefix_start = tokens[index].span.start;
            let mut pos = import_index + 1;
            if pos < tokens.len() && matches!(tokens[pos].kind, TokenKind::LParen) {
                let close = matching(&tokens, pos, TokenKind::LParen, TokenKind::RParen)?;
                let group_span = Span::new(prefix_start, tokens[close].span.end);
                let mut entries = Vec::new();
                pos += 1;
                while pos < close {
                    if matches!(tokens[pos].kind, TokenKind::Comma) {
                        pos += 1;
                        continue;
                    }
                    let entry = parse_entry(&tokens, pos, close)?;
                    pos = entry.next;
                    entries.push(entry);
                }
                let group_size = entries.len();
                for entry in entries {
                    imports.push(ImportDecl {
                        package: entry.package,
                        alias: entry.alias,
                        items: export_items(entry.items, is_export),
                        from: entry.from,
                        path: entry.path,
                        group: Some(0),
                        group_span: Some(group_span),
                        group_size,
                        blank_before: false,
                        span: Span::new(entry.start, entry.end),
                    });
                }
                index = close + 1;
                continue;
            }
            let entry = parse_entry(&tokens, pos, tokens.len())?;
            imports.push(ImportDecl {
                package: entry.package,
                alias: entry.alias,
                items: export_items(entry.items, is_export),
                from: entry.from,
                path: entry.path,
                group: None,
                group_span: None,
                group_size: 0,
                blank_before: false,
                span: Span::new(prefix_start, entry.end),
            });
            index = entry.next;
            continue;
        }
        index += 1;
    }
    if !saw_legacy {
        return None;
    }
    Some(lt_syntax::File {
        imports,
        packages,
        span: Span::new(0, source.len()),
    })
}

fn import_names_in(slice: &str) -> std::collections::HashSet<String> {
    let (tokens, _) = lt_syntax::tokenize(slice);
    tokens
        .into_iter()
        .filter_map(|token| match token.kind {
            lt_syntax::TokenKind::Ident(name) => Some(name),
            kind if kind.is_keyword() => Some(kind.spelling().to_string()),
            _ => None,
        })
        .collect()
}

/* --- native package provider orchestration ----------------------------- */

#[derive(Debug, Clone)]
struct NativeTask {
    module_id: usize,
    id: NativePackageId,
    argv: Vec<String>,
    cwd: PathBuf,
}

fn native_identity(program: &lt_hir::Program, module_id: usize) -> NativePackageId {
    let module = &program.modules[module_id];
    let dependency = &program.dependencies[module.dependency];
    NativePackageId {
        dependency: if dependency.is_root {
            None
        } else {
            Some(dependency.key.clone())
        },
        package: module.name.clone(),
    }
}

fn root_project_packages(root: &Path) -> Vec<(String, bool)> {
    fn visit(
        dir: &Path,
        visited: &mut std::collections::HashSet<PathBuf>,
        out: &mut Vec<(String, bool)>,
    ) {
        let key = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        if !visited.insert(key) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if metadata.is_dir() {
                if matches!(name, ".git" | "target" | "out" | "node_modules" | "vendor") {
                    continue;
                }
                // A nested directory with its own manifest is a separate project
                // or path dependency, not part of the root project's packages.
                if path.join("lt.toml").is_file() {
                    continue;
                }
                visit(&path, visited, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("lt")
                && !lt_hir::is_config_lt_path(&path)
            {
                if let Ok(source) = std::fs::read_to_string(&path) {
                    let parsed = parse(&source);
                    for package in parsed.file.packages {
                        out.push((package.name.clone(), package.is_native()));
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut visited = std::collections::HashSet::new();
    visit(root, &mut visited, &mut out);
    out
}

fn validate_native_manifest(
    program: &lt_hir::Program,
    manager: &mut Manager,
) -> Result<(), String> {
    if manager.manifest.native.is_empty() {
        return Ok(());
    }
    let root_packages = root_project_packages(&manager.root);
    let keys: Vec<NativePackageId> = manager.manifest.native.keys().cloned().collect();
    for key in keys {
        if let Some(dependency) = &key.dependency {
            if !manager.manifest.dependencies.contains_key(dependency) {
                return Err(format!(
                    "[native] key `{key}` names unknown dependency `{dependency}`"
                ));
            }
            if let Some(module) =
                program.modules.iter().enumerate().find_map(|(id, module)| {
                    (native_identity(program, id) == key).then_some(module)
                })
            {
                if !module.is_native {
                    return Err(format!(
                        "[native] key `{key}` names a package that is not declared `native`"
                    ));
                }
                continue;
            }
            // The dependency package may not be imported by this entry, so
            // resolve the dependency manifest and check its declared packages.
            let from = manager.root.clone();
            let resolved =
                <Manager as lt_hir::DependencyResolver>::resolve(manager, &from, dependency)?;
            let dep_packages = root_project_packages(&resolved.root);
            match dep_packages.iter().find(|(name, _)| name == &key.package) {
                None => {
                    return Err(format!(
                        "[native] key `{key}` does not name a native package in dependency `{dependency}`"
                    ))
                }
                Some((_, false)) => {
                    return Err(format!(
                        "[native] key `{key}` names a package that is not declared `native`"
                    ))
                }
                Some((_, true)) => {}
            }
            continue;
        }
        match root_packages.iter().find(|(name, _)| name == &key.package) {
            None => {
                return Err(format!(
                    "[native] key `{key}` does not name a native package in this project"
                ))
            }
            Some((_, false)) => {
                return Err(format!(
                    "[native] key `{key}` names a package that is not declared `native`"
                ))
            }
            Some((_, true)) => {}
        }
    }
    Ok(())
}

fn topological_modules(program: &lt_hir::Program) -> Vec<usize> {
    fn visit(module: usize, program: &lt_hir::Program, seen: &mut [bool], order: &mut Vec<usize>) {
        if module >= program.modules.len() || seen[module] {
            return;
        }
        seen[module] = true;
        for import in &program.modules[module].imports {
            visit(import.module, program, seen, order);
        }
        order.push(module);
    }
    let mut seen = vec![false; program.modules.len()];
    let mut order = Vec::new();
    for module in 0..program.modules.len() {
        visit(module, program, &mut seen, &mut order);
    }
    order
}

fn native_tasks(
    target: &str,
    checked: &lt_hir::CheckOutput,
    manager: &mut Manager,
) -> Result<Vec<NativeTask>, String> {
    validate_native_manifest(&checked.program, manager)?;
    let mut tasks = Vec::new();
    for module_id in topological_modules(&checked.program) {
        let module = &checked.program.modules[module_id];
        if !module.is_native || !module.needs_provider() {
            continue;
        }
        let id = native_identity(&checked.program, module_id);
        let Some(command) = manager.manifest.provider_command(&id, target) else {
            if id
                .dependency
                .as_deref()
                .is_some_and(|dependency| dependency.contains('/'))
            {
                return Err(format!(
                    "native package `{id}` is from a transitive dependency; declare the dependency that provides it directly in the root lt.toml so its provider can be configured for target `{target}`"
                ));
            }
            return Err(format!(
                "native package `{id}` has no provider for target `{target}`; add `[native.\"{id}\"] {target} = [\"...\"]` to lt.toml"
            ));
        };
        let cwd = match command.cwd {
            NativeCwd::Root => manager.root.clone(),
            NativeCwd::Dependency => checked.program.dependencies[module.dependency].root.clone(),
        };
        tasks.push(NativeTask {
            module_id,
            id,
            argv: command.argv.clone(),
            cwd,
        });
    }
    Ok(tasks)
}

fn native_module_file(target: &str, module_name: &str) -> String {
    match target {
        "ts" => format!("src/{module_name}.ts"),
        "py" => format!("gen/{module_name}.py"),
        "go" => format!(
            "gen/{module_name}/{}.go",
            module_name.rsplit('/').next().unwrap_or(module_name)
        ),
        "rs" => "src/lib.rs".to_string(),
        "c" => "lt_api.h".to_string(),
        _ => String::new(),
    }
}

fn native_package_dir(target: &str, module_name: &str) -> String {
    match target {
        "ts" | "py" => {
            let file = native_module_file(target, module_name);
            Path::new(&file)
                .parent()
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default()
        }
        "go" | "c" => format!("gen/{module_name}"),
        "rs" => "src".to_string(),
        _ => String::new(),
    }
}

fn native_import_module_path(
    target: &str,
    names: &[String],
    from_module: usize,
    to_module: usize,
) -> String {
    let from = &names[from_module];
    let to = &names[to_module];
    match target {
        "ts" => {
            let from_parts: Vec<&str> = from.split('/').collect();
            let to_parts: Vec<&str> = to.split('/').collect();
            let from_dir = &from_parts[..from_parts.len().saturating_sub(1)];
            let to_dir = &to_parts[..to_parts.len().saturating_sub(1)];
            let mut common = 0;
            while common < from_dir.len()
                && common < to_dir.len()
                && from_dir[common] == to_dir[common]
            {
                common += 1;
            }
            let mut out = String::from("./");
            for _ in common..from_dir.len() {
                out.push_str("../");
            }
            for segment in &to_dir[common..] {
                out.push_str(segment);
                out.push('/');
            }
            out.push_str(to_parts.last().copied().unwrap_or("index"));
            out
        }
        "py" => format!("gen.{}", to.replace('/', ".")),
        "go" => format!("linguatungga/gen/{to}"),
        "c" => {
            let package = lt_emit_c::package_name_of(to);
            format!("gen/{to}/{}.h", lt_emit_c::c_ident(&package))
        }
        "rs" => format!("crate::{}", lt_emit_rs::package_ident(to)),
        _ => String::new(),
    }
}

fn native_contract_type(
    target: &str,
    program: &IrProgram,
    module: &lt_ir::IrModule,
    ty: &Ty,
) -> String {
    match target {
        "ts" => lt_emit_ts::native_contract_type(program, module, ty),
        "py" => lt_emit_py::native_contract_type(program, module, ty),
        "go" => lt_emit_go::native_contract_type(program, module, ty),
        "c" => lt_emit_c::native_contract_type(program, module, ty),
        "rs" => lt_emit_rs::native_contract_type(program, module, ty),
        _ => ty.to_string(),
    }
}

fn native_decl_target_name(
    target: &str,
    program: &IrProgram,
    module: &lt_ir::IrModule,
    name: &str,
    is_api: bool,
    is_export: bool,
    kind: &str,
) -> String {
    match target {
        "ts" | "py" => {
            if is_api {
                name.to_string()
            } else if is_export {
                let slug: String = module
                    .name
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .chars()
                    .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
                    .collect();
                format!("_lt_{slug}_{name}")
            } else {
                name.to_string()
            }
        }
        "go" => match kind {
            "handle" => "any".to_string(),
            "enum" => "lt.Variant".to_string(),
            _ => {
                if is_api {
                    lt_emit_go::go::export_name(name)
                } else if is_export {
                    format!(
                        "Lt_{}{}",
                        lt_emit_go::go::module_label(program, module.id),
                        lt_emit_go::go::export_name(name)
                    )
                } else {
                    name.to_string()
                }
            }
        },
        "c" => lt_emit_c::named_base(
            module.name.rsplit('/').next().unwrap_or(&module.name),
            name,
            is_api,
        ),
        _ => name.to_string(),
    }
}

fn native_span(checked: &lt_hir::CheckOutput, module_id: usize, span: lt_syntax::Span) -> SpanInfo {
    let module = &checked.program.modules[module_id];
    let loc = line_col_at(&module.source, span.start);
    SpanInfo {
        file: module.path.display().to_string(),
        line: loc.line,
        column: loc.col,
    }
}

fn build_native_contract(
    target: &str,
    task: &NativeTask,
    ir: &IrProgram,
    checked: &lt_hir::CheckOutput,
    staging_abs: &Path,
    skeleton_files: Vec<ContractSkeletonFile>,
) -> Contract {
    let module = &ir.modules[task.module_id];
    let pkg_dir = native_package_dir(target, &module.name);
    let module_file = native_module_file(target, &module.name);
    let hir_module = &checked.program.modules[task.module_id];
    let (dependency_name, dependency_key) = match &task.id.dependency {
        Some(dependency) => (dependency.clone(), Some(dependency.clone())),
        None => ("root".to_string(), None),
    };

    let mut imports = Vec::new();
    for import in &hir_module.imports {
        let imported_hir = &checked.program.modules[import.module];
        let dep = &checked.program.dependencies[imported_hir.dependency];
        let alias = match target {
            "ts" | "py" | "go" => Some(format!("m{}", import.module)),
            _ => None,
        };
        imports.push(ContractImport {
            binding: import.binding.clone(),
            package: imported_hir.name.clone(),
            dependency: if dep.is_root {
                "root".to_string()
            } else {
                dep.key.clone()
            },
            target_module: native_import_module_path(
                target,
                &ir.names,
                task.module_id,
                import.module,
            ),
            alias,
            items: import
                .items
                .iter()
                .map(|item| ContractImportItem {
                    name: item.name.clone(),
                    binding: item.binding.clone(),
                    alias: item.alias.clone(),
                    is_export: item.is_export,
                })
                .collect(),
        });
    }

    let mut types = Vec::new();
    for handle in &module.handles {
        types.push(ContractType {
            kind: "handle".to_string(),
            name: handle.name.clone(),
            target_name: native_decl_target_name(
                target,
                ir,
                module,
                &handle.name,
                true,
                handle.is_export,
                "handle",
            ),
            generics: Vec::new(),
            is_export: handle.is_export,
            is_api: true,
        });
    }
    for strukt in &module.structs {
        types.push(ContractType {
            kind: "struct".to_string(),
            name: strukt.name.clone(),
            target_name: native_decl_target_name(
                target,
                ir,
                module,
                &strukt.name,
                strukt.is_api,
                strukt.is_export,
                "struct",
            ),
            generics: strukt.generics.clone(),
            is_export: strukt.is_export,
            is_api: strukt.is_api,
        });
    }
    for enumeration in &module.enums {
        types.push(ContractType {
            kind: "enum".to_string(),
            name: enumeration.name.clone(),
            target_name: native_decl_target_name(
                target,
                ir,
                module,
                &enumeration.name,
                enumeration.is_api,
                enumeration.is_export,
                "enum",
            ),
            generics: enumeration.generics.clone(),
            is_export: enumeration.is_export,
            is_api: enumeration.is_api,
        });
    }

    let mut functions = Vec::new();
    for function in module
        .functions
        .iter()
        .filter(|function| function.is_native)
    {
        let span = hir_module
            .functions
            .iter()
            .find(|info| info.name == function.name)
            .map(|info| native_span(checked, task.module_id, info.span))
            .unwrap_or_else(|| SpanInfo {
                file: hir_module.path.display().to_string(),
                line: 1,
                column: 1,
            });
        let params = function
            .params
            .iter()
            .map(|param| ContractParam {
                name: param.name.clone(),
                lt_type: param.ty.to_string(),
                target_type: native_contract_type(target, ir, module, &param.ty),
            })
            .collect();
        functions.push(ContractFunction {
            name: function.name.clone(),
            impl_name: module.native_fn_impl_name(&function.name),
            is_export: function.is_export,
            is_api: function.is_api,
            is_receiver: function.is_receiver,
            params,
            ret: ContractTypeRef {
                lt_type: function.ret.to_string(),
                target_type: native_contract_type(target, ir, module, &function.ret),
            },
            span,
        });
    }

    let mut bindings = Vec::new();
    for binding in module.bindings.iter().filter(|binding| binding.is_native) {
        let span = hir_module
            .bindings
            .iter()
            .find(|info| info.name == binding.name)
            .map(|info| native_span(checked, task.module_id, info.span))
            .unwrap_or_else(|| SpanInfo {
                file: hir_module.path.display().to_string(),
                line: 1,
                column: 1,
            });
        bindings.push(ContractBinding {
            name: binding.name.clone(),
            impl_name: module.native_binding_impl_name(&binding.name),
            is_export: binding.is_export,
            lt_type: binding.ty.to_string(),
            target_type: native_contract_type(target, ir, module, &binding.ty),
            span,
        });
    }

    Contract {
        protocol_version: native::PROTOCOL_VERSION,
        target: target.to_string(),
        package: ContractPackage {
            name: hir_module.name.clone(),
            dependency: dependency_name,
            dependency_key,
            is_root: task.id.dependency.is_none(),
            output_module: module.name.clone(),
            output_dir: pkg_dir.to_string(),
            module_file: module_file.to_string(),
        },
        staging_dir: staging_abs.display().to_string(),
        skeleton_files,
        imports,
        types,
        functions,
        bindings,
    }
}

fn native_diag_location(
    target: &str,
    checked: &lt_hir::CheckOutput,
    task: &NativeTask,
    item: Option<&str>,
) -> String {
    let _ = target;
    let module = &checked.program.modules[task.module_id];
    let span = item.and_then(|name| {
        module
            .functions
            .iter()
            .find(|function| function.name == name)
            .map(|function| function.span)
            .or_else(|| {
                module
                    .bindings
                    .iter()
                    .find(|binding| binding.name == name)
                    .map(|binding| binding.span)
            })
    });
    match span {
        Some(span) => {
            let loc = line_col_at(&module.source, span.start);
            format!("{}:{}:{}", module.path.display(), loc.line, loc.col)
        }
        None => format!("native package `{}`", task.id),
    }
}

fn normalize_go_output_path(relative: &Path) -> PathBuf {
    let mut relative = relative.to_path_buf();
    if relative.extension().and_then(|ext| ext.to_str()) == Some("go") {
        let rename = relative
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| name.starts_with('_') || name.starts_with('.'))
            .map(|name| {
                let trimmed = name.trim_start_matches(['_', '.']);
                if trimmed.is_empty() {
                    "module.go".to_string()
                } else {
                    trimmed.to_string()
                }
            });
        if let Some(renamed) = rename {
            relative.set_file_name(renamed);
        }
    }
    relative
}

fn write_output_files(out_dir: &Path, files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    for (relative, contents) in files {
        let relative = normalize_go_output_path(relative);
        let path = out_dir.join(&relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("out");
        let temp = path.with_file_name(format!(
            ".{file_name}.tmp-{}-{}",
            std::process::id(),
            files.len()
        ));
        std::fs::write(&temp, contents).map_err(|error| format!("{}: {error}", temp.display()))?;
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        std::fs::rename(&temp, &path).map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            format!("{}: {error}", path.display())
        })?;
    }
    Ok(())
}

fn emit_with_native(
    target: &str,
    ir: &mut IrProgram,
    checked: &lt_hir::CheckOutput,
    manager: &mut Manager,
    with_tests: bool,
    with_usage: bool,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let Some(initial) = emitted_files(target, ir, with_tests, with_usage, &[], false) else {
        return Err(format!("unknown target `{target}`"));
    };
    let tasks = native_tasks(target, checked, manager)?;
    if tasks.is_empty() {
        return Ok(initial
            .into_iter()
            .map(|(path, contents)| (path, contents.into_bytes()))
            .collect());
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "lt-native-{}-{}-{stamp}",
        std::process::id(),
        target
    ));
    std::fs::create_dir_all(&base).map_err(|error| format!("{}: {error}", base.display()))?;

    let outcome = emit_with_native_staged(
        target, ir, checked, with_tests, with_usage, &base, initial, tasks, false,
    );
    let _ = std::fs::remove_dir_all(&base);
    outcome
}

/// Emit a target for `lt call --target` using `base` for native-provider
/// staging and (for TypeScript) exporting every declaration so the runner can
/// reach private call targets.
pub(crate) fn emit_with_native_in_base(
    target: &str,
    ir: &mut IrProgram,
    checked: &lt_hir::CheckOutput,
    manager: &mut Manager,
    base: &Path,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let for_call = true;
    let Some(initial) = emitted_files(target, ir, false, false, &[], for_call) else {
        return Err(format!("unknown target `{target}`"));
    };
    let tasks = native_tasks(target, checked, manager)?;
    if tasks.is_empty() {
        return Ok(initial
            .into_iter()
            .map(|(path, contents)| (path, contents.into_bytes()))
            .collect());
    }
    emit_with_native_staged(
        target, ir, checked, false, false, base, initial, tasks, for_call,
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_with_native_staged(
    target: &str,
    ir: &mut IrProgram,
    checked: &lt_hir::CheckOutput,
    with_tests: bool,
    with_usage: bool,
    base: &Path,
    initial: Vec<(PathBuf, String)>,
    tasks: Vec<NativeTask>,
    for_call: bool,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let initial_map: BTreeMap<String, String> = initial
        .into_iter()
        .map(|(path, contents)| (path.to_string_lossy().replace('\\', "/"), contents))
        .collect();

    let skeleton_root = base.join("skeleton");
    std::fs::create_dir_all(&skeleton_root)
        .map_err(|error| format!("{}: {error}", skeleton_root.display()))?;
    for (relative, contents) in &initial_map {
        let path = skeleton_root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        std::fs::write(&path, contents).map_err(|error| format!("{}: {error}", path.display()))?;
    }

    let mut entries: Vec<(usize, String)> = Vec::new();
    let mut plugin_files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut plugin_paths: BTreeSet<String> = BTreeSet::new();

    for task in &tasks {
        let module = &ir.modules[task.module_id];
        let pkg_dir = native_package_dir(target, &module.name);
        let module_file = native_module_file(target, &module.name);
        let staging = fresh_staging_dir(base, &format!("{}-{}", target, task.module_id))?;
        let staging_abs = std::fs::canonicalize(&staging).unwrap_or(staging.clone());

        let mut skeleton_rels = Vec::new();
        if initial_map.contains_key(&module_file) {
            skeleton_rels.push(module_file.clone());
        }
        if target == "c" {
            let prefix = format!("gen/{}/", module.name);
            for relative in initial_map.keys() {
                if relative.ends_with(".h")
                    && (relative == "lt_api.h"
                        || relative.starts_with(&prefix)
                        || relative == &module_file)
                    && !skeleton_rels.contains(relative)
                {
                    skeleton_rels.push(relative.clone());
                }
            }
            if !skeleton_rels.contains(&module_file) && initial_map.contains_key(&module_file) {
                skeleton_rels.push(module_file.clone());
            }
        }
        let skeleton_files = skeleton_rels
            .into_iter()
            .map(|relative| {
                let path = skeleton_root.join(&relative);
                ContractSkeletonFile {
                    role: if target == "c" && relative.ends_with(".h") {
                        "header".to_string()
                    } else {
                        "types".to_string()
                    },
                    path: path.display().to_string(),
                    relative,
                }
            })
            .collect();

        let contract =
            build_native_contract(target, task, ir, checked, &staging_abs, skeleton_files);
        let contract_path = base.join(format!("contract-{}.json", task.module_id));
        std::fs::write(&contract_path, contract.to_json()?)
            .map_err(|error| format!("{}: {error}", contract_path.display()))?;

        run_provider(&task.argv, &contract_path, &staging_abs, &task.cwd)
            .map_err(|error| format!("native package `{}`: {error}", task.id))?;

        let result_path = staging_abs.join("result.json");
        let result_text = std::fs::read_to_string(&result_path).map_err(|error| {
            format!(
                "native package `{}`: missing result.json in staging: {error}",
                task.id
            )
        })?;
        let mut reserved = BTreeSet::new();
        let prefix = format!("{pkg_dir}/");
        for relative in initial_map.keys() {
            if let Some(rest) = relative.strip_prefix(&prefix) {
                reserved.insert(rest.to_string());
            }
        }
        reserved.insert("result.json".to_string());
        let validated = validate_result_json(&result_text, &staging_abs, &reserved)
            .map_err(|error| format!("native package `{}`: {error}", task.id))?;

        let mut errors = Vec::new();
        for diagnostic in &validated.diagnostics {
            let location = native_diag_location(target, checked, task, diagnostic.item.as_deref());
            match diagnostic.severity {
                Severity::Warning => eprintln!(
                    "lt: warning[{}] ({}): {}",
                    diagnostic.code, location, diagnostic.message
                ),
                Severity::Error => {
                    let message = format!(
                        "native error[{}] ({}): {}",
                        diagnostic.code, location, diagnostic.message
                    );
                    eprintln!("{message}");
                    errors.push(message);
                }
            }
        }
        if validated.has_errors() {
            return Err(format!("native provider for `{}` reported errors", task.id));
        }
        if validated.files.is_empty() {
            return Err(format!(
                "native provider for `{}` produced no files for an impl-bearing package",
                task.id
            ));
        }
        let entry_rel = validated.files[0].clone();
        if matches!(target, "ts" | "py") && entry_rel.contains('/') {
            return Err(format!(
                "native package `{}`: first generated file `{entry_rel}` must be a direct child of the package output directory for target `{target}`",
                task.id
            ));
        }
        if target == "go"
            && validated
                .files
                .iter()
                .any(|relative| relative.contains('/'))
        {
            return Err(format!(
                "native package `{}`: Go plugin files must be direct children of the package output directory",
                task.id
            ));
        }
        for relative in &validated.files {
            if target == "c"
                && !relative
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/'))
            {
                return Err(format!(
                    "native package `{}`: C plugin path `{relative}` may contain only ASCII letters, digits, `_`, `-`, `.`, and `/`",
                    task.id
                ));
            }
            let raw_final = format!("{pkg_dir}/{relative}");
            let final_path = if target == "go" {
                normalize_go_output_path(Path::new(&raw_final))
            } else {
                PathBuf::from(&raw_final)
            };
            let final_rel = final_path.to_string_lossy().replace('\\', "/");
            if initial_map.contains_key(&final_rel)
                || (target == "go"
                    && initial_map.keys().any(|key| {
                        normalize_go_output_path(Path::new(key))
                            .to_string_lossy()
                            .replace('\\', "/")
                            == final_rel
                    }))
            {
                return Err(format!(
                    "native package `{}`: plugin file `{final_rel}` collides with a compiler-owned file",
                    task.id
                ));
            }
            if !plugin_paths.insert(final_rel.clone()) {
                return Err(format!(
                    "native package `{}`: duplicate plugin output `{final_rel}`",
                    task.id
                ));
            }
            let bytes = std::fs::read(staging_abs.join(relative))
                .map_err(|error| format!("{}: {error}", relative))?;
            plugin_files.push((final_path, bytes));
        }
        let entry_path = if target == "go" {
            normalize_go_output_path(Path::new(&format!("{pkg_dir}/{entry_rel}")))
                .to_string_lossy()
                .replace('\\', "/")
        } else {
            format!("{pkg_dir}/{entry_rel}")
        };
        entries.push((task.module_id, entry_path));
    }

    for (module_id, entry) in entries {
        ir.modules[module_id].native_impl_entry = Some(entry);
    }
    let native_c_sources: Vec<String> = if target == "c" {
        plugin_files
            .iter()
            .filter(|(path, _)| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
            .map(|(path, _)| path.to_string_lossy().replace('\\', "/"))
            .collect()
    } else {
        Vec::new()
    };
    let Some(final_emitted) = emitted_files(
        target,
        ir,
        with_tests,
        with_usage,
        &native_c_sources,
        for_call,
    ) else {
        return Err(format!("unknown target `{target}`"));
    };
    let mut out: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut all_paths = BTreeSet::new();
    for (path, contents) in final_emitted {
        let path = if target == "go" {
            normalize_go_output_path(&path)
        } else {
            path
        };
        let key = path.to_string_lossy().replace('\\', "/");
        if !all_paths.insert(key) {
            return Err(format!("duplicate emitted file `{}`", path.display()));
        }
        out.push((path, contents.into_bytes()));
    }
    for (path, contents) in plugin_files {
        let key = path.to_string_lossy().replace('\\', "/");
        if !all_paths.insert(key.clone()) {
            return Err(format!(
                "plugin output `{key}` collides with a compiler-emitted file"
            ));
        }
        out.push((path, contents));
    }
    Ok(out)
}

fn emitted_files(
    target: &str,
    ir: &IrProgram,
    with_tests: bool,
    with_usage: bool,
    native_c_sources: &[String],
    export_private: bool,
) -> Option<Vec<(PathBuf, String)>> {
    let mut files: Vec<(PathBuf, String)> = match target {
        "ts" => if with_tests {
            lt_emit_ts::emit_package_with_tests(ir)
        } else if export_private {
            lt_emit_ts::emit_package_for_call(ir)
        } else {
            lt_emit_ts::emit_package(ir)
        }
        .into_iter()
        .map(|file| (file.path, file.contents))
        .collect(),
        "py" => if with_tests {
            lt_emit_py::emit_package_with_tests(ir)
        } else if export_private {
            lt_emit_py::emit_package_for_call(ir)
        } else {
            lt_emit_py::emit_package(ir)
        }
        .into_iter()
        .map(|file| (file.path, file.contents))
        .collect(),
        "go" => if with_tests {
            lt_emit_go::emit_package_with_tests(ir)
        } else if export_private {
            lt_emit_go::emit_package_for_call(ir)
        } else {
            lt_emit_go::emit_package(ir)
        }
        .into_iter()
        .map(|file| (file.path, file.contents))
        .collect(),
        "c" => if export_private && !with_tests {
            lt_emit_c::emit_package_for_call_with_sources(ir, native_c_sources)
        } else {
            lt_emit_c::emit_package_with_sources(ir, with_tests, native_c_sources)
        }
        .into_iter()
        .map(|file| (file.path, file.contents))
        .collect(),
        "rs" => if with_tests {
            lt_emit_rs::emit_package_with_tests(ir)
        } else if export_private {
            lt_emit_rs::emit_package_for_call(ir)
        } else {
            lt_emit_rs::emit_package(ir)
        }
        .into_iter()
        .map(|file| (file.path, file.contents))
        .collect(),
        _ => return None,
    };
    if with_usage {
        let usage: Vec<(PathBuf, String)> = match target {
            "ts" => lt_emit_ts::emit_usage(ir)
                .into_iter()
                .map(|file| (file.path, file.contents))
                .collect(),
            "py" => lt_emit_py::emit_usage(ir)
                .into_iter()
                .map(|file| (file.path, file.contents))
                .collect(),
            "go" => lt_emit_go::emit_usage(ir)
                .into_iter()
                .map(|file| (file.path, file.contents))
                .collect(),
            "c" => lt_emit_c::emit_usage_with_sources(ir, with_tests, native_c_sources)
                .into_iter()
                .map(|file| (file.path, file.contents))
                .collect(),
            "rs" => lt_emit_rs::emit_usage(ir)
                .into_iter()
                .map(|file| (file.path, file.contents))
                .collect(),
            _ => Vec::new(),
        };
        if target == "c" {
            // The usage pass rebuilds the C package files with usage-only
            // display helpers and runtime domains; replace by path so the
            // winning headers/gen source stay consistent, and add any new
            // files the usage pass introduced.
            for (path, contents) in usage {
                if let Some((_, existing)) = files.iter_mut().find(|(other, _)| other == &path) {
                    *existing = contents;
                } else {
                    files.push((path, contents));
                }
            }
        } else {
            files.extend(usage);
        }
    }
    Some(files)
}
