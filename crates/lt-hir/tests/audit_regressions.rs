use std::path::{Path, PathBuf};

use lt_hir::{check_entries, normalize, MapLoader};

fn check(files: &[(&str, &str)], entry: &str) -> Vec<String> {
    let mut loader = MapLoader::new();
    for (path, source) in files {
        loader.add(path, source);
    }
    let output = check_entries(&[PathBuf::from(entry)], &mut loader);
    output
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.diagnostic.message.clone())
        .collect()
}

fn assert_ok(files: &[(&str, &str)], entry: &str) {
    let messages = check(files, entry);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:#?}");
}

fn assert_has(files: &[(&str, &str)], entry: &str, needle: &str) {
    let messages = check(files, entry);
    assert!(
        messages.iter().any(|message| message.contains(needle)),
        "expected diagnostic containing `{needle}`, got {messages:#?}"
    );
}

fn pkg(name: &str, body: &str) -> String {
    format!("{name} :: package {{\n{body}\n}}\n")
}

#[test]
fn normalize_preserves_leading_parent_components() {
    assert_eq!(normalize(PathBuf::from("../../a")), Path::new("../../a"));
    assert_eq!(normalize(PathBuf::from("../..")), Path::new("../.."));
}

#[test]
fn duplicate_generic_parameters_are_rejected() {
    let source = pkg(
        "dup",
        "Box<T, T> :: struct { v: T }\nf<T, T> :: (x: T) -> T { x }\n\nexpose { Box, f }",
    );
    assert_has(
        &[("dup.lt", source.as_str())],
        "dup.lt",
        "duplicate type parameter",
    );
}

#[test]
fn aliased_import_reference_points_at_source_name() {
    let dep = pkg("dep", "value :: () -> I64 { 1 }\n\nexpose { value }\n");
    let main =
        "main :: package {\n  dep { value as v } :: use\n  f :: () -> I64 { v() }\n\n  expose { f }\n}\n";
    let mut loader = MapLoader::new();
    loader.add("dep.lt", dep.as_str());
    loader.add("main.lt", main);
    let output = check_entries(&[PathBuf::from("main.lt")], &mut loader);
    assert!(output.is_ok(), "{:#?}", output.diagnostics);
    let main_module = output
        .program
        .modules
        .iter()
        .find(|module| module.name == "main")
        .expect("main module")
        .id;
    let offset = main.find("value as v").expect("import item");
    assert!(
        output.refs.at(main_module, offset).is_some(),
        "source name offset must resolve to the imported declaration"
    );
}

#[test]
fn destructuring_rejects_a_mismatched_written_struct_path() {
    let source = pkg(
        "destr",
        r#"Point :: struct { x: I64 }
Other :: struct { y: I64 }
f :: (p: Point) -> I64 {
  Other { x } :: p
  x
}

expose { Other, Point, f }
"#,
    );
    assert_has(
        &[("destr.lt", source.as_str())],
        "destr.lt",
        "does not name the matched struct `Point`",
    );
}

#[test]
fn loop_control_inside_lambdas_is_rejected() {
    let source = pkg(
        "lambda_loop",
        r#"list { List } :: use "std"
f :: (xs: List<I64>) -> I64 {
  for x in xs {
    (() => { break })()
  }
  0
}
g :: (xs: List<I64>) -> I64 {
  for x in xs {
    ys :: xs.map((y) => { continue })
  }
  0
}

expose { f, g }
"#,
    );
    let messages = check(&[("lambda_loop.lt", source.as_str())], "lambda_loop.lt");
    assert!(
        messages
            .iter()
            .any(|m| m.contains("`break` is only valid inside a loop")),
        "expected break diagnostic, got {messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("`continue` is only valid inside a loop")),
        "expected continue diagnostic, got {messages:#?}"
    );
}

#[test]
fn builtin_lambda_block_return_uses_the_lambda_result() {
    let source = pkg(
        "lambda_return",
        r#"list { List } :: use "std"
f :: (xs: List<I64>) -> List<Result<I64, NumError>> {
  xs.map((x) => { return x + 1 })
}

expose { f }
"#,
    );
    assert_ok(&[("lambda_return.lt", source.as_str())], "lambda_return.lt");
}

#[test]
fn package_binding_fields_and_methods_are_resolved() {
    let models = pkg(
        "models",
        "Base :: struct { x: I64 }\nORIGIN :: Base(x: 1)\n\nexpose { Base, ORIGIN }\n",
    );
    let app = pkg(
        "app",
        r#"models :: use
display :: use "std"
f :: () -> I64 { models.ORIGIN.x }
h :: () -> Utf8 { models.ORIGIN.to_string() }

expose { f, h }
"#,
    );
    assert_ok(
        &[("models.lt", models.as_str()), ("app.lt", app.as_str())],
        "app.lt",
    );
}

#[test]
fn spec_context_accepts_checked_arithmetic_operands() {
    let source = pkg(
        "specarith",
        r#"Small :: refine U8 where self + 1 > 0
Range :: api struct { lo: I64 } invariant lo + 1 > 0
f :: (x: I64) -> I64
  requires x + 1 > 0
  decreases x + 1
{ x }
g :: () -> I64 {
  x := 0
  while x < 10 invariant x + 1 > 0 decreases x + 1 { break }
  x
}

expose { Range, Small, f, g }
"#,
    );
    assert_ok(&[("specarith.lt", source.as_str())], "specarith.lt");
}

#[test]
fn decimal_multiplication_inherits_expected_width() {
    let source = pkg(
        "decmul",
        r#"f :: () -> Result<Decimal<2, I64>, NumError> {
  1.0 * 1.0
}

expose { f }
"#,
    );
    assert_ok(&[("decmul.lt", source.as_str())], "decmul.lt");
}

#[test]
fn namespace_fold_uses_the_expected_result_type() {
    let source = pkg(
        "foldctx",
        r#"list { List } :: use "std"
f :: (xs: List<I64>) -> U64 {
  list.fold(xs, 0, (acc, x) => acc)
}
g :: (xs: List<I64>) -> U64 {
  xs.fold(0, (acc, x) => acc)
}

expose { f, g }
"#,
    );
    assert_ok(&[("foldctx.lt", source.as_str())], "foldctx.lt");
}

#[test]
fn collection_and_nominal_arguments_reject_bare_fn_ptrs() {
    let source = pkg(
        "fnptr_collection",
        r#"list { List } :: use "std"
Callbacks :: api struct {
  runs: List<(I64) -> I64>
}
one :: api (x: I64) -> I64 { x }"#,
    );
    assert_has(
        &[("fnptr_collection.lt", source.as_str())],
        "fnptr_collection.lt",
        "a function cannot be stored inside a collection",
    );
}

#[test]
fn predicate_resolves_aliased_and_qualified_std_enums() {
    let alias = pkg(
        "predalias",
        r#"ord { Ordering as Cmp } :: use "std"
Box :: api struct { o: Cmp } invariant self.o == Cmp.Less

expose { Box }
"#,
    );
    assert_ok(&[("predalias.lt", alias.as_str())], "predalias.lt");

    let qualified = pkg(
        "predqual",
        r#"ord :: use "std"
Box :: api struct { o: ord.Ordering } invariant self.o == ord.Ordering.Less

expose { Box }
"#,
    );
    assert_ok(&[("predqual.lt", qualified.as_str())], "predqual.lt");
}

#[test]
fn namespace_int_and_decimal_calls_contextualize_literal_operands() {
    let int_ctx = pkg(
        "intctx",
        r#"int :: use "std"
f :: (a: U8) -> Result<U8, NumError> { int.add(1, a) }
g :: () -> Result<U8, NumError> { int.add(1, 2) }

expose { f, g }
"#,
    );
    assert_ok(&[("intctx.lt", int_ctx.as_str())], "intctx.lt");

    let dec_ctx = pkg(
        "decctx",
        r#"decimal :: use "std"
f :: (a: Decimal<2>) -> Result<Decimal<2>, NumError> { decimal.add(1.0, a) }
g :: (a: Decimal<2, I64>) -> Result<Decimal<3, I64>, NumError> { decimal.mul(1.5, a) }
h :: (a: Decimal<2, I64>) -> Result<Decimal<2, I64>, NumError> { decimal.div(1.0, a) }

expose { f, g, h }
"#,
    );
    assert_ok(&[("decctx.lt", dec_ctx.as_str())], "decctx.lt");
}

#[test]
fn binding_cycle_through_same_module_function_is_rejected() {
    let cyclic = pkg(
        "cyclic_binding",
        r#"A :: helper()
helper :: () -> I64 { A }

expose { A }
"#,
    );
    assert_has(
        &[("cyclic.lt", cyclic.as_str())],
        "cyclic.lt",
        "initialization cycle",
    );

    let indirect = pkg(
        "indirect_binding",
        r#"read :: () -> I64 { A }
A :: helper()
B :: 2
helper :: () -> I64 { B }

expose { A, read }
"#,
    );
    assert_ok(&[("indirect.lt", indirect.as_str())], "indirect.lt");
}

#[test]
fn lambda_method_call_receiver_is_not_unified_with_lambda_result() {
    let source = pkg(
        "lambda_method",
        r#"list { List } :: use "std"
utf8 :: use "std"
sorted :: (xs: List<Utf8>) -> List<Utf8> { xs.sort_by((s) => s.len()) }

expose { sorted }
"#,
    );
    assert_ok(&[("lambda_method.lt", source.as_str())], "lambda_method.lt");
}
