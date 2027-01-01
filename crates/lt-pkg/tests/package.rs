use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lt_hir::{DependencyResolver, FsLoader, SourceLoader};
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
        "util :: package {\n  twice :: (x: I64) -> I64 { x * 2 }\n\n  expose { twice }\n}\n",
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
fn manifest_rejects_the_reserved_std_dependency_key() {
    let error = Manifest::parse("[dependencies]\nstd = { path = \"../std\" }\n").unwrap_err();
    assert!(error.contains("reserved"), "{error}");
    assert!(error.contains("std"), "{error}");
}

#[test]
fn lockfile_round_trips() {
    let dir = temp_project("lock");
    let path = dir.join("lt.lock");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let id = format!("git+example.test/a#{commit}");
    let mut lock = Lockfile::default();
    lock.roots.insert("a".to_string(), id.clone());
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
    lock.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("version = 3"), "{text}");
    assert!(text.contains("[[graph.root]]"), "{text}");
    assert!(text.contains("[[package]]"), "{text}");
    let reloaded = Lockfile::load(&path).unwrap();
    assert_eq!(reloaded.roots.get("a").unwrap(), &id);
    assert_eq!(reloaded.version, 3);
    assert_eq!(reloaded.packages.get(&id).unwrap().kind, "git");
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
        "app :: package {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
    );
    write(
        &utils.join("lt.toml"),
        "[dependencies]\nbase = { path = \"../base\" }\n",
    );
    write(
        &utils.join("util.lt"),
        "util :: package {\n  twice :: (x: I64) -> I64 { x * 2 }\n\n  expose { twice }\n}\n",
    );
    write(&base.join("lt.toml"), "[dependencies]\n");
    write(
        &base.join("base.lt"),
        "base :: package {\n  one :: () -> I64 { 1 }\n\n  expose { one }\n}\n",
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
        "app :: package {\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
    );

    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .expect("git package");
    let source = &package.source;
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
        "util :: package {\n  twice :: (x: I64) -> I64 { x * 3 }\n\n  expose { twice }\n}\n",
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
fn locked_git_alias_does_not_reuse_another_edges_package() {
    let repo = git_project("locked-edge-dep");
    let url = file_url(&repo);
    let root = temp_project("locked-edge-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\ndep = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&root.join("app.lt"), "app :: package {}\n");
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    write(
        &root.join("lt.toml"),
        &format!(
            "[dependencies]\ndep = {{ git = \"{url}\", version = \"^1.0\" }}\nalias = {{ git = \"{url}\", version = \"^1.0\" }}\n"
        ),
    );
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let error = locked.resolve(&root, "alias").unwrap_err();
    assert!(error.contains("not locked"), "{error}");
    assert!(error.contains("lt update"), "{error}");
    let resolved = locked.resolve(&root, "dep").unwrap();
    assert!(resolved.root.join("util.lt").is_file());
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
        "dep :: package {\n  one :: () -> I64 { 1 }\n\n  expose { one }\n}\n",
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
        "common :: package {\n  one :: () -> I64 { 1 }\n\n  expose { one }\n}\n",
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
        .values()
        .find(|package| package.source == source)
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
        edge.id, common_package.id,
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
        let id = format!("git+example.test/repo#{commit}");
        write(
            &lock_path,
            &format!(
                "version = 3\n\n[[graph]]\nprofiles = []\n\n[[graph.root]]\nkey = \"util\"\nid = \"{id}\"\n\n[[package]]\nid = \"{id}\"\nsource = \"git+example.test/repo\"\nkind = \"git\"\nversion = \"v1.0.0\"\ncommit = \"{commit}\"\nroot = \".\"\nfiles = []\n"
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
    let package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .unwrap();
    let source = &package.source;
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
    let package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .unwrap();
    let source = &package.source;
    let paths: Vec<&str> = package
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(
        paths,
        ["lt.toml", "util.lt"],
        "manifest and real files are hashed"
    );

    // Content behind the link may disappear without invalidating the lock.
    std::fs::remove_file(outside.join("x.lt")).unwrap();
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let resolved = locked.resolve(&root, "util").unwrap();
    assert!(!resolved.root.join("extra").exists());
    assert!(!resolved.root.join("linked.lt").exists());
    let listed = FsLoader.list(&resolved.root);
    assert!(
        listed
            .iter()
            .all(|path| !path.to_string_lossy().contains("x.lt")),
        "loader must not see outside files through symlinks: {listed:?}"
    );

    // Vendoring strips links instead of copying or preserving them.
    manager.vendor().unwrap();
    let vendored_root = manager
        .vendor_dir
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(package.commit.as_deref().unwrap());
    let vendored = vendored_root.join("extra");
    assert!(
        std::fs::symlink_metadata(&vendored).is_err(),
        "escaping symlink must be stripped from vendor: {}",
        vendored.display()
    );
    let listed = FsLoader.list(&vendored_root);
    assert!(
        listed
            .iter()
            .all(|path| !path.to_string_lossy().contains("x.lt")),
        "loader must not see outside files through vendored symlinks: {listed:?}"
    );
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
    let package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .unwrap();
    let source = &package.source;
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
fn a_lock_with_duplicate_package_ids_is_rejected() {
    let dir = temp_project("lock-duplicate");
    let path = dir.join("lt.lock");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let id = format!("git+https://example.test/a#{commit}");
    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{id}\"\nsource = \"git+https://example.test/a\"\nkind = \"git\"\ncommit = \"{commit}\"\n\n[[package]]\nid = \"{id}\"\nsource = \"git+https://example.test/a\"\nkind = \"git\"\ncommit = \"{commit}\"\n"
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("duplicate"), "{error}");
    assert!(error.contains(&id), "{error}");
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

#[test]
fn manifest_validates_registry_specs_and_saves_them() {
    let manifest =
        Manifest::parse("[dependencies]\nmoney = { registry = \"main\", version = \"^1.2\" }\n")
            .unwrap();
    let spec = manifest.dependencies.get("money").unwrap();
    assert_eq!(spec.registry.as_deref(), Some("main"));
    assert_eq!(spec.version.as_deref(), Some("^1.2"));

    let missing_version =
        Manifest::parse("[dependencies]\nmoney = { registry = \"main\" }\n").unwrap_err();
    assert!(
        missing_version.contains("needs `version`"),
        "{missing_version}"
    );
    let bad_name =
        Manifest::parse("[dependencies]\nx = { registry = \"Main!\", version = \"^1\" }\n")
            .unwrap_err();
    assert!(bad_name.contains("invalid registry name"), "{bad_name}");
    let bad_root = Manifest::parse(
        "[dependencies]\nx = { registry = \"main\", version = \"^1\", root = \"sub\" }\n",
    )
    .unwrap_err();
    assert!(bad_root.contains("`root` must be `.`"), "{bad_root}");
    let both = Manifest::parse(
        "[dependencies]\nx = { registry = \"main\", git = \"https://example.test/a\", version = \"^1\" }\n",
    )
    .unwrap_err();
    assert!(both.contains("both"), "{both}");
    let bad_range = Manifest::parse(
        "[dependencies]\nx = { git = \"https://example.test/a\", version = \">=nope\" }\n",
    )
    .unwrap_err();
    assert!(
        bad_range.contains("invalid version requirement"),
        "{bad_range}"
    );

    let dir = temp_project("registry-save");
    let path = dir.join("lt.toml");
    manifest.save(&path).unwrap();
    let reloaded = Manifest::load(&path).unwrap();
    assert_eq!(
        reloaded
            .dependencies
            .get("money")
            .unwrap()
            .registry
            .as_deref(),
        Some("main")
    );
}

#[test]
fn workspace_merges_members_and_shares_the_root_lock() {
    let root = temp_project("workspace");
    let app = root.join("app");
    let lib = root.join("lib");
    let rootdep = root.join("rootdep");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"app\", \"lib\"]\n\n[dependencies]\nrootdep = { path = \"rootdep\" }\n",
    );
    write(
        &app.join("lt.toml"),
        "[dependencies]\nlib = { path = \"../lib\" }\n",
    );
    write(&app.join("app.lt"), "app :: package {}\n");
    write(&lib.join("lt.toml"), "[dependencies]\n");
    write(&lib.join("lib.lt"), "lib :: package {}\n");
    write(&rootdep.join("lt.toml"), "[dependencies]\n");
    write(&rootdep.join("rootdep.lt"), "rootdep :: package {}\n");

    let cache = root.join("cache");
    let mut update = open_manager(&app, Mode::Update, &cache);
    assert_eq!(update.root, root);
    assert_eq!(update.lock_path, root.join("lt.lock"));
    update.update_all().unwrap();
    update.save().unwrap();
    assert!(root.join("lt.lock").is_file());
    assert!(
        !app.join("lt.lock").exists(),
        "member lock must not be written"
    );
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert!(lock.roots.contains_key("rootdep"));
    assert!(lock.roots.contains_key("lib"));

    let mut locked = open_manager(&app, Mode::Locked, &cache);
    assert_eq!(locked.root, root);
    let resolved = locked.resolve(&app, "lib").unwrap();
    assert_eq!(resolved.root, lib);
    assert!(locked
        .resolve(&root, "rootdep")
        .unwrap()
        .root
        .ends_with("rootdep"));
}

#[test]
fn workspace_member_conflict_names_both_manifests_and_same_spec_merges() {
    let root = temp_project("workspace-conflict");
    let app = root.join("app");
    let lib = root.join("lib");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"app\", \"lib\"]\n",
    );
    write(
        &app.join("lt.toml"),
        "[dependencies]\nshared = { git = \"https://example.test/shared\", version = \"^1\" }\n",
    );
    write(
        &lib.join("lt.toml"),
        "[dependencies]\nshared = { git = \"https://example.test/shared\", version = \"^1\" }\n",
    );
    let manager = Manager::new(&root, Mode::Update);
    assert!(manager.load_error.is_none(), "{:?}", manager.load_error);
    assert!(manager.manifest.dependencies.contains_key("shared"));

    write(
        &lib.join("lt.toml"),
        "[dependencies]\nshared = { git = \"https://example.test/shared\", version = \"^2\" }\n",
    );
    let manager = Manager::new(&root, Mode::Locked);
    let error = manager.load_error.expect("conflict");
    let normalized = error.replace('\\', "/");
    assert!(normalized.contains("app/lt.toml"), "{error}");
    assert!(normalized.contains("lib/lt.toml"), "{error}");
    assert!(error.contains("shared"), "{error}");
}

#[test]
fn workspace_members_must_be_safe_and_present() {
    for text in [
        "[workspace]\nmembers = [\"/absolute\"]\n",
        "[workspace]\nmembers = [\"../outside\"]\n",
        "[workspace]\nmembers = [\"a\", \"a\"]\n",
        "[workspace]\nmembers = [\".\"]\n",
    ] {
        assert!(Manifest::parse(text).is_err(), "{text}");
    }
    let root = temp_project("workspace-missing");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"missing\"]\n",
    );
    let error = Manifest::load(&root.join("lt.toml")).unwrap_err();
    assert!(error.contains("missing"), "{error}");
    assert!(error.contains("lt.toml"), "{error}");
}

#[test]
fn update_key_pins_unrelated_dependencies() {
    let root = temp_project("update-key-pin");
    let common = temp_project("update-key-pin-common");
    write(&common.join("lt.toml"), "[dependencies]\n");
    write(&common.join("common.lt"), "common :: package {}\n");
    git_init(&common);
    git_commit(&common, "v1");
    git_tag(&common, "v1.0.0");

    let other = temp_project("update-key-pin-other");
    write(&other.join("lt.toml"), "[dependencies]\n");
    write(&other.join("other.lt"), "other :: package {}\n");
    git_init(&other);
    git_commit(&other, "v1");
    git_tag(&other, "v1.0.0");

    let a = root.join("a");
    let b = root.join("b");
    write(
        &a.join("lt.toml"),
        &format!(
            "[dependencies]\ncommon = {{ git = \"{}\", version = \"^1.0\" }}\n",
            file_url(&common)
        ),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    write(
        &b.join("lt.toml"),
        &format!(
            "[dependencies]\nother = {{ git = \"{}\", version = \"^1.0\" }}\n",
            file_url(&other)
        ),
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
    write(&other.join("other.lt"), "other :: package {  }\n");
    git_commit(&other, "v2");
    git_tag(&other, "v2.0.0");

    write(
        &a.join("lt.toml"),
        &format!(
            "[dependencies]\ncommon = {{ git = \"{}\", version = \"^2.0\" }}\n",
            file_url(&common)
        ),
    );

    let mut second = open_manager(&root, Mode::Update, &cache);
    second.update_key("a").unwrap();
    second.save().unwrap();
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let common_package = package_for(&lock, &file_url(&common));
    let other_package = package_for(&lock, &file_url(&other));
    assert_eq!(common_package.version.as_deref(), Some("v2.0.0"));
    assert_eq!(other_package.version.as_deref(), Some("v1.0.0"));
}

#[test]
fn resolver_backtracks_when_highest_candidate_conflicts() {
    let root = temp_project("diamond-backtrack");
    let d = temp_project("diamond-backtrack-d");
    write(&d.join("lt.toml"), "[dependencies]\n");
    write(&d.join("d.lt"), "d :: package {}\n");
    git_init(&d);
    git_commit(&d, "v1");
    git_tag(&d, "v1.0.0");
    write(&d.join("d.lt"), "d :: package {  }\n");
    git_commit(&d, "v2");
    git_tag(&d, "v2.0.0");
    let d_url = file_url(&d);

    let a = temp_project("diamond-backtrack-a");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\nd = {{ git = \"{d_url}\", version = \"^1.0\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {}\n");
    git_init(&a);
    git_commit(&a, "v1");
    git_tag(&a, "v1.0.0");
    write(
        &a.join("lt.toml"),
        &format!("[dependencies]\nd = {{ git = \"{d_url}\", version = \"^2.0\" }}\n"),
    );
    write(&a.join("a.lt"), "a :: package {  }\n");
    git_commit(&a, "v2");
    git_tag(&a, "v2.0.0");
    let a_url = file_url(&a);

    let b = root.join("b");
    write(
        &b.join("lt.toml"),
        &format!("[dependencies]\nd = {{ git = \"{d_url}\", version = \"^1.0\" }}\n"),
    );
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        &format!(
            "[dependencies]\na = {{ git = \"{a_url}\", version = \"*\" }}\nb = {{ path = \"b\" }}\n"
        ),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert_eq!(
        package_for(&lock, &a_url).version.as_deref(),
        Some("v1.0.0"),
        "resolver must backtrack from a v2 to a v1"
    );
    assert_eq!(
        package_for(&lock, &d_url).version.as_deref(),
        Some("v1.0.0")
    );
}

#[test]
fn range_operators_and_prerelease_opt_in_resolve_tags() {
    let repo = temp_project("ranges-v2");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    for tag in ["v1.0.0", "v1.2.0", "v1.9.5", "v2.0.0-beta.1", "v2.0.0"] {
        git_tag(&repo, tag);
    }
    let url = file_url(&repo);
    let root = temp_project("ranges-v2-app");
    let cache = root.join("cache");
    for (requirement, expected) in [
        (">=1.0.0, <2.0.0", "v1.9.5"),
        ("!=1.9.5, >=1.0.0, <2.0.0", "v1.2.0"),
        ("^1.0", "v1.9.5"),
        (">=2.0.0-beta.1, <2.0.0", "v2.0.0-beta.1"),
        (">=2.0.0-beta.1", "v2.0.0"),
    ] {
        write(
            &root.join("lt.toml"),
            &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"{requirement}\" }}\n"),
        );
        let mut manager = open_manager(&root, Mode::Update, &cache);
        manager
            .update_all()
            .unwrap_or_else(|error| panic!("`{requirement}` failed: {error}"));
        manager.save().unwrap();
        let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
        let package = package_for(&lock, &url);
        assert_eq!(
            package.version.as_deref(),
            Some(expected),
            "`{requirement}` picked the wrong tag"
        );
    }
}

#[test]
fn lock_v2_validation_rejects_unsafe_and_dangling_entries() {
    let dir = temp_project("lock-validation");
    let path = dir.join("lt.lock");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let git_id = format!("git+example.test/a#{commit}");
    let registry_source = "registry+https://example.test/index#money";
    let registry_id = format!("{registry_source}@1.0.0");
    let header = format!(
        "version = 3\n\n[[graph]]\nprofiles = []\n\n[[graph.root]]\nkey = \"util\"\nid = \"{git_id}\"\n\n[[package]]\nid = \"{git_id}\"\nsource = \"git+example.test/a\"\nkind = \"git\"\ncommit = \"{commit}\"\nroot = \".\"\n"
    );
    // Unsafe package root.
    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{git_id}\"\nsource = \"git+example.test/a\"\nkind = \"git\"\ncommit = \"{commit}\"\nroot = \"../outside\"\n"
        ),
    );
    assert!(Lockfile::load(&path).unwrap_err().contains("unsafe root"));

    // Unsafe file path.
    write(
        &path,
        &format!(
            "{header}\n[[package.files]]\npath = \"../escape.lt\"\nsha256 = \"{}\"\n",
            "a".repeat(64)
        ),
    );
    assert!(Lockfile::load(&path)
        .unwrap_err()
        .contains("unsafe file path"));

    // Dangling edge id.
    write(
        &path,
        &format!(
            "{header}\n[[package.dependencies]]\nkey = \"bar\"\nid = \"{registry_id}\"\nrequirement = \"^1\"\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nroot = \".\"\n",
            "b".repeat(64)
        ),
    );
    assert!(Lockfile::load(&path).is_ok());

    // Invalid registry checksum shape.
    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"not-a-checksum\"\nroot = \".\"\n"
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("invalid checksum"), "{error}");

    // Dangling root id.
    write(
        &path,
        &format!(
            "version = 3\n\n[[graph]]\nprofiles = []\n\n[[graph.root]]\nkey = \"util\"\nid = \"{git_id}\"\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nroot = \".\"\n",
            "c".repeat(64)
        ),
    );
    assert!(Lockfile::load(&path).unwrap_err().contains("missing id"));
}

#[test]
fn publish_requires_package_and_rejects_path_and_git_dependencies() {
    let root = temp_project("publish-reject");
    write(&root.join("lt.toml"), "[dependencies]\n");
    let mut manager = open_manager(&root, Mode::Update, &root.join("cache"));
    let error = manager.publish(None, None, false).unwrap_err();
    assert!(error.contains("[package]"), "{error}");

    let path_root = temp_project("publish-path");
    write(
        &path_root.join("lt.toml"),
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[dependencies]\ndep = { path = \"dep\" }\n",
    );
    let mut manager = open_manager(&path_root, Mode::Update, &path_root.join("cache"));
    let error = manager.publish(None, None, false).unwrap_err();
    assert!(error.contains("path dependencies"), "{error}");

    let git_root = temp_project("publish-git");
    write(
        &git_root.join("lt.toml"),
        "[package]\nname = \"demo\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n\n[dependencies]\ndep = { git = \"https://example.test/dep\", version = \"^1\" }\n",
    );
    let mut manager = open_manager(&git_root, Mode::Update, &git_root.join("cache"));
    let error = manager.publish(None, None, false).unwrap_err();
    assert!(error.contains("git dependencies"), "{error}");
}

#[test]
fn workspace_member_resolves_dependencies_declared_by_root_and_siblings() {
    let root = temp_project("workspace-merge-resolve");
    let app = root.join("app");
    let lib = root.join("lib");
    let rootdep = root.join("rootdep");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"app\", \"lib\"]\n\n[dependencies]\nrootdep = { path = \"rootdep\" }\n",
    );
    write(&app.join("app.lt"), "app :: package {}\n");
    write(&app.join("lt.toml"), "[dependencies]\n");
    write(&lib.join("lib.lt"), "lib :: package {}\n");
    write(&lib.join("lt.toml"), "[dependencies]\n");
    write(&rootdep.join("rootdep.lt"), "rootdep :: package {}\n");
    write(&rootdep.join("lt.toml"), "[dependencies]\n");

    let cache = root.join("cache");
    let mut update = open_manager(&app, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let mut locked = open_manager(&app, Mode::Locked, &cache);
    let resolved = locked
        .resolve(&app, "rootdep")
        .expect("workspace member must see the merged dependency table");
    assert_eq!(resolved.root, rootdep);
    let resolved_lib = locked
        .resolve(&app, "rootdep")
        .expect("repeat resolve is cached");
    assert_eq!(resolved_lib.root, rootdep);
}

#[test]
fn locked_registry_alias_must_still_match_the_locked_index() {
    let root = temp_project("locked-registry-alias");
    let reg_a = root.join("reg-a");
    let reg_b = root.join("reg-b");
    for (dir, body) in [(&reg_a, "a"), (&reg_b, "b")] {
        std::fs::create_dir_all(dir.join("money")).unwrap();
        let archive = lt_pkg::registry::build_archive(&[
            ("lt.toml".to_string(), b"[dependencies]\n".to_vec()),
            (
                "money.lt".to_string(),
                format!("money :: package {{\n  tag :: () -> Utf8 {{ \"{body}\" }}\n\n  expose {{ tag }}\n}}\n")
                    .into_bytes(),
            ),
        ])
        .unwrap();
        let checksum = sha256_hex(&archive);
        std::fs::write(dir.join("money/1.0.0.tar.gz"), &archive).unwrap();
        let index = lt_pkg::registry::IndexFile {
            format: 1,
            name: "money".to_string(),
            versions: vec![lt_pkg::registry::IndexVersion {
                version: "1.0.0".to_string(),
                checksum,
                yanked: false,
                dependencies: Vec::new(),
                attestation: None,
                attestation_sha256: None,
            }],
        };
        std::fs::write(
            dir.join("money.json"),
            serde_json::to_string_pretty(&index).unwrap(),
        )
        .unwrap();
    }
    let config = root.join("config.toml");
    let write_config = |registry_dir: &Path| {
        write(
            &config,
            &format!(
                "[registries.main]\nindex = \"{}\"\n",
                file_url(registry_dir)
            ),
        );
    };
    write_config(&reg_a);
    std::env::set_var("LT_CONFIG", &config);

    let app = root.join("app");
    write(
        &app.join("lt.toml"),
        "[dependencies]\nmoney = { registry = \"main\", version = \"^1.0\" }\n",
    );
    write(&app.join("app.lt"), "app :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\napp = { path = \"app\" }\n",
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();
    let locked_source = format!("registry+{}#money", file_url(&reg_a));
    assert!(update
        .lock
        .packages
        .values()
        .any(|package| package.source == locked_source));

    write_config(&reg_b);
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let app_root = locked.resolve(&root, "app").unwrap().root;
    let error = locked.resolve(&app_root, "money").unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    assert!(error.contains("lt update"), "{error}");
    std::env::remove_var("LT_CONFIG");
}

#[test]
fn remove_and_update_key_reject_a_v1_lock_instead_of_pruning_it() {
    let root = temp_project("v1-lock-remove");
    let a = root.join("a");
    let b = root.join("b");
    write(&a.join("lt.toml"), "[dependencies]\n");
    write(&a.join("a.lt"), "a :: package {}\n");
    write(&b.join("lt.toml"), "[dependencies]\n");
    write(&b.join("b.lt"), "b :: package {}\n");
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );
    write(&root.join("lt.lock"), "version = 1\n");

    let mut manager = open_manager(&root, Mode::Update, &root.join("cache"));
    let error = manager.remove("b").unwrap_err();
    assert!(error.contains("lt update --all"), "{error}");
    assert!(std::fs::read_to_string(root.join("lt.toml"))
        .unwrap()
        .contains("b ="));
    let error = manager.update_key("a").unwrap_err();
    assert!(error.contains("lt update --all"), "{error}");
    assert_eq!(
        std::fs::read_to_string(root.join("lt.lock")).unwrap(),
        "version = 1\n"
    );

    // A successful `update --all` clears the stale lock error for later
    // commands on the same manager.
    manager.update_all().unwrap();
    manager.save().unwrap();
    assert!(std::fs::read_to_string(root.join("lt.lock"))
        .unwrap()
        .contains("version = 3"));
    manager.remove("b").unwrap();
    manager.save().unwrap();
    assert!(!std::fs::read_to_string(root.join("lt.toml"))
        .unwrap()
        .contains("b ="));
}

#[test]
fn workspace_member_add_writes_member_manifest_and_rejects_cross_manifest_duplicates() {
    let root = temp_project("workspace-add-member");
    let app = root.join("app");
    let lib = root.join("lib");
    let rootdep = root.join("rootdep");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"app\", \"lib\"]\n\n[dependencies]\nrootdep = { path = \"rootdep\" }\n",
    );
    write(&app.join("lt.toml"), "[dependencies]\n");
    write(&app.join("app.lt"), "app :: package {}\n");
    write(&lib.join("lt.toml"), "[dependencies]\n");
    write(&lib.join("lib.lt"), "lib :: package {}\n");
    write(&rootdep.join("lt.toml"), "[dependencies]\n");
    write(&rootdep.join("rootdep.lt"), "rootdep :: package {}\n");

    let mut manager = open_manager(&app, Mode::Update, &root.join("cache"));
    manager
        .add(
            "lib",
            DepSpec {
                git: None,
                path: Some("../lib".to_string()),
                registry: None,
                version: None,
                root: None,
            },
        )
        .unwrap();
    manager.save().unwrap();
    let app_manifest = std::fs::read_to_string(app.join("lt.toml")).unwrap();
    assert!(app_manifest.contains("lib ="), "{app_manifest}");
    let root_manifest = std::fs::read_to_string(root.join("lt.toml")).unwrap();
    assert!(!root_manifest.contains("lib ="), "{root_manifest}");
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert!(lock
        .packages
        .keys()
        .any(|id| id.starts_with("path+") && id.ends_with("lib")));

    let error = manager
        .add(
            "rootdep",
            DepSpec {
                git: None,
                path: Some("../rootdep".to_string()),
                registry: None,
                version: None,
                root: None,
            },
        )
        .unwrap_err();
    assert!(error.contains("already declared"), "{error}");
    assert!(error.contains("rootdep"), "{error}");
}

#[test]
fn workspace_remove_deletes_shared_key_from_every_manifest() {
    let root = temp_project("workspace-remove-shared");
    let repo = git_project("workspace-remove-shared-dep");
    let url = file_url(&repo);
    let app = root.join("app");
    write(
        &root.join("lt.toml"),
        &format!(
            "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\nshared = {{ git = \"{url}\", version = \"^1.0\" }}\n"
        ),
    );
    write(
        &app.join("lt.toml"),
        &format!("[dependencies]\nshared = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    write(&app.join("app.lt"), "app :: package {}\n");

    let mut manager = open_manager(&root, Mode::Update, &root.join("cache"));
    manager.update_all().unwrap();
    manager.save().unwrap();
    manager.remove("shared").unwrap();
    manager.save().unwrap();
    for manifest in [root.join("lt.toml"), app.join("lt.toml")] {
        let text = std::fs::read_to_string(&manifest).unwrap();
        assert!(
            !text.contains("shared"),
            "{} still declares shared: {text}",
            manifest.display()
        );
    }
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert!(!lock.roots.contains_key("shared"));
}

#[test]
fn update_all_keeps_a_malformed_manifest_error_visible() {
    let root = temp_project("malformed-manifest-update");
    write(
        &root.join("lt.toml"),
        "[dependencies]\nBad-Key = { path = \"x\" }\n",
    );
    let mut manager = Manager::new(&root, Mode::Update);
    assert!(manager.load_error.is_some());
    manager.update_all().unwrap();
    assert!(
        manager.load_error.is_some(),
        "manifest error must not be cleared by a lock-only repair"
    );
}

#[test]
fn wildcard_requirement_does_not_accept_a_locked_prerelease() {
    let repo = temp_project("prerelease-wildcard");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");
    write(&repo.join("util.lt"), "util :: package {  }\n");
    git_commit(&repo, "beta");
    git_tag(&repo, "v1.1.0-beta.1");
    let url = file_url(&repo);

    let root = temp_project("prerelease-wildcard-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.1.0-beta.1\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert_eq!(
        package_for(&lock, &url).version.as_deref(),
        Some("v1.1.0-beta.1")
    );

    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let error = locked.resolve(&root, "util").unwrap_err();
    assert!(error.contains("does not satisfy"), "{error}");
    assert!(error.contains('*'), "{error}");

    let mut reupdate = open_manager(&root, Mode::Update, &cache);
    reupdate.update_all().unwrap();
    reupdate.save().unwrap();
    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    assert_eq!(package_for(&lock, &url).version.as_deref(), Some("v1.0.0"));
}

#[test]
fn lock_hashes_manifest_and_all_loader_visible_files() {
    let repo = temp_project("hash-all");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    write(
        &repo.join(".hidden").join("hidden.lt"),
        "hidden :: package {}\n",
    );
    write(
        &repo.join("vendor").join("extra.lt"),
        "vendor_extra :: package {}\n",
    );
    write(
        &repo.join("target").join("skip.lt"),
        "target_skip :: package {}\n",
    );
    write(
        &repo.join("out").join("skip.lt"),
        "out_skip :: package {}\n",
    );
    write(
        &repo.join("node_modules").join("skip.lt"),
        "modules_skip :: package {}\n",
    );
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("hash-all-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    manager.update_all().unwrap();
    manager.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = package_for(&lock, &url);
    let source = package.source.clone();
    let commit = package.commit.clone().unwrap();
    let paths: Vec<&str> = package
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(
        paths,
        [".hidden/hidden.lt", "lt.toml", "util.lt", "vendor/extra.lt"],
        "lock must cover everything the loader can see and the manifest"
    );

    let checkout = cache
        .join("checkouts")
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(&commit);
    let hidden_bytes = std::fs::read(checkout.join(".hidden").join("hidden.lt")).unwrap();
    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "util").unwrap();

    // An extra .lt file in the checkout must be rejected even though it is not
    // in the lock's file list.
    write(&checkout.join("extra.lt"), "extra :: package {}\n");
    let mut added = open_manager(&root, Mode::Locked, &cache);
    let error = added.resolve(&root, "util").unwrap_err();
    assert!(
        error.contains("not listed") || error.contains("unexpected"),
        "{error}"
    );
    std::fs::remove_file(checkout.join("extra.lt")).unwrap();

    // A locked file that disappears must be rejected too.
    std::fs::remove_file(checkout.join(".hidden").join("hidden.lt")).unwrap();
    let mut missing = open_manager(&root, Mode::Locked, &cache);
    let error = missing.resolve(&root, "util").unwrap_err();
    assert!(error.contains("missing"), "{error}");
    write(
        &checkout.join(".hidden").join("hidden.lt"),
        std::str::from_utf8(&hidden_bytes).unwrap(),
    );

    // Vendor verification compares the complete set as well.
    manager.vendor().unwrap();
    let vendored_root = manager
        .vendor_dir
        .join(&lt_pkg::sha256_hex(source.as_bytes())[..16])
        .join(&commit);
    write(&vendored_root.join("extra.lt"), "extra :: package {}\n");
    let mut vendored_locked = open_manager(&root, Mode::Locked, &cache);
    let error = vendored_locked.resolve(&root, "util").unwrap_err();
    assert!(
        error.contains("not listed") || error.contains("unexpected"),
        "{error}"
    );
}

#[test]
fn lock_validation_rejects_bad_urls_digests_and_checkpoints() {
    let dir = temp_project("lock-hardening");
    let path = dir.join("lt.lock");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let git_id = format!("git+example.test/a#{commit}");
    let check_git = |url: &str| -> Result<(), String> {
        write(
            &path,
            &format!(
                "version = 3\n\n[[package]]\nid = \"{git_id}\"\nsource = \"git+example.test/a\"\nkind = \"git\"\nurl = \"{url}\"\ncommit = \"{commit}\"\nroot = \".\"\n"
            ),
        );
        Lockfile::load(&path).map(|_| ())
    };
    let error = check_git("https://user:secret@example.test/a").unwrap_err();
    assert!(
        error.contains("userinfo") || error.contains("credentials"),
        "{error}"
    );
    assert!(!error.contains("secret"), "credential leaked: {error}");
    let error = check_git("https://other.test/a").unwrap_err();
    assert!(error.contains("resolves to"), "{error}");
    let error = check_git("ssh://alice:secret@example.test/a").unwrap_err();
    assert!(
        error.contains("userinfo") || error.contains("credentials"),
        "{error}"
    );
    assert!(!error.contains("secret"), "credential leaked: {error}");
    let error = check_git("ssh://alice%3Asecret@example.test/a").unwrap_err();
    assert!(
        error.contains("userinfo") || error.contains("credentials"),
        "{error}"
    );
    assert!(!error.contains("secret"), "credential leaked: {error}");

    let raw_source = format!("git+https://user:secret@example.test/a#{commit}");
    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{raw_source}\"\nsource = \"git+https://user:secret@example.test/a\"\nkind = \"git\"\ncommit = \"{commit}\"\nroot = \".\"\n"
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(!error.contains("secret"), "credential leaked: {error}");

    let registry_source = "registry+http://example.test/index#money";
    let registry_id = format!("{registry_source}@1.0.0");
    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"http://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nroot = \".\"\n",
            "a".repeat(64)
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("plain http"), "{error}");
    assert!(error.contains("lt.lock"), "{error}");
    assert!(error.contains("run `lt update --all`"), "{error}");

    let registry_source = "registry+https://example.test/index#money";
    let registry_id = format!("{registry_source}@1.0.0");
    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://other.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nroot = \".\"\n",
            "a".repeat(64)
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("does not match"), "{error}");

    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nattestation = \"not-a-digest\"\nroot = \".\"\n",
            "a".repeat(64)
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("invalid attestation digest"), "{error}");

    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nlog_checkpoint = \"1:xyz\"\nroot = \".\"\n",
            "a".repeat(64)
        ),
    );
    let error = Lockfile::load(&path).unwrap_err();
    assert!(error.contains("log_checkpoint"), "{error}");

    write(
        &path,
        &format!(
            "version = 3\n\n[[package]]\nid = \"{registry_id}\"\nsource = \"{registry_source}\"\nkind = \"registry\"\nregistry = \"https://example.test/index\"\nversion = \"1.0.0\"\nchecksum = \"{}\"\nattestation = \"{}\"\nlog_checkpoint = \"1:{}\"\nroot = \".\"\n",
            "a".repeat(64),
            "b".repeat(64),
            "c".repeat(64)
        ),
    );
    Lockfile::load(&path).unwrap();
}

#[test]
fn path_dependency_inside_git_package_has_stable_source() {
    let repo = temp_project("git-path-inside");
    write(
        &repo.join("lt.toml"),
        "[dependencies]\nsub = { path = \"sub\" }\n",
    );
    write(&repo.join("util.lt"), "util :: package {}\n");
    write(&repo.join("sub").join("lt.toml"), "[dependencies]\n");
    write(&repo.join("sub").join("sub.lt"), "sub :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("git-path-inside-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let git_package = lock
        .packages
        .values()
        .find(|package| package.kind == "git")
        .unwrap();
    let path_package = lock
        .packages
        .values()
        .find(|package| package.kind == "path")
        .unwrap();
    let expected_source = format!("path+{}/sub", git_package.source);
    assert_eq!(path_package.source, expected_source);
    assert!(
        !path_package.source.contains("checkouts"),
        "lock must not leak the machine-specific checkout path: {}",
        path_package.source
    );

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let resolved = locked.resolve(&root, "util").unwrap();
    let sub = locked.resolve(&resolved.root, "sub").unwrap();
    assert_eq!(sub.source, expected_source);
}

#[test]
fn path_dependency_escaping_git_package_is_rejected() {
    let repo = temp_project("git-path-escape");
    write(
        &repo.join("lt.toml"),
        "[dependencies]\nleak = { path = \"../outside\" }\n",
    );
    write(&repo.join("util.lt"), "util :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("git-path-escape-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut manager = open_manager(&root, Mode::Update, &cache);
    let error = manager.update_all().unwrap_err();
    assert!(error.contains("escapes its owning package"), "{error}");
}

#[test]
fn workspace_root_is_detected_even_with_invalid_root_manifest() {
    let root = temp_project("workspace-invalid-root");
    let app = root.join("app");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\nBad-Key = { path = \"x\" }\n",
    );
    write(&app.join("lt.toml"), "[dependencies]\n");
    write(&app.join("app.lt"), "app :: package {}\n");

    let mut manager = Manager::new(&app, Mode::Update);
    manager.cache_dir = root.join("cache");
    assert_eq!(manager.root, root);
    assert_eq!(manager.lock_path, root.join("lt.lock"));
    let error = manager
        .load_error
        .as_ref()
        .expect("invalid root manifest error");
    assert!(
        error.contains("Bad-Key") || error.contains("dependency key"),
        "{error}"
    );
    manager.update_all().unwrap();
    manager.save().unwrap();
    assert!(root.join("lt.lock").is_file());
    assert!(
        !app.join("lt.lock").exists(),
        "member must not get a separate lock when the workspace root manifest is invalid"
    );
}

#[test]
fn remove_clears_resolution_caches() {
    let root = temp_project("remove-cache");
    for name in ["a", "b"] {
        write(&root.join(name).join("lt.toml"), "[dependencies]\n");
        write(
            &root.join(name).join(format!("{name}.lt")),
            &format!("{name} :: package {{}}\n"),
        );
    }
    write(
        &root.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\nb = { path = \"b\" }\n",
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "a").unwrap();
    locked.resolve(&root, "b").unwrap();
    locked.remove("a").unwrap();
    let error = locked.resolve(&root, "a").unwrap_err();
    assert!(error.contains("not declared"), "{error}");
    locked.resolve(&root, "b").unwrap();
}

#[test]
fn remove_restores_state_when_manifest_write_fails() {
    let root = temp_project("remove-write-fail");
    let app = root.join("app");
    write(
        &root.join("lt.toml"),
        "[workspace]\nmembers = [\"app\"]\n\n[dependencies]\nshared = { path = \"shared\" }\n",
    );
    write(
        &app.join("lt.toml"),
        "[dependencies]\nshared = { path = \"shared\" }\n",
    );
    write(&app.join("app.lt"), "app :: package {}\n");

    let mut manager = Manager::new(&root, Mode::Update);
    manager.cache_dir = root.join("cache");
    assert!(manager.load_error.is_none(), "{:?}", manager.load_error);
    let root_manifest_path = root.join("lt.toml");
    let original = std::fs::read_to_string(&root_manifest_path).unwrap();
    let member_manifest_path = app.join("lt.toml");
    let member_original = std::fs::read_to_string(&member_manifest_path).unwrap();
    std::fs::remove_file(&member_manifest_path).unwrap();
    std::fs::create_dir(&member_manifest_path).unwrap();
    let error = manager.remove("shared").unwrap_err();
    assert!(error.contains("cannot write lt.toml"), "{error}");
    assert!(manager.manifest.dependencies.contains_key("shared"));
    assert!(std::fs::read_to_string(&root_manifest_path)
        .unwrap()
        .contains("shared"));
    std::fs::remove_dir(&member_manifest_path).unwrap();
    write(&member_manifest_path, &member_original);
    // The original root manifest content is restored after the rollback.
    assert_eq!(
        std::fs::read_to_string(&root_manifest_path).unwrap(),
        original
    );
    // The restored in-memory workspace state can still remove the dependency.
    manager.remove("shared").unwrap();
    assert!(!manager.manifest.dependencies.contains_key("shared"));
    assert!(!std::fs::read_to_string(&root_manifest_path)
        .unwrap()
        .contains("shared"));
    assert!(!std::fs::read_to_string(&member_manifest_path)
        .unwrap()
        .contains("shared"));
}

#[test]
fn nested_path_dependencies_inside_a_git_package_use_the_fetched_root() {
    let repo = temp_project("git-path-nested");
    write(
        &repo.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\n",
    );
    write(&repo.join("util.lt"), "util :: package {}\n");
    write(
        &repo.join("a").join("lt.toml"),
        "[dependencies]\nb = { path = \"../b\" }\n",
    );
    write(&repo.join("a").join("a.lt"), "a :: package {}\n");
    write(&repo.join("b").join("lt.toml"), "[dependencies]\n");
    write(&repo.join("b").join("b.lt"), "b :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("git-path-nested-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let git_package = lock
        .packages
        .values()
        .find(|package| package.kind == "git")
        .unwrap();
    let path_sources: Vec<&str> = lock
        .packages
        .values()
        .filter(|package| package.kind == "path")
        .map(|package| package.source.as_str())
        .collect();
    let a_source = format!("path+{}/a", git_package.source);
    let b_source = format!("path+{}/b", git_package.source);
    assert!(
        path_sources.contains(&a_source.as_str()),
        "{path_sources:?}"
    );
    assert!(
        path_sources.contains(&b_source.as_str()),
        "{path_sources:?}"
    );
    assert!(
        path_sources
            .iter()
            .all(|source| !source.contains("path+path+")),
        "nested path sources must not stack: {path_sources:?}"
    );

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    let resolved = locked.resolve(&root, "util").unwrap();
    let a = locked.resolve(&resolved.root, "a").unwrap();
    assert_eq!(a.source, a_source);
    let b = locked.resolve(&a.root, "b").unwrap();
    assert_eq!(b.source, b_source);
}

#[test]
fn cyclic_path_dependencies_inside_a_git_package_are_rejected() {
    let repo = temp_project("git-path-cycle");
    write(
        &repo.join("lt.toml"),
        "[dependencies]\na = { path = \"a\" }\n",
    );
    write(&repo.join("util.lt"), "util :: package {}\n");
    write(
        &repo.join("a").join("lt.toml"),
        "[dependencies]\nb = { path = \"../b\" }\n",
    );
    write(&repo.join("a").join("a.lt"), "a :: package {}\n");
    write(
        &repo.join("b").join("lt.toml"),
        "[dependencies]\na = { path = \"../a\" }\n",
    );
    write(&repo.join("b").join("b.lt"), "b :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("git-path-cycle-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    let error = update.update_all().unwrap_err();
    assert!(error.contains("cycle"), "{error}");

    let self_repo = temp_project("git-path-self");
    write(
        &self_repo.join("lt.toml"),
        "[dependencies]\nselfdep = { path = \".\" }\n",
    );
    write(&self_repo.join("util.lt"), "util :: package {}\n");
    git_init(&self_repo);
    git_commit(&self_repo, "initial");
    git_tag(&self_repo, "v1.0.0");
    let url = file_url(&self_repo);
    let self_root = temp_project("git-path-self-app");
    write(
        &self_root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = self_root.join("cache");
    let mut update = open_manager(&self_root, Mode::Update, &cache);
    let error = update.update_all().unwrap_err();
    assert!(error.contains("cycle"), "{error}");
}

#[cfg(unix)]
#[test]
fn symlinks_under_skipped_directories_do_not_fail_verification() {
    use std::os::unix::fs::symlink;

    let repo = temp_project("symlink-skipped");
    write(&repo.join("lt.toml"), "[dependencies]\n");
    write(&repo.join("util.lt"), "util :: package {}\n");
    git_init(&repo);
    git_commit(&repo, "initial");
    git_tag(&repo, "v1.0.0");

    let url = file_url(&repo);
    let root = temp_project("symlink-skipped-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"*\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = lock
        .packages
        .values()
        .find(|package| package.kind == "git")
        .unwrap();
    let checkout = cache
        .join("checkouts")
        .join(&lt_pkg::sha256_hex(package.source.as_bytes())[..16])
        .join(package.commit.as_deref().unwrap());
    let outside = temp_project("symlink-skipped-outside");
    write(&outside.join("x.lt"), "x :: package {}\n");
    for dir in ["target", "out", "node_modules"] {
        std::fs::create_dir_all(checkout.join(dir)).unwrap();
        symlink(outside.join("x.lt"), checkout.join(dir).join("link.lt")).unwrap();
    }

    let mut locked = open_manager(&root, Mode::Locked, &cache);
    locked.resolve(&root, "util").unwrap();
}

#[test]
fn update_does_not_trust_tampered_vendor_copies() {
    let repo = git_project("vendor-tamper");
    let url = file_url(&repo);
    let original = std::fs::read(repo.join("util.lt")).unwrap();
    let root = temp_project("vendor-tamper-app");
    write(
        &root.join("lt.toml"),
        &format!("[dependencies]\nutil = {{ git = \"{url}\", version = \"^1.0\" }}\n"),
    );
    let cache = root.join("cache");
    let mut update = open_manager(&root, Mode::Update, &cache);
    update.update_all().unwrap();
    update.save().unwrap();
    assert_eq!(update.vendor().unwrap(), 1);

    let lock = Lockfile::load(&root.join("lt.lock")).unwrap();
    let package = lock
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .expect("git package");
    let commit = package.commit.clone().expect("commit");
    let source_hash = {
        let mut found = None;
        for entry in std::fs::read_dir(root.join("vendor")).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() && entry.file_name() != "registry" {
                let commit_dir = entry.path().join(&commit);
                if commit_dir.is_dir() {
                    found = Some(commit_dir);
                    break;
                }
            }
        }
        found.expect("vendored git checkout")
    };
    std::fs::write(source_hash.join("util.lt"), b"tampered\n").unwrap();

    let mut again = open_manager(&root, Mode::Update, &cache);
    again.update_all().unwrap();
    again.save().unwrap();
    let after = Lockfile::load(&root.join("lt.lock")).unwrap();
    let updated = after
        .packages
        .values()
        .find(|package| package.source.starts_with("git+"))
        .expect("git package");
    let file = updated
        .files
        .iter()
        .find(|file| file.path == "util.lt")
        .expect("util.lt lock hash");
    assert_eq!(file.sha256, sha256_hex(&original));
    assert_ne!(file.sha256, sha256_hex(b"tampered\n"));
}
