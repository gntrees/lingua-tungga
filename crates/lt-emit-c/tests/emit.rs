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
