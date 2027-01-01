use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lt_hir::{check_entries_with_dependencies, DependencyResolver, MapLoader, ResolvedDependency};

struct FakeDependencies {
    project: PathBuf,
    edges: HashMap<(PathBuf, String), ResolvedDependency>,
}

impl FakeDependencies {
    fn new(project: &str) -> Self {
        Self {
            project: PathBuf::from(project),
            edges: HashMap::new(),
        }
    }

    fn edge(mut self, from: &str, key: &str, root: &str) -> Self {
        self.edges.insert(
            (PathBuf::from(from), key.to_string()),
            ResolvedDependency {
                key: key.to_string(),
                source: format!("test+{root}"),
                root: PathBuf::from(root),
            },
        );
        self
    }
}

impl DependencyResolver for FakeDependencies {
    fn project_root(&mut self, _entry: &Path) -> Result<PathBuf, String> {
        Ok(self.project.clone())
    }

    fn resolve(&mut self, from: &Path, key: &str) -> Result<ResolvedDependency, String> {
        self.edges
            .get(&(from.to_path_buf(), key.to_string()))
            .cloned()
            .ok_or_else(|| format!("unexpected dependency `{key}` from `{}`", from.display()))
    }
}

fn check(
    files: &[(&str, &str)],
    dependencies: FakeDependencies,
    entry: &str,
) -> lt_hir::CheckOutput {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let mut dependencies = dependencies;
    check_entries_with_dependencies(&[PathBuf::from(entry)], &mut loader, &mut dependencies)
}

fn messages(output: &lt_hir::CheckOutput) -> Vec<String> {
    output
        .diagnostics
        .iter()
        .map(|file| file.diagnostic.message.clone())
        .collect()
}

const USER: &str = "user :: package {\n  User :: struct { name: Utf8 }\n\n  expose { User }\n}\n";

#[test]
fn dependency_imports_resolve_relative_to_their_root() {
    let output = check(
        &[
            (
                "app.lt",
                "app :: package {\n  user as acme_user { User } :: use \"acme\"\n\n  App :: struct { user: User }\n\n  expose { App }\n}\n",
            ),
            ("acme/user.lt", USER),
            (
                "acme/helper.lt",
                "helper :: package {\n  twice :: (x: I64) -> Result<I64, NumError> { x * 2 }\n\n  expose { twice }\n}\n",
            ),
        ],
        FakeDependencies::new(".").edge(".", "acme", "acme"),
        "app.lt",
    );
    assert!(output.is_ok(), "{:#?}", output.diagnostics);
    assert_eq!(output.program.dependencies.len(), 2);
    assert!(output
        .program
        .modules
        .iter()
        .any(|module| module.dependency != 0 && module.name == "user"));
}

#[test]
fn two_dependencies_may_share_a_package_name() {
    let output = check(
        &[
            (
                "app.lt",
                "app :: package {\n  user as acme_user { User as A } :: use \"acme\"\n  user as other_user { User as B } :: use \"other\"\n\n  App :: struct {\n    a: A\n    b: B\n  }\n\n  expose { App }\n}\n",
            ),
            ("acme/user.lt", USER),
            ("other/user.lt", USER),
        ],
        FakeDependencies::new(".")
            .edge(".", "acme", "acme")
            .edge(".", "other", "other"),
        "app.lt",
    );
    assert!(output.is_ok(), "{:#?}", output.diagnostics);
}

#[test]
fn same_name_without_alias_is_rejected_at_the_binding() {
    let output = check(
        &[
            (
                "app.lt",
                "app :: package {\n  user { User as A } :: use \"acme\"\n  user { User as B } :: use \"other\"\n\n  App :: struct { a: A, b: B }\n\n  expose { App }\n}\n",
            ),
            ("acme/user.lt", USER),
            ("other/user.lt", USER),
        ],
        FakeDependencies::new(".")
            .edge(".", "acme", "acme")
            .edge(".", "other", "other"),
        "app.lt",
    );
    let messages = messages(&output);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("imported twice")),
        "{messages:#?}"
    );
}

#[test]
fn unused_import_is_an_error() {
    let output = check(
        &[
            (
                "app.lt",
                "app :: package {\n  user :: use \"acme\"\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
            ),
            ("acme/user.lt", USER),
        ],
        FakeDependencies::new(".").edge(".", "acme", "acme"),
        "app.lt",
    );
    let messages = messages(&output);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("never used")),
        "{messages:#?}"
    );
}

#[test]
fn external_import_needs_a_manifest() {
    let output = check(
        &[(
            "app.lt",
            "app :: package {\n  user :: use \"acme\"\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
        )],
        FakeDependencies::new("."),
        "app.lt",
    );
    let messages = messages(&output);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unexpected dependency")),
        "{messages:#?}"
    );
}

#[test]
fn a_direct_dependency_promotes_its_key_even_when_reached_transitively_first() {
    let output = check(
        &[
            (
                "app.lt",
                "app :: package {\n  a :: use \"a\"\n  bee :: use \"bee\"\n  f :: () -> Result<I64, NumError> {\n    a.value() + bee.value()\n  }\n\n  expose { f }\n}\n",
            ),
            (
                "a/a.lt",
                "a :: package {\n  bee :: use \"bee\"\n  value :: () -> I64 { bee.value() }\n\n  expose { value }\n}\n",
            ),
            (
                "bee/bee.lt",
                "bee :: package {\n  value :: () -> I64 { 1 }\n\n  expose { value }\n}\n",
            ),
        ],
        FakeDependencies::new(".")
            .edge(".", "a", "a")
            .edge(".", "bee", "bee")
            .edge("a", "bee", "bee"),
        "app.lt",
    );
    assert!(output.is_ok(), "{:#?}", output.diagnostics);
    let bee = output
        .program
        .dependencies
        .iter()
        .find(|dependency| dependency.root == Path::new("bee"))
        .expect("bee dependency");
    assert_eq!(bee.key, "bee");
}

#[test]
fn built_in_std_resolves_without_a_manifest_dependency() {
    let output = check(
        &[(
            "app.lt",
            "app :: package {\n  list { List } :: use \"std\"\n\n  f :: (xs: List<I64>) -> U64 {\n    xs.len()\n  }\n\n  expose { f }\n}\n",
        )],
        FakeDependencies::new(".").edge(".", "std", "evil"),
        "app.lt",
    );
    assert!(output.is_ok(), "{:#?}", output.diagnostics);
    let std_dep = output
        .program
        .dependencies
        .iter()
        .find(|dependency| dependency.key == "std")
        .expect("built-in std dependency");
    assert_eq!(std_dep.source, "std");
    assert!(output
        .program
        .modules
        .iter()
        .any(|module| module.is_stdlib && module.name == "list"));
    assert!(!output
        .program
        .dependencies
        .iter()
        .any(|dependency| dependency.root == Path::new("evil")));
}

#[test]
fn unknown_std_package_is_rejected() {
    let output = check(
        &[("app.lt", "app :: package {\n  nope :: use \"std\"\n}\n")],
        FakeDependencies::new("."),
        "app.lt",
    );
    let messages = messages(&output);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("`std` has no package `nope`")),
        "{messages:#?}"
    );
}

#[test]
fn dependency_parse_error_is_reported_when_package_lookup_fails() {
    let output = check(
        &[
            (
                "app.lt",
                "app :: package {\n  user :: use \"acme\"\n  f :: () -> I64 { 1 }\n\n  expose { f }\n}\n",
            ),
            (
                "acme/broken.lt",
                "user :: package {\n  x :: () -> I64 {\n",
            ),
        ],
        FakeDependencies::new(".").edge(".", "acme", "acme"),
        "app.lt",
    );
    let messages = messages(&output);
    assert!(
        output
            .diagnostics
            .iter()
            .any(|file| { file.path.ends_with(Path::new("acme").join("broken.lt")) }),
        "expected the dependency parse diagnostic, got {messages:#?}"
    );
}
