use std::path::{Path, PathBuf};

use lt_emit_ts::{emit_package, emit_usage, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrProgram, RunnerTarget};

fn lower_with_names(files: &[(&str, &str)], entry: &str) -> IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let root = Path::new(entry)
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| {
            let base = module.path.strip_prefix(&root).unwrap();
            match base.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                Some(dir) => format!("{}/{}", dir.to_string_lossy(), module.name),
                None => module.name.clone(),
            }
        })
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    ir
}

fn lower(source: &str) -> IrProgram {
    lower_with_names(&[("p.lt", source)], "p.lt")
}

fn emit(source: &str) -> Vec<EmittedFile> {
    emit_package(&lower(source))
}

fn find(files: &[EmittedFile], path: &str) -> String {
    files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("missing emitted file `{path}`"))
        .contents
        .clone()
}

#[test]
fn shadowed_local_restores_static_type_for_later_equality() {
    let module = find(
        &emit(
            r#"scope_ts :: package {
  Point :: struct {
    x: I64
    y: I64
  }
  f :: (flag: Bool, p: Point, q: Point) -> Bool {
    if flag { p: Utf8 :: "text" }
    p == q
  }

  expose { Point, f }
}"#,
        ),
        "src/scope_ts.ts",
    );
    assert!(module.contains("lt.eq(p, q)"), "{module}");
}

#[test]
fn nested_decimal_description_uses_runtime_descriptor() {
    let module = find(
        &emit(
            r#"desc_ts :: package {
  show :: (x: Option<Decimal<2, I64>>) -> Utf8 { `${x}` }

  expose { show }
}"#,
        ),
        "src/desc_ts.ts",
    );
    assert!(
        module.contains("lt.dispDesc(x, [\"option\", [\"decimal_fixed\", 2]])"),
        "{module}"
    );
}

#[test]
fn array_only_program_selects_list_runtime_module() {
    let files = emit(
        r#"array_ts :: package {
  keep :: api (xs: U8[2]) -> U8[2] { xs }

  expose { keep }
}"#,
    );
    assert!(
        files
            .iter()
            .any(|file| file.path == Path::new("_lingua_rt/list.ts")),
        "list runtime missing"
    );
}

#[test]
fn host_globals_are_routed_through_runtime_helpers() {
    let module = find(
        &emit(
            r#"globals_ts :: package {
  map { Map as StdMap } :: use "std"
  set { Set as StdSet } :: use "std"
  String :: api struct { value: I64 }
  Uint8Array :: api struct { value: I64 }
  Map :: struct { value: I64 }
  Set :: struct { value: I64 }
  show :: api (s: String, xs: U8[2], b: Bytes, m: StdMap<Utf8, I64>, st: StdSet<I64>) -> Utf8 {
    `${s.value}`
  }

  expose { Map, Set, String, Uint8Array, show }
}"#,
        ),
        "src/globals_ts.ts",
    );
    assert!(module.contains("lt.strOf("), "{module}");
    assert!(module.contains("lt.Bytes"), "{module}");
    assert!(module.contains("lt.RoArray<"), "{module}");
    assert!(module.contains("lt.NativeMap<"), "{module}");
    assert!(module.contains("lt.NativeSet<"), "{module}");
}

#[test]
fn usage_builtins_use_usage_module_aliases() {
    let ir = lower_with_names(
        &[(
            "p.lt",
            r#"usage_ts :: package {
  expect, list { List } :: use "std"
  t :: test {
    xs: List<I64> :: [1, 2]
    expect.eq(xs.enumerate().len(), 2)
  }
}"#,
        )],
        "p.lt",
    );
    let files = emit_usage(&ir);
    let usage = files
        .iter()
        .find(|file| file.path.to_string_lossy().contains("usage"))
        .expect("usage file");
    assert!(!usage.contents.contains("new m3."), "{}", usage.contents);
    assert!(usage.contents.contains("Pair("), "{}", usage.contents);
}

#[test]
fn local_module_aliases_are_reserved() {
    let ir = lower_with_names(
        &[
            (
                "dep.lt",
                "dep :: package {\n  answer :: () -> I64 { 7 }\n\n  expose { answer }\n}\n",
            ),
            (
                "main.lt",
                r#"main_ts :: package {
  dep :: use
  f :: () -> I64 {
    m1: I64 :: dep.answer()
    m1
  }

  expose { f }
}"#,
            ),
        ],
        "main.lt",
    );
    let files = emit_package(&ir);
    let main = find(&files, "src/main_ts.ts");
    assert!(!main.contains("let m1 ="), "{main}");
}

#[test]
fn strict_mode_restricted_names_are_escaped() {
    let module = find(
        &emit(
            r#"strict_ts :: package {
  f :: (eval: I64, arguments: I64) -> I64 { eval }

  expose { f }
}"#,
        ),
        "src/strict_ts.ts",
    );
    assert!(module.contains("eval$"), "{module}");
    assert!(module.contains("arguments$"), "{module}");
}

#[test]
fn struct_field_named_to_string_does_not_collide_with_method() {
    let module = find(
        &emit(
            r#"field_ts :: package {
  S :: struct { to_string: I64 }
  make :: () -> S { S(to_string: 1) }
  show :: (s: S) -> Utf8 { `${s.to_string}` }

  expose { S, make, show }
}"#,
        ),
        "src/field_ts.ts",
    );
    assert!(module.contains("toString$"), "{module}");
    assert!(module.contains("toString$: bigint"), "{module}");
    assert!(module.contains("s.toString$"), "{module}");
}

#[test]
fn recursive_generic_enum_runner_returns_unsupported_error() {
    let ir = lower(
        r#"rec_ts :: package {
  list { List } :: use "std"
  K<T> :: enum {
    Raw(T)
    Next(K<List<T>>)
  }
  show :: (k: K<U8>) -> Utf8 { `${k}` }

  expose { K, show }
}"#,
    );
    let module = ir
        .modules
        .iter()
        .find(|module| module.name == "rec_ts")
        .expect("module");
    let function_index = module
        .functions
        .iter()
        .position(|function| function.name == "show")
        .expect("show");
    let error = lt_emit_ts::emit_runner(&ir, module.id, RunnerTarget::Function(function_index))
        .expect_err("recursive generic enum should be unsupported");
    assert!(error.contains("recursive"), "{error}");
}
