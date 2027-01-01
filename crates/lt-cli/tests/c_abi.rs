//! C ABI artefacts (`api abi`): emitted header, isolated library, layout
//! JSON checked against the compiler, and runtime boundary behaviour.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-c-abi-{tag}-{}-{}",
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

const SOURCE: &str = r#"c_abi :: package {
  json, option :: use "std"

  Counter :: api abi handle

  Price :: api abi struct {
    amount: Decimal<2, I64>
    label: Utf8
  }

  Color :: api abi enum {
    Red
    Green(I64)
  }

  Grid :: api abi struct {
    cells: I64[2]
  }

  Choice :: api abi struct {
    label: Utf8
    flag: Bool
    color: Color
    maybe: Option<I64>
  }

  Marker :: api abi struct {}

  Combo :: api abi enum {
    Mix(I64, Bool)
  }

  accept_utf16 :: api abi (s: Utf16) -> Bool { true }

  marker_id :: api abi (m: Marker) -> I64 { 0 }

  pair_flag :: api abi (p: Combo) -> Bool {
    match p {
      Combo.Mix(n, b) => b
    }
  }

  Callback :: api abi struct {
    f: (I64) -> I64
    maybe: Option<(I64) -> I64>
  }

  pick :: api abi (a: I64) -> I64 { a }

  ping :: api abi () { }

  echo :: api abi (s: Utf8) -> Utf8 { s }

  greet :: api abi (s: Utf8) -> Result<Utf8, Utf8> {
    Ok(`hi ${s}`)
  }

  checked_add :: api abi (a: I64, b: I64) -> Result<I64, NumError> { a + b }

  split :: api abi (x: Bool, s: Utf8) -> Result<Utf8, Utf8> {
    if x { Ok(`ok ${s}`) } else { Err(`bad ${s}`) }
  }

  text_or_num :: api abi (x: Bool, s: Utf8) -> Result<Utf8, NumError> {
    if x { Ok(s) } else { Err(NumError.Overflow) }
  }

  some_text :: api abi (s: Utf8) -> Option<Utf8> { Some(`[${s}]`) }

  none_text :: api abi () -> Option<Utf8> { None }

  color_code :: api abi (c: Color) -> Option<I64> {
    match c {
      Color.Red => Some(0)
      Color.Green(n) => Some(n)
    }
  }

  check_choice :: api abi (c: Choice) -> Option<I64> { Some(1) }

  some_handle :: api abi (h: Counter) -> Option<Counter> { Some(h) }

  none_handle :: api abi () -> Option<Counter> { None }

  apply_cb :: api abi (c: Callback, x: I64) -> I64 { c.f(x) }

  call_opt :: api abi (f: Option<(I64) -> I64>, x: I64) -> I64 {
    match f {
      Some(g) => g(x)
      None => 0
    }
  }

  grid_sum :: api abi (g: Grid) -> Result<I64, NumError> {
    a :: option.unwrap_or(g.cells[0], 0)
    b :: option.unwrap_or(g.cells[1], 0)
    a + b
  }

  is_overflow :: api abi (e: NumError) -> Bool {
    match e {
      NumError.Overflow => true
      NumError.DivisionByZero => false
      NumError.ScaleOverflow => false
      NumError.NonTerminating => false
    }
  }

  price_echo :: api abi (p: Price) -> Price { p }

  json_roundtrip :: api abi (s: Utf8) -> Utf8 {
    match json.parse(s) {
      Ok(v) => json.stringify(v)
      Err(e) => e
    }
  }

  helper :: () { }

  same_opt :: api abi (x: Bool) -> Bool {
    a :: if x {
      Some(helper())
    } else {
      None
    }
    b :: if x {
      Some(helper())
    } else {
      None
    }
    a == b
  }

  expose { Callback, Choice, Color, Combo, Counter, Grid, Marker, Price, accept_utf16, apply_cb, call_opt, check_choice, checked_add, color_code, echo, greet, grid_sum, is_overflow, json_roundtrip, marker_id, none_handle, none_text, pair_flag, pick, ping, price_echo, same_opt, some_handle, some_text, split, text_or_num }
}
"#;

fn build_c_abi(entry: &Path, out: &Path) {
    let status = Command::new(bin())
        .args(["build", "-t", "c"])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "lt build -t c failed");
}

fn emitted(out: &Path, relative: &str) -> String {
    std::fs::read_to_string(out.join(relative)).unwrap()
}

fn compilers() -> Vec<&'static str> {
    let mut available = Vec::new();
    for compiler in ["cc", "clang"] {
        let works = Command::new(compiler)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if works {
            available.push(compiler);
        }
    }
    assert!(!available.is_empty(), "no C compiler (cc or clang) found");
    available
}

fn layout_checks(layout: &serde_json::Value) -> String {
    let mut out = String::from(
        "/* Generated from lt_abi_layout.json; must match the C compiler. */\n#include \"lt_abi.h\"\n#include <stddef.h>\n\n",
    );
    assert_eq!(layout["abi_version"], 1);
    let types = layout["types"].as_array().unwrap();
    assert!(!types.is_empty());
    for item in types {
        let name = item["name"].as_str().unwrap();
        let size = item["size"].as_u64().unwrap();
        let align = item["align"].as_u64().unwrap();
        out.push_str(&format!(
            "_Static_assert(sizeof({name}) == {size}, \"sizeof {name}\");\n"
        ));
        out.push_str(&format!(
            "_Static_assert(_Alignof({name}) == {align}, \"alignof {name}\");\n"
        ));
        if let Some(fields) = item["fields"].as_array() {
            for field in fields {
                let fname = field["name"].as_str().unwrap();
                let offset = field["offset"].as_u64().unwrap();
                out.push_str(&format!(
                    "_Static_assert(offsetof({name}, {fname}) == {offset}, \"offsetof {name}.{fname}\");\n"
                ));
            }
        }
        if let Some(variants) = item["variants"].as_array() {
            for variant in variants {
                let Some(payload) = variant["payload"].as_array() else {
                    continue;
                };
                if payload.is_empty() {
                    continue;
                }
                let vname = variant["name"].as_str().unwrap();
                let member = lt_emit_c::field(vname);
                for field in payload {
                    let fname = field["name"].as_str().unwrap();
                    let offset = field["offset"].as_u64().unwrap();
                    let member_path = if payload.len() == 1 {
                        format!("u.{member}")
                    } else {
                        format!("u.{member}.{}", lt_emit_c::field(fname))
                    };
                    let path = format!("{name}.{member_path}");
                    out.push_str(&format!(
                        "_Static_assert(offsetof({name}, {member_path}) == {offset}, \"offsetof {path}\");\n"
                    ));
                }
            }
        }
    }
    out.push('\n');
    out
}

const CONSUMER_TAIL: &str = r#"
#include <assert.h>
#include <string.h>

static int64_t twice(int64_t x) { return x * 2; }

int main(void) {
    assert(lt_abi_version() == LT_ABI_VERSION);
    assert(LT_ABI_VERSION == 1u);
    assert(LT_ABI_OK == 0);
    assert(LT_ABI_NONE == 1);
    assert(LT_ABI_ERR == 1);

    int64_t picked = 0;
    assert(lt_abi_c__abi_pick(42, &picked) == LT_ABI_OK && picked == 42);
    assert(lt_abi_c__abi_pick(42, NULL) == LT_ABI_ERR_INVALID_POINTER);
    assert(lt_abi_c__abi_ping() == LT_ABI_OK);

    int64_t ok = 0;
    lt_num_error err = LT_NUM_OVERFLOW;
    assert(lt_abi_c__abi_checked__add(2, 3, &ok, &err) == LT_ABI_OK && ok == 5);
    assert(lt_abi_c__abi_checked__add(INT64_MAX, 1, &ok, &err) == LT_ABI_ERR &&
           err == LT_NUM_OVERFLOW);
    assert(lt_abi_c__abi_checked__add(1, 2, NULL, &err) == LT_ABI_ERR_INVALID_POINTER);
    assert(lt_abi_c__abi_checked__add(1, 2, &ok, NULL) == LT_ABI_ERR_INVALID_POINTER);

    lt_ctx *ctx = lt_ctx_new();
    assert(ctx != NULL);
    lt_ctx_reset(NULL);
    lt_ctx_free(NULL);

    lt_utf8 out = {0};
    assert(lt_abi_c__abi_none__text(&out, NULL) == LT_ABI_ERR_INVALID_POINTER);
    assert(lt_abi_c__abi_none__text(NULL, ctx) == LT_ABI_ERR_INVALID_POINTER);
    assert(lt_abi_c__abi_none__text(&out, ctx) == LT_ABI_NONE);

    lt_utf8 bad = { (const uint8_t *)"\xff", 1 };
    assert(lt_abi_c__abi_some__text(bad, &out, ctx) == LT_ABI_ERR_INVALID_UTF8);
    lt_utf8 badptr = { NULL, 1 };
    assert(lt_abi_c__abi_some__text(badptr, &out, ctx) == LT_ABI_ERR_INVALID_POINTER);

    lt_utf8 good = { (const uint8_t *)"ada", 3 };
    assert(lt_abi_c__abi_some__text(good, &out, ctx) == LT_ABI_OK);
    assert(out.len == 5 && memcmp(out.data, "[ada]", 5) == 0);

    lt_utf8 ok_text = {0}, err_text = {0};
    assert(lt_abi_c__abi_greet(good, &ok_text, &err_text, ctx) == LT_ABI_OK);
    assert(ok_text.len == 6 && memcmp(ok_text.data, "hi ada", 6) == 0);
    lt_utf8 keep = ok_text;
    assert(lt_abi_c__abi_greet(good, &ok_text, &err_text, ctx) == LT_ABI_OK);
    assert(keep.len == 6 && memcmp(keep.data, "hi ada", 6) == 0);

    assert(lt_abi_c__abi_split(true, good, &ok_text, &err_text, ctx) == LT_ABI_OK);
    assert(ok_text.len == 6 && memcmp(ok_text.data, "ok ada", 6) == 0);
    assert(lt_abi_c__abi_split(false, good, &ok_text, &err_text, ctx) == LT_ABI_ERR);
    assert(err_text.len == 7 && memcmp(err_text.data, "bad ada", 7) == 0);
    assert(lt_abi_c__abi_split(true, bad, &ok_text, &err_text, ctx) ==
           LT_ABI_ERR_INVALID_UTF8);

    lt_num_error num_err = LT_NUM_OVERFLOW;
    assert(lt_abi_c__abi_text__or__num(true, good, &ok_text, &num_err, ctx) == LT_ABI_OK);
    assert(ok_text.len == 3 && memcmp(ok_text.data, "ada", 3) == 0);
    assert(lt_abi_c__abi_text__or__num(false, good, &ok_text, &num_err, ctx) == LT_ABI_ERR);
    assert(num_err == LT_NUM_OVERFLOW);

    bool overflow = false;
    assert(lt_abi_c__abi_is__overflow(LT_NUM_OVERFLOW, &overflow) == LT_ABI_OK && overflow);
    assert(lt_abi_c__abi_is__overflow(LT_NUM_DIVISION_BY_ZERO, &overflow) == LT_ABI_OK && !overflow);
    assert(lt_abi_c__abi_is__overflow((lt_num_error)99, &overflow) == LT_ABI_ERR_INVALID_TAG);

    lt_ctx_reset(ctx);
    assert(lt_abi_c__abi_some__text(good, &out, ctx) == LT_ABI_OK);
    assert(out.len == 5 && memcmp(out.data, "[ada]", 5) == 0);

    lt_abi_c__abi_Color color = { .tag = 0 };
    assert(lt_abi_c__abi_color__code(color, &ok) == LT_ABI_OK && ok == 0);
    color.tag = 1;
    color.u.Green = 9;
    assert(lt_abi_c__abi_color__code(color, &ok) == LT_ABI_OK && ok == 9);
    lt_abi_c__abi_Color invalid_color = { .tag = 7, .u = {0} };
    assert(lt_abi_c__abi_color__code(invalid_color, &ok) == LT_ABI_ERR_INVALID_TAG);

    lt_abi_c__abi_Choice choice;
    memset(&choice, 0, sizeof(choice));
    choice.label = (lt_utf8){ (const uint8_t *)"x", 1 };
    choice.flag = true;
    choice.color.tag = 0;
    choice.maybe.tag = 0;
    assert(lt_abi_c__abi_check__choice(choice, &ok) == LT_ABI_OK && ok == 1);
    choice.color.tag = 9;
    assert(lt_abi_c__abi_check__choice(choice, &ok) == LT_ABI_ERR_INVALID_TAG);
    choice.color.tag = 0;
    unsigned char raw_bool = 2;
    memcpy(&choice.flag, &raw_bool, 1);
    assert(lt_abi_c__abi_check__choice(choice, &ok) == LT_ABI_ERR_INVALID_BOOL);

    int sentinel = 1;
    lt_abi_c__abi_Counter handle = &sentinel;
    lt_abi_c__abi_Counter got = NULL;
    assert(lt_abi_c__abi_some__handle(handle, &got) == LT_ABI_OK && got == handle);
    assert(lt_abi_c__abi_some__handle(NULL, &got) == LT_ABI_ERR_INVALID_HANDLE);
    assert(lt_abi_c__abi_none__handle(&got) == LT_ABI_NONE);
    assert(lt_abi_c__abi_none__handle(NULL) == LT_ABI_ERR_INVALID_POINTER);

    lt_abi_c__abi_Callback cb = { .f = twice, .maybe = { .tag = 0 } };
    int64_t cb_out = 0;
    assert(lt_abi_c__abi_apply__cb(cb, 21, &cb_out) == LT_ABI_OK && cb_out == 42);
    cb.f = NULL;
    assert(lt_abi_c__abi_apply__cb(cb, 21, &cb_out) == LT_ABI_ERR_INVALID_FNPTR);
    lt_abi_o_fp_i64_i64 optf = { .tag = 1, .value = twice };
    int64_t opt_out = 0;
    assert(lt_abi_c__abi_call__opt(optf, 4, &opt_out) == LT_ABI_OK && opt_out == 8);
    optf.tag = 0;
    assert(lt_abi_c__abi_call__opt(optf, 4, &opt_out) == LT_ABI_OK && opt_out == 0);
    optf.tag = 1;
    optf.value = NULL;
    assert(lt_abi_c__abi_call__opt(optf, 4, &opt_out) == LT_ABI_ERR_INVALID_FNPTR);
    optf.tag = 5;
    assert(lt_abi_c__abi_call__opt(optf, 4, &opt_out) == LT_ABI_ERR_INVALID_TAG);

    lt_abi_c__abi_Grid grid = { .cells = { .v = { 3, 4 } } };
    assert(lt_abi_c__abi_grid__sum(grid, &ok, &err) == LT_ABI_OK && ok == 7);

    lt_abi_c__abi_Marker marker = {0};
    assert(lt_abi_c__abi_marker__id(marker, &ok) == LT_ABI_OK && ok == 0);
    assert(lt_abi_c__abi_marker__id(marker, NULL) == LT_ABI_ERR_INVALID_POINTER);

    lt_abi_c__abi_Combo pair = { .tag = 0, .u = { .Mix = { .value0 = 7, .value1 = true } } };
    bool pair_ok = false;
    assert(lt_abi_c__abi_pair__flag(pair, &pair_ok) == LT_ABI_OK && pair_ok);
    pair.u.Mix.value1 = false;
    assert(lt_abi_c__abi_pair__flag(pair, &pair_ok) == LT_ABI_OK && !pair_ok);
    unsigned char bad_pair_bool = 2;
    memcpy(&pair.u.Mix.value1, &bad_pair_bool, 1);
    assert(lt_abi_c__abi_pair__flag(pair, &pair_ok) == LT_ABI_ERR_INVALID_BOOL);
    pair.tag = 9;
    assert(lt_abi_c__abi_pair__flag(pair, &pair_ok) == LT_ABI_ERR_INVALID_TAG);

    uint16_t lone_surrogate = 0xD800;
    lt_utf16 utf16_value = { &lone_surrogate, 1 };
    bool utf16_ok = false;
    assert(lt_abi_c__abi_accept__utf16(utf16_value, &utf16_ok) == LT_ABI_OK && utf16_ok);

    lt_abi_c__abi_Price price = {
        .amount = { .coef = 150 },
        .label = { (const uint8_t *)"p", 1 },
    };
    lt_abi_c__abi_Price echoed = {0};
    assert(lt_abi_c__abi_price__echo(price, &echoed, ctx) == LT_ABI_OK);
    assert(echoed.amount.coef == 150 && echoed.label.len == 1);
    lt_abi_c__abi_Price no_ctx = {0};
    assert(lt_abi_c__abi_price__echo(price, &no_ctx, NULL) == LT_ABI_ERR_INVALID_POINTER);

    assert(lt_abi_c__abi_pick(0, &picked) == LT_ABI_OK && picked == 0);
    lt_utf8 echoed_text = {0};
    assert(lt_abi_c__abi_echo(good, &echoed_text, ctx) == LT_ABI_OK);
    assert(echoed_text.len == 3 && memcmp(echoed_text.data, "ada", 3) == 0);
    assert(lt_abi_c__abi_echo(good, &echoed_text, NULL) == LT_ABI_ERR_INVALID_POINTER);

    lt_utf8 json_in = { (const uint8_t *)"[1,2]", 5 };
    lt_utf8 json_out = {0};
    assert(lt_abi_c__abi_json__roundtrip(json_in, &json_out, ctx) == LT_ABI_OK);
    assert(json_out.len == 5 && memcmp(json_out.data, "[1,2]", 5) == 0);
    bool same = false;
    assert(lt_abi_c__abi_same__opt(true, &same) == LT_ABI_OK && same);
    assert(lt_abi_c__abi_same__opt(false, &same) == LT_ABI_OK && same);

    lt_ctx_reset(ctx);
    lt_ctx_free(ctx);
    return 0;
}
"#;

#[test]
fn c_abi_header_library_layout_and_boundary_runtime() {
    let dir = temp_dir("runtime");
    let entry = dir.join("c_abi.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");
    build_c_abi(&entry, &out);
    let c_dir = out.join("c");

    let header = emitted(&c_dir, "lt_abi.h");
    assert!(!header.contains("lt_runtime.h"), "{header}");
    assert!(header.contains("lt_abi_o_h_c__abi_Counter"), "{header}");
    assert!(header.contains("lt_abi_o_fp_i64_i64"), "{header}");
    assert!(
        header.contains("typedef void * lt_abi_c__abi_Counter;"),
        "{header}"
    );
    assert!(
        header.contains(
            "lt_status lt_abi_c__abi_greet(lt_utf8 l_s, lt_utf8 *out_ok, lt_utf8 *out_err, lt_ctx *ctx);"
        ),
        "{header}"
    );
    assert!(
        !header.contains("lt_status c__abi_greet"),
        "unprefixed ABI symbol in {header}"
    );
    assert!(
        !header.contains("lt_status lt_abi_c__abi_some_counter"),
        "unexpected symbol in {header}"
    );
    let source = emitted(&c_dir, "lt_abi.c");
    assert!(source.contains("LtAbiImpl_c__abi_echo("), "{source}");
    assert!(!source.contains("lt_abi_impl_"), "{source}");
    assert!(source.contains("LtAbiEq_"), "{source}");
    assert!(!source.contains("LtEq_"), "{source}");
    assert!(!source.contains("lt_validate_"), "{source}");
    assert!(!source.contains("_boundary("), "{source}");
    let makefile = emitted(&c_dir, "Makefile");
    assert!(makefile.contains("liblt_abi.a:"), "{makefile}");
    assert!(makefile.contains("liblt_abi.so:"), "{makefile}");
    assert!(makefile.contains("-lm"), "{makefile}");
    assert!(makefile.contains("all: liblt.a"), "{makefile}");

    let layout: serde_json::Value =
        serde_json::from_str(&emitted(&c_dir, "lt_abi_layout.json")).unwrap();
    let color_layout = layout["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "lt_abi_c__abi_Color")
        .unwrap();
    let green_layout = color_layout["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|variant| variant["name"] == "Green")
        .unwrap();
    assert_eq!(green_layout["payload"][0]["name"], "Green");
    let checks = layout_checks(&layout);
    assert!(
        checks.contains("offsetof(lt_abi_c__abi_Color, u.Green) == 8"),
        "enum payload offset check missing:\n{checks}"
    );
    assert!(
        checks.contains("offsetof(lt_abi_c__abi_Combo, u.Mix.value0) == 8"),
        "multi-field enum payload offset check missing:\n{checks}"
    );
    assert!(
        checks.contains("offsetof(lt_abi_c__abi_Combo, u.Mix.value1) == 16"),
        "multi-field enum payload offset check missing:\n{checks}"
    );
    std::fs::write(dir.join("layout_checks.inc"), checks).unwrap();

    // Header must be self-contained: copy it alone into a fresh directory.
    let standalone = dir.join("standalone");
    std::fs::create_dir_all(&standalone).unwrap();
    std::fs::write(standalone.join("lt_abi.h"), &header).unwrap();
    let header_check = standalone.join("check.c");
    std::fs::write(
        &header_check,
        "#include \"lt_abi.h\"\nint main(void) { return (int)LT_ABI_VERSION - 1; }\n",
    )
    .unwrap();
    let compilers = compilers();
    for compiler in &compilers {
        let status = Command::new(compiler)
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&standalone)
            .arg(&header_check)
            .arg("-o")
            .arg(standalone.join(format!("check_{compiler}")))
            .status()
            .unwrap();
        assert!(
            status.success(),
            "standalone lt_abi.h failed to compile with {compiler}"
        );
    }

    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        format!("#include \"layout_checks.inc\"\n{CONSUMER_TAIL}"),
    )
    .unwrap();

    // Build both ABI artefacts with warning-free compiler flags.
    let status = Command::new("make")
        .current_dir(&c_dir)
        .args([
            "liblt_abi.a",
            "liblt_abi.so",
            "CFLAGS=-std=c11 -O2 -Wall -Wextra -Werror -I.",
        ])
        .status()
        .unwrap();
    assert!(status.success(), "make liblt_abi.a/liblt_abi.so failed");
    assert!(c_dir.join("liblt_abi.a").exists());
    assert!(c_dir.join("liblt_abi.so").exists());

    // Compile and run the consumer against both archives with each available
    // C11 compiler.
    for compiler in &compilers {
        let static_bin = dir.join(format!("consumer_static_{compiler}"));
        let status = Command::new(compiler)
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&dir)
            .arg("-I")
            .arg(&c_dir)
            .arg(&consumer)
            .arg(c_dir.join("liblt_abi.a"))
            .args(["-lm", "-o"])
            .arg(&static_bin)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "consumer failed to compile with liblt_abi.a using {compiler}"
        );
        let status = Command::new(&static_bin).status().unwrap();
        assert!(status.success(), "static consumer ({compiler}) failed");

        let shared_bin = dir.join(format!("consumer_shared_{compiler}"));
        let status = Command::new(compiler)
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&dir)
            .arg("-I")
            .arg(&c_dir)
            .arg(&consumer)
            .arg("-L")
            .arg(&c_dir)
            .args(["-llt_abi", "-lm", "-o"])
            .arg(&shared_bin)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "consumer failed to compile with liblt_abi.so using {compiler}"
        );
        let status = Command::new(&shared_bin)
            .env("LD_LIBRARY_PATH", &c_dir)
            .status()
            .unwrap();
        assert!(status.success(), "shared consumer ({compiler}) failed");
    }

    // The native C package still builds unchanged alongside the ABI artefacts.
    let status = Command::new("make")
        .current_dir(&c_dir)
        .args(["all", "CFLAGS=-std=c11 -O2 -Wall -Wextra -Werror -I."])
        .status()
        .unwrap();
    assert!(status.success(), "make all (native liblt.a) failed");
    assert!(c_dir.join("liblt.a").exists());

    // The native and ABI headers can both be included in one translation unit
    // in either order without name or typedef conflicts, and the ABI consumer
    // still resolves and runs against liblt_abi.a.
    for (index, headers) in [
        "#include \"lt_api.h\"\n#include \"lt_abi.h\"\n",
        "#include \"lt_abi.h\"\n#include \"lt_api.h\"\n",
    ]
    .iter()
    .enumerate()
    {
        let both = dir.join(format!("both_headers_{index}.c"));
        std::fs::write(
            &both,
            format!(
                "{headers}#include <assert.h>\nint main(void) {{\n    int64_t picked = 0;\n    assert(lt_abi_c__abi_pick(7, &picked) == LT_ABI_OK && picked == 7);\n    return 0;\n}}\n"
            ),
        )
        .unwrap();
        for compiler in &compilers {
            let binary = dir.join(format!("both_headers_{index}_{compiler}"));
            let status = Command::new(compiler)
                .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
                .arg(&dir)
                .arg("-I")
                .arg(&c_dir)
                .arg(&both)
                .arg(c_dir.join("liblt_abi.a"))
                .args(["-lm", "-o"])
                .arg(&binary)
                .status()
                .unwrap();
            assert!(
                status.success(),
                "both headers failed to compile with {compiler}"
            );
            let status = Command::new(&binary).status().unwrap();
            assert!(
                status.success(),
                "both headers consumer ({compiler}) failed"
            );
        }
    }
}

#[test]
fn c_abi_test_runner_links_native_and_abi_sources() {
    let dir = temp_dir("test-run");
    let entry = dir.join("abi_test.lt");
    std::fs::write(
        &entry,
        r#"abi_test :: package {
  expect :: use "std"

  Color :: api abi enum {
    Red
    Green(I64)
  }

  Counter :: api abi handle

  Price :: api abi struct {
    amount: Decimal<2, I64>
    label: Utf8
  }

  pick :: api abi (a: I64) -> I64 { a }

  echo :: api abi (s: Utf8) -> Utf8 { s }

  eq_colors :: api abi (a: Color, b: Color) -> Bool { a == b }

  price_echo :: api abi (p: Price) -> Price { p }

  smoke :: test {
    expect.eq(pick(2), 2)
    expect.eq(echo("ok"), "ok")
    expect.eq(eq_colors(Color.Red, Color.Red), true)
  }

  expose { Color, Counter, Price, echo, eq_colors, pick, price_echo }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let output = Command::new(bin())
        .args(["test", "-t", "c", "--run"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("multiple definition"),
        "duplicate symbols in C test build: {stderr}"
    );
    let c_dir = out.join("c");
    assert!(c_dir.join("lt_abi.c").exists());
    assert!(c_dir.join("lt_gen.c").exists());
    let abi_source = emitted(&c_dir, "lt_abi.c");
    let native_source = emitted(&c_dir, "lt_gen.c");
    assert!(abi_source.contains("LtAbiEq_"), "{abi_source}");
    assert!(!abi_source.contains("LtEq_"), "{abi_source}");
    assert!(native_source.contains("LtEq_"), "{native_source}");
    assert!(!native_source.contains("LtAbiEq_"), "{native_source}");
}

#[test]
fn c_abi_unit_payload_operations_compile_and_run() {
    let dir = temp_dir("unit-payload");
    let entry = dir.join("unit_abi.lt");
    std::fs::write(
        &entry,
        r#"unit_abi :: package {
  option, result, utf8 :: use "std"

  helper :: () { }

  opt_probe :: api abi (b: Bool) -> Bool {
    a :: if b { Some(helper()) } else { None }
    d :: a.map((x) => true)
    f :: match a {
      Some(x) => {
        x
        true
      }
      None => false
    }
    r :: if b { Ok(helper()) } else { Err("bad") }
    mr :: r.map((x) => true)
    me :: r.map_err((z) => z.len() > 0)
    c :: option.unwrap_or(a, helper())
    ur :: result.unwrap_or(r, helper())
    e :: a.map((x) => helper())
    mu :: match me {
      Ok(x) => {
        x
        true
      }
      Err(_) => false
    }
    c
    ur
    e
    option.unwrap_or(d, false) && f && result.unwrap_or(mr, false) && mu
  }

  try_probe :: api abi (b: Bool) -> Bool {
    try_opt :: (q: Bool) => {
      o :: if q { Some(helper()) } else { None }
      o?
      Some(helper())
    }
    try_res :: (q: Bool) => {
      inner :: if q { Ok(1) } else { Err(helper()) }
      inner?
      Ok(1)
    }
    option.unwrap_or(try_opt(b), helper())
    result.unwrap_or(try_res(b), 0)
    b
  }

  expose { opt_probe, try_probe }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_c_abi(&entry, &out);
    let c_dir = out.join("c");
    let source = emitted(&c_dir, "lt_abi.c");
    assert!(
        source.contains("\"Some(())\", .len = 8"),
        "Option<Unit> Display length must be 8:\n{source}"
    );

    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_abi.h"
#include <assert.h>
int main(void) {
    bool out = false;
    assert(lt_abi_unit__abi_opt__probe(true, &out) == LT_ABI_OK && out);
    assert(lt_abi_unit__abi_opt__probe(false, &out) == LT_ABI_OK && !out);
    assert(lt_abi_unit__abi_try__probe(true, &out) == LT_ABI_OK && out);
    assert(lt_abi_unit__abi_try__probe(false, &out) == LT_ABI_OK && !out);
    return 0;
}
"#,
    )
    .unwrap();

    for compiler in compilers() {
        let binary = dir.join(format!("unit_consumer_{compiler}"));
        let status = Command::new(compiler)
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&c_dir)
            .arg(c_dir.join("lt_abi.c"))
            .arg(c_dir.join("lt_runtime.c"))
            .arg(c_dir.join("lt_fixed.c"))
            .arg(&consumer)
            .args(["-lm", "-o"])
            .arg(&binary)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "unit-payload ABI consumer failed to compile with {compiler}"
        );
        let status = Command::new(&binary).status().unwrap();
        assert!(
            status.success(),
            "unit-payload ABI consumer ({compiler}) failed"
        );
    }
}
