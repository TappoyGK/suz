//! 配列の実体、境界検査の評価順、領域をまたぐ保存を実行結果と拒否例で検査する。
use crate::test_util::compile_and_run_c23;

#[test]
fn arrays_allocate_read_write_and_keep_empty_distinct_from_nil() {
    let output = compile_and_run_c23(
        r#"
fn read(a: #[i64], i: i64) -> i64 { return a.[i] or -1 }
fn cell(a: #[i64; _, _], y: i64, x: i64) -> i64 { return a.[y].[x] or -1 }
fn main() -> u8 {
    fix a = new #[2, 4, 6]
    a#[1] += 3
    if read(a, 1) != 7 { return 1 }
    if read(a, -1) != -1 { return 2 }
    fix grid = new #[[1, 2], [3, 4]]
    grid.[1]#[0] = 8
    if cell(grid, 1, 0) != 8 { return 3 }
    fix empty: #[i64]? = new #[]
    let p = empty { if len p != 0 { return 4 } } else { return 5 }
    fix absent: #[i64]? = nil
    let p = absent { return 6 }
    fix repeated = new #[9; 3]
    if read(repeated, 2) != 9 { return 7 }
    return 0
}
"#,
        "arrays.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_reference_lifetimes_follow_elements_aliases_and_function_calls() {
    let prefix = r#"
struct Node { v: i64 }
fn save(a: #[mut? Node], p: mut? Node) -> void { a#[0] = p }
fn read(a: #[mut? Node]) -> mut? Node { fix p = a.[0] or return nil
return p }
fn wrap(p: mut? Node) -> #[mut? Node] { return new #[p] }
"#;
    for body in [
        "a#[0] = new Node { v: 1 }",
        "fix alias = a\nalias#[0] = new Node { v: 1 }",
        "save(a, new Node { v: 1 })",
    ] {
        let source = format!(
            "{prefix}\nfn main() -> u8 {{ fix a: #[mut? Node] = new #[nil; 2]\narena {{ {body} }}\nreturn 0 }}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "arena.store", "{body}: {error}");
    }
    let source = format!(
        "{prefix}\nfn main() -> u8 {{ fix p = new Node {{ v: 7 }}\nfix a = wrap(p)\nlet v = read(a) {{ if v.v != 7 {{ return 1 }} }} else {{ return 2 }}\nreturn 0 }}"
    );
    let output = compile_and_run_c23(&source, "array-lifetimes.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_reads_short_circuit_indices_and_lower_return_handlers() {
    let output = compile_and_run_c23(
        r#"
struct Counter { v: i64 }
fn tick(c: mut Counter, n: i64) -> i64 { c#v += 1
    return n }
fn read(a: #[i64; _, _], c: mut Counter, y: i64) -> i64 {
    return a.[tick(c, y)].[tick(c, 0)] or tick(c, -1)
}
fn early(a: #[i64], i: i64) -> i64 {
    fix v = a.[i] or return 42
    return v
}
fn main() -> u8 {
    fix c = new Counter { v: 0 }
    fix a = new #[5; 2, 3]
    if read(a, c, -1) != -1 { return 1 }
    if c.v != 2 { return 2 }
    c#v = 0
    if read(a, c, 0) != 5 { return 3 }
    if c.v != 2 { return 4 }
    fix b = new #[1]
    if early(b, 9) != 42 { return 5 }
    return 0
}
"#,
        "array-order.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_elements_support_structs_generics_and_function_values() {
    let output = compile_and_run_c23(
        r#"
struct Box[T] { v: T }
fnshape Read(#[i64], i64) -> i64
fn read[T](a: #[T], i: i64, otherwise: T) -> T { return a.[i] or otherwise }
@needs T: len() -> len_t
fn count[T](a: T) -> len_t { return len a }
fn reader(a: #[i64], i: i64) -> i64 { return a.[i] or -1 }
fn main() -> u8 {
    fix a = new #[Box[i32] { v: 2 }; 3]
    a.[1]#v = 7
    fix b = read(a, 1, Box[i32] { v: 0 })
    if b.v != 7 { return 1 }
    if count(a) != 3 { return 2 }
    fix fs: #[static fn Read] = new #[fn reader]
    fix f = fs.[0]
    fix numbers = new #[8]
    if f(numbers, 0) != 8 { return 3 }
    return 0
}
"#,
        "array-types.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_types_initializers_and_recursive_dependencies_are_checked() {
    for (declarations, body, rule) in [
        ("", "fix a = new #[]", "array.initializer-type"),
        ("", "fix a: #[i32; _, _] = new #[]", "array.type"),
        ("", "fix a = new #[[1, 2], [3]]", "array.enumeration"),
        ("", "fix a = new #[[], []]", "array.enumeration"),
        ("", "fix a = new #[0; -1]", "array.layout"),
        ("", "fix a = new #[0; 2147483648]", "array.layout"),
        (
            "",
            "fix a = new #[0; 0, 2147483647, 2147483647, 2147483647]",
            "array.layout",
        ),
        (
            "",
            "fix a = new #[0; 2147483647, 2147483647]",
            "array.layout",
        ),
        (
            "",
            "fix small: i32 = 1\nfix a = new #[small, 2]",
            "array.initializer-type",
        ),
        (
            "",
            "fix a: #[i32] = new #[1]\nfix b: #[i64] = a",
            "type.expected",
        ),
        ("", "fix a: #[i32]? = nil\nfix n = len a", "len.targets"),
        (
            "struct Node { next: #[Node; _, _] }",
            "",
            "arena.recursive-struct",
        ),
    ] {
        let source = format!("{declarations}\nfn main() -> u8 {{ {body}\nreturn 0 }}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), rule, "{body}: {error}");
    }
    suz::compile(b"struct Node { next: #[Node] }\nfn main() -> u8 { fix root = Node { next: new #[] }\nreturn 0 }").unwrap();
}

#[test]
fn array_failures_precede_later_indices_and_assignment_values() {
    let cases = [
        (
            "a.[-1:1].[rhs()]#[rhs()] = rhs()",
            "start=-1 end=1 length=2",
        ),
        ("a.[2:1].[rhs()]#[rhs()] = rhs()", "start=2 end=1 length=2"),
        (
            "a.[-1].[:]#[rhs()] = rhs()",
            "dimension=1 index=-1 length=2",
        ),
        ("a.[0]#[3] = rhs()", "dimension=2 index=3 length=3"),
        ("a.[-1]#[rhs()] = rhs()", "dimension=1 index=-1 length=2"),
        (
            "fix huge: u64 = 18446744073709551615\na.[0]#[huge] = rhs()",
            "dimension=2 index=18446744073709551615 length=3",
        ),
    ];
    let sources = cases.iter().map(|(body, _)| {
        format!(
            "fn rhs() -> i64 {{ panic \"RHS evaluated\" }}\nfn main() -> u8 {{ fix a = new #[0; 2, 3]\n{body}\nreturn 0 }}"
        )
    }).collect::<Vec<_>>();
    let inputs = sources
        .iter()
        .map(|source| (source.as_str(), "array-bounds.suz"))
        .collect::<Vec<_>>();
    let outputs = crate::test_util::compile_and_run_c23_batch(&inputs);
    for ((body, reason), output) in cases.iter().zip(outputs) {
        assert!(!output.status.success(), "case {body}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(reason), "{body}: {stderr}");
        assert!(!stderr.contains("RHS evaluated"), "{body}: {stderr}");
    }
}

#[test]
fn array_initializers_evaluate_once_before_dimensions_even_when_empty() {
    let output = compile_and_run_c23(
        r#"
struct Counter { v: i64 }
fn tick(p: mut Counter, v: i64) -> i64 { p#v = p.v * 10 + v
    return v }
fn main() -> u8 {
    fix p = new Counter { v: 0 }
    fix a = new #[tick(p, 7); tick(p, 2), tick(p, 0)]
    if p.v != 720 { return 1 }
    if len a != 2 { return 2 }
    p#v = 0
    fix b = new #[[tick(p, 1), tick(p, 2)], [tick(p, 3), tick(p, 4)]]
    if p.v != 1234 { return 3 }
    return 0
}
"#,
        "array-init-order.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn runtime_dimensions_and_sizes_fail_before_allocating() {
    let cases = [
        ("a", "-1, 0", "dimension 1"),
        ("a", "2147483648, 0", "dimension 1"),
        ("a, b", "2147483647, 2147483647", "size_t"),
        ("0, a, b, a", "2147483647, 2147483647", "size_t"),
    ];
    let sources = cases.iter().map(|(dimensions, arguments, _)| {
        format!(
            "fn allocate(a: i64, b: i64) -> void {{ fix p = new #[0; {dimensions}] }}\nfn main() -> u8 {{ allocate({arguments})\nreturn 0 }}"
        )
    }).collect::<Vec<_>>();
    let inputs = sources
        .iter()
        .map(|source| (source.as_str(), "array-size.suz"))
        .collect::<Vec<_>>();
    let outputs = crate::test_util::compile_and_run_c23_batch(&inputs);
    for ((dimensions, arguments, reason), output) in cases.iter().zip(outputs) {
        assert!(
            !output.status.success(),
            "case {dimensions} ({arguments}): {output:?}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("rt.array-size") && stderr.contains(reason),
            "{dimensions} ({arguments}): {stderr}"
        );
    }
}

#[test]
fn writes_keep_the_original_element_and_read_the_old_value_before_rhs() {
    let output = compile_and_run_c23(
        r#"
struct Holder { a: #[i64] }
fn replace(h: mut Holder, replacement: #[i64]) -> i64 {
    h#a = replacement
    return 3
}
fn overwrite(a: #[i64]) -> i64 { a#[0] = 20
    return 5 }
fn read(a: #[i64], i: i64) -> i64 { return a.[i] or -1 }
fn main() -> u8 {
    fix a = new #[10]
    fix b = new #[100]
    fix h = new Holder { a: a }
    h.a#[0] += replace(h, b)
    if read(a, 0) != 13 { return 1 }
    if read(h.a, 0) != 100 { return 2 }
    a#[0] += overwrite(a)
    if read(a, 0) != 18 { return 3 }
    return 0
}
"#,
        "array-write-order.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn references_from_return_handlers_and_stored_function_values_keep_lifetime_checks() {
    for callback in [false, true] {
        let reader = if callback {
            "fix fs: #[static fn Read] = new #[fn get]\nfix f = fs.[0]\nfix p = f(a)"
        } else {
            "fix p = get(a)"
        };
        let source = format!(
            r#"
struct Node {{ v: i64 }}
struct Holder {{ p: mut? Node }}
fnshape Read(#[mut? Node]) -> mut? Node
fn get(a: #[mut? Node]) -> mut? Node {{
    fix p = a.[0] or return nil
    return p
}}
fn main() -> u8 {{
    fix h = new Holder {{ p: nil }}
    arena {{
        fix a: #[mut? Node] = new #[new Node {{ v: 1 }}]
        {reader}
        h#p = p
    }}
    return 0
}}
"#
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "arena.store", "{error}");
    }
}

#[test]
fn arrays_of_references_use_each_inner_array_length_and_share_its_storage() {
    let output = compile_and_run_c23(
        r#"
fn read(a: #[#[i64]], y: i64, x: i64) -> i64 { return a.[y].[x] or -1 }
fn main() -> u8 {
    fix short = new #[1]
    fix long = new #[2, 3]
    fix rows = new #[short, long]
    rows.[1]#[1] = 7
    if read(rows, 1, 1) != 7 { return 1 }
    if read(rows, 0, 1) != -1 { return 2 }
    if read(rows, -1, 0) != -1 { return 3 }
    return 0
}
"#,
        "arrays-of-references.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_element_fields_reject_shorter_lived_references() {
    let source = b"struct Node { v: i32 }\nstruct Item { p: mut? Node, n: i32 }\nfn main() -> u8 {\n    arena { fix a = new #[Item { p: nil, n: 0 }; 3]\n      arena { fix t = new Node { v: 2 }\n        a.[0]#p = t } }\n    return 0 }";
    let error = suz::compile(source).unwrap_err();
    assert_eq!(error.rule(), "arena.store", "{error}");
}

#[test]
fn array_source_diagnostics_are_not_internal_errors() {
    use std::{fs, process::Command};
    let directory = crate::test_util::TemporaryDirectory::new();
    for (source, rule) in [
        (
            "fn f() -> #[i32; n] { return new #[] }\nfn main() -> u8 { return 0 }",
            "array.dimension-bind",
        ),
        (
            "fn main() -> u8 { fix a = new #[0; 3]\na.[0] = 1\nreturn 0 }",
            "array.write",
        ),
    ] {
        let path = directory.0.join("source.suz");
        fs::write(&path, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_suz"))
            .arg("check")
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(message.contains(&format!("[{rule}]")), "{message}");
        if rule == "array.write" {
            assert!(message.contains("a#[i]"), "{message}");
        } else {
            assert!(message.contains("dimension names require"), "{message}");
        }
    }
}

#[test]
fn array_zero_initialization_preserves_negative_zero_and_nonzero_values() {
    let output = compile_and_run_c23(
        r#"
fn get(a: #[f64], i: i64) -> f64 { return a.[i] or 10.0 }
fn main() -> u8 {
    fix positive = new #[0.0; 4]
    fix negative = new #[-0.0; 4]
    fix filled = new #[1.5; 4]
    if get(positive, 3) != 0.0 { return 1 }
    if get(filled, 3) != 1.5 { return 2 }
    fix x = 1.0 / get(negative, 3)
    if x >= 0.0 { return 3 }
    return 0
}
"#,
        "array-zero.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_access_snapshots_mutable_references_across_index_calls_and_blocks() {
    let output = compile_and_run_c23(
        r#"
fnshape Index() -> i64
fn invoke(f: fn Index) -> i64 { return f() }
fn read(a: #[i64], i: i64) -> i64 { return a.[i] or -1 }
fn main() -> u8 {
    fix first = new #[10]
    fix second = new #[20]
    var current = first
    fix old = current.[invoke(fn [var current, second]() -> i64 {
        current = second
        return 0
    })] or -1
    if old != 10 || read(current, 0) != 20 { return 1 }
    current = first
    fix again = current.[expr { current = second
        0 }] or -1
    if again != 10 { return 2 }
    fix captured = invoke(fn [first]() -> i64 { return first.[0] })
    fix blocked = expr { fix n = read(second, 0)
        first.[0] + n }
    if captured != 10 || blocked != 30 { return 3 }
    fix grid = new #[[10], [20]]
    var row: i64 = 0
    fix original = grid.[row].[expr { row = 1
        0 }] or -1
    if original != 10 { return 4 }
    return 0
}
"#,
        "array-reference-snapshots.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_views_share_storage_and_compose_with_reads_and_writes() {
    let output = compile_and_run_c23(
        r#"
fn read(a: #[i64; _, _], y: i64, x: i64) -> i64 { return a.[y].[x] or -1 }
fn row(a: #[i64; _, _], y: i64) -> #[i64] {
    fix r = a.[y] or return new #[]
    return r
}
fn main() -> u8 {
    fix grid = new #[[1, 2, 3], [4, 5, 6]]
    fix r = row(grid, 1)
    r#[1] = 9
    if read(grid, 1, 1) != 9 { return 1 }
    fix view = grid.[1:2]
    view.[0]#[2] = 8
    if read(grid, 1, 2) != 8 { return 2 }
    fix full = grid.[:].[:]
    full.[0]#[0] = 7
    grid.[0:1].[0]#[1] = 10
    if read(grid, 0, 0) != 7 || read(grid, 0, 1) != 10 { return 3 }
    fix empty = grid.[2:2]
    if len empty != 0 { return 4 }
    fix missing = row(grid, 9)
    if len missing != 0 { return 5 }
    fix v = (grid.[0:1]).[0].[2]
    if v != 3 { return 6 }
    return 0
}
"#,
        "array-views.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_view_failure_skips_later_brackets_but_evaluates_both_slice_bounds() {
    let output = compile_and_run_c23(
        r#"
struct Counter { n: i64 }
fn tick(c: mut Counter, v: i64) -> i64 { c#n += 1
return v }
fn main() -> u8 {
    fix a = new #[7; 2, 3]
    fix c = new Counter { n: 0 }
    fix v = a.[tick(c, -1):tick(c, 2)].[tick(c, 0)].[tick(c, 0)] or tick(c, 99)
    if v != 99 || c.n != 3 { return 1 }
    c#n = 0
    fix w = a.[tick(c, 8)].[tick(c, 0):tick(c, 1)].[tick(c, 0)] or tick(c, 88)
    if w != 88 || c.n != 2 { return 2 }
    fix r = (a.[9] or new #[4; 3]).[1:2] or panic "slice"
    fix x = r.[0]
    if x != 4 { return 3 }
    return 0
}
"#,
        "array-view-order.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_iteration_reads_current_elements_and_handles_empty_rows() {
    let output = compile_and_run_c23(
        r#"
struct Node { n: i64 }
struct Holder { a: #[i64], calls: i64 }
fn source(h: mut Holder) -> #[i64] { h#calls += 1
return h.a }
fn main() -> u8 {
    fix original = new #[1, 2, 3]
    fix h = new Holder { a: original, calls: 0 }
    var sum: i64 = 0
    for value in source(h) {
        sum += value
        original#[2] = 9
        h#a = new #[99]
    }
    if sum != 12 || h.calls != 1 { return 1 }
    var order: i64 = 0
    rev value in original {
        if value == 2 { continue }
        order = order * 10 + value
    }
    if order != 91 { return 2 }
    fix grid = new #[[1, 2], [3, 4]]
    for row in grid { row#[0] += 10 }
    var rows: i64 = 0
    rev row in grid {
        fix v = row.[0]
        rows = rows * 100 + v
    }
    if rows != 1311 { return 3 }
    fix empty: #[i64] = new #[]
    for value in empty { return 4 }
    rev value in empty { return 5 }
    fix narrow = new #[0; 2, 0]
    var count: i64 = 0
    for row in narrow { if len row != 0 { return 6 }
        count += 1 }
    if count != 2 { return 7 }
    fix node = new Node { n: 5 }
    fix pointers = new #[node]
    for p in pointers { p#n += 1 }
    if node.n != 6 { return 8 }
    return 0
}
"#,
        "array-iteration.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_views_and_iteration_keep_the_original_storage_lifetime() {
    for update in [
        "fix row = a.[0]\nrow#[0] = new Node { n: 1, next: nil }",
        "fix view = a.[0:1]\nview.[0]#[0] = new Node { n: 1, next: nil }",
        "for row in a { row#[0] = new Node { n: 1, next: nil } }",
        "fix row = a.[0]\nfor p in row { let found = p { found#next = new Node { n: 1, next: nil } } }",
    ] {
        let source = format!(
            "struct Node {{ n: i64, next: mut? Node }}\nfn main() -> u8 {{ fix node = new Node {{ n: 0, next: nil }}\nfix a: #[mut? Node; _, _] = new #[node; 1, 2]\narena {{ {update} }}\nreturn 0 }}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "arena.store", "{update}: {error}");
    }
    for body in [
        "fix a = new #[1; 2, 3]\nresult = a.[0]",
        "fix a = new #[1; 3]\nresult = a.[:]",
    ] {
        let source = format!(
            "fn main() -> u8 {{ var result: #[i64]? = nil\narena {{ {body} }}\nreturn 0 }}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "arena.store", "{body}: {error}");
    }
}

#[test]
fn array_views_reject_missing_or_redundant_handlers_and_whole_view_writes() {
    for (body, rule) in [
        ("fix row = a.[2]", "array.access-handler"),
        ("fix slice = a.[0:3]", "array.access-handler"),
        ("a#[0] = a.[0]", "array.write"),
        ("a.[:] = a", "array.write"),
        ("a.[0:1] = a", "array.write"),
        ("(a.[:]) = a", "array.write"),
        ("fix row = a.[true] or panic \"row\"", "array.index"),
        ("fix slice = a.[0:false] or panic \"slice\"", "array.index"),
        ("var b = a\nfor row in b {}\nb = a", "for.bound-reference"),
    ] {
        let source = format!("fn main() -> u8 {{ fix a = new #[0; 2, 3]\n{body}\nreturn 0 }}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), rule, "{body}: {error}");
    }
    for body in ["fix full = a.[:] or a", "fix full = a.[:].[:] or a"] {
        let source = format!("fn main() -> u8 {{ fix a = new #[0; 2, 3]\n{body}\nreturn 0 }}");
        let warnings = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        assert_eq!(warnings.len(), 1, "{body}: {warnings:?}");
        assert_eq!(warnings[0].rule(), "array.redundant-handler");
    }
}

#[test]
fn array_slices_validate_wide_bounds_and_allow_empty_ends() {
    let output = compile_and_run_c23(
        r#"
fn length(a: #[i64], start: i64, end: u64) -> i64 {
    fix view = a.[start:end] or return -1
    return len view as i64
}
fn main() -> u8 {
    fix a = new #[1, 2, 3]
    if length(a, -1, 2) != -1 { return 1 }
    if length(a, 0, 18446744073709551615) != -1 { return 2 }
    if length(a, 2, 1) != -1 { return 3 }
    if length(a, 3, 3) != 0 { return 4 }
    fix left = a.[:2]
    fix right = a.[2:]
    if len left != 2 || len right != 1 { return 5 }
    fix empty: #[i64] = new #[]
    fix full = empty.[:]
    if len full != 0 { return 6 }
    return 0
}
"#,
        "array-slice-bounds.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_views_and_iteration_preserve_callable_origins() {
    for binding in [
        "fix row = fs.[0]\nfor f in row.[:] { h#p = f(a) }",
        "for row in fs { for f in row { h#p = f(a) } }",
    ] {
        let source = format!(
            r#"
struct Node {{ n: i64 }}
struct Holder {{ p: mut? Node }}
fnshape Read(#[mut? Node]) -> mut? Node
fn get(a: #[mut? Node]) -> mut? Node {{
    fix p = a.[0] or return nil
    return p
}}
fn main() -> u8 {{
    fix h = new Holder {{ p: nil }}
    arena {{
        fix a: #[mut? Node] = new #[new Node {{ n: 1 }}]
        fix fs: #[static fn Read; _, _] = new #[fn get; 1, 1]
        {binding}
    }}
    return 0
}}
"#
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "arena.store", "{binding}: {error}");
    }
}

#[test]
fn array_indices_keep_independent_arithmetic_types_across_accesses() {
    let output = compile_and_run_c23(
        r#"
fn f(g: #[u8; _, _], y: i32, x: i32) -> u8 {
    fix s = (g.[y - 1].[x] or 0) + (g.[y + 1].[x] or 0)
    fix t = (g.[y].[x - 1] or 0) + (g.[y].[x + 1] or 0)
    return s + t
}
fn slices(g: #[u8; _, _], y: i32, x: i32) -> u8 {
    return (g.[y - 1:y].[0].[x] or 0) + (g.[y:y + 1].[0].[x] or 0)
}
fn main() -> u8 {
    fix g = new #[1 as u8; 4, 4]
    if f(g, 1, 1) != 4 { return 1 }
    if slices(g, 1, 1) != 2 { return 2 }
    return 0
}
"#,
        "array-index-types.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn array_dimension_names_and_loop_bounds_control_handlers() {
    let output = compile_and_run_c23(
        r#"
fn diff(a: #[i64; n], out: #[i64; n]) -> void {
    for i in 1..<n { out#[i - 1] = a.[i] - a.[i - 1] }
}
fn rows(a: #[i64; h, w]) -> void {
    for y in 0..<h { for x in 0..<w { a.[y]#[x] += 1 } }
}
fn main() -> u8 {
    fix a = new #[1, 4, 9]
    fix out: #[i64; size] = new #[0; 3]
    diff(a, out)
    if out.[0] != 3 || out.[1] != 5 || size != 3 { return 1 }
    fix grid = new #[0; 2, 3]
    rows(grid)
    fix row = grid.[1]
    fix view = row.[1:3]
    rev i in 0..<len view { view#[i] += view.[i] }
    if grid.[1].[2] != 2 { return 2 }
    return 0
}
"#,
        "array-dimensions.suz",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn contract_dimension_names_resolve_to_callee_arguments_not_caller_locals() {
    let accepted = r#"
@expects(i < n)
fn at(a: .[i32; n], i: len_t) -> i32 {
    return a.[i]
}

@expects(i < len a)
fn at_len(a: .[i32], i: len_t) -> i32 {
    return a.[i]
}

@expects(len s <= len d)
fn copy_prefix_len(s: .[i32], d: #[i32]) -> void {
    for i in 0..<len s {
        d#[i] = s.[i]
    }
}

@expects(n > 0)
fn head(a: .[i32; n]) -> i32 {
    return a.[0]
}

@expects(n <= m)
fn copy_prefix(src: .[i32; n], dst: #[i32; m]) -> void {
    for i in 0..<n {
        dst#[i] = src.[i]
    }
}

@expects(y < h)
@expects(x < w)
fn cell(a: .[i32; h, w], y: len_t, x: len_t) -> i32 {
    return a.[y].[x]
}

@ensures(return <= n)
fn size(a: .[i32; n]) -> len_t {
    return n
}

fn guarded(t: .[i32], i: len_t) -> i32 {
    if i < len t {
        return at(t, i)
    }
    return -1
}

fn last_of(t: .[i32]) -> i32 {
    fix k = size(t)
    if k > 0 {
        return t.[k - 1]
    }
    return -1
}

fn main() -> u8 {
    fix t: .[i32] = .[10, 20]
    if at(t, 1) != 20 { return 1 }
    if guarded(t, 0) != 10 || guarded(t, 5) != -1 { return 2 }
    if head(t) != 10 { return 3 }

    fix dst: #[i32] = new #[0; 4]
    copy_prefix(t, dst)
    if dst.[0] != 10 || dst.[1] != 20 { return 4 }

    // 既知長の作業領域配列に対する len 契約の証明
    fix buf = new #[5 as i32; 4]
    if at_len(buf, 3) != 5 { return 7 }
    copy_prefix_len(t, buf)
    if buf.[0] != 10 || buf.[1] != 20 { return 8 }

    fix g: .[i32; _, _] = .[[1, 2, 3], [4, 5, 6]]
    if cell(g, 1, 2) != 6 { return 5 }

    if last_of(t) != 20 { return 6 }
    return 0
}
"#;
    let output = compile_and_run_c23(accepted, "contract-dim-names.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 呼び出し元のローカル変数・仮引数・別配列の寸法名との取り違えや範囲外呼び出しを拒否する。
    for (code, rule) in [
        (
            "@expects(i < n)\nfn at(a: .[i32; n], i: len_t) -> i32 { return a.[i] }\nfn pick(t: .[i32], i: len_t) -> i32 {\n    fix n: len_t = 100000\n    if i < n { return at(t, i) }\n    return -1\n}\nfn main() -> u8 { return 0 }",
            "contract.expects",
        ),
        (
            "@expects(i < n)\nfn at(a: .[i32; n], i: len_t) -> i32 { return a.[i] }\nfn pick(t: .[i32], i: len_t, n: len_t) -> i32 {\n    if i < n { return at(t, i) }\n    return -1\n}\nfn main() -> u8 { return 0 }",
            "contract.expects",
        ),
        (
            "@expects(i < n)\nfn at(a: .[i32; n], i: len_t) -> i32 { return a.[i] }\nfn outer(big: .[i32; n], small: .[i32], i: len_t) -> i32 {\n    if i < n { return at(small, i) }\n    return -1\n}\nfn main() -> u8 { return 0 }",
            "contract.expects",
        ),
        (
            "@ensures(return <= n)\nfn size(a: .[i32; n]) -> len_t { return n }\nfn last_of(short: .[i32; n], long: .[i32]) -> i32 {\n    fix k = size(long)\n    if k > 0 { return short.[k - 1] }\n    return -1\n}\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "@expects(y < h)\n@expects(x < w)\nfn cell(a: .[i32; h, w], y: len_t, x: len_t) -> i32 { return a.[y].[x] }\nfn main() -> u8 {\n    fix g: .[i32; _, _] = .[[1, 2, 3], [4, 5, 6]]\n    fix w = cell(g, 2, 0)\n    return 0\n}",
            "contract.expects",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn migrated_array_error_derivatives() {
    for (id, source, rule, line, column) in [
        (
            "array-014",
            r##"struct Item { value: i32 }
fn main() -> u8 {
    fix a = .[Item { value: 1 }]
    a.[0]#value = 2
    return 0
}
"##
            .as_bytes(),
            "array.readonly",
            4,
            6,
        ),
        (
            "array-032",
            r##"fn main() -> u8 {
    fix a: #[i32; _, _] = new #[[1]]
    fix b: .[i32] = a
    return 0
}
"##
            .as_bytes(),
            "type.expected",
            3,
            21,
        ),
        (
            "array-034",
            r##"fn main() -> u8 {
    fix inner: #[i32] = new #[1]
    fix outer = new #[inner]
    fix a: .[.[i32]] = outer
    return 0
}
"##
            .as_bytes(),
            "type.expected",
            4,
            24,
        ),
        (
            "array-037",
            r##"fn main() -> u8 {
    var escaped: .[i32]? = nil
    arena {
        fix x: i32 = 3
        escaped = new .[x, 4]
    }
    return 0
}
"##
            .as_bytes(),
            "arena.store",
            5,
            9,
        ),
        (
            "array-086",
            r##"enum Wave: u8 { Saw, Square }
enum Mode: u8 { Fast, Slow }

fn main() -> u8 {
    fix out: #[f32; Wave] = new #[0.0; Wave]
    fix src: .[f32; Mode] = .[Mode.Fast: 1.0, Mode.Slow: 2.0]
    out#[] = src
    return 0
}
"##
            .as_bytes(),
            "array.bulk",
            7,
            14,
        ),
        (
            "array-099",
            r##"struct Point { x: i32, y: i32 }
fn main() -> u8 {
    fix a = soa #[Point { x: 1, y: 2 }]
    return 0
}
"##
            .as_bytes(),
            "array.new",
            3,
            13,
        ),
        (
            "array-108",
            r##"fn main() -> u8 {
    fix a = new #[1, 2]
    fix m = a == 1
    return 0
}
"##
            .as_bytes(),
            "array.value",
            3,
            15,
        ),
    ] {
        let error = suz::compile(source).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource, "{id}: {error}");
        assert_eq!(error.rule(), rule, "{id}: {error}");
        assert_eq!((error.line, error.column), (line, column), "{id}: {error}");
    }
}
