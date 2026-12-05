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

const USER: &str = "package user {\n  export struct User { name: Str }\n}\n";

#[test]
fn dependency_imports_resolve_relative_to_their_root() {
    let output = check(
        &[
            (
                "app.lt",
                "import user { User } \"acme/user\"\n\npackage app {\n\n  export struct App { user: User }\n}\n",
            ),
            ("acme/user.lt", USER),
            (
                "acme/helper.lt",
                "package helper {\n  export fn twice(x: Int) -> Int { x * 2 }\n}\n",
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
                "import user as acme_user { User as A } \"acme/user\"\n\
                 import user as other_user { User as B } \"other/user\"\n\n\
                 package app {\n\n  export struct App {\n    a: A\n    b: B\n  }\n}\n",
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
                "import user { User as A } \"acme/user\"\n\
                 import user { User as B } \"other/user\"\n\n\
                 package app {\n\n  export struct App { a: A, b: B }\n}\n",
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
                "import user \"acme/user\"\n\npackage app {\n  export fn f() -> Int { 1 }\n}\n",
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
            "import user \"acme/user\"\n\npackage app {\n  export fn f() -> Int { 1 }\n}\n",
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
                "import a \"a/a\"\nimport bee \"bee/bee\"\n\npackage app {\n  export fn f() -> Int {\n    a.value() + bee.value()\n  }\n}\n",
            ),
            (
                "a/a.lt",
                "import bee \"bee/bee\"\n\npackage a {\n  export fn value() -> Int { bee.value() }\n}\n",
            ),
            (
                "bee/bee.lt",
                "package bee {\n  export fn value() -> Int { 1 }\n}\n",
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
