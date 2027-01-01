//! Pure-LT config overlay evaluation for root/member `lt.config.lt` and
//! `lt.profiles/<name>.lt` profile definitions.
//!
//! The config file is type-checked and evaluated with the same pure LT/IR
//! interpreter used by the rest of the toolchain. Only `std` imports are
//! accepted; there are no IO, filesystem, network, or environment primitives.

use std::collections::BTreeMap;
use std::path::Path;

use lt_hir::{check_entries, normalize, MapLoader, Program, Ty};
use lt_interp::{invoke_fn, named_tag, new_ctx, Val};
use lt_syntax::ast;
use lt_syntax::span::line_col_at;
use lt_syntax::Diagnostic;

use super::ConfigContext;

const CONFIG_IMPORTS: &str = " list as lt_cfg_list { List as LtCfgList }, map as lt_cfg_map { Map as LtCfgMap } :: use \"std\" ";

const CONFIG_PRELUDE: &str = r#"
ConfigBuild :: struct {
  out: Utf8?
  target: Utf8?
  packages: LtCfgMap<Utf8, Utf8>
}

ConfigDependency :: struct {
  git: Utf8?
  path: Utf8?
  registry: Utf8?
  version: Utf8?
  root: Utf8?
}

ConfigNativeCommand :: struct {
  argv: LtCfgList<Utf8>
  cwd: Utf8?
  managed: Bool
}

ConfigScript :: struct {
  argv: LtCfgList<Utf8>
  cwd: Utf8?
  description: Utf8?
}

ConfigApi :: struct {
  boundary: Utf8?
}

ConfigOverlay :: struct {
  build: ConfigBuild?
  dependencies: LtCfgMap<Utf8, ConfigDependency>
  native: LtCfgMap<Utf8, LtCfgMap<Utf8, ConfigNativeCommand>>
  scripts: LtCfgMap<Utf8, ConfigScript>
  api: ConfigApi?
  remove: LtCfgList<Utf8>
}

ConfigContext :: struct {
  command: Utf8
  profiles: LtCfgList<Utf8>
  profile: Utf8
  root: Utf8
  vars: LtCfgMap<Utf8, Utf8>
}
"#;

#[derive(Clone, Copy)]
enum OverlayKind {
    Config,
    Profile,
}

impl OverlayKind {
    fn function_name(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Profile => "profile",
        }
    }

    fn subject(self) -> &'static str {
        match self {
            Self::Config => "`lt.config.lt`",
            Self::Profile => "profile `.lt` file",
        }
    }
}

pub(crate) fn evaluate_config_overlay(
    path: &Path,
    context: &ConfigContext,
) -> Result<toml::Table, String> {
    evaluate_overlay(path, context, OverlayKind::Config)
}

pub(crate) fn evaluate_profile_overlay(
    path: &Path,
    context: &ConfigContext,
) -> Result<toml::Table, String> {
    evaluate_overlay(path, context, OverlayKind::Profile)
}

fn evaluate_overlay(
    path: &Path,
    context: &ConfigContext,
    kind: OverlayKind,
) -> Result<toml::Table, String> {
    let source =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let parsed = lt_syntax::parse(&source);
    if !parsed.diagnostics.is_empty() {
        return Err(render_syntax_diagnostics(
            path,
            &source,
            &parsed.diagnostics,
        ));
    }
    validate_config_imports(path, &source, &parsed.file)?;
    let function = kind.function_name();
    if parsed.file.packages.len() != 1 {
        return Err(format!(
            "{}: {} must declare exactly one package exporting `{function} :: (ctx: ConfigContext) -> ConfigOverlay`",
            path.display(),
            kind.subject()
        ));
    }
    let package = &parsed.file.packages[0];
    if package.is_native() {
        return Err(format!(
            "{}: {} must be a `package`, not a `native` package",
            path.display(),
            kind.subject()
        ));
    }
    validate_config_signature(path, &source, package, kind)?;

    let augmented = inject_config_prelude(&source, package)?;
    let normalized_path = normalize(path.to_path_buf());
    let key = normalized_path.to_string_lossy().into_owned();
    let mut loader = MapLoader::new();
    loader.add(&key, &augmented);
    let checked = check_entries(std::slice::from_ref(&normalized_path), &mut loader);
    if !checked.is_ok() {
        return Err(render_file_diagnostics(
            path,
            &augmented,
            &checked.diagnostics,
        ));
    }
    let module_id = checked
        .program
        .modules
        .iter()
        .position(|module| module.path == normalized_path)
        .ok_or_else(|| format!("{}: config package was not loaded", path.display()))?;
    validate_supported_config_types(path, &augmented, &checked, module_id)?;
    let names: Vec<String> = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, lower_diagnostics) = lt_ir::lower_program(&checked.program, &checked.types, names);
    if !lower_diagnostics.is_empty() {
        let mut rendered = Vec::new();
        for (module, diagnostic) in &lower_diagnostics {
            let path = &checked.program.modules[*module].path;
            let source = if path == &normalized_path {
                augmented.as_str()
            } else {
                ""
            };
            rendered.push(diagnostic.render(&path.display().to_string(), source));
        }
        return Err(rendered.join("\n"));
    }
    let module_id = ir
        .modules
        .iter()
        .position(|module| {
            !module.is_stdlib
                && !module.is_prelude
                && module
                    .functions
                    .iter()
                    .any(|function| function.name == kind.function_name() && function.is_export)
        })
        .ok_or_else(|| {
            format!(
                "{}: {} does not export `{function}`",
                path.display(),
                kind.subject()
            )
        })?;

    let context_value = build_context_value(&ir, module_id, context);
    let mut call_ctx = new_ctx(1_000_000);
    let overlay_value = invoke_fn(&ir, module_id, function, vec![context_value], &mut call_ctx)
        .map_err(|error| {
            format!(
                "{}: evaluating `{function}` failed: {error}",
                path.display()
            )
        })?;
    decode_overlay(&overlay_value)
        .map_err(|error| format!("{}: invalid config overlay: {error}", path.display()))
}

fn render_syntax_diagnostics(path: &Path, source: &str, diagnostics: &[Diagnostic]) -> String {
    let name = path.display().to_string();
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic.render(&name, source))
        .collect::<Vec<_>>()
        .join("\n")
}

fn render_file_diagnostics(
    path: &Path,
    source: &str,
    diagnostics: &[lt_hir::FileDiagnostic],
) -> String {
    let mut rendered = Vec::new();
    for diagnostic in diagnostics {
        let rendered_source =
            if diagnostic.path == path || diagnostic.path.file_name() == path.file_name() {
                source
            } else {
                ""
            };
        rendered.push(
            diagnostic
                .diagnostic
                .render(&diagnostic.path.display().to_string(), rendered_source),
        );
    }
    rendered.join("\n")
}

fn validate_config_imports(path: &Path, source: &str, file: &ast::File) -> Result<(), String> {
    let mut diagnostics = Vec::new();
    for package in &file.packages {
        for decl in &package.imports {
            let (line_col, message) = if !decl.path.is_empty() {
                (
                    line_col_at(source, decl.span.start),
                    format!(
                        "config `.lt` files may import only from `std`; path import `{}` is not allowed",
                        decl.path
                    ),
                )
            } else if decl.from.as_deref() != Some("std") {
                let source_label = match &decl.from {
                    Some(key) => format!("dependency `{key}`"),
                    None => "a local package".to_string(),
                };
                (
                    line_col_at(source, decl.span.start),
                    format!(
                        "config `.lt` files may import only from `std`; {source_label} is not allowed"
                    ),
                )
            } else if matches!(decl.package.as_str(), "decimal" | "bytes" | "json") {
                (
                    line_col_at(source, decl.span.start),
                    format!(
                        "config `.lt` files cannot use `std.{}`; the pure interpreter cannot evaluate Decimal, Bytes, or JSON values",
                        decl.package
                    ),
                )
            } else if !lt_hir::std_catalog::is_std_package(&decl.package) {
                let lower = decl.package.to_ascii_lowercase();
                let message = if matches!(
                    lower.as_str(),
                    "io" | "fs"
                        | "file"
                        | "filesystem"
                        | "net"
                        | "network"
                        | "http"
                        | "process"
                        | "env"
                        | "environment"
                        | "os"
                        | "system"
                        | "time"
                ) {
                    format!(
                        "config `.lt` files are pure and cannot perform filesystem, IO, network, or environment access (`std.{}` is unavailable)",
                        decl.package
                    )
                } else {
                    format!(
                        "config `.lt` files may import only pure `std` packages; `std` has no package `{}`",
                        decl.package
                    )
                };
                (line_col_at(source, decl.span.start), message)
            } else {
                continue;
            };
            diagnostics.push(Diagnostic::error(
                message,
                decl.span,
                line_col.line,
                line_col.col,
            ));
        }
    }
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(render_syntax_diagnostics(path, source, &diagnostics))
    }
}

fn validate_config_signature(
    path: &Path,
    source: &str,
    package: &ast::PackageDecl,
    kind: OverlayKind,
) -> Result<(), String> {
    let function = kind.function_name();
    let expected = format!(
        "{} must export `{function} :: (ctx: ConfigContext) -> ConfigOverlay`",
        kind.subject()
    );
    let configs: Vec<&ast::FnDecl> = package
        .items
        .iter()
        .filter_map(|item| match item {
            ast::PackageItem::Fn(decl) if decl.name == function => Some(decl),
            _ => None,
        })
        .collect();
    let Some(decl) = configs.first() else {
        return Err(format!("{}: {expected}", path.display()));
    };
    if configs.len() > 1 {
        return Err(format!(
            "{}: {} declares `{function}` more than once; {expected}",
            path.display(),
            kind.subject()
        ));
    }
    let valid = decl.is_export
        && !decl.ghost
        && decl.params.len() == 1
        && is_simple_type(&decl.params[0].ty, "ConfigContext")
        && decl
            .ret
            .as_ref()
            .is_some_and(|ret| is_simple_type(ret, "ConfigOverlay"));
    if !valid {
        let line_col = line_col_at(source, decl.span.start);
        let message = format!(
            "{expected} (found an exported `{function}` with a different signature at line {}, column {})",
            line_col.line, line_col.col
        );
        return Err(format!("{}: {message}", path.display()));
    }
    Ok(())
}

fn is_simple_type(ty: &ast::Type, name: &str) -> bool {
    !ty.is_fn
        && !ty.optional
        && ty.args.is_empty()
        && ty.array_dims.is_empty()
        && ty.path.len() == 1
        && ty.path[0] == name
}

fn inject_config_prelude(source: &str, package: &ast::PackageDecl) -> Result<String, String> {
    let end = package.span.end.min(source.len());
    let Some(open_index) = source[package.span.start..end]
        .find('{')
        .map(|offset| package.span.start + offset)
    else {
        return Err("`lt.config.lt` package has no opening `{`".to_string());
    };
    let Some(close_index) = source[..end].rfind('}') else {
        return Err("`lt.config.lt` package has no closing `}`".to_string());
    };
    let prelude_at = package
        .exposures
        .first()
        .map(|exposure| exposure.span.start.min(close_index))
        .unwrap_or(close_index);
    let mut augmented =
        String::with_capacity(source.len() + CONFIG_PRELUDE.len() + CONFIG_IMPORTS.len() + 4);
    augmented.push_str(&source[..open_index + 1]);
    augmented.push_str(CONFIG_IMPORTS);
    augmented.push_str(&source[open_index + 1..prelude_at]);
    augmented.push('\n');
    augmented.push_str(CONFIG_PRELUDE);
    augmented.push('\n');
    augmented.push_str(&source[prelude_at..]);
    Ok(augmented)
}

fn build_context_value(ir: &lt_ir::IrProgram, module_id: usize, context: &ConfigContext) -> Val {
    let mut fields = BTreeMap::new();
    fields.insert("command".to_string(), Val::Str(context.command.clone()));
    fields.insert(
        "profiles".to_string(),
        Val::List(
            context
                .profiles
                .iter()
                .map(|profile| Val::Str(profile.clone()))
                .collect(),
        ),
    );
    fields.insert("profile".to_string(), Val::Str(context.profile.clone()));
    fields.insert("root".to_string(), Val::Str(context.project_root.clone()));
    fields.insert(
        "vars".to_string(),
        Val::Map(
            context
                .vars
                .iter()
                .map(|(key, value)| (Val::Str(key.clone()), Val::Str(value.clone())))
                .collect(),
        ),
    );
    Val::Struct {
        ty: named_tag(ir, module_id, "ConfigContext"),
        fields,
    }
}

fn decode_overlay(value: &Val) -> Result<toml::Table, String> {
    let fields = struct_fields(value, "ConfigOverlay")?;
    for key in fields.keys() {
        if !matches!(
            key.as_str(),
            "build" | "dependencies" | "native" | "scripts" | "api" | "remove"
        ) {
            return Err(format!("ConfigOverlay has unknown field `{key}`"));
        }
    }
    let build = required_option_field(fields, "build", "ConfigOverlay")?;
    let dependencies = required_field(fields, "dependencies", "ConfigOverlay")?;
    let native = required_field(fields, "native", "ConfigOverlay")?;
    let scripts = required_field(fields, "scripts", "ConfigOverlay")?;
    let api = required_option_field(fields, "api", "ConfigOverlay")?;
    let remove = required_field(fields, "remove", "ConfigOverlay")?;

    let mut overlay = toml::Table::new();
    if let Some(build) = build {
        let mut table = toml::Table::new();
        let fields = struct_fields(build, "ConfigBuild")?;
        check_struct_fields(fields, &["out", "target", "packages"], "ConfigBuild")?;
        if let Some(out) = optional_string_field(fields, "out", "ConfigBuild")? {
            table.insert("out".to_string(), toml::Value::String(out));
        }
        if let Some(target) = optional_string_field(fields, "target", "ConfigBuild")? {
            table.insert("target".to_string(), toml::Value::String(target));
        }
        let packages = decode_string_map(
            required_field(fields, "packages", "ConfigBuild")?,
            "ConfigBuild.packages",
        )?;
        if !packages.is_empty() {
            let mut map = toml::Table::new();
            for (key, value) in packages {
                map.insert(key, toml::Value::String(value));
            }
            table.insert("packages".to_string(), toml::Value::Table(map));
        }
        overlay.insert("build".to_string(), toml::Value::Table(table));
    }

    let dependencies = decode_named_map(dependencies, "ConfigOverlay.dependencies")?;
    if !dependencies.is_empty() {
        let mut table = toml::Table::new();
        for (key, value) in dependencies {
            let fields = struct_fields(value, &format!("dependency `{key}`"))?;
            check_struct_fields(
                fields,
                &["git", "path", "registry", "version", "root"],
                "ConfigDependency",
            )?;
            let mut spec = toml::Table::new();
            for field in ["git", "path", "registry", "version", "root"] {
                if let Some(value) =
                    optional_string_field(fields, field, &format!("dependency `{key}`"))?
                {
                    spec.insert(field.to_string(), toml::Value::String(value));
                }
            }
            table.insert(key, toml::Value::Table(spec));
        }
        overlay.insert("dependencies".to_string(), toml::Value::Table(table));
    }

    let native = decode_named_map(native, "ConfigOverlay.native")?;
    if !native.is_empty() {
        let mut table = toml::Table::new();
        for (package, targets_val) in native {
            let targets = decode_named_map(targets_val, &format!("native `{package}`"))?;
            let mut provider = toml::Table::new();
            for (target, command_val) in targets {
                let fields = struct_fields(
                    command_val,
                    &format!("native `{package}` target `{target}`"),
                )?;
                check_struct_fields(fields, &["argv", "cwd", "managed"], "ConfigNativeCommand")?;
                let argv = decode_string_list(
                    required_field(fields, "argv", "ConfigNativeCommand")?,
                    "ConfigNativeCommand.argv",
                )?;
                let mut command = toml::Table::new();
                command.insert(
                    "argv".to_string(),
                    toml::Value::Array(argv.into_iter().map(toml::Value::String).collect()),
                );
                if let Some(cwd) = optional_string_field(fields, "cwd", "ConfigNativeCommand")? {
                    command.insert("cwd".to_string(), toml::Value::String(cwd));
                }
                let managed = match required_field(fields, "managed", "ConfigNativeCommand")? {
                    Val::Bool(value) => *value,
                    _ => return Err("ConfigNativeCommand.managed must be Bool".to_string()),
                };
                command.insert("managed".to_string(), toml::Value::Boolean(managed));
                provider.insert(target, toml::Value::Table(command));
            }
            table.insert(package, toml::Value::Table(provider));
        }
        overlay.insert("native".to_string(), toml::Value::Table(table));
    }

    let scripts = decode_named_map(scripts, "ConfigOverlay.scripts")?;
    if !scripts.is_empty() {
        let mut table = toml::Table::new();
        for (name, script_val) in scripts {
            let fields = struct_fields(script_val, &format!("script `{name}`"))?;
            check_struct_fields(fields, &["argv", "cwd", "description"], "ConfigScript")?;
            let argv = decode_string_list(
                required_field(fields, "argv", "ConfigScript")?,
                &format!("script `{name}` argv"),
            )?;
            let mut script = toml::Table::new();
            script.insert(
                "argv".to_string(),
                toml::Value::Array(argv.into_iter().map(toml::Value::String).collect()),
            );
            if let Some(cwd) = optional_string_field(fields, "cwd", "ConfigScript")? {
                script.insert("cwd".to_string(), toml::Value::String(cwd));
            }
            if let Some(description) = optional_string_field(fields, "description", "ConfigScript")?
            {
                script.insert("description".to_string(), toml::Value::String(description));
            }
            table.insert(name, toml::Value::Table(script));
        }
        overlay.insert("scripts".to_string(), toml::Value::Table(table));
    }

    if let Some(api) = api {
        let fields = struct_fields(api, "ConfigApi")?;
        check_struct_fields(fields, &["boundary"], "ConfigApi")?;
        let mut table = toml::Table::new();
        if let Some(boundary) = optional_string_field(fields, "boundary", "ConfigApi")? {
            table.insert("boundary".to_string(), toml::Value::String(boundary));
        }
        overlay.insert("api".to_string(), toml::Value::Table(table));
    }

    let remove = decode_string_list(remove, "ConfigOverlay.remove")?;
    if !remove.is_empty() {
        overlay.insert(
            "remove".to_string(),
            toml::Value::Array(remove.into_iter().map(toml::Value::String).collect()),
        );
    }

    Ok(overlay)
}

fn struct_fields<'a>(value: &'a Val, what: &str) -> Result<&'a BTreeMap<String, Val>, String> {
    match value {
        Val::Struct { fields, .. } => Ok(fields),
        _ => Err(format!("{what} must be a struct value")),
    }
}

fn check_struct_fields(
    fields: &BTreeMap<String, Val>,
    allowed: &[&str],
    what: &str,
) -> Result<(), String> {
    for key in fields.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{what} has unknown field `{key}`"));
        }
    }
    Ok(())
}

fn required_field<'a>(
    fields: &'a BTreeMap<String, Val>,
    name: &str,
    what: &str,
) -> Result<&'a Val, String> {
    fields
        .get(name)
        .ok_or_else(|| format!("{what} is missing field `{name}`"))
}

fn required_option_field<'a>(
    fields: &'a BTreeMap<String, Val>,
    name: &str,
    what: &str,
) -> Result<Option<&'a Val>, String> {
    let value = required_field(fields, name, what)?;
    decode_option(value, &format!("{what}.{name}"))
}

fn optional_string_field(
    fields: &BTreeMap<String, Val>,
    name: &str,
    what: &str,
) -> Result<Option<String>, String> {
    let value = required_field(fields, name, what)?;
    match decode_option(value, &format!("{what}.{name}"))? {
        None => Ok(None),
        Some(value) => Ok(Some(decode_string(value, &format!("{what}.{name}"))?)),
    }
}

fn decode_option<'a>(value: &'a Val, what: &str) -> Result<Option<&'a Val>, String> {
    match value {
        Val::Variant {
            ty,
            variant,
            payload,
        } if ty == "Option" && variant == "Some" && payload.len() == 1 => Ok(Some(&payload[0])),
        Val::Variant {
            ty,
            variant,
            payload,
        } if ty == "Option" && variant == "None" && payload.is_empty() => Ok(None),
        _ => Err(format!("{what} must be an Option")),
    }
}

fn decode_string(value: &Val, what: &str) -> Result<String, String> {
    match value {
        Val::Str(text) => Ok(text.clone()),
        _ => Err(format!("{what} must be a Utf8 string")),
    }
}

fn decode_string_list(value: &Val, what: &str) -> Result<Vec<String>, String> {
    match value {
        Val::List(items) => items.iter().map(|item| decode_string(item, what)).collect(),
        _ => Err(format!("{what} must be a List<Utf8>")),
    }
}

fn decode_string_map(value: &Val, what: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (key, value) in decode_named_map(value, what)? {
        out.insert(key, decode_string(value, what)?);
    }
    Ok(out)
}

fn decode_named_map<'a>(value: &'a Val, what: &str) -> Result<BTreeMap<String, &'a Val>, String> {
    let entries = match value {
        Val::Map(entries) => entries,
        _ => return Err(format!("{what} must be a Map")),
    };
    let mut out = BTreeMap::new();
    for (key, value) in entries {
        let key = decode_string(key, &format!("{what} key"))?;
        out.insert(key, value);
    }
    Ok(out)
}

fn validate_supported_config_types(
    path: &Path,
    source: &str,
    checked: &lt_hir::CheckOutput,
    module_id: usize,
) -> Result<(), String> {
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    for (module, span, ty) in checked.types.iter() {
        if module != module_id {
            continue;
        }
        if let Some(label) = unsupported_config_ty(&checked.program, ty) {
            found.push((
                span.start,
                span.end,
                format!(
                    "`{label}` is not supported in pure config overlays; the interpreter cannot evaluate Decimal, Bytes, or JSON values (related helpers such as `utf8.parse_decimal` are unavailable)"
                ),
            ));
        }
    }
    if let Some(module) = checked.program.modules.get(module_id) {
        collect_unsupported_ast_spans(&module.ast, &mut found);
    }
    found.sort_by_key(|(start, end, _)| (*start, *end));
    found.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let diagnostics: Vec<Diagnostic> = found
        .into_iter()
        .map(|(start, end, message)| {
            let span = lt_syntax::Span::new(start, end);
            let loc = line_col_at(source, start);
            Diagnostic::error(message, span, loc.line, loc.col)
        })
        .collect();
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(render_syntax_diagnostics(path, source, &diagnostics))
    }
}

fn unsupported_config_ty(program: &Program, ty: &Ty) -> Option<String> {
    match ty {
        Ty::Decimal => Some("Decimal".to_string()),
        Ty::DecimalFixed { scale, width } => Some(format!("Decimal<{scale}, {}>", width.name())),
        Ty::Bytes => Some("Bytes".to_string()),
        Ty::JsonNumber => Some("JsonNumber".to_string()),
        Ty::List(inner)
        | Ty::Set(inner)
        | Ty::Option(inner)
        | Ty::Dict(inner)
        | Ty::Array(inner, _) => unsupported_config_ty(program, inner),
        Ty::Map(key, value) | Ty::Result(key, value) => {
            unsupported_config_ty(program, key).or_else(|| unsupported_config_ty(program, value))
        }
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => params
            .iter()
            .find_map(|param| unsupported_config_ty(program, param))
            .or_else(|| unsupported_config_ty(program, ret)),
        Ty::Named(name, args) => {
            if let Some(pkg) = program.std_package_name(name.module) {
                if matches!(pkg, "decimal" | "bytes" | "json") {
                    return Some(format!("{pkg}.{}", name.name));
                }
            }
            if name.name == "Value" && program.prelude() == Some(name.module) {
                return Some("json.Value".to_string());
            }
            args.iter()
                .find_map(|arg| unsupported_config_ty(program, arg))
        }
        _ => None,
    }
}

fn collect_unsupported_ast_spans(
    package: &ast::PackageDecl,
    out: &mut Vec<(usize, usize, String)>,
) {
    for item in &package.items {
        match item {
            ast::PackageItem::Struct(decl) => {
                for field in &decl.fields {
                    collect_unsupported_type(&field.ty, out);
                }
                if let Some(invariant) = &decl.invariant {
                    collect_expr_types(invariant, out);
                }
            }
            ast::PackageItem::Enum(decl) => {
                for variant in &decl.variants {
                    for payload in &variant.payload {
                        collect_unsupported_type(payload, out);
                    }
                }
                if let Some(invariant) = &decl.invariant {
                    collect_expr_types(invariant, out);
                }
            }
            ast::PackageItem::Fn(decl) => {
                for param in &decl.params {
                    collect_unsupported_type(&param.ty, out);
                }
                if let Some(ret) = &decl.ret {
                    collect_unsupported_type(ret, out);
                }
                for clause in &decl.clauses {
                    collect_expr_types(&clause.expr, out);
                }
                if let Some(decreases) = &decl.decreases {
                    collect_expr_types(decreases, out);
                }
                if let Some(body) = &decl.body {
                    collect_block_types(body, out);
                }
            }
            ast::PackageItem::Binding(decl) => {
                if let Some(ty) = &decl.ty {
                    collect_unsupported_type(ty, out);
                }
                if let Some(value) = &decl.value {
                    collect_expr_types(value, out);
                }
            }
            ast::PackageItem::Test(decl) => collect_block_types(&decl.body, out),
            ast::PackageItem::Refine(decl) => {
                collect_unsupported_type(&decl.base, out);
                collect_expr_types(&decl.predicate, out);
            }
            ast::PackageItem::VerifyModel(decl) => {
                collect_unsupported_type(&decl.state, out);
                collect_unsupported_type(&decl.action, out);
                collect_expr_types(&decl.init, out);
                collect_expr_types(&decl.actions, out);
                collect_expr_types(&decl.step, out);
                collect_expr_types(&decl.check, out);
                if let Some(limits) = &decl.limits {
                    collect_expr_types(limits, out);
                }
            }
            ast::PackageItem::Handle(_) => {}
            ast::PackageItem::Alias(decl) => collect_unsupported_type(&decl.target, out),
        }
    }
}

fn collect_unsupported_type(ty: &ast::Type, out: &mut Vec<(usize, usize, String)>) {
    let name = ty.path.join(".");
    if matches!(name.as_str(), "Decimal" | "Bytes" | "JsonNumber")
        || matches!(
            ty.path.as_slice(),
            [pkg, item] if matches!(pkg.as_str(), "decimal" | "bytes" | "json")
                && matches!(item.as_str(), "Rounding" | "Value" | "JsonNumber")
        )
    {
        out.push((
            ty.span.start,
            ty.span.end,
            format!(
                "`{name}` is not supported in pure config overlays; the interpreter cannot evaluate Decimal, Bytes, or JSON values (related helpers such as `utf8.parse_decimal` are unavailable)"
            ),
        ));
    }
    for arg in &ty.args {
        collect_unsupported_type(arg, out);
    }
    if let Some(ret) = &ty.ret {
        collect_unsupported_type(ret, out);
    }
}

fn collect_block_types(block: &ast::Block, out: &mut Vec<(usize, usize, String)>) {
    for stmt in &block.stmts {
        collect_stmt_types(stmt, out);
    }
}

fn collect_stmt_types(stmt: &ast::Stmt, out: &mut Vec<(usize, usize, String)>) {
    match stmt {
        ast::Stmt::Let { ty, value, .. } => {
            if let Some(ty) = ty {
                collect_unsupported_type(ty, out);
            }
            collect_expr_types(value, out);
        }
        ast::Stmt::LetDestructure { value, .. } => collect_expr_types(value, out),
        ast::Stmt::Assign { value, .. } => collect_expr_types(value, out),
        ast::Stmt::Return {
            value: Some(value), ..
        } => collect_expr_types(value, out),
        ast::Stmt::Return { value: None, .. }
        | ast::Stmt::Break { .. }
        | ast::Stmt::Continue { .. } => {}
        ast::Stmt::For {
            iter,
            invariant,
            decreases,
            body,
            ..
        } => {
            collect_expr_types(iter, out);
            if let Some(invariant) = invariant {
                collect_expr_types(invariant, out);
            }
            if let Some(decreases) = decreases {
                collect_expr_types(decreases, out);
            }
            collect_block_types(body, out);
        }
        ast::Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            ..
        } => {
            collect_expr_types(cond, out);
            if let Some(invariant) = invariant {
                collect_expr_types(invariant, out);
            }
            if let Some(decreases) = decreases {
                collect_expr_types(decreases, out);
            }
            collect_block_types(body, out);
        }
        ast::Stmt::Expr(expr) => collect_expr_types(expr, out),
    }
}

fn collect_expr_types(expr: &ast::Expr, out: &mut Vec<(usize, usize, String)>) {
    match expr {
        ast::Expr::Decimal { span, .. } => out.push((
            span.start,
            span.end,
            "`Decimal` literals are not supported in pure config overlays; the interpreter cannot evaluate Decimal values (related helpers such as `utf8.parse_decimal` are unavailable)".to_string(),
        )),
        ast::Expr::Lambda { params, body, .. } => {
            for param in params {
                if let Some(ty) = &param.ty {
                    collect_unsupported_type(ty, out);
                }
            }
            match body {
                ast::LambdaBody::Expr(expr) => collect_expr_types(expr, out),
                ast::LambdaBody::Block(block) => collect_block_types(block, out),
            }
        }
        ast::Expr::List { items, .. } => {
            for item in items {
                collect_expr_types(item, out);
            }
        }
        ast::Expr::Dict { entries, .. } => {
            for (key, value) in entries {
                collect_expr_types(key, out);
                collect_expr_types(value, out);
            }
        }
        ast::Expr::Index { base, index, .. } => {
            collect_expr_types(base, out);
            collect_expr_types(index, out);
        }
        ast::Expr::Call { callee, args, .. } => {
            collect_expr_types(callee, out);
            match args {
                ast::Args::Positional(items) => {
                    for item in items {
                        collect_expr_types(item, out);
                    }
                }
                ast::Args::Named(items) => {
                    for item in items {
                        collect_expr_types(&item.value, out);
                    }
                }
                ast::Args::Empty => {}
            }
        }
        ast::Expr::Field { base, .. } | ast::Expr::Try { value: base, .. } => {
            collect_expr_types(base, out);
        }
        ast::Expr::Template { exprs, .. } => {
            for expr in exprs {
                collect_expr_types(expr, out);
            }
        }
        ast::Expr::TaggedTemplate { tag, exprs, .. } => {
            collect_expr_types(tag, out);
            for expr in exprs {
                collect_expr_types(expr, out);
            }
        }
        ast::Expr::Jsx(element) => collect_jsx_types(element, out),
        ast::Expr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_expr_types(cond, out);
            collect_block_types(then_block, out);
            if let Some(branch) = else_branch {
                match branch {
                    ast::ElseBranch::Block(block) => collect_block_types(block, out),
                    ast::ElseBranch::If(expr) => collect_expr_types(expr, out),
                }
            }
        }
        ast::Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_types(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_expr_types(guard, out);
                }
                match &arm.body {
                    ast::MatchBody::Expr(expr) => collect_expr_types(expr, out),
                    ast::MatchBody::Block(block) => collect_block_types(block, out),
                }
            }
        }
        ast::Expr::Binary { lhs, rhs, .. } => {
            collect_expr_types(lhs, out);
            collect_expr_types(rhs, out);
        }
        ast::Expr::Unary { value, .. } => collect_expr_types(value, out),
        _ => {}
    }
}

fn collect_jsx_types(element: &ast::JsxElement, out: &mut Vec<(usize, usize, String)>) {
    for attr in &element.attrs {
        if let ast::JsxAttrValue::Expr(expr) = &attr.value {
            collect_expr_types(expr, out);
        }
    }
    for child in &element.children {
        match child {
            ast::JsxChild::Expr(expr) => collect_expr_types(expr, out),
            ast::JsxChild::Element(element) => collect_jsx_types(element, out),
            ast::JsxChild::Text(_) => {}
        }
    }
}
