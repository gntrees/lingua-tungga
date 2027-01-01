use std::path::{Path, PathBuf};
use std::process::Command;

use lt_emit_c::{emit_package, emit_package_with_tests, emit_usage_without_tests, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::lower_program;

fn lower(files: &[(&str, &str)], entry: &str) -> lt_ir::IrProgram {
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

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-emit-c-audit-{tag}-{}-{}",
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

fn write_files(dir: &Path, files: &[EmittedFile]) {
    for file in files {
        let path = dir.join(&file.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, &file.contents).unwrap();
    }
}

fn c_sources(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("c") {
                out.push(path);
            }
        }
    }
    walk(dir, &mut out);
    out.sort();
    out
}

fn compile_and_run(tag: &str, files: &[EmittedFile], main_file: Option<&str>) {
    let dir = temp_dir(tag);
    write_files(&dir, files);
    let mut sources = c_sources(&dir);
    if let Some(main) = main_file {
        let main_path = dir.join(main);
        sources.retain(|path| path != &main_path);
    }
    let binary = dir.join("runner");
    let mut command = Command::new("cc");
    command.args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"]);
    command.arg(&dir);
    for source in &sources {
        command.arg(source);
    }
    if let Some(main) = main_file {
        command.arg(dir.join(main));
    }
    command.args(["-lm", "-o"]);
    command.arg(&binary);
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "cc failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let run = Command::new(&binary).output().unwrap();
    assert!(
        run.status.success(),
        "runner failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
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
fn nested_shadowing_restores_outer_types_and_loop_bindings() {
    let source = r#"shadow_c :: package {
  expect :: use "std"
  sign_after :: api (flag: Bool, x: I8) -> Bool {
    if flag { x: U8 :: 1
      if x > 0 { } }
    x < 0
  }
  loop_shadow :: api () -> I64 {
    x: I64 :: 1
    for x in [2, 3] { }
    x
  }
  t :: test {
    expect.eq(sign_after(true, -1), true)
    expect.eq(sign_after(false, -1), true)
    expect.eq(loop_shadow(), 1)
  }

  expose { loop_shadow, sign_after }
}"#;
    let ir = lower(&[("shadow_c.lt", source)], "shadow_c.lt");
    let files = emit_package_with_tests(&ir);
    compile_and_run("shadow", &files, None);
}

#[test]
fn predicate_arithmetic_is_checked_at_fixed_width() {
    let source = r#"pred_c :: package {
  Small :: refine U8 where self + 200 <= 255

  expose { Small }
}"#;
    let ir = lower(&[("pred_c.lt", source)], "pred_c.lt");
    let files = emit_package(&ir);
    let header = find(&files, "lt_api.h");
    let symbol = header
        .lines()
        .find(|line| line.contains("Lt_o_u8") && line.contains("(uint8_t l_n)"))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|item| item.split('(').next())
        .unwrap_or_else(|| panic!("missing check_small in {header}"))
        .to_string();
    let consumer = format!(
        "#include \"lt_api.h\"\n#include <assert.h>\nint main(void) {{\n  assert({symbol}(1).tag == 1);\n  assert({symbol}(55).tag == 1);\n  assert({symbol}(56).tag == 0);\n  assert({symbol}(200).tag == 0);\n  return 0;\n}}\n"
    );
    let mut files = files;
    files.push(EmittedFile {
        path: PathBuf::from("consumer.c"),
        contents: consumer,
    });
    compile_and_run("predicate", &files, None);
}

#[test]
fn predicate_negative_minimum_literals_render_without_overflow() {
    let source = r#"pred_min_c :: package {
  I8Min :: refine I8 where self >= -0x80
  I64Min :: refine I64 where self >= -9223372036854775808

  expose { I8Min, I64Min }
}"#;
    let ir = lower(&[("pred_min_c.lt", source)], "pred_min_c.lt");
    let files = emit_package(&ir);
    let header = find(&files, "lt_api.h");
    let symbol_for = |signature: &str| {
        header
            .lines()
            .find(|line| line.contains(signature))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|item| item.split('(').next())
            .unwrap_or_else(|| panic!("missing `{signature}` in {header}"))
            .to_string()
    };
    let i8_check = symbol_for("(int8_t l_n)");
    let i64_check = symbol_for("(int64_t l_n)");
    let consumer = format!(
        "#include \"lt_api.h\"\n#include <assert.h>\nint main(void) {{\n  assert({i8_check}(-128).tag == 1);\n  assert({i8_check}(127).tag == 1);\n  assert({i64_check}(-9223372036854775807 - 1).tag == 1);\n  return 0;\n}}\n"
    );
    let mut files = files;
    files.push(EmittedFile {
        path: PathBuf::from("consumer.c"),
        contents: consumer,
    });
    compile_and_run("pred-neg-min", &files, None);
}

#[test]
fn unit_equality_and_assertions_compile() {
    let source = r#"unit_c :: package {
  expect :: use "std"
  side :: api () { }
  same :: api () -> Bool { side() == side() }
  different :: api () -> Bool { side() != side() }
  t :: test {
    expect.eq(side(), side())
    expect.true(same())
    expect.false(different())
  }

  expose { different, same, side }
}"#;
    let ir = lower(&[("unit_c.lt", source)], "unit_c.lt");
    let files = emit_package_with_tests(&ir);
    compile_and_run("unit-eq", &files, None);
}

#[test]
fn unit_function_references_use_void_adaptors() {
    let source = r#"unit_fn_ref_c :: package {
  expect :: use "std"
  ignore :: (x: I64) { }
  apply :: (f: (I64)) -> I64 {
    f(0)
    42
  }
  run :: test {
    expect.eq(apply(ignore), 42)
  }

  expose { apply }
}"#;
    let ir = lower(&[("unit_fn_ref_c.lt", source)], "unit_fn_ref_c.lt");
    let files = emit_package_with_tests(&ir);
    compile_and_run("unit-fn-ref", &files, None);
}

#[test]
fn keyword_escape_prefix_does_not_collide_with_user_identifiers() {
    let source = r#"keyword_prefix_c :: package {
  expect :: use "std"
  S :: struct {
    static: I64
    _lt_kw_static: I64
  }
  check :: api () -> Bool {
    s :: S(static: 1, _lt_kw_static: 2)
    s.static == 1 && s._lt_kw_static == 2
  }
  run :: test {
    expect.true(check())
  }

  expose { S, check }
}"#;
    let ir = lower(&[("keyword_prefix_c.lt", source)], "keyword_prefix_c.lt");
    let files = emit_package_with_tests(&ir);
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("_lt_kw__lt_kw_static"), "{generated}");
    compile_and_run("keyword-prefix", &files, None);
}

#[test]
fn unit_storage_positions_use_byte_placeholder() {
    let source = r#"unit_storage :: package {
  list { List }, expect :: use "std"
  helper :: api () { }
  id<T> :: (x: T) -> T { x }
  Wrap<T> :: struct { value: T }
  t :: test {
    id(helper())
    w :: Wrap(value: helper())
    xs :: [helper()]
    expect.eq(w.value, helper())
    expect.eq(xs.len(), 1)
  }

  expose { Wrap, helper, id }
}"#;
    let ir = lower(&[("unit_storage.lt", source)], "unit_storage.lt");
    let files = emit_package_with_tests(&ir);
    let generated = find(&files, "lt_gen.c");
    assert!(!generated.contains("void l_x"), "{generated}");
    assert!(!generated.contains("sizeof(void)"), "{generated}");
    compile_and_run("unit-storage", &files, None);
}

#[test]
fn map_contains_key_accepts_non_lvalue_receiver() {
    let source = r#"map_receiver :: package {
  map { Map } :: use "std"
  expect :: use "std"
  get_map :: () -> Map<Utf8, I64> { map.empty().insert("a", 1) }
  has_a :: api () -> Bool { get_map().contains_key("a") }
  t :: test {
    expect.eq(has_a(), true)
  }

  expose { get_map, has_a }
}"#;
    let ir = lower(&[("map_receiver.lt", source)], "map_receiver.lt");
    let files = emit_package_with_tests(&ir);
    compile_and_run("map-receiver", &files, None);
}

#[test]
fn package_and_item_components_join_injectively() {
    assert_ne!(
        lt_emit_c::function_base("foo", "bar_baz", false),
        lt_emit_c::function_base("foo_bar", "baz", false)
    );
    assert_ne!(
        lt_emit_c::named_base("foo", "bar_baz", true),
        lt_emit_c::named_base("foo_bar", "baz", true)
    );
    let first = r#"foo :: package {
  bar_baz :: (n: I64) -> I64 { n }

  expose { bar_baz }
}
"#;
    let second = r#"foo_bar :: package {
  baz :: (n: I64) -> I64 { n }

  expose { baz }
}
"#;
    let main = r#"main_collision :: package {
  foo { bar_baz as one } :: use
  foo_bar { baz as two } :: use
  both :: () -> Bool { one(1) == 1 || two(2) == 2 }

  expose { both }
}
"#;
    let ir = lower(
        &[("foo.lt", first), ("foo_bar.lt", second), ("main.lt", main)],
        "main.lt",
    );
    let files = emit_package(&ir);
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("Lt_foo_bar__baz("), "{generated}");
    assert!(generated.contains("Lt_foo__bar_baz("), "{generated}");
}

#[test]
fn usage_includes_captured_lambda_env_structs() {
    let source = r#"usage_lambda :: package {
  list { List }, expect :: use "std"
  base_value :: api () -> I64 { 1 }
  t :: test {
    base :: base_value()
    expect.true([1, 2].any((x) => x == base))
  }

  expose { base_value }
}"#;
    let ir = lower(&[("usage_lambda.lt", source)], "usage_lambda.lt");
    let files = emit_usage_without_tests(&ir);
    let usage = files
        .iter()
        .find(|file| file.path == Path::new("usage/usage_lambda.c"))
        .expect("usage file");
    assert!(
        usage.contents.contains("struct LtEnv_"),
        "{}",
        usage.contents
    );
    compile_and_run("usage-lambda", &files, None);
}

#[test]
fn keyword_escape_keeps_keyword_and_trailing_underscore_distinct() {
    let source = r#"keywords_c :: package {
  expect :: use "std"
  S :: struct {
    static: I64
    static_: I64
  }
  both :: api (static: I64, static_: I64) -> Bool {
    S(static: static, static_: static_).static == 1 && S(static: static, static_: static_).static_ == 2
  }
  t :: test {
    expect.true(both(1, 2))
  }

  expose { S, both }
}"#;
    let ir = lower(&[("keywords_c.lt", source)], "keywords_c.lt");
    let files = emit_package_with_tests(&ir);
    let generated = find(&files, "lt_gen.c");
    assert!(generated.contains("_lt_kw_static"), "{generated}");
    compile_and_run("keywords", &files, None);
}
