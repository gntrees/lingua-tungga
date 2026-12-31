use std::path::{Path, PathBuf};
use std::process::Command;

use lt_emit_rs::{emit_package, emit_runner, emit_usage, EmittedFile};
use lt_hir::{
    check_entries, check_entries_with_dependencies, DependencyResolver, MapLoader,
    ResolvedDependency,
};
use lt_ir::{lower_program, IrProgram, RunnerTarget};

fn lower(files: &[(&str, &str)], entry: &str) -> IrProgram {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let checked = check_entries(&[PathBuf::from(entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    ir
}

fn find<'a>(files: &'a [EmittedFile], path: &str) -> &'a str {
    files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("missing emitted file `{path}`"))
        .contents
        .as_str()
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-emit-rs-audit-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn compile_rust(tag: &str, files: &[EmittedFile]) {
    let dir = temp_dir(tag);
    for file in files {
        let path = dir.join(&file.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, &file.contents).unwrap();
    }
    let output = Command::new("rustc")
        .current_dir(&dir)
        .args([
            "--edition=2021",
            "--crate-type=lib",
            "src/lib.rs",
            "-o",
            "libaudit.rlib",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "rustc failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn predicate_negative_minimum_literals_render_without_overflow() {
    let source = r#"bounds_rs :: package {
  I8Min :: refine I8 where self >= -128
  I64Min :: refine I64 where self >= -9223372036854775808

  expose { I8Min, I64Min }
}"#;
    let ir = lower(&[("bounds_rs.lt", source)], "bounds_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("-128i8"), "{generated}");
    assert!(generated.contains("i64::MIN"), "{generated}");
    compile_rust("pred-min", &files);
}

#[test]
fn function_values_are_cloneable_rc_and_can_be_reassigned_in_captures() {
    let source = r#"fnv_rs :: package {
  apply :: (f: (I64) -> I64, x: I64) -> I64 { f(x) }

  twice :: () -> Result<I64, NumError> {
    g :: (x: I64) => x
    apply(g, 1) + apply(g, 2)
  }

  reassigned :: () -> I64 {
    f: (I64) -> I64 := (x: I64) => x
    change :: () => {
      f = (x: I64) => x
    }
    change()
    f(1)
  }

  expose { apply, reassigned, twice }
}"#;
    let ir = lower(&[("fnv_rs.lt", source)], "fnv_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("std::rc::Rc<dyn std::ops::Fn(i64) -> i64>"),
        "{generated}"
    );
    compile_rust("fn-values", &files);
}

#[test]
fn block_loop_and_match_bindings_restore_outer_variable_types() {
    let source = r#"scope_rs :: package {
  Choice :: enum { Num(I64) Text(Utf8) }

  shadow :: (flag: Bool, choice: Choice) -> Result<I64, NumError> {
    x: I64 :: 1
    if flag {
      x: Utf8 :: "shadow"
      if true { }
    }
    r :: match choice {
      Choice.Num(n) => n
      Choice.Text(x) => 0
    }
    while false {
      x: Utf8 :: "loop"
    }
    x + 1
  }

  expose { shadow }
}"#;
    let ir = lower(&[("scope_rs.lt", source)], "scope_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("fixed::i64::add(x, 1i64)"),
        "outer x should still be numeric: {generated}"
    );
    compile_rust("scope", &files);
}

#[test]
fn generic_enum_pattern_payloads_are_substituted() {
    let source = r#"generic_pat_rs :: package {
  Choice :: enum { Num(I64) Text(Utf8) }
  Point :: struct { x: I64 y: I64 }
  E<T> :: enum { Wrap(T) Empty }

  take :: (e: E<Choice>) -> Result<I64, NumError> {
    match e {
      E.Wrap(Choice.Num(v)) => v + 1
      E.Wrap(Choice.Text(_)) => Ok(0)
      E.Empty => Ok(0)
    }
  }

  take_point :: (e: E<Point>) -> Result<I64, NumError> {
    match e {
      E.Wrap(Point { x, y }) => x + y
      E.Empty => Ok(0)
    }
  }

  expose { take, take_point }
}"#;
    let ir = lower(&[("generic_pat_rs.lt", source)], "generic_pat_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("E::Wrap(Choice::Num(v))"), "{generated}");
    assert!(
        generated.contains("E::Wrap(Point { x: x, y: y })"),
        "{generated}"
    );
    compile_rust("generic-pattern", &files);
}

#[test]
fn wrapped_capture_borrow_only_builtin_borrows_without_moving() {
    let source = r#"capture_builtin_rs :: package {
  list { List }, option :: use "std"

  run :: () -> I64 {
    xs: List<I64> := [1, 2, 3]
    read :: () => {
      xs = xs.push(4)
      option.unwrap_or(xs.get(0), 0)
    }
    read()
  }

  expose { run }
}"#;
    let ir = lower(
        &[("capture_builtin_rs.lt", source)],
        "capture_builtin_rs.lt",
    );
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains(".borrow().clone()"),
        "wrapped borrow builtin: {generated}"
    );
    compile_rust("capture-builtin", &files);
}

#[test]
fn array_get_borrows_receiver_instead_of_moving_it() {
    let source = r#"array_rs :: package {
  option :: use "std"

  read_twice :: () -> Result<I64, NumError> {
    xs: I64[3] :: [1, 2, 3]
    a :: option.unwrap_or(xs[0], 0)
    b :: option.unwrap_or(xs[1], 0)
    a + b
  }

  expose { read_twice }
}"#;
    let ir = lower(&[("array_rs.lt", source)], "array_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains(".get("), "{generated}");
    assert!(!generated.contains("into_iter().nth"), "{generated}");
    compile_rust("array-get", &files);
}

struct FakeDependencies;

impl DependencyResolver for FakeDependencies {
    fn project_root(&mut self, _entry: &Path) -> Result<PathBuf, String> {
        Ok(PathBuf::from("."))
    }

    fn resolve(&mut self, _from: &Path, key: &str) -> Result<ResolvedDependency, String> {
        if key == "acme" {
            Ok(ResolvedDependency {
                key: key.to_string(),
                source: "test+acme".to_string(),
                root: PathBuf::from("acme"),
            })
        } else {
            Err(format!("unexpected dependency `{key}`"))
        }
    }
}

#[test]
fn usage_imports_generated_check_constructors_and_dependency_modules() {
    let dep = r#"dep_usage_rs :: package {
  make :: () -> I64 { 5 }

  expose { make }
}"#;
    let main = r#"main_usage_rs :: package {
  expect :: use "std"
  dep_usage_rs as deps { make } :: use "acme"

  Small :: refine I64 where self > 0

  checks :: test {
    expect.eq(make(), 5)
    expect.eq(check_small(2), Some(2))
  }

  expose { Small }
}"#;
    let mut loader = MapLoader::new();
    loader.add("acme/dep_usage_rs.lt", dep);
    loader.add("main_usage_rs.lt", main);
    let checked = check_entries_with_dependencies(
        &[PathBuf::from("main_usage_rs.lt")],
        &mut loader,
        &mut FakeDependencies,
    );
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    let files = emit_usage(&ir);
    let usage = find(&files, "examples/main_usage_rs.rs");
    assert!(usage.contains("use lingua_tungga_out::*;"), "{usage}");
    assert!(
        usage.contains("use lingua_tungga_out::main_usage_rs::*;"),
        "{usage}"
    );
}

#[test]
fn lambda_expression_has_function_type_even_when_body_is_unit() {
    let source = r#"lambda_ty_rs :: package {
  run :: () -> I64 {
    f :: if true {
      () => {
      }
    } else {
      () => {
      }
    }
    f()
    1
  }

  expose { run }
}"#;
    let ir = lower(&[("lambda_ty_rs.lt", source)], "lambda_ty_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("std::rc::Rc<dyn std::ops::Fn() -> ()>"),
        "{generated}"
    );
    compile_rust("lambda-unit", &files);
}

#[test]
fn match_guard_prelude_does_not_move_non_copy_variables() {
    let source = r#"guard_move_rs :: package {
  list { List } :: use "std"

  f :: api (xs: List<I64>) -> U64 {
    n := 0
    match Some(xs.len()) {
      Some(len) if (() => n >= 0)() && xs.len() == len => xs.len()
      _ => xs.len()
    }
  }

  expose { f }
}"#;
    let ir = lower(&[("guard_move_rs.lt", source)], "guard_move_rs.lt");
    let files = emit_package(&ir);
    compile_rust("guard-move", &files);
}

#[test]
fn special_names_and_type_named_self_are_escaped_injectively() {
    let source = r#"names_rs :: package {
  Self :: struct {
    self: I64
    self_: I64
    super: I64
    crate: I64
  }

  read :: (v: Self) -> Result<I64, NumError> {
    v.self + v.self_
  }

  expose { read }
}"#;
    let ir = lower(&[("names_rs.lt", source)], "names_rs.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("pub struct Self_"), "{generated}");
    assert!(generated.contains("pub self_: i64"), "{generated}");
    assert!(generated.contains("pub self__: i64"), "{generated}");
    assert!(generated.contains("pub super_: i64"), "{generated}");
    assert!(generated.contains("pub crate_: i64"), "{generated}");
    compile_rust("names", &files);
}

#[test]
fn package_named_lt_does_not_collide_with_runtime_module() {
    let source = r#"lt :: package {
  value :: () -> I64 { 7 }

  expose { value }
}"#;
    let ir = lower(&[("lt.lt", source)], "lt.lt");
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("pub mod lt {\n"), "{generated}");
    assert!(generated.contains("pub mod __lt_pkg_lt {"), "{generated}");
    compile_rust("package-lt", &files);
}

#[test]
fn runner_rejects_changing_argument_recursive_generics() {
    let source = r#"p :: package {
  list { List } :: use "std"

  K<T> :: enum {
    Marker(List<U8>)
    Raw(T)
    Next(K<List<T>>)
  }

  show_k :: (k: K<I64>) -> Utf8 { `${k}` }

  expose { show_k }
}"#;
    let ir = lower(&[("p.lt", source)], "p.lt");
    let module = ir.modules.iter().find(|m| m.name == "p").expect("module");
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "show_k")
        .expect("show_k");
    let error = emit_runner(&ir, module.id, RunnerTarget::Function(index)).unwrap_err();
    assert!(
        error.contains("changing type arguments"),
        "unexpected error: {error}"
    );
}
