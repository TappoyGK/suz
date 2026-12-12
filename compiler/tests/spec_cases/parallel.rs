//! 構造化並行の実行時の動作と設定。子の確保先の引き継ぎ、事前起動、並行の `log` と `symbol`、作業領域の上限と計測、
//! 並列度の設定と生成Cへの埋め込み、入れ子・同時の集まりの進行。
//! 主な対象規則: `[runtime.parallel]`、`[runtime.parallel-arena]`、`[runtime.parallel-shared]`、
//! `[tool.parallel]`、`[tool.parallel-arena]`、`[tool.arena-parallel]`、`[parallel.order]`、`[runtime.parallel-for]`、
//! `[runtime.parallel-schedule]`、`[runtime.log-fragments]`、`[runtime.panic-fragments]`。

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
fn prestarted_workers_give_the_same_result() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("main.suz"), STRESS).unwrap();
    for degree in ["1", "4"] {
        let run = suz(
            &directory.0,
            &[
                "run",
                "--parallel",
                degree,
                "--parallel-prestart",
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
    }
}

/// 子の `log` は、レコードを混ぜずに出力する（[parallel.order]）。出力のバッファの容量を超える
/// 長いレコードも、ほかのレコードを挟まずに出力する（[runtime.log-fragments]）。
#[test]
fn concurrent_logs_do_not_interleave_records() {
    let directory = TemporaryDirectory::new();
    // 2・3・4 バイトの文字を 1800 回並べ、4 KiB の容量を何度もまたぐ。
    let wide = "é€😀".repeat(1800);
    fs::write(
        directory.0.join("main.suz"),
        format!(
            r#"fn talk(tag: i32) -> void {{
    for i in 0..<300 {{
        log info "record-${{tag}}-${{i}}-abcdefghijklmnopqrstuvwxyz"
        if i % 50 == 0 {{ log warn "long-${{tag}}-${{i}}-{wide}" }}
    }}
}}
fn main() -> u8 {{
    parallel {{
        spawn {{ talk(1) }}
        spawn {{ talk(2) }}
        spawn {{ talk(3) }}
        spawn {{ talk(4) }}
    }}
    return 0
}}
"#
        ),
    )
    .unwrap();
    for degree in ["1", "2", "4", "auto"] {
        let run = suz(&directory.0, &["run", "--parallel", degree, "main.suz"]);
        assert!(run.status.success(), "{degree}: {run:?}");
        let stderr = String::from_utf8(run.stderr).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        let mut long = 0;
        for line in stderr.lines() {
            if let Some(rest) = line.strip_prefix("warn main.suz:4: long-") {
                let record = rest
                    .strip_suffix(&format!("-{wide}"))
                    .unwrap_or_else(|| panic!("{degree}: mixed long record: {line:?}"));
                assert!(seen.insert(format!("long-{record}")), "{record}");
                long += 1;
                continue;
            }
            let record = line
                .strip_prefix("info main.suz:3: record-")
                .and_then(|rest| rest.strip_suffix("-abcdefghijklmnopqrstuvwxyz"))
                .unwrap_or_else(|| panic!("{degree}: mixed record: {line:?}"));
            assert!(seen.insert(record.to_owned()), "{record}");
        }
        assert_eq!((seen.len(), long), (1224, 24), "{degree}");
    }
}

/// 子の `panic` の診断は、ほかの子のレコードと混ざらず、その後にレコードは出力されない
/// （[runtime.panic-fragments]）。
#[test]
fn concurrent_panic_is_the_last_whole_record() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("main.suz"),
        r#"fn talk(tag: i32) -> void {
    for i in 0..<2000 { log info "record-${tag}-${i}-abcdefghijklmnopqrstuvwxyz" }
}
fn stop() -> void {
    for i in 0..<500 {
        log info "record-9-${i}-abcdefghijklmnopqrstuvwxyz"
        if i == 400 { panic "stop-${i}-abcdefghijklmnopqrstuvwxyz" }
    }
}
fn main() -> u8 {
    parallel {
        spawn { talk(1) }
        spawn { talk(2) }
        spawn { stop() }
        spawn { talk(3) }
    }
    return 0
}
"#,
    )
    .unwrap();
    for degree in ["1", "4"] {
        let run = suz(&directory.0, &["run", "--parallel", degree, "main.suz"]);
        assert_eq!(run.status.code(), Some(101), "{degree}: {run:?}");
        let stderr = String::from_utf8(run.stderr).unwrap();
        let lines: Vec<&str> = stderr.lines().collect();
        let (last, records) = lines.split_last().unwrap();
        assert_eq!(
            *last, "panic main.suz:7:23: stop-400-abcdefghijklmnopqrstuvwxyz",
            "{degree}"
        );
        for line in records {
            assert!(
                line.strip_prefix("info main.suz:")
                    .and_then(|rest| rest.split_once(": record-"))
                    .is_some_and(|(_, rest)| rest.ends_with("-abcdefghijklmnopqrstuvwxyz")),
                "{degree}: mixed record: {line:?}"
            );
        }
    }
}

/// 複数の子が同時に `symbol` を作っても、同じ内容は同じ値になり、結果は並列度によらない
/// （[symbol.intern]・[parallel.order]）。
#[test]
fn concurrent_symbol_interning_gives_the_same_result_at_every_degree() {
    let directory = TemporaryDirectory::new();
    // 各子は、子ごとに別の内容（`own-…`）と、ほかの子と同じ内容（`shared-…`）を作り続ける。
    fs::write(
        directory.0.join("main.suz"),
        r#"fn intern(tag: i32, n: i32) -> i64 {
    var hits: i64 = 0
    for i in 0..<n {
        arena {
            fix own = textbuf "own-${tag}-${i}" as symbol
            fix shared = textbuf "shared-${i % 64}" as symbol
            fix again = textbuf "shared-${i % 64}" as symbol
            if shared == again { hits += 1 }
            if own != shared { hits += 1 }
        }
    }
    return hits
}
fn seven() -> i32 { return 7 }
fn main() -> u8 {
    var a: i64 = 0
    var b: i64 = 0
    var c: i64 = 0
    var d: i64 = 0
    var sa: symbol = "none"
    var sb: symbol = "none"
    var sc: symbol = "none"
    var sd: symbol = "none"
    parallel {
        spawn {
            a = intern(1, 3000)
            sa = textbuf "shared-${seven()}" as symbol
        }
        spawn {
            b = intern(2, 3000)
            sb = textbuf "shared-${seven()}" as symbol
        }
        spawn {
            c = intern(3, 3000)
            sc = textbuf "shared-${seven()}" as symbol
        }
        spawn {
            d = intern(4, 3000)
            sd = textbuf "shared-${seven()}" as symbol
        }
    }
    fix same = sa == sb && sb == sc && sc == sd && sd == "shared-7"
    log info "${a + b + c + d} ${same} ${sa}"
    return 0
}
"#,
    )
    .unwrap();
    for degree in ["1", "2", "8", "auto"] {
        let run = suz(&directory.0, &["run", "--parallel", degree, "main.suz"]);
        assert!(run.status.success(), "{degree}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stderr).unwrap(),
            "info main.suz:43: 24000 true shared-7\n",
            "{degree}"
        );
    }
}

/// `--arena-limit` は、親と子のブロックを合わせた容量に適用する（[tool.parallel-arena]）。
/// 子の確保は子専用のブロックから始まるため、`--arena-grow 0` では子が確保できない。
#[test]
fn arena_limit_counts_child_blocks_and_children_need_their_own_block() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("main.suz"),
        r#"fn build(n: i32) -> text {
    var t: text = textbuf "x"
    for i in 0..<n { t <- "0123456789" }
    return t
}
fn main() -> u8 {
    var a: text = ""
    var b: text = ""
    var c: text = ""
    var d: text = ""
    parallel {
        spawn { a = build(30000) }
        spawn { b = build(30000) }
        spawn { c = build(30000) }
        spawn { d = build(30000) }
    }
    log info "${len a + len b + len c + len d}"
    return 0
}
"#,
    )
    .unwrap();
    for degree in ["1", "4"] {
        let unlimited = suz(
            &directory.0,
            &[
                "run",
                "--parallel",
                degree,
                "--arena-grow",
                "64K",
                "main.suz",
            ],
        );
        assert!(unlimited.status.success(), "{degree}: {unlimited:?}");
        let limited = suz(
            &directory.0,
            &[
                "run",
                "--parallel",
                degree,
                "--arena-initial",
                "64K",
                "--arena-grow",
                "64K",
                "--arena-limit",
                "1M",
                "main.suz",
            ],
        );
        assert_eq!(limited.status.code(), Some(101), "{degree}: {limited:?}");
        let stderr = String::from_utf8(limited.stderr).unwrap();
        assert!(
            stderr.contains("[rt.arena-allocation]"),
            "{degree}: {stderr}"
        );
    }
    fs::write(
        directory.0.join("small.suz"),
        "fn main() -> u8 {\n    var t: text = \"\"\n    parallel {\n        spawn { t = textbuf \"ab\" }\n    }\n    log info \"${t}\"\n    return 0\n}\n",
    )
    .unwrap();
    let small = suz(
        &directory.0,
        &["run", "--parallel", "1", "--arena-grow", "0", "small.suz"],
    );
    assert_eq!(small.status.code(), Some(101), "{small:?}");
    assert!(
        String::from_utf8(small.stderr)
            .unwrap()
            .contains("small.suz:4:21: arena capacity exceeded")
    );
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
    assert!(c.contains("suz_parallel_init(UINT64_C(3), true, \"main.suz\", "));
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

/// 子の中の `arena` が使い、共有の空きの列へ戻したブロックも `blocks`・`expansions` に数える
/// （[tool.arena-parallel]）。
#[test]
fn arena_report_counts_blocks_used_inside_children() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("main.suz"),
        r#"fn main() -> u8 {
    var a: i32 = 0
    parallel {
        spawn { arena { fix u: text = textbuf "inner${1}" } }
        spawn { a = 1 }
    }
    return 0
}
"#,
    )
    .unwrap();
    for degree in ["1", "4"] {
        let run = suz(
            &directory.0,
            &[
                "run",
                "--parallel",
                degree,
                "--log-arena",
                "--log-arena-format",
                "summary",
                "main.suz",
            ],
        );
        assert!(run.status.success(), "{degree}: {run:?}");
        let stderr = String::from_utf8(run.stderr).unwrap();
        assert!(
            stderr.contains("reserved=134217728 blocks=2 expansions=1"),
            "{degree}: {stderr}"
        );
    }
}

/// `parallel for` の結果と選ぶエラーは、並列度・まとまりの分け方・最適化によらない
/// （[parallel.for]・[parallel.for-fail]・[runtime.parallel-for]）。
#[test]
fn parallel_for_results_do_not_depend_on_degree_or_optimization() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("main.suz"),
        r#"error Job { Small, Large }
@expects(disjoint(dst, src))
@expects(len dst == len src)
fn step(dst: #[i64], src: .[i64], fail_at: i64) -> void or Job {
    parallel for i, x in dst {
        defer { }
        if i as i64 == fail_at { fail Job.Large }
        if i as i64 == fail_at * 2 { fail Job.Small }
        if i % 7 == 3 { continue }
        dst#[i] = x + src.[i] * 3
    }
}
fn run(n: i32, fail_at: i64) -> i64 {
    fix dst = new #[1 as i64; n]
    fix src = new #[2 as i64; n]
    if len dst != len src { return -1 }
    var code: i64 = 0
    step(dst, src, fail_at) or error {
        Job.Small => { code = 1 }
        Job.Large => { code = 2 }
    }
    var total: i64 = 0
    for x in dst { total = total + x }
    return total * 10 + code
}
fn main() -> u8 {
    log info "${run(0, -1)} ${run(1, -1)} ${run(5000, -1)} ${run(5000, 1234)} ${run(5000, 4000)}"
    return 0
}
"#,
    )
    .unwrap();
    let mut outputs = Vec::new();
    for optimization in ["-O0", "-O2"] {
        for degree in ["1", "2", "3", "8", "auto"] {
            let run = suz(
                &directory.0,
                &["run", optimization, "--parallel", degree, "main.suz"],
            );
            assert!(run.status.success(), "{optimization} {degree}: {run:?}");
            outputs.push(String::from_utf8(run.stderr).unwrap());
        }
    }
    assert!(
        outputs.windows(2).all(|pair| pair[0] == pair[1]),
        "{outputs:?}"
    );
    assert!(
        outputs[0].ends_with("info main.suz:27: 0 70 307160 307042 307162\n"),
        "{}",
        outputs[0]
    );
}

/// すべてのワーカーが入れ子の `parallel` に入る形、同時に動く複数の集まり、スタックを使い回す短い集まりの列、
/// 早い失敗と遅い成功を混ぜる（[runtime.parallel-schedule]）。
const NESTED_GROUPS: &str = r#"error Job { Early, Late }
fn leaf(n: i64) -> i64 {
    var x: i64 = n % 1000003 + 1
    for j in 0..<(n % 40) { x = (x * 31 + 7) % 1000003 }
    return x
}
fn check(seed: i64, at: i64) -> void or Job {
    if seed == at { fail Job.Late }
}
fn inner(seed: i64, early: i64, late: i64) -> i64 or Job {
    var a: i64 = 0
    var b: i64 = 0
    var c: i64 = 0
    parallel {
        spawn { a = leaf(seed) }
        spawn {
            if seed == early { fail Job.Early }
            b = leaf(seed + 1)
        }
        spawn {
            parallel {
                spawn { c = leaf(seed + 2) }
                spawn { check(seed, late) or fail }
            }
        }
    }
    return a + b + c
}
fn round(out: #[i64], early: i64, late: i64) -> void or Job {
    parallel for i, x in out {
        fix v = inner(i as i64 * 7 + x % 5, early, late) or fail
        out#[i] = v % 1000
    }
}
fn run(n: i32, early: i64, late: i64) -> i64 {
    fix out = new #[0 as i64; n]
    var code: i64 = 0
    for k in 0..<20 {
        round(out, early, late) or error {
            Job.Early => { code = code + 1 }
            Job.Late => { code = code + 100 }
        }
    }
    var total: i64 = 0
    for x in out { total = total + x }
    return total * 100000 + code
}
fn main() -> u8 {
    log info "${run(0, -1, -1)} ${run(1, -1, -1)} ${run(64, -1, -1)} ${run(64, 21, 14)} ${run(64, 14, 21)} ${run(300, 2000, 70)}"
    return 0
}
"#;

/// 入れ子・同時の集まりの結果とエラーの選び方が、並列度によらない（[runtime.parallel-schedule]・[parallel.for-fail]）。
#[test]
fn nested_and_concurrent_groups_give_the_same_result_at_every_degree() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("main.suz"), NESTED_GROUPS).unwrap();
    for degree in ["1", "2", "3", "8", "auto"] {
        let run = suz(
            &directory.0,
            &["run", "-O2", "--parallel", degree, "main.suz"],
        );
        assert!(run.status.success(), "{degree}: {run:?}");
        assert_eq!(
            String::from_utf8(run.stderr).unwrap(),
            "info main.suz:49: 0 70300000 3058600000 2927702000 2927700020 15314402000\n",
            "{degree}"
        );
    }
}

/// 同じ実行を、同期の境界でほかのスレッドへ譲る試験用のランタイム（`SUZ_PARALLEL_STRESS`）と
/// ThreadSanitizer で検査する。取得・完了・離脱・睡眠の競合でも、止まらず、データ競合がなく、結果が同じになる。
#[test]
fn group_scheduling_has_no_data_race_or_deadlock_under_stress() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("main.suz"), NESTED_GROUPS).unwrap();
    let compiler = directory.0.join("cc-tsan");
    fs::write(
        &compiler,
        "#!/bin/sh\nexec clang -fsanitize=thread -DSUZ_PARALLEL_STRESS \"$@\"\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&compiler).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&compiler, permissions).unwrap();
    for degree in ["2", "5"] {
        let emitted = directory.0.join(format!("out-{degree}"));
        let output = suz(
            &directory.0,
            &[
                "emit-c",
                "--parallel",
                degree,
                "main.suz",
                "-o",
                emitted.to_str().unwrap(),
            ],
        );
        assert!(output.status.success(), "{output:?}");
        let binary = directory.0.join(format!("tsan-{degree}"));
        let output = Command::new("bash")
            .arg(emitted.join("scripts/build-c.sh"))
            .arg(emitted.join("program.c"))
            .arg("-o")
            .arg(&binary)
            .arg("-O2")
            .env("CC", &compiler)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let output = Command::new(&binary)
            .env("TSAN_OPTIONS", "halt_on_error=1")
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{degree}: {stderr}");
        assert!(!stderr.contains("ThreadSanitizer"), "{degree}: {stderr}");
        assert_eq!(
            stderr, "info main.suz:49: 0 70300000 3058600000 2927702000 2927700020 15314402000\n",
            "{degree}"
        );
    }
}
