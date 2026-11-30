use crate::{integer_bounds::INTEGER_BOUNDS, test_util::compile_and_run_c23};

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn function_calls_preserve_scalar_types_and_function_return_handlers() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!(
            "if identity_{ty}({min}) != {min} || identity_{ty}({max}) != {max} {{ return 1 }}\n"
        ));
    }
    source.push_str(
        r#"fix original: u8 = 2
    if copied(original) != 3 || original != 2 { return 2 }
    if narrow(300) != -7 || narrow(2) != 2 { return 3 }
    if checked(255) != 2.5 || checked(1) != 2.0 { return 4 }
    if identity_f32(1.5) != 1.5 || identity_f64(-inf) != -inf { return 5 }
    if identity_f32(nan) == identity_f32(nan) { return 6 }
    if identity_f64(-0.0) != 0.0 { return 7 }
    if not identity_bool(true) || identity_bool(false) { return 8 }
    return 0
}
fn copied(input: u8) -> u8 {
    var copy = input
    copy += 1
    return expr {
        fix result = copy
        result
    }
}
fn narrow(input: u16) -> i16 {
    fix small = input as u8 or return -7
    return small as i16
}
fn checked(input: u8) -> f64 {
    fix result = (input + 1) or return 2.5
    return result as f64
}
fn identity_f32(input: f32) -> f32 { return input }
fn identity_f64(input: f64) -> f64 { return input }
fn identity_bool(input: bool) -> bool { return input }
"#,
    );
    for (ty, _, _) in INTEGER_BOUNDS {
        source.push_str(&format!(
            "fn identity_{ty}(input: {ty}) -> {ty} {{ return input }}\n"
        ));
    }
    let output = compile_and_run_c23(&source, "functions.suz");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn calls_sequence_arguments_and_keep_recursive_temporaries_separate() {
    let source = r#"fn main() -> u8 {
    var counter: u8 = 0
    fix result = pair(expr {
        counter += 1
        counter
    }, expr {
        counter *= 2
        pair(counter, 3)
    })
    if result != 33 || counter != 2 { return 1 }
    if fib(8) != 21 { return 2 }
    fix selected = expr {
        fix local: u8 = 5
        pair(local, pair(local, 1))
    }
    if selected != 101 { return 3 }
    return 0
}
fn pair(left: u8, right: u8) -> u8 { return left * 10 + right }
fn fib(n: u8) -> u8 {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
"#;
    let output = compile_and_run_c23(source, "functions.suz");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn void_failure_returns_exit_only_the_called_function() {
    let source = r#"fn narrow(raw: u16) -> void {
    fix count = raw as u8 or return
    log info "cast=${count}"
}
fn increment(raw: u8) -> void {
    fix count = (raw + 1) or return
    log info "sum=${count}"
    return
}
fn main() -> u8 {
    narrow(300)
    narrow(3)
    increment(255)
    increment(3)
    return 0
}
"#;
    let output = compile_and_run_c23(source, "functions.suz");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    assert_eq!(
        output.stderr,
        b"info functions.suz:3: cast=3\ninfo functions.suz:7: sum=4\n"
    );
}

#[test]
fn functions_reject_invalid_parameters_void_values_and_returns() {
    for (declarations, body, rule) in [
        ("fn f(x: u8, x: u8) -> void {}", "", "fn.parameter-scope"),
        ("fn f(x: u8) -> void { x = 2 }", "", "fn.parameter"),
        (
            "fn f(x: u8) -> void { { fix x = 2 } }",
            "",
            "decl.shadowing",
        ),
        ("fn f(f: u8) -> void {}", "", "decl.shadowing"),
        (
            "fn name() -> u8 { return 0 }\nfn f(name: u8) -> void {}",
            "",
            "decl.shadowing",
        ),
        ("fn f() -> void {}\nfn f() -> void {}", "", "decl.duplicate"),
        ("fn f(x) -> void {}", "", "fn.parameter"),
        ("fn f(x: void) -> void {}", "", "type.void"),
        ("fn f() -> void {}", "fix x = f()", "type.void"),
        ("fn f() -> void {}", "f() == f()", "expr.operator-types"),
        ("fn f() -> void {}", "f() + f()", "expr.operator-types"),
        (
            "fn f() -> void {}",
            "fix x = matchexpr true {\ntrue => f()\nfalse => f()\n}",
            "branch.expression",
        ),
        ("fn f() -> void { return 0 }", "", "fn.return"),
        (
            "fn f() -> void {}\nfn g() -> void { return f() }",
            "",
            "fn.return",
        ),
        ("fn f() -> u8 { return }", "", "fn.return"),
        ("fn f() -> u8 { loop {} }", "", "fn.value-return-required"),
        (
            "fn f() -> void {\nfix x = 300 as u8 or return 0\n}",
            "",
            "fn.return",
        ),
        (
            "fn f() -> u8 {\nfix x = 300 as u8 or return\nreturn x\n}",
            "",
            "fn.return",
        ),
        ("fn f() -> void {}", "fix f = 1", "decl.shadowing"),
        ("", "unknown()", "fn.call"),
        ("", "fn nested() -> void {}", "decl.location"),
        ("return 1", "", "fn.return"),
        (
            "fn f(x: u8) -> u8 { return x }",
            "fix x = f(300 as u8 or return 0)",
            "expr.or-return-position",
        ),
    ] {
        let source = format!("{declarations}\nfn main() -> u8 {{\n{body}\nreturn 0\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(
            error.kind,
            suz::ErrorKind::InvalidSource,
            "{source}: {error}"
        );
        assert!(
            error.message().contains(&format!("[{rule}]")),
            "{source}: {error}"
        );
    }
}

#[test]
fn migrated_function_and_contract_error_derivatives() {
    for (id, source, rule, line, column) in [
        (
            "flow-059",
            r##"fn main() -> u8 {
    rev i in 0..<1 { return 3 }
}
"##
            .as_bytes(),
            "fn.fallthrough",
            3,
            1,
        ),
        (
            "flow-126",
            r##"@expects(true)
fnshape Callback(i32) -> i32

fn main() -> u8 {
    return 0
}
"##
            .as_bytes(),
            "contract.decl",
            2,
            1,
        ),
        (
            "flow-127",
            r##"@expects(true)
extern "stdlib.h" {
    fn abs(x: _int) -> _int
}

fn main() -> u8 {
    return 0
}
"##
            .as_bytes(),
            "contract.decl",
            2,
            1,
        ),
    ] {
        let error = suz::compile(source).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource, "{id}: {error}");
        assert_eq!(error.rule(), rule, "{id}: {error}");
        assert_eq!((error.line, error.column), (line, column), "{id}: {error}");
    }
}

#[test]
fn migrated_void_type_error_derivatives() {
    let error = suz::compile(
        r##"struct Item { value: void }

fn main() -> u8 { return 0 }
"##
        .as_bytes(),
    )
    .unwrap_err();
    assert_eq!(
        error.kind,
        suz::ErrorKind::InvalidSource,
        "type-005: {error}"
    );
    assert_eq!(error.rule(), "type.void", "type-005: {error}");
    assert_eq!((error.line, error.column), (1, 15), "type-005: {error}");
}

#[test]
fn generic_functions_and_methods_propagate_ensures_to_callers() {
    let accepted = r#"
@ensures(return <= len a)
fn count[T](a: .[T]) -> len_t {
    return len a
}

@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t {
    return k
}

struct Bag[T] {
    items: .[T],
}

@ensures(return <= len self.items)
fn Bag[T].size() -> len_t {
    return len self.items
}

fn last[T](a: .[T], fallback: T) -> T {
    fix k = count(a)
    if k > 0 {
        return a.[k - 1]
    }
    return fallback
}

@ensures(return >= 0)
fn clamp_nonneg(x: int) -> int {
    if x < 0 { return 0 }
    return x
}

@expects(v >= 0)
fn need_nonneg(v: i32) -> i32 {
    return v
}

fn main() -> u8 {
    fix t: .[i32] = .[10, 20, 30]
    // 型引数を推論する汎用関数の呼び出し
    fix k1 = count(t)
    fix r1 = take(t, k1)
    if r1 != 3 { return 1 }

    // 型引数を明示する汎用関数の呼び出し
    fix k2 = count[i32](t)
    fix r2 = take(t, k2)
    if r2 != 3 { return 2 }

    // 汎用構造体のメソッド
    fix b = Bag[i32] { items: t }
    fix k3 = b.size()
    fix r3 = take(b.items, k3)
    if r3 != 3 { return 3 }

    // 汎用関数の本体の中での @ensures 引き継ぎ
    if last(t, -1) != 30 { return 4 }

    // 数値汎用関数の @ensures 引き継ぎ
    fix c: i32 = clamp_nonneg(-5)
    if need_nonneg(c) != 0 { return 5 }

    return 0
}
"#;
    let output = compile_and_run_c23(accepted, "generic_ensures_propagate.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 引き継いだ条件は呼び出し時の実引数に結び付き、別の配列の長さでは証明が通らない。
    for (name, source, expected_rule) in [
        (
            "inferred_wrong_array",
            r#"
@ensures(return <= len a)
fn count[T](a: .[T]) -> len_t { return len a }
@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t { return k }
fn main() -> u8 {
    fix t: .[i32] = .[1, 2]
    fix other: .[i32] = .[1, 2, 3, 4]
    fix k = count(other)
    fix r = take(t, k)
    return 0
}
"#,
            "contract.expects",
        ),
        (
            "explicit_wrong_array",
            r#"
@ensures(return <= len a)
fn count[T](a: .[T]) -> len_t { return len a }
@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t { return k }
fn main() -> u8 {
    fix t: .[i32] = .[1, 2]
    fix other: .[i32] = .[1, 2, 3, 4]
    fix k = count[i32](other)
    fix r = take(t, k)
    return 0
}
"#,
            "contract.expects",
        ),
        (
            "generic_method_wrong_bag",
            r#"
@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t { return k }
struct Bag[T] { items: .[T] }
@ensures(return <= len self.items)
fn Bag[T].size() -> len_t { return len self.items }
fn main() -> u8 {
    fix b1 = Bag[i32] { items: .[1, 2] }
    fix b2 = Bag[i32] { items: .[1, 2, 3, 4] }
    fix k = b2.size()
    fix r = take(b1.items, k)
    return 0
}
"#,
            "contract.expects",
        ),
        (
            "inside_generic_wrong_array",
            r#"
@ensures(return <= len a)
fn count[T](a: .[T]) -> len_t { return len a }
fn bad_last[T](a: .[T], other: .[T], fallback: T) -> T {
    fix k = count(other)
    if k > 0 { return a.[k - 1] }
    return fallback
}
fn main() -> u8 {
    fix a: .[i32] = .[1, 2]
    fix b: .[i32] = .[1, 2, 3]
    fix r = bad_last(a, b, -1)
    return 0
}
"#,
            "array.access-handler",
        ),
    ] {
        let err = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(err.kind, suz::ErrorKind::InvalidSource, "{name}: {err}");
        assert_eq!(err.rule(), expected_rule, "{name}: {err}");
    }
}

#[test]
fn method_contracts_with_self_len_prove_expects_and_propagate_ensures() {
    let accepted = r#"
struct Bag { items: .[i32] }
struct Outer { bag: Bag }
struct Gbag[T] { items: .[T] }

@expects(i < len self.items)
fn Bag.get(i: len_t) -> i32 {
    return self.items.[i]
}

@expects(1 < len self.items)
fn Bag.second_via_self() -> i32 {
    return self.get(1)
}

@expects(i < len self.items)
fn Bag#seek(i: len_t) -> i32 {
    return self.items.[i]
}

@ensures(return <= len self.items)
fn Bag.size() -> len_t {
    return len self.items
}

@ensures(return <= len self.items)
fn Bag#shrink(short: .[i32]) -> len_t {
    self#items = short
    return len self.items
}

@expects(i < len self.items)
fn Gbag[T].get(i: len_t) -> T {
    return self.items.[i]
}

@ensures(return <= len self.items)
fn Gbag[T].size() -> len_t {
    return len self.items
}

@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t {
    return k
}

fn check_caller_shapes(b: Bag, i: len_t) -> i32 {
    var acc: i32 = 0
    if i < len b.items { acc += b.get(i) }
    if len b.items > i { acc += b.get(i) }
    if i + 1 < len b.items { acc += b.get(i) }
    if 0 < len b.items { acc += b.get(0) }
    for idx in 0..<len b.items {
        acc += b.get(idx)
    }
    return acc
}

fn check_literal_receiver(t: .[i32], i: len_t) -> i32 {
    if i < len t {
        return Bag { items: t }.get(i)
    }
    return -1
}

fn main() -> u8 {
    fix t: .[i32] = .[10, 20, 30]
    fix b = Bag { items: t }
    if check_caller_shapes(b, 1) != 20 + 20 + 20 + 10 + 60 { return 1 }
    if check_literal_receiver(t, 2) != 30 { return 2 }

    // fix / var / 汎用構造体 / メソッド内の self.get(1) / #メソッド
    if 1 < len b.items {
        if b.second_via_self() != 20 { return 3 }
    }
    var vb = Bag { items: t }
    if 2 < len vb.items {
        if vb#seek(2) != 30 { return 4 }
    }
    fix gb = Gbag[i32] { items: t }
    if 0 < len gb.items {
        if gb.get(0) != 10 { return 5 }
    }

    // @ensures の引き継ぎ：添字・切り出し・入れ子受け手・汎用構造体・連鎖メソッド呼び出し
    fix n = b.size()
    if n > 0 {
        if b.items.[n - 1] != 30 { return 6 }
        if b.get(n - 1) != 30 { return 7 }
    }
    fix sl = b.items.[0:n]
    if len sl != 3 { return 8 }

    var outer = Outer { bag: Bag { items: t } }
    fix on = outer.bag.size()
    if on > 0 {
        if outer.bag.items.[on - 1] != 30 { return 9 }
    }
    fix gn = gb.size()
    if gn > 0 {
        if gb.items.[gn - 1] != 30 { return 10 }
    }

    // #メソッドの @ensures 引き継ぎ（var / 入れ子 / 連続呼び出し）
    fix s1 = vb#shrink(.[5, 6, 7])
    if take(vb.items, s1) != 3 { return 11 }
    fix sl1 = vb.items.[0:s1]
    if len sl1 != 3 { return 12 }
    fix s2 = vb#shrink(.[99])
    fix sl2 = vb.items.[0:s2]
    if len sl2 != 1 { return 13 }
    if s2 > 0 {
        if vb.items.[s2 - 1] != 99 { return 14 }
    }

    fix os = outer.bag#shrink(.[42, 43])
    if take(outer.bag.items, os) != 2 { return 15 }
    if os > 0 {
        if outer.bag.items.[os - 1] != 43 { return 16 }
    }
    return 0
}
"#;
    let c = suz::compile(accepted.as_bytes()).unwrap();
    let dir = crate::test_util::TemporaryDirectory::new();
    let c_path = dir.0.join("case.c");
    std::fs::write(&c_path, c).unwrap();
    for opt in ["-O0", "-O2"] {
        let batch = crate::support::batch::Batch::build_with_flags(
            &dir.0,
            &[(0, c_path.clone())],
            1,
            &[
                opt,
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
            ],
        )
        .unwrap_or_else(|e| panic!("build failed ({opt}): {e}"));
        let output = batch.run(0).unwrap();
        assert!(output.status.success(), "{opt}: {output:?}");
    }

    // 誤った証明が通らないことを確認する拒否ケース。
    for (name, source, expected_rule) in [
        (
            "wrong_receiver_ensures",
            r#"
struct Bag { items: .[i32] }
@ensures(return <= len self.items)
fn Bag.size() -> len_t { return len self.items }
fn f(b1: Bag, b2: Bag) -> i32 {
    fix n = b1.size()
    if n > 0 { return b2.items.[n - 1] }
    return 0
}
fn main() -> u8 { return 0 }
"#,
            "array.access-handler",
        ),
        (
            "pre_call_fact_invalidated_by_mut_method",
            r#"
struct Bag { items: .[i32] }
fn Bag#shrink(short: .[i32]) -> void { self#items = short }
fn f(i: len_t) -> i32 {
    var b = Bag { items: .[1, 2, 3] }
    if i < len b.items {
        b#shrink(.[1])
        return b.items.[i]
    }
    return 0
}
fn main() -> u8 { return 0 }
"#,
            "array.access-handler",
        ),
        (
            "consecutive_mut_method_invalidates_previous_ensures",
            r#"
struct Bag { items: .[i32] }
@ensures(return <= len self.items)
fn Bag#shrink(short: .[i32]) -> len_t {
    self#items = short
    return len self.items
}
fn main() -> u8 {
    var b = Bag { items: .[1, 2, 3, 4] }
    fix n = b#shrink(.[1, 2, 3])
    fix m = b#shrink(.[1])
    fix bad = b.items.[0:n]
    if len bad == 0 && m == 0 { return 1 }
    return 0
}
"#,
            "array.access-handler",
        ),
        (
            "post_call_field_write_invalidates_ensures",
            r#"
struct Bag { items: .[i32] }
@ensures(return <= len self.items)
fn Bag#shrink(short: .[i32]) -> len_t {
    self#items = short
    return len self.items
}
@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t { return k }
fn main() -> u8 {
    var b = Bag { items: .[1, 2, 3] }
    fix n = b#shrink(.[1, 2])
    b#items = .[1]
    fix r = take(b.items, n)
    if r == 0 { return 1 }
    return 0
}
"#,
            "contract.expects",
        ),
        (
            "pointer_receiver_does_not_propagate_ensures",
            r#"
struct Bag { items: .[i32] }
@ensures(return <= len self.items)
fn Bag#shrink(short: .[i32]) -> len_t {
    self#items = short
    return len self.items
}
@expects(k <= len a)
fn take(a: .[i32], k: len_t) -> len_t { return k }
fn f(p: mut Bag) -> len_t {
    fix n = p#shrink(.[1, 2])
    return take(p.items, n)
}
fn main() -> u8 { return 0 }
"#,
            "contract.expects",
        ),
        (
            "pointer_in_field_does_not_propagate_ensures",
            r#"
struct Bag { items: .[i32] }
struct LinkHolder { link: mut Bag }
@ensures(return <= len self.items)
fn Bag#shrink(short: .[i32]) -> len_t {
    self#items = short
    return len self.items
}
fn f(h: LinkHolder) -> i32 {
    fix n = h.link#shrink(.[1, 2])
    if n > 0 { return h.link.items.[n - 1] }
    return 0
}
fn main() -> u8 { return 0 }
"#,
            "array.access-handler",
        ),
        (
            "pointer_receiver_does_not_use_term_comparison",
            r#"
struct Bag { items: .[i32] }
@expects(i < len self.items)
fn Bag.get(i: len_t) -> i32 { return self.items.[i] }
fn f(p: ref Bag, i: len_t) -> i32 {
    if i + 1 < len p.items {
        return p.get(i)
    }
    return 0
}
fn main() -> u8 { return 0 }
"#,
            "contract.expects",
        ),
    ] {
        let err = suz::compile(source.as_bytes()).expect_err(name);
        assert_eq!(err.kind, suz::ErrorKind::InvalidSource, "{name}: {err}");
        assert_eq!(err.rule(), expected_rule, "{name}: {err}");
    }
}
