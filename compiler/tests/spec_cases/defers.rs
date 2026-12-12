//! `defer`・`errdefer` の出口ごとの展開、値ブロック・error腕・作業領域との組み合わせを確かめる。
use crate::test_util::compile_and_run_c23;

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn infos(output: &std::process::Output) -> Vec<String> {
    stderr(output)
        .lines()
        .filter_map(|line| line.split_once(": ").map(|(_, message)| message.to_owned()))
        .collect()
}

#[test]
fn defer_bodies_expand_at_every_exit() {
    // 同じ本体を複数の出口へ展開しても、クロージャ・値ブロック・リダクション・recoverの
    // 補助関数とラベルが衝突しない。
    let source = r#"fnshape Calc(i64) -> i64

fn apply(f: fn Calc, value: i64) -> i64 {
    return f(value)
}

error Bad {
    No,
}

fn may(n: i64) -> i64 or Bad {
    if n < 0 {
        fail Bad.No
    }
    return n
}

fn work(xs: .[i64], n: i64) -> i64 or Bad {
    defer {
        fix v = expr {
            fix t = apply(fn [](a: i64) -> i64 { return a + 1 }, n)
            t * 2
        }
        fix ok = all[=> xs > 0]
        fix r = may(n - 3) or error {
            _ => {
                recover 0
            }
        }
        log info "defer v=${v} ok=${ok} r=${r} s=${sum[=> xs]}"
    }
    errdefer {
        log info "errdefer ${n}"
    }
    if n == 1 {
        return 10
    }
    if n == 2 {
        fail Bad.No
    }
    fix m = may(n - 10) or fail
    for i in 0..<2 {
        if i == 1 {
            return m
        }
    }
    return 0
}

fn main() -> u8 {
    fix xs: .[i64] = new #[1, 2, 3]
    for n in 1..<4 {
        fix r = work(xs, n) or -1
        log info "work(${n})=${r}"
    }
    fix s = work(xs, 12) or -1
    log info "work(12)=${s}"
    return 0
}
"#;
    let output = compile_and_run_c23(source, "defer-exits.suz");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        infos(&output),
        [
            "defer v=4 ok=true r=0 s=6",
            "work(1)=10",
            "errdefer 2",
            "defer v=6 ok=true r=0 s=6",
            "work(2)=-1",
            "errdefer 3",
            "defer v=8 ok=true r=0 s=6",
            "work(3)=-1",
            "defer v=26 ok=true r=9 s=6",
            "work(12)=2",
        ]
    );
}

#[test]
fn defers_in_value_blocks_and_error_arms() {
    let source = r#"error Bad {
    No,
    Other,
}

fn may(n: i32) -> i32 or Bad {
    if n == 0 {
        fail Bad.No
    }
    if n == 1 {
        fail Bad.Other
    }
    return n
}

fn handle(n: i32) -> i32 or Bad {
    errdefer { log info "errdefer ${n}" }
    defer { log info "defer ${n}" }
    fix value = may(n) or error {
        Bad.No => {
            defer { log info "arm defer" }
            recover 50
        }
        Bad.Other => {
            defer { log info "arm defer before fail" }
            fail Bad.Other
        }
    }
    fix picked = ifexpr value > 10 {
        defer { log info "if branch" }
        value
    } else {
        defer { log info "else branch" }
        value + 100
    }
    fix label = matchexpr picked {
        50 => expr {
            defer { log info "match arm" }
            1
        }
        _ => 2
    }
    return picked + label
}

fn main() -> u8 {
    for n in 0..<3 {
        fix r = handle(n as i32) or -1
        log info "handle(${n})=${r}"
    }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "defer-values.suz");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        infos(&output),
        [
            "arm defer",
            "if branch",
            "match arm",
            "defer 0",
            "handle(0)=51",
            "arm defer before fail",
            "defer 1",
            "errdefer 1",
            "handle(1)=-1",
            "else branch",
            "defer 2",
            "handle(2)=104",
        ]
    );
}

#[test]
fn defers_run_before_their_arena_is_reclaimed() {
    // 外側の後始末の確保は、内側の作業領域の回収の後に行い、後から巻き戻さない。
    let source = r#"struct Box {
    value: i32,
}

fn make(v: i32) -> mut Box {
    return new Box { value: v }
}

fn run(n: i32, sink: mut Box) -> i32 {
    var total: i32 = 0
    defer {
        fix b = make(100 + n)
        sink#value = b.value
        log info "outer defer ${b.value} total=${total}"
    }
    arena {
        fix p = make(1)
        defer { log info "inner arena defer ${p.value}" }
        arena {
            fix q = make(2)
            defer { log info "inmost defer ${q.value}" }
            if n > 0 {
                return q.value + p.value
            }
        }
        total = p.value
    }
    return total
}

fn main() -> u8 {
    fix sink = make(0)
    log info "run(1)=${run(1, sink)}"
    fix after = make(7)
    log info "sink=${sink.value} after=${after.value}"
    log info "run(0)=${run(0, sink)}"
    var i = 0
    while i < 3 {
        arena {
            defer { log info "iteration ${i}" }
            i += 1
            if i == 2 {
                continue
            }
        }
    }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "defer-arenas.suz");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        infos(&output),
        [
            "inmost defer 2",
            "inner arena defer 1",
            "outer defer 101 total=0",
            "run(1)=3",
            "sink=101 after=7",
            "inmost defer 2",
            "inner arena defer 1",
            "outer defer 100 total=1",
            "run(0)=1",
            "iteration 1",
            "iteration 2",
            "iteration 3",
        ]
    );
}

#[test]
fn defers_in_generic_functions_and_closures() {
    let source = r#"fnshape Step(i32) -> i32

fn twice(f: fn Step, value: i32) -> i32 {
    defer { log info "twice" }
    return f(f(value))
}

@needs T: ${}
fn show[T](value: T) -> T {
    defer { log info "show ${value}" }
    return value
}

fn main() -> u8 {
    fix a = twice(fn [](x: i32) -> i32 {
        defer { log info "step ${x}" }
        return x + 1
    }, 1)
    fix b = show(a)
    fix c = show(true)
    log info "a=${a} b=${b} c=${c}"
    return 0
}
"#;
    let output = compile_and_run_c23(source, "defer-generic.suz");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        infos(&output),
        [
            "step 1",
            "step 2",
            "twice",
            "show 3",
            "show true",
            "a=3 b=3 c=true"
        ]
    );
}

#[test]
fn functions_without_defer_keep_arena_cleanup_attributes() {
    let source = r#"fn plain() -> i32 {
    arena {
        return 1
    }
}

fn cleaned() -> i32 {
    defer { log info "done" }
    arena {
        return 2
    }
}

fn main() -> u8 {
    fix a = plain()
    fix b = cleaned()
    return 0
}
"#;
    let c = suz::compile_with_source_name(
        source.as_bytes(),
        suz::ArithmeticMode::Default,
        "defer-c.suz",
    )
    .unwrap()
    .c;
    // 関数は宣言順に番号を付けて生成する。
    let function = |id: usize| {
        let start = c
            .find(&format!(" suz_fn_{id}(void) {{"))
            .unwrap_or_else(|| panic!("function {id} in generated C"));
        let body = &c[start..];
        body[..body.find("\n}\n").unwrap()].to_owned()
    };
    let plain = function(0);
    let cleaned = function(1);
    assert!(plain.contains("cleanup(suz_arena_restore)"), "{plain}");
    assert!(!cleaned.contains("cleanup(suz_arena_restore)"), "{cleaned}");
    assert!(
        cleaned.contains("suz_arena_restore(&suz_arena_mark_d"),
        "{cleaned}"
    );
}
