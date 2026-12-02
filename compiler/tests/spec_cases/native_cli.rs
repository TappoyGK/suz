use crate::test_util::TemporaryDirectory;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

pub(super) fn command(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_suz"));
    command
        .current_dir(directory)
        .env("TMPDIR", directory.join("temporary"));
    for name in [
        "CFLAGS",
        "CPPFLAGS",
        "LDFLAGS",
        "SUZ_CFLAGS",
        "SUZ_BUILD_JOBS",
    ] {
        command.env_remove(name);
    }
    command
}
pub(super) fn setup() -> TemporaryDirectory {
    let directory = TemporaryDirectory::new();
    fs::create_dir(directory.0.join("temporary")).unwrap();
    fs::write(
        directory.0.join("input.suz"),
        "fn main() -> u8 { return 7 }",
    )
    .unwrap();
    directory
}
pub(super) fn code(output: Output, expected: i32) -> Output {
    assert_eq!(output.status.code(), Some(expected), "{output:?}");
    output
}
pub(super) fn clean(directory: &Path) {
    assert_eq!(
        fs::read_dir(directory.join("temporary")).unwrap().count(),
        0
    );
    assert!(!fs::read_dir(directory).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".suz-")
    }));
}

#[cfg(unix)]
#[test]
fn native_build_rejects_non_clang_and_pre_c23_compilers() {
    use std::os::unix::fs::PermissionsExt;
    let directory = setup();
    let wrapper = directory.0.join("compiler");
    for flag in ["-U__clang__", "-std=c11"] {
        fs::write(
            &wrapper,
            format!("#!/bin/sh\nexec \"${{REAL_CC:-clang}}\" \"$@\" {flag}\n"),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
        for verb in ["build", "run"] {
            let mut cmd = command(&directory.0);
            cmd.env(
                "REAL_CC",
                std::env::var_os("CC").unwrap_or_else(|| "clang".into()),
            )
            .args([verb, "input.suz", "--cc", "./compiler"]);
            if verb == "build" {
                cmd.args(["-o", "program"]);
            }
            let result = code(cmd.output().unwrap(), 2);
            assert!(result.stdout.is_empty());
            let diagnostic = String::from_utf8_lossy(&result.stderr);
            assert!(diagnostic.contains("[tool.c-compiler]"), "{diagnostic}");
            assert!(diagnostic.contains("C23-capable Clang"), "{diagnostic}");
            assert!(!directory.0.join("program").exists());
            clean(&directory.0);
        }
    }
}

#[test]
fn native_settings_and_input_aliases_are_rejected_before_compilation() {
    let directory = setup();
    fs::write(directory.0.join("env.c"), "environment").unwrap();
    fs::hard_link(directory.0.join("input.suz"), directory.0.join("alias")).unwrap();
    fs::create_dir(directory.0.join("folder")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("input.suz", directory.0.join("link")).unwrap();
    for target in ["input.suz", "alias", "env.c", "folder"] {
        let result = code(
            command(&directory.0)
                .args([
                    "build",
                    "input.suz",
                    "-o",
                    target,
                    "--force",
                    "--env",
                    "env.c",
                ])
                .output()
                .unwrap(),
            2,
        );
        assert!(String::from_utf8_lossy(&result.stderr).contains("[tool.output]"));
    }
    #[cfg(unix)]
    code(
        command(&directory.0)
            .args(["build", "input.suz", "-o", "link", "--force"])
            .output()
            .unwrap(),
        2,
    );
    for variable in ["CFLAGS", "CPPFLAGS", "LDFLAGS", "SUZ_CFLAGS"] {
        let result = code(
            command(&directory.0)
                .env(variable, "-ffast-math")
                .args(["run", "input.suz"])
                .output()
                .unwrap(),
            2,
        );
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(if variable == "SUZ_CFLAGS" {
                "[tool.extra-flags]"
            } else {
                "[tool.build-settings]"
            })
        );
    }
    let result = code(
        command(&directory.0)
            .args(["run", "input.suz", "--cc", "./missing"])
            .output()
            .unwrap(),
        2,
    );
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(diagnostic.contains("brew install llvm@23"), "{diagnostic}");
    assert!(
        !diagnostic.contains("xcode-select --install"),
        "{diagnostic}"
    );
    assert_eq!(
        fs::read_to_string(directory.0.join("input.suz")).unwrap(),
        "fn main() -> u8 { return 7 }"
    );
    clean(&directory.0);
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn native_build_protects_outputs_on_failures_and_replaces_only_with_force() {
    let directory = setup();
    fs::write(directory.0.join("program"), b"original").unwrap();
    code(
        command(&directory.0)
            .args(["build", "input.suz", "-o", "program"])
            .output()
            .unwrap(),
        2,
    );
    fs::write(
        directory.0.join("invalid.suz"),
        "fn main() -> u8 { return 256 }",
    )
    .unwrap();
    code(
        command(&directory.0)
            .args(["build", "invalid.suz", "-o", "program", "--force"])
            .output()
            .unwrap(),
        1,
    );
    fs::write(directory.0.join("bad.c"), "#error broken environment\n").unwrap();
    let failed = code(
        command(&directory.0)
            .args([
                "build",
                "input.suz",
                "-o",
                "program",
                "--force",
                "--env",
                "bad.c",
            ])
            .output()
            .unwrap(),
        4,
    );
    assert!(String::from_utf8_lossy(&failed.stderr).contains("broken environment"));
    assert_eq!(fs::read(directory.0.join("program")).unwrap(), b"original");
    clean(&directory.0);
    code(
        command(&directory.0)
            .args(["build", "input.suz", "-o", "program", "--force"])
            .output()
            .unwrap(),
        0,
    );
    code(
        Command::new(directory.0.join("program")).output().unwrap(),
        7,
    );
    clean(&directory.0);
}

#[cfg(unix)]
#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn output_created_during_compilation_is_not_overwritten() {
    use std::os::unix::fs::PermissionsExt;
    let directory = setup();
    let wrapper = directory.0.join("compiler");
    fs::write(&wrapper, "#!/bin/sh\n\"${REAL_CC:-clang}\" \"$@\" || exit $?\ncase \"$*\" in *program.c*) printf preserved > \"$RACE_OUTPUT\" ;; esac\n").unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    code(
        command(&directory.0)
            .env("RACE_OUTPUT", directory.0.join("program"))
            .env(
                "REAL_CC",
                std::env::var_os("CC").unwrap_or_else(|| "clang".into()),
            )
            .args(["build", "input.suz", "-o", "program", "--cc", "./compiler"])
            .output()
            .unwrap(),
        2,
    );
    assert_eq!(fs::read(directory.0.join("program")).unwrap(), b"preserved");
    clean(&directory.0);
}

#[cfg(unix)]
#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn run_inherits_streams_and_cwd_and_cleans_up_after_signals() {
    use std::{
        io::Write,
        os::unix::process::{CommandExt, ExitStatusExt},
        process::Stdio,
        time::{Duration, Instant},
    };
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    let directory = setup();
    fs::write(
        directory.0.join("input.suz"),
        "fn main() -> u8 { log info \"ready\"\nreturn 7 }",
    )
    .unwrap();
    fs::write(
        directory.0.join("env.c"),
        r#"#include "suz_env.h"
#include <stdio.h>
#include <stdlib.h>
void *suz_env_alloc(size_t size) { return malloc(size); }
void suz_env_free(void *ptr) { free(ptr); }
void suz_env_log(suz_log_level level, const char *s, size_t n) {
    (void)level;
    static int written; (void)s; (void)n;
    if (!written) { putchar(getchar()); written = 1; }
}
_Noreturn void suz_env_panic(void) { exit(101); }
"#,
    )
    .unwrap();
    let mut child = command(&directory.0)
        .args(["run", "input.suz", "--env", "env.c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"stream").unwrap();
    let result = code(child.wait_with_output().unwrap(), 7);
    assert_eq!(result.stdout, b"s");
    assert!(result.stderr.is_empty());
    clean(&directory.0);
    fs::write(
        directory.0.join("env.c"),
        r#"#include "suz_env.h"
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
void *suz_env_alloc(size_t size) { return malloc(size); }
void suz_env_free(void *ptr) { free(ptr); }
void suz_env_log(suz_log_level level, const char *s, size_t n) {
    (void)level;
    (void)s; (void)n;
    FILE *f = fopen("ready", "w"); if (!f) exit(91);
    fputs("ready", f); fclose(f);
    for (;;) pause();
}
_Noreturn void suz_env_panic(void) { exit(101); }
"#,
    )
    .unwrap();
    for (signal, group) in [(2, false), (15, true)] {
        let mut child = command(&directory.0)
            .args(["run", "input.suz", "--env", "env.c"])
            .process_group(0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut sent = false;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if !sent && directory.0.join("ready").exists() {
                let pid = child.id() as i32;
                assert_eq!(unsafe { kill(if group { -pid } else { pid }, signal) }, 0);
                sent = true;
            }
            if Instant::now() > deadline {
                unsafe {
                    kill(-(child.id() as i32), 9);
                }
                child.wait().unwrap();
                panic!("run did not propagate signal {signal}");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(sent);
        assert_eq!(status.signal(), Some(signal));
        fs::remove_file(directory.0.join("ready")).unwrap();
        clean(&directory.0);
    }
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn build_and_run_apply_symbol_pool_limits() {
    let directory = setup();
    fs::write(
        directory.0.join("input.suz"),
        "fn main() -> u8 { fix value: symbol = \"x\"\nreturn 0 }",
    )
    .unwrap();
    for (index, limit) in [None, Some("256M"), Some("2G"), Some("unlimited"), Some("1")]
        .into_iter()
        .enumerate()
    {
        let expected = if limit == Some("1") { 101 } else { 0 };
        let name = format!("program-{index}");
        for command_name in ["build", "run"] {
            let mut args = vec![command_name, "input.suz"];
            if command_name == "build" {
                args.extend(["-o", name.as_str()]);
            }
            if let Some(limit) = limit {
                args.extend(["--symbol-pool-limit", limit]);
            }
            let output = code(
                command(&directory.0).args(args).output().unwrap(),
                if command_name == "build" { 0 } else { expected },
            );
            let output = if command_name == "build" {
                code(
                    Command::new(directory.0.join(&name)).output().unwrap(),
                    expected,
                )
            } else {
                output
            };
            if expected == 101 {
                assert!(
                    String::from_utf8_lossy(&output.stderr).starts_with(
                        "panic input.suz:1:1: symbol pool limit exceeded: limit=1, used=0"
                    ),
                    "{output:?}"
                );
            } else {
                assert!(output.stderr.is_empty());
            }
            assert!(output.stdout.is_empty());
            clean(&directory.0);
        }
    }
}

#[test]
fn ffi_headers_cannot_search_private_runtime_directories() {
    let directory = setup();
    // Suz型検査だけでは探索先の漏れを検出できない。実際のCLIと配布するビルドスクリプトを使う。
    for (index, header) in ["ryu/common.h", "ryu/ryu.h", "suz_text.h", "SUZ_text.h"]
        .iter()
        .enumerate()
    {
        fs::write(directory.0.join("input.suz"), format!(
            "extern \"{header}\" {{ fn abs(value: _int) -> _int }}\nfn main() -> u8 {{ return 0 }}\n"
        )).unwrap();
        code(
            command(&directory.0)
                .args(["check", "input.suz"])
                .output()
                .unwrap(),
            0,
        );
        for verb in ["build", "run"] {
            let mut cmd = command(&directory.0);
            cmd.args([verb, "input.suz"]);
            if verb == "build" {
                cmd.args(["-o", "program"]);
            }
            let output = cmd.output().unwrap();
            assert!(!output.status.success(), "{header}: {output:?}");
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains(header) && error.contains("file not found"),
                "{error}"
            );
            assert!(!directory.0.join("program").exists());
            clean(&directory.0);
        }
        let emitted = format!("emitted-{index}");
        code(
            command(&directory.0)
                .args(["emit-c", "input.suz", "-o", &emitted])
                .output()
                .unwrap(),
            0,
        );
        let root = directory.0.join(&emitted);
        let mut build = Command::new(root.join("scripts/build-c.sh"));
        build
            .current_dir(&root)
            .args(["program.c", "-o", "program"]);
        for name in [
            "CFLAGS",
            "CPPFLAGS",
            "LDFLAGS",
            "SUZ_CFLAGS",
            "SUZ_BUILD_JOBS",
        ] {
            build.env_remove(name);
        }
        let output = build.output().unwrap();
        assert!(!output.status.success(), "{header}: {output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains(header) && error.contains("file not found"),
            "{error}"
        );
        assert!(!root.join("program").exists());
    }
    fs::write(directory.0.join("input.suz"), "extern \"stdlib.h\" { fn abs(value: _int) -> _int }\nfn main() -> u8 { trusted { if abs(-(5)) != 5 { return 1 } }\nreturn 0 }\n").unwrap();
    code(
        command(&directory.0)
            .args(["run", "input.suz"])
            .output()
            .unwrap(),
        0,
    );
    clean(&directory.0);
}

#[cfg(target_os = "macos")]
pub(super) fn executable_script(path: &Path, source: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, source).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn native_compiler_selection_preserves_paths_and_never_falls_back() {
    let directory = setup();
    let bin = directory.0.join("tools");
    fs::create_dir(&bin).unwrap();
    let compiler = bin.join("compiler with spaces");
    let wrapper = "#!/bin/sh\nprintf 'selected\\n' >> \"$CC_LOG\"\nexec \"$REAL_CC\" \"$@\"\n";
    executable_script(&compiler, wrapper);
    executable_script(&bin.join("clang"), wrapper);
    let path =
        std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let log = directory.0.join("compiler.log");
    let real_cc = std::env::var_os("CC").unwrap_or_else(|| "/usr/bin/clang".into());
    for (explicit, environment) in [
        (true, Some("./missing")),
        (false, Some(compiler.to_str().unwrap())),
        (false, Some("")),
        (false, None),
    ] {
        fs::write(&log, "").unwrap();
        let mut cmd = command(&directory.0);
        cmd.env("PATH", &path)
            .env("REAL_CC", &real_cc)
            .env("CC_LOG", &log)
            .env_remove("SUZ_CC")
            .args(["run", "input.suz"]);
        if explicit {
            cmd.arg("--cc").arg(&compiler);
        }
        if let Some(value) = environment {
            cmd.env("SUZ_CC", value);
        }
        code(cmd.output().unwrap(), 7);
        // 能力検査3回と翻訳単位12個・リンクが、すべて選んだコンパイラへ届く。
        assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 16);
        clean(&directory.0);
    }
    for value in ["./missing", "   ", "clang -O2", "~/clang", "$REAL_CC"] {
        fs::write(&log, "").unwrap();
        let result = code(
            command(&directory.0)
                .env("PATH", &path)
                .env("CC_LOG", &log)
                .env("REAL_CC", &real_cc)
                .env("SUZ_CC", value)
                .args(["run", "input.suz"])
                .output()
                .unwrap(),
            2,
        );
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("SUZ_CC") && error.contains(value), "{error}");
        assert!(error.contains("[tool.prerequisites]"), "{error}");
        assert!(fs::read_to_string(&log).unwrap().is_empty());
        clean(&directory.0);
    }
    executable_script(&compiler, "#!/bin/sh\nexit 1\n");
    let result = code(
        command(&directory.0)
            .env("PATH", &path)
            .env("SUZ_CC", &compiler)
            .args(["run", "input.suz"])
            .output()
            .unwrap(),
        2,
    );
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("SUZ_CC") && error.contains("compiler with spaces"),
        "{error}"
    );
    assert!(error.contains("[tool.c-compiler]"), "{error}");
    clean(&directory.0);
}

#[test]
fn check_and_emit_c_ignore_native_compiler_and_sdk_settings() {
    let directory = setup();
    let empty = directory.0.join("empty");
    fs::create_dir(&empty).unwrap();
    for verb in ["check", "emit-c"] {
        let mut cmd = command(&directory.0);
        cmd.env("PATH", &empty)
            .env("SUZ_CC", "missing compiler")
            .env("DEVELOPER_DIR", "missing SDK")
            .args([verb, "input.suz"]);
        if verb == "emit-c" {
            cmd.args(["-o", "emitted"]);
        }
        code(cmd.output().unwrap(), 0);
        clean(&directory.0);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn native_and_exported_builds_use_selected_sdk_for_compile_and_link() {
    use std::os::unix::fs::symlink;
    let directory = setup();
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .unwrap();
    assert!(sdk.status.success());
    let sdk = String::from_utf8(sdk.stdout).unwrap();
    let bin = directory.0.join("tools");
    fs::create_dir(&bin).unwrap();
    // SDKの選択は子プロセスの環境だけで切り替え、他の並列テストへ影響させない。
    executable_script(
        &bin.join("xcrun"),
        "#!/bin/sh\n[ \"$*\" = '--sdk macosx --show-sdk-path' ] || exit 9\nprintf '%s\\n' \"$DEVELOPER_DIR/sdk\"\n",
    );
    executable_script(
        &bin.join("compiler"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$CC_LOG.$$\"\nunset DEVELOPER_DIR\nexec \"$REAL_CC\" \"$@\"\n",
    );
    let path =
        std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let log = directory.0.join("args.log");
    code(
        command(&directory.0)
            .args(["emit-c", "input.suz", "-o", "emitted"])
            .output()
            .unwrap(),
        0,
    );
    for name in ["Xcode SDK", "CLT SDK"] {
        let developer = directory.0.join(name);
        fs::create_dir(&developer).unwrap();
        symlink(sdk.trim_end(), developer.join("sdk")).unwrap();
        for exported in [false, true] {
            fs::write(&log, "").unwrap();
            let mut cmd = if exported {
                let mut cmd = Command::new("/bin/bash");
                cmd.current_dir(directory.0.join("emitted")).args([
                    "scripts/build-c.sh",
                    "program.c",
                    "-o",
                    name,
                ]);
                for key in [
                    "CFLAGS",
                    "CPPFLAGS",
                    "LDFLAGS",
                    "SUZ_CFLAGS",
                    "SUZ_BUILD_JOBS",
                ] {
                    cmd.env_remove(key);
                }
                cmd
            } else {
                let mut cmd = command(&directory.0);
                cmd.args(["run", "input.suz"]);
                cmd
            };
            cmd.env("PATH", &path)
                .env("DEVELOPER_DIR", &developer)
                .env("CC_LOG", &log)
                .env("CC", bin.join("compiler"))
                .env("SUZ_CC", bin.join("compiler"))
                .env(
                    "REAL_CC",
                    std::env::var_os("CC").unwrap_or_else(|| "/usr/bin/clang".into()),
                );
            code(cmd.output().unwrap(), if exported { 0 } else { 7 });
            let logs: Vec<_> = fs::read_dir(&directory.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| {
                    p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("args.log.")
                })
                .collect();
            assert_eq!(logs.len(), if exported { 13 } else { 16 });
            for log in logs {
                let call = fs::read_to_string(&log).unwrap();
                fs::remove_file(log).unwrap();
                let args: Vec<_> = call.lines().collect();
                assert_eq!(args.iter().filter(|arg| **arg == "-isysroot").count(), 1);
                let position = args.iter().position(|arg| *arg == "-isysroot").unwrap();
                assert_eq!(args[position + 1], developer.join("sdk").to_str().unwrap());
                assert!(!args.contains(&"--no-default-config"));
            }
            if exported {
                code(
                    Command::new(directory.0.join("emitted").join(name))
                        .output()
                        .unwrap(),
                    7,
                );
            }
            clean(&directory.0);
        }
    }
    for script in [
        "#!/bin/sh\nexit 1\n",
        "#!/bin/sh\nprintf '\\n'\n",
        "#!/bin/sh\nprintf '/missing/sdk\\n'\n",
    ] {
        executable_script(&bin.join("xcrun"), script);
        fs::write(&log, "").unwrap();
        let result = code(
            command(&directory.0)
                .env("PATH", &path)
                .env("CC_LOG", &log)
                .env("SUZ_CC", bin.join("compiler"))
                .args(["run", "input.suz"])
                .output()
                .unwrap(),
            2,
        );
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            error.contains("SDK") && error.contains("[tool.prerequisites]"),
            "{error}"
        );
        assert!(fs::read_to_string(&log).unwrap().is_empty());
        clean(&directory.0);
    }
}

#[test]
fn native_probe_rejects_success_without_a_linked_executable() {
    let directory = setup();
    for verb in ["build", "run"] {
        for explicit in [false, true] {
            let mut cmd = command(&directory.0);
            cmd.args([verb, "input.suz"]);
            if verb == "build" {
                cmd.args(["-o", "program"]);
            }
            if explicit {
                cmd.args(["--cc", "/usr/bin/true"]);
            } else {
                cmd.env("SUZ_CC", "/usr/bin/true");
            }
            let output = code(cmd.output().unwrap(), 2);
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            assert!(
                diagnostic.contains("[tool.c-compiler]") && diagnostic.contains("/usr/bin/true"),
                "{diagnostic}"
            );
            assert!(
                diagnostic.contains(if explicit { "--cc" } else { "SUZ_CC" }),
                "{diagnostic}"
            );
            assert!(
                !diagnostic.contains("[tool.publish-output]"),
                "{diagnostic}"
            );
            assert!(!directory.0.join("program").exists());
            clean(&directory.0);
        }
    }
}
