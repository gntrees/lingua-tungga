//! Zed extension for Lingua Tungga.
//!
//! The grammar and queries live next to this crate; this Rust part only tells
//! Zed how to start `lt lsp`, which provides diagnostics, hover and
//! go-to-definition.

use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

struct LinguaTunggaExtension;

impl zed::Extension for LinguaTunggaExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<zed::Command> {
        // Zed applies an explicit `lsp.lingua-tungga.binary.path` override
        // before calling this, so returning `lt` here is the default.
        let command = worktree.which("lt").ok_or_else(|| {
            "`lt` was not found on PATH; install it with \
             `cargo install --path crates/lt-cli` or add target/release to PATH"
                .to_string()
        })?;
        Ok(zed::Command {
            command,
            args: vec!["lsp".to_string()],
            env: Default::default(),
        })
    }
}

zed::register_extension!(LinguaTunggaExtension);
