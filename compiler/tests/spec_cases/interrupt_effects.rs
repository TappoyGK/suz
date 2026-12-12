//! `interrupt fn` から到達する呼び出しの検査で、同じ関数型への間接呼び出しが多い入力。
//! 候補を箇所ごとにたどり直さないことと、たどり直さなくても示す違反が変わらないこと。
//! 主な対象規則: `[interrupt.effect]`、`[interrupt.cost]`。
use std::fmt::Write;
use suz::ArithmeticMode;

/// 関数型 `Step` の候補を `count` 個作り、`main` ですべて値として取り出す。
/// 最後の候補の本体だけを `last_body` にする。
fn candidates(count: usize, last_body: &str) -> (String, String) {
    let mut declarations = String::from("fnshape Step(i32) -> i32\n");
    let mut main = String::from("fn main() -> u8 {\n    var total: i32 = 0\n");
    for index in 1..=count {
        let body = if index == count {
            last_body
        } else {
            "return x"
        };
        writeln!(declarations, "fn c{index}(x: i32) -> i32 {{ {body} }}").unwrap();
        writeln!(main, "    total = apply(fn c{index}, total)").unwrap();
    }
    main.push_str("    return total as u8 or 0\n}\n");
    (declarations, main)
}

/// 間接呼び出しを1つの関数に `count` 箇所並べ、`interrupt fn` から呼ぶ。
fn calls_in_one_function(count: usize, last_body: &str) -> String {
    let (mut source, main) = candidates(count, last_body);
    source.push_str("fn apply(f: fn Step, n: i32) -> i32 {\n    var s = n\n");
    for _ in 0..count {
        source.push_str("    s = f(s)\n");
    }
    source.push_str(
        "    return s\n}\ninterrupt fn tick(n: i32) -> i32 {\n    return apply(fn c1, n)\n}\n",
    );
    source + &main
}

/// 間接呼び出しを1箇所ずつ持つ `count` 個の関数を、1つの `interrupt fn` から順に呼ぶ。
fn calls_in_many_functions(count: usize, last_body: &str) -> String {
    let (mut source, main) = candidates(count, last_body);
    source.push_str("fn apply(f: fn Step, n: i32) -> i32 { return f(n) }\n");
    for index in 1..=count {
        writeln!(
            source,
            "fn step{index}(f: fn Step, n: i32) -> i32 {{ return f(n) }}"
        )
        .unwrap();
    }
    source.push_str("interrupt fn tick(n: i32) -> i32 {\n    var s = n\n");
    for index in 1..=count {
        writeln!(source, "    s = step{index}(fn c1, s)").unwrap();
    }
    source.push_str("    return s\n}\n");
    source + &main
}

#[test]
fn indirect_calls_of_one_function_type_scale_linearly() {
    // 時間は比の確認用に表示し、機械速度によるしきい値では合否を決めない。
    // 候補を箇所ごとにたどり直すと、箇所の数と候補の数の積に比例し、数を2倍にすると約4倍になる。
    type Workload = fn(usize, &str) -> String;
    let workloads: [(&str, Workload); 2] = [
        ("one function", calls_in_one_function),
        ("many functions", calls_in_many_functions),
    ];
    for (label, workload) in workloads {
        let mut previous = None;
        for count in [1000, 2000] {
            let source = workload(count, "return x");
            let start = std::time::Instant::now();
            suz::check_source(source.as_bytes(), ArithmeticMode::Default).unwrap();
            let elapsed = start.elapsed().as_secs_f64();
            if let Some(previous) = previous {
                eprintln!(
                    "{label}: {count} indirect calls, {elapsed:.3}s, ratio {:.2}",
                    elapsed / previous
                );
            }
            previous = Some(elapsed);
        }
    }
}

/// 2箇所目からの間接呼び出しで候補をたどり直さなくても、違反は最初の箇所で見つかる。
/// 関連診断は、違反の操作、入口から `apply` への呼び出し、最初の間接呼び出しの順に示す。
#[test]
fn violations_behind_repeated_indirect_calls_are_reported_at_the_first_call() {
    for (label, last_body, what) in [
        (
            "allocation",
            "arena { fix p = new (x) }\n    return x",
            "an arena block here [interrupt.effect]",
        ),
        (
            "recursion",
            "return apply(fn c1, x)",
            "a recursive call of 'apply' here [interrupt.effect]",
        ),
    ] {
        let source = calls_in_one_function(3, last_body);
        let error = suz::check_source(source.as_bytes(), ArithmeticMode::Default).unwrap_err();
        assert_eq!(error.rule(), "interrupt.effect", "{label}: {error}");
        let lines: Vec<&str> = source.lines().collect();
        let line_of = |text: &str| lines.iter().position(|line| line.contains(text)).unwrap() + 1;
        assert_eq!(error.line, line_of("interrupt fn tick"), "{label}: {error}");
        let related: Vec<(usize, &str)> = error
            .related
            .iter()
            .map(|note| (note.line, note.message()))
            .collect();
        let violation = if label == "allocation" {
            line_of("arena {")
        } else {
            line_of("return apply(fn c1, x)")
        };
        assert_eq!(
            related,
            [
                (violation, what),
                (
                    line_of("return apply(fn c1, n)"),
                    "'apply' is called here [interrupt.effect]"
                ),
                // 候補は宣言の順にたどる。c1・c2は違反がなく、c3で見つかる。
                (
                    line_of("    s = f(s)"),
                    "'c3' is called here [interrupt.effect]"
                ),
            ],
            "{label}: {error}"
        );
    }
}
