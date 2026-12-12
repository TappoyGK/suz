pub use super::timing::print_timings;
use super::{
    Mode, Outcome, Run,
    timing::{C_TIME, RUN_TIME, SUZ_TIME, timed, timed_output},
};
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

type Result<T> = std::result::Result<T, String>;

pub fn worker_count(value: Option<&str>) -> Result<usize> {
    let Some(value) = value else {
        return Ok(8);
    };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err("SUZ_JOBS must be a positive integer".into());
    }
    value
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| "SUZ_JOBS must be a positive integer".into())
}

// 各ワーカーが次の未処理ジョブを取得する。完了順が変わっても結果は入力順に保ち、
// 通常の失敗で後続のジョブを取り消さない。
pub fn parallel_map<T: Sync, R: Send>(
    jobs: &[T],
    workers: usize,
    run: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    assert!(workers > 0, "worker count must be positive");
    let next = AtomicUsize::new(0);
    let mut results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers.min(jobs.len()))
            .map(|_| {
                let (next, run) = (&next, &run);
                scope.spawn(move || {
                    let mut results = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(index) else {
                            break;
                        };
                        results.push((index, run(job)));
                    }
                    results
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("case worker panicked"))
            .collect::<Vec<_>>()
    });
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

pub fn build_and_run_c(c_file: &Path, executable: &Path) -> Result<Output> {
    let compiler = std::env::var_os("CC").unwrap_or_else(|| "clang".into());
    let mut command = Command::new(compiler);
    command
        .args(["-std=c23", "-Wall", "-Wextra", "-Werror"])
        .arg(c_file);
    let source =
        std::fs::read_to_string(c_file).map_err(|e| format!("could not read generated C: {e}"))?;
    if source.contains("#include \"suz_runtime.h\"") {
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime");
        command
            .arg("-iquote")
            .arg(&runtime)
            .arg(runtime.join("suz_runtime.c"))
            .arg(runtime.join("suz_arena.c"))
            .args(
                source
                    .contains("#define SUZ_LOG_ARENA 1\n")
                    .then(|| runtime.join("suz_arena_report.c")),
            )
            .args(
                source
                    .contains("#define SUZ_PARALLEL 1\n")
                    .then(|| [runtime.join("suz_parallel.c"), "-lpthread".into()])
                    .into_iter()
                    .flatten(),
            )
            .arg(runtime.join("suz_text.c"))
            .arg(runtime.join("suz_parse.c"))
            .args(
                super::float_runtime::parser_required(&source)
                    .then(|| runtime.join("suz_parse_float.c")),
            )
            .arg("-lm")
            .arg(runtime.join("suz_env.c"));
        if super::float_runtime::struct_parser_required(&source) {
            command.arg(runtime.join("suz_parse_struct.c"));
        }
        if super::float_runtime::required(&source) {
            super::float_runtime::link(&mut command, &runtime);
        }
    }
    let built = timed_output(command.arg("-o").arg(executable), &C_TIME)
        .map_err(|e| format!("could not start the C compiler; check clang or CC: {e}"))?;
    if !built.status.success() {
        return Err(format!(
            "C compilation failed ({}): {}",
            built.status,
            String::from_utf8_lossy(&built.stderr)
        ));
    }
    timed_output(&mut Command::new(executable), &RUN_TIME)
        .map_err(|e| format!("could not start the generated program: {e}"))
}

pub fn execute(directory: &Path, id: &str, index: usize, run: &Run) -> Result<()> {
    let bytes = std::fs::read(super::source_path(directory, id))
        .map_err(|e| format!("could not read source: {e}"))?;
    let Some(c_file) = compile(directory, id, index, run, &bytes)? else {
        return Ok(());
    };
    let output = build_and_run_c(&c_file, &directory.join(format!("{id}-{index}")))?;
    check_output(
        run,
        output.status.code(),
        &output.stdout,
        &output.stderr,
        &super::source_path(directory, id),
    )
}

/// ほかのファイルを持つ例の、エントリとエントリ以外のモジュール。
struct Modules {
    entry: suz::modules::Module,
    others: Vec<suz::modules::Module>,
    /// 診断の表示情報のファイルの識別子ごとの、例のディレクトリからのパス。
    names: Vec<String>,
}

impl Modules {
    fn load(own: &Path, id: &str, bytes: &[u8], source_name: &str) -> Self {
        let sif = std::fs::read(own.join(format!("{id}.sif"))).ok();
        let files: Vec<&[u8]> = sif.as_deref().into_iter().chain([bytes]).collect();
        let others = suz::modules::load(&files, Some(id), own);
        let entry = suz::modules::Module::single(Some(id), sif.as_deref(), bytes);
        let names = suz::modules::sources(
            &suz::modules::ModuleFiles {
                name: Some(id),
                entry: &entry,
                others: &others,
            },
            source_name,
        )
        .into_iter()
        .map(|(name, _)| {
            // エントリのファイルの名前は、例のディレクトリからのパスにする。
            Path::new(&name)
                .strip_prefix(own)
                .map_or(name.clone(), |path| path.display().to_string())
        })
        .collect();
        Self {
            entry,
            others,
            names,
        }
    }

    fn files<'a>(&'a self, id: &'a str) -> suz::modules::ModuleFiles<'a> {
        suz::modules::ModuleFiles {
            name: Some(id),
            entry: &self.entry,
            others: &self.others,
        }
    }

    /// 診断の表示情報のファイルの、例のディレクトリからのパス。エントリの `.suz` は `None`。
    fn file(&self, presentation: Option<&suz::diagnostics::Presentation>) -> Option<String> {
        let source = presentation.and_then(|presentation| presentation.file)?.0;
        (source != 0).then(|| self.names[source].clone())
    }
}

pub fn compile(
    directory: &Path,
    id: &str,
    index: usize,
    run: &Run,
    bytes: &[u8],
) -> Result<Option<PathBuf>> {
    if run.result == Outcome::Panic && run.panic_diagnostic.is_none() {
        return Err("missing panic diagnostic expectation".into());
    }
    if run.warnings.len() != run.warning_count {
        return Err("missing warning expectations".into());
    }
    if run.result == Outcome::CompileError && run.diagnostic.is_none() {
        return Err("missing diagnostic expectation".into());
    }
    let own = super::case_directory(directory, id);
    let source = super::source_path(directory, id);
    let c_file = directory.join(format!("{id}-{index}.c"));
    let modules = own
        .as_deref()
        .map(|own| Modules::load(own, id, bytes, &source.display().to_string()));
    let file_of = |presentation: Option<&suz::diagnostics::Presentation>| {
        modules
            .as_ref()
            .and_then(|modules| modules.file(presentation))
    };
    let mode = match run.mode {
        Mode::Default => suz::ArithmeticMode::Default,
        Mode::Warn => suz::ArithmeticMode::Warn,
        Mode::Deny => suz::ArithmeticMode::Deny,
    };
    let options = suz::CompilationOptions {
        arithmetic_mode: mode,
        ..suz::CompilationOptions::default()
    };
    let compiled = timed(&SUZ_TIME, || match &modules {
        Some(modules) => suz::compile_module_in(
            modules.files(id),
            &source.display().to_string(),
            &options,
            own.as_deref(),
        ),
        None => suz::compile_in(
            bytes,
            &source.display().to_string(),
            &options,
            Some(directory),
        ),
    });
    let compilation = match compiled {
        Err(error) => {
            if run.result != Outcome::CompileError {
                return Err(format!("Suz compilation failed: {error}"));
            }
            let expected = run.diagnostic.as_ref().unwrap();
            if error.kind != suz::ErrorKind::InvalidSource
                || expected.file != file_of(error.presentation.as_deref())
                || !expected.matches_parts(error.line, error.column, error.message())
            {
                return Err(format!("expected {expected:?}, got {error:?}"));
            }
            if !run.warnings.is_empty() {
                return Err("expected warnings, but compilation failed without warnings".into());
            }
            return Ok(None);
        }
        Ok(compilation) => {
            if run.result == Outcome::CompileError {
                return Err("expected source error, but compilation succeeded".into());
            }
            compilation
        }
    };
    let mut remaining: Vec<_> = compilation.warnings.iter().collect();
    for expected in &run.warnings {
        let Some(index) = remaining.iter().position(|warning| {
            expected.file == file_of(warning.presentation.as_deref())
                && expected.matches_parts(warning.line, warning.column, warning.message())
        }) else {
            return Err(format!(
                "expected warnings {:?}, got {:?}",
                run.warnings, compilation.warnings
            ));
        };
        remaining.remove(index);
    }
    if !remaining.is_empty() {
        return Err(format!("unexpected warnings: {remaining:?}"));
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&c_file)
        .map_err(|e| format!("could not create generated C: {e}"))?;
    std::io::Write::write_all(&mut file, compilation.c.as_bytes())
        .map_err(|e| format!("could not write generated C: {e}"))?;
    // 埋め込みのデータは内容で名前が決まる。並列の準備で同じ内容を書く場合は、先に作った方を使う。
    for embedded in &compilation.embedded_files {
        let target = directory.join(&embedded.path);
        std::fs::create_dir_all(target.parent().unwrap())
            .map_err(|e| format!("could not create embed directory: {e}"))?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut file) => std::io::Write::write_all(&mut file, embedded.bytes())
                .map_err(|e| format!("could not write embedded data: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("could not create embedded data: {e}")),
        }
    }
    Ok(Some(c_file))
}

pub fn check_output(
    run: &Run,
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
    source: &Path,
) -> Result<()> {
    if code != run.code.map(i32::from) {
        return Err(format!("expected exit code {:?}, got {code:?}", run.code));
    }
    if stdout != run.stdout.as_deref().unwrap_or_default().as_bytes() {
        return Err(format!(
            "stdout mismatch: expected {:?}, got {:?}",
            run.stdout,
            String::from_utf8_lossy(stdout)
        ));
    }
    if run.result == Outcome::Panic {
        let expected = run
            .panic_diagnostic
            .as_ref()
            .ok_or("missing panic diagnostic expectation")?;
        let prefix = run.stderr_prefix.as_deref().unwrap_or_default().as_bytes();
        let diagnostic = stderr
            .strip_prefix(prefix)
            .ok_or("panic stderr prefix mismatch")?;
        let diagnostic = std::str::from_utf8(diagnostic)
            .map_err(|e| format!("panic diagnostic is not UTF-8: {e}"))?;
        // ほかのモジュールのファイルの位置は、起点からの相対パスで出る（[module.diagnostics]）。
        let path = expected.file.as_deref().map_or(source, Path::new);
        if !expected.matches_panic(diagnostic, path) {
            return Err(format!("expected panic {expected:?}, got {diagnostic:?}"));
        }
    } else if run.result == Outcome::Exit {
        if stderr != run.stderr.as_deref().unwrap_or_default().as_bytes() {
            return Err(format!(
                "stderr mismatch: expected {:?}, got {:?}",
                run.stderr,
                String::from_utf8_lossy(stderr)
            ));
        }
    } else {
        return Err("compile-error run has no runtime output".into());
    }
    Ok(())
}
