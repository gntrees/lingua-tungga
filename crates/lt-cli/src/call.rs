//! `lt call`: invoke a Lingua Tungga function or package binding through the
//! shared interpreter backend (default) or a host-language runner
//! (`--target <t>`).

use crate::resolve_run_manifest;
use lt_hir::{CheckOutput, Ty};
use lt_interp::{CallError, CallErrorKind, CallFrame, Json, NativeKind};
use lt_ir::{IrBinding, IrFn, IrModule, IrProgram, RunnerTarget};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug)]
struct CallOptions {
    selector: Option<String>,
    args_json: Option<String>,
    arg_entries: Vec<String>,
    json: bool,
    fuel: Option<i64>,
    entries: Vec<PathBuf>,
    offline: bool,
    list: bool,
    target: Option<String>,
    keep: bool,
    positionals: Vec<String>,
    profiles: Vec<String>,
    config_vars: std::collections::BTreeMap<String, String>,
}

enum ResolvedItem {
    Function {
        module: usize,
        function: IrFn,
        function_index: usize,
    },
    Binding {
        module: usize,
        binding: IrBinding,
        binding_index: usize,
    },
}

impl ResolvedItem {
    fn module(&self) -> usize {
        match self {
            ResolvedItem::Function { module, .. } | ResolvedItem::Binding { module, .. } => *module,
        }
    }
}

fn usage_error(message: impl AsRef<str>) -> i32 {
    eprintln!("lt: {}", message.as_ref());
    2
}

fn take_value(
    flag: &str,
    args: &[String],
    index: &mut usize,
    inline: Option<&str>,
) -> Result<String, i32> {
    if let Some(value) = inline {
        if value.is_empty() {
            return Err(usage_error(format!("`{flag}` needs a value")));
        }
        return Ok(value.to_string());
    }
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| usage_error(format!("`{flag}` needs a value")))
}

fn parse_options(
    args: &[String],
    profiles: Vec<String>,
    config_vars: std::collections::BTreeMap<String, String>,
) -> Result<CallOptions, i32> {
    let mut options = CallOptions {
        selector: None,
        args_json: None,
        arg_entries: Vec::new(),
        json: false,
        fuel: None,
        entries: Vec::new(),
        offline: false,
        list: false,
        target: None,
        keep: false,
        positionals: Vec::new(),
        profiles,
        config_vars,
    };
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with('-') => (flag, Some(value)),
            _ => (arg.as_str(), None),
        };
        match flag {
            "--args" => {
                let value = take_value("--args", args, &mut index, inline)?;
                if options.args_json.is_some() {
                    return Err(usage_error("`--args` may only be given once"));
                }
                options.args_json = Some(value);
            }
            "--arg" => {
                let value = take_value("--arg", args, &mut index, inline)?;
                options.arg_entries.push(value);
            }
            "--json" => {
                if inline.is_some() {
                    return Err(usage_error("`--json` does not take a value"));
                }
                options.json = true;
            }
            "--fuel" => {
                let value = take_value("--fuel", args, &mut index, inline)?;
                let parsed = value
                    .parse::<i64>()
                    .map_err(|_| usage_error(format!("invalid `--fuel` value `{value}`")))?;
                if parsed <= 0 {
                    return Err(usage_error(format!(
                        "`--fuel` must be a positive integer, got `{value}`"
                    )));
                }
                if options.fuel.is_some() {
                    return Err(usage_error("`--fuel` may only be given once"));
                }
                options.fuel = Some(parsed);
            }
            "--entry" => {
                let value = take_value("--entry", args, &mut index, inline)?;
                options.entries.push(PathBuf::from(value));
            }
            "-t" | "--target" => {
                let value = take_value("--target", args, &mut index, inline)?;
                if options.target.is_some() {
                    return Err(usage_error("`--target` may only be given once"));
                }
                if !matches!(value.as_str(), "ts" | "py" | "go" | "c" | "rs") {
                    return Err(usage_error(format!(
                        "unknown target `{value}`; available targets: ts, py, go, c, rs"
                    )));
                }
                options.target = Some(value);
            }
            "--keep" => {
                if inline.is_some() {
                    return Err(usage_error("`--keep` does not take a value"));
                }
                options.keep = true;
            }
            "--offline" => {
                if inline.is_some() {
                    return Err(usage_error("`--offline` does not take a value"));
                }
                options.offline = true;
            }
            "--list" => {
                if inline.is_some() {
                    return Err(usage_error("`--list` does not take a value"));
                }
                options.list = true;
            }
            flag if flag.starts_with('-') => {
                return Err(usage_error(format!("unknown flag `{flag}`")));
            }
            _ => options.positionals.push(arg.clone()),
        }
        index += 1;
    }
    if options.args_json.is_some() && !options.arg_entries.is_empty() {
        return Err(usage_error("`--args` cannot be combined with `--arg`"));
    }
    if options.keep && options.target.is_none() {
        return Err(usage_error("`--keep` is only valid with `--target`"));
    }
    if options.list {
        if options.keep {
            return Err(usage_error("`--keep` cannot be used with `--list`"));
        }
        if options.args_json.is_some()
            || !options.arg_entries.is_empty()
            || options.json
            || options.fuel.is_some()
            || options.target.is_some()
        {
            return Err(usage_error(
                "`--list` only accepts an optional package name (and `--entry`/`--offline`)",
            ));
        }
        if options.positionals.len() > 1 {
            return Err(usage_error("`--list` accepts at most one package name"));
        }
        if let Some(package) = options.positionals.first() {
            options.selector = Some(package.clone());
        }
    } else {
        if options.positionals.is_empty() {
            return Err(usage_error("`lt call` needs a selector or `--list`"));
        }
        if options.positionals.len() > 1 {
            return Err(usage_error(format!(
                "unexpected argument `{}`; `lt call` takes one selector",
                options.positionals[1]
            )));
        }
        options.selector = Some(options.positionals[0].clone());
    }
    Ok(options)
}

pub fn run(args: &[String]) -> i32 {
    let (profiles, config_vars, args) = match crate::extract_profile_flags(args, false) {
        Ok(parsed) => parsed,
        Err(error) => return usage_error(error),
    };
    let options = match parse_options(&args, profiles, config_vars) {
        Ok(options) => options,
        Err(code) => return code,
    };
    if options.list {
        return run_list(&options);
    }
    if options.target.is_some() {
        return run_host_call(&options);
    }
    run_call(&options)
}

fn resolve_entries(options: &CallOptions) -> Result<Vec<PathBuf>, i32> {
    if !options.entries.is_empty() {
        return Ok(options.entries.clone());
    }
    let (manifest_dir, manifest, _) =
        match resolve_run_manifest(&options.profiles, "call", &options.config_vars) {
            Ok(resolved) => resolved,
            Err((code, error)) => {
                eprintln!("lt: {error}");
                return Err(code);
            }
        };
    let configured_out = manifest
        .build
        .out
        .as_deref()
        .map(|out| normalize_relative(Path::new(out)));
    let workspace_members: HashSet<PathBuf> = manifest
        .workspace
        .as_ref()
        .map(|workspace| {
            workspace
                .members
                .iter()
                .map(|member| normalize_relative(Path::new(member)))
                .collect()
        })
        .unwrap_or_default();
    let mut files = Vec::new();
    let mut visited = HashSet::new();
    scan_dir(
        &manifest_dir,
        &manifest_dir,
        configured_out.as_deref(),
        &workspace_members,
        &mut files,
        &mut visited,
    )
    .map_err(|error| {
        eprintln!("lt: {}", error);
        1
    })?;
    files.sort();
    if files.is_empty() {
        eprintln!("lt: no .lt files found under `{}`", manifest_dir.display());
        return Err(2);
    }
    Ok(files)
}

fn normalize_relative(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        if component.as_os_str() == "." {
            continue;
        }
        out.push(component);
    }
    out
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    configured_out: Option<&Path>,
    workspace_members: &HashSet<PathBuf>,
    files: &mut Vec<PathBuf>,
    visited: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    let canonical = std::fs::canonicalize(dir)
        .map_err(|error| format!("cannot read `{}`: {error}", dir.display()))?;
    if !visited.insert(canonical) {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read `{}`: {error}", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            if matches!(
                name,
                "out" | "vendor" | "target" | ".git" | "_deps" | "node_modules"
            ) {
                continue;
            }
            let relative = path.strip_prefix(root).unwrap_or(&path);
            if let Some(configured) = configured_out {
                if !configured.as_os_str().is_empty()
                    && (relative == configured || relative.starts_with(configured))
                {
                    continue;
                }
            }
            // A nested directory with its own manifest is a separate project
            // or path dependency, unless it is an explicit workspace member.
            if path != root
                && path.join("lt.toml").is_file()
                && !workspace_members.contains(relative)
            {
                continue;
            }
            scan_dir(
                root,
                &path,
                configured_out,
                workspace_members,
                files,
                visited,
            )?;
        } else if metadata.is_file()
            && path.extension().and_then(|ext| ext.to_str()) == Some("lt")
            && !lt_hir::is_config_lt_path(&path)
        {
            files.push(path);
        }
    }
    Ok(())
}

fn module_frame_name(checked: &CheckOutput, module_id: usize) -> String {
    let Some(module) = checked.program.modules.get(module_id) else {
        return format!("module#{module_id}");
    };
    let dependency = &checked.program.dependencies[module.dependency];
    if dependency.is_root {
        module.name.clone()
    } else {
        format!("{}::{}", dependency.key, module.name)
    }
}

fn resolved_ir_module(ir: &IrProgram, module_id: usize) -> Option<&IrModule> {
    ir.modules
        .iter()
        .find(|module| module.id == module_id)
        .or_else(|| ir.modules.get(module_id))
}

fn fn_signature(function: &IrFn) -> String {
    let params: Vec<String> = function
        .params
        .iter()
        .map(|param| format!("{}: {}", param.name, param.ty))
        .collect();
    format!(
        "{}({}) -> {}",
        function.name,
        params.join(", "),
        function.ret
    )
}

fn selector_module_name(selector: &str) -> (Option<&str>, &str) {
    match selector.split_once("::") {
        Some((dep, rest)) => (Some(dep), rest),
        None => (None, selector),
    }
}

fn find_module(
    checked: &CheckOutput,
    dependency_key: Option<&str>,
    package: &str,
) -> Result<usize, String> {
    if let Some(key) = dependency_key {
        if !checked
            .program
            .dependencies
            .iter()
            .any(|dependency| !dependency.is_root && dependency.key == key)
        {
            return Err(format!("unknown dependency `{key}` in selector"));
        }
    }
    let mut found = None;
    for (module_id, module) in checked.program.modules.iter().enumerate() {
        if module.path == Path::new(lt_hir::PRELUDE_PATH) || module.is_stdlib {
            continue;
        }
        let dependency = &checked.program.dependencies[module.dependency];
        let matches_dep = match dependency_key {
            Some(key) => !dependency.is_root && dependency.key == key,
            None => dependency.is_root,
        };
        if matches_dep && module.name == package {
            if found.is_some() {
                return Err(format!("package `{package}` is ambiguous"));
            }
            found = Some(module_id);
        }
    }
    found.ok_or_else(|| match dependency_key {
        Some(key) => format!("unknown package `{key}::{package}`"),
        None => format!("unknown package `{package}`"),
    })
}

fn candidate_selector(prefix: &str, function: &IrFn) -> String {
    if let Some(param) = function.params.first() {
        if let Ty::Named(name, _) = &param.ty {
            if function.is_receiver {
                return format!("{prefix}.{}.{}", name.name, function.name);
            }
        }
    }
    format!("{prefix}.{}", function.name)
}

fn resolve_selector(
    checked: &CheckOutput,
    ir: &IrProgram,
    selector: &str,
) -> Result<ResolvedItem, String> {
    if selector.is_empty() {
        return Err("empty selector".to_string());
    }
    let (dependency_key, rest) = selector_module_name(selector);
    if let Some(key) = dependency_key {
        if key.is_empty() {
            return Err(format!("invalid selector `{selector}`"));
        }
    }
    if rest.contains("::") {
        return Err(format!("invalid selector `{selector}`"));
    }
    let parts: Vec<&str> = rest.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 || parts.iter().any(|part| part.is_empty()) {
        return Err(format!(
            "invalid selector `{selector}`; expected `pkg.item`, `pkg.Type.item`, or `dep::pkg.item`"
        ));
    }
    let package = parts[0];
    let module_id = find_module(checked, dependency_key, package)?;
    let Some(ir_module) = resolved_ir_module(ir, module_id) else {
        return Err(format!(
            "internal error: no IR module for package `{package}`"
        ));
    };
    let prefix = match dependency_key {
        Some(key) => format!("{key}::{package}"),
        None => package.to_string(),
    };

    if parts.len() == 3 {
        let type_name = parts[1];
        let item = parts[2];
        let matches: Vec<(usize, &IrFn)> = ir_module
            .functions
            .iter()
            .enumerate()
            .filter(|(_, function)| function.name == item)
            .filter(|(_, function)| {
                function.is_receiver
                    && function.params.first().is_some_and(|param| {
                        matches!(&param.ty, Ty::Named(name, _) if name.name == type_name && name.module == module_id)
                    })
            })
            .collect();
        return match matches.len() {
            0 => Err(format!(
                "unknown receiver function `{selector}` (no function `{item}` on type `{type_name}` in package `{prefix}`)"
            )),
            1 => Ok(ResolvedItem::Function {
                module: module_id,
                function: matches[0].1.clone(),
                function_index: matches[0].0,
            }),
            _ => {
                let mut message = format!("ambiguous selector `{selector}`; candidates:\n");
                for (_, function) in matches {
                    message.push_str(&format!(
                        "  {} (use {})\n",
                        fn_signature(function),
                        candidate_selector(&prefix, function)
                    ));
                }
                Err(message.trim_end().to_string())
            }
        };
    }

    let item = parts[1];
    let functions: Vec<(usize, &IrFn)> = ir_module
        .functions
        .iter()
        .enumerate()
        .filter(|(_, function)| function.name == item)
        .collect();
    let bindings: Vec<(usize, &IrBinding)> = ir_module
        .bindings
        .iter()
        .enumerate()
        .filter(|(_, binding)| binding.name == item)
        .collect();

    if !functions.is_empty() && !bindings.is_empty() {
        return Err(format!(
            "selector `{selector}` matches both function `{}` and binding `{}: {}`",
            fn_signature(functions[0].1),
            bindings[0].1.name,
            bindings[0].1.ty
        ));
    }
    if functions.len() > 1 {
        let mut message = format!("ambiguous selector `{selector}`; candidates:\n");
        for (_, function) in functions {
            message.push_str(&format!(
                "  {} (use {})\n",
                fn_signature(function),
                candidate_selector(&prefix, function)
            ));
        }
        return Err(message.trim_end().to_string());
    }
    if functions.len() == 1 {
        return Ok(ResolvedItem::Function {
            module: module_id,
            function: functions[0].1.clone(),
            function_index: functions[0].0,
        });
    }
    if bindings.len() == 1 {
        return Ok(ResolvedItem::Binding {
            module: module_id,
            binding: bindings[0].1.clone(),
            binding_index: bindings[0].0,
        });
    }
    if bindings.len() > 1 {
        return Err(format!(
            "ambiguous selector `{selector}` matches multiple bindings"
        ));
    }
    Err(format!(
        "unknown item `{item}` in package `{prefix}` (selector `{selector}`)"
    ))
}

fn type_preflight_error(ty: &Ty, ir: &IrProgram, role: &str) -> Option<String> {
    if lt_hir::types::contains_function(ty) || lt_hir::types::contains_fnptr(ty) {
        return Some(format!(
            "{role} type `{ty}` contains a function value, which `lt call` does not support yet"
        ));
    }
    if lt_interp::type_contains_handle(ty) {
        return Some(format!(
            "{role} type `{ty}` contains a handle, which `lt call` does not support"
        ));
    }
    match lt_interp::ensure_val_representable(ty, ir) {
        Ok(()) => None,
        Err(error) => Some(format!(
            "{role} type `{ty}` is not supported by the interpreter: {}",
            error.message()
        )),
    }
}

fn item_label(checked: &CheckOutput, _selector: &str, item: &ResolvedItem) -> String {
    let module = module_frame_name(checked, item.module());
    match item {
        ResolvedItem::Function { function, .. } => format!("{module}.{}", function.name),
        ResolvedItem::Binding { binding, .. } => format!("{module}.{}", binding.name),
    }
}

fn format_frames(checked: &CheckOutput, frames: &[CallFrame]) -> String {
    frames
        .iter()
        .map(|frame| {
            format!(
                "{}.{}",
                module_frame_name(checked, frame.module),
                frame.item
            )
        })
        .collect::<Vec<_>>()
        .join(" -> ")
}

fn print_native_error(
    checked: &CheckOutput,
    selector: &str,
    module_id: usize,
    item: &str,
    kind: NativeKind,
    frames: &[CallFrame],
) -> i32 {
    let module = module_frame_name(checked, module_id);
    match kind {
        NativeKind::Procedure => eprintln!(
            "lt: cannot execute `{module}.{item}`: package `{module}` is native and has no LT body"
        ),
        NativeKind::Binding => eprintln!(
            "lt: cannot execute binding `{module}.{item}`: package `{module}` is native and has no LT initializer"
        ),
    }
    if !frames.is_empty() {
        eprintln!("  called from: {}", format_frames(checked, frames));
    }
    eprintln!("  help: type-only native packages work in `lt call`");
    eprintln!(
        "  help: run the host backend instead: lt call --target ts {selector} --args '{{...}}'"
    );
    1
}

fn report_call_error(checked: &CheckOutput, selector: &str, error: CallError) -> i32 {
    match &error.kind {
        CallErrorKind::Native {
            module_id,
            item,
            kind,
            ..
        } => {
            let frames = if error.frames.is_empty() {
                vec![CallFrame {
                    module: *module_id,
                    item: item.clone(),
                }]
            } else {
                error.frames.clone()
            };
            print_native_error(checked, selector, *module_id, item, *kind, &frames)
        }
        CallErrorKind::Unsupported { construct } => {
            eprintln!("lt: unsupported construct: {construct}");
            if !error.frames.is_empty() {
                eprintln!("  called from: {}", format_frames(checked, &error.frames));
            }
            1
        }
        CallErrorKind::Fuel => {
            eprintln!("lt: evaluation failed: fuel exhausted");
            if !error.frames.is_empty() {
                eprintln!("  called from: {}", format_frames(checked, &error.frames));
            }
            1
        }
        CallErrorKind::Recursion => {
            eprintln!("lt: evaluation failed (recursion limit): {}", error.message);
            if !error.frames.is_empty() {
                eprintln!("  called from: {}", format_frames(checked, &error.frames));
            }
            1
        }
        CallErrorKind::Runtime => {
            eprintln!("lt: runtime error: {}", error.message);
            if !error.frames.is_empty() {
                eprintln!("  called from: {}", format_frames(checked, &error.frames));
            }
            1
        }
    }
}

fn preflight(
    checked: &CheckOutput,
    ir: &IrProgram,
    selector: &str,
    item: &ResolvedItem,
) -> Result<(), i32> {
    let module_id = item.module();
    let module = resolved_ir_module(ir, module_id);
    let is_native = module.is_some_and(|module| module.is_native);
    match item {
        ResolvedItem::Function { function, .. } => {
            if is_native || function.is_native {
                let frames = vec![CallFrame {
                    module: module_id,
                    item: function.name.clone(),
                }];
                print_native_error(
                    checked,
                    selector,
                    module_id,
                    &function.name,
                    NativeKind::Procedure,
                    &frames,
                );
                return Err(1);
            }
            if !function.generics.is_empty() {
                eprintln!(
                    "lt: cannot call generic function `{}`: generic functions are not supported by `lt call`",
                    item_label(checked, selector, item)
                );
                return Err(1);
            }
            for param in &function.params {
                if let Some(reason) = type_preflight_error(&param.ty, ir, "parameter") {
                    eprintln!(
                        "lt: cannot call `{}`: {reason}",
                        item_label(checked, selector, item)
                    );
                    return Err(1);
                }
            }
            if let Some(reason) = type_preflight_error(&function.ret, ir, "return") {
                eprintln!(
                    "lt: cannot call `{}`: {reason}",
                    item_label(checked, selector, item)
                );
                return Err(1);
            }
        }
        ResolvedItem::Binding { binding, .. } => {
            if is_native || binding.is_native {
                let frames = vec![CallFrame {
                    module: module_id,
                    item: binding.name.clone(),
                }];
                print_native_error(
                    checked,
                    selector,
                    module_id,
                    &binding.name,
                    NativeKind::Binding,
                    &frames,
                );
                return Err(1);
            }
            if let Some(reason) = type_preflight_error(&binding.ty, ir, "binding") {
                eprintln!(
                    "lt: cannot evaluate `{}`: {reason}",
                    item_label(checked, selector, item)
                );
                return Err(1);
            }
        }
    }
    Ok(())
}

fn read_args_source(raw: &str) -> Result<String, i32> {
    if raw == "-" {
        use std::io::Read;
        let mut buffer = String::new();
        std::io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|error| {
                eprintln!("lt: cannot read --args from stdin: {error}");
                2
            })?;
        return Ok(buffer);
    }
    if let Some(path) = raw.strip_prefix('@') {
        return std::fs::read_to_string(path).map_err(|error| {
            eprintln!("lt: cannot read --args file `{path}`: {error}");
            2
        });
    }
    Ok(raw.to_string())
}

fn parse_args_object(options: &CallOptions) -> Result<Json, i32> {
    if let Some(raw) = &options.args_json {
        let source = read_args_source(raw)?;
        let json = lt_interp::parse_json(&source).map_err(|error| {
            eprintln!("lt: invalid JSON for `--args`: {error}");
            2
        })?;
        return match json {
            Json::Obj(fields) => {
                let mut seen = HashSet::new();
                for (key, _) in &fields {
                    if !seen.insert(key.clone()) {
                        eprintln!("lt: duplicate argument `{key}` in `--args`");
                        return Err(2);
                    }
                }
                Ok(Json::Obj(fields))
            }
            _ => {
                eprintln!("lt: `--args` must be a JSON object mapping parameter names to values");
                Err(2)
            }
        };
    }
    if !options.arg_entries.is_empty() {
        let mut fields = Vec::with_capacity(options.arg_entries.len());
        let mut seen = HashSet::new();
        for entry in &options.arg_entries {
            let Some((name, raw)) = entry.split_once('=') else {
                eprintln!("lt: `--arg` expects `name=<json>`, got `{entry}`");
                return Err(2);
            };
            if name.is_empty() || name.starts_with('-') {
                eprintln!("lt: invalid argument name in `--arg {entry}`");
                return Err(2);
            }
            if !seen.insert(name.to_string()) {
                eprintln!("lt: duplicate `--arg` for `{name}`");
                return Err(2);
            }
            let json = lt_interp::parse_json(raw).map_err(|error| {
                eprintln!("lt: invalid JSON for `--arg {name}`: {error}");
                2
            })?;
            fields.push((name.to_string(), json));
        }
        return Ok(Json::Obj(fields));
    }
    Ok(Json::Obj(Vec::new()))
}

fn decode_function_args(
    function: &IrFn,
    args: &Json,
    ir: &IrProgram,
    selector: &str,
) -> Result<Vec<lt_interp::Val>, i32> {
    let fields = match args {
        Json::Obj(fields) => fields,
        _ => {
            eprintln!("lt: arguments must be a JSON object");
            return Err(2);
        }
    };
    let mut provided: HashMap<&str, &Json> = HashMap::new();
    for (key, value) in fields {
        if !function.params.iter().any(|param| param.name == *key) {
            eprintln!("lt: unknown argument `{key}` for `{selector}`");
            return Err(2);
        }
        provided.insert(key.as_str(), value);
    }
    let mut values = Vec::with_capacity(function.params.len());
    for param in &function.params {
        let Some(value) = provided.get(param.name.as_str()) else {
            eprintln!(
                "lt: missing required argument `{}` for `{selector}`",
                param.name
            );
            return Err(2);
        };
        match lt_interp::decode_json_at(&param.ty, value, ir, &format!("$.{}", param.name)) {
            Ok(val) => values.push(val),
            Err(error) if error.is_invalid() => {
                eprintln!("lt: invalid argument: {error}");
                return Err(2);
            }
            Err(error) => {
                eprintln!("lt: cannot decode argument `{}`: {error}", param.name);
                return Err(1);
            }
        }
    }
    Ok(values)
}

fn decode_binding_args(args: &Json, selector: &str) -> Result<(), i32> {
    if let Json::Obj(fields) = args {
        if let Some((name, _)) = fields.first() {
            eprintln!("lt: unknown argument `{name}` for binding `{selector}`");
            return Err(2);
        }
        Ok(())
    } else {
        eprintln!("lt: arguments must be a JSON object");
        Err(2)
    }
}

fn run_call(options: &CallOptions) -> i32 {
    let selector = options.selector.as_deref().unwrap_or_default();
    let entries = match resolve_entries(options) {
        Ok(entries) => entries,
        Err(code) => return code,
    };
    let (checked, ir, _manager) = match crate::prepare_ex_with_profiles(
        &entries,
        lt_pkg::Mode::Locked,
        options.offline,
        true,
        false,
        &options.profiles,
        "call",
        &options.config_vars,
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let resolved = match resolve_selector(&checked, &ir, selector) {
        Ok(resolved) => resolved,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    if let Err(code) = preflight(&checked, &ir, selector, &resolved) {
        return code;
    }
    let args_json = match parse_args_object(options) {
        Ok(args) => args,
        Err(code) => return code,
    };
    let fuel = options.fuel.unwrap_or(1_000_000);
    let mut ctx = lt_interp::new_ctx(fuel);
    match &resolved {
        ResolvedItem::Function {
            module,
            function,
            function_index,
        } => {
            let args = match decode_function_args(function, &args_json, &ir, selector) {
                Ok(args) => args,
                Err(code) => return code,
            };
            match lt_interp::invoke_fn_index(&ir, *module, *function_index, args, &mut ctx) {
                Ok(value) => match lt_interp::encode_val(&function.ret, &value, &ir) {
                    Ok(json) => {
                        if options.json {
                            println!("{}", json.to_string());
                        } else {
                            println!("{}", lt_interp::pretty(&value));
                        }
                        0
                    }
                    Err(error) => {
                        eprintln!("lt: cannot encode result: {error}");
                        1
                    }
                },
                Err(error) => report_call_error(&checked, selector, error),
            }
        }
        ResolvedItem::Binding {
            module, binding, ..
        } => {
            if let Err(code) = decode_binding_args(&args_json, selector) {
                return code;
            }
            match lt_interp::invoke_binding(&ir, *module, &binding.name, &mut ctx) {
                Ok(value) => match lt_interp::encode_val(&binding.ty, &value, &ir) {
                    Ok(json) => {
                        if options.json {
                            println!("{}", json.to_string());
                        } else {
                            println!("{}", lt_interp::pretty(&value));
                        }
                        0
                    }
                    Err(error) => {
                        eprintln!("lt: cannot encode result: {error}");
                        1
                    }
                },
                Err(error) => report_call_error(&checked, selector, error),
            }
        }
    }
}

fn canonicalize_function_args(
    function: &IrFn,
    args: &Json,
    ir: &IrProgram,
    selector: &str,
) -> Result<Json, i32> {
    let fields = match args {
        Json::Obj(fields) => fields,
        _ => {
            eprintln!("lt: arguments must be a JSON object");
            return Err(2);
        }
    };
    let mut provided: HashMap<&str, &Json> = HashMap::new();
    for (key, value) in fields {
        if !function.params.iter().any(|param| param.name == *key) {
            eprintln!("lt: unknown argument `{key}` for `{selector}`");
            return Err(2);
        }
        if provided.insert(key.as_str(), value).is_some() {
            eprintln!("lt: duplicate argument `{key}`");
            return Err(2);
        }
    }
    let mut out = Vec::with_capacity(function.params.len());
    for param in &function.params {
        let Some(value) = provided.get(param.name.as_str()) else {
            eprintln!(
                "lt: missing required argument `{}` for `{selector}`",
                param.name
            );
            return Err(2);
        };
        match lt_interp::canonicalize_json_at(&param.ty, value, ir, &format!("$.{}", param.name)) {
            Ok(canonical) => out.push((param.name.clone(), canonical)),
            Err(error) if error.is_invalid() => {
                eprintln!("lt: invalid argument: {error}");
                return Err(2);
            }
            Err(error) => {
                eprintln!("lt: cannot canonicalize argument `{}`: {error}", param.name);
                return Err(1);
            }
        }
    }
    Ok(Json::Obj(out))
}

fn patch_ts_node_imports(content: &str) -> String {
    let mut out = String::new();
    for line in content.lines() {
        let mut changed = line.to_string();
        for marker in ["from \"", "import \""] {
            if let Some(pos) = changed.find(marker) {
                let start = pos + marker.len();
                if let Some(end_rel) = changed[start..].find('"') {
                    let end = start + end_rel;
                    let spec = &changed[start..end];
                    if spec.starts_with('.')
                        && !spec.ends_with(".ts")
                        && !spec.ends_with(".json")
                        && !spec.ends_with(".js")
                        && !spec.ends_with(".mjs")
                    {
                        changed.insert_str(end, ".ts");
                    }
                }
            }
        }
        out.push_str(&changed);
        out.push('\n');
    }
    out
}

struct TempBuildDir {
    path: PathBuf,
    keep: bool,
}

impl TempBuildDir {
    fn create(target: &str, keep: bool) -> Result<Self, String> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        if let Err(error) = std::fs::create_dir_all(&base) {
            return Err(format!(
                "cannot create temporary directory `{}`: {error}",
                base.display()
            ));
        }
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        for attempt in 0..100u128 {
            let nanos = start + attempt;
            let path = base.join(format!("lt-call-{target}-{pid}-{nanos}"));
            if !keep {
                // Install the handler before the directory becomes visible so
                // an immediate SIGINT cannot race cleanup registration.
                signals::register(&path);
            }
            match create_private_temp_dir(&path) {
                Ok(()) => {
                    if keep {
                        eprintln!("lt: kept build at {}", path.display());
                    }
                    return Ok(Self { path, keep });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !keep {
                        signals::unregister();
                    }
                    continue;
                }
                Err(error) => {
                    if !keep {
                        signals::unregister();
                    }
                    return Err(format!(
                        "cannot create temporary build directory `{}`: {error}",
                        path.display()
                    ));
                }
            }
        }
        Err("cannot create temporary build directory: too many collisions".to_string())
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
fn create_private_temp_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_private_temp_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}

impl Drop for TempBuildDir {
    fn drop(&mut self) {
        if !self.keep {
            signals::unregister();
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(unix)]
mod signals {
    use std::ffi::c_int;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::{Mutex, OnceLock};

    static CLEANUP_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
    static PIPE_WRITE: AtomicI32 = AtomicI32::new(-1);
    static INIT: OnceLock<()> = OnceLock::new();

    extern "C" {
        fn signal(signum: c_int, handler: usize) -> usize;
        fn pipe(fds: *mut c_int) -> c_int;
        fn write(fd: c_int, buf: *const u8, count: usize) -> isize;
        fn read(fd: c_int, buf: *mut u8, count: usize) -> isize;
        fn _exit(code: c_int) -> !;
    }

    extern "C" fn handler(sig: c_int) {
        // Async-signal-safe: only write one byte to the cleanup pipe.
        let fd = PIPE_WRITE.load(Ordering::SeqCst);
        if fd >= 0 {
            let byte = sig as u8;
            unsafe {
                write(fd, &byte, 1);
            }
        }
    }

    fn ensure_dispatcher() {
        INIT.get_or_init(|| {
            let mut fds = [-1 as c_int; 2];
            unsafe {
                if pipe(fds.as_mut_ptr()) != 0 {
                    return;
                }
                PIPE_WRITE.store(fds[1], Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut byte = [0u8; 1];
                    loop {
                        let read_len = read(fds[0], byte.as_mut_ptr(), 1);
                        if read_len <= 0 {
                            continue;
                        }
                        let sig = byte[0] as c_int;
                        if let Ok(mut guard) = CLEANUP_PATH.lock() {
                            if let Some(path) = guard.take() {
                                let _ = std::fs::remove_dir_all(&path);
                            }
                        }
                        _exit(128 + sig);
                    }
                });
                signal(2, handler as *const () as usize);
                signal(15, handler as *const () as usize);
            }
        });
    }

    pub fn register(path: &Path) {
        if let Ok(mut guard) = CLEANUP_PATH.lock() {
            *guard = Some(path.to_path_buf());
        }
        ensure_dispatcher();
    }

    pub fn unregister() {
        if let Ok(mut guard) = CLEANUP_PATH.lock() {
            *guard = None;
        }
    }
}

#[cfg(not(unix))]
mod signals {
    pub fn register(_path: &std::path::Path) {}
    pub fn unregister() {}
}

const HOST_TARGETS: [&str; 5] = ["ts", "py", "go", "c", "rs"];

fn target_label(target: &str) -> &'static str {
    match target {
        "ts" => "TypeScript",
        "py" => "Python",
        "go" => "Go",
        "c" => "C",
        "rs" => "Rust",
        _ => "host",
    }
}

/// Output-relative path of the runner harness each emitter's `emit_runner`
/// produces and the CLI invokes.
fn host_runner_path(target: &str) -> PathBuf {
    match target {
        "ts" => PathBuf::from("_lt_runner/runner.ts"),
        "py" => PathBuf::from("runner.py"),
        "go" => PathBuf::from("_lt_runner/main.go"),
        "c" => PathBuf::from("_lt_runner/runner.c"),
        "rs" => PathBuf::from("examples/lt_runner.rs"),
        _ => PathBuf::from("_lt_runner/runner"),
    }
}

fn emit_host_runner(
    target: &str,
    ir: &IrProgram,
    module: usize,
    runner_target: RunnerTarget,
) -> Result<(PathBuf, String), String> {
    match target {
        "ts" => lt_emit_ts::emit_runner(ir, module, runner_target)
            .map(|file| (file.path, file.contents)),
        "py" => lt_emit_py::emit_runner(ir, module, runner_target)
            .map(|file| (file.path, file.contents)),
        "go" => lt_emit_go::emit_runner(ir, module, runner_target)
            .map(|file| (file.path, file.contents)),
        "c" => {
            lt_emit_c::emit_runner(ir, module, runner_target).map(|file| (file.path, file.contents))
        }
        "rs" => lt_emit_rs::emit_runner(ir, module, runner_target)
            .map(|file| (file.path, file.contents)),
        _ => Err(format!("unknown target `{target}`")),
    }
}

fn run_child_with_stdin(
    command: &mut Command,
    args_json: &str,
    label: &str,
    tool: &str,
) -> Result<String, i32> {
    let mut child = match command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            eprintln!("lt: cannot run {label} runner (`{tool}`): {error}");
            return Err(1);
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(args_json.as_bytes());
    }
    let output = match child.wait_with_output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("lt: cannot wait for the {label} runner (`{tool}`): {error}");
            return Err(1);
        }
    };
    if !output.stderr.is_empty() {
        let _ = std::io::stderr().write_all(&output.stderr);
        if !output.stderr.ends_with(b"\n") {
            eprintln!();
        }
    }
    if !output.status.success() {
        let status = output
            .status
            .code()
            .map(|code| code.to_string())
            .unwrap_or_else(|| "terminated by signal".to_string());
        eprintln!("lt: {label} runner failed (exit {status})");
        return Err(1);
    }
    String::from_utf8(output.stdout).map_err(|error| {
        eprintln!("lt: {label} runner returned non-UTF-8 output: {error}");
        1
    })
}

fn run_host_runner(
    target: &str,
    temp_root: &Path,
    out_dir: &Path,
    runner_file: &Path,
    files: &[(PathBuf, Vec<u8>)],
    args_json: &str,
) -> Result<String, i32> {
    let label = target_label(target);
    let tool = match target {
        "ts" => "node",
        "py" => "python3",
        "go" => "go",
        "c" => "cc",
        "rs" => "cargo",
        _ => target,
    };
    match target {
        "ts" => {
            let mut command = Command::new("node");
            command
                .arg("--experimental-strip-types")
                .arg(runner_file)
                .current_dir(out_dir);
            run_child_with_stdin(&mut command, args_json, label, tool)
        }
        "py" => {
            let mut command = Command::new("python3");
            command.arg("runner.py").current_dir(out_dir);
            run_child_with_stdin(&mut command, args_json, label, tool)
        }
        "go" => {
            let mut command = Command::new("go");
            command.arg("run").arg("./_lt_runner").current_dir(out_dir);
            run_child_with_stdin(&mut command, args_json, label, tool)
        }
        "c" => {
            let mut sources: Vec<PathBuf> = files
                .iter()
                .filter(|(path, _)| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
                .map(|(path, _)| out_dir.join(path))
                .collect();
            sources.sort();
            sources.dedup();
            let binary_dir = out_dir.join("_lt_runner");
            if let Err(error) = std::fs::create_dir_all(&binary_dir) {
                eprintln!("lt: cannot create `{}`: {error}", binary_dir.display());
                return Err(1);
            }
            let binary = binary_dir.join("lt_runner_bin");
            let build = Command::new("cc")
                .arg("-std=c11")
                .arg("-O2")
                .arg("-I")
                .arg(out_dir)
                .args(&sources)
                .arg("-o")
                .arg(&binary)
                .arg("-lm")
                .output();
            match build {
                Ok(output) => {
                    if !output.stderr.is_empty() {
                        let _ = std::io::stderr().write_all(&output.stderr);
                        if !output.stderr.ends_with(b"\n") {
                            eprintln!();
                        }
                    }
                    if !output.status.success() {
                        eprintln!("lt: C runner compilation failed");
                        return Err(1);
                    }
                }
                Err(error) => {
                    eprintln!("lt: cannot run the C compiler (`cc`) for `--target c`: {error}");
                    return Err(1);
                }
            }
            let mut command = Command::new(&binary);
            command.current_dir(out_dir);
            run_child_with_stdin(&mut command, args_json, label, tool)
        }
        "rs" => {
            let mut command = Command::new("cargo");
            command
                .arg("run")
                .arg("--quiet")
                .arg("--example")
                .arg("lt_runner")
                .current_dir(out_dir)
                .env("CARGO_TARGET_DIR", temp_root.join("target"));
            run_child_with_stdin(&mut command, args_json, label, tool)
        }
        _ => {
            eprintln!("lt: unknown target `{target}`");
            Err(1)
        }
    }
}

fn run_host_call(options: &CallOptions) -> i32 {
    let selector = options.selector.as_deref().unwrap_or_default();
    let target = match options.target.as_deref() {
        Some(target) if HOST_TARGETS.contains(&target) => target,
        Some(target) => {
            eprintln!("lt: unknown target `{target}`");
            return 2;
        }
        None => unreachable!("run_host_call requires --target"),
    };
    let entries = match resolve_entries(options) {
        Ok(entries) => entries,
        Err(code) => return code,
    };
    let (checked, mut ir, mut manager) = match crate::prepare_ex_with_profiles(
        &entries,
        lt_pkg::Mode::Locked,
        options.offline,
        true,
        false,
        &options.profiles,
        "call",
        &options.config_vars,
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    if let Some(error) = crate::target_validation(target, &ir) {
        eprintln!("lt: {error}");
        return 1;
    }
    let resolved = match resolve_selector(&checked, &ir, selector) {
        Ok(resolved) => resolved,
        Err(error) => {
            eprintln!("lt: {error}");
            return 2;
        }
    };
    let module_id = resolved.module();
    let ir_module_index = ir
        .modules
        .iter()
        .position(|module| module.id == module_id)
        .unwrap_or(module_id);
    let runner_target = match &resolved {
        ResolvedItem::Function { function_index, .. } => RunnerTarget::Function(*function_index),
        ResolvedItem::Binding { binding_index, .. } => RunnerTarget::Binding(*binding_index),
    };
    let args_json = match parse_args_object(options) {
        Ok(args) => args,
        Err(code) => return code,
    };
    let canonical_args = match &resolved {
        ResolvedItem::Function { function, .. } => {
            match canonicalize_function_args(function, &args_json, &ir, selector) {
                Ok(args) => args,
                Err(code) => return code,
            }
        }
        ResolvedItem::Binding { .. } => {
            if let Err(code) = decode_binding_args(&args_json, selector) {
                return code;
            }
            Json::Obj(Vec::new())
        }
    };
    let canonical_args_text = canonical_args.to_string();
    let (runner_path, runner_contents) =
        match emit_host_runner(target, &ir, ir_module_index, runner_target) {
            Ok(runner) => runner,
            Err(error) => {
                eprintln!("lt: cannot call `{selector}`: {error}");
                return 1;
            }
        };

    let temp = match TempBuildDir::create(target, options.keep) {
        Ok(temp) => temp,
        Err(error) => {
            eprintln!("lt: {error}");
            return 1;
        }
    };
    let out_dir = temp.path().join(target);
    let mut files =
        match crate::emit_with_native_in_base(target, &mut ir, &checked, &mut manager, temp.path())
        {
            Ok(files) => files,
            Err(error) => {
                eprintln!("lt: {error}");
                return 1;
            }
        };
    files.push((runner_path, runner_contents.into_bytes()));
    if target == "ts" {
        for (path, contents) in &mut files {
            if path.extension().and_then(|ext| ext.to_str()) == Some("ts") {
                let text = String::from_utf8_lossy(contents);
                *contents = patch_ts_node_imports(&text).into_bytes();
            }
        }
    }
    if let Err(error) = crate::write_output_files(&out_dir, &files) {
        eprintln!("lt: {error}");
        return 1;
    }
    let runner_file = out_dir.join(host_runner_path(target));
    let stdout = match run_host_runner(
        target,
        temp.path(),
        &out_dir,
        &runner_file,
        &files,
        &canonical_args_text,
    ) {
        Ok(stdout) => stdout,
        Err(code) => return code,
    };
    let label = target_label(target);
    let parsed = match lt_interp::parse_json(&stdout) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("lt: {label} runner produced invalid JSON: {error}");
            return 1;
        }
    };
    let ret_ty = match &resolved {
        ResolvedItem::Function { function, .. } => &function.ret,
        ResolvedItem::Binding { binding, .. } => &binding.ty,
    };
    let canonical = match lt_interp::canonicalize_json_at(ret_ty, &parsed, &ir, "$") {
        Ok(value) => value,
        Err(error) => {
            eprintln!("lt: {label} runner result does not match return type: {error}");
            return 1;
        }
    };
    if options.json {
        println!("{}", canonical.to_string());
    } else {
        match lt_interp::decode_json_at(ret_ty, &canonical, &ir, "$") {
            Ok(value) => println!("{}", lt_interp::pretty(&value)),
            Err(error) if error.is_unsupported() => println!("{}", canonical.to_string()),
            Err(error) => {
                eprintln!("lt: cannot decode result: {error}");
                return 1;
            }
        }
    }
    0
}

fn run_list(options: &CallOptions) -> i32 {
    let entries = match resolve_entries(options) {
        Ok(entries) => entries,
        Err(code) => return code,
    };
    let (checked, ir, _manager) = match crate::prepare_ex_with_profiles(
        &entries,
        lt_pkg::Mode::Locked,
        options.offline,
        true,
        false,
        &options.profiles,
        "call",
        &options.config_vars,
    ) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let mut modules: Vec<(String, usize)> = Vec::new();
    for (module_id, module) in checked.program.modules.iter().enumerate() {
        if module.is_stdlib || module.path == Path::new(lt_hir::PRELUDE_PATH) {
            continue;
        }
        let dependency = &checked.program.dependencies[module.dependency];
        let label = if dependency.is_root {
            module.name.clone()
        } else {
            format!("{}::{}", dependency.key, module.name)
        };
        modules.push((label, module_id));
    }
    let requested = options.selector.as_deref();
    let selected: Vec<(String, usize)> = match requested {
        None => modules,
        Some(package) => {
            let exact: Vec<(String, usize)> = modules
                .iter()
                .filter(|(label, _)| label == package)
                .cloned()
                .collect();
            if !exact.is_empty() {
                exact
            } else if !package.contains("::") {
                let by_name: Vec<(String, usize)> = modules
                    .iter()
                    .filter(|(label, _)| {
                        label == package
                            || label
                                .rsplit_once("::")
                                .is_some_and(|(_, name)| name == package)
                    })
                    .cloned()
                    .collect();
                if by_name.is_empty() {
                    eprintln!("lt: unknown package `{package}`");
                    return 2;
                }
                by_name
            } else {
                eprintln!("lt: unknown package `{package}`");
                return 2;
            }
        }
    };
    for (label, module_id) in selected {
        println!("package {label}");
        let Some(module) = resolved_ir_module(&ir, module_id) else {
            continue;
        };
        for function in &module.functions {
            let selector = candidate_selector(&label, function);
            let params: Vec<String> = function
                .params
                .iter()
                .map(|param| format!("{}: {}", param.name, param.ty))
                .collect();
            println!(
                "  fn {selector}: {}({}) -> {}",
                function.name,
                params.join(", "),
                function.ret
            );
        }
        for binding in &module.bindings {
            println!("  binding {}.{}: {}", label, binding.name, binding.ty);
        }
    }
    0
}
