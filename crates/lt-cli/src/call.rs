//! `lt call`: invoke a Lingua Tungga function or package binding through the
//! shared interpreter backend (PR3 scope: interpreter only).

use crate::{prepare_ex, resolve_run_manifest};
use lt_hir::{CheckOutput, Ty};
use lt_interp::{CallError, CallErrorKind, CallFrame, Json, NativeKind};
use lt_ir::{IrBinding, IrFn, IrModule, IrProgram};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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
    positionals: Vec<String>,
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

fn parse_options(args: &[String]) -> Result<CallOptions, i32> {
    let mut options = CallOptions {
        selector: None,
        args_json: None,
        arg_entries: Vec::new(),
        json: false,
        fuel: None,
        entries: Vec::new(),
        offline: false,
        list: false,
        positionals: Vec::new(),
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
    if options.list {
        if options.args_json.is_some()
            || !options.arg_entries.is_empty()
            || options.json
            || options.fuel.is_some()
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
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(code) => return code,
    };
    if options.list {
        return run_list(&options);
    }
    run_call(&options)
}

fn resolve_entries(options: &CallOptions) -> Result<Vec<PathBuf>, i32> {
    if !options.entries.is_empty() {
        return Ok(options.entries.clone());
    }
    let (manifest_dir, manifest) = match resolve_run_manifest() {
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
    let mut files = Vec::new();
    let mut visited = HashSet::new();
    scan_dir(
        &manifest_dir,
        &manifest_dir,
        configured_out.as_deref(),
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
            // or path dependency, not part of this root project's packages.
            if path != root && path.join("lt.toml").is_file() {
                continue;
            }
            scan_dir(root, &path, configured_out, files, visited)?;
        } else if metadata.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("lt")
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
    let bindings: Vec<&IrBinding> = ir_module
        .bindings
        .iter()
        .filter(|binding| binding.name == item)
        .collect();

    if !functions.is_empty() && !bindings.is_empty() {
        return Err(format!(
            "selector `{selector}` matches both function `{}` and binding `{}: {}`",
            fn_signature(functions[0].1),
            bindings[0].name,
            bindings[0].ty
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
            binding: bindings[0].clone(),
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
    let (checked, ir, _manager) =
        match prepare_ex(&entries, lt_pkg::Mode::Locked, options.offline, true, false) {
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
        ResolvedItem::Binding { module, binding } => {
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

fn run_list(options: &CallOptions) -> i32 {
    let entries = match resolve_entries(options) {
        Ok(entries) => entries,
        Err(code) => return code,
    };
    let (checked, ir, _manager) =
        match prepare_ex(&entries, lt_pkg::Mode::Locked, options.offline, true, false) {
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
