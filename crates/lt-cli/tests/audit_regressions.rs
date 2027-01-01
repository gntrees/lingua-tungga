use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

struct TempProject(PathBuf);

impl TempProject {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "lt-cli-audit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_c_tests(tag: &str, source: &str) {
    let project = TempProject::new(tag);
    let entry = project.path().join("case.lt");
    std::fs::write(&entry, source).unwrap();
    let out = project.path().join("out");
    let output = Command::new(bin())
        .args(["test", "-t", "c", "--run"])
        .arg(&entry)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "lt test -t c --run failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn bindings_ordered_after_bindings_read_by_called_functions() {
    run_c_tests(
        "binding-called",
        r#"indirect :: package {
  expect :: use "std"
  read :: () -> I64 { A }
  A :: helper()
  B :: 2
  helper :: () -> I64 { B }

  checks :: test {
    expect.eq(read(), 2)
  }

  expose { A, read }
}
"#,
    );
}

#[test]
fn bindings_ordered_after_callee_binding_in_call_value() {
    run_c_tests(
        "binding-callee",
        r#"call_value :: package {
  expect :: use "std"
  A :: F(1)
  F :: (x: I64) => x

  checks :: test {
    expect.eq(A, 1)
  }

  expose { A }
}
"#,
    );
}

#[test]
fn generic_struct_construction_substitutes_field_types_before_coercion() {
    run_c_tests(
        "generic-struct",
        r#"generic_struct :: package {
  expect :: use "std"
  Base :: struct { id: I64 }
  Derived :: struct {
    embed b: Base
    extra: I64
  }
  Box<T> :: struct { item: T }
  make :: (d: Derived) -> Box<Base> { Box(item: d) }

  checks :: test {
    d :: Derived(b: Base(id: 7), extra: 0)
    expect.eq(make(d).item.id, 7)
  }

  expose { Base, Box, Derived, make }
}
"#,
    );
}

#[test]
fn callback_lambda_return_matches_its_ir_return_type() {
    run_c_tests(
        "callback-return",
        r#"callback_return :: package {
  expect, list { List } :: use "std"
  Base :: struct { id: I64 }
  Derived :: struct {
    embed b: Base
    extra: I64
  }
  make :: (xs: List<I64>) -> Base {
    xs.fold(
      Derived(b: Base(id: 5), extra: 0),
      (acc, x) => { return Derived(b: acc, extra: x) },
    )
  }

  checks :: test {
    expect.eq(make([1, 2]).id, 5)
  }

  expose { Base, Derived, make }
}
"#,
    );
}

#[test]
fn match_arm_bindings_shadow_packages_and_outer_locals_in_scope() {
    run_c_tests(
        "match-scope",
        r#"match_scope :: package {
  expect, list { List } :: use "std"
  f :: (o: Option<List<I64>>) -> Option<U64> {
    match o {
      Some(list) => Some(list.len())
      None => None
    }
  }

  checks :: test {
    expect.eq(f(Some([1, 2])), Some(2))
  }

  expose { f }
}
"#,
    );
}

#[test]
fn generic_jsx_children_use_instantiated_element_type() {
    run_c_tests(
        "generic-jsx",
        r#"generic_jsx :: package {
  expect, list { List } :: use "std"
  Box<T> :: struct { children: List<T> }
  make :: () -> Box<I64> { <Box>{1}</Box> }

  checks :: test {
    expect.eq(make().children.get(0), Some(1))
  }

  expose { Box, make }
}
"#,
    );
}

#[test]
fn while_condition_capture_prelude_runs_each_iteration() {
    run_c_tests(
        "while-capture",
        r#"while_capture :: package {
  expect, int, result :: use "std"
  f :: () -> I64 {
    n := 0
    count := 0
    while (() => n < 3)() {
      n = result.unwrap_or(int.add(n, 1), n)
      count = result.unwrap_or(int.add(count, 1), count)
      if count >= 5 {
        break
      }
    }
    count
  }

  checks :: test {
    expect.eq(f(), 3)
  }

  expose { f }
}
"#,
    );
}

#[test]
fn nested_lambda_capture_snapshots_are_not_emitted_after_their_uses() {
    run_c_tests(
        "nested-capture",
        r#"nested_capture :: package {
  expect :: use "std"
  f :: (n: I64) -> I64 {
    outer := () => {
      a := n
      inner := () => a
      inner()
    }
    outer()
  }

  checks :: test {
    expect.eq(f(7), 7)
  }

  expose { f }
}
"#,
    );
}

#[test]
fn match_guard_capture_prelude_is_not_hoisted_before_scrutinee() {
    run_c_tests(
        "guard-capture",
        r#"guard_capture :: package {
  expect :: use "std"
  f :: () -> I64 {
    n := 0
    match (if true {
      n = 1
      Some(0)
    } else {
      None
    }) {
      Some(_) if (() => n > 0)() => 1
      _ => 0
    }
  }

  checks :: test {
    expect.eq(f(), 1)
  }

  expose { f }
}
"#,
    );
}
