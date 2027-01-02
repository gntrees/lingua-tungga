//! Resolved program graph and type checker for Lingua Tungga.
//!
//! The typed lowering (IR) lands in M3; today this crate owns module
//! resolution, import validation, symbol tables, and body type checking.

pub mod check;
pub mod loader;
pub mod predicate;
pub mod program;
pub mod std_catalog;
pub mod types;

use std::path::PathBuf;

use lt_syntax::Diagnostic;

pub use check::{check_program, visible_to};
pub use loader::{
    is_config_lt_path, load, load_with_dependencies, load_with_dependency_entries, normalize,
    DependencyEntry, DependencyResolver, FsLoader, MapLoader, NoDependencies, ResolvedDependency,
    SourceLoader, PRELUDE_PATH,
};
pub use program::{
    builtin_enum, runtime_check_name, AliasInfo, BindingInfo, DeclKind, Dependency, DependencyId,
    EnumInfo, FieldInfo, FnInfo, HandleInfo, ImportInfo, ImportItemInfo, ModelInfo, Module,
    ModuleId, Program, RefineInfo, StructInfo, TestInfo, VariantInfo,
};
pub use types::{
    fixed_int_for, parse_decimal_literal, parse_decimal_literal_for, parse_endian_helper,
    parse_integer_magnitude, parse_signed_decimal_literal, BoundaryMode, DecimalLit, DecimalWidth,
    FixedInt, IntegerLiteralError, Refs, TextType, Ty, TypeName, TypeTable,
};

/// A diagnostic together with the file it belongs to.
#[derive(Debug, Clone)]
pub struct FileDiagnostic {
    pub path: PathBuf,
    pub diagnostic: Diagnostic,
}

#[derive(Debug)]
pub struct CheckOutput {
    pub program: Program,
    pub diagnostics: Vec<FileDiagnostic>,
    pub types: TypeTable,
    /// Name uses and the declarations they resolve to, for go-to-definition
    /// and document highlights.
    pub refs: Refs,
}

/// Load `entries` plus their imports, then type check the whole graph.
pub fn check_entries(entries: &[PathBuf], loader: &mut dyn SourceLoader) -> CheckOutput {
    check_entries_with_dependencies(entries, loader, &mut NoDependencies)
}

pub fn check_entries_with_dependencies(
    entries: &[PathBuf],
    loader: &mut dyn SourceLoader,
    deps: &mut dyn DependencyResolver,
) -> CheckOutput {
    check_entries_with_dependency_entries(entries, &[], loader, deps)
}

/// Check root entries plus explicit dependency package entries in one program.
pub fn check_entries_with_dependency_entries(
    entries: &[PathBuf],
    dependency_entries: &[DependencyEntry],
    loader: &mut dyn SourceLoader,
    deps: &mut dyn DependencyResolver,
) -> CheckOutput {
    let loaded = load_with_dependency_entries(entries, dependency_entries, loader, deps);

    // If a file could not be read, parsed, or fetched, type checking would only
    // add cascading "unknown type" noise. Report the load errors instead.
    if !loaded.diagnostics.is_empty() {
        return CheckOutput {
            program: loaded.program,
            diagnostics: loaded
                .diagnostics
                .into_iter()
                .map(|(path, diagnostic)| FileDiagnostic { path, diagnostic })
                .collect(),
            types: TypeTable::default(),
            refs: Refs::default(),
        };
    }

    let (program, module_diagnostics, types, refs) = check_program(loaded.program);

    let mut diagnostics: Vec<FileDiagnostic> = loaded
        .diagnostics
        .into_iter()
        .map(|(path, diagnostic)| FileDiagnostic { path, diagnostic })
        .collect();

    diagnostics.extend(
        module_diagnostics
            .into_iter()
            .map(|(module, diagnostic)| FileDiagnostic {
                path: program.modules[module].path.clone(),
                diagnostic,
            }),
    );

    CheckOutput {
        program,
        diagnostics,
        types,
        refs,
    }
}

impl CheckOutput {
    pub fn is_ok(&self) -> bool {
        self.diagnostics.is_empty()
    }
}
