use std::path::{Path, PathBuf};

use lt_hir::{BoundaryMode, DependencyResolver};
use lt_pkg::{resolve_profile_selection, Manager, Manifest, Mode, Script};

fn temp_project(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-pkg-profiles-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

#[test]
fn inline_project_profile_merges_build_scripts_api_and_ignores_identity() {
    let dir = temp_project("inline-merge");
    write(
        &dir.join("lt.toml"),
        r#"
[package]
name = "demo"
version = "1.0.0"
license = "MIT"

[build]
out = "dist"
target = "ts"

[build.packages]
app = "ts"

[api]
boundary = "convert"

[scripts]
keep = ["tool", "base"]
replace = ["tool", "old"]
override = ["tool", "old"]

[profiles.ci]
remove = ["scripts.replace"]

[profiles.ci.build]
out = "ci-out"
target = "go"

[profiles.ci.build.packages]
"dep/app" = "go"

[profiles.ci.api]
boundary = "trap"

[profiles.ci.scripts]
override = ["tool", "new"]
added = { argv = ["tool", "added"], description = "ci only" }
"#,
    );

    let base = Manifest::load(&dir.join("lt.toml")).unwrap();
    assert_eq!(base.build.out.as_deref(), Some("dist"));
    assert_eq!(base.build.target.as_deref(), Some("ts"));
    assert_eq!(base.scripts.len(), 3);

    let effective =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["ci".to_string()]).unwrap();
    assert_eq!(effective.build.out.as_deref(), Some("ci-out"));
    assert_eq!(effective.build.target.as_deref(), Some("go"));
    assert_eq!(
        effective.build.packages.get("app").map(String::as_str),
        Some("ts")
    );
    assert_eq!(
        effective.build.packages.get("dep/app").map(String::as_str),
        Some("go")
    );
    assert_eq!(effective.api.boundary, BoundaryMode::Trap);
    assert_eq!(
        effective.scripts.get("keep"),
        Some(&Script {
            argv: vec!["tool".into(), "base".into()],
            cwd: None,
            description: None,
        })
    );
    assert!(!effective.scripts.contains_key("replace"));
    assert_eq!(
        effective
            .scripts
            .get("override")
            .map(|script| script.argv.as_slice()),
        Some(&["tool".to_string(), "new".to_string()][..])
    );
    assert_eq!(
        effective
            .scripts
            .get("added")
            .map(|script| script.description.as_deref()),
        Some(Some("ci only"))
    );
    assert_eq!(
        effective
            .package
            .as_ref()
            .map(|package| package.name.as_str()),
        Some("demo")
    );

    // Loading without a selection stays on the base config.
    let none = Manifest::load_with_profiles(&dir.join("lt.toml"), &[]).unwrap();
    assert_eq!(none.build.out.as_deref(), Some("dist"));
    assert_eq!(none.build.target.as_deref(), Some("ts"));
    assert_eq!(none.api.boundary, BoundaryMode::Convert);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn selection_prefers_cli_then_env_then_default() {
    let default = ["dev".to_string()];
    assert_eq!(
        resolve_profile_selection(&[], None, Some("dev")).unwrap(),
        default
    );
    assert_eq!(
        resolve_profile_selection(&[], Some("ci, release"), Some("dev")).unwrap(),
        vec!["ci".to_string(), "release".to_string()]
    );
    assert_eq!(
        resolve_profile_selection(
            &["one".to_string(), "two".to_string()],
            Some("ci"),
            Some("dev")
        )
        .unwrap(),
        vec!["one".to_string(), "two".to_string()]
    );
    assert!(resolve_profile_selection(&[], None, None)
        .unwrap()
        .is_empty());
    assert!(resolve_profile_selection(&["Bad".to_string()], None, None)
        .unwrap_err()
        .contains("profile name"));
}

#[test]
fn separate_profile_files_merge_and_duplicates_error() {
    let dir = temp_project("files");
    write(
        &dir.join("lt.toml"),
        r#"
[build]
out = "base-out"

[scripts]
temp = ["tool", "base-temp"]

[profiles.release]
remove = ["scripts.temp"]
"#,
    );
    write(
        &dir.join("lt.profiles/nightly.toml"),
        r#"
extends = ["release"]

[build]
target = "py"

[scripts]
temp = ["tool", "ignored"]
"#,
    );
    let effective =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["nightly".to_string()]).unwrap();
    assert_eq!(effective.build.out.as_deref(), Some("base-out"));
    assert_eq!(effective.build.target.as_deref(), Some("py"));
    assert!(effective.scripts.contains_key("temp"));

    // Duplicate definition between inline and file is an error.
    write(
        &dir.join("lt.profiles/release.toml"),
        "[build]\ntarget = \"go\"\n",
    );
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("duplicate"), "{error}");
    assert!(error.contains("release"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extends_resolve_depth_first_declaration_order_and_reject_missing_or_cycles() {
    let dir = temp_project("extends");
    write(
        &dir.join("lt.toml"),
        r#"
[build]
out = "base"
target = "ts"

[profiles.base]
[profiles.base.build]
out = "shared"
target = "py"

[profiles.a]
extends = ["base"]
[profiles.a.build]
out = "from-a"

[profiles.b]
extends = ["base"]
[profiles.b.build]
out = "from-b"

[profiles.compose]
extends = ["a", "b"]
[profiles.compose.build]
target = "c"
"#,
    );
    let effective =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["compose".to_string()]).unwrap();
    assert_eq!(effective.build.out.as_deref(), Some("from-b"));
    assert_eq!(effective.build.target.as_deref(), Some("c"));

    write(
        &dir.join("lt.toml"),
        "[profiles.a]\nextends = [\"missing\"]\n",
    );
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("missing"), "{error}");

    write(
        &dir.join("lt.toml"),
        "[profiles.a]\nextends = [\"b\"]\n[profiles.b]\nextends = [\"a\"]\n",
    );
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("cyclic"), "{error}");
    assert!(error.contains("a") && error.contains("b"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_handles_quoted_map_paths_and_rejects_identity_arrays_and_missing_paths() {
    let dir = temp_project("remove");
    write(
        &dir.join("lt.toml"),
        r#"
[scripts]
gone = ["tool", "base"]

[native."dep/pkg"]
ts = ["node", "old.mjs"]
py = ["python", "old.py"]

[profiles.clean]
remove = ["native.\"dep/pkg\".ts", "scripts.gone"]
"#,
    );
    let effective =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["clean".to_string()]).unwrap();
    let id = lt_pkg::NativePackageId::parse("dep/pkg").unwrap();
    assert_eq!(effective.provider(&id, "ts"), None);
    assert_eq!(
        effective.provider(&id, "py"),
        Some(&["python".to_string(), "old.py".to_string()][..])
    );
    assert!(!effective.scripts.contains_key("gone"));

    write(
        &dir.join("lt.toml"),
        "[profiles.clean]\nremove = [\"scripts.gone.0\"]\n\n[scripts]\ngone = [\"tool\"]\n",
    );
    let error =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["clean".to_string()]).unwrap_err();
    assert!(error.contains("array"), "{error}");

    write(
        &dir.join("lt.toml"),
        "[profiles.clean]\nremove = [\"scripts.missing\"]\n",
    );
    let error =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["clean".to_string()]).unwrap_err();
    assert!(error.contains("missing"), "{error}");

    for manifest in [
        "[profiles.bad]\nremove = [\"package.name\"]\n",
        "[profiles.bad]\nremove = [\"workspace.members\"]\n",
        "[profiles.bad.package]\nname = \"other\"\n",
        "[profiles.bad.workspace]\nmembers = []\n",
    ] {
        write(&dir.join("lt.toml"), manifest);
        let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
        assert!(
            error.contains("identity") || error.contains("cannot override"),
            "{manifest}: {error}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn strict_validation_rejects_unknown_fields_and_bad_profile_names() {
    let dir = temp_project("strict");
    for manifest in [
        "[notes]\nkeep = true\n",
        "[build]\nout = \"dist\"\nbogus = 1\n",
        "[api]\nboundary = \"convert\"\nextra = true\n",
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\nextra = true\n",
        "[dependencies]\ndep = { path = \"dep\", extra = true }\n",
        "[profile]\ndefault = \"ci\"\nextra = true\n",
        "[profiles.Bad]\n[profiles.Bad.build]\nout = \"x\"\n",
        "[profiles.ci.custom]\nkey = true\n",
    ] {
        write(&dir.join("lt.toml"), manifest);
        let error = Manifest::parse(manifest).unwrap_err();
        assert!(
            error.contains("unknown field")
                || error.contains("invalid project profile name")
                || error.contains("must match"),
            "{manifest}: {error}"
        );
    }

    write(&dir.join("lt.toml"), "[dependencies]\n");
    write(&dir.join("lt.profiles/Bad.toml"), "[build]\nout = \"x\"\n");
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("profile name"), "{error}");

    write(&dir.join("lt.profiles/Bad.toml"), "");
    let _ = std::fs::remove_dir_all(dir.join("lt.profiles"));
    write(&dir.join("lt.profiles/ci.toml"), "[build]\nbogus = \"x\"\n");
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("unknown field"), "{error}");

    write(
        &dir.join("lt.profiles/ci.toml"),
        "[package]\nname = \"x\"\n",
    );
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("identity"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn profile_dependency_changes_merge_add_override_and_remove() {
    let dir = temp_project("deps");
    write(
        &dir.join("lt.toml"),
        r#"
[dependencies]
util = { path = "util" }
keep = { path = "keep" }

[profiles.with-dep.dependencies]
extra = { path = "extra" }

[profiles.override-dep.dependencies]
util = { path = "util-v2" }

[profiles.remove-dep]
remove = ["dependencies.util"]
"#,
    );
    // Unselected profiles keep the base dependency table.
    let base = Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(base.dependencies.contains_key("util"));

    let with =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["with-dep".to_string()]).unwrap();
    assert!(with.dependencies.contains_key("util"));
    assert_eq!(
        with.dependencies
            .get("extra")
            .and_then(|spec| spec.path.as_deref()),
        Some("extra")
    );

    let overridden =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["override-dep".to_string()]).unwrap();
    assert_eq!(
        overridden
            .dependencies
            .get("util")
            .and_then(|spec| spec.path.as_deref()),
        Some("util-v2")
    );

    let removed =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["remove-dep".to_string()]).unwrap();
    assert!(!removed.dependencies.contains_key("util"));
    assert!(removed.dependencies.contains_key("keep"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lock_v3_round_trips_profile_graphs_with_shared_packages() {
    let dir = temp_project("lock-v3");
    let path = dir.join("lt.lock");
    let second = dir.join("lt-2.lock");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let id = format!("git+example.test/a#{commit}");
    let mut lock = lt_pkg::Lockfile::default();
    assert_eq!(lock.version, 3);
    lock.packages.insert(
        id.clone(),
        lt_pkg::LockPackage {
            id: id.clone(),
            source: "git+example.test/a".to_string(),
            kind: "git".to_string(),
            url: Some("https://example.test/a".to_string()),
            registry: None,
            version: Some("v1.0.0".to_string()),
            commit: Some(commit.to_string()),
            checksum: None,
            root: ".".to_string(),
            yanked: false,
            attestation: None,
            log_checkpoint: None,
            files: Vec::new(),
            dependencies: Vec::new(),
        },
    );
    let mut base_roots = std::collections::BTreeMap::new();
    base_roots.insert("a".to_string(), id.clone());
    lock.set_graph(&[], base_roots.clone());
    let mut ci_roots = std::collections::BTreeMap::new();
    ci_roots.insert("a".to_string(), id.clone());
    lock.set_graph(&["ci".to_string()], ci_roots.clone());

    lock.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("version = 3"), "{text}");
    assert!(text.contains("profiles = [\"ci\"]"), "{text}");
    assert!(!text.contains("version = 2"), "{text}");

    let reloaded = lt_pkg::Lockfile::load(&path).unwrap();
    assert_eq!(reloaded.version, 3);
    assert_eq!(reloaded.roots, base_roots);
    assert_eq!(reloaded.roots_for(&["ci".to_string()]), Some(&ci_roots));
    assert_eq!(reloaded.packages.len(), 1);
    assert_eq!(reloaded.graphs.len(), 2);

    reloaded.save(&second).unwrap();
    assert_eq!(
        std::fs::read_to_string(&second).unwrap(),
        text,
        "lock serialization must be deterministic"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lock_v3_rejects_v2_and_duplicate_sources_in_one_graph() {
    let dir = temp_project("lock-v3-invalid");
    let path = dir.join("lt.lock");
    write(&path, "version = 2\n");
    let error = lt_pkg::Lockfile::load(&path).unwrap_err();
    assert!(error.contains("unsupported lock version 2"), "{error}");
    assert!(error.contains("version 3"), "{error}");

    let index = "https://example.test/index";
    let source = format!("registry+{index}#money");
    let id1 = format!("{source}@1.0.0");
    let id2 = format!("{source}@2.0.0");
    let checksum = "a".repeat(64);
    write(
        &path,
        &format!(
            r#"version = 3

[[graph]]
profiles = []

[[graph.root]]
key = "one"
id = "{id1}"

[[graph.root]]
key = "two"
id = "{id2}"

[[package]]
id = "{id1}"
source = "{source}"
kind = "registry"
registry = "{index}"
version = "1.0.0"
checksum = "{checksum}"
root = "."

[[package]]
id = "{id2}"
source = "{source}"
kind = "registry"
registry = "{index}"
version = "2.0.0"
checksum = "{checksum}"
root = "."
"#
        ),
    );
    let error = lt_pkg::Lockfile::load(&path).unwrap_err();
    assert!(error.contains("multiple"), "{error}");
    assert!(error.contains("source"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manager_resolves_each_profile_dependency_graph_and_selects_by_stack() {
    let dir = temp_project("manager-graphs");
    write(
        &dir.join("lt.toml"),
        r#"
[dependencies]
util = { path = "dep_base" }

[profiles.a.dependencies]
util = { path = "dep_a" }

[profiles.b.dependencies]
util = { path = "dep_b" }
"#,
    );
    for name in ["dep_base", "dep_a", "dep_b"] {
        write(&dir.join(name).join("lt.toml"), "[dependencies]\n");
        write(
            &dir.join(name).join("util.lt"),
            "util :: package {\n  value :: () -> I64 { 1 }\n\n  expose { value }\n}\n",
        );
    }
    let cache = dir.join("cache");
    let mut manager = Manager::new(&dir, Mode::Update);
    manager.cache_dir = cache.clone();
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert_eq!(lock.version, 3);
    let base_roots = lock.roots_for(&[]).expect("base graph");
    let a_roots = lock.roots_for(&["a".to_string()]).expect("profile a graph");
    let b_roots = lock.roots_for(&["b".to_string()]).expect("profile b graph");
    assert_ne!(base_roots.get("util"), a_roots.get("util"));
    assert_ne!(a_roots.get("util"), b_roots.get("util"));
    assert!(base_roots
        .get("util")
        .is_some_and(|id| id.ends_with("dep_base")));
    assert!(a_roots.get("util").is_some_and(|id| id.ends_with("dep_a")));
    assert!(b_roots.get("util").is_some_and(|id| id.ends_with("dep_b")));

    for (profile, expected) in [("a", "dep_a"), ("b", "dep_b")] {
        let mut locked = Manager::new_with_profiles(&dir, Mode::Locked, &[profile.to_string()]);
        locked.cache_dir = cache.clone();
        assert!(locked.load_error.is_none(), "{:?}", locked.load_error);
        let resolved = locked.resolve(&dir, "util").unwrap();
        assert!(
            resolved.root.ends_with(expected),
            "{}: {}",
            profile,
            resolved.root.display()
        );
    }

    // Rewriting all graphs reflects manifest changes for every profile while
    // keeping deterministic serialization.
    write(
        &dir.join("lt.toml"),
        r#"
[dependencies]
util = { path = "dep_base" }

[profiles.a.dependencies]
util = { path = "dep_a2" }

[profiles.b.dependencies]
util = { path = "dep_b" }
"#,
    );
    write(&dir.join("dep_a2/lt.toml"), "[dependencies]\n");
    write(
        &dir.join("dep_a2/util.lt"),
        "util :: package {\n  value :: () -> I64 { 2 }\n\n  expose { value }\n}\n",
    );
    let mut updated = Manager::new(&dir, Mode::Update);
    updated.cache_dir = cache.clone();
    updated.update_all().unwrap();
    updated.save().unwrap();
    let first_text = std::fs::read_to_string(dir.join("lt.lock")).unwrap();
    let reloaded = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert!(reloaded
        .roots_for(&["a".to_string()])
        .and_then(|roots| roots.get("util"))
        .is_some_and(|id| id.ends_with("dep_a2")));
    assert!(reloaded
        .roots_for(&["b".to_string()])
        .and_then(|roots| roots.get("util"))
        .is_some_and(|id| id.ends_with("dep_b")));

    updated.update_all().unwrap();
    updated.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("lt.lock")).unwrap(),
        first_text,
        "update --all serialization must be deterministic"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manager_applies_explicit_profile_selection_but_new_keeps_base() {
    let dir = temp_project("manager");
    write(
        &dir.join("lt.toml"),
        r#"
[build]
out = "base-out"
target = "ts"

[scripts]
hello = ["sh", "-c", "printf base"]

[profiles.ci.build]
out = "ci-out"
target = "go"

[profiles.ci.scripts]
hello = ["sh", "-c", "printf ci"]
only = ["sh", "-c", "printf only"]
"#,
    );

    let base = Manager::new(&dir, Mode::Locked);
    assert!(base.load_error.is_none(), "{:?}", base.load_error);
    assert_eq!(base.manifest.build.out.as_deref(), Some("base-out"));
    assert_eq!(base.manifest.build.target.as_deref(), Some("ts"));
    assert_eq!(base.manifest.scripts.len(), 1);

    let selected = Manager::new_with_profiles(&dir, Mode::Locked, &["ci".to_string()]);
    assert!(selected.load_error.is_none(), "{:?}", selected.load_error);
    assert_eq!(selected.manifest.build.out.as_deref(), Some("ci-out"));
    assert_eq!(selected.manifest.build.target.as_deref(), Some("go"));
    assert_eq!(
        selected
            .manifest
            .scripts
            .get("hello")
            .map(|script| script.argv.as_slice()),
        Some(&["sh".to_string(), "-c".to_string(), "printf ci".to_string()][..])
    );
    assert!(selected.manifest.scripts.contains_key("only"));

    let unknown = Manager::new_with_profiles(&dir, Mode::Locked, &["nope".to_string()]);
    assert!(unknown
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("unknown project profile")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_profile_resolves_file_profiles_and_save_round_trips_inline_profiles() {
    let dir = temp_project("default-save");
    write(
        &dir.join("lt.toml"),
        r#"
[profile]
default = "nightly"

[build]
out = "dist"
target = "ts"

[build.packages]
app = "ts"

[scripts]
hello = ["tool", "hello"]

[profiles.ci]
remove = ["scripts.hello"]

[profiles.ci.build]
target = "go"

[profiles.ci.build.packages]
"dep/app" = "go"
"#,
    );
    write(
        &dir.join("lt.profiles/nightly.toml"),
        "extends = [\"ci\"]\n\n[build]\nout = \"night-out\"\n",
    );
    let path = dir.join("lt.toml");
    let manifest = Manifest::load(&path).unwrap();
    assert_eq!(manifest.default_profile(), Some("nightly"));
    assert_eq!(manifest.profile_names(), vec!["ci", "nightly"]);
    let via_args = Manifest::load_with_profile_args(&path, &[], None).unwrap();
    assert_eq!(via_args.build.out.as_deref(), Some("night-out"));
    assert_eq!(via_args.build.target.as_deref(), Some("go"));
    assert_eq!(
        via_args.build.packages.get("dep/app").map(String::as_str),
        Some("go")
    );
    assert!(!via_args.scripts.contains_key("hello"));

    manifest.save(&path).unwrap();
    let reloaded = Manifest::load(&path).unwrap();
    assert_eq!(reloaded.build, manifest.build);
    assert_eq!(reloaded.default_profile(), Some("nightly"));
    assert_eq!(reloaded.profile_names(), vec!["ci", "nightly"]);
    let effective = Manifest::load_with_profiles(&path, &["ci".to_string()]).unwrap();
    assert_eq!(effective.build.target.as_deref(), Some("go"));
    assert!(!effective.scripts.contains_key("hello"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_package_mapping_validation_and_entry_resolution() {
    let dir = temp_project("build-entries");
    for (manifest, needle) in [
        ("[build]\ntarget = \"ruby\"\n", "unknown target"),
        ("[build.packages]\napp = \"cobol\"\n", "unknown target"),
        ("[build.packages]\nstd = \"ts\"\n", "std"),
        ("[build.packages]\n\"std/list\" = \"ts\"\n", "std"),
        (
            "[build.packages]\n\"Bad/pkg\" = \"ts\"\n",
            "package identity",
        ),
        ("[build.packages]\n\"a/b/c\" = \"ts\"\n", "package identity"),
    ] {
        let error = Manifest::parse(manifest).unwrap_err();
        assert!(error.contains(needle), "{manifest}: {error}");
    }

    write(
        &dir.join("lt.toml"),
        "[dependencies]\ndep = { path = \"dep\" }\n",
    );
    write(
        &dir.join("src/app.lt"),
        "app :: package {\n  id :: () -> I64 { 1 }\n\n  expose { id }\n}\n",
    );
    write(&dir.join("src/fs.lt"), "fs :: native {\n}\n");
    write(
        &dir.join("src/dup_a.lt"),
        "dup :: package {\n  a :: () -> I64 { 1 }\n\n  expose { a }\n}\n",
    );
    write(
        &dir.join("src/dup_b.lt"),
        "dup :: package {\n  b :: () -> I64 { 2 }\n\n  expose { b }\n}\n",
    );
    write(&dir.join("dep/lt.toml"), "[dependencies]\n");
    write(
        &dir.join("dep/math.lt"),
        "math :: package {\n  answer :: () -> I64 { 42 }\n\n  expose { answer }\n}\n",
    );
    write(&dir.join("dep/nat.lt"), "nat :: native {\n}\n");
    write(
        &dir.join("dep/dup_a.lt"),
        "dup :: package {\n  a :: () -> I64 { 1 }\n\n  expose { a }\n}\n",
    );
    write(
        &dir.join("dep/dup_b.lt"),
        "dup :: package {\n  b :: () -> I64 { 2 }\n\n  expose { b }\n}\n",
    );

    let mut manager = Manager::new(&dir, Mode::Locked);
    assert!(manager.load_error.is_none(), "{:?}", manager.load_error);

    let app = manager.resolve_build_entry("app").unwrap();
    assert_eq!(app.dependency, None);
    assert_eq!(app.package, "app");
    assert!(app.path.ends_with("src/app.lt"), "{}", app.path.display());
    assert_eq!(app.identity(), "app");

    let math = manager.resolve_build_entry("dep/math").unwrap();
    assert_eq!(math.dependency.as_deref(), Some("dep"));
    assert_eq!(math.package, "math");
    assert!(
        math.path.ends_with("dep/math.lt"),
        "{}",
        math.path.display()
    );
    assert_eq!(math.identity(), "dep/math");

    for (identity, needle) in [
        ("missing", "not found"),
        ("fs", "Native"),
        ("dep/missing", "not found"),
        ("dep/nat", "Native"),
        ("other/math", "not a direct dependency"),
        ("dup", "multiple"),
        ("dep/dup", "multiple"),
        ("std/list", "`std`"),
    ] {
        let error = manager.resolve_build_entry(identity).unwrap_err();
        assert!(error.contains(needle), "{identity}: {error}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pure_lt_config_overlay_merges_through_public_manifest_api() {
    let dir = temp_project("config-overlay-api");
    write(
        &dir.join("lt.toml"),
        r#"
[build]
out = "base-out"
target = "ts"

[scripts]
keep = ["tool", "base"]
drop = ["tool", "drop"]

[profiles.ci.build]
out = "ci-out"
target = "py"
"#,
    );
    write(
        &dir.join("lt.config.lt"),
        r#"lt_config :: package {
  map { Map } :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    out_dir: Utf8 :: match ctx.vars["out"] {
      Some(value) => value
      None => "lt-out"
    }
    target: Utf8 :: if ctx.profile == "ci" { "go" } else { "ts" }
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "hello",
      ConfigScript(argv: ["sh", "-c", "printf lt"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some(out_dir), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.drop"]
    )
  }

  expose { config }
}
"#,
    );
    let mut vars = std::collections::BTreeMap::new();
    vars.insert("out".to_string(), "api-out".to_string());
    let manifest = Manifest::load_with_profile_config(
        &dir.join("lt.toml"),
        &["ci".to_string()],
        None,
        "build",
        &vars,
    )
    .unwrap();
    assert_eq!(manifest.build.out.as_deref(), Some("api-out"));
    assert_eq!(manifest.build.target.as_deref(), Some("go"));
    assert!(manifest.scripts.contains_key("keep"));
    assert!(!manifest.scripts.contains_key("drop"));
    assert!(manifest.scripts.contains_key("hello"));
    assert_eq!(
        manifest
            .scripts
            .get("hello")
            .map(|script| script.argv.as_slice()),
        Some(&["sh".to_string(), "-c".to_string(), "printf lt".to_string()][..])
    );

    // The same API path surfaces evaluation/type errors clearly.
    write(
        &dir.join("lt.config.lt"),
        "lt_config :: package {\n  helper :: use\n}\n",
    );
    let error = Manifest::load_with_profile_config(&dir.join("lt.toml"), &[], None, "build", &vars)
        .unwrap_err();
    assert!(error.contains("may import only from `std`"), "{error}");
    assert!(error.contains("lt.config.lt"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn config_overlay_reports_unavailable_std_packages_before_evaluation() {
    let dir = temp_project("config-unsupported-std");
    write(&dir.join("lt.toml"), "[dependencies]\n");
    let vars = std::collections::BTreeMap::new();
    for package in ["fs", "net", "env"] {
        write(
            &dir.join("lt.config.lt"),
            &format!(
                r#"lt_config :: package {{
  {package} :: use "std"
  map {{ Map }} :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {{
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    ConfigOverlay(
      build: None,
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }}

  expose {{ config }}
}}
"#
            ),
        );
        let error =
            Manifest::load_with_profile_config(&dir.join("lt.toml"), &[], None, "build", &vars)
                .unwrap_err();
        assert!(
            error.contains(&format!("`std.{package}` is unavailable")),
            "{package}: {error}"
        );
        assert!(error.contains("lt.config.lt:"), "{package}: {error}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn config_overlay_evaluates_host_only_decimal_bytes_and_json_number() {
    let dir = temp_project("config-host-only-eval");
    write(&dir.join("lt.toml"), "[dependencies]\n");
    write(
        &dir.join("lt.config.lt"),
        r#"lt_config :: package {
  bytes, hex, json, map { Map }, utf8 :: use "std"

  config :: (ctx: ConfigContext) -> ConfigOverlay {
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    scripts: Map<Utf8, ConfigScript> :: map.empty()
    parsed: Option<Decimal<2, I64>> :: utf8.parse_decimal("1.50")
    encoded: Bytes :: bytes.from_utf8("ok")
    number :: json.number("1.50")
    out: Utf8 :: match parsed {
      Some(d) => match number {
        Some(n) => `${d}:${hex.encode(encoded)}:${n}`
        None => "missing-number"
      }
      None => "missing-decimal"
    }
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some(out), target: None, packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: []
    )
  }

  expose { config }
}
"#,
    );
    let vars = std::collections::BTreeMap::new();
    let manifest =
        Manifest::load_with_profile_config(&dir.join("lt.toml"), &[], None, "build", &vars)
            .unwrap();
    assert_eq!(manifest.build.out.as_deref(), Some("1.50:6f6b:1.50"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_manager_composes_same_name_profiles_from_root_and_member() {
    let dir = temp_project("workspace-manager");
    write(
        &dir.join("lt.toml"),
        r#"
[workspace]
members = ["app"]

[build]
out = "base-root"
target = "ts"

[dependencies]
util = { path = "deps/root-base" }

[profiles.ci.build]
out = "root-ci"
target = "py"

[profiles.ci.dependencies]
util = { path = "deps/root-ci" }
"#,
    );
    write(
        &dir.join("app/lt.toml"),
        r#"
[dependencies]
extra = { path = "../deps/member-base" }

[profiles.ci.dependencies]
extra = { path = "../deps/member-ci" }
"#,
    );
    write(
        &dir.join("app/lt.profiles/member-only.toml"),
        "[dependencies]\nextra = { path = \"../deps/member-only\" }\n",
    );
    for name in ["root-base", "root-ci"] {
        write(
            &dir.join(format!("deps/{name}/lt.toml")),
            "[dependencies]\n",
        );
    }
    for name in ["member-base", "member-ci", "member-only"] {
        write(
            &dir.join(format!("deps/{name}/lt.toml")),
            "[dependencies]\n",
        );
    }

    let from_root = Manager::new_with_profiles(&dir, Mode::Locked, &["ci".to_string()]);
    assert!(from_root.load_error.is_none(), "{:?}", from_root.load_error);
    let from_member =
        Manager::new_with_profiles(&dir.join("app"), Mode::Locked, &["ci".to_string()]);
    assert!(
        from_member.load_error.is_none(),
        "{:?}",
        from_member.load_error
    );
    for manager in [&from_root, &from_member] {
        assert_eq!(manager.root, dir);
        assert_eq!(manager.manifest.build.out.as_deref(), Some("root-ci"));
        assert_eq!(manager.manifest.build.target.as_deref(), Some("py"));
        assert_eq!(
            manager
                .manifest
                .dependencies
                .get("util")
                .and_then(|spec| spec.path.as_deref()),
            Some("deps/root-ci")
        );
        assert_eq!(
            manager
                .manifest
                .dependencies
                .get("extra")
                .and_then(|spec| spec.path.as_deref()),
            Some("../deps/member-ci")
        );
    }
    assert_eq!(
        lt_pkg::find_workspace_root(&dir.join("app")),
        Some(dir.clone())
    );

    // Member-only profile names are global across the workspace.
    let member_only =
        Manager::new_with_profiles(&dir.join("app"), Mode::Locked, &["member-only".to_string()]);
    assert!(
        member_only.load_error.is_none(),
        "{:?}",
        member_only.load_error
    );
    assert_eq!(
        member_only
            .manifest
            .dependencies
            .get("extra")
            .and_then(|spec| spec.path.as_deref()),
        Some("../deps/member-only")
    );
    assert_eq!(member_only.manifest.build.out.as_deref(), Some("base-root"));

    // Member manifests may not define a default profile.
    write(
        &dir.join("app/lt.toml"),
        r#"
[profile]
default = "ci"

[profiles.ci.dependencies]
extra = { path = "../deps/member-ci" }
"#,
    );
    let invalid = Manager::new(&dir.join("app"), Mode::Locked);
    let error = invalid.load_error.unwrap_or_default();
    assert!(error.contains("default"), "{error}");
    assert!(error.contains("workspace root"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manager_add_and_remove_edit_selected_profile_layer_and_lock_graph() {
    let dir = temp_project("manager-edit-profile");
    write(
        &dir.join("lt.toml"),
        "[build]\ntarget = \"ts\"\n\n[profiles.ci.build]\ntarget = \"py\"\n",
    );
    write(&dir.join("dep/lt.toml"), "[dependencies]\n");
    write(
        &dir.join("dep/dep.lt"),
        "dep :: package {\n  value :: () -> I64 { 1 }\n\n  expose { value }\n}\n",
    );
    let cache = dir.join("cache");
    let mut manager = Manager::new_with_profiles(&dir, Mode::Update, &["ci".to_string()]);
    manager.cache_dir = cache.clone();
    manager
        .add(
            "dep",
            lt_pkg::DepSpec {
                path: Some("dep".to_string()),
                ..lt_pkg::DepSpec::default()
            },
        )
        .unwrap();
    manager.save().unwrap();

    let base = Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(base.dependencies.is_empty());
    let effective =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["ci".to_string()]).unwrap();
    assert!(effective.dependencies.contains_key("dep"));
    assert_eq!(effective.build.target.as_deref(), Some("py"));
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert!(lock.roots_for(&[]).unwrap().is_empty());
    assert!(lock
        .roots_for(&["ci".to_string()])
        .unwrap()
        .contains_key("dep"));

    let mut manager = Manager::new_with_profiles(&dir, Mode::Update, &["ci".to_string()]);
    manager.cache_dir = cache;
    manager.remove("dep").unwrap();
    manager.save().unwrap();
    let effective =
        Manifest::load_with_profiles(&dir.join("lt.toml"), &["ci".to_string()]).unwrap();
    assert!(!effective.dependencies.contains_key("dep"));
    assert_eq!(effective.build.target.as_deref(), Some("py"));
    let lock = lt_pkg::Lockfile::load(&dir.join("lt.lock")).unwrap();
    assert!(lock.roots_for(&["ci".to_string()]).unwrap().is_empty());
    assert!(!lock.packages.keys().any(|id| id.contains("dep")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lt_profile_file_merges_through_public_manifest_api() {
    let dir = temp_project("lt-profile-api");
    write(
        &dir.join("lt.toml"),
        r#"
[build]
out = "base-out"
target = "ts"

[scripts]
keep = ["tool", "keep"]
drop = ["tool", "drop"]

[profiles.inline.build]
out = "inline-out"
"#,
    );
    write(
        &dir.join("lt.profiles/ci.lt"),
        r#"lt_profile :: package {
  map { Map } :: use "std"

  profile :: (ctx: ConfigContext) -> ConfigOverlay {
    out_dir: Utf8 :: match ctx.vars["out"] {
      Some(value) => value
      None => "lt-out"
    }
    target: Utf8 :: if ctx.command == "build" && ctx.profile == "ci" { "go" } else { "ts" }
    scripts: Map<Utf8, ConfigScript> :: map.empty().insert(
      "hello",
      ConfigScript(argv: ["tool", "hello"], cwd: None, description: None)
    )
    deps: Map<Utf8, ConfigDependency> :: map.empty()
    native: Map<Utf8, Map<Utf8, ConfigNativeCommand>> :: map.empty()
    ConfigOverlay(
      build: Some(ConfigBuild(out: Some(out_dir), target: Some(target), packages: map.empty())),
      dependencies: deps,
      native: native,
      scripts: scripts,
      api: None,
      remove: ["scripts.drop"]
    )
  }

  expose { profile }
}
"#,
    );
    let mut vars = std::collections::BTreeMap::new();
    vars.insert("out".to_string(), "api-ci-out".to_string());
    let manifest = Manifest::load_with_profile_config(
        &dir.join("lt.toml"),
        &["ci".to_string()],
        None,
        "build",
        &vars,
    )
    .unwrap();
    assert_eq!(manifest.build.out.as_deref(), Some("api-ci-out"));
    assert_eq!(manifest.build.target.as_deref(), Some("go"));
    assert!(manifest.scripts.contains_key("keep"));
    assert!(manifest.scripts.contains_key("hello"));
    assert!(!manifest.scripts.contains_key("drop"));
    assert_eq!(
        manifest
            .scripts
            .get("hello")
            .map(|script| script.argv.as_slice()),
        Some(&["tool".to_string(), "hello".to_string()][..])
    );
    assert!(manifest.profile_lt_path("ci").is_some());

    // `.toml` and `.lt` definitions for the same profile name conflict.
    write(
        &dir.join("lt.profiles/ci.toml"),
        "[build]\ntarget = \"py\"\n",
    );
    let error = Manifest::load(&dir.join("lt.toml")).unwrap_err();
    assert!(error.contains("duplicate"), "{error}");
    assert!(error.contains("ci.lt"), "{error}");
    assert!(error.contains("ci.toml"), "{error}");

    let _ = std::fs::remove_dir_all(&dir);
}
