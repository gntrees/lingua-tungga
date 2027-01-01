//! The resolved program: packages, imports, and declaration tables.
//!
//! In v2 the semantic unit is a **package**, not a file. A file with three
//! `package` blocks yields three [`Module`]s sharing one path and one source.
//! `ModuleId` is therefore the package's identity, which keeps
//! `TypeName { module, name }` meaningful.

use std::path::PathBuf;

use lt_syntax::ast;
use lt_syntax::Span;

use crate::types::{substitute, Ty, TypeName};

pub type ModuleId = usize;
pub type DependencyId = usize;

/// One source of packages: the root project or an external dependency.
///
/// `key` is the path used in import specifiers: empty for the root project,
/// `acme` for a direct dependency, `acme/utils` for a transitive one.
#[derive(Debug, Clone)]
pub struct Dependency {
    pub id: DependencyId,
    pub key: String,
    /// `root` for the project itself, otherwise the canonical source identity.
    pub source: String,
    /// Package root: the directory that contains `lt.toml` and source files.
    pub root: PathBuf,
    pub is_root: bool,
}

#[derive(Debug)]
pub struct Program {
    pub modules: Vec<Module>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug)]
pub struct Module {
    pub id: ModuleId,
    /// Local path, or a checked-out path for an external dependency.
    pub path: PathBuf,
    /// Which dependency (root project or external source) declares this module.
    pub dependency: DependencyId,
    pub source: String,
    /// Package name as written in `package <name> { … }`.
    pub name: String,
    /// True for `name :: native { … }` packages.
    pub is_native: bool,
    /// True for compiler-shipped packages in the built-in `std` dependency.
    pub is_stdlib: bool,
    pub ast: ast::PackageDecl,
    pub imports: Vec<ImportInfo>,
    pub structs: Vec<StructInfo>,
    pub enums: Vec<EnumInfo>,
    pub handles: Vec<HandleInfo>,
    pub functions: Vec<FnInfo>,
    /// Ghost `spec` helpers. Kept out of `functions` so codegen and the
    /// runtime/API surfaces never see them, but type-checked like functions
    /// and resolvable from spec expressions.
    pub ghost_functions: Vec<FnInfo>,
    pub bindings: Vec<BindingInfo>,
    pub tests: Vec<TestInfo>,
    /// Ghost refinement declarations, erased to their base `Ty` in signatures.
    pub refines: Vec<RefineInfo>,
    /// Transparent, erased type aliases.
    pub aliases: Vec<AliasInfo>,
    /// Ghost `verify.model` declarations (metadata only; never lowered).
    pub models: Vec<ModelInfo>,
}

impl Module {
    /// Native procedures whose implementation must come from a provider.
    pub fn impl_functions(&self) -> Vec<&FnInfo> {
        if !self.is_native {
            return Vec::new();
        }
        self.functions
            .iter()
            .filter(|info| {
                matches!(
                    self.ast.items.get(info.ast_index),
                    Some(ast::PackageItem::Fn(decl)) if decl.body.is_none()
                )
            })
            .collect()
    }

    /// Native bindings whose implementation must come from a provider.
    pub fn impl_bindings(&self) -> Vec<&BindingInfo> {
        if !self.is_native {
            return Vec::new();
        }
        self.bindings
            .iter()
            .filter(|info| {
                matches!(
                    self.ast.items.get(info.ast_index),
                    Some(ast::PackageItem::Binding(decl)) if decl.value.is_none()
                )
            })
            .collect()
    }

    /// True when the package declares impl-bearing native items (a bodyless
    /// procedure or an initializer-less binding). Type-only native packages
    /// need no provider.
    pub fn needs_provider(&self) -> bool {
        !self.impl_functions().is_empty() || !self.impl_bindings().is_empty()
    }
}

/// `[export] import <package> [as <binding>] [{ items }] "<specifier>"`.
#[derive(Debug, Clone)]
pub struct ImportInfo {
    /// Package name as written; verified to exist in the target file.
    pub package: String,
    /// Name the package is bound to in this file (alias or package name).
    pub binding: String,
    pub module: ModuleId,
    pub items: Vec<ImportItemInfo>,
    /// Whole `import ( … )` block, when this entry came from a group.
    pub group_span: Option<Span>,
    /// Number of entries in that group; 0 for a standalone import.
    pub group_size: usize,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImportItemInfo {
    pub name: String,
    /// Local name (alias or `name`).
    pub binding: String,
    /// Explicit `source as local` alias, when one was written.
    pub alias: Option<String>,
    /// This item is re-exported as part of the importing package's API.
    pub is_export: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FieldInfo {
    pub name: String,
    pub ty: Ty,
    /// `embed name: Type`: the struct is assignable to `ty` at call sites.
    pub is_embed: bool,
    pub span: Span,
}

/// Convert a `PascalCase` type name to the `snake_case` stem used by the
/// generated runtime constructor (`Month` -> `check_month`, `HTTPServer` ->
/// `check_h_t_t_p_server`).
pub fn runtime_check_name(type_name: &str) -> String {
    let mut stem = String::new();
    for (index, ch) in type_name.chars().enumerate() {
        if ch.is_uppercase() {
            if index > 0 && !stem.ends_with('_') {
                stem.push('_');
            }
            stem.extend(ch.to_lowercase());
        } else {
            stem.push(ch);
        }
    }
    if stem.is_empty() {
        stem.push('_');
    }
    format!("check_{stem}")
}

/// A transparent `Name [<Generics>] :: Type` alias. The target is kept in the
/// AST (`ast_index`) and expanded during type resolution.
#[derive(Debug, Clone)]
pub struct AliasInfo {
    pub name: String,
    pub is_export: bool,
    pub generics: Vec<String>,
    pub span: Span,
    /// Index into `Module::ast.items`.
    pub ast_index: usize,
}

/// A ghost `Name :: refine Base where predicate` declaration. The refinement
/// is erased: signatures naming `Name` resolve to `base`.
#[derive(Debug, Clone)]
pub struct RefineInfo {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub base: Ty,
    pub span: Span,
    /// Index into `Module::ast.items`.
    pub ast_index: usize,
}

/// A ghost `name :: verify.model { ... }` declaration. Only name and resolved
/// state/action type metadata are retained; it is never lowered.
#[derive(Debug, Clone)]
pub struct ModelInfo {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub state: Ty,
    pub action: Ty,
    pub span: Span,
    /// Index into `Module::ast.items`.
    pub ast_index: usize,
}

/// A package-level function. Receiver functions are ordinary functions whose
/// first parameter type is a struct/enum declared in the same package.
#[derive(Debug, Clone)]
pub struct FnInfo {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub boundary: Option<crate::types::BoundaryMode>,
    pub generics: Vec<String>,
    pub params: Vec<(String, Ty, Span)>,
    pub ret: Ty,
    pub span: Span,
    /// Index into `Module::ast.items`.
    pub ast_index: usize,
}

#[derive(Debug, Clone)]
pub struct StructInfo {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub generics: Vec<String>,
    pub fields: Vec<FieldInfo>,
    pub span: Span,
    /// Index into `Module::ast.items`.
    pub ast_index: usize,
}

impl StructInfo {
    /// The single field marked `embed`, if any.
    pub fn embed_field(&self) -> Option<&FieldInfo> {
        self.fields.iter().find(|field| field.is_embed)
    }
}

/// `[export] api Name :: handle`: an opaque host-owned value with no fields,
/// generics, or methods.
#[derive(Debug, Clone)]
pub struct HandleInfo {
    pub name: String,
    pub is_export: bool,
    pub is_abi: bool,
    pub span: Span,
    /// Index into `Module::ast.items`.
    pub ast_index: usize,
}

#[derive(Debug, Clone)]
pub struct VariantInfo {
    pub name: String,
    pub payload: Vec<Ty>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumInfo {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub generics: Vec<String>,
    pub variants: Vec<VariantInfo>,
    pub span: Span,
    pub ast_index: usize,
}

/// Immutable package-level binding. `ty` is filled in by the checker: from the
/// annotation when present, otherwise inferred from the initializer.
#[derive(Debug, Clone)]
pub struct BindingInfo {
    pub name: String,
    pub is_export: bool,
    pub ty: Ty,
    pub span: Span,
    pub ast_index: usize,
}

#[derive(Debug, Clone)]
pub struct TestInfo {
    pub title: String,
    pub span: Span,
    pub ast_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclKind {
    Struct,
    Enum,
}

/// Built-in enums that exist without a source module.
pub fn builtin_enum(name: &str) -> Option<&'static [(&'static str, usize)]> {
    match name {
        "Ordering" => Some(&[("Less", 0), ("Equal", 0), ("Greater", 0)]),
        "NumError" => Some(&[
            ("DivisionByZero", 0),
            ("Overflow", 0),
            ("ScaleOverflow", 0),
            ("NonTerminating", 0),
        ]),
        "Rounding" => Some(&[
            ("HalfEven", 0),
            ("HalfUp", 0),
            ("Trunc", 0),
            ("Floor", 0),
            ("Ceil", 0),
        ]),
        _ => None,
    }
}

impl TypeName {
    pub fn is_builtin_enum(name: &TypeName) -> bool {
        name.is_builtin() && builtin_enum(&name.name).is_some()
    }
}

impl Program {
    pub fn module(&self, id: ModuleId) -> &Module {
        &self.modules[id]
    }

    pub fn root_dependency(&self) -> &Dependency {
        &self.dependencies[0]
    }

    pub fn dependency_of(&self, module: ModuleId) -> &Dependency {
        &self.dependencies[self.modules[module].dependency]
    }

    pub fn struct_of(&self, name: &TypeName) -> Option<&StructInfo> {
        self.modules
            .get(name.module)?
            .structs
            .iter()
            .find(|decl| decl.name == name.name)
    }

    pub fn handle_of(&self, name: &TypeName) -> Option<&HandleInfo> {
        self.modules
            .get(name.module)?
            .handles
            .iter()
            .find(|decl| decl.name == name.name)
    }

    pub fn enum_of(&self, name: &TypeName) -> Option<&EnumInfo> {
        self.modules
            .get(name.module)?
            .enums
            .iter()
            .find(|decl| decl.name == name.name)
    }

    /// The compiler-shipped core prelude, which every program carries.
    pub fn prelude(&self) -> Option<ModuleId> {
        self.modules
            .iter()
            .find(|module| module.path == std::path::Path::new(crate::loader::PRELUDE_PATH))
            .map(|module| module.id)
    }

    /// True for a compiler-shipped package in the built-in `std` dependency.
    pub fn is_std_module(&self, module: ModuleId) -> bool {
        self.modules.get(module).is_some_and(|m| m.is_stdlib)
    }

    /// Name of the `std` package a module represents, if it is one.
    pub fn std_package_name(&self, module: ModuleId) -> Option<&str> {
        self.modules
            .get(module)
            .filter(|m| m.is_stdlib)
            .map(|m| m.name.as_str())
    }

    pub fn find_struct(&self, module: ModuleId, name: &str) -> Option<&StructInfo> {
        self.modules[module]
            .structs
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_handle(&self, module: ModuleId, name: &str) -> Option<&HandleInfo> {
        self.modules[module]
            .handles
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_enum(&self, module: ModuleId, name: &str) -> Option<&EnumInfo> {
        self.modules[module]
            .enums
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_fn(&self, module: ModuleId, name: &str) -> Option<&FnInfo> {
        self.modules[module]
            .functions
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_ghost_fn(&self, module: ModuleId, name: &str) -> Option<&FnInfo> {
        self.modules[module]
            .ghost_functions
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_refine(&self, module: ModuleId, name: &str) -> Option<&RefineInfo> {
        self.modules
            .get(module)?
            .refines
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_alias(&self, module: ModuleId, name: &str) -> Option<&AliasInfo> {
        self.modules
            .get(module)?
            .aliases
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_model(&self, module: ModuleId, name: &str) -> Option<&ModelInfo> {
        self.modules
            .get(module)?
            .models
            .iter()
            .find(|decl| decl.name == name)
    }

    pub fn find_binding(&self, module: ModuleId, name: &str) -> Option<&BindingInfo> {
        self.modules[module]
            .bindings
            .iter()
            .find(|decl| decl.name == name)
    }

    /// The one-field widening introduced by `embed`: for a struct `D` with
    /// `embed f: B`, return `(f, B)` when `D`'s instantiated embed type is
    /// exactly the requested base. This is deliberately **not** transitive and
    /// is never inferred from field shape.
    pub fn embed_target(&self, actual: &Ty) -> Option<(&str, Ty)> {
        let Ty::Named(name, args) = actual else {
            return None;
        };
        let decl = self.struct_of(name)?;
        let field = decl.embed_field()?;
        let subst = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        Some((&field.name, substitute(&field.ty, &subst)))
    }

    /// Package with this name anywhere in the build, if any.
    pub fn package_named(&self, name: &str) -> Option<ModuleId> {
        self.modules.iter().position(|module| module.name == name)
    }
}
