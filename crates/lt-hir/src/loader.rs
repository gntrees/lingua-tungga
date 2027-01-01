//! Module loading: parse files, follow local and dependency imports, detect cycles.
//!
//! v3 rules:
//! - a file declares exactly one package, and the file stem matches its name;
//! - local imports are relative and extensionless (`./wallet/money`);
//! - external imports are `<key>/<path>` and resolved through `lt.toml`;
//! - package names are unique per dependency, not per build.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use lt_syntax::ast;
use lt_syntax::span::line_col_at;
use lt_syntax::{parse, Diagnostic, Span};

use crate::program::{Dependency, DependencyId, ImportInfo, Module, ModuleId, Program};

pub trait SourceLoader {
    fn read(&mut self, path: &Path) -> Option<String>;
    /// Every `.lt` file under `root`, in deterministic order. v4 resolves a
    /// package by name, so the loader needs to index a dependency's files.
    fn list(&mut self, root: &Path) -> Vec<PathBuf>;
}

/// True when a `.lt` path is a pure-LT config file rather than a project source
/// Package: root `lt.config.lt` and files under an `lt.profiles` directory.
pub fn is_config_lt_path(path: &Path) -> bool {
    if path.extension().and_then(|ext| ext.to_str()) != Some("lt") {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    if path.file_name().and_then(|name| name.to_str()) == Some("lt.config.lt") {
        return parent.join("lt.toml").is_file();
    }
    if parent.file_name().and_then(|name| name.to_str()) == Some("lt.profiles") {
        return parent
            .parent()
            .is_some_and(|root| root.join("lt.toml").is_file());
    }
    false
}

pub struct FsLoader;

impl FsLoader {
    fn collect(root: &Path, out: &mut Vec<PathBuf>, visited: &mut HashSet<PathBuf>) {
        let Ok(canonical) = std::fs::canonicalize(root) else {
            return;
        };
        if !visited.insert(canonical) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            // Follow symlinks for files and acyclic directories, but track the
            // canonical directory paths already visited so symlink loops are
            // skipped instead of recursing forever.
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_dir() {
                if matches!(
                    name,
                    ".git" | "target" | "out" | "node_modules" | "lt.profiles"
                ) {
                    continue;
                }
                Self::collect(&path, out, visited);
            } else if ft.is_file()
                && path.extension().and_then(|ext| ext.to_str()) == Some("lt")
                && !is_config_lt_path(&path)
            {
                out.push(normalize(path));
            }
        }
    }
}

impl SourceLoader for FsLoader {
    fn read(&mut self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn list(&mut self, root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        Self::collect(&normalize(root.to_path_buf()), &mut out, &mut visited);
        out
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

    fn list(&mut self, root: &Path) -> Vec<PathBuf> {
        let root = normalize(root.to_path_buf());
        let mut out: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|path| {
                path.extension().and_then(|ext| ext.to_str()) == Some("lt")
                    && !is_config_lt_path(path)
                    && (root == Path::new(".") || path.starts_with(&root))
            })
            .cloned()
            .collect();
        out.sort();
        out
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

/// A `.lt` file loaded as a package entry inside a direct dependency instead
/// of as a root-project entry.
#[derive(Debug, Clone)]
pub struct DependencyEntry {
    pub dependency: ResolvedDependency,
    pub path: PathBuf,
}

/// The built-in `Value` package. Loaded last, so every program can name
/// `Value` and `json.parse` has something to return.
pub const PRELUDE_PATH: &str = "__prelude__.lt";

pub const PRELUDE_SOURCE: &str = "\
value :: package {
  Ordering :: enum {
    Less
    Equal
    Greater
  }

  Pair<A, B> :: struct {
    first: A
    second: B
  }

  Entry<K, V> :: struct {
    key: K
    value: V
  }

  Value :: enum {
    Null
    Bool(Bool)
    Int(I64)
    Number(JsonNumber)
    Str(Utf8)
    Array(List<Value>)
    Object(Dict<Value>)
  }

  NumError :: enum {
    DivisionByZero
    Overflow
    ScaleOverflow
    NonTerminating
  }

  Rounding :: enum {
    HalfEven
    HalfUp
    Trunc
    Floor
    Ceil
  }

  expose { Entry, NumError, Ordering, Pair, Rounding, Value }
}
";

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
                let parts: Vec<_> = current.components().collect();
                let other: Vec<_> = parent.components().collect();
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
    root.unwrap_or_else(|| PathBuf::from("."))
}

pub fn load(entries: &[PathBuf], loader: &mut dyn SourceLoader) -> LoadResult {
    load_with_dependencies(entries, loader, &mut NoDependencies)
}

pub fn load_with_dependencies(
    entries: &[PathBuf],
    loader: &mut dyn SourceLoader,
    deps: &mut dyn DependencyResolver,
) -> LoadResult {
    load_with_dependency_entries(entries, &[], loader, deps)
}

pub fn load_with_dependency_entries(
    entries: &[PathBuf],
    dependency_entries: &[DependencyEntry],
    loader: &mut dyn SourceLoader,
    deps: &mut dyn DependencyResolver,
) -> LoadResult {
    let mut diagnostics = Vec::new();
    let root = match entries.first() {
        Some(entry) => match deps.project_root(entry) {
            Ok(manifest_root) => {
                // v4 resolves packages by name, so the index must cover the
                // common root of every entry, not just the first entry's dir.
                let entries_root = common_root(entries);
                let absolute = |path: &Path| {
                    if path.is_absolute() {
                        normalize(path.to_path_buf())
                    } else {
                        normalize(
                            std::env::current_dir()
                                .unwrap_or_else(|_| PathBuf::from("."))
                                .join(path),
                        )
                    }
                };
                if absolute(&entries_root).starts_with(absolute(&manifest_root)) {
                    manifest_root
                } else {
                    entries_root
                }
            }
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
        by_file: HashMap::new(),
        by_name: HashMap::new(),
        package_index: HashMap::new(),
        index_diagnostics: HashMap::new(),
        std_dependency: None,
        diagnostics,
    };

    for entry in entries {
        let _ = state.load_local(normalize(entry.clone()), 0);
    }
    for entry in dependency_entries {
        let dependency = state.ensure_dependency(entry.dependency.clone(), 0);
        let _ = state.load_local(normalize(entry.path.clone()), dependency);
    }

    // The compiler core prelude loads last so existing module ids (and the
    // `m1`, `m2` aliases in generated code) do not shift when it appeared.
    // Pseudo-package names are no longer reserved: stdlib packages are imported
    // explicitly from the built-in `std` dependency.
    state.load_prelude();

    check_import_cycles(&state.modules, &mut state.diagnostics);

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
    /// Modules declared by one file; v4 files may hold several packages.
    by_file: HashMap<PathBuf, Vec<ModuleId>>,
    /// Package names are unique per dependency.
    by_name: HashMap<(DependencyId, String), ModuleId>,
    /// Lazily built `package name -> declaring file` index per dependency.
    package_index: HashMap<DependencyId, HashMap<String, PathBuf>>,
    /// Syntax diagnostics seen while indexing a dependency's files. Emitted
    /// when an import cannot find its package so the parse error is not lost.
    index_diagnostics: HashMap<DependencyId, Vec<(PathBuf, Diagnostic)>>,
    /// Built-in dependency id for the compiler-shipped `std` packages.
    std_dependency: Option<DependencyId>,
    diagnostics: Vec<(PathBuf, Diagnostic)>,
}

impl<'a> Loader<'a> {
    fn load_prelude(&mut self) {
        let parsed = parse(PRELUDE_SOURCE);
        self.diagnostics.extend(
            parsed
                .diagnostics
                .into_iter()
                .map(|d| (PathBuf::from(PRELUDE_PATH), d)),
        );
        let Some(package) = parsed.file.packages.first() else {
            return;
        };
        let id = self.modules.len();
        self.modules.push(Module {
            id,
            path: PathBuf::from(PRELUDE_PATH),
            dependency: 0,
            source: PRELUDE_SOURCE.to_string(),
            name: package.name.clone(),
            is_native: false,
            is_stdlib: false,
            ast: package.clone(),
            imports: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            handles: Vec::new(),
            functions: Vec::new(),
            ghost_functions: Vec::new(),
            bindings: Vec::new(),
            tests: Vec::new(),
            refines: Vec::new(),
            aliases: Vec::new(),
            models: Vec::new(),
        });
    }

    fn ensure_std_dependency(&mut self) -> DependencyId {
        if let Some(id) = self.std_dependency {
            return id;
        }
        let id = self.dependencies.len();
        self.dependencies.push(Dependency {
            id,
            key: "std".to_string(),
            source: "std".to_string(),
            root: PathBuf::from("__std__"),
            is_root: false,
        });
        self.std_dependency = Some(id);
        id
    }

    fn ensure_std_module(&mut self, package: &str) -> ModuleId {
        let dependency = self.ensure_std_dependency();
        if let Some(id) = self
            .by_name
            .get(&(dependency, package.to_string()))
            .copied()
        {
            return id;
        }
        let source = format!("{package} :: package {{\n}}\n");
        let parsed = parse(&source);
        let Some(ast_package) = parsed.file.packages.first().cloned() else {
            return usize::MAX;
        };
        let id = self.modules.len();
        self.modules.push(Module {
            id,
            path: PathBuf::from(format!("__std__/{package}.lt")),
            dependency,
            source,
            name: package.to_string(),
            is_native: false,
            is_stdlib: true,
            ast: ast_package,
            imports: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            handles: Vec::new(),
            functions: Vec::new(),
            ghost_functions: Vec::new(),
            bindings: Vec::new(),
            tests: Vec::new(),
            refines: Vec::new(),
            aliases: Vec::new(),
            models: Vec::new(),
        });
        self.by_name.insert((dependency, package.to_string()), id);
        id
    }

    fn load_local(&mut self, path: PathBuf, dependency: DependencyId) -> Vec<ModuleId> {
        let path = normalize(path);
        if let Some(modules) = self.by_file.get(&path) {
            return modules.clone();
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
            return Vec::new();
        };
        self.load_file(path, source, dependency)
    }

    /// Parse one file, mint one module per `package` block, then resolve each
    /// package's imports by name.
    fn load_file(
        &mut self,
        path: PathBuf,
        source: String,
        dependency: DependencyId,
    ) -> Vec<ModuleId> {
        let parsed = parse(&source);
        self.diagnostics
            .extend(parsed.diagnostics.into_iter().map(|d| (path.clone(), d)));

        for decl in &parsed.file.imports {
            let (line, col) = span_line_col(&source, decl.span);
            self.diagnostics.push((
                path.clone(),
                Diagnostic::error(
                    "use declarations must be inside a `package` block; move this use declaration into the package that uses it"
                        .to_string(),
                    decl.span,
                    line,
                    col,
                ),
            ));
        }

        if parsed.file.packages.is_empty() {
            self.diagnostics.push((
                path.clone(),
                Diagnostic::error(
                    "a file must declare at least one `package`".to_string(),
                    Span::default(),
                    1,
                    1,
                ),
            ));
            return Vec::new();
        }

        let mut registered = Vec::new();
        for package in &parsed.file.packages {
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
                continue;
            }
            let id = self.modules.len();
            self.modules.push(Module {
                id,
                path: path.clone(),
                dependency,
                source: source.clone(),
                name: package.name.clone(),
                is_native: package.is_native(),
                is_stdlib: false,
                ast: package.clone(),
                imports: Vec::new(),
                structs: Vec::new(),
                enums: Vec::new(),
                handles: Vec::new(),
                functions: Vec::new(),
                ghost_functions: Vec::new(),
                bindings: Vec::new(),
                tests: Vec::new(),
                refines: Vec::new(),
                aliases: Vec::new(),
                models: Vec::new(),
            });
            self.by_name.insert((dependency, package.name.clone()), id);
            registered.push(id);
        }
        self.by_file.insert(path.clone(), registered.clone());

        let dependency_root = self.dependencies[dependency].root.clone();
        for id in registered.clone() {
            let package = self.modules[id].ast.clone();
            let mut resolved: Vec<ImportInfo> = Vec::new();
            let mut seen_bindings: Vec<String> = Vec::new();
            for decl in &package.imports {
                if !decl.path.is_empty() {
                    let (line, col) = span_line_col(&source, decl.span);
                    self.diagnostics.push((
                        path.clone(),
                        Diagnostic::error(
                            format!(
                                "path use `{}` is not supported; write `{} :: use` or `{} :: use \"<key>\"`",
                                decl.path, decl.package, decl.package
                            ),
                            decl.span,
                            line,
                            col,
                        ),
                    ));
                    continue;
                }
                match self.resolve_import(decl, dependency, &dependency_root) {
                    Ok(child) => {
                        let binding = decl.binding().to_string();
                        if seen_bindings.contains(&binding) {
                            let (line, col) = span_line_col(&source, decl.span);
                            self.diagnostics.push((
                                path.clone(),
                                Diagnostic::error(
                                    format!("`{binding}` is bound twice by use declarations in this package"),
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
                                    alias: item.alias.clone(),
                                    is_export: item.is_export,
                                    span: item.span,
                                })
                                .collect(),
                            group_span: decl.group_span,
                            group_size: decl.group_size,
                            span: decl.span,
                        });
                    }
                    Err(message) => {
                        let (line, col) = span_line_col(&source, decl.span);
                        self.diagnostics.push((
                            path.clone(),
                            Diagnostic::error(message, decl.span, line, col),
                        ));
                    }
                }
            }
            self.modules[id].imports = resolved;
        }
        registered
    }

    fn resolve_import(
        &mut self,
        decl: &ast::ImportDecl,
        importing: DependencyId,
        dependency_root: &Path,
    ) -> Result<ModuleId, String> {
        if decl.from.as_deref() == Some("std") {
            if !crate::std_catalog::is_std_package(&decl.package) {
                return Err(format!("`std` has no package `{}`", decl.package));
            }
            return Ok(self.ensure_std_module(&decl.package));
        }
        let target_dependency = match &decl.from {
            Some(key) => {
                let resolved = self.deps.resolve(dependency_root, key)?;
                self.ensure_dependency(resolved, importing)
            }
            None => importing,
        };
        if let Some(id) = self
            .by_name
            .get(&(target_dependency, decl.package.clone()))
            .copied()
        {
            return Ok(id);
        }
        let path = match self.index_package(target_dependency, &decl.package) {
            Some(path) => path,
            None => {
                if let Some(diagnostics) = self.index_diagnostics.remove(&target_dependency) {
                    self.diagnostics.extend(diagnostics);
                }
                return Err(format!(
                    "package `{}` was not found in {}",
                    decl.package,
                    self.dependency_label(target_dependency)
                ));
            }
        };
        self.load_local(path, target_dependency);
        self.by_name
            .get(&(target_dependency, decl.package.clone()))
            .copied()
            .ok_or_else(|| format!("package `{}` failed to load", decl.package))
    }

    /// Index a dependency's packages by parsing its files once.
    fn index_package(&mut self, dependency: DependencyId, name: &str) -> Option<PathBuf> {
        if !self.package_index.contains_key(&dependency) {
            let root = self.dependencies[dependency].root.clone();
            let mut index: HashMap<String, PathBuf> = HashMap::new();
            let mut index_diagnostics: Vec<(PathBuf, Diagnostic)> = Vec::new();
            for path in self.loader.list(&root) {
                if let Some(source) = self.loader.read(&path) {
                    let parsed = parse(&source);
                    index_diagnostics
                        .extend(parsed.diagnostics.into_iter().map(|d| (path.clone(), d)));
                    for package in parsed.file.packages {
                        if let Some(existing) = index.get(&package.name) {
                            if existing != &path {
                                let loc = line_col_at(&source, package.span.start);
                                self.diagnostics.push((
                                    path.clone(),
                                    Diagnostic::error(
                                        format!(
                                            "package `{}` is already declared in `{}`; package names must be unique inside one dependency",
                                            package.name,
                                            existing.display()
                                        ),
                                        package.span,
                                        loc.line,
                                        loc.col,
                                    ),
                                ));
                            }
                            continue;
                        }
                        index.insert(package.name, path.clone());
                    }
                }
            }
            self.package_index.insert(dependency, index);
            if !index_diagnostics.is_empty() {
                self.index_diagnostics
                    .entry(dependency)
                    .or_default()
                    .extend(index_diagnostics);
            }
        }
        self.package_index.get(&dependency)?.get(name).cloned()
    }

    fn dependency_label(&self, dependency: DependencyId) -> String {
        let dependency = &self.dependencies[dependency];
        if dependency.is_root {
            "the root project".to_string()
        } else {
            format!("dependency `{}`", dependency.key)
        }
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
}

/// Report cycles in the resolved package graph. Loading registers a package
/// before resolving its imports, so a cycle never recurses; it is reported here.
fn check_import_cycles(modules: &[Module], diagnostics: &mut Vec<(PathBuf, Diagnostic)>) {
    fn visit(
        id: ModuleId,
        modules: &[Module],
        state: &mut [u8],
        stack: &mut Vec<ModuleId>,
        diagnostics: &mut Vec<(PathBuf, Diagnostic)>,
    ) {
        match state[id] {
            1 => {
                if let Some(position) = stack.iter().position(|item| *item == id) {
                    let mut chain: Vec<String> = stack[position..]
                        .iter()
                        .map(|item| modules[*item].name.clone())
                        .collect();
                    chain.push(modules[id].name.clone());
                    let module = &modules[id];
                    let loc = line_col_at(&module.source, module.ast.span.start);
                    diagnostics.push((
                        module.path.clone(),
                        Diagnostic::error(
                            format!("use cycle: {}", chain.join(" -> ")),
                            module.ast.span,
                            loc.line,
                            loc.col,
                        ),
                    ));
                }
                return;
            }
            2 => return,
            _ => {}
        }
        state[id] = 1;
        stack.push(id);
        for import in &modules[id].imports {
            visit(import.module, modules, state, stack, diagnostics);
        }
        stack.pop();
        state[id] = 2;
    }

    let mut state = vec![0u8; modules.len()];
    let mut stack = Vec::new();
    for id in 0..modules.len() {
        visit(id, modules, &mut state, &mut stack, diagnostics);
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
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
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

#[cfg(all(test, unix))]
mod symlink_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("lt-loader-{}-{}-{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn fs_loader_list_does_not_follow_directory_symlink_loops() {
        let dir = temp_root("loop");
        std::fs::write(dir.join("pkg.lt"), "p :: package {}\n").unwrap();
        std::os::unix::fs::symlink(".", dir.join("loop")).unwrap();
        std::os::unix::fs::symlink(&dir, dir.join("self_loop")).unwrap();
        let listed = FsLoader.list(&dir);
        assert_eq!(listed, vec![normalize(dir.join("pkg.lt"))]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fs_loader_list_includes_symlinked_files_and_acyclic_dirs() {
        let base = temp_root("acyclic");
        let root = base.join("root");
        let external = base.join("external");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(external.join("sub")).unwrap();
        std::fs::write(root.join("main.lt"), "main :: package {}\n").unwrap();
        std::fs::write(external.join("linked.lt"), "linked :: package {}\n").unwrap();
        std::fs::write(
            external.join("sub").join("nested.lt"),
            "nested :: package {}\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(external.join("linked.lt"), root.join("file_link.lt")).unwrap();
        std::os::unix::fs::symlink(&external, root.join("dir_link")).unwrap();
        std::os::unix::fs::symlink(".", root.join("loop")).unwrap();

        let listed = FsLoader.list(&root);
        assert!(
            listed.contains(&normalize(root.join("main.lt"))),
            "plain file missing: {listed:?}"
        );
        assert!(
            listed.contains(&normalize(root.join("file_link.lt"))),
            "symlinked .lt file missing: {listed:?}"
        );
        assert!(
            listed.contains(&normalize(root.join("dir_link").join("linked.lt"))),
            "file through acyclic dir symlink missing: {listed:?}"
        );
        assert!(
            listed.contains(&normalize(
                root.join("dir_link").join("sub").join("nested.lt")
            )),
            "nested file through acyclic dir symlink missing: {listed:?}"
        );
        assert!(
            !listed
                .iter()
                .any(|path| path.to_string_lossy().contains("loop")),
            "symlink loop entries must be skipped: {listed:?}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
