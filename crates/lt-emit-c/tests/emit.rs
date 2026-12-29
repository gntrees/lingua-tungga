use std::path::{Path, PathBuf};

use lt_emit_c::{emit_package, EmittedFile};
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

fn find<'a>(files: &'a [EmittedFile], path: &str) -> &'a str {
    files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("missing emitted file `{path}`"))
        .contents
        .as_str()
}

#[test]
fn upper_snake_bindings_keep_uppercase_and_prefixes() {
    let src = r#"
money :: package {
  export MAX_AMOUNT: I64 :: 1_000_000
  LIMIT: I64 :: 42

  export read :: () -> I64 {
    if MAX_AMOUNT == LIMIT { MAX_AMOUNT } else { LIMIT }
  }
}
"#;
    let files = emit(&[("money.lt", src)], "money.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(
        generated.contains("int64_t Lt_money_MAX_AMOUNT(void)"),
        "{generated}"
    );
    assert!(
        generated.contains("int64_t Lt_money_LIMIT(void)"),
        "{generated}"
    );
    assert!(
        generated.contains("if (lt_fixed_i64_eq(Lt_money_MAX_AMOUNT(), Lt_money_LIMIT()))"),
        "{generated}"
    );
    assert!(!generated.contains("bind_MAX_AMOUNT"), "{generated}");
    assert!(!generated.contains("max_amount"), "{generated}");

    let qualified = r#"
app :: package {
  money :: import

  export total :: () -> I64 {
    money.MAX_AMOUNT
  }
}
"#;
    let files = emit(&[("money.lt", src), ("app.lt", qualified)], "app.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(
        generated.contains("return Lt_money_MAX_AMOUNT();"),
        "{generated}"
    );
}

#[test]
fn freed_keywords_are_escaped_as_fields_and_locals() {
    let src = r#"
keywords :: package {
  S :: struct {
    static: I64
    self: I64
  }

  static :: (x: I64) -> I64 { x }

  export run :: (static: I64, self: I64) -> I64 {
    local_static :: if static == self { static } else { self }
    if S(static: local_static, self: self).static == local_static {
      S(static: local_static, self: self).static
    } else {
      local_static
    }
  }
}
"#;
    let files = emit(&[("keywords.lt", src)], "keywords.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("static_;"), "{generated}");
    assert!(generated.contains("int64_t l_static_"), "{generated}");
    assert!(generated.contains("Lt_keywords_static_("), "{generated}");
    assert!(generated.contains(".static_ ="), "{generated}");
    assert!(generated.contains(".self ="), "{generated}");
}

#[test]
fn unguarded_simple_option_match_uses_compact_branch_chain() {
    let src = r#"
compact_option :: package {
  export unwrap_or_zero :: (v: Option<I64>) -> I64 {
    match v {
      Some(n) => n
      None => 0
    }
  }
}
"#;
    let files = emit(&[("compact_option.lt", src)], "compact_option.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(
        generated.contains("if (match_value.tag == 1) {"),
        "{generated}"
    );
    assert!(generated.contains("} else {"), "{generated}");
    assert!(
        generated.contains("int64_t l_n = match_value.value;"),
        "{generated}"
    );
    assert!(generated.contains("result = l_n;"), "{generated}");
    assert!(!generated.contains("bool matched"), "{generated}");
    assert!(!generated.contains("matched = true"), "{generated}");
}

#[test]
fn unguarded_simple_result_match_uses_compact_branch_chain() {
    let src = r#"
compact_result :: package {
  export ok_or_zero :: (v: Result<I64, Utf8>) -> I64 {
    match v {
      Ok(n) => n
      Err(_) => 0
    }
  }
}
"#;
    let files = emit(&[("compact_result.lt", src)], "compact_result.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(
        generated.contains("if (match_value.tag == 0) {"),
        "{generated}"
    );
    assert!(generated.contains("} else {"), "{generated}");
    assert!(
        generated.contains("int64_t l_n = match_value.ok;"),
        "{generated}"
    );
    assert!(generated.contains("result = l_n;"), "{generated}");
    assert!(!generated.contains("bool matched"), "{generated}");
    assert!(!generated.contains("matched = true"), "{generated}");
}

#[test]
fn guarded_match_keeps_matched_flag_path() {
    let src = r#"
guarded_match :: package {
  export positive_or_zero :: (v: Option<I64>) -> I64 {
    match v {
      Some(n) if n > 0 => n
      Some(_) => 0
      None => 0
    }
  }
}
"#;
    let files = emit(&[("guarded_match.lt", src)], "guarded_match.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("bool matched = false;"), "{generated}");
    assert!(
        generated.contains("if (!matched && (match_value.tag == 1))"),
        "{generated}"
    );
    assert!(generated.contains("matched = true;"), "{generated}");
}

#[test]
fn a_direct_match_arm_is_block_scoped_for_shadowing() {
    let src = r#"
shadow_match :: package {
  export shadow :: (c: Option<I64>) -> Option<I64> {
    other: Option<I64> := Some(1)
    match c {
      other => other
    }
  }
}
"#;
    let files = emit(&[("shadow_match.lt", src)], "shadow_match.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("l_other ="), "{generated}");
    assert!(
        generated.contains("Lt_o_i64 match_value = l_c;"),
        "{generated}"
    );
    assert!(
        generated.contains("{\n    Lt_o_i64 l_other = match_value;"),
        "{generated}"
    );
}

#[test]
fn nested_patterns_keep_the_matched_flag() {
    let src = r#"
nested :: package {
  export unwrap :: (x: Option<Option<I64>>) -> I64 {
    match x {
      Some(Some(n)) => n
      Some(None) => 1
      None => -1
    }
  }
}
"#;
    let files = emit(&[("nested.lt", src)], "nested.lt");
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("bool matched = false;"), "{generated}");
    assert!(generated.contains("if (!matched &&"), "{generated}");
}

#[test]
fn an_irrefutable_arm_drops_later_arms() {
    let src = r#"
catch_all :: package {
  export Color :: enum {
    Red
    Green
    Blue
  }

  export pick :: (c: Color) -> I64 {
    match c {
      Color.Red => 1
      other => 2
      Color.Blue => 3
    }
  }
}
"#;
    let files = emit(&[("catch_all.lt", src)], "catch_all.lt");
    let generated = find(&files, "lt_gen.c");
    assert_eq!(
        generated.matches("match_value.tag ==").count(),
        1,
        "{generated}"
    );
    assert!(!generated.contains("result = ((int64_t)3)"), "{generated}");
}

const NATIVE_FS: &str = r#"
fs :: native {
  export File :: struct {
    fd: I64
  }

  export MAX_PATH: I64

  export read :: (file: File, path: Utf8) -> Utf8
  export close :: (file: File)
}
"#;

#[test]
fn native_package_declares_impl_prototypes_and_calls_them() {
    let files = emit(&[("fs.lt", NATIVE_FS)], "fs.lt");
    let api = find(&files, "lt_api.h");
    assert!(
        api.contains("extern lt_utf8 __lt_native_fs_read(Lt_fs_File l_file, lt_utf8 l_path);"),
        "{api}"
    );
    assert!(
        api.contains("extern void __lt_native_fs_close(Lt_fs_File l_file);"),
        "{api}"
    );
    assert!(
        api.contains("extern int64_t __lt_native_get_fs_MAX_PATH(void);"),
        "{api}"
    );
    let generated = find(&files, "lt_gen.c");
    assert!(
        generated.contains("return __lt_native_fs_read(l_file, l_path);"),
        "{generated}"
    );
    assert!(
        generated.contains("__lt_native_fs_close(l_file);"),
        "{generated}"
    );
    assert!(
        generated.contains("return __lt_native_get_fs_MAX_PATH();"),
        "{generated}"
    );
}

#[test]
fn native_contract_type_uses_the_wrapper_type_mapping() {
    let mut loader = MapLoader::new();
    loader.add("fs.lt", NATIVE_FS);
    let checked = check_entries(&[PathBuf::from("fs.lt")], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    let module = ir.modules.iter().find(|m| m.name == "fs").unwrap();
    let file_ty = lt_hir::Ty::Named(
        lt_hir::TypeName {
            module: module.id,
            name: "File".to_string(),
        },
        Vec::new(),
    );
    assert_eq!(
        lt_emit_c::native_contract_type(&ir, module, &file_ty),
        "Lt_fs_File"
    );
    assert_eq!(
        lt_emit_c::native_contract_type(&ir, module, &lt_hir::Ty::Text(lt_hir::TextType::Utf8)),
        "lt_utf8"
    );
}

const RUNTIME_CHECKS: &str = r#"
check_demo :: package {

export Month :: refine U8 where self >= 1 && self <= 12

export api Range :: struct {
  lo: I64
  hi: I64
} invariant lo <= hi

export api Small :: struct {
  n: U8
} invariant self.n > 0 && n < 10

export api Signed :: struct {
  n: I64
} invariant n >= 0

export api Color :: enum {
  Red
  Green
} invariant self == Color.Red || self == Color.Green

export Fallback :: refine U8 where if self > 0 { self <= 12 } else { false }

}
"#;

#[test]
fn emits_runtime_check_constructors_for_refines_and_invariants() {
    let files = emit(&[("check_demo.lt", RUNTIME_CHECKS)], "check_demo.lt");
    let header = find(&files, "lt_api.h");
    let generated = find(&files, "lt_gen.c");
    assert!(
        header.contains("Lt_o_u8 Lt_check_demo_check_month(uint8_t l_n);"),
        "{header}"
    );
    assert!(
        generated.contains("Lt_o_u8 Lt_check_demo_check_month(uint8_t l_n) {"),
        "{generated}"
    );
    assert!(
        generated.contains(
            "if (((lt_fixed_u8_cmp(l_n, ((uint8_t)UINT64_C(1))) >= 0) && (lt_fixed_u8_cmp(l_n, ((uint8_t)UINT64_C(12))) <= 0))) {"
        ),
        "{generated}"
    );
    assert!(
        generated.contains("return (Lt_o_u8){ .tag = 1, .value = l_n };"),
        "{generated}"
    );
    assert!(
        header.contains(
            "Lt_o_n_check_demo_Range check_demo_check_range(int64_t l_lo, int64_t l_hi);"
        ),
        "{header}"
    );
    assert!(
        generated.contains(
            "check_demo_Range l_self_value = (check_demo_Range){ .lo = l_lo, .hi = l_hi };"
        ),
        "{generated}"
    );
    assert!(
        generated.contains("if ((lt_fixed_i64_cmp(l_lo, l_hi) <= 0)) {"),
        "{generated}"
    );
    assert!(
        generated.contains("if ((lt_fixed_i64_cmp(l_n, ((int64_t)0)) >= 0)) {"),
        "{generated}"
    );
    assert!(
        generated.contains("check_demo_check_color(check_demo_Color l_value)"),
        "{generated}"
    );
    assert!(
        generated.contains("(check_demo_Color){ .tag = 0 }"),
        "{generated}"
    );
    assert!(
        generated.contains("Lt_check_demo_check_fallback"),
        "{generated}"
    );
    assert!(
        generated.contains("/* Unsupported refine predicate for `Fallback`"),
        "{generated}"
    );
    let fallback = generated
        .split("Lt_check_demo_check_fallback")
        .nth(1)
        .expect("fallback check");
    let fallback = fallback.split("\n}\n").next().expect("fallback body");
    assert!(fallback.contains(".tag = 0"), "{fallback}");
    assert!(!fallback.contains(".tag = 1"), "{fallback}");
}
