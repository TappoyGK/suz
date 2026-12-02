use super::native_cli::{clean, code, command, executable_script, setup};
use std::{fs, process::Command};

#[cfg(target_os = "macos")]
#[test]
fn build_modes_keep_ffi_environment_flags_sanitizers_and_lto() {
    let directory = setup();
    fs::write(directory.0.join("vendor.h"), "int twice(int value);\n").unwrap();
    fs::write(
        directory.0.join("vendor.c"),
        "int twice(int value) { return value * 2; }\n",
    )
    .unwrap();
    fs::write(directory.0.join("input.suz"), "extern \"vendor.h\" { fn twice(value: _int) -> _int }\nfn main() -> u8 { fix p = new (3 as u8)\ntrusted { if twice(.p as _int or 0) != 6 { return 1 } }\nreturn 0 }\n").unwrap();
    fs::write(
        directory.0.join("custom-env.c"),
        include_str!("../../../runtime/suz_env.c").replace("stderr", "stdout"),
    )
    .unwrap();
    let input = directory.0.join("input.suz");
    fs::write(
        &input,
        fs::read_to_string(&input)
            .unwrap()
            .replace("return 0", "log info \"custom environment\"\nreturn 0"),
    )
    .unwrap();
    let cc = std::env::var_os("CC").unwrap_or_else(|| "clang".into());
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .unwrap();
    assert!(sdk.status.success());
    let sdk = String::from_utf8(sdk.stdout).unwrap();
    code(
        Command::new(&cc)
            .current_dir(&directory.0)
            .args([
                "-isysroot",
                sdk.trim_end(),
                "-c",
                "vendor.c",
                "-o",
                "vendor.o",
            ])
            .output()
            .unwrap(),
        0,
    );
    let wrapper = directory.0.join("compiler");
    executable_script(
        &wrapper,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$CC_LOG/$$\"\nexec \"$REAL_CC\" \"$@\"\n",
    );
    let log = directory.0.join("calls");
    fs::create_dir(&log).unwrap();
    let ffi = [
        "--include-dir",
        ".",
        "--library-dir",
        ".",
        "--link-object",
        "vendor.o",
        "--link-library",
        "m",
    ];
    code(
        command(&directory.0)
            .args(["emit-c", "input.suz", "-o", "emitted", "--log-arena"])
            .args(ffi)
            .args(["--env", "custom-env.c"])
            .output()
            .unwrap(),
        0,
    );
    for jobs in [None, Some("1"), Some("2")] {
        for flag in ["-flto", "-fsanitize=address,undefined"] {
            for exported in [false, true] {
                let executable = directory.0.join("program");
                let mut cmd = if exported {
                    let mut cmd = Command::new("/bin/bash");
                    cmd.current_dir(directory.0.join("emitted"))
                        .args(["scripts/build-c.sh", "program.c", "-O2", "-o"])
                        .arg(&executable);
                    for key in ["CFLAGS", "CPPFLAGS", "LDFLAGS"] {
                        cmd.env_remove(key);
                    }
                    cmd
                } else {
                    let mut cmd = command(&directory.0);
                    cmd.args(["build", "input.suz", "-o", "program", "-O2", "--log-arena"])
                        .args(ffi)
                        .args(["--env", "custom-env.c"]);
                    cmd
                };
                cmd.env_remove("SUZ_BUILD_JOBS");
                if let Some(jobs) = jobs {
                    cmd.env("SUZ_BUILD_JOBS", jobs);
                }
                cmd.env("SUZ_CC", &wrapper)
                    .env("CC", &wrapper)
                    .env("REAL_CC", &cc)
                    .env("CC_LOG", &log)
                    .env("SUZ_CFLAGS", flag);
                code(cmd.output().unwrap(), 0);
                let run = code(Command::new(&executable).output().unwrap(), 0);
                assert!(
                    String::from_utf8_lossy(&run.stdout).contains("custom environment"),
                    "{run:?}"
                );
                fs::remove_file(executable).unwrap();
                let mut compilations = 0;
                let mut links = 0;
                let mut arena_report = false;
                for entry in fs::read_dir(&log).unwrap() {
                    let path = entry.unwrap().path();
                    let recorded = fs::read_to_string(&path).unwrap();
                    fs::remove_file(path).unwrap();
                    let args: Vec<_> = recorded.lines().collect();
                    if !args.contains(&flag) {
                        continue;
                    } // 追加フラグを使わない能力検査を除く。
                    assert!(args.contains(&"-isysroot"));
                    if args.contains(&"-c") {
                        compilations += 1;
                        assert!(args.contains(&"-I") && args.contains(&"-iquote"));
                        assert!(
                            !args.contains(&"-L")
                                && !args.contains(&"-Xlinker")
                                && !args.contains(&"-lm")
                        );
                        arena_report |= args.iter().any(|a| a.ends_with("/suz_arena_report.c"));
                    } else {
                        links += 1;
                        assert!(
                            args.contains(&"-L")
                                && args.contains(&"-Xlinker")
                                && args.contains(&"-lm")
                        );
                        if jobs == Some("1") {
                            assert!(args.contains(&"-I") && args.contains(&"-iquote"));
                            assert_eq!(args.iter().filter(|a| a.ends_with(".c")).count(), 13);
                            arena_report = args.iter().any(|a| a.ends_with("/suz_arena_report.c"));
                        } else {
                            assert!(!args.contains(&"-I") && !args.contains(&"-iquote"));
                        }
                    }
                }
                assert_eq!(
                    (compilations, links, arena_report),
                    (if jobs == Some("1") { 0 } else { 13 }, 1, true)
                );
                clean(&directory.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn parallel_compile_failures_report_in_source_order_without_linking() {
    let directory = setup();
    let wrapper = directory.0.join("compiler");
    executable_script(
        &wrapper,
        r#"#!/bin/bash
for arg in "$@"; do
    case "$arg" in
        */program.c)
            if [[ "$EXPECT_PARALLEL" == yes ]]; then
                # 時間で性能を判定せず、他の翻訳単位が開始できたことを確認する。
                for ((i=0; i<1000; i++)); do
                    [[ -f "$MARKER" ]] && break
                    sleep 0.01
                done
                [[ -f "$MARKER" ]] || { echo 'no concurrent compiler' >&2; exit 88; }
            fi
            echo 'first-unit-error' >&2; exit 1 ;;
        */suz_runtime.c) touch "$MARKER"; echo 'second-unit-error' >&2; exit 1 ;;
        */unit-0.o) touch "$LINK_MARKER" ;;
    esac
done
exec "$REAL_CC" "$@"
"#,
    );
    code(
        command(&directory.0)
            .args(["emit-c", "input.suz", "-o", "emitted"])
            .output()
            .unwrap(),
        0,
    );
    for exported in [false, true] {
        let marker = directory.0.join("started");
        let link = directory.0.join("linked");
        let mut cmd = if exported {
            let mut cmd = Command::new("/bin/bash");
            cmd.current_dir(directory.0.join("emitted")).args([
                "scripts/build-c.sh",
                "program.c",
                "-o",
                "program",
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
            cmd.args(["build", "input.suz", "-o", "program"]);
            cmd
        };
        cmd.env("CC", &wrapper)
            .env("SUZ_CC", &wrapper)
            .env(
                "REAL_CC",
                std::env::var_os("CC").unwrap_or_else(|| "clang".into()),
            )
            .env("MARKER", &marker)
            .env("LINK_MARKER", &link)
            .env(
                "EXPECT_PARALLEL",
                if std::thread::available_parallelism().unwrap().get() > 1 {
                    "yes"
                } else {
                    "no"
                },
            );
        let output = code(cmd.output().unwrap(), 4);
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        let first = diagnostic
            .find("first-unit-error")
            .expect("first unit diagnostic");
        let second = diagnostic
            .find("second-unit-error")
            .expect("second unit diagnostic");
        assert!(
            first < second && diagnostic.contains("[tool.c-compiler]"),
            "{diagnostic}"
        );
        assert!(!link.exists());
        fs::remove_file(marker).unwrap();
        clean(&directory.0);
    }
}

#[cfg(unix)]
#[test]
fn native_compiler_start_failures_have_one_diagnostic_and_exit_two() {
    let directory = setup();
    let wrapper = directory.0.join("vanish");
    let done = directory.0.join("done");
    for stage in ["probe", "compile", "link"] {
        for verb in ["build", "run"] {
            fs::create_dir(&done).unwrap();
            executable_script(
                &wrapper,
                r#"#!/bin/sh
"$REAL_CC" "$@" || exit $?
for arg in "$@"; do
    case "$arg" in
        */probe) [ "$VANISH_STAGE" != compile ] || rm -f "$0" ;;
        */unit-*.o)
            if [ "$VANISH_STAGE" = link ]; then
                touch "$DONE/${arg##*/}"
                set -- "$DONE"/*
                [ "$#" -ne 12 ] || rm -f "$0"
            fi ;;
    esac
done
"#,
            );
            if stage == "probe" {
                fs::remove_file(&wrapper).unwrap();
            }
            let mut cmd = command(&directory.0);
            cmd.args([verb, "input.suz", "--cc"])
                .arg(&wrapper)
                .env("VANISH_STAGE", stage)
                .env("DONE", &done)
                .env(
                    "REAL_CC",
                    std::env::var_os("CC").unwrap_or_else(|| "clang".into()),
                );
            if verb == "build" {
                cmd.args(["-o", "program"]);
            }
            let output = code(cmd.output().unwrap(), 2);
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            let lines: Vec<_> = diagnostic.lines().collect();
            assert_eq!(lines.len(), 2, "{stage}: {diagnostic}");
            assert!(
                lines[0].starts_with("suz: cannot start Clang "),
                "{diagnostic}"
            );
            assert!(
                lines[0].contains(&wrapper.display().to_string()),
                "{diagnostic}"
            );
            assert!(lines[0].contains("selected by --cc"), "{diagnostic}");
            assert!(lines[0].ends_with("[tool.prerequisites]"), "{diagnostic}");
            assert_eq!(
                lines[1],
                "Install LLVM Clang: brew install llvm@23; select it with SUZ_CC or --cc"
            );
            assert!(!directory.0.join("program").exists());
            assert!(!wrapper.exists());
            clean(&directory.0);
            fs::remove_dir_all(&done).unwrap();
        }
    }
}

#[cfg(unix)]
#[test]
fn build_jobs_validate_decimal_values_and_select_one_invocation() {
    let directory = setup();
    let wrapper = directory.0.join("compiler");
    let calls = directory.0.join("calls");
    fs::create_dir(&calls).unwrap();
    executable_script(
        &wrapper,
        r#"#!/bin/sh
printf '%s\n' "$@" > "$CALLS/$$"
previous=''
for arg in "$@"; do
    if [ "$previous" = -o ]; then
        printf '#!/bin/sh\nexit 7\n' > "$arg"
        chmod +x "$arg"
    fi
    previous="$arg"
done
"#,
    );
    code(
        command(&directory.0)
            .args(["emit-c", "input.suz", "-o", "emitted"])
            .env("SUZ_BUILD_JOBS", "invalid")
            .output()
            .unwrap(),
        0,
    );
    code(
        command(&directory.0)
            .args(["check", "input.suz"])
            .env("SUZ_BUILD_JOBS", "invalid")
            .output()
            .unwrap(),
        0,
    );
    for value in [
        None,
        Some(""),
        Some("1"),
        Some("0001"),
        Some("2"),
        Some("999999999999999999999999999999999999"),
        Some("0"),
        Some("000"),
        Some("-1"),
        Some("+1"),
        Some(" 1"),
        Some("1 "),
        Some("1.0"),
        Some("1\n"),
        Some("１"),
    ] {
        let valid = value.is_none_or(|v| {
            v.is_empty() || v.bytes().all(|b| b.is_ascii_digit()) && v.bytes().any(|b| b != b'0')
        });
        for route in ["build", "run", "script"] {
            let mut cmd = if route == "script" {
                let mut cmd = Command::new("/bin/bash");
                cmd.current_dir(directory.0.join("emitted")).args([
                    "scripts/build-c.sh",
                    "program.c",
                    "-o",
                    "program",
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
                cmd.args([route, "input.suz"]);
                if route == "build" {
                    cmd.args(["-o", "program"]);
                }
                cmd
            };
            cmd.env("SUZ_CC", &wrapper)
                .env("CC", &wrapper)
                .env("CALLS", &calls);
            if let Some(value) = value {
                cmd.env("SUZ_BUILD_JOBS", value);
            }
            let result = code(
                cmd.output().unwrap(),
                if valid {
                    if route == "run" { 7 } else { 0 }
                } else {
                    2
                },
            );
            let count = fs::read_dir(&calls).unwrap().count();
            if valid {
                if let Some(value) = value.filter(|v| !v.is_empty()) {
                    let single = value.trim_start_matches('0') == "1";
                    assert_eq!(
                        count,
                        (if route == "script" { 0 } else { 3 }) + if single { 1 } else { 13 },
                        "{route} {value}"
                    );
                } else {
                    assert!(count > 0);
                }
            } else {
                let error = String::from_utf8_lossy(&result.stderr);
                assert!(
                    error.contains("[tool.c-build]") && error.contains(value.unwrap()),
                    "{error}"
                );
                assert_eq!(count, 0);
            }
            for entry in fs::read_dir(&calls).unwrap() {
                fs::remove_file(entry.unwrap().path()).unwrap();
            }
            for path in [
                directory.0.join("program"),
                directory.0.join("emitted/program"),
            ] {
                if path.exists() {
                    fs::remove_file(path).unwrap();
                }
            }
            clean(&directory.0);
        }
    }
}

#[cfg(unix)]
#[test]
fn single_invocation_keeps_compile_failure_and_start_failure_distinct() {
    let directory = setup();
    let wrapper = directory.0.join("compiler");
    code(
        command(&directory.0)
            .args(["emit-c", "input.suz", "-o", "emitted"])
            .output()
            .unwrap(),
        0,
    );
    for vanish in [false, true] {
        for route in ["build", "run", "script"] {
            if vanish && route == "script" {
                continue;
            }
            executable_script(
                &wrapper,
                r#"#!/bin/sh
for arg in "$@"; do
    case "$arg" in
        */program.c) echo 'single-invocation-error' >&2; exit 1 ;;
        */probe)
            "$REAL_CC" "$@" || exit $?
            if [ "$VANISH" = yes ]; then rm -f "$0"; fi
            exit 0 ;;
    esac
done
exec "$REAL_CC" "$@"
"#,
            );
            let mut cmd = if route == "script" {
                let mut cmd = Command::new("/bin/bash");
                cmd.current_dir(directory.0.join("emitted")).args([
                    "scripts/build-c.sh",
                    "program.c",
                    "-o",
                    "program",
                ]);
                for key in ["CFLAGS", "CPPFLAGS", "LDFLAGS", "SUZ_CFLAGS"] {
                    cmd.env_remove(key);
                }
                cmd
            } else {
                let mut cmd = command(&directory.0);
                cmd.args([route, "input.suz"]);
                if route == "build" {
                    cmd.args(["-o", "program"]);
                }
                cmd
            };
            let output = code(
                cmd.env("SUZ_BUILD_JOBS", "1")
                    .env("CC", &wrapper)
                    .env("SUZ_CC", &wrapper)
                    .env(
                        "REAL_CC",
                        std::env::var_os("CC").unwrap_or_else(|| "clang".into()),
                    )
                    .env("VANISH", if vanish { "yes" } else { "no" })
                    .output()
                    .unwrap(),
                if vanish { 2 } else { 4 },
            );
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains(if vanish {
                    "[tool.prerequisites]"
                } else {
                    "[tool.c-compiler]"
                }),
                "{error}"
            );
            if !vanish {
                assert!(error.contains("single-invocation-error"), "{error}");
            }
            clean(&directory.0);
        }
    }
}
