//! 定数配列・読み取り専用配列・nil許容配列参照を実行結果と生成C・拒否例で検査する。
use crate::test_util::compile_and_run_c23;

#[test]
fn constant_array_references_do_not_allocate_or_initialize_per_call() {
    // 実行結果だけでは、呼び出すたびの再確保や要素のコピーを検出できない。
    let c = suz::compile(
        br#"
fix TABLE: .[i32] = .[7; 1024]
fn table() -> .[i32] { return TABLE }
fn main() -> u8 {
    fix a = table()
    fix b = table()
    return ifexpr len a == len b { 0 } else { 1 }
}
"#,
    )
    .unwrap();
    assert!(
        !c.contains("suz_arena_alloc("),
        "constant array uses arena allocation"
    );
    assert_eq!(
        c.matches("static int32_t const suz_constant_array_")
            .count(),
        1,
        "constant array storage is duplicated"
    );
    assert!(!c.contains("memcpy("), "constant array elements are copied");
}

#[test]
fn mixed_constant_arrays_initialize_only_nonliteral_elements_at_startup() {
    // 値が同じでも、静的に置ける要素を起動時に代入し直すと起動の処理量が増える。
    let c = suz::compile(
        br#"
fix VALUES: .[f64] = .[1.0, nan, inf]
fn values() -> .[f64] { return VALUES }
fn main() -> u8 { fix a = values()
    return ifexpr len a == 3 { 0 } else { 1 }
}
"#,
    )
    .unwrap();
    let main = c.split("int main(void)").nth(1).unwrap();
    assert_eq!(
        main.matches("] = suz_f64(").count(),
        2,
        "nonfinite elements must be restored once"
    );
    assert!(
        !main.contains("[0] ="),
        "finite element is assigned at startup"
    );
    assert!(
        c.contains("[0] = (0x10000000000000p-52)"),
        "finite element has no static initializer"
    );
}

#[test]
fn readonly_conversion_evaluates_once_without_allocating_or_copying_elements() {
    // 実行結果だけでは変換時の余計な確保を検出できないので、生成Cも確認する。
    let source = r#"
struct Counter { calls: i32 }
struct Hold { values: #[i32] }
fn get(c: mut Counter, a: #[i32]) -> #[i32] {
    c#calls += 1
    return a
}
fn holder(c: mut Counter, a: #[i32]) -> Hold {
    c#calls += 1
    return Hold { values: a }
}
fn main() -> u8 {
    fix c = new Counter { calls: 0 }
    fix a: #[i32] = new #[7; 1024]
    fix read: .[i32] = get(c, a)
    a#[0] = 9
    if c.calls != 1 { return 1 }
    if (read.[0] or 0) != 9 { return 2 }
    fix field: .[i32] = holder(c, a).values
    if c.calls != 2 { return 3 }
    if (field.[0] or 0) != 9 { return 4 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).unwrap();
    assert_eq!(
        c.matches("suz_arena_alloc(").count(),
        2,
        "conversion allocates storage"
    );
    assert!(!c.contains("memcpy("), "conversion copies elements");
    let output = compile_and_run_c23(source, "readonly-conversion.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn readonly_conversion_reads_local_and_field_descriptors_directly() {
    // 最適化なしでも、単純な参照の変換にディスクリプター全体の一時コピーを入れない。
    let c = suz::compile(
        br#"
struct Hold { values: #[i32] }
struct Nested { hold: Hold }
fn parameter(a: #[i32; _, _]) -> .[i32; _, _] { return a }
fn local(a: #[i32]) -> .[i32] {
    var current = a
    var result: .[i32] = current
    current = a
    result = current
    return result
}
fn field(h: Nested) -> .[i32] { return h.hold.values }
fn indirect(h: mut Nested) -> .[i32] { return h.hold.values }
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c.contains("suz_cmp_"),
        "simple conversion creates a temporary"
    );
    assert!(c.contains("(suz_readonly_array_"), "conversion is missing");
}

#[test]
fn array_reference_value_storage_replaces_reference_without_copying_elements() {
    let source = r#"
fn replace_ro(slot: mut .[i32]) -> void {
    #slot = .[30, 40, 50]
}
fn replace_rw(slot: mut #[i32], next: #[i32]) -> void {
    #slot = next
}
fn main() -> u8 {
    fix initial: .[i32] = .[10, 20]
    fix ro_slot: mut .[i32] = new initial
    replace_ro(ro_slot)
    fix ro_items: .[i32] = .ro_slot
    if len ro_items != 3 || (ro_items.[0] or 0) != 30 || (ro_items.[2] or 0) != 50 { return 1 }
    if initial.[0] != 10 { return 2 }

    fix first: #[i32] = new #[1, 2]
    fix second: #[i32] = new #[7, 8, 9]
    fix rw_slot: mut #[i32] = new first
    (.rw_slot)#[0] = 99
    if first.[0] != 99 { return 3 }
    replace_rw(rw_slot, second)
    if first.[0] != 99 { return 4 }
    fix current: #[i32] = .rw_slot
    if len current != 3 || (current.[1] or 0) != 8 { return 5 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).unwrap();
    assert!(
        !c.contains("memcpy("),
        "storing array reference copies elements"
    );
    let output = compile_and_run_c23(source, "array-ref-storage.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 内側の権限を変える変換 mut #[i32] -> mut .[i32] は拒否する。
    let invariance = b"fn main() -> u8 {\n    fix a: #[i32] = new #[1]\n    fix q: mut #[i32] = new a\n    fix p: mut .[i32] = q\n    return 0\n}";
    let err = suz::compile(invariance).unwrap_err();
    assert_eq!(err.rule(), "type.expected", "{err}");

    // 内側arenaの配列参照を外側のスロットへ差し替える操作は寿命検査で拒否する。
    for escape in [
        "fn main() -> u8 {\n    fix outer: #[i32] = new #[1]\n    fix slot: mut #[i32] = new outer\n    arena {\n        fix inner: #[i32] = new #[2]\n        #slot = inner\n    }\n    return 0\n}",
        "fn main() -> u8 {\n    fix outer: .[i32] = .[1]\n    fix slot: mut .[i32] = new outer\n    arena {\n        fix inner: #[i32] = new #[2]\n        #slot = inner\n    }\n    return 0\n}",
    ] {
        let err = suz::compile(escape.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), "arena.store", "{escape}\n{err}");
    }
}

#[test]
fn readonly_array_arena_allocation_supports_runtime_values_and_enforces_lifetimes() {
    let source = r#"
struct Counter { v: i64 }
fn tick(c: mut Counter, x: i64) -> i64 {
    c#v = c.v * 10 + x
    return x
}
fn build(x: i32, n: len_t) -> .[i32] {
    return new .[x; n]
}
fn main() -> u8 {
    fix c = new Counter { v: 0 }
    fix a = new .[tick(c, 1), tick(c, 2), tick(c, 3)]
    if c.v != 123 || a.[0] != 1 || a.[2] != 3 { return 1 }

    fix rep = build(7, 4)
    if len rep != 4 || (rep.[3] or 0) != 7 { return 2 }

    fix zero = new .[0 as i32; 3]
    if zero.[0] != 0 || zero.[2] != 0 { return 3 }

    fix empty: .[i32] = new .[]
    if len empty != 0 { return 4 }

    fix x: i32 = 5
    fix grid = new .[[x, x + 1], [x + 2, x + 3]]
    if grid.[1].[1] != 8 { return 5 }

    // 静的な定数配列とarenaの読み取り専用配列を同じ変数で切り替えられる。
    var cur: .[i32] = .[10, 20]
    if (cur.[0] or 0) != 10 { return 6 }
    cur = a_sub(rep)
    if (cur.[0] or 0) != 7 { return 7 }
    return 0
}
fn a_sub(v: .[i32]) -> .[i32] { return v }
"#;
    let c = suz::compile(source.as_bytes()).unwrap();
    assert!(
        !c.contains("memcpy("),
        "readonly arena allocation copies elements"
    );
    let output = compile_and_run_c23(source, "readonly-arena-alloc.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 要素への書き込みは拒否する。
    let write_err = suz::compile(
        b"fn main() -> u8 {\n    fix x: i64 = 1\n    fix a = new .[x, 2]\n    a#[0] = 3\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(write_err.rule(), "array.readonly", "{write_err}");

    // arena外への不正な持ち出しは寿命検査で拒否する。
    let escape_err = suz::compile(
        b"fn main() -> u8 {\n    var saved: .[i64] = .[]\n    fix x: i64 = 1\n    arena {\n        saved = new .[x, 2]\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(escape_err.rule(), "arena.store", "{escape_err}");

    // 要素に含まれる内側arena参照の持ち出しも拒否する。
    let elem_escape = suz::compile(
        b"struct Boxed { v: i32 }\nfn main() -> u8 {\n    var saved: .[mut Boxed] = new .[]\n    arena {\n        fix b = new Boxed { v: 1 }\n        saved = new .[b]\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(elem_escape.rule(), "arena.store", "{elem_escape}");

    // 裸の .[...] に実行時の値を含めると定数配列の規則で拒否する。
    let bare_err = suz::compile(
        b"fn main() -> u8 {\n    fix x: i64 = 1\n    fix a = .[x, 2]\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(bare_err.rule(), "array.constant", "{bare_err}");
}

#[test]
fn nilable_readonly_arrays_support_let_conversions_branches_generics_and_nested_pointers() {
    let source = r#"
fn first_or[T](a: .[T]?, fallback: T) -> T {
    let items = a {
        return items.[0] or fallback
    }
    return fallback
}
fn maybe_view(flag: bool, rw: #[i32], opt_rw: #[i32]?) -> .[i32]? {
    if flag { return rw }
    return opt_rw
}
fn main() -> u8 {
    // 空配列とnilを区別する。
    fix empty_opt: .[i32]? = .[]
    let e = empty_opt {
        if len e != 0 { return 1 }
    } else { return 2 }

    fix absent: .[i32]? = nil
    let found = absent { return 3 }

    // .[T] -> .[T]?, #[T] -> .[T]?, #[T]? -> .[T]? を初期化・代入・引数・戻り値・分岐・型推論で揃える。
    fix ro: .[i32] = .[11, 22]
    fix rw: #[i32] = new #[33, 44]
    fix rw_opt: #[i32]? = rw
    fix rw_nil: #[i32]? = nil

    var cur: .[i32]? = ro
    if first_or(cur, 0) != 11 { return 4 }
    cur = rw
    if first_or(cur, 0) != 33 { return 5 }
    cur = rw_opt
    if first_or(cur, 0) != 33 { return 6 }
    cur = rw_nil
    if first_or(cur, 99) != 99 { return 7 }

    if first_or(maybe_view(true, rw, rw_nil), 0) != 33 { return 8 }
    if first_or(maybe_view(false, rw, rw_nil), 88) != 88 { return 9 }

    // 分岐の型合わせ: .[i32] と nil -> .[i32]?、#[i32]? と .[i32] -> .[i32]?
    fix b1 = ifexpr true { ro } else { nil }
    if first_or(b1, 0) != 11 { return 10 }
    fix b2 = ifexpr false { rw_opt } else { ro }
    if first_or(b2, 0) != 11 { return 11 }
    fix b3 = ifexpr true { rw_nil } else { ro }
    if first_or(b3, 77) != 77 { return 12 }

    // mut? .[T], mut .[T]?, mut? .[T]? の区別と、letが最外側だけを外すことの確認。
    fix slot_opt_inner: mut .[i32]? = new absent
    #slot_opt_inner = ro
    let v1 = .slot_opt_inner {
        if (v1.[1] or 0) != 22 { return 13 }
    } else { return 14 }

    fix both_opt: mut? .[i32]? = slot_opt_inner
    let nonnil_slot = both_opt {
        #nonnil_slot = nil
        let inner_val = .nonnil_slot { return 15 }
    } else { return 16 }

    return 0
}
"#;
    let output = compile_and_run_c23(source, "nilable-readonly-array.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 未確認の .[T]? への直接アクセスは拒否する。
    for (bad, rule) in [
        (
            "fn main() -> u8 {\n    fix a: .[i32]? = nil\n    fix n = len a\n    return 0\n}",
            "len.targets",
        ),
        (
            "fn main() -> u8 {\n    fix a: .[i32]? = nil\n    fix n = a.[0] or 0\n    return 0\n}",
            "array.value",
        ),
    ] {
        let err = suz::compile(bad.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{bad}\n{err}");
    }

    // mut? .[i32]? をletで確認しても内側の ? は外れない。
    let inner_still_nil = suz::compile(
        b"fn main() -> u8 {\n    fix a: .[i32]? = nil\n    fix p: mut? .[i32]? = new a\n    let q = p {\n        fix x: .[i32] = .q\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(inner_still_nil.rule(), "type.expected", "{inner_still_nil}");

    // 寿命検査: 内側arenaの .[T]? を外側へ保存できない。
    let escape = suz::compile(
        b"fn main() -> u8 {\n    var saved: .[i32]? = nil\n    arena {\n        fix inner: #[i32] = new #[1]\n        saved = inner\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(escape.rule(), "arena.store", "{escape}");
}

#[test]
fn constant_array_elements_stay_distinct_from_rows_and_diagnostics_are_specific() {
    let source = r#"
fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]
fn main() -> u8 {
    arena {
        fix a: #[.[i32]] = new #[.[1, 2], .[3, 4]]
        if (a.[0].[1] or 0) != 2 || (a.[1].[0] or 0) != 3 { return 1 }
        fix b = new #[.[10, 20], .[30]]
        if (b.[0].[1] or 0) != 20 || (b.[1].[0] or 0) != 30 { return 2 }
        fix rep: #[.[i32]] = new #[.[7, 8]; 2]
        if (rep.[1].[0] or 0) != 7 { return 3 }
        fix empty_rep: #[.[i32]] = new #[.[]; 2]
        if len empty_rep != 2 || len empty_rep.[0] != 0 { return 4 }
        fix grid: #[.[i32]; _, _] = new #[[.[1], .[2]], [.[3], .[4]]]
        if (grid.[1].[0].[0] or 0) != 3 || (grid.[1].[1].[0] or 0) != 4 { return 5 }
        if JAGGED.[0].[1] != 2 || JAGGED.[1].[0] != 3 { return 6 }
    }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "const-array-elements.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 要素の定数配列は読み取り専用であり、a.[0]#[0] = 9 を拒否する。
    let ro_elem_write = suz::compile(
        b"fn main() -> u8 {\n    arena {\n        fix a = new #[.[1 as i32, 2 as i32]]\n        a.[0]#[0] = 9\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(ro_elem_write.rule(), "array.readonly", "{ro_elem_write}");

    // 行 [...] と定数配列要素 .[...] の混在は拒否する。
    for mixed in [
        "fn main() -> u8 {\n    fix a = new #[.[1, 2], [3, 4]]\n    return 0\n}",
        "fn main() -> u8 {\n    fix a = new #[[1, 2], .[3, 4]]\n    return 0\n}",
    ] {
        let err = suz::compile(mixed.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), "array.enumeration", "{mixed}\n{err}");
    }

    // 裸の #[...] には new #[...] を案内する。
    let bare =
        suz::compile(b"fn main() -> u8 {\n    fix a = #[1, 2]\n    return 0\n}").unwrap_err();
    assert_eq!(bare.rule(), "array.new", "{bare}");
    assert!(bare.message().contains("new #[...]"), "{bare}");

    // 配列・text を指すポインタへの直接添字 (.pa.[0]) には (.p).[i] を案内する。
    let ptr_index = suz::compile(
        b"fn main() -> u8 {\n    arena {\n        fix pa: mut #[i64] = new (new #[5, 6])\n        fix x = .pa.[0]\n    }\n    return 0\n}",
    )
    .unwrap_err();
    // 対象の型の誤りは [array.index] で、対象の式 pa の先頭を指す（#392）。
    assert_eq!(ptr_index.rule(), "array.index", "{ptr_index}");
    assert_eq!((ptr_index.line, ptr_index.column), (4, 18), "{ptr_index}");
    assert!(ptr_index.message().contains("(.p).[i]"), "{ptr_index}");

    // 配列も text も指さないポインタ (mut i64) には (.p).[i] を案内しない。
    let scalar_ptr_index = suz::compile(
        b"fn main() -> u8 {\n    arena {\n        fix mp: mut i64 = new 5\n        fix x = mp.[0]\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(scalar_ptr_index.rule(), "array.index", "{scalar_ptr_index}");
    assert!(
        !scalar_ptr_index.message().contains("(.p).[i]"),
        "{scalar_ptr_index}"
    );

    // ジェネリック構造体の型引数に含まれる配列参照は #[T] / .[T] で表示する。
    let generic_diag = suz::compile(
        b"struct Boxed[T] { v: T }\nfn main() -> u8 {\n    arena {\n        fix rw: #[i32] = new #[1]\n        fix b = Boxed[.[i32]] { v: rw }\n        fix c: Boxed[#[i32]] = b\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(generic_diag.rule(), "type.expected", "{generic_diag}");
    assert!(
        generic_diag.message().contains("Boxed[#[i32]]")
            && generic_diag.message().contains("Boxed[.[i32]]"),
        "{generic_diag}"
    );
}

#[test]
fn constant_expression_array_refs_keep_known_lengths_across_chains_and_struct_fields() {
    let source = r#"
struct Cfg { xs: .[i32] }
fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]
fix CFG = Cfg { xs: .[10, 20] }
fix XS: .[i32] = CFG.xs
fix DEEP: .[.[.[i32]]] = .[.[.[1], .[2, 3]], .[.[4]]]
fix V: i32 = JAGGED.[1].[0]

fn main() -> u8 {
    if JAGGED.[1].[0] != 3 || V != 3 { return 1 }
    if JAGGED.[0:2].[1].[0] != 3 { return 2 }
    if CFG.xs.[1] != 20 || XS.[1] != 20 { return 3 }
    if DEEP.[0].[1].[1] != 3 { return 4 }
    var sum: i32 = 0
    for i in 0..<len JAGGED.[0] { sum += JAGGED.[0].[i] }
    for i in 0..<len CFG.xs { sum += CFG.xs.[i] }
    if sum != 33 { return 5 }
    if (JAGGED.[1].[5] or 9) != 9 { return 6 }
    if (JAGGED.[5] or .[9]).[0] != 9 { return 7 }
    if (CFG.xs.[0:5] or CFG.xs).[1] != 20 { return 8 }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "const-array-ref-bounds.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    for code in [
        "fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfn main() -> u8 {\n    fix x: i32 = JAGGED.[1].[0] or 0\n    return 0\n}",
        "fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfn main() -> u8 {\n    fix r = JAGGED.[1]\n    fix x: i32 = r.[0] or 0\n    return 0\n}",
        "fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfn main() -> u8 {\n    fix x: i32 = (JAGGED.[5] or .[9]).[0] or 7\n    return 0\n}",
        "struct Cfg { xs: .[i32] }\nfix CFG = Cfg { xs: .[1, 2] }\nfn main() -> u8 {\n    fix x: i32 = CFG.xs.[1] or 0\n    return 0\n}",
    ] {
        let warnings = suz::check_source(code.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        assert_eq!(warnings.len(), 1, "{code}\n{warnings:?}");
        assert_eq!(warnings[0].rule(), "array.redundant-handler", "{code}");
    }

    for (code, rule) in [
        (
            "fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfn main() -> u8 {\n    fix x: i32 = JAGGED.[1].[5]\n    return 0\n}",
            "array.constant-index",
        ),
        (
            "fn main() -> u8 {\n    arena {\n        fix a: .[.[i32]] = new .[.[1, 2], .[3]]\n        fix x: i32 = a.[1].[0]\n    }\n    return 0\n}",
            "array.access-handler",
        ),
        (
            "fn take(rows: .[.[i32]]) -> i32 {\n    return rows.[0].[0]\n}\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfn main() -> u8 {\n    var i: i64 = 1\n    fix x: i32 = JAGGED.[i].[0]\n    i = 0\n    return 0\n}",
            "array.access-handler",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }

    // トップレベルの定数配列への書き込みは、連鎖や構造体フィールドを経ても [array.readonly] で拒否する。
    for body in [
        "A#[0] = 5",
        "A#[0] += 5",
        "JAGGED.[0]#[0] = 5",
        "JAGGED#[0] = .[5]",
        "CFG.xs#[0] = 5",
        "G.[0]#[1] = 5",
    ] {
        let source = format!(
            "struct Cfg {{ xs: .[i32] }}\nfix A: .[i32] = .[1, 2]\nfix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfix G: .[i32; _, _] = .[[1, 2], [3, 4]]\nfix CFG = Cfg {{ xs: .[1, 2] }}\nfn main() -> u8 {{\n    {body}\n    return 0\n}}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "array.readonly", "{body}: {error}");
    }

    // 途中の段が範囲外になる連鎖の定数式・リテラル根・定数参照の同一性を検証する。
    let extra_ok = r#"
struct Cfg { xs: .[i32] }
fix A: .[i32] = .[1, 2]
fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]
fix CFG = Cfg { xs: .[10, 20] }
fix T: .[.[i32]] = .[A, A]
fix K: i64 = 7
fix V: i32 = JAGGED.[5].[0] or 9
fix W: i32 = A.[0:5].[0] or 8
fix R: .[i32] = JAGGED.[5].[0:1] or A

fn main() -> u8 {
    if V != 9 || W != 8 || R.[1] != 2 { return 1 }
    fix arr: .[i32] = .[0; JAGGED.[5].[0] or 2]
    if len arr != 2 { return 2 }
    if (JAGGED.[5].[0:1] or A).[1] != 2 { return 3 }
    if .[.[K], .[1 + 2, 3]].[1].[0] != 3 { return 4 }
    var t: i32 = 0
    for i in 0..<len CFG.xs { t += CFG.xs.[i] }
    for i in 0..<len T.[0] { t += T.[1].[i] }
    for i in 0..<len JAGGED.[0:1].[0] { t += JAGGED.[0:1].[0].[i] }
    for i in 0..<len A.[:] { t += A.[:].[i] }
    for i in 0..<len A.[0:2] { t += A.[0:2].[i] }
    if t != 42 { return 5 }
    return 0
}
"#;
    let output = compile_and_run_c23(extra_ok, "const-array-ref-extra.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    let code = "fix K: i64 = 7\nfn main() -> u8 {\n    fix x = .[.[K], .[1 + 2, 4]].[0].[1]\n    return 0\n}";
    let err = suz::compile(code.as_bytes()).unwrap_err();
    assert_eq!(err.rule(), "array.constant-index", "{code}\n{err}");
}

#[test]
fn top_level_constants_and_constant_arrays_support_nilable_readonly_arrays_and_nil() {
    let source = r#"
struct Opt { xs: .[i32]? }
struct Node { value: i32, next: mut? Node }
struct Wrap { d: .[#[i32]]? }
fix A: .[i32] = .[1, 2]
fix N1: .[i32]? = .[1, 2]
fix N2: .[i32]? = nil
fix N3: .[i32]? = A
fix N4: .[i32]? = N2
fix P1: mut? i32 = nil
fix P2: ref? i32 = P1
fix W1: #[i32]? = nil
fix W2: .[i32]? = W1
fix O1 = Opt { xs: .[1, 2] }
fix O2 = Opt { xs: nil }
fix O3 = Opt { xs: A }
fix O4 = O1 with { xs: nil }
fix O5 = O2 with { xs: .[7, 8] }
fix EMPTY = Node { value: 9, next: nil }
fix NA: .[.[i32]?] = .[.[1, 2], nil]
fix N5: .[i32]? = NA.[5] or nil
fix REP: .[.[i32]?] = .[nil; 3]
fix PTRS: .[mut? i32] = .[nil, P1]
fix WRS: .[#[i32]?] = .[nil, W1]
fix RW_OPT_ARR: .[.[#[i32]]?] = .[nil]
fix WRAPS: .[Wrap] = .[Wrap { d: nil }]
fix OS: .[Opt] = .[Opt { xs: .[1, 2] }, Opt { xs: nil }]
fix NODES: .[Node] = .[EMPTY]

fn main() -> u8 {
    let a = N1 { if a.[1] != 2 { return 1 } } else { return 2 }
    let a = N2 { return 3 }
    let a = N3 { if a.[0] != 1 { return 4 } } else { return 5 }
    let a = N4 { return 6 }
    let a = N5 { return 7 }
    let p = P1 { return 23 }
    let p = P2 { return 24 }
    let w = W1 { return 25 }
    let w = W2 { return 26 }
    let a = O1.xs { if a.[1] != 2 { return 8 } } else { return 9 }
    let a = O2.xs { return 10 }
    let a = O3.xs { if a.[0] != 1 { return 11 } } else { return 12 }
    let a = O4.xs { return 13 }
    let a = O5.xs { if a.[1] != 8 { return 14 } } else { return 15 }
    if EMPTY.value != 9 { return 27 }
    let n = EMPTY.next { return 28 }
    let a = NA.[0] { if a.[1] != 2 { return 16 } } else { return 17 }
    let a = NA.[1] { return 18 }
    let a = REP.[2] { return 19 }
    let p = PTRS.[1] { return 29 }
    let w = WRS.[1] { return 30 }
    let r = RW_OPT_ARR.[0] { return 33 }
    let d = WRAPS.[0].d { return 34 }
    let a = OS.[0].xs { if a.[0] != 1 { return 20 } } else { return 21 }
    let a = OS.[1].xs { return 22 }
    if NODES.[0].value != 9 { return 31 }
    let n = NODES.[0].next { return 32 }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "const-nilable-readonly.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 同じ内容の定数配列は非nil・nil許容で静的データを共有する。
    let dedup = suz::compile(
        b"fix A: .[i32] = .[1, 2]\nfix N: .[i32]? = .[1, 2]\nfn main() -> u8 {\n    let a = N { if A.[0] + a.[1] != 3 { return 1 } }\n    return 0\n}",
    )
    .unwrap();
    assert_eq!(
        dedup
            .matches("static int32_t const suz_constant_array_")
            .count(),
        1,
        "{dedup}"
    );

    for (code, rule) in [
        (
            "fix N: .[i32]? = .[1, 2]\nfn main() -> u8 { fix x = N.[0] or 0\nreturn 0 }",
            "array.value",
        ),
        (
            "fix N: .[i32]? = .[1, 2]\nfn main() -> u8 { fix x = len N\nreturn 0 }",
            "len.targets",
        ),
        (
            "fix N: .[i32]? = .[1, 2]\nfix A: .[i32] = N\nfn main() -> u8 { return 0 }",
            "type.expected",
        ),
        (
            "fix P: mut? i32 = new (1 as i32)\nfn main() -> u8 { return 0 }",
            "const.expression",
        ),
        (
            "fix R: ref? i32 = new (1 as i32)\nfn main() -> u8 { return 0 }",
            "const.expression",
        ),
        (
            "fix W: #[i32]? = new #[1]\nfn main() -> u8 { return 0 }",
            "const.expression",
        ),
        (
            "fix BAD: .[#[i32]] = .[]\nfn main() -> u8 { return 0 }",
            "array.constant",
        ),
        (
            "fix BAD: .[mut i32] = .[]\nfn main() -> u8 { return 0 }",
            "array.constant",
        ),
        (
            "fix BAD: .[.[#[i32]]?] = .[.[]]\nfn main() -> u8 { return 0 }",
            "array.constant",
        ),
        (
            "struct Wrap { d: .[#[i32]]? }\nfix BAD: .[Wrap] = .[Wrap { d: .[] }]\nfn main() -> u8 { return 0 }",
            "array.constant",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn range_resolution_preserves_constant_array_types_and_uses() {
    let body = r#"
fix HUES = .[196, 202]
fn main() -> u8 {
    fix h = HUES.[1]
    fix n = len HUES
    fix a = HUES
    var sum: i64 = 0
    for x in HUES { sum += x }
    if h != 202 || n != 2 || a.[0] != 196 || sum != 398 { return 1 }
    log info "${h}"
    return 0
}
"#;
    for prefix in ["", "range Band: u8 = 0..<16\n"] {
        let source = format!("{prefix}{body}");
        suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        let output = compile_and_run_c23(&source, "range-constant-array.suz");
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).ends_with(": 202\n"),
            "{output:?}"
        );
    }
}

#[test]
fn range_resolution_rebuilds_nested_generic_and_indexed_constant_array_types() {
    let source = r#"
range Band: u8 = 0..<16
range Slot: u8 = 2..=3
enum Key: u8 { A, B }
struct Point { x: i32, y: i32 }
struct Box[T] { value: T }
fix POINTS = .[Point { x: 7, y: 9 }]
fix COLUMNS = soa .[Point { x: 11, y: 13 }]
fix KEYED = .[17; Key]
fix RANGED = .[19; Slot]
fix NESTED = .[.[23, 29]]
fix BOXES = .[Box[i32] { value: 31 }]
fix WRAPPED = Box[.[i32]] { value: .[37, 41] }
fix WRAPPED_ALIAS = WRAPPED.value
fix WRAPPED_LEN = len WRAPPED.value
fix WRAPPED_SECOND = WRAPPED.value.[1]
fix LABEL = "kept"
fn main() -> u8 {
    if POINTS.[0].y != 9 { return 1 }
    if COLUMNS.[0].x != 11 { return 2 }
    if KEYED.[Key.B] != 17 { return 3 }
    fix slot: Slot = 3
    if RANGED.[slot] != 19 { return 4 }
    if NESTED.[0].[1] != 29 { return 5 }
    if BOXES.[0].value != 31 { return 6 }
    if WRAPPED.value.[1] != 41 { return 7 }
    if WRAPPED_ALIAS.[0] != 37 || WRAPPED_LEN != 2 || WRAPPED_SECOND != 41 { return 8 }
    log info "${LABEL}"
    return 0
}
"#;
    suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    let output = compile_and_run_c23(source, "range-constant-array-types.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).ends_with(": kept\n"),
        "{output:?}"
    );
}

#[test]
fn constant_array_arithmetic_warnings_survive_folding_once() {
    let source = "fix N: i32 = 9\nfix U: i64 = (N - 1) as i64\nfix T: .[i32] = .[4, N - 1]\nfn main() -> u8 {\n    fix t = T.[1]\n    return 0\n}\n";
    for suffix in ["", "range Band: u8 = 0..<16\n"] {
        let source = format!("{source}{suffix}");
        assert!(
            suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default)
                .unwrap()
                .is_empty()
        );
        let warnings = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
        assert_eq!(
            warnings
                .iter()
                .map(|w| (w.rule(), w.line, w.column))
                .collect::<Vec<_>>(),
            [
                ("diagnostic.arithmetic", 2, 17),
                ("diagnostic.arithmetic", 3, 24)
            ]
        );
        let error = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Deny).unwrap_err();
        assert_eq!(
            (error.rule(), error.line, error.column),
            ("diagnostic.arithmetic", 2, 17)
        );
        let handled = source.replace("N - 1", "(N - 1 or 0)");
        assert!(
            suz::check_source(handled.as_bytes(), suz::ArithmeticMode::Deny)
                .unwrap()
                .is_empty()
        );
        let array_only = source.replace("(N - 1) as i64", "8");
        let error =
            suz::check_source(array_only.as_bytes(), suz::ArithmeticMode::Deny).unwrap_err();
        assert_eq!(
            (error.rule(), error.line, error.column),
            ("diagnostic.arithmetic", 3, 24)
        );
    }
}
