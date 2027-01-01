//! Targeted `lt call --target` parity coverage for the shared `lt-interp` seam.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lt")
}

struct TempProject(PathBuf);

impl TempProject {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "lt-interp-seam-{tag}-{}-{}",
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

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run lt")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn lt_call_interpreter_and_target_runner_agree_through_the_interp_seam() {
    let project = TempProject::new("parity");
    std::fs::write(project.path().join("lt.toml"), "[dependencies]\n").unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("src/app.lt"),
        r#"interp_seam :: package {
  list { List } :: use "std"
  add8 :: (a: U8, b: U8) -> Result<U8, NumError> { a + b }
  list_echo :: (xs: List<I64>) -> List<I64> { xs }

  expose { add8, list_echo }
}
"#,
    )
    .unwrap();

    let cases = [
        ("interp_seam.add8", r#"{"a":200,"b":55}"#, "Ok(255)\n"),
        (
            "interp_seam.add8",
            r#"{"a":255,"b":1}"#,
            "Err(NumError.Overflow)\n",
        ),
        ("interp_seam.list_echo", r#"{"xs":[1,2]}"#, "List(1, 2)\n"),
    ];
    for (selector, args, expected) in cases {
        let interpreter = run_in(project.path(), &["call", selector, "--args", args]);
        assert_eq!(interpreter.status.code(), Some(0), "{interpreter:?}");
        assert_eq!(stdout(&interpreter), expected, "interpreter {selector}");

        let target = run_in(
            project.path(),
            &["call", "--target", "ts", selector, "--args", args],
        );
        assert_eq!(target.status.code(), Some(0), "{target:?}");
        assert_eq!(stdout(&target), expected, "runner {selector}");
    }
}
