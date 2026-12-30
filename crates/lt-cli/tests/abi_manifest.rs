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
  export api abi Book :: struct {
    title: Utf8
    pages: I64
  }

  export api abi Genre :: enum {
    Fiction
    Reference(I64)
  }

  export api abi Store :: handle

  export api abi parse :: (s: Utf8) -> Option<Book> {
    None
  }

  export api label :: (b: Book) -> Genre {
    Genre.Fiction
  }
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
fn c_manifest_uses_package_mangled_names_with_abi_flag() {
    let (_dir, entry) = fixture("c-manifest");
    let value = manifest(&entry, Some("c"));
    assert_eq!(value["abi_version"], 1, "{value}");
    let items = value["packages"][0]["items"].as_array().unwrap();

    assert_eq!(item(items, "struct", "abi_surface_Book")["abi"], true);
    assert_eq!(item(items, "enum", "abi_surface_Genre")["abi"], true);
    assert_eq!(item(items, "handle", "abi_surface_Store")["abi"], true);
    assert_eq!(item(items, "fn", "abi_surface_parse")["abi"], true);
    let label = item(items, "fn", "abi_surface_label");
    assert!(
        label.get("abi").is_none(),
        "native C item must omit `abi`: {label}"
    );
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
