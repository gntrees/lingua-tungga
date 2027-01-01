use std::path::{Path, PathBuf};
use std::process::Command;

use lt_emit_py::{emit_package, emit_usage, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::{lower_program, IrProgram};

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

fn emit(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
    emit_package(&lower(files, entry))
}

fn find<'a>(files: &'a [EmittedFile], path: &str) -> &'a str {
    files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("missing emitted file `{path}`"))
        .contents
        .as_str()
}

#[test]
fn non_native_set_boundary_uses_lset_create() {
    let src = r#"set_boundary :: package {
  set { Set } :: import "std"
  export api Wrap :: struct { value: Utf8 }
  export api keep :: (s: Set<Wrap>) -> Set<Wrap> { s }
}"#;
    let files = emit(&[("set_boundary.lt", src)], "set_boundary.lt");
    let module = find(&files, "gen/set_boundary.py");
    assert!(!module.contains(".add("), "{module}");
    assert!(module.contains("builtins.type("), "{module}");
    assert!(module.contains(".create("), "{module}");
}

#[test]
fn nested_let_does_not_leak_vars_type_into_outer_display() {
    let src = r#"vars_scope :: package {
  export f :: (flag: Bool) -> Utf8 {
    x: I64 :: 1
    if flag { x: Bool :: false }
    `${x}`
  }
}"#;
    let files = emit(&[("vars_scope.lt", src)], "vars_scope.lt");
    let module = find(&files, "gen/vars_scope.py");
    assert!(module.contains("builtins.str(x)"), "{module}");
    assert!(!module.contains("if x_2"), "{module}");
}

#[test]
fn keyword_and_trailing_underscore_members_are_distinct() {
    let src = r#"names_py :: package {
  export S :: struct {
    class: I64
    class_: I64
  }
  export api f :: (class: I64, class_: I64) -> I64 { class }
  export make :: () -> S { S(class: 1, class_: 2) }
}"#;
    let files = emit(&[("names_py.lt", src)], "names_py.lt");
    let module = find(&files, "gen/names_py.py");
    assert!(
        module.contains("def f(class_: int, class__: int)"),
        "{module}"
    );
    assert!(module.contains("class_: int"), "{module}");
    assert!(module.contains("class__: int"), "{module}");
    assert!(module.contains("class_="), "{module}");
    assert!(module.contains("class__="), "{module}");
}

#[test]
fn conditional_assignment_in_lambda_gets_nonlocal() {
    let src = r#"nonlocal_py :: package {
  export f :: (flag: Bool) -> I64 {
    n := 0
    m := () => {
      if flag { n = 1 }
      n
    }
    m()
  }
}"#;
    let files = emit(&[("nonlocal_py.lt", src)], "nonlocal_py.lt");
    let module = find(&files, "gen/nonlocal_py.py");
    assert!(module.contains("nonlocal captured_value"), "{module}");
}

#[test]
fn generic_return_metadata_attaches_concrete_descriptors() {
    let src = r#"metadata_py :: package {
  export Wrap<T> :: struct { value: T }
  export mk<T> :: (x: T) -> Wrap<T> { Wrap(value: x) }
  export show :: (d: Decimal<2, I64>) -> Utf8 {
    w :: mk(d)
    `${w}`
  }
}"#;
    let files = emit(&[("metadata_py.lt", src)], "metadata_py.lt");
    let module = find(&files, "gen/metadata_py.py");
    assert!(
        module.lines().any(|line| line.contains("with_type")
            && line.contains("with_desc")
            && line.contains("decimal_fixed")),
        "{module}"
    );
}

#[test]
fn pair_builtins_attach_pair_descriptors() {
    let src = r#"pair_meta :: package {
  list { List } :: import "std"
  export f :: (d: Decimal<2, I64>) -> U64 {
    [d].enumerate().len()
  }
}"#;
    let files = emit(&[("pair_meta.lt", src)], "pair_meta.lt");
    let module = find(&files, "gen/pair_meta.py");
    let line = module
        .lines()
        .find(|line| line.contains("list_enumerate"))
        .expect("list_enumerate call");
    assert!(line.contains("with_desc"), "{module}");
    assert!(line.contains("decimal_fixed"), "{module}");
}

#[test]
fn runtime_and_module_import_aliases_are_not_shadowed() {
    let src = r#"aliases_py :: package {
  export api _lt :: (x: I64) -> I64 { x }
  export f :: () -> I64 {
    _lt: I64 :: 1
    _lt
  }
  export g :: () -> I64 {
    m1: I64 :: 2
    m1
  }
}"#;
    let files = emit(&[("aliases_py.lt", src)], "aliases_py.lt");
    let module = find(&files, "gen/aliases_py.py");
    assert!(!module.contains("def _lt("), "{module}");
    assert!(module.contains("def _lt_2("), "{module}");
    assert!(!module.contains("\n    _lt: int = 1"), "{module}");
    assert!(!module.contains("\n    m1: int = 2"), "{module}");
}

#[test]
fn generated_builtins_are_qualified_when_names_shadow_them() {
    let src = r#"builtins_py :: package {
  export api f :: (str: I64, len: I64) -> Utf8 { `${str}` }
  export api g :: (xs: U8[2]) -> U8[2] { xs }
}"#;
    let files = emit(&[("builtins_py.lt", src)], "builtins_py.lt");
    let module = find(&files, "gen/builtins_py.py");
    assert!(module.contains("import builtins"), "{module}");
    assert!(module.contains("builtins.str(str)"), "{module}");
    assert!(module.contains("builtins.range"), "{module}");
    assert!(module.contains("builtins.len"), "{module}");
}

#[test]
fn usage_imports_typing_names_for_generic_lambdas() {
    let src = r#"usage_py :: package {
  expect, list { List } :: import "std"
  export Wrap<T> :: struct { value: T }
  t :: test {
    xs: List<I64> :: [1, 2]
    expect.eq(xs.len(), 2)
  }
}"#;
    let ir = lower(&[("usage_py.lt", src)], "usage_py.lt");
    let usage = emit_usage(&ir)
        .into_iter()
        .find(|file| file.path == Path::new("usage/usage_py.py"))
        .expect("usage file");
    assert!(
        usage.contents.contains("from typing import Any, Callable"),
        "{}",
        usage.contents
    );
}

#[test]
fn usage_uses_module_aliases_for_prelude_values() {
    let src = r#"usage_prelude :: package {
  expect, list { List } :: import "std"
  t :: test {
    xs: List<I64> :: [1, 2]
    expect.eq(xs.enumerate().len(), 2)
  }
}"#;
    let ir = lower(&[("usage_prelude.lt", src)], "usage_prelude.lt");
    let usage = emit_usage(&ir)
        .into_iter()
        .find(|file| file.path == Path::new("usage/usage_prelude.py"))
        .expect("usage file");
    assert!(!usage.contents.contains("m3."), "{}", usage.contents);
    assert!(usage.contents.contains("Pair("), "{}", usage.contents);
}

#[test]
fn contract_module_does_not_collide_with_root_package_named_contract() {
    let src = r#"contract :: package {
  expect :: import "std"
  export answer :: () -> I64 { 42 }
  t :: test { expect.eq(answer(), 42) }
}"#;
    let ir = lower(&[("contract.lt", src)], "contract.lt");
    let files = emit_package(&ir);
    let contract_helper = find(&files, "lt_runtime/contract.py");
    assert!(contract_helper.contains("with_desc"), "{contract_helper}");
    let user_module = find(&files, "gen/contract.py");
    assert!(
        user_module.contains("def _lt_contract_answer("),
        "{user_module}"
    );
}

#[test]
fn utf8_trim_indent_matches_mixed_indentation_runtime() {
    let runtime = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtimes");
    let script = format!(
        "import sys; sys.path.insert(0, {runtime:?}); from py import utf8; print(repr(utf8.utf8_trim_indent('\\ta\\n    b')))"
    );
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .expect("python3");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "'a\\n   b'");
}

#[test]
fn api_symbols_colliding_with_import_aliases_do_not_overwrite_each_other() {
    let src = r#"aliases_collide_py :: package {
  export api m1 :: () -> I64 { 1 }
  export api m1_2 :: () -> I64 { 2 }
  export api _lt :: () -> I64 { 3 }
  export api _lt_2 :: () -> I64 { 4 }
}"#;
    let files = emit(&[("aliases_collide_py.lt", src)], "aliases_collide_py.lt");
    let module = find(&files, "gen/aliases_collide_py.py");
    for name in ["m1_3", "m1_2", "_lt_3", "_lt_2"] {
        assert_eq!(
            module.matches(&format!("def {name}(")).count(),
            1,
            "missing distinct {name}: {module}"
        );
    }
}
