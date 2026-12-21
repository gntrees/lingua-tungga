use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lt_hir::DependencyResolver;
use lt_pkg::{sha256_hex, DepSpec, Lockfile, Manager, Manifest, Mode};

fn temp_project(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-pkg-{tag}-{}-{}",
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

fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let path = format!("/{path}");
    format!("file://{path}")
}

fn open_manager(root: &Path, mode: Mode, cache: &Path) -> Manager {
    let mut manager = Manager::new(root, mode);
    manager.cache_dir = cache.to_path_buf();
    assert!(
        manager.load_error.is_none(),
        "unexpected load error: {:?}",
        manager.load_error
    );
    manager
}

fn git_project(tag: &str) -> PathBuf {
    let dir = temp_project(tag);
    write(&dir.join("lt.toml"), "[dependencies]\n");
    write(
        &dir.join("util.lt"),
        "util :: package {\n  export twice :: (x: I64) -> I64 { x * 2 }\n}\n",
    );
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&dir)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&dir)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ])
        .current_dir(&dir)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["tag", "v1.0.0"])
        .current_dir(&dir)
        .status()
        .unwrap();
    dir
}

#[test]
fn manifest_rejects_ambiguous_sources() {
    let error = Manifest::parse(
        "[dependencies]\nbad = { git = \"https://example.test/a\", path = \"../a\", version = \"^1\" }\n",
    )
    .unwrap_err();
    assert!(error.contains("both"), "{error}");

    let error = Manifest::parse("[dependencies]\nbad = { git = \"https://example.test/a\" }\n")
        .unwrap_err();
    assert!(error.contains("needs `version`"), "{error}");
}

#[test]
fn lockfile_round_trips() {
    let dir = temp_project("lock");
    let path = dir.join("lt.lock");
    let mut lock = Lockfile::default();
    lock.roots
        .insert("a".to_string(), "git+https://example.test/a".to_string());
    lock.save(&path).unwrap();
    let reloaded = Lockfile::load(&path).unwrap();
    assert_eq!(
        reloaded.roots.get("a").unwrap(),
        "git+https://example.test/a"
    );
    assert_eq!(reloaded.version, 1);
}

#[test]
fn path_dependency_is_live_and_transitive() {
    let root = temp_project("path");
    let app = root.join("app");
    let utils = root.join("utils");
    let base = root.join("base");

    write(
        &app.join("lt.toml"),
        "[dependencies]\nutils = { path = \"../utils\" }\n",
    );
    write(
        &app.join("app.lt"),
        "app :: package {\n  export f :: () -> I64 { 1 }\n}\n",
    );
    write(
        &utils.join("lt.toml"),
        "[dependencies]\nbase = { path = \"../base\" }\n",
    );
    write(
        &utils.join("util.lt"),
        "util :: package {\n  export twice :: (x: I64) -> I64 { x * 2 }\n}\n",
    );
    write(&base.join("lt.toml"), "[dependencies]\n");
    write(
        &base.join("base.lt"),
        "base :: package {\n  export one :: () -> I64 { 1 }\n}\n",
    );

    let cache = root.join("cache");
    let mut manager = open_manager(&app, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = Lockfile::load(&app.join("lt.lock")).unwrap();
    assert!(lock
        .packages
        .keys()
        .any(|source| source.starts_with("path+") && source.ends_with("utils")));
    assert!(lock
        .packages
        .keys()
        .any(|source| source.starts_with("path+") && source.ends_with("base")));

    // Path dependencies are always live: Locked mode resolves without a lock check.
    let mut locked = open_manager(&app, Mode::Locked, &cache);
    let resolved = locked.resolve(&app, "utils").unwrap();
    assert_eq!(resolved.root, utils);
    let transitive = locked.resolve(&utils, "base").unwrap();
    assert_eq!(transitive.root, base);
}

#[test]
fn git_dependency_pins_and_verifies() {
    let repo = git_project("git");
    let url = file_url(&repo);

    let root = temp_project("git-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(
        &root.join("app.lt"),
        "app :: package {\n  export f :: () -> I64 { 1 }\n}\n",
    );

    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let (source, package) = lock
        .packages
        .iter()
        .find(|(source, _)| source.starts_with("git+"))
        .expect("git package");
    assert_eq!(package.version.as_deref(), Some("v1.0.0"));
    let commit = package.commit.clone().expect("commit");

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let resolved = locked.resolve(&root, "util").unwrap();
    assert_eq!(resolved.source, *source);
    assert!(resolved.root.join("util.lt").is_file());
    assert_eq!(locked.resolve(&root, "util").unwrap().root, resolved.root);

    // Tampering with the checkout is caught by the per-file sha256.
    let checkout = cache
        .join("checkouts")
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(&commit);
    write(
        &checkout.join("util.lt"),
        "util :: package {\n  export twice :: (x: I64) -> I64 { x * 3 }\n}\n",
    );
    let mut tampered = open_manager(&root, Mode::Locked, &cache);
    let error = tampered.resolve(&root, "util").unwrap_err();
    assert!(error.contains("checksum mismatch"), "{error}");
}

#[test]
fn missing_lock_entry_is_an_error() {
    let repo = git_project("missing");
    let url = file_url(&repo);
    let root = temp_project("missing-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );

    let cache = root.join("cache");
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let error = locked.resolve(&root, "util").unwrap_err();
    assert!(error.contains("not locked"), "{error}");
    assert!(error.contains("lt update util"), "{error}");
}

#[test]
fn vendor_allows_offline_resolution() {
    let repo = git_project("vendor");
    let url = file_url(&repo);
    let root = temp_project("vendor-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );

    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();
    assert_eq!(update.vendor().unwrap(), 1);

    std::fs::remove_dir_all(&cache).unwrap();
    let mut offline = open_manager(&root, Mode::Locked, &cache);
    let resolved = offline.resolve(&root, "util").unwrap();
    assert!(resolved.root.join("util.lt").is_file());
}

#[test]
fn add_and_remove_rewrite_manifest_and_lock() {
    let root = temp_project("add");
    write(&root.join("lt.toml"), "[dependencies]\n");
    let dep = root.join("dep");
    write(&dep.join("lt.toml"), "[dependencies]\n");
    write(
        &dep.join("dep.lt"),
        "dep :: package {\n  export one :: () -> I64 { 1 }\n}\n",
    );

    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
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

    let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
    assert!(manifest.dependencies.contains_key("dep"));
    assert!(!Lockfile::load(&root.join("lt.lock"))
        .unwrap()
        .packages
        .is_empty());

    manager.remove("dep").unwrap();
    manager.save().unwrap();
    assert!(Manifest::load(&root.join("lt.toml"))
        .unwrap()
        .dependencies
        .is_empty());
    assert!(Lockfile::load(&root.join("lt.lock"))
        .unwrap()
        .packages
        .is_empty());
}

#[test]
fn locked_save_does_not_rewrite_the_lock() {
    let repo = git_project("readonly");
    let url = file_url(&repo);
    let root = temp_project("readonly-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let before = std::fs::read_to_string(root.join("lt.lock")).unwrap();
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "util").unwrap();
    locked.save().unwrap();
    let after = std::fs::read_to_string(root.join("lt.lock")).unwrap();
    assert_eq!(before, after);

    // The checkout still matches the per-file checksum.
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = lock.packages.values().next().unwrap();
    assert!(package
        .files
        .iter()
        .any(|file| file.sha256
            == sha256_hex(std::fs::read(repo.join("util.lt")).unwrap().as_slice())));
}

#[test]
fn transitive_requirements_pick_the_highest_satisfying_all() {
    let root = temp_project("ranges");
    let common = root.join("common");
    write(&common.join("lt.toml"), "[dependencies]\n");
    write(
        &common.join("common.lt"),
        "common :: package {\n  export one :: () -> I64 { 1 }\n}\n",
    );
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&common)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&common)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ])
        .current_dir(&common)
        .status()
        .unwrap();
    for tag in ["v1.0.0", "v1.2.0", "v1.2.9", "v1.9.0"] {
        std::process::Command::new("git")
            .args(["tag", tag])
            .current_dir(&common)
            .status()
            .unwrap();
    }

    let url = file_url(&common);
    let a = root.join("a");
    let b = root.join("b");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"~1.2\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );

    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .unwrap();
    assert_eq!(package.version.as_deref(), Some("v1.2.9"));
}

#[test]
fn non_semver_tags_can_be_used_exactly() {
    let repo = git_project("exact-tag");
    std::process::Command::new("git")
        .args(["tag", "release-final"])
        .current_dir(&repo)
        .status()
        .unwrap();
    let url = file_url(&repo);
    let root = temp_project("exact-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"release-final\" }}\n"),
    );

    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = lock.packages.values().next().unwrap();
    assert_eq!(package.version.as_deref(), Some("release-final"));

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let resolved = locked.resolve(&root, "util").unwrap();
    assert!(resolved.root.join("util.lt").is_file());
}

#[test]
fn a_lock_without_version_is_rejected() {
    let dir = temp_project("lock-version");
    let path = dir.join("lt.lock");
    write(
        &path,
        "[[package]]\nsource = \"git+https://example.test/a\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\n",
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("no version"), "{error}");
    assert!(error.contains("lt update --all"), "{error}");
}

#[test]
fn update_all_drops_edges_removed_from_a_dependency_manifest() {
    let root = temp_project("stale-edges");
    let a = root.join("a");
    let c = root.join("c");
    write(
        &a.join("lt.toml"),
        "[dependencies]\nc = { path = \"../c\" }\n",
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(&c.join("lt.toml"), "[dependencies]\n");
    write(&c.join("c.lt"), "c :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\n",
    );

    let cache = root.join("cache");
    let mut first = open_manager(&root, Mode::Update, &cache);
    first.update_all().unwrap();
    first.save().unwrap();
    assert!(Lockfile::load(&root.join("lt.lock"))
        .unwrap()
        .packages
        .keys()
        .any(|source| source.ends_with("c")));

    write(&a.join("lt.toml"), "[dependencies]\n");
    let mut second = open_manager(&root, Mode::Update, &cache);
    second.update_all().unwrap();
    second.save().unwrap();
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert!(
        !lock.packages.keys().any(|source| source.ends_with("c")),
        "removed transitive package must be pruned: {:?}",
        lock.packages.keys().collect::<Vec<_>>()
    );
}

#[test]
fn conflicting_non_semver_tags_are_rejected() {
    let root = temp_project("tag-conflict");
    let common = root.join("common");
    write(&common.join("lt.toml"), "[dependencies]\n");
    write(&common.join("common.lt"), "common :: package {}\n");
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&common)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&common)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ])
        .current_dir(&common)
        .status()
        .unwrap();
    for tag in ["release-a", "release-b"] {
        std::process::Command::new("git")
            .args(["tag", tag])
            .current_dir(&common)
            .status()
            .unwrap();
    }
    let url = file_url(&common);
    let a = root.join("a");
    let b = root.join("b");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"release-a\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"release-b\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );

    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager.update_all().unwrap_err();
    assert!(error.contains("conflicting exact tags"), "{error}");
}

#[test]
fn version_conflicts_name_the_parent_and_range() {
    let root = temp_project("range-conflict");
    let common = git_project("range-common");
    let url = file_url(&common);
    let a = root.join("a");
    let b = root.join("b");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^2.0\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );

    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager.update_all().unwrap_err();
    assert!(error.contains("a: ^1.0"), "{error}");
    assert!(error.contains("b: ^2.0"), "{error}");
}

#[test]
fn one_source_cannot_expose_two_roots_in_one_build() {
    let repo = temp_project("two-roots");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("ui/lt.toml"), "[dependencies]\n");
    write(&repo.join("ui/ui.lt"), "ui :: package {}\n");
    write(&repo.join("core/lt.toml"), "[dependencies]\n");
    write(&repo.join("core/core.lt"), "core :: package {}\n");
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            "initial",
        ])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["tag", "v1.0.0"])
        .current_dir(&repo)
        .status()
        .unwrap();

    let url = file_url(&repo);
    let root = temp_project("two-roots-app");
    write(
        &root.join("lt.toml"),
        &format!(
            "[dependencies]\nui = {{ git = \"{url}\", version = \"^1\", root = \"ui\" }}\ncore = {{ git = \"{url}\", version = \"^1\", root = \"core\" }}\n"
        ),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager.update_all().unwrap_err();
    assert!(error.contains("one package root"), "{error}");
}

#[test]
fn absolute_path_dependencies_are_rejected() {
    let root = temp_project("absolute-path");
    let absolute_path = if cfg!(windows) {
        "C:/tmp/elsewhere"
    } else {
        "/tmp/elsewhere"
    };
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nbad = {{ path = \"{absolute_path}\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager.update_all().unwrap_err();
    assert!(error.contains("absolute path"), "{error}");
}

#[test]
fn update_key_drops_edges_removed_from_that_dependency_manifest() {
    let root = temp_project("stale-key");
    let a = root.join("a");
    let c = root.join("c");
    write(
        &a.join("lt.toml"),
        "[dependencies]\nc = { path = \"../c\" }\n",
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(&c.join("lt.toml"), "[dependencies]\n");
    write(&c.join("c.lt"), "c :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\n",
    );

    let cache = root.join("cache");
    let mut first = open_manager(&root, Mode::Update, &cache);
    first.update_all().unwrap();
    first.save().unwrap();

    write(&a.join("lt.toml"), "[dependencies]\n");
    let mut second = open_manager(&root, Mode::Update, &cache);
    second.update_key("a").unwrap();
    second.save().unwrap();
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert!(
        !lock.packages.keys().any(|source| source.ends_with("c")),
        "removed transitive package must be pruned: {:?}",
        lock.packages.keys().collect::<Vec<_>>()
    );
}

fn git_commit(repo: &Path, message: &str) {
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args([
            "-c",
            "user.email=lt@example.test",
            "-c",
            "user.name=lt",
            "commit",
            "--quiet",
            "-m",
            message,
        ])
        .current_dir(repo)
        .status()
        .unwrap();
}

fn git_tag(repo: &Path, tag: &str) {
    std::process::Command::new("git")
        .args(["tag", tag])
        .current_dir(repo)
        .status()
        .unwrap();
}

fn git_init(repo: &Path) {
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(repo)
        .status()
        .unwrap();
}

fn package_for<'a>(lock: &'a Lockfile, url: &str) -> &'a lt_pkg::LockPackage {
    let source = format!("git+{url}");
    lock.packages
        .get(&source)
        .unwrap_or_else(|| panic!("no lock entry for {source}: {:?}", lock.packages.keys()))
}

/// Root declares `a` and `b`; `b` pins `a` to `^1.0`, so the `a` 2.0 branch
/// (and the requirement it puts on `d`) must not survive into the final pass.
fn diamond_fixture(tag: &str, a_v1_d: &str, a_v2_d: &str) -> (PathBuf, String, String) {
    let root = temp_project(tag);
    let d = temp_project(&format!("{tag}-d"));
    write(&d.join("lt.toml"), "[dependencies]\n");
    write(&d.join("d.lt"), "d :: package {}\n");
    git_init(&d);
    git_commit(&d, "d v1");
    git_tag(&d, "v1.0.0");
    write(&d.join("d.lt"), "d :: package {  }\n");
    git_commit(&d, "d v2");
    git_tag(&d, "v2.0.0");
    let d_url = file_url(&d);

    let a = temp_project(&format!("{tag}-a"));
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\nd = {{ git = \"{d_url}\", version = \"{a_v1_d}\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    git_init(&a);
    git_commit(&a, "a v1");
    git_tag(&a, "v1.0.0");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\nd = {{ git = \"{d_url}\", version = \"{a_v2_d}\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {  }\n");
    git_commit(&a, "a v2");
    git_tag(&a, "v2.0.0");
    let a_url = file_url(&a);

    let b = temp_project(&format!("{tag}-b"));
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\na = {{ git = \"{a_url}\", version = \"^1.0\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    git_init(&b);
    git_commit(&b, "b v1");
    git_tag(&b, "v1.0.0");
    let b_url = file_url(&b);

    write(
        &root.join("lt.toml"),
        &format!(
            "[dependencies]\na = {{ git = \"{a_url}\", version = \"*\" }}\nb = {{ git = \"{b_url}\", version = \"*\" }}\n"
        ),
    );
    (root, a_url, d_url)
}

#[test]
fn abandoned_version_requirements_do_not_conflict() {
    let (root, a_url, d_url) = diamond_fixture("s9-diamond", "^1.0", "^2.0");
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager
        .update_all()
        .unwrap_or_else(|error| panic!("resolvable diamond rejected: {error}"));
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert_eq!(
        package_for(&lock, &a_url).version.as_deref(),
        Some("v1.0.0")
    );
    assert_eq!(
        package_for(&lock, &d_url).version.as_deref(),
        Some("v1.0.0")
    );

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "a").unwrap();
    locked.resolve(&root, "b").unwrap();
}

#[test]
fn requirement_from_the_final_chosen_version_is_rebuilt() {
    let (root, a_url, d_url) = diamond_fixture("s10-diamond", "*", "^1.0");
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert_eq!(
        package_for(&lock, &a_url).version.as_deref(),
        Some("v1.0.0")
    );
    // a 1.0's only requirement on d is `*`, so the documented pick is the
    // highest tag; `^1.0` from the abandoned a 2.0 must not pin it down.
    assert_eq!(
        package_for(&lock, &d_url).version.as_deref(),
        Some("v2.0.0")
    );

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "a").unwrap();
    locked.resolve(&root, "b").unwrap();
}

#[test]
fn update_key_reports_a_shared_dependency_conflict() {
    let root = temp_project("update-key-shared-conflict");
    let common = temp_project("update-key-shared-common");
    write(&common.join("lt.toml"), "[dependencies]\n");
    write(&common.join("common.lt"), "common :: package {}\n");
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&common)
        .status()
        .unwrap();
    git_commit(&common, "v1");
    git_tag(&common, "v1.0.0");

    let url = file_url(&common);
    let a = root.join("a");
    let b = root.join("b");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );

    let cache = root.join("cache");
    let mut first = open_manager(&root, Mode::Update, &cache);
    first.update_all().unwrap();
    first.save().unwrap();

    write(&common.join("common.lt"), "common :: package {  }\n");
    git_commit(&common, "v2");
    git_tag(&common, "v2.0.0");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^2.0\" }}\n"),
    );

    let mut second = open_manager(&root, Mode::Update, &cache);
    let error = second.update_key("a").unwrap_err();
    assert!(error.contains("^2.0"), "{error}");
    assert!(error.contains("^1.0"), "{error}");
}

#[test]
fn update_key_rewalks_roots_sharing_an_updated_dependency() {
    let root = temp_project("update-key-shared-rewalk");
    let common = temp_project("update-key-rewalk-common");
    write(&common.join("lt.toml"), "[dependencies]\n");
    write(&common.join("common.lt"), "common :: package {}\n");
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&common)
        .status()
        .unwrap();
    git_commit(&common, "v1");
    git_tag(&common, "v1.0.0");

    let url = file_url(&common);
    let a = root.join("a");
    let b = root.join("b");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );

    let cache = root.join("cache");
    let mut first = open_manager(&root, Mode::Update, &cache);
    first.update_all().unwrap();
    first.save().unwrap();

    write(&common.join("common.lt"), "common :: package {  }\n");
    git_commit(&common, "v2");
    git_tag(&common, "v2.0.0");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\ncommon = {{ git = \"{url}\", version = \"^2.0\" }}\n"),
    );

    let mut second = open_manager(&root, Mode::Update, &cache);
    second.update_key("a").unwrap();
    second.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let common_package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .unwrap();
    assert_eq!(common_package.version.as_deref(), Some("v2.0.0"));
    let b_source = lock.roots.get("b").unwrap();
    let b_package = lock.packages.get(b_source).unwrap();
    let edge = b_package.dependencies.first().unwrap();
    assert_eq!(
        edge.commit.as_deref(),
        common_package.commit.as_deref(),
        "shared root must be re-walked after the shared dependency moved"
    );

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "b").unwrap();
}

#[test]
fn failed_add_leaves_the_manifest_unchanged() {
    let root = temp_project("add-failure");
    let keep = root.join("keep");
    write(&keep.join("lt.toml"), "[dependencies]\n");
    write(&keep.join("keep.lt"), "keep :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\nkeep = { path = \"keep\" }\n",
    );

    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager
        .add(
            "bad",
            DepSpec {
                git: Some("file:///nonexistent/repo".to_string()),
                version: Some("*".to_string()),
                ..DepSpec::default()
            },
        )
        .unwrap_err();
    assert!(!error.is_empty());

    let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
    assert!(!manifest.dependencies.contains_key("bad"), "{manifest:?}");
    assert!(manifest.dependencies.contains_key("keep"), "{manifest:?}");
    assert!(!manager.manifest.dependencies.contains_key("bad"));
    assert!(!manager.lock.roots.contains_key("bad"));
    assert!(!Lockfile::load(&root.join("lt.lock"))
        .unwrap()
        .roots
        .contains_key("bad"));
}

#[test]
fn add_rejects_two_sources_before_writing_the_manifest() {
    let root = temp_project("add-ambiguous");
    write(&root.join("lt.toml"), "[dependencies]\n");

    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager
        .add(
            "bad",
            DepSpec {
                git: Some("https://example.test/a".to_string()),
                path: Some("a".to_string()),
                version: Some("^1.0".to_string()),
                ..DepSpec::default()
            },
        )
        .unwrap_err();
    assert!(error.contains("both"), "{error}");

    let manifest = Manifest::load(&root.join("lt.toml")).unwrap();
    assert!(!manifest.dependencies.contains_key("bad"), "{manifest:?}");
    assert!(!manager.manifest.dependencies.contains_key("bad"));
}

/// Serve a directory of files over HTTP. Git's dumb HTTP transport only needs
/// static files, which lets the tests exercise a `.git`-suffixed repository
/// path without a smart server.
struct StaticHttpServer {
    base: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StaticHttpServer {
    fn serve(root: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // Accepted sockets can inherit the listener's non-blocking
                        // mode on Windows; force blocking I/O and bound each
                        // connection so a stalled client cannot hang a handler.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                        let root = root.clone();
                        std::thread::spawn(move || serve_static(stream, &root));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Err(_) => {
                        // A pending connection can abort before accept, especially
                        // on Windows. Keep the listener alive for later requests.
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
            }
        });
        Self {
            base: format!("http://127.0.0.1:{}", address.port()),
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for StaticHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve_static(mut stream: TcpStream, root: &Path) {
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader);
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
    }
    let path = request
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");
    let file = root.join(path.trim_start_matches('/'));
    match std::fs::read(&file) {
        Ok(bytes) => {
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&bytes);
        }
        Err(_) => {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
    let _ = stream.flush();
    // Graceful FIN avoids the Windows reset/abort race when closing right
    // after the response bytes are written.
    let _ = stream.shutdown(Shutdown::Write);
}

/// Resolve against the local HTTP server, retrying only transient connection
/// aborts from the test server instead of failing the suite on the first one.
fn update_all_against_http(root: &Path, cache: &Path) -> Manager {
    const MAX_ATTEMPTS: usize = 5;
    for attempt in 1..=MAX_ATTEMPTS {
        let mut manager = open_manager(root, Mode::Update, cache);
        match manager.update_all() {
            Ok(()) => return manager,
            Err(error) if attempt < MAX_ATTEMPTS && is_transient_http_clone_abort(&error) => {
                let _ = std::fs::remove_dir_all(cache);
                std::thread::sleep(std::time::Duration::from_millis(100 * attempt as u64));
            }
            Err(error) => panic!("bare `.git` repository rejected: {error}"),
        }
    }
    unreachable!("retry loop returns or panics")
}

fn is_transient_http_clone_abort(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "connection was aborted",
        "connection reset",
        "connection was forcibly closed",
        "recv failure",
        "send failure",
        "empty reply from server",
    ]
    .iter()
    .any(|marker| error.contains(marker))
}

/// A bare repository reachable only at `<base>/repo.git`.
fn http_bare_repo(tag: &str) -> (PathBuf, StaticHttpServer, String) {
    let source = git_project(tag);
    let server_root = temp_project(&format!("{tag}-http"));
    let bare = server_root.join("repo.git");
    let status = std::process::Command::new("git")
        .args(["clone", "--quiet", "--bare"])
        .arg(&source)
        .arg(&bare)
        .status()
        .unwrap();
    assert!(status.success());
    let status = std::process::Command::new("git")
        .arg("update-server-info")
        .current_dir(&bare)
        .status()
        .unwrap();
    assert!(status.success());
    let server = StaticHttpServer::serve(server_root.clone());
    let url = format!("{}/repo.git", server.base);
    (server_root, server, url)
}

#[test]
fn a_lock_commit_must_be_a_full_hash() {
    let root = temp_project("bad-commit");
    write(
        &root.join("lt.toml"),
        "[dependencies]\nutil = { git = \"https://example.test/repo\", version = \"*\" }\n",
    );
    let lock_path = root.join("lt.lock");
    for commit in ["/tmp/evil", "../../evil"] {
        write(
            &lock_path,
            &format!(
                "version = 1\n\n[[root]]\nkey = \"util\"\nsource = \"git+example.test/repo\"\n\n[[package]]\nsource = \"git+example.test/repo\"\nversion = \"v1.0.0\"\ncommit = \"{commit}\"\nfiles = []\n"
            ),
        );
        let error = Lockfile::load(&lock_path).unwrap_err();
        assert!(error.contains("invalid commit"), "{commit}: {error}");
    }

    // The crafted directory must never become a package root: the manager
    // discards the lock instead of using its commit as a path.
    let mut manager = Manager::new(&root, Mode::Locked);
    manager.cache_dir = root.join("cache");
    assert!(manager.load_error.is_some());
    let error = manager.resolve(&root, "util").unwrap_err();
    assert!(error.contains("not locked"), "{error}");
}

#[cfg(unix)]
#[test]
fn failed_vendor_does_not_poison_the_target() {
    use std::os::unix::fs::PermissionsExt;

    let repo = git_project("vendor-retry");
    let url = file_url(&repo);
    let root = temp_project("vendor-retry-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let (source, package) = lock
        .packages
        .iter()
        .find(|(source, _)| source.starts_with("git+"))
        .unwrap();
    let commit = package.commit.clone().unwrap();
    let checkout = cache
        .join("checkouts")
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(&commit)
        .join("util.lt");
    std::fs::set_permissions(&checkout, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&checkout).is_ok() {
        // Running as root ignores the mode; the injected failure is impossible.
        std::fs::set_permissions(&checkout, std::fs::Permissions::from_mode(0o644)).unwrap();
        return;
    }

    let error = manager.vendor().unwrap_err();
    assert!(!error.is_empty());
    std::fs::set_permissions(&checkout, std::fs::Permissions::from_mode(0o644)).unwrap();

    // A retry must copy again: a partial target must not be mistaken for a
    // finished one.
    assert_eq!(manager.vendor().unwrap(), 1);
    let vendored = cache
        .parent()
        .unwrap()
        .join("vendor")
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(&commit)
        .join("util.lt");
    assert!(vendored.is_file(), "{}", vendored.display());
}

#[cfg(unix)]
#[test]
fn symlinks_do_not_pull_outside_content_into_the_lock() {
    use std::os::unix::fs::symlink;

    let outside = temp_project("symlink-outside");
    write(&outside.join("x.lt"), "x :: package {}\n");
    let repo = temp_project("symlink-repo");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    symlink(&outside, repo.join("extra")).unwrap();
    symlink(outside.join("x.lt"), repo.join("linked.lt")).unwrap();
    git_init(&repo);
    git_commit(&repo, "with links");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("symlink-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let (source, package) = lock
        .packages
        .iter()
        .find(|(source, _)| source.starts_with("git+"))
        .unwrap();
    let paths: Vec<&str> = package
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, ["util.lt"], "only real files are hashed");

    // Content behind the link may disappear without invalidating the lock.
    std::fs::remove_file(outside.join("x.lt")).unwrap();
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "util").unwrap();

    // Vendoring preserves the link instead of copying outside content.
    manager.vendor().unwrap();
    let vendored = manager
        .vendor_dir
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(package.commit.as_deref().unwrap())
        .join("extra");
    let metadata = std::fs::symlink_metadata(&vendored).unwrap();
    assert!(metadata.file_type().is_symlink(), "{}", vendored.display());
}

#[test]
fn lock_paths_are_slash_separated_on_every_platform() {
    let repo = temp_project("slash-paths");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    write(&repo.join("src").join("util.lt"), "util :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("slash-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock_path = root.join("lt.lock");
    let text = std::fs::read_to_string(&lock_path).unwrap();
    assert!(text.contains("path = \"src/util.lt\""), "{text}");

    // A lock written by an older Windows checkout stored `\`; it must still
    // verify against an unchanged checkout.
    let windows = text.replace("src/util.lt", "src\\\\util.lt");
    std::fs::write(&lock_path, windows).unwrap();
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "util").unwrap();
}

#[test]
fn carets_and_tildes_follow_semver_precision() {
    let repo = temp_project("zero-versions");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    for tag in ["v0.0.3", "v0.0.9", "v0.9.0"] {
        git_tag(&repo, tag);
    }

    let url = file_url(&repo);
    let root = temp_project("zero-app");
    let cache = root.join("cache");
    for (requirement, expected) in [("^0.0.3", "v0.0.3"), ("^0", "v0.9.0"), ("~0", "v0.9.0")] {
        write(
            &root.join("lt.toml"),
            &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"{requirement}\" }}\n"),
        );
        let mut manager = open_manager(&root, Mode::Update, &cache);
        manager
            .update_all()
            .unwrap_or_else(|error| panic!("`{requirement}`: {error}"));
        manager.save().unwrap();
        let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
        let package = lock.packages.values().next().unwrap();
        assert_eq!(
            package.version.as_deref(),
            Some(expected),
            "`{requirement}` picked the wrong tag"
        );
        let mut locked = open_manager(&root, Mode::Locked, &cache);
        locked.resolve(&root, "util").unwrap();
    }
}

#[test]
fn http_sources_keep_git_suffix_and_drop_credentials() {
    let (_server_root, _server, url) = http_bare_repo("http-git-suffix");
    let credential_url = url.replace("http://", "http://user:secret@");
    let root = temp_project("http-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{credential_url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = update_all_against_http(&root, &cache);
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let (source, package) = lock
        .packages
        .iter()
        .find(|(source, _)| source.starts_with("git+"))
        .unwrap();
    assert!(source.ends_with("/repo"), "{source}");
    assert!(!source.contains("secret"), "{source}");
    assert!(!source.contains("user"), "{source}");
    let stored = package.url.as_deref().unwrap();
    assert!(stored.ends_with("/repo.git"), "{stored}");
    assert!(!stored.contains("secret"), "{stored}");
    assert!(!stored.contains("user"), "{stored}");

    // The stripped clone URL is still what vendor uses.
    assert_eq!(manager.vendor().unwrap(), 1);
}

#[test]
fn a_lock_with_duplicate_package_sources_is_rejected() {
    let dir = temp_project("lock-duplicate");
    let path = dir.join("lt.lock");
    write(
        &path,
        "version = 1\n\n[[package]]\nsource = \"git+https://example.test/a\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\n\n[[package]]\nsource = \"git+https://example.test/a\"\ncommit = \"89abcdef0123456789abcdef0123456789abcdef\"\n",
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("duplicate"), "{error}");
    assert!(error.contains("git+https://example.test/a"), "{error}");
}

#[test]
fn an_unreadable_lock_is_an_error_not_an_empty_lock() {
    let dir = temp_project("lock-unreadable");
    let path = dir.join("lt.lock");
    std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("lt.lock"), "{error}");
    assert!(error.to_lowercase().contains("utf-8"), "{error}");

    write(&dir.join("lt.toml"), "[dependencies]\n");
    let manager = Manager::new(&dir, Mode::Locked);
    let load_error = manager.load_error.expect("lock read error");
    assert!(load_error.to_lowercase().contains("utf-8"), "{load_error}");
}

#[test]
fn git_sources_reject_unknown_transports() {
    let root = temp_project("git-transport");
    write(
        &root.join("lt.toml"),
        "[dependencies]\nutil = { git = \"git://127.0.0.1:1/repo\", version = \"*\" }\n",
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager.update_all().unwrap_err();
    assert!(error.contains("https or ssh"), "{error}");
}

#[test]
fn an_empty_version_requirement_is_rejected() {
    for text in [
        "[dependencies]\nutil = { git = \"https://example.test/a\", version = \"\" }\n",
        "[dependencies]\nutil = { git = \"https://example.test/a\", version = \"   \" }\n",
    ] {
        let error = Manifest::parse(text).unwrap_err();
        assert!(error.contains("version"), "{text}: {error}");
    }
}
