//! Focused Go regressions for low-level text types and boundary validation.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-go-low-{tag}-{}-{}",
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

fn write_source(dir: &Path) -> PathBuf {
    let entry = dir.join("go_low.lt");
    std::fs::write(
        &entry,
        r#"go_low :: package {
  bytes, dict { Dict }, display, json { JsonNumber }, list { List }, map { Map }, set { Set } :: use "std"
  TextKeys :: api struct {
    ascii: Map<Ascii, I64>
    utf8: Map<Utf8, I64>
    utf16: Map<Utf16, I64>
    utf32: Map<Utf32, I64>
    ascii_set: Set<Ascii>
    utf8_set: Set<Utf8>
    utf16_set: Set<Utf16>
    utf32_set: Set<Utf32>
  }

  echo_dict :: api(trap) (d: Dict<I64>) -> Dict<I64> { d }
  echo_map :: api(trap) (m: Map<Utf16, I64>) -> Map<Utf16, I64> { m }
  echo_set :: api(trap) (s: Set<Utf32>) -> Set<Utf32> { s }
  echo_generic<T> :: api(trap) (value: T) -> T { value }
  parse_num :: api (text: Utf8) -> Option<JsonNumber> { json.number(text) }

  raw_utf16_le :: api (u: Utf16) -> Bytes { bytes.from_utf16_le(u) }
  raw_utf16_be :: api (u: Utf16) -> Bytes { bytes.from_utf16_be(u) }
  opt_utf16_le :: api (u: Utf16) -> Option<Bytes> { u.to_bytes_le() }
  opt_utf16_be :: api (u: Utf16) -> Option<Bytes> { u.to_bytes_be() }

  Box<T> :: struct { value: T }
  show_box :: (b: Box<List<U8>>) -> Utf8 { display.to_string(b) }

  Price :: struct { items: List<U8> }
  to_string :: (p: Price) -> Utf8 { "price" }
  Empty :: struct { }
  Wrap :: struct {
    price: Price
    raw: List<U8>
    empty: Empty
  }
  show_wrap :: (w: Wrap) -> Utf8 { display.to_string(w) }

  E :: enum {
    Raw(List<U8>)
    Next(E)
  }
  show_recursive :: (e: E) -> Utf8 { display.to_string(e) }

  K<T> :: enum {
    Marker(List<U8>)
    Raw(T)
    Next(K<List<T>>)
  }
  show_recursive_generic :: (k: K<U8>) -> Utf8 { display.to_string(k) }

  expose { Box, E, Empty, K, Price, TextKeys, Wrap, echo_dict, echo_generic, echo_map, echo_set, opt_utf16_be, opt_utf16_le, parse_num, raw_utf16_be, raw_utf16_le, show_box, show_recursive, show_recursive_generic, show_wrap }
}
"#,
    )
    .unwrap();
    entry
}

fn build_go(entry: &Path, out: &Path) {
    let status = Command::new(bin())
        .args(["build", "-t", "go"])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "Go build failed");
}

#[test]
fn go_manifest_and_emission_match_hashable_text_keys_and_dict_validation() {
    let dir = temp_dir("manifest");
    let entry = write_source(&dir);
    let out = dir.join("out");
    build_go(&entry, &out);
    let source = std::fs::read_to_string(out.join("go/gen/go_low/go_low.go")).unwrap();

    let field_line = |name: &str| {
        source
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{name} ")))
            .unwrap_or_else(|| panic!("missing field {name}: {source}"))
    };
    assert!(
        field_line("Ascii").contains("map[lt.Ascii]int64"),
        "{source}"
    );
    assert!(field_line("Utf8").contains("map[lt.Utf8]int64"), "{source}");
    assert!(
        field_line("Utf16").contains("lt.Map[lt.Utf16, int64]"),
        "{source}"
    );
    assert!(
        field_line("Utf32").contains("lt.Map[lt.Utf32, int64]"),
        "{source}"
    );
    assert!(
        field_line("AsciiSet").contains("map[lt.Ascii]struct{}"),
        "{source}"
    );
    assert!(
        field_line("Utf8Set").contains("map[lt.Utf8]struct{}"),
        "{source}"
    );
    assert!(
        field_line("Utf16Set").contains("lt.Set[lt.Utf16]"),
        "{source}"
    );
    assert!(
        field_line("Utf32Set").contains("lt.Set[lt.Utf32]"),
        "{source}"
    );
    assert!(!source.contains("map[lt.Utf16]"), "{source}");
    assert!(!source.contains("map[lt.Utf32]"), "{source}");

    let key_validation = source
        .lines()
        .find(|line| line.contains(".Key)"))
        .unwrap_or_else(|| panic!("missing Dict key validation: {source}"));
    assert!(
        key_validation.contains("lt.ValidateUtf8("),
        "{key_validation}\n{source}"
    );
    assert!(!source.contains("lt.ValidateStr("), "{source}");

    let output = Command::new(bin())
        .args(["api", "--target", "go"])
        .arg(&entry)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let manifest: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = manifest["packages"][0]["items"].as_array().unwrap();
    let keys = items
        .iter()
        .find(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| name == "TextKeys" || name.ends_with("_TextKeys"))
        })
        .unwrap();
    let fields: Vec<&str> = keys["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        vec![
            "map[lt.Ascii]int64",
            "map[lt.Utf8]int64",
            "lt.Map[lt.Utf16, int64]",
            "lt.Map[lt.Utf32, int64]",
            "map[lt.Ascii]struct{}",
            "map[lt.Utf8]struct{}",
            "lt.Set[lt.Utf16]",
            "lt.Set[lt.Utf32]",
        ],
        "{manifest}"
    );
}

#[cfg(unix)]
#[test]
fn go_runtime_dict_trap_generic_strings_collections_and_utf16_bytes() {
    let dir = temp_dir("runtime");
    let entry = write_source(&dir);
    let out = dir.join("out");
    build_go(&entry, &out);
    let go_dir = out.join("go");
    let consumer = go_dir.join("cmd/contract/main.go");
    std::fs::create_dir_all(consumer.parent().unwrap()).unwrap();
    std::fs::write(
        &consumer,
        r#"package main

import (
	api "linguatungga/gen/go_low"
	lt "linguatungga/lt"
)

func raises(fn func()) {
	defer func() {
		if recover() == nil {
			panic("expected trap")
		}
	}()
	fn()
}

func bytesEq(a, b []byte) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func main() {
	d := lt.NewDict([]lt.DictEntry[int64]{{Key: lt.Utf8("a\x00b"), Value: 7}})
	out := api.EchoDict(d)
	if out.Get(lt.Utf8("a\x00b")).Values[0].(int64) != 7 {
		panic("dict NUL key")
	}
	bad := lt.NewDict([]lt.DictEntry[int64]{{Key: lt.Utf8([]byte{0xff}), Value: 1}})
	raises(func() { api.EchoDict(bad) })

	m := lt.NewMap[lt.Utf16, int64]().Insert(lt.Utf16{65, 0xD800}, 3)
	mout := api.EchoMap(m)
	if mout.Get(lt.Utf16{65, 0xD800}).Values[0].(int64) != 3 {
		panic("utf16 map fallback")
	}
	s := lt.NewSet[lt.Utf32]().Insert(lt.Utf32{66}).Insert(lt.Utf32{0x1F600}).Insert(lt.Utf32{67})
	sout := api.EchoSet(s)
	if sout.Len() != 3 || !sout.Contains(lt.Utf32{0x1F600}) {
		panic("utf32 set fallback")
	}

	if got := api.EchoGeneric("a\x00b"); got != "a\x00b" {
		panic("generic string NUL")
	}
	if got := api.EchoGeneric(lt.Utf8("a\x00b")); got != lt.Utf8("a\x00b") {
		panic("generic Utf8 NUL")
	}
	raises(func() { api.EchoGeneric("\xff") })
	raises(func() { api.EchoGeneric(lt.JsonNumber("01")) })

	one := lt.Utf16{0xD800}
	le := api.RawUtf16Le(one)
	be := api.RawUtf16Be(one)
	if !bytesEq(le, []byte{0x00, 0xD8}) {
		panic("raw utf16 le")
	}
	if !bytesEq(be, []byte{0xD8, 0x00}) {
		panic("raw utf16 be")
	}
	optLe := api.OptUtf16Le(one)
	if optLe.Tag != "some" || !bytesEq(optLe.Values[0].([]byte), le) {
		panic("opt utf16 le")
	}
	optBe := api.OptUtf16Be(one)
	if optBe.Tag != "some" || !bytesEq(optBe.Values[0].([]byte), be) {
		panic("opt utf16 be")
	}
	if lt.TextToBytes("utf32", "le", lt.Utf32{0xD800}).Tag != "none" {
		panic("utf32 surrogate must be rejected")
	}
	box := api.NewLt_GoLowBox[[]uint8]([]byte{1, 2})
	if got := string(api.Lt_GoLowShowBox(box)); got != "Box(value: List(1, 2))" {
		panic("generic struct display: " + got)
	}
	wrap := api.NewLt_GoLowWrap(
		api.NewLt_GoLowPrice([]byte{9}),
		[]byte{1, 2},
		api.NewLt_GoLowEmpty(),
	)
	if got := string(api.Lt_GoLowShowWrap(wrap)); got != "Wrap(price: price, raw: List(1, 2), empty: Empty)" {
		panic("override/empty struct display: " + got)
	}
	raw := api.Lt_GoLowERaw([]byte{1, 2})
	next := api.Lt_GoLowENext(raw)
	if got := string(api.Lt_GoLowShowRecursive(next)); got != "E.Next(E.Raw(List(1, 2)))" {
		panic("recursive enum display: " + got)
	}
	marked := api.Lt_GoLowKRaw[[]uint8]([]byte{1, 2})
	genericNext := api.Lt_GoLowKNext[uint8](marked)
	if got := string(api.Lt_GoLowShowRecursiveGeneric(genericNext)); got != "K.Next(K.Raw(List(1, 2)))" {
		panic("arg-changing recursive enum display: " + got)
	}
}
"#,
    )
    .unwrap();
    let status = Command::new("go")
        .args(["run", "./cmd/contract"])
        .current_dir(&go_dir)
        .status()
        .unwrap();
    assert!(status.success(), "Go low-level consumer failed");
}
