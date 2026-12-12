//! CLIの引数解析、ソース読み込み、検査・C出力・ビルド・実行をまとめる。ライブラリの診断を終了状態と表示へ変換する。
//!
//! 利用元: [`crate::main`]。
//! 主な対象規則: `[tool.build]`、`[tool.check]`、`[tool.emit-c]`、`[tool.exit]`、`[tool.information]`、`[tool.messages]`。

mod arguments;
mod assets;
mod emit;
mod foreign;
mod help;
mod native;
mod output;
pub mod signals;

use arguments::{Action, Command};
use std::{
    fs,
    io::{self, IsTerminal, Write},
};

pub struct Failure {
    pub code: u8,
    pub message: String,
}
pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn tool(code: u8, rule: &str, message: impl std::fmt::Display) -> Self {
        Self {
            code,
            message: suz::diagnostics::Renderer::tool(message, rule),
        }
    }
}

fn display(text: &str) -> Result<()> {
    io::stdout()
        .lock()
        .write_all(text.as_bytes())
        .map_err(|e| Failure::tool(2, "tool.information", e))
}

pub enum Outcome {
    Code(u8),
    Signal(i32),
}

pub fn run() -> Result<Outcome> {
    match arguments::parse(std::env::args_os().skip(1))? {
        Action::Help(command) => display(&help::text(command)).map(|_| Outcome::Code(0)),
        Action::Version => display(concat!("suz v", env!("CARGO_PKG_VERSION"), "\n")).map(|_| Outcome::Code(0)),
        Action::Licenses => display(concat!(
            "Suz\nCopyright (c) 2026 TAPPOY G.K.\nLicensed under MIT OR Apache-2.0, at your option.\n\n",
            include_str!("../../../LICENSE-MIT"),
            "\n",
            include_str!("../../../LICENSE-APACHE"),
            "\n",
            "unicode-width 0.2.3\n",
            include_str!("../../third_party/unicode-width-LICENSE-MIT"),
            "\n",
            "Ryu\nCopyright 2018 Ulf Adams\nLicensed under Boost Software License 1.0.\n\n",
            include_str!("../../../runtime/third_party/ryu/LICENSE-Boost"),
            "\n",
        )).map(|_| Outcome::Code(0)),
        Action::Execute(options) => {
            let build = if matches!(options.command, Command::Build | Command::Run) {
                Some(native::Build::prepare(&options)?)
            } else { None };
            let bytes = fs::read(&options.input).map_err(|e| {
                Failure::tool(
                    2,
                    if options.command == Command::Check {
                        "tool.check"
                    } else if options.command == Command::EmitC { "tool.emit-c" }
                    else { "tool.build" },
                    format!("{}: {e}", options.input.display()),
                )
            })?;
            let source_name = options.input.display().to_string();
            let sources = std::cell::OnceCell::new();
            let color = options.color.enabled(
                io::stderr().is_terminal(),
                std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()),
            );
            let renderer = || suz::diagnostics::Renderer {
                sources: sources.get_or_init(|| [suz::diagnostics::SourceFile::new(&source_name, &bytes)]),
                color,
            };
            let diagnostic = |error: suz::Diagnostic| match error.kind {
                suz::ErrorKind::InvalidSource => Failure {
                    code: 1,
                    message: renderer().diagnostic(&error).trim_end_matches('\n').to_owned(),
                },
                suz::ErrorKind::Unsupported => Failure::tool(
                    3,
                    "tool.exit",
                    format!("internal error: {}:{error}", options.input.display()),
                ),
            };
            // 埋め込みのパスは、ソースファイルのあるディレクトリを基準にする。
            let base = options
                .input
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(std::path::Path::new("."));
            let compilation_options = suz::CompilationOptions { log_level: options.log_level, log_ignore: options.log_ignore, log_arena: options.log_arena, arena_report: options.arena_report, arithmetic_mode: options.mode, symbol_pool_limit: options.symbol_pool_limit, arena: options.arena, log_allow: options.log_allow, parallel: options.parallel };
            let (c, warnings) = if options.command == Command::Check {
                (
                    None,
                    suz::check_source_in(&bytes, &compilation_options, Some(base)).map_err(diagnostic)?,
                )
            } else {
                let compiled = suz::compile_in(
                    &bytes,
                    &options.input.display().to_string(),
                    &compilation_options,
                    Some(base),
                )
                .map_err(diagnostic)?;
                (Some((compiled.c, compiled.embedded_files)), compiled.warnings)
            };
            // 注記を含む大量の警告を、書式の断片ごとのシステム呼び出しにしない。
            let mut stderr = io::BufWriter::new(io::stderr().lock());
            for warning in warnings {
                stderr.write_all(renderer().warning(&warning).as_bytes())
                    .map_err(|e| Failure::tool(2, "tool.messages", e))?;
            }
            stderr.flush().map_err(|e| Failure::tool(2, "tool.messages", e))?;
            drop(stderr);
            if let Some((c, files)) = c {
                if let Some(build) = build {
                    let executable = build.compile(&options, &c, &files)?;
                    if options.command == Command::Build {
                        let sources: Vec<_> = files.iter().map(|f| f.source.as_path()).collect();
                        build.publish(&options, &executable, options.output.as_deref().expect("validated output"), &sources)?;
                    } else {
                        let status = signals::execute(&mut std::process::Command::new(executable))
                            .map_err(|e| Failure::tool(2, "tool.run", e))?;
                        // mainが終了シグナルを再送する前に、ビルド用ディレクトリを破棄する。
                        drop(build);
                        use std::os::unix::process::ExitStatusExt;
                        return Ok(match status.signal() {
                            Some(number) => Outcome::Signal(number),
                            None => Outcome::Code(status.code().unwrap_or(1) as u8),
                        });
                    }
                } else {
                    let destination = options.output.as_deref().expect("validated output");
                    emit::emit(&c, &files, destination, options.environment.as_deref(), &options.foreign)?;
                }
            }
            Ok(Outcome::Code(0))
        }
    }
}
