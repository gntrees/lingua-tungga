use std::path::{Path, PathBuf};
use std::process::Command;

use lt_emit_py::{emit_package, EmittedFile};
use lt_hir::{check_entries, MapLoader};
use lt_ir::lower_program;

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-py-reg-{tag}-{}-{}",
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

fn emit_source(source: &str, tag: &str) -> (PathBuf, Vec<EmittedFile>) {
    let dir = temp_dir(tag);
    let entry = format!("{tag}.lt");
    let mut loader = MapLoader::new();
    loader.add(&entry, source);
    let checked = check_entries(&[PathBuf::from(&entry)], &mut loader);
    assert!(checked.is_ok(), "{:#?}", checked.diagnostics);

    let root = Path::new(&entry)
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let names = checked
        .program
        .modules
        .iter()
        .map(|module| {
            let base = module.path.strip_prefix(&root).unwrap();
            match base.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                Some(dir) => format!(
                    "{}/{}",
                    dir.to_string_lossy().replace('\\', "/"),
                    module.name
                ),
                None => module.name.clone(),
            }
        })
        .collect();
    let (ir, diagnostics) = lower_program(&checked.program, &checked.types, names);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    let files = emit_package(&ir);
    for file in &files {
        let path = dir.join(&file.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, &file.contents).unwrap();
    }
    (dir, files)
}

fn run_python(dir: &Path, script: &str) {
    let path = dir.join("check.py");
    std::fs::write(&path, script).unwrap();
    let output = Command::new("python3")
        .arg("check.py")
        .current_dir(dir)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "python check failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn json_number_only_packages_select_option_and_import() {
    let source = r#"json_only :: package {
  json { JsonNumber } :: import "std"

  export Raw :: struct {
    raw: JsonNumber
  }

  export api echo :: (value: JsonNumber) -> JsonNumber { value }
}
"#;
    let (dir, files) = emit_source(source, "json_only");
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt_runtime/option.py")));
    assert!(files
        .iter()
        .any(|file| file.path == Path::new("lt_runtime/json_number.py")));
    run_python(
        &dir,
        "import gen.json_only\nimport lt_runtime as lt\nassert lt.json_number_valid('1.5')\n",
    );
}

#[test]
fn utf16_supports_all_ordering_comparisons() {
    let source = r#"text_order :: package {
  export api ordered :: (a: Utf16, b: Utf16) -> Bool {
    a < b && a <= b && b > a && b >= a && !(b < a) && !(a > b) && !(b <= a) && !(a >= b)
  }
}
"#;
    let (dir, _files) = emit_source(source, "text_order");
    run_python(
        &dir,
        r#"import gen.text_order as m
import lt_runtime as lt
a = lt.Utf16.from_str("a")
b = lt.Utf16.from_str("b")
assert m.ordered(a, b)
assert not m.ordered(b, a)
assert not m.ordered(a, a)
"#,
    );
}

#[test]
fn specialized_generic_to_string_override_matches_exact_instantiation() {
    let source = r#"special_override :: package {
  Wrap<T> :: struct {
    value: T
  }

  to_string :: (w: Wrap<I64>) -> Utf8 { "int-wrap" }

  export api wrap_specialized :: () -> Utf8 { `${Wrap(value: 7)}` }
  export api wrap_plain :: () -> Utf8 { `${Wrap(value: "s")}` }
}
"#;
    let (dir, _files) = emit_source(source, "special_override");
    run_python(
        &dir,
        r#"import gen.special_override as m
assert m.wrap_specialized() == "int-wrap", m.wrap_specialized()
assert m.wrap_plain() == "Wrap(value: s)", m.wrap_plain()
"#,
    );
}

#[test]
fn generic_to_string_override_applies_to_every_instantiation() {
    let source = r#"generic_override :: package {
  Boxed<T> :: struct {
    value: T
  }

  to_string<T> :: (b: Boxed<T>) -> Utf8 { "generic" }

  export api wrap_int :: () -> Utf8 { `${Boxed(value: 7)}` }
  export api wrap_str :: () -> Utf8 { `${Boxed(value: "s")}` }
}
"#;
    let (dir, _files) = emit_source(source, "generic_override");
    run_python(
        &dir,
        r#"import gen.generic_override as m
assert m.wrap_int() == "generic", m.wrap_int()
assert m.wrap_str() == "generic", m.wrap_str()
"#,
    );
}

#[test]
fn shadowed_match_and_lambda_bindings_restore_outer_types() {
    let source = r#"scope_vars :: package {
  export api E :: enum {
    A
    B
  }

  export api variant_shadow :: () -> Utf8 {
    x: I64 :: 7
    match Some(true) {
      Some(x) => `${x}`
      None => "none"
    }
  }

  export api arm_restore :: () -> Utf8 {
    x: Bool :: true
    n :: match Some(5) {
      Some(x) => `${x}`
      None => "none"
    }
    `${n}:${x}`
  }

  export api lambda_shadow :: () -> Utf8 {
    x: I64 :: 7
    y :: ((x: Bool) => `${x}`)(true)
    `${y}:${x}`
  }

  export api catchall_restore :: (e: E) -> Utf8 {
    x: Bool :: true
    y :: match e {
      E.A => "a"
      x => `${x}`
    }
    `${y}:${x}`
  }
}
"#;
    let (dir, _files) = emit_source(source, "scope_vars");
    run_python(
        &dir,
        r#"import gen.scope_vars as m
assert m.variant_shadow() == "true", m.variant_shadow()
assert m.arm_restore() == "5:true", m.arm_restore()
assert m.lambda_shadow() == "true:7", m.lambda_shadow()
assert m.catchall_restore(m.E.a) == "a:true", m.catchall_restore(m.E.a)
assert m.catchall_restore(m.E.b) == "E.B:true", m.catchall_restore(m.E.b)
"#,
    );
}

#[test]
fn handle_bearing_api_structs_copy_mutable_fields_at_the_boundary() {
    let source = r#"handle_copy :: package {
  list { List } :: import "std"

  export api Opaque :: handle

  export api Session :: struct {
    conn: Opaque
    flags: List<Bool>
  }

  export api echo :: (s: Session) -> Session { s }
}
"#;
    let (dir, _files) = emit_source(source, "handle_copy");
    run_python(
        &dir,
        r#"import gen.handle_copy as m
conn = object()
session = m.Session(conn=conn, flags=[True])
copied = m.echo(session)
assert copied is not session
assert copied.conn is conn
assert copied.flags == [True]
copied.flags.append(False)
assert session.flags == [True], session.flags
"#,
    );
}

#[test]
fn specialized_override_matches_after_generic_constructor_return() {
    let source = r#"generic_ctor_override :: package {
  Wrap<T> :: struct {
    value: T
  }

  to_string :: (w: Wrap<I64>) -> Utf8 { "int-wrap" }

  mk<T> :: (x: T) -> Wrap<T> { Wrap(value: x) }

  export api via_mk_int :: () -> Utf8 { `${mk(7)}` }
  export api via_mk_str :: () -> Utf8 { `${mk("s")}` }
}
"#;
    let (dir, _files) = emit_source(source, "generic_ctor_override");
    run_python(
        &dir,
        r#"import gen.generic_ctor_override as m
assert m.via_mk_int() == "int-wrap", m.via_mk_int()
assert m.via_mk_str() == "Wrap(value: s)", m.via_mk_str()
"#,
    );
}

#[test]
fn nested_generic_instantiations_copy_mutable_fields_at_the_boundary() {
    let source = r#"nested_copy :: package {
  list { List } :: import "std"

  export api Wrap<T> :: struct {
    inner: T
  }

  export api echo :: (w: Wrap<Wrap<List<Bool>>>) -> Wrap<Wrap<List<Bool>>> { w }
}
"#;
    let (dir, _files) = emit_source(source, "nested_copy");
    run_python(
        &dir,
        r#"import gen.nested_copy as m
value = m.Wrap(inner=m.Wrap(inner=[True]))
copied = m.echo(value)
assert copied is not value
assert copied.inner is not value.inner
assert copied.inner.inner == [True]
copied.inner.inner.append(False)
assert value.inner.inner == [True], value.inner.inner
"#,
    );
}

#[test]
fn nested_named_metadata_survives_generic_container_returns() {
    let source = r#"nested_meta :: package {
  list { List } :: import "std"

  Wrap<T> :: struct {
    value: T
  }

  to_string :: (w: Wrap<I64>) -> Utf8 { "int-wrap" }

  opt_mk<T> :: (x: T) -> Option<Wrap<T>> { Some(Wrap(value: x)) }
  list_mk<T> :: (x: T) -> List<Wrap<T>> { [Wrap(value: x)] }

  export api option_match :: () -> Utf8 {
    match opt_mk(7) {
      Some(w) => `${w}`
      None => "none"
    }
  }

  export api list_loop :: () -> Utf8 {
    found: Utf8 := "none"
    for w in list_mk(7) {
      found = `${w}`
    }
    found
  }
}
"#;
    let (dir, _files) = emit_source(source, "nested_meta");
    run_python(
        &dir,
        r#"import gen.nested_meta as m
assert m.option_match() == "int-wrap", m.option_match()
assert m.list_loop() == "int-wrap", m.list_loop()
"#,
    );
}

#[test]
fn named_metadata_survives_builtin_and_try_unwrapping() {
    let source = r#"payload_meta :: package {
  option :: import "std"

  Wrap<T> :: struct {
    value: T
  }

  to_string :: (w: Wrap<I64>) -> Utf8 { "int-wrap" }

  opt_mk<T> :: (x: T) -> Option<Wrap<T>> { Some(Wrap(value: x)) }

  export api unwrap_interpolate :: () -> Utf8 {
    `${option.unwrap_or(opt_mk(7), Wrap(value: 0))}`
  }

  export api try_interpolate :: () -> Option<Utf8> {
    Some(`${opt_mk(7)?}`)
  }
}
"#;
    let (dir, _files) = emit_source(source, "payload_meta");
    run_python(
        &dir,
        r#"import gen.payload_meta as m
assert m.unwrap_interpolate() == "int-wrap", m.unwrap_interpolate()
value = m.try_interpolate()
assert value.tag == "some" and value.values[0] == "int-wrap", value
"#,
    );
}
