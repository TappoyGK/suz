//! Clangと実行環境を確認し、生成Cのビルドと実行ファイルの公開を行う。
//!
//! 利用元: [`crate::cli`]。
//! 主な対象規則: `[tool.c-build]`、`[tool.build-settings]`、`[tool.extra-flags]`、`[tool.c-compiler]`、`[tool.environment]`、`[tool.messages]`、`[tool.output]`、`[tool.prerequisites]`、`[tool.sdk]`。

use super::{
    Failure, Result,
    arguments::Options,
    emit,
    output::{StagedDirectory, rename_new},
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub struct Build {
    directory: StagedDirectory,
    cc: PathBuf,
    cc_source: &'static str,
    sdk: Option<PathBuf>,
    extra_flags: Vec<String>,
    jobs: usize,
}

fn error(rule: &str, error: impl std::fmt::Display) -> Failure {
    Failure::tool(2, rule, error)
}

fn prerequisite(message: impl std::fmt::Display) -> Failure {
    let mut failure = error("tool.prerequisites", message);
    failure
        .message
        .push_str("\nInstall Xcode Command Line Tools: xcode-select --install");
    failure
}

fn compiler_output(output: &Output) -> Result<()> {
    let mut stderr = io::stderr().lock();
    stderr
        .write_all(&output.stdout)
        .and_then(|_| stderr.write_all(&output.stderr))
        .map_err(|e| error("tool.messages", e))
}

impl Build {
    pub fn prepare(options: &Options) -> Result<Self> {
        for name in ["CFLAGS", "CPPFLAGS", "LDFLAGS"] {
            if std::env::var_os(name).is_some_and(|v| !v.is_empty()) {
                return Err(error(
                    "tool.build-settings",
                    format!("{name} must be empty; use SUZ_CFLAGS and -O0 or -O2"),
                ));
            }
        }
        let extra_flags = extra_flags()?;
        let jobs = build_jobs()?;
        if let Some(output) = &options.output {
            validate_output(options, output)?;
        }
        let parent = if let Some(output) = &options.output {
            output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_owned()
        } else {
            std::env::temp_dir()
        };
        let parent = fs::canonicalize(parent).map_err(|e| error("tool.temporary", e))?;
        let directory = StagedDirectory::new(&parent).map_err(|e| error("tool.temporary", e))?;
        let (cc, cc_source) = if let Some(cc) = &options.cc {
            (cc.clone(), "--cc")
        } else if let Some(cc) = std::env::var_os("SUZ_CC").filter(|cc| !cc.is_empty()) {
            (cc.into(), "SUZ_CC")
        } else {
            ("clang".into(), "PATH")
        };
        let sdk = macos_sdk(directory.path())?;
        let build = Self {
            directory,
            extra_flags,
            jobs,
            cc,
            cc_source,
            sdk,
        };
        build.probe()?;
        Ok(build)
    }

    fn base_command(&self, extra_flags: &[String]) -> Command {
        let mut command = Command::new(&self.cc);
        command.env("TMPDIR", self.directory.path());
        command.args(extra_flags);
        if let Some(sdk) = &self.sdk {
            command.arg("-isysroot").arg(sdk);
        }
        command
    }

    fn command(&self, extra_flags: &[String]) -> Command {
        let mut command = self.base_command(extra_flags);
        command.args([
            "-std=c23",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-fhonor-nans",
            "-fhonor-infinities",
            "-ffp-contract=off",
            "-fdenormal-fp-math=ieee",
        ]);
        command
    }

    // コンパイラとSDKの存在確認には利用者のフラグを混ぜない。
    // 追加フラグの値の拒否は本ビルドでClangの診断とともに報告する。
    fn probe(&self) -> Result<()> {
        let root = self.directory.path();
        let source = root.join("probe.c");
        let object = root.join("probe.o");
        fs::write(
            &source,
            r#"#if !defined(__clang__)
#error "Clang required [tool.c-compiler]"
#endif
#if !defined(__STDC_VERSION__) || __STDC_VERSION__ < 202311L
#error "C23 required [tool.c-compiler]"
#endif
_BitInt(128) suz_compiler_probe;
"#,
        )
        .map_err(|e| error("tool.temporary", e))?;
        let result = self
            .command(&[])
            .args(["-Wno-unused-command-line-argument", "-fsyntax-only"])
            .arg(&source)
            .output()
            .map_err(|e| self.compiler_unavailable(e))?;
        if !result.status.success() {
            compiler_output(&result)?;
            return Err(error(
                "tool.c-compiler",
                format!(
                    "C23-capable Clang with 128-bit _BitInt support is required: {}",
                    self.compiler_description()
                ),
            ));
        }
        fs::write(&source, "#include <stdio.h>\n#include <stdlib.h>\n#include <fenv.h>\nint main(void) { return fesetenv(FE_DFL_ENV); }\n")
            .map_err(|e| error("tool.temporary", e))?;
        for link in [false, true] {
            let mut command = self.command(&[]);
            if link {
                command
                    .arg(&object)
                    .args(["-lm", "-o"])
                    .arg(root.join("probe"));
            } else {
                command
                    .args(["-Wno-unused-command-line-argument", "-c"])
                    .arg(&source)
                    .arg("-o")
                    .arg(&object);
            }
            let result = command.output().map_err(|e| self.compiler_unavailable(e))?;
            if !result.status.success() {
                compiler_output(&result)?;
                let requirement = if link {
                    "linker or SDK libraries"
                } else {
                    "C compiler or SDK headers"
                };
                return Err(prerequisite(format!(
                    "{requirement} are unavailable or unusable: {}",
                    self.compiler_description()
                )));
            }
        }
        if !root.join("probe").is_file() {
            return Err(error(
                "tool.c-compiler",
                format!(
                    "{} did not produce the probe executable; C23-capable Clang is required",
                    self.compiler_description()
                ),
            ));
        }
        Ok(())
    }

    fn compiler_unavailable(&self, cause: impl std::fmt::Display) -> Failure {
        let mut failure = error(
            "tool.prerequisites",
            format!("cannot start {}: {cause}", self.compiler_description()),
        );
        failure
            .message
            .push_str("\nInstall LLVM Clang: brew install llvm@23; select it with SUZ_CC or --cc");
        failure
    }

    fn compiler_description(&self) -> String {
        format!(
            "Clang '{}' selected by {}",
            self.cc.display(),
            self.cc_source
        )
    }

    pub fn compile(&self, options: &Options, c: &str) -> Result<PathBuf> {
        let environment = options
            .environment
            .as_ref()
            .map(|path| {
                fs::read(path)
                    .map_err(|e| error("tool.environment", format!("{}: {e}", path.display())))
            })
            .transpose()?;
        let root = self.directory.path();
        emit::unpack(c, root, environment.as_deref()).map_err(|e| error("tool.temporary", e))?;
        let executable = root.join("program");
        let (include_args, link_args) = options.foreign.split_args();
        let mut sources = vec![
            "program.c",
            "runtime/suz_runtime.c",
            "runtime/suz_arena.c",
            "runtime/suz_text.c",
            "runtime/suz_parse.c",
            "runtime/suz_parse_float.c",
            "runtime/suz_parse_struct.c",
            "runtime/suz_env.c",
            "runtime/suz_float.c",
            "runtime/suz_format_float.c",
            "runtime/third_party/ryu/ryu/f2s.c",
            "runtime/third_party/ryu/ryu/d2s.c",
        ];
        if c.contains("#define SUZ_LOG_ARENA 1\n") {
            sources.push("runtime/suz_arena_report.c");
        }
        if self.jobs == 1 {
            // テスト等がビルド自体を並列化する場合は、Clang起動の増加を避ける。
            let result = self
                .command(&self.extra_flags)
                .arg(&options.optimization)
                .arg("-iquote")
                .arg(root.join("runtime"))
                .arg("-iquote")
                .arg(root.join("runtime/third_party/ryu"))
                .args(&include_args)
                .args(sources.iter().map(|source| root.join(source)))
                .args(&link_args)
                .args(["-lm", "-o"])
                .arg(&executable)
                .output()
                .map_err(|e| self.compiler_unavailable(e))?;
            compiler_output(&result)?;
            if !result.status.success() {
                return Err(Failure::tool(
                    4,
                    "tool.c-compiler",
                    "Clang compilation or linking failed",
                ));
            }
            return Ok(executable);
        }
        let objects: Vec<_> = (0..sources.len())
            .map(|i| root.join(format!("unit-{i}.o")))
            .collect();
        let jobs = self.jobs;
        let mut failed = false;
        let mut start_error = None;
        for (batch, paths) in sources.chunks(jobs).zip(objects.chunks(jobs)) {
            let results = std::thread::scope(|scope| {
                let workers: Vec<_> = batch
                    .iter()
                    .zip(paths)
                    .map(|(source, object)| {
                        let mut command = self.command(&self.extra_flags);
                        // 内部ヘッダーは引用符のincludeだけに公開する。
                        command
                            .arg(&options.optimization)
                            .arg("-iquote")
                            .arg(root.join("runtime"))
                            .arg("-iquote")
                            .arg(root.join("runtime/third_party/ryu"))
                            .args(&include_args)
                            .arg("-c")
                            .arg(root.join(source))
                            .arg("-o")
                            .arg(object);
                        scope.spawn(move || command.output())
                    })
                    .collect();
                workers
                    .into_iter()
                    .map(|worker| {
                        worker
                            .join()
                            .unwrap_or_else(|_| Err(io::Error::other("C compiler worker panicked")))
                    })
                    .collect::<Vec<_>>()
            });
            // 全子プロセスを回収してから、起動順に診断を出す。
            for result in results {
                match result {
                    Ok(output) => {
                        compiler_output(&output)?;
                        failed |= !output.status.success();
                    }
                    Err(cause) => {
                        // 起動失敗は全子プロセスの回収後に一度だけ報告する。
                        start_error.get_or_insert(cause);
                    }
                }
            }
        }
        if let Some(cause) = start_error {
            return Err(self.compiler_unavailable(cause));
        }
        if failed {
            return Err(Failure::tool(
                4,
                "tool.c-compiler",
                "Clang compilation failed",
            ));
        }
        let result = self
            .base_command(&self.extra_flags)
            .arg(&options.optimization)
            .args(&objects)
            .args(&link_args)
            .args(["-lm", "-o"])
            .arg(&executable)
            .output()
            .map_err(|e| self.compiler_unavailable(e))?;
        compiler_output(&result)?;
        if !result.status.success() {
            return Err(Failure::tool(4, "tool.c-compiler", "Clang linking failed"));
        }
        Ok(executable)
    }

    pub fn publish(&self, options: &Options, executable: &Path, destination: &Path) -> Result<()> {
        validate_output(options, destination)?;
        let result = if options.force {
            fs::rename(executable, destination)
        } else {
            rename_new(executable, destination)
        };
        result.map_err(|e| {
            error(
                "tool.publish-output",
                format!("{}: {e}", destination.display()),
            )
        })
    }
}

// 正の十進整数は翻訳単位数より大きくても有効とし、計算だけを飽和させる。
fn build_jobs() -> Result<usize> {
    let Some(value) = std::env::var_os("SUZ_BUILD_JOBS").filter(|v| !v.is_empty()) else {
        return Ok(std::thread::available_parallelism().map_or(1, usize::from));
    };
    if let Some(text) = value.to_str()
        && text.bytes().all(|b| b.is_ascii_digit())
        && text.bytes().any(|b| b != b'0')
    {
        return Ok(text.bytes().fold(0usize, |n, b| {
            n.saturating_mul(10).saturating_add(usize::from(b - b'0'))
        }));
    }
    Err(error(
        "tool.c-build",
        format!(
            "invalid SUZ_BUILD_JOBS '{}': expected a positive decimal integer",
            value.to_string_lossy()
        ),
    ))
}

// Homebrewの設定ファイルにあるSDKより、選択中の開発環境のSDKを優先する。
// ビルド中に選択が変わらないよう、事前検査と本ビルドで同じパスを使う。
fn macos_sdk(temporary: &Path) -> Result<Option<PathBuf>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let output = Command::new("xcrun")
        .env("TMPDIR", temporary)
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .map_err(|e| prerequisite(format!("cannot locate macOS SDK using xcrun: {e}")))?;
    if !output.status.success() {
        compiler_output(&output)?;
        return Err(prerequisite("cannot locate macOS SDK using xcrun"));
    }
    let path = String::from_utf8(output.stdout)
        .map_err(|_| prerequisite("xcrun returned a non-UTF-8 macOS SDK path"))?;
    let path = PathBuf::from(path.trim_end_matches(['\r', '\n']));
    if !path.is_absolute() || !path.is_dir() {
        return Err(prerequisite(format!(
            "xcrun returned an invalid macOS SDK path: {}",
            path.display()
        )));
    }
    Ok(Some(path))
}

fn validate_output(options: &Options, output: &Path) -> Result<()> {
    let metadata = match fs::symlink_metadata(output) {
        Ok(value) => value,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(error("tool.output", e)),
    };
    if !options.force || !metadata.is_file() {
        return Err(error(
            "tool.output",
            format!(
                "output already exists or is not a replaceable regular file: {}",
                output.display()
            ),
        ));
    }
    for input in std::iter::once(&options.input).chain(options.environment.iter()) {
        let input_metadata = fs::metadata(input).map_err(|e| error("tool.output", e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.dev() == input_metadata.dev() && metadata.ino() == input_metadata.ino() {
                return Err(error("tool.output", "output aliases an input file"));
            }
        }
    }
    Ok(())
}

// 出力用スクリプトと同じ許可リストを使う。シェルの引用・展開は行わず、
// 空白で分けた各項目をそのままClangの引数として渡す。
fn extra_flags() -> Result<Vec<String>> {
    let value = match std::env::var("SUZ_CFLAGS") {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => return Ok(Vec::new()),
        Err(_) => return Err(error("tool.extra-flags", "SUZ_CFLAGS must be valid UTF-8")),
    };
    value
        .split([' ', '\t', '\n', '\r', '\x0b', '\x0c'])
        .filter(|flag| !flag.is_empty())
        .map(|flag| {
            let allowed = include_str!("../../../scripts/cflags.txt")
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .any(|entry| {
                    if entry.ends_with('=') {
                        flag.strip_prefix(entry).is_some_and(|value| {
                            !value.is_empty()
                                && (entry != "-fsanitize="
                                    || value
                                        .split(',')
                                        .all(|v| matches!(v, "address" | "undefined")))
                        })
                    } else {
                        flag == entry
                    }
                });
            if allowed {
                Ok(flag.to_owned())
            } else {
                Err(error(
                    "tool.extra-flags",
                    format!("unsupported SUZ_CFLAGS flag: {flag}"),
                ))
            }
        })
        .collect()
}
