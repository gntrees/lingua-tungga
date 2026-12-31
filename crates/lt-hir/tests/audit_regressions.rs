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
fn normalized_name_collisions_are_rejected() {
    let source = pkg(
        "collide",
        r#"export P :: struct {
  _x: I64
  x: I64
}
export f :: (a_b: I64, a__b: I64) -> I64 { a_b }
export g :: () -> I64 {
  a_b :: 1
  a__b :: 2
  a_b
}"#,
    );
    let messages = check(&[("collide.lt", source.as_str())], "collide.lt");
    assert!(
        messages.iter().any(|m| m.contains("duplicate field")),
        "expected duplicate field diagnostic, got {messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("duplicate parameter")),
        "expected duplicate parameter diagnostic, got {messages:#?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("already declared in this scope")),
        "expected duplicate local diagnostic, got {messages:#?}"
    );
}

#[test]
fn duplicate_generic_parameters_are_rejected() {
    let source = pkg(
        "dup",
        "export Box<T, T> :: struct { v: T }\nexport f<T, T> :: (x: T) -> T { x }",
    );
    assert_has(
        &[("dup.lt", source.as_str())],
        "dup.lt",
        "duplicate type parameter",
    );
}

#[test]
fn aliased_import_reference_points_at_source_name() {
    let dep = pkg("dep", "export value :: () -> I64 { 1 }");
    let main =
        "main :: package {\n  dep { value as v } :: import\n  export f :: () -> I64 { v() }\n}\n";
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
        r#"export Point :: struct { x: I64 }
export Other :: struct { y: I64 }
export f :: (p: Point) -> I64 {
  Other { x } :: p
  x
}"#,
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
        r#"list { List } :: import "std"
export f :: (xs: List<I64>) -> I64 {
  for x in xs {
    (() => { break })()
  }
  0
}
export g :: (xs: List<I64>) -> I64 {
  for x in xs {
    ys :: xs.map((y) => { continue })
  }
  0
}"#,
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
        r#"list { List } :: import "std"
export f :: (xs: List<I64>) -> List<Result<I64, NumError>> {
  xs.map((x) => { return x + 1 })
}"#,
    );
    assert_ok(&[("lambda_return.lt", source.as_str())], "lambda_return.lt");
}

#[test]
fn package_binding_fields_and_methods_are_resolved() {
    let models = pkg(
        "models",
        "export Base :: struct { x: I64 }\nexport ORIGIN :: Base(x: 1)",
    );
    let app = pkg(
        "app",
        r#"models :: import
display :: import "std"
export f :: () -> I64 { models.ORIGIN.x }
export h :: () -> Utf8 { models.ORIGIN.to_string() }"#,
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
        r#"export Small :: refine U8 where self + 1 > 0
export api Range :: struct { lo: I64 } invariant lo + 1 > 0
export f :: (x: I64) -> I64
  requires x + 1 > 0
  decreases x + 1
{ x }
export g :: () -> I64 {
  x := 0
  while x < 10 invariant x + 1 > 0 decreases x + 1 { break }
  x
}"#,
    );
    assert_ok(&[("specarith.lt", source.as_str())], "specarith.lt");
}

#[test]
fn decimal_multiplication_inherits_expected_width() {
    let source = pkg(
        "decmul",
        r#"export f :: () -> Result<Decimal<2, I64>, NumError> {
  1.0 * 1.0
}"#,
    );
    assert_ok(&[("decmul.lt", source.as_str())], "decmul.lt");
}

#[test]
fn namespace_fold_uses_the_expected_result_type() {
    let source = pkg(
        "foldctx",
        r#"list { List } :: import "std"
export f :: (xs: List<I64>) -> U64 {
  list.fold(xs, 0, (acc, x) => acc)
}
export g :: (xs: List<I64>) -> U64 {
  xs.fold(0, (acc, x) => acc)
}"#,
    );
    assert_ok(&[("foldctx.lt", source.as_str())], "foldctx.lt");
}

#[test]
fn collection_and_nominal_arguments_reject_bare_fn_ptrs() {
    let source = pkg(
        "fnptr_collection",
        r#"list { List } :: import "std"
api Callbacks :: struct {
  runs: List<(I64) -> I64>
}
api one :: (x: I64) -> I64 { x }"#,
    );
    assert_has(
        &[("fnptr_collection.lt", source.as_str())],
        "fnptr_collection.lt",
        "a function cannot be stored inside a collection",
    );
}

#[test]
fn non_api_by_value_recursion_is_rejected_but_indirection_is_allowed() {
    let direct = pkg(
        "rec",
        r#"export Chain :: struct { next: Chain }
export Tree :: enum {
  Leaf
  Branch(Tree)
}"#,
    );
    let messages = check(&[("direct.lt", direct.as_str())], "direct.lt");
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("recursive by value"))
            .count()
            >= 2,
        "expected recursive by-value diagnostics, got {messages:#?}"
    );

    let indirect = pkg(
        "indirect",
        r#"list { List } :: import "std"
export Node :: struct { next: Option<Node> }
export Tree :: struct { children: List<Tree> }"#,
    );
    assert_ok(&[("indirect.lt", indirect.as_str())], "indirect.lt");
}

#[test]
fn predicate_resolves_aliased_and_qualified_std_enums() {
    let alias = pkg(
        "predalias",
        r#"ord { Ordering as Cmp } :: import "std"
export api Box :: struct { o: Cmp } invariant self.o == Cmp.Less"#,
    );
    assert_ok(&[("predalias.lt", alias.as_str())], "predalias.lt");

    let qualified = pkg(
        "predqual",
        r#"ord :: import "std"
export api Box :: struct { o: ord.Ordering } invariant self.o == ord.Ordering.Less"#,
    );
    assert_ok(&[("predqual.lt", qualified.as_str())], "predqual.lt");
}

#[test]
fn namespace_int_and_decimal_calls_contextualize_literal_operands() {
    let int_ctx = pkg(
        "intctx",
        r#"int :: import "std"
export f :: (a: U8) -> Result<U8, NumError> { int.add(1, a) }
export g :: () -> Result<U8, NumError> { int.add(1, 2) }"#,
    );
    assert_ok(&[("intctx.lt", int_ctx.as_str())], "intctx.lt");

    let dec_ctx = pkg(
        "decctx",
        r#"decimal :: import "std"
export f :: (a: Decimal<2>) -> Result<Decimal<2>, NumError> { decimal.add(1.0, a) }
export g :: (a: Decimal<2, I64>) -> Result<Decimal<3, I64>, NumError> { decimal.mul(1.5, a) }
export h :: (a: Decimal<2, I64>) -> Result<Decimal<2, I64>, NumError> { decimal.div(1.0, a) }"#,
    );
    assert_ok(&[("decctx.lt", dec_ctx.as_str())], "decctx.lt");
}

#[test]
fn binding_cycle_through_same_module_function_is_rejected() {
    let cyclic = pkg(
        "cyclic_binding",
        r#"export A :: helper()
helper :: () -> I64 { A }"#,
    );
    assert_has(
        &[("cyclic.lt", cyclic.as_str())],
        "cyclic.lt",
        "initialization cycle",
    );

    let indirect = pkg(
        "indirect_binding",
        r#"export read :: () -> I64 { A }
export A :: helper()
B :: 2
helper :: () -> I64 { B }"#,
    );
    assert_ok(&[("indirect.lt", indirect.as_str())], "indirect.lt");
}
