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

fn has(files: &[EmittedFile], path: &str) -> bool {
    files.iter().any(|file| file.path == Path::new(path))
}

#[test]
fn packages_without_abi_emit_no_abi_files() {
    let src = r#"
plain :: package {
  add :: api (a: I64, b: I64) -> I64 {
    match a + b {
      Ok(v) => v
      Err(_) => 0
    }
  }

  expose { add }
}
"#;
    let files = emit(&[("plain.lt", src)], "plain.lt");
    assert!(!has(&files, "lt_abi.h"));
    assert!(!has(&files, "lt_abi.c"));
    assert!(!has(&files, "lt_abi_layout.json"));
    let makefile = find(&files, "Makefile");
    assert!(makefile.contains("all: liblt.a"), "{makefile}");
    assert!(!makefile.contains("liblt_abi"), "{makefile}");
}

#[test]
fn abi_header_is_self_contained_and_lowers_procedures() {
    let src = r#"
demo :: package {
  Counter :: api abi handle

  Price :: api abi struct {
    amount: Decimal<2, I64>
    label: Utf8
  }

  Color :: api abi enum {
    Red
    Green(I64)
  }

  Callback :: api abi struct {
    f: (I64) -> I64
    maybe: Option<(I64) -> I64>
  }

  pick :: api abi (a: I64) -> I64 { a }

  ping :: api abi () { }

  echo :: api abi (s: Utf8) -> Utf8 { s }

  checked_add :: api abi (a: I64, b: I64) -> Result<I64, NumError> { a + b }

  some_text :: api abi (s: Utf8) -> Option<Utf8> { Some(s) }

  none_text :: api abi () -> Option<Utf8> { None }

  split :: api abi (x: Bool, s: Utf8) -> Result<Utf8, Utf8> {
    if x { Ok(s) } else { Err(s) }
  }

  some_handle :: api abi (h: Counter) -> Option<Counter> { Some(h) }

  none_handle :: api abi () -> Option<Counter> { None }

  color_code :: api abi (c: Color) -> Option<I64> {
    match c {
      Color.Red => Some(0)
      Color.Green(n) => Some(n)
    }
  }

  apply_cb :: api abi (c: Callback, x: I64) -> I64 { c.f(x) }

  call_opt :: api abi (f: Option<(I64) -> I64>, x: I64) -> I64 {
    match f {
      Some(g) => g(x)
      None => 0
    }
  }

  price_echo :: api abi (p: Price) -> Price { p }

  expose { Callback, Color, Counter, Price, apply_cb, call_opt, checked_add, color_code, echo, none_handle, none_text, pick, ping, price_echo, some_handle, some_text, split }
}
"#;
    let files = emit(&[("demo.lt", src)], "demo.lt");
    assert!(has(&files, "lt_abi.h"));
    assert!(has(&files, "lt_abi.c"));
    assert!(has(&files, "lt_abi_layout.json"));
    assert!(has(&files, "lt_api.h"));
    assert!(has(&files, "lt_gen.c"));

    let header = find(&files, "lt_abi.h");
    assert!(header.contains("#ifndef LT_ABI_H"), "{header}");
    assert!(!header.contains("lt_runtime.h"), "{header}");
    assert!(!header.contains("lt_core.h"), "{header}");
    let includes: Vec<&str> = header
        .lines()
        .filter(|line| line.trim_start().starts_with("#include"))
        .collect();
    assert_eq!(
        includes,
        vec![
            "#include <stdbool.h>",
            "#include <stddef.h>",
            "#include <stdint.h>",
        ],
        "{header}"
    );
    assert!(header.contains("#define LT_ABI_VERSION 1u"), "{header}");
    assert!(
        header.contains("uint32_t lt_abi_version(void);"),
        "{header}"
    );
    assert!(header.contains("typedef int32_t lt_status;"), "{header}");
    assert!(
        header.contains("#define LT_ABI_OK ((lt_status)0)"),
        "{header}"
    );
    assert!(
        header.contains("#define LT_ABI_NONE ((lt_status)1)"),
        "{header}"
    );
    assert!(
        header.contains("#define LT_ABI_ERR ((lt_status)1)"),
        "{header}"
    );
    for error in [
        "LT_ABI_ERR_INVALID_UTF8",
        "LT_ABI_ERR_INVALID_ASCII",
        "LT_ABI_ERR_INVALID_UTF32",
        "LT_ABI_ERR_INVALID_JSON_NUMBER",
        "LT_ABI_ERR_INVALID_BOOL",
        "LT_ABI_ERR_INVALID_TAG",
        "LT_ABI_ERR_INVALID_POINTER",
        "LT_ABI_ERR_INVALID_DECIMAL",
        "LT_ABI_ERR_INVALID_HANDLE",
        "LT_ABI_ERR_INVALID_FNPTR",
        "LT_ABI_ERR_OUT_OF_MEMORY",
    ] {
        assert!(header.contains(error), "missing {error}: {header}");
    }
    assert!(header.contains("typedef struct lt_ctx lt_ctx;"), "{header}");
    assert!(header.contains("lt_ctx *lt_ctx_new(void);"), "{header}");
    assert!(
        header.contains("void lt_ctx_reset(lt_ctx *ctx);"),
        "{header}"
    );
    assert!(
        header.contains("void lt_ctx_free(lt_ctx *ctx);"),
        "{header}"
    );

    // Public stable type names and explicit tagged Option/Result structs,
    // including Option<handle> and Option<fnptr>.
    assert!(
        header.contains("typedef void * lt_abi_demo_Counter;"),
        "{header}"
    );
    assert!(header.contains("struct lt_abi_demo_Price {"), "{header}");
    assert!(header.contains("struct lt_abi_demo_Color {"), "{header}");
    assert!(
        header.contains(
            "struct lt_abi_o_h_demo_Counter { uint8_t tag; uint8_t _pad[7]; lt_abi_demo_Counter value; };"
        ),
        "{header}"
    );
    assert!(
        header.contains("struct lt_abi_o_fp_i64_i64 { uint8_t tag; uint8_t _pad[7]; lt_abi_fp_i64_i64 value; };"),
        "{header}"
    );
    assert!(header.contains("lt_num_error"), "{header}");
    assert!(header.contains("lt_decimal_2_i64"), "{header}");
    assert!(!header.contains("struct Lt_"), "{header}");
    assert!(!header.contains("struct demo_"), "{header}");

    // Procedure lowering.
    assert!(
        header.contains("lt_status lt_abi_demo_pick(int64_t l_a, int64_t *out);"),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_ping(void);"),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_echo(lt_utf8 l_s, lt_utf8 *out, lt_ctx *ctx);"),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_checked__add(int64_t l_a, int64_t l_b, int64_t *out_ok, lt_num_error *out_err);"),
        "{header}"
    );
    assert!(
        header
            .contains("lt_status lt_abi_demo_some__text(lt_utf8 l_s, lt_utf8 *out, lt_ctx *ctx);"),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_none__text(lt_utf8 *out, lt_ctx *ctx);"),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_split(bool l_x, lt_utf8 l_s, lt_utf8 *out_ok, lt_utf8 *out_err, lt_ctx *ctx);"),
        "{header}"
    );
    assert!(
        header.contains(
            "lt_status lt_abi_demo_some__handle(lt_abi_demo_Counter l_h, lt_abi_demo_Counter *out);"
        ),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_none__handle(lt_abi_demo_Counter *out);"),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_color__code(lt_abi_demo_Color l_c, int64_t *out);"),
        "{header}"
    );
    assert!(
        header.contains(
            "lt_status lt_abi_demo_apply__cb(lt_abi_demo_Callback l_c, int64_t l_x, int64_t *out);"
        ),
        "{header}"
    );
    assert!(
        header.contains(
            "lt_status lt_abi_demo_call__opt(lt_abi_o_fp_i64_i64 l_f, int64_t l_x, int64_t *out);"
        ),
        "{header}"
    );
    assert!(
        header.contains("lt_status lt_abi_demo_price__echo(lt_abi_demo_Price l_p, lt_abi_demo_Price *out, lt_ctx *ctx);"),
        "{header}"
    );

    let source = find(&files, "lt_abi.c");
    assert!(source.contains("#include \"lt_abi.h\""), "{source}");
    assert!(source.contains("#include \"lt_runtime.h\""), "{source}");
    assert!(!source.contains("#include \"lt_api.h\""), "{source}");
    assert!(
        source.contains("uint32_t lt_abi_version(void) {"),
        "{source}"
    );
    assert!(source.contains("lt_ctx *lt_ctx_new(void) {"), "{source}");
    assert!(source.contains("LtAbiImpl_demo_pick("), "{source}");
    assert!(source.contains("lt_abi_check_utf8("), "{source}");
    assert!(source.contains("setjmp(oom_env) != 0"), "{source}");
    assert!(
        source.contains("return LT_ABI_ERR_OUT_OF_MEMORY;"),
        "{source}"
    );
    assert!(source.contains("lt_alloc_set_jmp("), "{source}");
    assert!(
        source.contains("if (!lt_utf8_valid(*value)) return LT_ABI_ERR_INVALID_UTF8;"),
        "{source}"
    );
    assert!(
        source.contains("return LT_ABI_ERR_INVALID_TAG;"),
        "{source}"
    );
    assert!(!source.contains("LtEq_"), "{source}");
    assert!(!source.contains("LtCmp_"), "{source}");
    assert!(!source.contains("LtDisp_"), "{source}");
    assert!(source.contains("LtAbiEq_"), "{source}");
    assert!(source.contains("LtAbiCmp_"), "{source}");
    assert!(source.contains("LtAbiDisp_"), "{source}");
    assert!(source.contains("LtAbiEq_n_demo_Price("), "{source}");
    assert!(!source.contains("lt_validate_utf8("), "{source}");
    assert!(!source.contains("_boundary("), "{source}");

    let makefile = find(&files, "Makefile");
    assert!(makefile.contains("all: liblt.a"), "{makefile}");
    assert!(makefile.contains("liblt_abi.a:"), "{makefile}");
    assert!(makefile.contains("liblt_abi.so:"), "{makefile}");
    assert!(
        makefile.contains("-Wl,-soname,liblt_abi.so.1"),
        "{makefile}"
    );
    assert!(makefile.contains("-lm"), "{makefile}");
    assert!(makefile.contains("lt_abi.o"), "{makefile}");
    assert!(makefile.contains("liblt_abi.a liblt_abi.so"), "{makefile}");

    let layout = find(&files, "lt_abi_layout.json");
    assert!(layout.contains("\"abi_version\": 1"), "{layout}");
    assert!(
        layout.contains("\"name\": \"lt_abi_demo_Price\""),
        "{layout}"
    );
    assert!(
        layout.contains("\"name\": \"lt_abi_demo_Color\""),
        "{layout}"
    );
    assert!(
        layout.contains("\"name\": \"lt_abi_o_h_demo_Counter\""),
        "{layout}"
    );
    assert!(
        layout.contains("\"name\": \"lt_abi_o_fp_i64_i64\""),
        "{layout}"
    );
    assert!(
        layout.contains("\"name\": \"lt_abi_r_utf8_utf8\""),
        "{layout}"
    );

    // Re-emitting the same program is deterministic.
    let again = emit(&[("demo.lt", src)], "demo.lt");
    for path in ["lt_abi.h", "lt_abi.c", "lt_abi_layout.json"] {
        assert_eq!(find(&files, path), find(&again, path), "{path}");
    }
}

#[test]
fn abi_json_helpers_and_unit_meta_are_isolated_and_valid() {
    let src = r#"
demo :: package {
  json :: use "std"

  roundtrip :: api abi (s: Utf8) -> Utf8 {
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

  expose { roundtrip, same_opt }
}
"#;
    let files = emit(&[("demo.lt", src)], "demo.lt");
    let source = find(&files, "lt_abi.c");
    assert!(source.contains("LtAbiJson_parse("), "{source}");
    assert!(source.contains("LtAbiJson_stringify("), "{source}");
    assert!(!source.contains("LtJson_parse("), "{source}");
    assert!(!source.contains("LtJson_stringify("), "{source}");
    assert!(source.contains("LtAbiImpl_demo_roundtrip("), "{source}");
    assert!(!source.contains("lt_abi_impl_demo_roundtrip("), "{source}");
    assert!(!source.contains("(a.value, b.value)"), "{source}");
    let makefile = find(&files, "Makefile");
    for line in makefile
        .lines()
        .filter(|line| line.starts_with("liblt_abi"))
    {
        assert!(!line.contains("lt_json.c"), "{makefile}");
        assert!(!line.contains("lt_json.o"), "{makefile}");
    }
}
