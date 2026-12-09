//! 構造化並行の実行時の動作と設定。子の確保先の引き継ぎ、並列度の設定と生成Cへの埋め込み。
//! 主な対象規則: `[runtime.parallel]`、`[runtime.parallel-arena]`、`[tool.parallel]`。

use crate::test_util::TemporaryDirectory;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn suz(directory: &Path, arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_suz"));
    command.current_dir(directory).args(arguments);
    for name in ["CFLAGS", "CPPFLAGS", "LDFLAGS", "SUZ_CFLAGS"] {
        command.env_remove(name);
    }
    command.output().unwrap()
}

/// 子ごとの確保が小さいブロックに収まらず、子・孫が何度もブロックを足す。
const STRESS: &str = r#"fn build(tag: i32, n: i32) -> text {
    var t: text = textbuf "${tag}:"
    for i in 0..<n { t <- "${i % 10}" }
    return t
}
fn round(last: bool) -> i64 {
    var a: text = ""
    var b: text = ""
    var c: text = ""
    var d: text = ""
    parallel {
        spawn { a = build(1, 3000) }
        spawn { b = build(2, 5000) }
        spawn {
            parallel {
                spawn { c = build(3, 100) }
                spawn { d = build(4, 7000) }
            }
        }
    }
    var e: text = textbuf "after"
    e <- c
    if last { log info "${a}|${b}|${e}|${d}" }
    return len a + len b + len e + len d
}
fn main() -> u8 {
    var total: i64 = 0
    for k in 0..<30 {
        arena { total = total + round(k == 29) }
    }
    log info "${total}"
    return 0
}
"#;

#[test]
fn child_blocks_are_handed_over_identically_at_every_degree() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("main.suz"), STRESS).unwrap();
    let mut outputs = Vec::new();
    for degree in ["1", "2", "8", "auto"] {
        let run = suz(
            &directory.0,
            &[
                "run",
                "--parallel",
                degree,
                "--arena-initial",
                "4K",
                "--arena-grow",
                "4K",
                "main.suz",
            ],
        );
        assert!(run.status.success(), "{degree}: {run:?}");
        let stderr = String::from_utf8(run.stderr).unwrap();
        assert!(
            stderr.ends_with("info main.suz:31: 453390\n"),
            "{degree}: {stderr}"
        );
        outputs.push(stderr);
    }
    assert!(outputs.windows(2).all(|pair| pair[0] == pair[1]));
}

#[test]
fn parallel_settings_are_embedded_only_in_programs_with_parallel() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("main.suz"), STRESS).unwrap();
    fs::write(
        directory.0.join("plain.suz"),
        "fn main() -> u8 { return 0 }\n",
    )
    .unwrap();
    let emitted = suz(
        &directory.0,
        &[
            "emit-c",
            "--parallel",
            "3",
            "--parallel-prestart",
            "main.suz",
            "-o",
            "out",
        ],
    );
    assert!(emitted.status.success(), "{emitted:?}");
    let c = fs::read_to_string(directory.0.join("out/program.c")).unwrap();
    assert!(c.contains("#define SUZ_PARALLEL 1\n"));
    assert!(c.contains("suz_parallel_init(UINT64_C(3), true);"));
    assert!(directory.0.join("out/runtime/suz_parallel.c").is_file());
    let plain = suz(
        &directory.0,
        &["emit-c", "--parallel", "3", "plain.suz", "-o", "plain"],
    );
    assert!(plain.status.success(), "{plain:?}");
    let c = fs::read_to_string(directory.0.join("plain/program.c")).unwrap();
    assert!(!c.contains("SUZ_PARALLEL") && !c.contains("suz_parallel"));
    // 生成Cの手順でも、並行のランタイムを足してビルドできる。
    let built = Command::new("bash")
        .arg(directory.0.join("out/scripts/build-c.sh"))
        .arg(directory.0.join("out/program.c"))
        .arg("-o")
        .arg(directory.0.join("program"))
        .env_remove("SUZ_CFLAGS")
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let run = Command::new(directory.0.join("program")).output().unwrap();
    assert!(String::from_utf8(run.stderr).unwrap().ends_with("453390\n"));
}

#[test]
fn parallel_options_reject_invalid_duplicate_and_check_uses() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("main.suz"),
        "fn main() -> u8 { return 0 }\n",
    )
    .unwrap();
    for arguments in [
        &["run", "--parallel", "0", "main.suz"][..],
        &["run", "--parallel", "1025", "main.suz"],
        &["run", "--parallel", "+4", "main.suz"],
        &["run", "--parallel", "AUTO", "main.suz"],
        &["run", "--parallel"],
        &["run", "--parallel", "2", "--parallel", "2", "main.suz"],
        &[
            "run",
            "--parallel-prestart",
            "--parallel-prestart",
            "main.suz",
        ],
    ] {
        let output = suz(&directory.0, arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("[tool.parallel]"),
            "{arguments:?}: {output:?}"
        );
    }
    for arguments in [
        &["check", "--parallel", "2", "main.suz"][..],
        &["check", "--parallel-prestart", "main.suz"],
    ] {
        let output = suz(&directory.0, arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
    }
    for arguments in [
        &["run", "--parallel", "1", "main.suz"][..],
        &[
            "run",
            "--parallel",
            "1024",
            "--parallel-prestart",
            "main.suz",
        ],
        &["run", "--parallel", "auto", "main.suz"],
    ] {
        let output = suz(&directory.0, arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }
}
