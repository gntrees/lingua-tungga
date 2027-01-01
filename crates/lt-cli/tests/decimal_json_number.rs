//! Phase 3: fixed-scale Decimal and JsonNumber manifest mappings and emission.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-p3-{tag}-{}-{}",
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

const SOURCE: &str = r#"boundary :: package {
  json { JsonNumber } :: use "std"
  Quote :: api struct {
    amount: Decimal<2>
    cents: Decimal<2, I64>
    raw: JsonNumber
  }
  parse_num :: api (text: Utf8) -> Option<JsonNumber> { json.number(text) }
  add :: api (q: Quote) -> Result<Decimal<2>, NumError> { q.amount + 0.01 }
  cents :: api (q: Quote) -> Result<Decimal<2, I64>, NumError> { q.cents + 0.01 }

  expose { Quote, add, cents, parse_num }
}
"#;

fn manifest(entry: &Path, target: &str) -> serde_json::Value {
    let output = Command::new(bin())
        .args(["api", "--target", target])
        .arg(entry)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn build(target: &str, entry: &Path, out: &Path) {
    let status = Command::new(bin())
        .args(["build", "-t", target])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "build failed for {target}");
}

fn read(out: &Path, relative: &str) -> String {
    std::fs::read_to_string(out.join(relative)).unwrap()
}

#[test]
fn manifest_and_emitted_mappings_for_decimal_and_json_number() {
    let dir = temp_dir("mapping");
    let entry = dir.join("boundary.lt");
    std::fs::write(&entry, SOURCE).unwrap();
    let out = dir.join("out");

    let cases = [
        ("ts", ["bigint", "bigint", "lt.JsonNumber"], "lt.JsonNumber"),
        ("py", ["int", "int", "_lt.JsonNumber"], "_lt.JsonNumber"),
        (
            "go",
            ["lt.Decimal2I128", "lt.Decimal2I64", "lt.JsonNumber"],
            "lt.Variant",
        ),
        (
            "c",
            ["lt_decimal_2_i128", "lt_decimal_2_i64", "lt_json_number"],
            "Lt_o_jn",
        ),
        (
            "rs",
            [
                "crate::lt::Decimal<2, i128>",
                "crate::lt::Decimal<2, i64>",
                "crate::lt::JsonNumber",
            ],
            "crate::lt::JsonNumber",
        ),
    ];
    for (target, fields, raw) in cases {
        let value = manifest(&entry, target);
        let items = value["packages"][0]["items"].as_array().unwrap();
        let quote = items
            .iter()
            .find(|item| item["name"].as_str().unwrap().ends_with("Quote"))
            .unwrap();
        let got: Vec<&str> = quote["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["type"].as_str().unwrap())
            .collect();
        assert_eq!(got, fields, "{target}");
        let parse = items
            .iter()
            .find(|item| {
                let name = item["name"].as_str().unwrap().to_lowercase();
                name.ends_with("parse_num")
                    || name.ends_with("parse__num")
                    || name.ends_with("parsenum")
            })
            .unwrap();
        assert!(
            parse["ret"].as_str().unwrap().contains(raw),
            "{target}: {}",
            parse["ret"]
        );

        build(target, &entry, &out);
        match target {
            "ts" => {
                let source = read(&out, "ts/src/boundary.ts");
                assert!(source.contains("amount: bigint"));
                assert!(source.contains("raw: lt.JsonNumber"));
                assert!(out.join("ts/_lingua_rt/json_number.ts").is_file());
                assert!(out.join("ts/_lingua_rt/decimal.ts").is_file());
            }
            "py" => {
                let source = read(&out, "py/gen/boundary.py");
                assert!(source.contains("amount: int"));
                assert!(source.contains("raw: _lt.JsonNumber"));
                assert!(out.join("py/lt_runtime/json_number.py").is_file());
            }
            "go" => {
                let source = read(&out, "go/gen/boundary/boundary.go");
                assert!(source.contains("Amount lt.Decimal2I128"));
                assert!(source.contains("Raw") && source.contains("lt.JsonNumber"));
                assert!(out.join("go/lt/decimal_fixed.go").is_file());
                assert!(out.join("go/lt/json_number.go").is_file());
            }
            "c" => {
                let source = read(&out, "c/lt_api.h");
                assert!(source.contains("lt_decimal_2_i128 amount;"));
                assert!(source.contains("lt_json_number raw;"));
                assert!(out.join("c/lt_json_number.h").is_file());
            }
            "rs" => {
                let source = read(&out, "rs/src/lib.rs");
                assert!(source.contains("crate::lt::Decimal<2, i128>"));
                assert!(source.contains("crate::lt::JsonNumber"));
            }
            _ => unreachable!(),
        }
    }
}
