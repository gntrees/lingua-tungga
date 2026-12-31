use std::path::{Path, PathBuf};

use lt_hir::BoundaryMode;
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
    let _ = std::fs::remove_dir_all(&dir.join("lt.profiles"));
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
fn profile_dependency_changes_fail_with_temporary_unsupported_error() {
    let dir = temp_project("deps");
    write(
        &dir.join("lt.toml"),
        r#"
[dependencies]
util = { path = "util" }

[profiles.with-dep.dependencies]
extra = { path = "extra" }

[profiles.remove-dep]
remove = ["dependencies.util"]
"#,
    );
    // Unselected profiles do not fail base loading.
    let base = Manifest::load(&dir.join("lt.toml")).unwrap();
    assert!(base.dependencies.contains_key("util"));

    for profile in ["with-dep", "remove-dep"] {
        let error =
            Manifest::load_with_profiles(&dir.join("lt.toml"), &[profile.to_string()]).unwrap_err();
        assert!(error.contains("dependencies"), "{profile}: {error}");
        assert!(error.contains("not supported"), "{profile}: {error}");
    }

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
