//! Module loading: parse files, follow local and dependency imports, detect cycles.
//!
//! v3 rules:
//! - a file declares exactly one package, and the file stem matches its name;
//! - local imports are relative and extensionless (`./wallet/money`);
//! - external imports are `<key>/<path>` and resolved through `lt.toml`;
//! - package names are unique per dependency, not per build.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use lt_syntax::span::line_col_at;
use lt_syntax::{parse, Diagnostic, Span};

use crate::program::{Dependency, DependencyId, ImportInfo, Module, ModuleId, Program};

pub trait SourceLoader {
    fn read(&mut self, path: &Path) -> Option<String>;
}

pub struct FsLoader;

impl SourceLoader for FsLoader {
    fn read(&mut self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
}

#[derive(Default)]
pub struct MapLoader {
    pub files: HashMap<PathBuf, String>,
}

impl MapLoader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, path: &str, source: &str) {
        self.files
            .insert(normalize(PathBuf::from(path)), source.to_string());
    }
}

impl SourceLoader for MapLoader {
    fn read(&mut self, path: &Path) -> Option<String> {
        self.files.get(&normalize(path.to_path_buf())).cloned()
    }
}

/// A dependency resolved to a local package root.
#[derive(Debug, Clone)]
pub struct ResolvedDependency {
    /// Key as written in the importing manifest (`acme`, `utils`, …).
    pub key: String,
    /// Canonical identity used in the lock and in diagnostics.
    pub source: String,
    /// Directory containing the dependency's `lt.toml` and source files.
    pub root: PathBuf,
}

/// Resolves external imports. `lt-pkg` implements this; tests use a fake.
pub trait DependencyResolver {
    /// Root directory of the project that owns `entry` (nearest `lt.toml`,
    /// or the entry's directory when there is none).
    fn project_root(&mut self, entry: &Path) -> Result<PathBuf, String>;

    /// Resolve `key` declared by the package rooted at `from`.
    fn resolve(&mut self, from: &Path, key: &str) -> Result<ResolvedDependency, String>;
}

/// No manifest: external imports are an error.
pub struct NoDependencies;

impl DependencyResolver for NoDependencies {
    fn project_root(&mut self, entry: &Path) -> Result<PathBuf, String> {
        Ok(normalize(
            entry
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(".")),
        ))
    }

    fn resolve(&mut self, _from: &Path, key: &str) -> Result<ResolvedDependency, String> {
        Err(format!(
            "cannot resolve `{key}`: external imports need an `lt.toml`; run inside a project with dependencies"
        ))
    }
}

pub struct LoadResult {
    pub program: Program,
    pub diagnostics: Vec<(PathBuf, Diagnostic)>,
}

/// The built-in `Value` package. Loaded last, so every program can name
/// `Value` and `json.parse` has something to return.
pub const PRELUDE_PATH: &str = "__prelude__.lt";

pub const PRELUDE_SOURCE: &str = "\
package value {
  export enum Ordering {
    Less
    Equal
    Greater
  }

  export struct Pair<A, B> {
    first: A
    second: B
  }

  export struct Entry<K, V> {
    key: K
    value: V
  }

  export enum Value {
    Null
    Bool(Bool)
    Int(Int)
    Float(Float)
    Str(Str)
    Array(List<Value>)
    Object(Dict<Value>)
  }
}
";

pub fn load(entries: &[PathBuf], loader: &mut dyn SourceLoader) -> LoadResult {
    load_with_dependencies(entries, loader, &mut NoDependencies)
}

pub fn load_with_dependencies(
    entries: &[PathBuf],
    loader: &mut dyn SourceLoader,
    deps: &mut dyn DependencyResolver,
) -> LoadResult {
    let mut diagnostics = Vec::new();
    let root = match entries.first() {
        Some(entry) => match deps.project_root(entry) {
            Ok(root) => root,
            Err(message) => {
                diagnostics.push((
                    entry.clone(),
                    Diagnostic::error(message, Span::default(), 1, 1),
                ));
                normalize(
                    entry
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from(".")),
                )
            }
        },
        None => PathBuf::from("."),
    };

    let root_dependency = Dependency {
        id: 0,
        key: String::new(),
        source: "root".to_string(),
        root: root.clone(),
        is_root: true,
    };

    let mut state = Loader {
        loader,
        deps,
        modules: Vec::new(),
        dependencies: vec![root_dependency.clone()],
        dep_by_root: HashMap::from([(root, 0)]),
        by_path: HashMap::new(),
        by_name: HashMap::new(),
        stack: Vec::new(),
        diagnostics,
    };

    for entry in entries {
        state.load_local(normalize(entry.clone()), 0);
    }

    // The prelude loads last so existing module ids (and the `m1`, `m2` aliases
    // in generated code) do not shift when it appeared.
    match state.by_name.get(&(0, "value".to_string())).copied() {
        Some(module) => {
            let path = state.modules[module].path.clone();
            let span = state.modules[module].ast.span;
            let loc = line_col_at(&state.modules[module].source, span.start);
            state.diagnostics.push((
                path,
                Diagnostic::error(
                    "package name `value` is reserved for the built-in prelude".to_string(),
                    span,
                    loc.line,
                    loc.col,
                ),
            ));
        }
        None => {
            state.load_file(PathBuf::from(PRELUDE_PATH), PRELUDE_SOURCE.to_string(), 0);
        }
    }

    LoadResult {
        program: Program {
            modules: state.modules,
            dependencies: state.dependencies,
        },
        diagnostics: state.diagnostics,
    }
}

struct Loader<'a> {
    loader: &'a mut dyn SourceLoader,
    deps: &'a mut dyn DependencyResolver,
    modules: Vec<Module>,
    dependencies: Vec<Dependency>,
    dep_by_root: HashMap<PathBuf, DependencyId>,
    /// One package per file.
    by_path: HashMap<PathBuf, ModuleId>,
    /// Package names are unique per dependency.
    by_name: HashMap<(DependencyId, String), ModuleId>,
    stack: Vec<PathBuf>,
    diagnostics: Vec<(PathBuf, Diagnostic)>,
}

impl<'a> Loader<'a> {
    fn load_local(&mut self, path: PathBuf, dependency: DependencyId) -> Option<ModuleId> {
        let path = normalize(path);
        if let Some(position) = self.stack.iter().position(|p| p == &path) {
            self.cycle_error(position, &path);
            return None;
        }
        if let Some(module) = self.by_path.get(&path) {
            return Some(*module);
        }
        let Some(source) = self.loader.read(&path) else {
            self.diagnostics.push((
                path.clone(),
                Diagnostic::error(
                    format!("cannot read `{}`", path.display()),
                    Span::default(),
                    1,
                    1,
                ),
            ));
            return None;
        };

        let module = self.load_file(path.clone(), source, dependency);
        if let Some(module) = module {
            self.by_path.insert(path, module);
        }
        module
    }

    /// Parse one file, enforce the v3 file/package rules, mint its module, and
    /// resolve its imports.
    fn load_file(
        &mut self,
        path: PathBuf,
        source: String,
        dependency: DependencyId,
    ) -> Option<ModuleId> {
        let parsed = parse(&source);
        self.diagnostics
            .extend(parsed.diagnostics.into_iter().map(|d| (path.clone(), d)));

        let is_prelude = path == Path::new(PRELUDE_PATH);
        if !is_prelude && parsed.file.packages.len() != 1 {
            let message = if parsed.file.packages.is_empty() {
                "a file must declare exactly one `package`".to_string()
            } else {
                "a file may declare only one `package`".to_string()
            };
            let span = parsed
                .file
                .packages
                .get(1)
                .map(|package| package.span)
                .unwrap_or_default();
            let loc = line_col_at(&source, span.start);
            self.diagnostics.push((
                path.clone(),
                Diagnostic::error(message, span, loc.line, loc.col),
            ));
        }

        let package = parsed.file.packages.first()?.clone();

        if let Some(existing) = self
            .by_name
            .get(&(dependency, package.name.clone()))
            .copied()
        {
            let other = self.modules[existing].path.display().to_string();
            let loc = line_col_at(&source, package.span.start);
            self.diagnostics.push((
                path.clone(),
                Diagnostic::error(
                    format!(
                        "package `{}` is already declared in `{other}`; package names must be unique inside one dependency",
                        package.name
                    ),
                    package.span,
                    loc.line,
                    loc.col,
                ),
            ));
            return None;
        }

        let id = self.modules.len();
        self.modules.push(Module {
            id,
            path: path.clone(),
            dependency,
            source: source.clone(),
            name: package.name.clone(),
            ast: package.clone(),
            imports: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            functions: Vec::new(),
            bindings: Vec::new(),
            tests: Vec::new(),
        });
        self.by_name.insert((dependency, package.name.clone()), id);
        self.by_path.insert(path.clone(), id);

        self.stack.push(path.clone());

        let parent_dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let dependency_root = self.dependencies[dependency].root.clone();
        let mut resolved: Vec<ImportInfo> = Vec::new();
        let mut seen_bindings: Vec<String> = Vec::new();

        for decl in &parsed.file.imports {
            let child = if decl.path.starts_with("./") || decl.path.starts_with("../") {
                if decl.path.ends_with(".lt") {
                    let (line, col) = span_line_col(&source, decl.span);
                    self.diagnostics.push((
                        path.clone(),
                        Diagnostic::error(
                            "import specifiers no longer include `.lt`; write the package path only"
                                .to_string(),
                            decl.span,
                            line,
                            col,
                        ),
                    ));
                    None
                } else {
                    let target = normalize(parent_dir.join(format!("{}.lt", decl.path)));
                    self.load_local(target, dependency)
                }
            } else if decl.path.starts_with("http://") || decl.path.starts_with("https://") {
                let (line, col) = span_line_col(&source, decl.span);
                self.diagnostics.push((
                    path.clone(),
                    Diagnostic::error(
                        "URL imports were removed; declare the dependency in `lt.toml` and import `<key>/<path>`"
                            .to_string(),
                        decl.span,
                        line,
                        col,
                    ),
                ));
                None
            } else {
                match decl.path.split_once('/') {
                    Some((key, rest)) if !key.is_empty() && !rest.is_empty() => {
                        if rest.split('/').any(|part| part == ".." || part == ".") {
                            let (line, col) = span_line_col(&source, decl.span);
                            self.diagnostics.push((
                                path.clone(),
                                Diagnostic::error(
                                    "a dependency import may not escape its package root"
                                        .to_string(),
                                    decl.span,
                                    line,
                                    col,
                                ),
                            ));
                            None
                        } else {
                            match self.deps.resolve(&dependency_root, key) {
                                Ok(resolved_dep) => {
                                    let child_dependency =
                                        self.ensure_dependency(resolved_dep, dependency);
                                    let target = normalize(
                                        self.dependencies[child_dependency]
                                            .root
                                            .join(format!("{rest}.lt")),
                                    );
                                    self.load_local(target, child_dependency)
                                }
                                Err(message) => {
                                    let (line, col) = span_line_col(&source, decl.span);
                                    self.diagnostics.push((
                                        path.clone(),
                                        Diagnostic::error(message, decl.span, line, col),
                                    ));
                                    None
                                }
                            }
                        }
                    }
                    _ => {
                        let (line, col) = span_line_col(&source, decl.span);
                        self.diagnostics.push((
                            path.clone(),
                            Diagnostic::error(
                                format!(
                                    "import path `{}` must start with `./`, `../`, or `<key>/<path>`",
                                    decl.path
                                ),
                                decl.span,
                                line,
                                col,
                            ),
                        ));
                        None
                    }
                }
            };

            let Some(child) = child else {
                continue;
            };
            let target = &self.modules[child];
            if target.name != decl.package {
                let (line, col) = span_line_col(&source, decl.span);
                self.diagnostics.push((
                    path.clone(),
                    Diagnostic::error(
                        format!(
                            "`{}` does not declare `package {}` (declares `{}`)",
                            decl.path, decl.package, target.name
                        ),
                        decl.span,
                        line,
                        col,
                    ),
                ));
                continue;
            }

            let binding = decl.binding().to_string();
            if seen_bindings.contains(&binding) {
                let (line, col) = span_line_col(&source, decl.span);
                self.diagnostics.push((
                    path.clone(),
                    Diagnostic::error(
                        format!("`{binding}` is imported twice in this file"),
                        decl.span,
                        line,
                        col,
                    ),
                ));
                continue;
            }
            seen_bindings.push(binding.clone());

            resolved.push(ImportInfo {
                package: decl.package.clone(),
                binding,
                module: child,
                items: decl
                    .items
                    .iter()
                    .map(|item| crate::program::ImportItemInfo {
                        name: item.name.clone(),
                        binding: item.binding().to_string(),
                        span: item.span,
                    })
                    .collect(),
                is_export: decl.is_export,
                group_span: decl.group_span,
                group_size: decl.group_size,
                span: decl.span,
            });
        }

        self.modules[id].imports = resolved;
        self.stack.pop();
        Some(id)
    }

    fn ensure_dependency(
        &mut self,
        resolved: ResolvedDependency,
        parent: DependencyId,
    ) -> DependencyId {
        let root = normalize(resolved.root);
        if let Some(id) = self.dep_by_root.get(&root).copied() {
            // A package first reached through a transitive edge keeps that
            // edge as its key. When the root project also declares it
            // directly, promote it to the direct key so output paths depend on
            // the root manifest, not on traversal order.
            if self.dependencies[parent].is_root && self.dependencies[id].key.contains('/') {
                let old = self.dependencies[id].key.clone();
                self.dependencies[id].key = resolved.key.clone();
                let prefix = format!("{old}/");
                for dependency in &mut self.dependencies {
                    if let Some(rest) = dependency.key.strip_prefix(&prefix) {
                        dependency.key = format!("{}/{}", resolved.key, rest);
                    }
                }
            }
            return id;
        }
        let key = if self.dependencies[parent].is_root {
            resolved.key
        } else {
            format!("{}/{}", self.dependencies[parent].key, resolved.key)
        };
        let id = self.dependencies.len();
        self.dependencies.push(Dependency {
            id,
            key,
            source: resolved.source,
            root: root.clone(),
            is_root: false,
        });
        self.dep_by_root.insert(root, id);
        id
    }

    fn cycle_error(&mut self, position: usize, path: &Path) {
        let mut chain: Vec<String> = self.stack[position..]
            .iter()
            .map(|p| self.display_path(p))
            .collect();
        chain.push(self.display_path(path));
        self.diagnostics.push((
            path.to_path_buf(),
            Diagnostic::error(
                format!("import cycle: {}", chain.join(" -> ")),
                Span::default(),
                1,
                1,
            ),
        ));
    }

    fn display_path(&self, path: &Path) -> String {
        self.modules
            .iter()
            .find(|module| module.path == path)
            .map(|module| {
                let dependency = &self.dependencies[module.dependency];
                if dependency.is_root {
                    path.display().to_string()
                } else {
                    format!("{}/{}", dependency.key, module.name)
                }
            })
            .unwrap_or_else(|| path.display().to_string())
    }
}

fn span_line_col(source: &str, span: Span) -> (u32, u32) {
    let loc = line_col_at(source, span.start);
    (loc.line, loc.col)
}

/// Lexically normalize a path: drop `.`, resolve `..`, keep it relative.
pub fn normalize(path: PathBuf) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}
