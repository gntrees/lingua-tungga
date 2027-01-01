//! `api abi` declarations stay visible in the `lt api` contract metadata:
//! each ABI item carries `"abi": true`, the manifest records `"abi_version": 1`,
//! and non-C targets still emit the ordinary native `api` source surface.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-abi-{tag}-{}-{}",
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

const SOURCE: &str = r#"abi_surface :: package {
  Book :: api abi struct {
    title: Utf8
    pages: I64
  }

  Genre :: api abi enum {
    Fiction
    Reference(I64)
  }

  Store :: api abi handle

  parse :: api abi (s: Utf8) -> Option<Book> {
    None
  }

  label :: api (b: Book) -> Genre {
    Genre.Fiction
  }

  expose { Book, Genre, Store, label, parse }
}
"#;

fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(tag);
    let entry = dir.join("abi_surface.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    (dir, entry)
}

fn manifest(entry: &Path, target: Option<&str>) -> serde_json::Value {
    let mut command = Command::new(bin());
    command.arg("api");
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    let output = command.arg(entry).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn build(entry: &Path, target: &str, out: &Path) {
    let output = Command::new(bin())
        .args(["build", "-t", target])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "build failed for {target}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn item<'a>(items: &'a [serde_json::Value], kind: &str, name: &str) -> &'a serde_json::Value {
    items
        .iter()
        .find(|item| item["kind"] == kind && item["name"] == name)
        .unwrap_or_else(|| panic!("missing {kind} item {name} in {items:?}"))
}

#[test]
fn abi_manifest_marks_abi_items_for_default_and_all_targets() {
    let (_dir, entry) = fixture("manifest");
    let cases = [
        (None, ["Book", "Genre", "Store", "parse", "label"]),
        (Some("ts"), ["Book", "Genre", "Store", "parse", "label"]),
        (Some("py"), ["Book", "Genre", "Store", "parse", "label"]),
        (Some("go"), ["Book", "Genre", "Store", "Parse", "Label"]),
        (Some("rs"), ["Book", "Genre", "Store", "parse", "label"]),
    ];
    for (target, [book, genre, store, parse, label]) in cases {
        let value = manifest(&entry, target);
        assert_eq!(value["abi_version"], 1, "{target:?}: {value}");
        let items = value["packages"][0]["items"].as_array().unwrap();

        let book = item(items, "struct", book);
        let genre = item(items, "enum", genre);
        let store = item(items, "handle", store);
        let parse = item(items, "fn", parse);
        let label = item(items, "fn", label);
        for abi_item in [book, genre, store, parse] {
            assert_eq!(abi_item["abi"], true, "{target:?}: {abi_item}");
        }
        assert!(
            label.get("abi").is_none(),
            "{target:?}: native item must omit `abi`: {label}"
        );
    }
}

#[test]
fn c_manifest_uses_abi_namespaced_names_with_abi_flag() {
    let (_dir, entry) = fixture("c-manifest");
    let value = manifest(&entry, Some("c"));
    assert_eq!(value["abi_version"], 1, "{value}");
    let items = value["packages"][0]["items"].as_array().unwrap();

    let book = item(items, "struct", "lt_abi_abi__surface_Book");
    assert_eq!(book["abi"], true, "{book}");
    assert_eq!(book["fields"][0]["name"], "title");
    assert_eq!(book["fields"][0]["type"], "lt_utf8");
    assert_eq!(book["fields"][1]["type"], "int64_t");

    let genre = item(items, "enum", "lt_abi_abi__surface_Genre");
    assert_eq!(genre["abi"], true, "{genre}");
    assert_eq!(genre["variants"][0]["name"], "Fiction");
    assert_eq!(genre["variants"][1]["payload"][0], "int64_t");

    let store = item(items, "handle", "lt_abi_abi__surface_Store");
    assert_eq!(store["abi"], true, "{store}");

    let parse = item(items, "fn", "lt_abi_abi__surface_parse");
    assert_eq!(parse["abi"], true, "{parse}");
    assert_eq!(parse["params"][0]["name"], "l_s");
    assert_eq!(parse["params"][0]["type"], "lt_utf8");
    assert_eq!(parse["ret"], "lt_abi_o_n_abi__surface_Book");

    // Non-ABI C declarations keep their native names and type spellings.
    let label = item(items, "fn", "abi__surface_label");
    assert!(
        label.get("abi").is_none(),
        "native C item must omit `abi`: {label}"
    );
    assert_eq!(label["params"][0]["type"], "abi__surface_Book");
    assert_eq!(label["ret"], "abi__surface_Genre");
}

#[test]
fn c_manifest_abi_types_match_the_emitted_abi_header() {
    let dir = temp_dir("c-abi-manifest");
    let entry = dir.join("abi_types.lt");
    std::fs::write(
        &entry,
        r#"abi_types :: package {
  Counter :: api abi handle

  Color :: api abi enum {
    Red
    Green(I64, Bool)
  }

  Boxed :: api abi struct {
    counter: Counter
    maybe_counter: Option<Counter>
    color: Color
    pair: Result<Counter, NumError>
  }

  with_counter :: api abi (c: Counter) -> Option<Counter> { Some(c) }
  make_state :: api abi () -> Result<Boxed, NumError> { Err(NumError.Overflow) }
  keep_num_error :: api abi (error: NumError) -> NumError { error }

  expose { Boxed, Color, Counter, keep_num_error, make_state, with_counter }
}
"#,
    )
    .unwrap();
    let value = manifest(&entry, Some("c"));
    let items = value["packages"][0]["items"].as_array().unwrap();

    let boxed = item(items, "struct", "lt_abi_abi__types_Boxed");
    assert_eq!(boxed["abi"], true, "{boxed}");
    let fields: Vec<(&str, &str)> = boxed["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap(),
                field["type"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        fields,
        vec![
            ("counter", "lt_abi_abi__types_Counter"),
            ("maybe_counter", "lt_abi_o_h_abi__types_Counter"),
            ("color", "lt_abi_abi__types_Color"),
            ("pair", "lt_abi_r_h_abi__types_Counter_n_value_NumError"),
        ],
        "{boxed}"
    );

    let with_counter = item(items, "fn", "lt_abi_abi__types_with__counter");
    assert_eq!(with_counter["abi"], true, "{with_counter}");
    assert_eq!(
        with_counter["params"][0]["type"],
        "lt_abi_abi__types_Counter"
    );
    assert_eq!(with_counter["ret"], "lt_abi_o_h_abi__types_Counter");

    let make_state = item(items, "fn", "lt_abi_abi__types_make__state");
    assert_eq!(make_state["abi"], true, "{make_state}");
    assert_eq!(
        make_state["ret"],
        "lt_abi_r_n_abi__types_Boxed_n_value_NumError"
    );

    let keep_num_error = item(items, "fn", "lt_abi_abi__types_keep__num__error");
    assert_eq!(keep_num_error["abi"], true, "{keep_num_error}");
    assert_eq!(keep_num_error["params"][0]["type"], "lt_num_error");
    assert_eq!(keep_num_error["ret"], "lt_num_error");

    // Every ABI type/handle/procedure name in the manifest must exist in the
    // emitted self-contained header.
    let out = dir.join("out");
    build(&entry, "c", &out);
    let header = std::fs::read_to_string(out.join("c/lt_abi.h")).unwrap();
    for name in [
        "lt_abi_abi__types_Counter",
        "lt_abi_abi__types_Boxed",
        "lt_abi_abi__types_Color",
        "lt_abi_o_h_abi__types_Counter",
        "lt_abi_r_h_abi__types_Counter_n_value_NumError",
        "lt_abi_r_n_abi__types_Boxed_n_value_NumError",
        "lt_abi_abi__types_with__counter",
        "lt_abi_abi__types_make__state",
        "lt_num_error",
    ] {
        assert!(
            header.contains(name),
            "ABI header missing manifest name {name}:\n{header}"
        );
    }
}

#[test]
fn non_abi_manifest_keeps_its_existing_shape() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = root.join("tests/surface/shop.lt");
    let value = manifest(&entry, None);
    assert!(value.get("abi_version").is_none(), "{value}");
    let items = value["packages"][0]["items"].as_array().unwrap();
    for item in items {
        assert!(
            item.get("abi").is_none(),
            "non-abi manifest item must not carry `abi`: {item}"
        );
    }
    let golden = std::fs::read_to_string(root.join("tests/surface/api.json")).unwrap();
    assert_eq!(
        format!("{}\n", serde_json::to_string_pretty(&value).unwrap()),
        golden,
        "non-abi manifest drifted from the golden"
    );
}

#[test]
fn abi_source_builds_on_non_c_targets_with_contract_names() {
    let (_dir, entry) = fixture("build");
    let out = temp_dir("build-out");
    let targets = [
        (
            "ts",
            "ts/src/abi_surface.ts",
            &[
                "export class Book",
                "export type Store",
                "export type Genre =",
                "export function parse(",
            ][..],
        ),
        (
            "py",
            "py/gen/abi_surface.py",
            &["class Book", "Store = object", "class Genre", "def parse("][..],
        ),
        (
            "go",
            "go/gen/abi_surface/abi_surface.go",
            &[
                "type Book struct",
                "type Store =",
                "func GenreReference",
                "func Parse(",
            ][..],
        ),
        (
            "rs",
            "rs/src/lib.rs",
            &[
                "pub struct Book",
                "pub type Store",
                "pub enum Genre",
                "pub fn parse(",
            ][..],
        ),
    ];
    for (target, relative, markers) in targets {
        let target_out = out.join(target);
        build(&entry, target, &target_out);
        let source = std::fs::read_to_string(target_out.join(relative)).unwrap();
        for marker in markers {
            assert!(
                source.contains(marker),
                "{target} output missing {marker:?}:\n{source}"
            );
        }
    }
}

#[test]
fn check_accepts_abi_source() {
    let (_dir, entry) = fixture("check");
    let output = Command::new(bin())
        .arg("check")
        .arg(&entry)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
