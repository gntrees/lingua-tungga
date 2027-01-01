//! CLI end-to-end coverage for the v6 syntax cut.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-v6-{tag}-{}-{}",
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

fn check_source(tag: &str, source: &str) -> (bool, String, String) {
    let dir = temp_dir(tag);
    let file = dir.join("main.lt");
    std::fs::write(&file, source).unwrap();
    let output = Command::new(bin())
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn rhs_api_and_abi_modifiers_are_accepted() {
    let source = "m :: package {\n  S :: api struct { x: I64 }\n  E :: api enum { A }\n  H :: api handle\n  f :: api (x: I64) -> I64 { x }\n  convert_fn :: api(convert) (x: I64) -> I64 { x }\n  trap_fn :: api(trap) (x: I64) -> I64 { x }\n  q :: api abi (x: I64) -> I64 { x }\n  B :: api abi struct { x: I64 }\n  C :: api abi enum { A }\n  AbiHandle :: api abi handle\n  R :: api refine I64 where self > 0\n  m_model :: api verify.model {\n    state: I64\n    action: I64\n    init: [0]\n    actions: (s: I64) => [0]\n    step: (s: I64, a: I64) => Some(s)\n    check: (s: I64) => true\n  }\n}\n";
    let (ok, stdout, stderr) = check_source("rhs-contract", source);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn fmt_moves_contract_modifiers_to_the_rhs() {
    let dir = temp_dir("rhs-fmt");
    let file = dir.join("main.lt");
    std::fs::write(
        &file,
        "m :: package {\n  S :: api abi struct { x: I64 }\n  f :: api(convert) (x: I64) -> I64 { x }\n  H :: api handle\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "m :: package {\n  S :: api abi struct {\n    x: I64\n  }\n\n  f :: api(convert) (x: I64) -> I64 {\n    x\n  }\n\n  H :: api handle\n}\n"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn rhs_contract_modifier_errors_are_reported() {
    for (tag, source, needle) in [
        (
            "bare-abi",
            "m :: package {\n  f :: abi (x: I64) -> I64 { x }\n}\n",
            "`abi` requires `api`",
        ),
        (
            "abi-before-api",
            "m :: package {\n  S :: abi api struct { x: I64 }\n}\n",
            "`api` comes before `abi`",
        ),
        (
            "abi-boundary",
            "m :: package {\n  f :: api(convert) abi (x: I64) -> I64 { x }\n}\n",
            "cannot be combined with `abi`",
        ),
        (
            "api-boundary-on-handle",
            "m :: package {\n  H :: api(convert) handle\n}\n",
            "applies only to procedures",
        ),
        (
            "api-on-binding",
            "m :: package {\n  x: I64 :: api 1\n}\n",
            "`api` does not apply to bindings",
        ),
        (
            "api-on-test",
            "m :: package {\n  t :: api test {}\n}\n",
            "`api` does not apply to tests",
        ),
    ] {
        let (ok, stdout, stderr) = check_source(tag, source);
        assert!(
            !ok,
            "expected error for {tag}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains(needle),
            "{tag}: expected {needle:?} in:\n{stderr}"
        );
    }
}

#[test]
fn use_declarations_bind_packages_and_keep_from_an_identifier() {
    let dir = temp_dir("use");
    std::fs::write(
        dir.join("util.lt"),
        "util :: package {\n  twice :: (x: I64) -> I64 { x }\n\n  expose { twice }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  util { twice } :: use\n\n  Range :: struct { from: I64 }\n\n  from :: (r: Range) -> I64 { r.from }\n\n  answer :: () -> I64 { twice(from(Range(from: 21))) }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("check").arg(&dir).output().unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_renders_use_declarations_canonically() {
    let dir = temp_dir("use-fmt");
    let file = dir.join("main.lt");
    std::fs::write(
        &file,
        "m :: package {\n  util { twice } :: use \"dep\"\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "m :: package {\n  util { twice } :: use \"dep\"\n}\n"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn public_exposure_controls_visibility_and_allows_re_exposure() {
    let dir = temp_dir("expose-public");
    std::fs::write(
        dir.join("money.lt"),
        "money :: package {\n  Price :: struct { amount: I64 }\n  secret :: () -> I64 { 1 }\n\n  expose { Price, secret }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("facade.lt"),
        "facade :: package {\n  money { Price as P } :: use\n\n  show :: () -> P { P(amount: 1) }\n\n  expose { show, P }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  facade { show, P } :: use\n\n  make :: () -> P { show() }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("check").arg(&dir).output().unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_renders_public_exposure_block_canonically() {
    let dir = temp_dir("expose-fmt");
    let file = dir.join("main.lt");
    std::fs::write(
        &file,
        "m :: package {\n  z :: () -> I64 { 1 }\n  A :: struct { x: I64 }\n  expose { z, A }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "m :: package {\n  z :: () -> I64 {\n    1\n  }\n\n  A :: struct {\n    x: I64\n  }\n\n  expose { A, z }\n}\n"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn exposed_items_only_are_visible_to_other_packages() {
    let dir = temp_dir("expose-private");
    std::fs::write(
        dir.join("util.lt"),
        "util :: package {\n  shown :: () -> I64 { 1 }\n  hidden :: () -> I64 { 2 }\n\n  expose { shown }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.lt"),
        "app :: package {\n  util { shown, hidden } :: use\n\n  f :: () -> I64 { shown() }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("check").arg(&dir).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("private"), "{stderr}");
}

#[test]
fn exposure_errors_are_reported() {
    for (tag, source, needle) in [
        (
            "empty",
            "m :: package {\n  A :: struct { x: I64 }\n  expose {}\n}\n",
            "empty exposure list",
        ),
        (
            "wildcard",
            "m :: package {\n  A :: struct { x: I64 }\n  expose { * }\n}\n",
            "wildcard exposure is not supported",
        ),
        (
            "alias",
            "m :: package {\n  A :: struct { x: I64 }\n  expose { A as B }\n}\n",
            "aliases are not allowed in exposure lists",
        ),
        (
            "test",
            "m :: package {\n  t :: test {}\n  expose { t }\n}\n",
            "tests cannot be exposed",
        ),
        (
            "duplicate",
            "m :: package {\n  A :: struct { x: I64 }\n  expose { A }\n  expose { A }\n}\n",
            "exposed more than once",
        ),
        (
            "comment",
            "m :: package {\n  A :: struct { x: I64 }\n  expose {\n    // no\n    A\n  }\n}\n",
            "comments are not allowed inside an exposure clause",
        ),
        (
            "ordering",
            "m :: package {\n  A :: struct { x: I64 }\n  expose { A }\n  B :: struct { x: I64 }\n}\n",
            "expose clauses must appear after all other package items",
        ),
        (
            "mixed",
            "m :: package {\n  export A :: struct { x: I64 }\n  expose { A }\n}\n",
            "cannot mix inline `export` with an `expose` block",
        ),
        (
            "unknown",
            "m :: package {\n  A :: struct { x: I64 }\n  expose { Missing }\n}\n",
            "not a local declaration or imported binding",
        ),
    ] {
        let (ok, stdout, stderr) = check_source(tag, source);
        assert!(!ok, "expected error for {tag}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        assert!(stderr.contains(needle), "{tag}: expected {needle:?} in:\n{stderr}");
    }
}

fn run_check(dir: &std::path::Path, entry: &str) -> (bool, String, String) {
    let output = Command::new(bin())
        .current_dir(dir)
        .arg("check")
        .arg(entry)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn qualified_exposure_allows_only_listed_packages() {
    let dir = temp_dir("expose-qualified");
    std::fs::write(
        dir.join("a.lt"),
        "a :: package {\n  secret :: () -> I64 { 1 }\n\n  expose { secret } to b\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  a { secret } :: use\n\n  read :: () -> I64 { secret() }\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "b.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");

    std::fs::write(
        dir.join("c.lt"),
        "c :: package {\n  a { secret } :: use\n\n  read :: () -> I64 { secret() }\n}\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_check(&dir, "c.lt");
    assert!(!ok, "expected c to be rejected");
    assert!(stderr.contains("private"), "{stderr}");
}

#[test]
fn qualified_exposure_errors_are_reported() {
    for (tag, source, needle) in [
        (
            "self-audience",
            "a :: package {\n  x :: () -> I64 { 1 }\n  expose { x } to a\n}\n",
            "itself",
        ),
        (
            "empty-to",
            "a :: package {\n  x :: () -> I64 { 1 }\n  expose { x } to\n}\n",
            "expected an audience package after `to`",
        ),
        (
            "duplicate-audience",
            "a :: package {\n  x :: () -> I64 { 1 }\n  expose { x } to b, b\n}\n",
            "listed more than once",
        ),
    ] {
        let (ok, stdout, stderr) = check_source(tag, source);
        assert!(
            !ok,
            "expected error for {tag}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains(needle),
            "{tag}: expected {needle:?} in:\n{stderr}"
        );
    }

    let (ok, stdout, stderr) = check_source(
        "symbolic-audience",
        "a :: package {\n  x :: () -> I64 { 1 }\n  expose { x } to missing\n}\n",
    );
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn re_exposure_cannot_widen_the_effective_audience() {
    let dir = temp_dir("expose-reexport");
    std::fs::write(
        dir.join("a.lt"),
        "a :: package {\n  secret :: () -> I64 { 1 }\n\n  expose { secret } to b, c\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  a { secret } :: use\n\n  expose { secret } to c\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("c.lt"),
        "c :: package {\n  b { secret } :: use\n\n  read :: () -> I64 { secret() }\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "c.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");

    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  a { secret } :: use\n\n  expose { secret }\n}\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_check(&dir, "c.lt");
    assert!(!ok);
    assert!(stderr.contains("publicly re-exposed"), "{stderr}");

    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  a { secret } :: use\n\n  expose { secret } to d\n}\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_check(&dir, "c.lt");
    assert!(!ok);
    assert!(stderr.contains("widens its effective audience"), "{stderr}");
}

#[test]
fn qualified_exposure_works_across_dependencies() {
    let dir = temp_dir("expose-cross-dep");
    std::fs::create_dir_all(dir.join("billing")).unwrap();
    std::fs::create_dir_all(dir.join("wallet")).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\nbilling = { path = \"billing\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("rootapp.lt"),
        "rootapp :: package {\n  billingapp { check } :: use \"billing\"\n\n  main :: () -> I64 { check() }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("billing/lt.toml"),
        "[dependencies]\nwallet = { path = \"../wallet\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("billing/billingapp.lt"),
        "billingapp :: package {\n  audit { secret } :: use \"wallet\"\n\n  check :: () -> I64 { secret() }\n\n  expose { check }\n}\n",
    )
    .unwrap();
    std::fs::write(dir.join("wallet/lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dir.join("wallet/audit.lt"),
        "audit :: package {\n  secret :: () -> I64 { 1 }\n\n  expose { secret } to billing/billingapp\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "rootapp.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");

    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["build", "-t", "ts", "rootapp.lt", "--out", "out"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_orders_exposure_clauses_and_keeps_to_usable_as_identifier() {
    let dir = temp_dir("expose-fmt-qualified");
    let file = dir.join("main.lt");
    std::fs::write(
        &file,
        "m :: package {\n  C :: () -> I64 { 1 }\n  B :: () -> I64 { 2 }\n  A :: () -> I64 { 3 }\n\n  Range :: struct { to: I64 }\n\n  to :: (r: Range) -> I64 { r.to }\n\n  expose { C } to wallet/audit, billing\n  expose { B } to audit\n  expose { A }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "m :: package {\n  C :: () -> I64 {\n    1\n  }\n\n  B :: () -> I64 {\n    2\n  }\n\n  A :: () -> I64 {\n    3\n  }\n\n  Range :: struct {\n    to: I64\n  }\n\n  to :: (r: Range) -> I64 {\n    r.to\n  }\n\n  expose { A }\n\n  expose { B } to audit\n\n  expose { C } to billing, wallet/audit\n}\n"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn old_v5_syntax_is_rejected_with_v6_diagnostics() {
    for (tag, source, needle) in [
        (
            "old-export",
            "m :: package {\n  export f :: () -> I64 { 1 }\n}\n",
            "`export` was removed",
        ),
        (
            "old-api-prefix",
            "m :: package {\n  api f :: () -> I64 { 1 }\n}\n",
            "contract modifiers go after `::`",
        ),
        (
            "old-abi-prefix",
            "m :: package {\n  api abi f :: () -> I64 { 1 }\n}\n",
            "contract modifiers go after `::`",
        ),
        (
            "old-import",
            "m :: package {\n  util :: import\n}\n",
            "`import` was replaced by `use`",
        ),
        (
            "old-item-export",
            "m :: package {\n  util { export twice } :: use\n}\n",
            "per-item `export` was removed",
        ),
    ] {
        let (ok, stdout, stderr) = check_source(tag, source);
        assert!(
            !ok,
            "expected old syntax error for {tag}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains(needle),
            "{tag}: expected {needle:?} in:\n{stderr}"
        );
    }
}

#[test]
fn import_and_export_are_ordinary_identifiers() {
    let source = "m :: package {\n  import :: () -> I64 { 1 }\n  export :: () -> I64 { 2 }\n\n  Range :: struct {\n    import: I64\n    export: I64\n  }\n\n  read_import :: (r: Range) -> I64 {\n    value :: r.import\n    value\n  }\n\n  read_export :: (r: Range) -> I64 {\n    r.export\n  }\n\n  call_import :: () -> I64 { import() }\n\n  expose { Range, call_import, export, import, read_export, read_import }\n}\n";
    let (ok, stdout, stderr) = check_source("import-export-identifiers", source);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn qualified_receiver_function_is_not_visible_to_other_packages() {
    let dir = temp_dir("qualified-receiver");
    std::fs::write(
        dir.join("a.lt"),
        "a :: package {\n  Point :: struct { x: I64 }\n\n  ext :: (p: Point) -> I64 { p.x }\n\n  expose { Point }\n  expose { ext } to b\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  a { Point } :: use\n\n  ok :: () -> I64 { Point(x: 1).ext() }\n\n  expose { ok }\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "b.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");

    std::fs::write(
        dir.join("c.lt"),
        "c :: package {\n  a { Point } :: use\n\n  bad :: () -> I64 { Point(x: 1).ext() }\n\n  expose { bad }\n}\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_check(&dir, "c.lt");
    assert!(!ok, "expected qualified receiver call to be rejected");
    assert!(stderr.contains("private to package `a`"), "{stderr}");
}

#[test]
fn qualified_std_reexport_is_not_visible_to_other_packages() {
    let dir = temp_dir("qualified-std-reexport");
    std::fs::write(
        dir.join("facade.lt"),
        "facade :: package {\n  display { to_string } :: use \"std\"\n\n  expose { to_string } to b\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  facade { to_string } :: use\n\n  ok :: (n: I64) -> Utf8 { to_string(n) }\n\n  expose { ok }\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "b.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");

    std::fs::write(
        dir.join("c.lt"),
        "c :: package {\n  facade { to_string } :: use\n\n  bad :: (n: I64) -> Utf8 { to_string(n) }\n\n  expose { bad }\n}\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_check(&dir, "c.lt");
    assert!(!ok, "expected qualified std re-export to be rejected");
    assert!(stderr.contains("private to package `facade`"), "{stderr}");
}

#[test]
fn import_and_export_work_as_generic_names_and_source_package_names() {
    let dir = temp_dir("freed-identifiers");
    std::fs::write(
        dir.join("export_pkg.lt"),
        "export :: package {\n  X :: struct { x: I64 }\n\n  expose { X }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.lt"),
        "m :: package {\n  export { X } :: use\n\n  make :: () -> X { X(x: 1) }\n\n  expose { make }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("generic.lt"),
        "g :: package {\n  import<T> :: (x: T) -> T { x }\n  export<T> :: (x: T) -> T { x }\n\n  call_import :: () -> I64 { import(1) }\n  call_export :: () -> I64 { export(2) }\n\n  expose { call_export, call_import }\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "main.lt");
    assert!(ok, "main.lt stdout:\n{stdout}\nstderr:\n{stderr}");
    let (ok, stdout, stderr) = run_check(&dir, "generic.lt");
    assert!(ok, "generic.lt stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn empty_expose_diagnostic_points_at_the_clause() {
    let source = "m :: package {\n  A :: struct { x: I64 }\n\n  expose {}\n}\n";
    let (ok, _, stderr) = check_source("empty-expose-location", source);
    assert!(!ok);
    assert!(
        stderr.contains(":4:3"),
        "expected line 4 col 3 in:\n{stderr}"
    );
}

#[test]
fn fmt_wraps_long_expose_lists_with_trailing_commas() {
    let dir = temp_dir("expose-multiline");
    let file = dir.join("main.lt");
    let names = [
        "alpha_one",
        "alpha_two",
        "alpha_three",
        "alpha_four",
        "alpha_five",
        "alpha_six",
        "alpha_seven",
        "alpha_eight",
    ];
    let declarations: String = names
        .iter()
        .map(|name| format!("  {name} :: () -> I64 {{ 1 }}\n"))
        .collect();
    let expose = format!(
        "  expose {{ {} }} to billing, wallet/audit\n",
        names.join(", ")
    );
    let source = format!("m :: package {{\n{declarations}\n{expose}}}\n");
    std::fs::write(&file, source).unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert!(
        formatted.contains("  expose {\n    alpha_eight,\n"),
        "{formatted}"
    );
    assert!(
        formatted.contains("  } to billing, wallet/audit\n"),
        "{formatted}"
    );
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn migrate_split_preserves_re_exports() {
    let dir = temp_dir("migrate-split-reexport");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("multi.lt"),
        "export import util { value as P }\n\napp :: package {\n  use_p :: () -> I64 { P() }\n}\n\nother :: package {\n  other_fn :: () -> I64 { 2 }\n}\n",
    )
    .unwrap();
    let output = Command::new(bin())
        .current_dir(&dir)
        .args(["migrate", "--write", "--split", "src"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let app = std::fs::read_to_string(src.join("app.lt")).unwrap();
    assert!(app.contains("util { value as P } :: use"), "{app}");
    assert!(app.contains("expose { P }"), "{app}");
}

#[test]
fn export_named_items_can_be_used_and_aliased() {
    let dir = temp_dir("export-item-name");
    std::fs::write(
        dir.join("a.lt"),
        "a :: package {\n  export :: () -> I64 { 1 }\n\n  expose { export }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.lt"),
        "b :: package {\n  a { export } :: use\n\n  read :: () -> I64 { export() }\n\n  expose { read }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("c.lt"),
        "c :: package {\n  a { export as e } :: use\n\n  read :: () -> I64 { e() }\n\n  expose { read }\n}\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = run_check(&dir, "b.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let (ok, stdout, stderr) = run_check(&dir, "c.lt");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
}

#[test]
fn expose_audiences_allow_newlines_and_formatter_wraps_long_lists() {
    let source = "m :: package {\n  A :: struct { x: I64 }\n\n  expose { A } to\n    billing,\n    wallet/audit\n}\n";
    let (ok, stdout, stderr) = check_source("expose-newline-audience", source);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");

    let dir = temp_dir("expose-wrap-audiences");
    let file = dir.join("main.lt");
    let audiences = [
        "alpha_package",
        "beta_package",
        "gamma_package",
        "delta_package",
        "epsilon_package",
        "zeta_package",
        "eta_package",
        "theta_package",
    ];
    std::fs::write(
        &file,
        format!(
            "m :: package {{\n  A :: struct {{ x: I64 }}\n\n  expose {{ A }} to {}\n}}\n",
            audiences.join(", ")
        ),
    )
    .unwrap();
    let output = Command::new(bin()).arg("fmt").arg(&file).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert!(
        formatted.contains("  } to\n    alpha_package,\n"),
        "{formatted}"
    );
    assert!(formatted.ends_with("    zeta_package\n}\n"), "{formatted}");
    let check = Command::new(bin())
        .arg("fmt")
        .arg("--check")
        .arg(&file)
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn duplicate_audience_is_rejected_across_shorthand_and_qualified_spelling() {
    let dir = temp_dir("duplicate-audience-identity");
    std::fs::create_dir_all(dir.join("dep")).unwrap();
    std::fs::write(
        dir.join("lt.toml"),
        "[dependencies]\ndep = { path = \"dep\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("dep/lt.toml"), "[dependencies]\n").unwrap();
    std::fs::write(
        dir.join("dep/a.lt"),
        "a :: package {\n  x :: () -> I64 { 1 }\n\n  expose { x } to rootapp, b, dep/b\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("rootapp.lt"),
        "rootapp :: package {\n  a { x } :: use \"dep\"\n\n  read :: () -> I64 { x() }\n\n  expose { read }\n}\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_check(&dir, "rootapp.lt");
    assert!(!ok);
    assert!(stderr.contains("listed more than once"), "{stderr}");
}

#[test]
fn import_can_name_a_source_package_in_every_use_form() {
    let dir = temp_dir("import-source-package");
    std::fs::write(
        dir.join("import_pkg.lt"),
        "import :: package {\n  X :: struct { x: I64 }\n\n  expose { X }\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("util.lt"),
        "util :: package {\n  Y :: struct { y: I64 }\n\n  expose { Y }\n}\n",
    )
    .unwrap();
    for (file, spec, body, exports) in [
        (
            "a.lt",
            "import { X } :: use",
            "read :: () -> X { X(x: 1) }",
            "read",
        ),
        (
            "b.lt",
            "import as ip { X } :: use",
            "read :: () -> ip.X { ip.X(x: 1) }",
            "read",
        ),
        (
            "c.lt",
            "import, util :: use",
            "read :: () -> import.X { import.X(x: 1) }\n  use_util :: () -> util.Y { util.Y(y: 2) }",
            "read, use_util",
        ),
        (
            "d.lt",
            "import :: use",
            "read :: () -> import.X { import.X(x: 1) }",
            "read",
        ),
        (
            "e.lt",
            "import as ip :: use",
            "read :: () -> ip.X { ip.X(x: 1) }",
            "read",
        ),
    ] {
        let package = file.trim_end_matches(".lt");
        std::fs::write(
            dir.join(file),
            format!(
                "{package} :: package {{\n  {spec}\n\n  {body}\n\n  expose {{ {exports} }}\n}}\n"
            ),
        )
        .unwrap();
        let (ok, stdout, stderr) = run_check(&dir, file);
        assert!(ok, "{file} stdout:\n{stdout}\nstderr:\n{stderr}");
    }
}
