//! `static fn` の候補の伝播と呼び出しの計算量、候補の集合ごとの呼び出しと元の形の一致。
//!
//! 主な対象規則: `[arena.static-candidates]`、`[arena.call-diagnostic]`、`[knob.ops]`。
use super::{COUNTS, Counts, FORCE_AGGREGATE};

/// 候補を入れる箇所と、読んで呼ぶ箇所の形。
#[derive(Clone, Copy)]
enum Form {
    /// 構造体のフィールドへ入れる関数を先に、読んで呼ぶ関数を後に宣言する。
    Field,
    /// 読んで呼ぶ関数を先に宣言する。候補は読んだ後に増える。
    Reverse,
    /// つまみの `#set` で入れ、`#latest` の結果のフィールドを呼ぶ。
    Knob,
    /// 候補を返す関数を通して入れ、局所変数へ読んでから呼ぶ。
    Returned,
    /// 読んで呼ぶ関数が自分を再帰で呼ぶ。
    Recursive,
}

fn program(writers: usize, readers: usize, form: Form) -> String {
    let mut out = String::from(
        "struct Node { v: i32 }\nfnshape Act(mut Node) -> void\nstruct Holder { k: static fn Act }\n",
    );
    for i in 0..writers {
        out.push_str(&format!(
            "fn c{i}(n: mut Node) -> void {{ n#v = {} }}\n",
            i % 100
        ));
    }
    let mut write = Vec::new();
    let mut read = Vec::new();
    for i in 0..writers {
        write.push(match form {
            Form::Knob => format!(
                "fn w{i}(h: mut knob Holder) -> void {{ h#set(Holder {{ k: fn c{i} }}) }}\n"
            ),
            Form::Returned => format!(
                "fn g{i}() -> static fn Act {{ return fn c{i} }}\nfn w{i}(h: mut Holder) -> void {{ h#k = g{i}() }}\n"
            ),
            _ => format!("fn w{i}(h: mut Holder) -> void {{ h#k = fn c{i} }}\n"),
        });
    }
    for i in 0..readers {
        read.push(match form {
            Form::Knob => format!(
                "fn r{i}(h: mut knob Holder, n: mut Node) -> void {{\n    fix x = h#latest()\n    x.k(n)\n}}\n"
            ),
            Form::Returned => format!(
                "fn r{i}(h: mut Holder, n: mut Node) -> void {{\n    fix f = h.k\n    f(n)\n}}\n"
            ),
            Form::Recursive => format!(
                "fn r{i}(h: mut Holder, n: mut Node, d: i32) -> void {{\n    h.k(n)\n    if d > 0 {{ r{i}(h, n, d - 1) }}\n}}\n"
            ),
            _ => format!("fn r{i}(h: mut Holder, n: mut Node) -> void {{ h.k(n) }}\n"),
        });
    }
    if matches!(form, Form::Reverse) {
        std::mem::swap(&mut write, &mut read);
    }
    out.extend(write);
    out.extend(read);
    out.push_str("fn main() -> u8 {\n    fix n = new Node { v: 1 }\n");
    out.push_str(match form {
        Form::Knob => "    fix h: mut knob Holder = new knob Holder { k: fn c0 }\n",
        _ => "    fix h = new Holder { k: fn c0 }\n",
    });
    for i in 0..writers {
        out.push_str(&format!("    w{i}(h)\n"));
    }
    for i in 0..readers {
        out.push_str(&match form {
            Form::Recursive => format!("    r{i}(h, n, 2)\n"),
            _ => format!("    r{i}(h, n)\n"),
        });
    }
    out.push_str("    return 0\n}\n");
    out
}

fn counts(source: &str) -> Counts {
    COUNTS.with(|counts| counts.set(Counts::default()));
    crate::compile(source.as_bytes()).unwrap_or_else(|error| panic!("{error}\n{source}"));
    COUNTS.with(|counts| counts.get())
}

/// 入れる箇所 K と読んで呼ぶ箇所 M に対して、候補の写し・箇所ごとの展開・読み手の再投入が
/// K + M に比例する。K × M では、K と M を倍にすると 4 倍になる。
#[test]
fn candidate_work_grows_with_the_sum_of_writers_and_readers() {
    for form in [
        Form::Field,
        Form::Reverse,
        Form::Knob,
        Form::Returned,
        Form::Recursive,
    ] {
        for (writers, readers) in [(40, 40), (40, 160), (160, 40)] {
            let small = counts(&program(writers, readers, form));
            let large = counts(&program(writers * 2, readers * 2, form));
            let bound = 6 * (writers + readers);
            for (name, small, large) in [
                ("copied", small.copied, large.copied),
                ("expanded", small.expanded, large.expanded),
                ("requeued", small.requeued, large.requeued),
            ] {
                assert!(
                    small <= bound && large <= 2 * bound && large <= 3 * small.max(1),
                    "{name}: {small} -> {large} (writers {writers}, readers {readers})"
                );
            }
            assert!(large.dispatchers <= 4, "{large:?}");
        }
    }
}

/// 片方だけを増やしても、もう片方の数に比例しない。
#[test]
fn candidate_work_for_one_side_does_not_depend_on_the_other() {
    let few = counts(&program(400, 2, Form::Field));
    let many = counts(&program(2, 400, Form::Field));
    assert!(few.expanded <= 3 * 400, "{few:?}");
    assert!(many.expanded <= 3 * 400, "{many:?}");
}

/// 結果の比較用の要約。違反は規則と位置と注記まで、警告は位置と規則と注記まで比べる。
fn outcome(source: &str, aggregate: Option<bool>) -> String {
    FORCE_AGGREGATE.with(|force| force.set(aggregate));
    let result = crate::compile_with_mode(source.as_bytes(), crate::ArithmeticMode::Default);
    FORCE_AGGREGATE.with(|force| force.set(None));
    match result {
        Ok(compilation) => {
            let mut text = String::from("ok\n");
            for warning in &compilation.warnings {
                text.push_str(&format!("{warning:?}\n"));
            }
            text.push_str(&compilation.c);
            text
        }
        Err(error) => format!("error {}\n{error}\n{:?}", error.rule(), error.related),
    }
}

/// 違反も警告もないかどうか。
fn clean(source: &str, aggregate: bool) -> (bool, bool) {
    FORCE_AGGREGATE.with(|force| force.set(Some(aggregate)));
    let result = crate::compile_with_mode(source.as_bytes(), crate::ArithmeticMode::Default);
    FORCE_AGGREGATE.with(|force| force.set(None));
    match result {
        Ok(compilation) => (
            true,
            compilation
                .warnings
                .iter()
                .all(|warning| !format!("{warning:?}").contains("arena.")),
        ),
        Err(_) => (false, false),
    }
}

/// 保存・返却・確保・ループ・再帰を持つ候補を、別々の保存場所と多くの箇所から呼ぶ。
fn mixed(seed: u64) -> String {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next = |bound: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % bound
    };
    let links = [
        "fn l0(a: mut Node, b: mut Node) -> void { if a.v == b.v { return } }",
        "fn l1(a: mut Node, b: mut Node) -> void { a#next = b }",
        "fn l2(a: mut Node, b: mut Node) -> void { b#next = a }",
        "fn l3(a: mut Node, b: mut Node) -> void { a#next = new Node { v: 3, next: nil } }",
        "fn l4(a: mut Node, b: mut Node) -> void { a#next = a }",
        "fn l5(a: mut Node, b: mut Node) -> void { fix t = new Node { v: 5, next: nil }\n    t#next = b }",
        "fn l6(a: mut Node, b: mut Node) -> void { relay(a, b) }",
    ];
    let makes = [
        "fn m0(a: mut Node) -> mut Node { return a }",
        "fn m1(a: mut Node) -> mut Node { return new Node { v: 1, next: nil } }",
        "fn m2(a: mut Node) -> mut Node { fix t = new Node { v: 2, next: a }\n    return t }",
        "fn m3(a: mut Node) -> mut Node { return deep(a, 2) }",
    ];
    let mut out = String::from(
        "struct Node { v: i32, next: mut? Node }\nfnshape Link(mut Node, mut Node) -> void\nfnshape Make(mut Node) -> mut Node\nstruct Hold { k: static fn Link, m: static fn Make }\nstruct Other { k: static fn Link }\n",
    );
    out.push_str("fn relay(a: mut Node, b: mut Node) -> void { a#next = b }\n");
    out.push_str(
        "fn deep(a: mut Node, d: i32) -> mut Node { if d > 0 { return deep(a, d - 1) }\n    return new Node { v: d, next: nil } }\n",
    );
    for link in links {
        out.push_str(link);
        out.push('\n');
    }
    for make in makes {
        out.push_str(make);
        out.push('\n');
    }
    let pick = |next: &mut dyn FnMut(u64) -> u64, prefix: &str, count: u64| {
        format!("{prefix}{}", next(count))
    };
    // 書き込み：フィールドごとに 2〜4 個の候補。
    let mut setters = String::new();
    for i in 0..2 + next(3) {
        setters.push_str(&format!(
            "fn sk{i}(h: mut Hold) -> void {{ h#k = fn {} }}\n",
            pick(&mut next, "l", links.len() as u64)
        ));
    }
    for i in 0..2 + next(3) {
        setters.push_str(&format!(
            "fn sm{i}(h: mut Hold) -> void {{ h#m = fn {} }}\n",
            pick(&mut next, "m", makes.len() as u64)
        ));
    }
    let other = pick(&mut next, "l", links.len() as u64);
    out.push_str(&setters);
    // 読み手：arena の中と外、ループの中、別の保存場所を混ぜる。
    let bodies = [
        "h.k(a, b)",
        "h.k(b, a)",
        "h.k(a, a)",
        "fix x = h.m(a)\n    if x.v == 0 { return }",
        "arena {\n        fix t = new Node { v: 9, next: nil }\n        h.k(a, t)\n    }",
        "arena {\n        fix t = new Node { v: 9, next: nil }\n        h.k(t, a)\n    }",
        "for i in 0..<2 {\n        fix y = h.m(a)\n    }",
        "for i in 0..<2 {\n        h.k(a, b)\n    }",
        "arena {\n        fix t = new Node { v: 9, next: nil }\n        fix y = h.m(t)\n        a#next = y\n    }",
        "o.k(a, b)",
        "fix f = h.k\n    f(a, b)",
        "arena {\n        fix t = new Node { v: 9, next: nil }\n        o.k(a, t)\n    }",
    ];
    let readers = 2 + next(4);
    for i in 0..readers {
        let body = bodies[next(bodies.len() as u64) as usize];
        out.push_str(&format!(
            "fn r{i}(h: mut Hold, o: mut Other, a: mut Node, b: mut Node) -> void {{\n    {body}\n}}\n"
        ));
    }
    out.push_str("fn main() -> u8 {\n    fix a = new Node { v: 1, next: nil }\n    fix b = new Node { v: 2, next: nil }\n");
    out.push_str("    fix h = new Hold { k: fn l0, m: fn m0 }\n");
    out.push_str(&format!("    fix o = new Other {{ k: fn {other} }}\n"));
    for line in setters.lines() {
        let name = &line[3..line.find('(').unwrap()];
        out.push_str(&format!("    {name}(h)\n"));
    }
    for i in 0..readers {
        if next(3) == 0 {
            out.push_str(&format!(
                "    arena {{\n        fix c = new Node {{ v: 3, next: nil }}\n        r{i}(h, o, c, a)\n    }}\n"
            ));
        } else {
            out.push_str(&format!("    r{i}(h, o, a, b)\n"));
        }
    }
    out.push_str("    return 0\n}\n");
    out
}

/// 候補の集合ごとの呼び出しで違反も警告もないことは、元の形で違反も警告もないことと一致する。
/// 一致しない場合でも、検査の結果は元の形で決める（`check_program` は元の形で検査し直す）。
#[test]
fn aggregate_calls_accept_exactly_what_expanded_calls_accept() {
    let mut kinds = std::collections::BTreeMap::new();
    COUNTS.with(|counts| counts.set(Counts::default()));
    for seed in 0..400 {
        let source = mixed(seed);
        let aggregate = clean(&source, true);
        let expanded = clean(&source, false);
        assert_eq!(aggregate, expanded, "seed {seed}\n{source}");
        *kinds.entry(expanded).or_insert(0) += 1;
    }
    // 受理・警告・拒否のどれも試していて、候補の集合ごとの呼び出しを実際に使っている。
    assert!(kinds.len() >= 3, "{kinds:?}");
    let counts = COUNTS.with(|counts| counts.get());
    assert!(counts.dispatchers >= 100, "{counts:?}");
}

/// 実際の検査の結果（違反の位置・注記、警告、生成C）は、元の形の検査と同じ。
#[test]
fn diagnostics_and_warnings_match_the_expanded_form() {
    for seed in 0..120 {
        let source = mixed(seed);
        assert_eq!(
            outcome(&source, None),
            outcome(&source, Some(false)),
            "seed {seed}\n{source}"
        );
    }
}

/// 違反を置く場所。
#[derive(Clone, Copy)]
enum Violation {
    /// 候補と関係のない関数。
    Isolated,
    /// 読んで呼ぶ関数の1つが、作業領域の中で確保した値を候補へ渡す。
    Reader,
    /// main が、作業領域の中で確保した値を読んで呼ぶ関数の1つへ渡す。
    Main,
}

/// 候補 c0 は2つ目の引数を1つ目のフィールドへ保存する。違反は c0 の保存で起きる。
/// c0 は main の初期化と w0 の2か所で入れるので、診断はどちらの位置を示すかも比べる。
fn violating(writers: usize, readers: usize, at: Violation) -> String {
    let mut out = String::from(
        "struct Node { v: i32, next: mut? Node }\nfnshape Act(mut Node, mut Node) -> void\nstruct Holder { k: static fn Act }\nfn c0(a: mut Node, b: mut Node) -> void { a#next = b }\n",
    );
    for i in 1..writers {
        out.push_str(&format!(
            "fn c{i}(a: mut Node, b: mut Node) -> void {{ a#v = {i} }}\n"
        ));
    }
    for i in 0..writers {
        out.push_str(&format!(
            "fn w{i}(h: mut Holder) -> void {{ h#k = fn c{i} }}\n"
        ));
    }
    let middle = readers / 2;
    for i in 0..readers {
        if matches!(at, Violation::Reader) && i == middle {
            out.push_str(&format!("fn r{i}(h: mut Holder, n: mut Node) -> void {{\n    arena {{ fix t = new Node {{ v: 1, next: nil }}\n        h.k(n, t) }}\n}}\n"));
        } else {
            out.push_str(&format!(
                "fn r{i}(h: mut Holder, n: mut Node, m: mut Node) -> void {{ h.k(n, m) }}\n"
            ));
        }
    }
    if matches!(at, Violation::Isolated) {
        out.push_str("fn bad() -> mut Node {\n    arena { fix p = new Node { v: 1, next: nil }\n        return p }\n}\n");
    }
    out.push_str("fn main() -> u8 {\n    fix n = new Node { v: 1, next: nil }\n    fix h = new Holder { k: fn c0 }\n");
    for i in 0..writers {
        out.push_str(&format!("    w{i}(h)\n"));
    }
    for i in 0..readers {
        out.push_str(&match at {
            Violation::Reader if i == middle => format!("    r{i}(h, n)\n"),
            Violation::Main if i == middle => format!(
                "    arena {{ fix t = new Node {{ v: 2, next: nil }}\n        r{i}(h, n, t) }}\n"
            ),
            _ => format!("    r{i}(h, n, n)\n"),
        });
    }
    out.push_str("    return 0\n}\n");
    out
}

/// 候補が確保し、`loops` 個の読んで呼ぶ関数がループの中で呼ぶ。反復内確保の警告を出す。
fn warning(writers: usize, readers: usize, loops: usize) -> String {
    let mut out = String::from(
        "struct Node { v: i32, next: mut? Node }\nfnshape Act(mut Node) -> void\nstruct Holder { k: static fn Act }\n",
    );
    for i in 0..writers {
        out.push_str(&format!("fn c{i}(a: mut Node) -> void {{ fix t = new Node {{ v: {i}, next: nil }}\n    a#v = t.v }}\n"));
    }
    for i in 0..writers {
        out.push_str(&format!(
            "fn w{i}(h: mut Holder) -> void {{ h#k = fn c{i} }}\n"
        ));
    }
    for i in 0..readers {
        if i < loops {
            out.push_str(&format!("fn r{i}(h: mut Holder, n: mut Node) -> void {{\n    var j = 0\n    while j < 3 {{ h.k(n)\n        j = j + 1 }}\n}}\n"));
        } else {
            out.push_str(&format!(
                "fn r{i}(h: mut Holder, n: mut Node) -> void {{ h.k(n) }}\n"
            ));
        }
    }
    out.push_str("fn main() -> u8 {\n    fix n = new Node { v: 1, next: nil }\n    fix h = new Holder { k: fn c0 }\n");
    for i in 0..writers {
        out.push_str(&format!("    w{i}(h)\n"));
    }
    for i in 0..readers {
        out.push_str(&format!("    r{i}(h, n)\n"));
    }
    out.push_str("    return 0\n}\n");
    out
}

fn rejected_counts(source: &str) -> Counts {
    COUNTS.with(|counts| counts.set(Counts::default()));
    crate::compile(source.as_bytes()).expect_err(source);
    COUNTS.with(|counts| counts.get())
}

/// 違反を含むプログラムでも、診断の由来に関わる関数だけを展開し、K × M の展開をしない。
#[test]
fn rejected_programs_expand_only_the_diagnosed_calls() {
    for at in [Violation::Isolated, Violation::Reader, Violation::Main] {
        for (writers, readers) in [(40, 40), (40, 160), (160, 40)] {
            let small = rejected_counts(&violating(writers, readers, at));
            let large = rejected_counts(&violating(writers * 2, readers * 2, at));
            // 由来の関数を展開して検査し直す分だけ、受理するプログラムより多い。
            let bound = 10 * (writers + readers);
            for (name, small, large) in [
                ("copied", small.copied, large.copied),
                ("expanded", small.expanded, large.expanded),
                ("requeued", small.requeued, large.requeued),
            ] {
                assert!(
                    small <= bound && large <= 2 * bound && large <= 3 * small.max(1),
                    "{name}: {small} -> {large} (writers {writers}, readers {readers})"
                );
            }
            assert_eq!(large.fallbacks, 0, "{large:?}");
        }
    }
}

/// 候補の多い集合（共有の表を通る大きさ）でも、診断と警告は元の形の検査と同じ。
/// 同じ候補を2か所で入れたとき、元の形と同じく後から合流した位置を示す。
#[test]
fn diagnostics_with_many_candidates_match_the_expanded_form() {
    let mut sources = Vec::new();
    for at in [Violation::Isolated, Violation::Reader, Violation::Main] {
        sources.push(violating(20, 20, at));
    }
    sources.push(warning(20, 20, 1));
    sources.push(warning(20, 20, 20));
    for source in sources {
        assert_eq!(
            outcome(&source, None),
            outcome(&source, Some(false)),
            "{source}"
        );
    }
}
