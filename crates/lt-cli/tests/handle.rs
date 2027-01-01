//! End-to-end regression coverage for Lingua Tungga handles crossing the
//! `api` boundary: the manifest contract, C header parity, and target smoke
//! compilation for struct fields with `Handle` and `Option<Handle>`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = format!(
        "lt-handle-{tag}-{}-{}",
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

const SOURCE: &str = r#"session :: package {
  Session :: api handle
  Holder :: api struct {
    store: Session
    maybe: Option<Session>
  }
  describe :: api (s: Option<Session>, label: (Session) -> Utf8) -> Utf8 {
    match s {
      None => "no session"
      Some(active) => label(active)
    }
  }
  choose :: api (a: Option<Session>, b: Option<Session>) -> Option<Session> {
    match a { Some(_) => a  None => b }
  }
  get :: api (h: Holder) -> Option<Session> { h.maybe }

  expose { Holder, Session, choose, describe, get }
}
"#;

fn fixture(tag: &str) -> (PathBuf, PathBuf) {
    let dir = temp_dir(tag);
    let entry = dir.join("session.lt");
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
    let status = Command::new(bin())
        .args(["build", "-t", target])
        .arg(entry)
        .arg("--out")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "build failed for {target}");
}

fn emitted(out: &Path, relative: &str) -> String {
    std::fs::read_to_string(out.join(relative)).unwrap()
}

#[test]
fn handle_api_manifest_matches_settled_target_types() {
    let (_dir, entry) = fixture("manifest");

    struct Case {
        target: Option<&'static str>,
        handle_item: &'static str,
        holder_item: &'static str,
        describe_item: &'static str,
        choose_item: &'static str,
        get_item: &'static str,
        handle_ty: &'static str,
        option_ty: &'static str,
        holder_ty: &'static str,
        label_ty: &'static str,
        utf8_ty: &'static str,
        store_field: &'static str,
        maybe_field: &'static str,
    }

    let cases = [
        Case {
            target: None,
            handle_item: "Session",
            holder_item: "Holder",
            describe_item: "describe",
            choose_item: "choose",
            get_item: "get",
            handle_ty: "handle(Session)",
            option_ty: "Option<handle(Session)>",
            holder_ty: "Holder",
            label_ty: "(handle(Session)) -> Utf8",
            utf8_ty: "Utf8",
            store_field: "store",
            maybe_field: "maybe",
        },
        Case {
            target: Some("c"),
            handle_item: "session_Session",
            holder_item: "session_Holder",
            describe_item: "session_describe",
            choose_item: "session_choose",
            get_item: "session_get",
            handle_ty: "void *",
            option_ty: "void *",
            holder_ty: "session_Holder",
            label_ty: "Lt_fp_h_0_Session_utf8",
            utf8_ty: "lt_utf8",
            store_field: "store",
            maybe_field: "maybe",
        },
        Case {
            target: Some("rs"),
            handle_item: "Session",
            holder_item: "Holder",
            describe_item: "describe",
            choose_item: "choose",
            get_item: "get",
            handle_ty: "*mut core::ffi::c_void",
            option_ty: "Option<*mut core::ffi::c_void>",
            holder_ty: "Holder",
            label_ty: "fn(*mut core::ffi::c_void) -> crate::lt::Utf8",
            utf8_ty: "crate::lt::Utf8",
            store_field: "store",
            maybe_field: "maybe",
        },
        Case {
            target: Some("ts"),
            handle_item: "Session",
            holder_item: "Holder",
            describe_item: "describe",
            choose_item: "choose",
            get_item: "get",
            handle_ty: "unknown",
            option_ty: "lt.Opt<unknown>",
            holder_ty: "Holder",
            label_ty: "(param0: unknown) => string",
            utf8_ty: "string",
            store_field: "store",
            maybe_field: "maybe",
        },
        Case {
            target: Some("py"),
            handle_item: "Session",
            holder_item: "Holder",
            describe_item: "describe",
            choose_item: "choose",
            get_item: "get",
            handle_ty: "object",
            option_ty: "_lt.Opt[object]",
            holder_ty: "Holder",
            label_ty: "Callable[[object], str]",
            utf8_ty: "str",
            store_field: "store",
            maybe_field: "maybe",
        },
        Case {
            target: Some("go"),
            handle_item: "Session",
            holder_item: "Holder",
            describe_item: "Describe",
            choose_item: "Choose",
            get_item: "Get",
            handle_ty: "any",
            option_ty: "lt.Variant",
            holder_ty: "Holder",
            label_ty: "func(any) lt.Utf8",
            utf8_ty: "lt.Utf8",
            store_field: "Store",
            maybe_field: "Maybe",
        },
    ];

    for case in cases {
        let value = manifest(&entry, case.target);
        if let Some(target) = case.target {
            assert_eq!(value["target"], target);
        }
        let items = value["packages"][0]["items"].as_array().unwrap();

        let handle = items
            .iter()
            .find(|item| item["kind"] == "handle")
            .unwrap_or_else(|| panic!("missing handle item for {:?}: {value}", case.target));
        let handle_name = handle["name"].as_str().unwrap();
        assert!(!handle_name.is_empty(), "{value}");
        assert_eq!(
            handle["name"], case.handle_item,
            "{:?}: {value}",
            case.target
        );

        let holder = items
            .iter()
            .find(|item| item["kind"] == "struct" && item["name"] == case.holder_item)
            .unwrap_or_else(|| panic!("missing Holder for {:?}: {value}", case.target));
        let fields = holder["fields"].as_array().unwrap();
        assert_eq!(fields.len(), 2, "{:?}: {value}", case.target);
        assert_eq!(
            fields[0]["name"], case.store_field,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(
            fields[0]["type"], case.handle_ty,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(
            fields[1]["name"], case.maybe_field,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(
            fields[1]["type"], case.option_ty,
            "{:?}: {value}",
            case.target
        );

        let describe = items
            .iter()
            .find(|item| item["kind"] == "fn" && item["name"] == case.describe_item)
            .unwrap_or_else(|| panic!("missing describe for {:?}: {value}", case.target));
        let params = describe["params"].as_array().unwrap();
        assert_eq!(params.len(), 2, "{:?}: {value}", case.target);
        assert_eq!(
            params[0]["type"], case.option_ty,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(
            params[1]["type"], case.label_ty,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(describe["ret"], case.utf8_ty, "{:?}: {value}", case.target);

        let choose = items
            .iter()
            .find(|item| item["kind"] == "fn" && item["name"] == case.choose_item)
            .unwrap_or_else(|| panic!("missing choose for {:?}: {value}", case.target));
        let params = choose["params"].as_array().unwrap();
        assert_eq!(params.len(), 2, "{:?}: {value}", case.target);
        assert_eq!(
            params[0]["type"], case.option_ty,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(
            params[1]["type"], case.option_ty,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(choose["ret"], case.option_ty, "{:?}: {value}", case.target);

        let get = items
            .iter()
            .find(|item| item["kind"] == "fn" && item["name"] == case.get_item)
            .unwrap_or_else(|| panic!("missing get for {:?}: {value}", case.target));
        let params = get["params"].as_array().unwrap();
        assert_eq!(params.len(), 1, "{:?}: {value}", case.target);
        assert_eq!(
            params[0]["type"], case.holder_ty,
            "{:?}: {value}",
            case.target
        );
        assert_eq!(get["ret"], case.option_ty, "{:?}: {value}", case.target);
    }
}

#[cfg(unix)]
#[test]
fn c_handle_header_omits_meta_and_consumer_runs() {
    let (dir, entry) = fixture("c");
    let out = dir.join("out");
    build(&entry, "c", &out);

    let header = emitted(&out, "c/lt_api.h");
    assert!(
        header
            .lines()
            .any(|line| line.trim() == "typedef void * session_Session;"),
        "C header should expose the package-mangled handle alias:\n{header}"
    );
    for prefix in ["LtEq_", "LtCmp_", "LtDisp_"] {
        assert!(
            !header.contains(&format!("{prefix}h_")),
            "C header still declares handle {prefix} metadata:\n{header}"
        );
        assert!(
            !header.contains(&format!("{prefix}o_h_")),
            "C header still declares optional handle {prefix} metadata:\n{header}"
        );
        assert!(
            !header
                .lines()
                .any(|line| line.contains(prefix) && line.contains("Holder")),
            "C header still declares handle-containing struct {prefix} metadata:\n{header}"
        );
    }

    let start = header
        .find("struct session_Holder {")
        .unwrap_or_else(|| panic!("missing session_Holder definition:\n{header}"));
    let end = start + header[start..].find("};").unwrap();
    let holder_block = &header[start..end];
    assert!(
        holder_block
            .lines()
            .any(|line| line.trim() == "void * store;"),
        "session_Holder store is not a bare handle pointer:\n{header}"
    );
    assert!(
        holder_block
            .lines()
            .any(|line| line.trim() == "void * maybe;"),
        "session_Holder maybe is not a nullable handle pointer:\n{header}"
    );
    assert!(
        header
            .lines()
            .any(|line| line.trim() == "void * session_get(session_Holder l_h);"),
        "session_get does not return a nullable handle pointer:\n{header}"
    );

    let consumer = dir.join("consumer.c");
    std::fs::write(
        &consumer,
        r#"#include "lt_api.h"
#include <assert.h>
#include <string.h>

struct Session { int64_t id; };

static int calls = 0;

static lt_utf8 label_cb(void *p) {
    struct Session *s = (struct Session *)p;
    calls++;
    if (s->id == 42) {
        return lt_utf8_lit("active", 6);
    }
    return lt_utf8_lit("wrong", 5);
}

int main(void) {
    struct Session s = { .id = 42 };
    struct Session other = { .id = 7 };
    struct Session *p = &s;

    lt_utf8 none_desc = session_describe(NULL, label_cb);
    assert(none_desc.len == 10 && memcmp(none_desc.data, "no session", 10) == 0);
    assert(calls == 0);

    lt_utf8 some_desc = session_describe(p, label_cb);
    assert(some_desc.len == 6 && memcmp(some_desc.data, "active", 6) == 0);
    assert(calls == 1);

    assert(session_choose(NULL, p) == p);
    assert(session_choose(NULL, NULL) == NULL);
    assert(session_choose(p, &other) == p);
    assert(session_choose(p, NULL) == p);

    session_Holder h = { .store = p, .maybe = p };
    assert(session_get(h) == p);
    session_Holder none_h = { .store = p, .maybe = NULL };
    assert(session_get(none_h) == NULL);
    return 0;
}
"#,
    )
    .unwrap();

    let c_dir = out.join("c");
    let mut sources: Vec<PathBuf> = std::fs::read_dir(&c_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("c"))
        .collect();
    sources.sort();
    let mut cc = Command::new("cc");
    cc.args(["-std=c11", "-Wall", "-Wextra", "-I"]).arg(&c_dir);
    for source in &sources {
        cc.arg(source);
    }
    cc.arg(&consumer)
        .args(["-lm", "-o"])
        .arg(dir.join("consumer"));
    let status = cc.status().unwrap();
    assert!(status.success(), "C handle consumer did not compile");

    let run = Command::new(dir.join("consumer")).status().unwrap();
    assert!(run.success(), "C handle consumer failed");
}

#[test]
fn rust_handle_surface_compiles() {
    let (dir, entry) = fixture("rs");
    let out = dir.join("out");
    build(&entry, "rs", &out);
    assert!(out.join("rs/Cargo.toml").is_file());
    let status = Command::new("cargo")
        .args(["check", "--quiet", "--manifest-path"])
        .arg(out.join("rs/Cargo.toml"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "generated Rust handle surface does not compile"
    );
}

#[cfg(unix)]
#[test]
fn go_handle_surface_compiles() {
    let (dir, entry) = fixture("go");
    let out = dir.join("out");
    build(&entry, "go", &out);
    let go_dir = out.join("go");
    assert!(go_dir.join("go.mod").is_file());
    let status = Command::new("go")
        .args(["build", "./..."])
        .current_dir(&go_dir)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "generated Go handle surface does not compile"
    );
}

#[cfg(unix)]
#[test]
fn python_handle_surface_compiles() {
    let (dir, entry) = fixture("py");
    let out = dir.join("out");
    build(&entry, "py", &out);
    assert!(out.join("py/gen/session.py").is_file());
    let status = Command::new("python3")
        .args(["-m", "py_compile", "gen/session.py"])
        .current_dir(out.join("py"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "generated Python handle surface does not compile"
    );
}

#[test]
fn typescript_handle_surface_compiles() {
    let (dir, entry) = fixture("ts");
    let out = dir.join("out");
    build(&entry, "ts", &out);
    assert!(out.join("ts/src/session.ts").is_file());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tsc = root.join("site/node_modules/.bin/tsc");
    if tsc.is_file() {
        let status = Command::new(&tsc)
            .args(["-p", "tsconfig.json"])
            .current_dir(out.join("ts"))
            .status()
            .unwrap();
        assert!(
            status.success(),
            "generated TypeScript handle surface does not typecheck"
        );
    }
}
