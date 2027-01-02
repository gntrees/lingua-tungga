use std::path::{Path, PathBuf};

use lt_emit_rs::{emit_package, emit_usage, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::lower_program;

fn emit(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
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
    emit_package(&ir)
}

fn usage_files(files: &[(&str, &str)], entry: &str) -> Vec<EmittedFile> {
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
    emit_usage(&ir)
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
fn upper_snake_bindings_keep_uppercase() {
    let src = r#"
money :: package {
  MAX_AMOUNT: I64 :: 1_000_000
  LIMIT: I64 :: 42

  read :: () -> I64 {
    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }
  }

  expose { MAX_AMOUNT, read }
}
"#;
    let files = emit(&[("money.lt", src)], "money.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("pub fn bind_MAX_AMOUNT() -> i64"),
        "{generated}"
    );
    assert!(
        generated.contains("pub fn bind_LIMIT() -> i64"),
        "{generated}"
    );
    assert!(
        generated.contains("if (bind_MAX_AMOUNT() == bind_LIMIT())"),
        "{generated}"
    );
    assert!(!generated.contains("max_amount"), "{generated}");
}

#[test]
fn freed_keywords_use_raw_identifiers_and_escape_self() {
    let src = r#"
keywords :: package {
  S :: struct {
    let: I64
    self: I64
    static: I64
  }

  fn :: (mut: I64) -> I64 { mut }

  run :: (let: I64, self: I64) -> I64 {
    let :: if let == self { let } else { self }
    S(let: let, self: self, static: let).let
  }

  expose { run }
}
"#;
    let files = emit(&[("keywords.lt", src)], "keywords.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("pub r#let: i64,"), "{generated}");
    assert!(generated.contains("pub self_: i64,"), "{generated}");
    assert!(generated.contains("pub r#static: i64,"), "{generated}");
    assert!(
        generated.contains("pub fn r#fn(r#mut: i64) -> i64"),
        "{generated}"
    );
    assert!(
        generated.contains("pub fn run(r#let: i64, self_: i64) -> i64"),
        "{generated}"
    );
    assert!(generated.contains("let r#let: i64 ="), "{generated}");
    assert!(!generated.contains("r#self"), "{generated}");
}

#[test]
fn specialized_generic_display_override_is_rejected_by_rust_emission() {
    let src = r#"
p :: package {
  E<T> :: enum {
    One(T)
    Empty
  }

  to_string :: (e: E<I64>) -> Utf8 { "one" }

  label :: (e: E<I64>) -> Utf8 { `${e}` }

  expose { label, to_string }
}
"#;
    let files = emit(&[("p.lt", src)], "p.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("compile_error!(\"specialized generic to_string overrides are not supported for the Rust target\")"),
        "{generated}"
    );
}

#[test]
fn generic_display_override_gets_clone_and_body_bounds() {
    let src = r#"
generic_override :: package {
  Boxed<T> :: struct { value: T }

  to_string<T> :: (b: Boxed<T>) -> Utf8 { `v=${b.value}` }

  label :: (b: Boxed<I64>) -> Utf8 { `${b}` }

  expose { label }
}
"#;
    let files = emit(&[("generic_override.lt", src)], "generic_override.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains(
            "impl<T: crate::lt::LtDisp + std::clone::Clone> crate::lt::LtDisp for Boxed<T>"
        ),
        "{generated}"
    );
    assert!(
        generated
            .contains("pub fn to_string<T: crate::lt::LtDisp + std::clone::Clone>(b: Boxed<T>)"),
        "{generated}"
    );
}

#[test]
fn generic_display_override_on_non_generic_type_is_rejected() {
    let src = r#"
p :: package {
  Point :: struct { x: I64 }

  to_string<T> :: (p: Point) -> Utf8 { "point" }

  expose { to_string }
}
"#;
    let mut loader = MapLoader::new();
    loader.add("p.lt", src);
    let checked = check_entries(&[PathBuf::from("p.lt")], &mut loader);
    assert!(
        !checked.is_ok(),
        "generic display override on a non-generic type must be rejected"
    );
    let text = format!("{:#?}", checked.diagnostics);
    assert!(
        text.contains("non-generic type `Point` must not declare type parameters"),
        "{text}"
    );
}

#[test]
fn recursive_generic_enum_with_changing_args_terminates_emission() {
    let src = r#"
p :: package {
  list { List } :: use "std"

  K<T> :: enum {
    Marker(List<U8>)
    Raw(T)
    Next(K<List<T>>)
  }

  show_k :: (k: K<I64>) -> Utf8 { `${k}` }

  expose { show_k }
}
"#;
    let files = emit(&[("p.lt", src)], "p.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("pub enum K<T>"), "{generated}");
}

#[test]
fn generated_helpers_do_not_shadow_module_functions() {
    let src = r#"
list_collision :: package {
  list { List } :: use "std"

  list_value :: () -> U64 { 7 }
  append_seven :: (xs: List<I64>) -> List<I64> {
    xs.push(7)
  }

  read_value :: () -> U64 {
    list_value()
  }

  expose { append_seven, read_value }
}
"#;
    let files = emit(&[("list_collision.lt", src)], "list_collision.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("pub fn list_value() -> u64"),
        "{generated}"
    );
    assert!(generated.contains("let mut list_value_2"), "{generated}");
    assert!(generated.contains("list_value()"), "{generated}");
}

#[test]
fn list_slice_uses_hygienic_len_local() {
    let src = r#"
slice_hygiene :: package {
  list { List } :: use "std"

  tail_from_one :: (xs: List<I64>) -> List<I64> {
    len: U64 :: 1
    xs.slice(len, 2)
  }

  expose { tail_from_one }
}
"#;
    let files = emit(&[("slice_hygiene.lt", src)], "slice_hygiene.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(generated.contains("let len: u64 = 1u64;"), "{generated}");
    assert!(
        generated.contains("let len_2 = items.len() as u64;"),
        "{generated}"
    );
    assert!(
        generated.contains("(len).min(len_2)"),
        "slice must use the user `len` argument without shadowing it: {generated}"
    );
}

#[test]
fn a_source_local_named_captured_value_is_not_wrapped() {
    let src = r#"
captured_local :: package {
  run :: () -> I64 {
    inner :: () => {
      captured_value: I64 := 1
      captured_value = 2
      captured_value
    }
    inner()
  }

  expose { run }
}
"#;
    let files = emit(&[("captured_local.lt", src)], "captured_local.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("let mut captured_value: i64 = 1i64;"),
        "{generated}"
    );
    assert!(!generated.contains("Rc<RefCell<i64>>"), "{generated}");
}

#[test]
fn usage_matches_are_compact() {
    let src = r#"
compact :: package {
  expect :: use "std"

  pick :: api (o: Option<I64>) -> Result<I64, NumError> {
    Ok(match o {
      Some(value) => value
      None => 0
    })
  }

  checks :: test {
    expect.eq(pick(Some(3)), 3)
  }

  expose { pick }
}
"#;
    let files = usage_files(&[("compact.lt", src)], "compact.lt");
    let usage = find(&files, "examples/compact.rs");
    assert!(!usage.contains("let _ = match"), "{usage}");
    assert!(
        usage.contains("Ok(ok_value) => println!(\"{}\", ok_value.to_string()),"),
        "{usage}"
    );
    assert!(
        usage.contains("Err(err_value) => println!(\"{}\", false.to_string()),"),
        "{usage}"
    );
}

const NATIVE_FS: &str = r#"
fs :: native {
  File :: struct {
    fd: I64
  }

  MAX_PATH: I64

  read :: (file: File, path: Utf8) -> Utf8
  close :: (file: File)

  expose { File, MAX_PATH, close, read }
}
"#;

fn lower_native(files: &[(&str, &str)], entry: &str) -> lt_ir::IrProgram {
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

#[test]
fn native_package_calls_impl_symbols_and_includes_optional_entry() {
    let mut ir = lower_native(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let skeleton = emit_package(&ir);
    let generated = find(&skeleton, "src/lib.rs");
    assert!(generated.contains("pub mod fs {"), "{generated}");
    assert!(!generated.contains("include!("), "{generated}");
    assert!(
        generated.contains("__lt_native_fs_read(file.clone(), path.clone())"),
        "{generated}"
    );
    assert!(
        generated.contains("__lt_native_fs_close(file.clone())"),
        "{generated}"
    );
    assert!(
        generated.contains("__lt_native_get_fs_MAX_PATH()"),
        "{generated}"
    );

    let module = ir.modules.iter_mut().find(|m| m.name == "fs").unwrap();
    module.native_impl_entry = Some("src/native/fs_impl.rs".to_string());
    let files = emit_package(&ir);
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("    include!(\"native/fs_impl.rs\");"),
        "{generated}"
    );
}

#[test]
fn native_contract_type_uses_the_wrapper_type_mapping() {
    let ir = lower_native(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let module = ir.modules.iter().find(|m| m.name == "fs").unwrap();
    let file_ty = lt_hir::Ty::Named(
        lt_hir::TypeName {
            module: module.id,
            name: "File".to_string(),
        },
        Vec::new(),
    );
    assert_eq!(
        lt_emit_rs::native_contract_type(&ir, module, &file_ty),
        "File"
    );
    assert_eq!(
        lt_emit_rs::native_contract_type(&ir, module, &lt_hir::Ty::Text(lt_hir::TextType::Utf8)),
        "crate::lt::Utf8"
    );
}

const RUNTIME_CHECKS: &str = r#"
check_demo :: package {

Month :: refine U8 where self >= 1 && self <= 12

Range :: api struct {
  lo: I64
  hi: I64
} invariant lo <= hi

Small :: api struct {
  n: U8
} invariant self.n > 0 && n < 10

Signed :: api struct {
  n: I64
} invariant n >= 0

Color :: api enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green

Fallback :: refine U8 where if self > 0 { self <= 12 } else { false }

expose { Color, Month, Range, Signed, Small }

}
"#;

#[test]
fn emits_runtime_check_constructors_for_refines_and_invariants() {
    let files = emit(&[("check_demo.lt", RUNTIME_CHECKS)], "check_demo.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated.contains("pub fn check_month(n: u8) -> Option<u8> {"),
        "{generated}"
    );
    assert!(
        generated.contains("if ((n >= 1u8) && (n <= 12u8)) {"),
        "{generated}"
    );
    assert!(generated.contains("Some(n)"), "{generated}");
    assert!(
        generated.contains("pub fn check_range(lo: i64, hi: i64) -> Option<Range> {"),
        "{generated}"
    );
    assert!(
        generated.contains("let self_value = Range { lo: lo, hi: hi };"),
        "{generated}"
    );
    assert!(
        generated.contains("if (self_value.lo <= self_value.hi) {"),
        "{generated}"
    );
    assert!(
        generated.contains("pub fn check_small(n: u8) -> Option<Small> {"),
        "{generated}"
    );
    assert!(
        generated.contains("if ((self_value.n > 0u8) && (self_value.n < 10u8)) {"),
        "{generated}"
    );
    assert!(
        generated.contains("pub fn check_signed(n: i64) -> Option<Signed> {"),
        "{generated}"
    );
    assert!(
        generated.contains("if (self_value.n >= 0i64) {"),
        "{generated}"
    );
    assert!(
        generated.contains("pub fn check_color(value: Color) -> Option<Color> {"),
        "{generated}"
    );
    assert!(
        generated.contains("if ((value == Color::Red) || (value == Color::Green)) {"),
        "{generated}"
    );
    assert!(
        generated.contains("pub fn check_fallback(n: u8) -> Option<u8> {"),
        "{generated}"
    );
    assert!(
        generated.contains("// Unsupported refine predicate for `Fallback`"),
        "{generated}"
    );
    let fallback = generated
        .split("pub fn check_fallback")
        .nth(1)
        .expect("fallback check");
    let fallback = fallback.split("\n    }\n").next().expect("fallback body");
    assert!(fallback.contains("None"), "{fallback}");
    assert!(!fallback.contains("Some("), "{fallback}");
}

#[test]
fn nested_literal_patterns_emit_recursive_guards() {
    let src = r#"
nested_literals :: package {
  Bundle :: struct {
    text: Utf8
    data: Bytes
  }

  pick_text :: (o: Option<Utf8>) -> I64 {
    match o {
      Some("a") => 1
      _ => 0
    }
  }

  pick_bundle :: (b: Bundle) -> I64 {
    match b {
      Bundle { text: "a", data: b"\x00" } => 1
      _ => 0
    }
  }

  expose { Bundle, pick_bundle, pick_text }
}
"#;
    let files = emit(&[("nested_literals.lt", src)], "nested_literals.lt");
    let generated = find(&files, "src/lib.rs");
    assert!(
        generated
            .contains("Some(lit) if (lit == crate::lt::Utf8(std::string::String::from(\"a\")))"),
        "{generated}"
    );
    assert!(
        generated.contains(
            "Bundle { text: lit, data: lit_2 } if (lit == crate::lt::Utf8(std::string::String::from(\"a\"))) && (lit_2 == crate::lt::Bytes(std::vec![0x00u8]))"
        ),
        "nested struct guards missing: {generated}"
    );
    assert!(!generated.contains("Some(_) =>"), "{generated}");
}
