use std::path::{Path, PathBuf};

use lt_emit_rs::{emit_package, EmittedFile};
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
fn upper_snake_bindings_keep_uppercase() {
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

  export run :: (let: I64, self: I64) -> I64 {
    let :: if let == self { let } else { self }
    S(let: let, self: self, static: let).let
  }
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
