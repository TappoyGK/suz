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
        ("var b = a\nfor row in b {}", "for.bound-reference"),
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
    assert_eq!(ptr_index.rule(), "type.expected", "{ptr_index}");
    assert!(ptr_index.message().contains("(.p).[i]"), "{ptr_index}");

    // 配列も text も指さないポインタ (mut i64) には (.p).[i] を案内しない。
    let scalar_ptr_index = suz::compile(
        b"fn main() -> u8 {\n    arena {\n        fix mp: mut i64 = new 5\n        fix x = mp.[0]\n    }\n    return 0\n}",
    )
    .unwrap_err();
    assert_eq!(
        scalar_ptr_index.rule(),
        "type.expected",
        "{scalar_ptr_index}"
    );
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
            "fix JAGGED: .[.[i32]] = .[.[1, 2], .[3]]\nfn main() -> u8 {\n    var i: i64 = 1\n    fix x: i32 = JAGGED.[i].[0]\n    return 0\n}",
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
fn enum_indexed_arrays_cover_init_access_lifetime_and_rejections() {
    // 1回評価・共有参照・フィールド更新・nil許容・定数配列の実行検証。
    let valid = r#"
enum Wave: u8 { Saw, Square, Triangle }
struct Boxed { value: i32 }
fn make_ref(calls: mut i32) -> mut Boxed {
    #calls = .calls + 1 or 0
    return new Boxed { value: 10 }
}
fn main() -> u8 {
    fix calls = new (0 as i32)
    fix refs: #[mut Boxed; Wave] = new #[make_ref(calls); Wave]
    if .calls != 1 { return 1 }
    refs.[Wave.Saw]#value = 42
    if refs.[Wave.Triangle].value != 42 { return 2 }

    fix items: #[Boxed; Wave] = new #[Boxed { value: 1 }; Wave]
    items.[Wave.Square]#value = 99
    if items.[Wave.Saw].value != 1 || items.[Wave.Square].value != 99 { return 3 }

    fix maybe: .[Boxed; Wave]? = items
    let present = maybe {
        if present.[Wave.Square].value != 99 { return 5 }
    } else {
        return 4
    }

    fix empty_ref: #[i32; Wave]? = nil
    let p = empty_ref {
        return 6
    } else {
        return 0
    }
}
"#;
    let output = compile_and_run_c23(valid, "enum-arrays.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 各種拒否ケース。
    for (code, rule) in [
        // 整数添字・0..<len a 添字・別列挙型添字
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[1; Wave]\nfix v = a.[0] or 0\nreturn 0\n}",
            "array.enum-index",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[1; Wave]\nfor i in 0..<len a { fix v = a.[i] or 0 }\nreturn 0\n}",
            "array.enum-index",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix a = .[1; Wave]\nfix v = a.[Other.A]\nreturn 0\n}",
            "array.enum-index",
        ),
        // 異種キー・整数キー・キーなし初期化 (.[0; 2], .[])
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix a = .[Wave.Saw: 1, Other.B: 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[0: 1, 1: 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a: .[i32; Wave] = .[0; 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a: .[i32; Wave] = .[]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 要求型と異なる列挙型
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix a: .[i32; Wave] = .[0; Other]\nreturn 0\n}",
            "array.enum-init",
        ),
        // error 型や未定義型名・キー混在
        (
            "error Err { A, B }\nfn main() -> u8 {\nfix a: .[i32; Err] = .[0; Err]\nreturn 0\n}",
            "array.enum-dimension",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = new #[0; Wav]\nreturn 0\n}",
            "array.enum-dimension",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[[1, Wave.Saw: 2]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 寿命エスケープ拒否
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nvar out: #[i64; Wave]? = nil\narena {\nfix inner = new #[0; Wave]\nout = inner\n}\nreturn 0\n}",
            "arena.store",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn multidimensional_enum_indexed_arrays_cover_runtime_and_rejections() {
    let source = r#"
enum Wave: u8 { Sine, Saw }
enum Ch: u8 { Left, Right }
struct Frame { l: i32, r: i32 }

fix TOP_1D: .[i32; Ch] = .[5; Ch]
fix TOP_CH_3: .[i32; Ch, _] = .[0; Ch, 3]
fix TOP_3_CH: .[i32; _, Ch] = .[7; 3, Ch]
fix TOP_WAVE_CH: .[i32; Wave, Ch] = .[9; Wave, Ch]
fix TOP_INFER = .[4; Ch, 3]
fix TOP_SOA_1D: soa .[Frame; Ch] = soa .[Frame { l: 1, r: 2 }; Ch]
fix TOP_SOA_2D: soa .[Frame; Ch, _] = soa .[Frame { l: 3, r: 4 }; Ch, 3]

fn pick_wave(c: mut i32) -> Wave {
    #c = .c + 1 or 0
    return Wave.Saw
}

fn main() -> u8 {
    // トップレベルの定数反復初期化（1次元・多次元・型注釈省略・SoA）
    if len TOP_1D != 2 || TOP_1D.[Ch.Right] != 5 { return 11 }
    if len TOP_CH_3 != 2 || len TOP_CH_3.[Ch.Left] != 3 || TOP_CH_3.[Ch.Right].[2] != 0 { return 12 }
    if len TOP_3_CH != 3 || TOP_3_CH.[2].[Ch.Left] != 7 { return 13 }
    if len TOP_WAVE_CH != 2 || TOP_WAVE_CH.[Wave.Saw].[Ch.Right] != 9 { return 14 }
    if len TOP_INFER != 2 || len TOP_INFER.[Ch.Left] != 3 || TOP_INFER.[Ch.Left].[1] != 4 { return 15 }
    if len TOP_SOA_1D != 2 || TOP_SOA_1D.[Ch.Left].r != 2 { return 16 }
    if len TOP_SOA_2D != 2 || len TOP_SOA_2D.[Ch.Right] != 3 || TOP_SOA_2D.[Ch.Right].[2].l != 3 { return 17 }

    // 1次元配列の配列（.[...] は独立した定数配列の値式）
    fix jagged: #[.[i32]; Wave] = new #[
        Wave.Sine: .[1, 2, 3],
        Wave.Saw:  .[4],
    ]
    if len jagged.[Wave.Sine] != 3 || len jagged.[Wave.Saw] != 1 { return 1 }

    // 3次元混在（Wave, _, Ch）と反復・部分配列切り出し
    fix cube: #[i32; Wave, _, Ch] = new #[0; Wave, 2, Ch]
    cube.[Wave.Sine].[0]#[Ch.Left] = 11
    cube.[Wave.Saw].[1]#[Ch.Right] = 22
    fix saw_plane: #[i32; _, Ch] = cube.[Wave.Saw]
    fix sliced: #[i32; _, Ch] = saw_plane.[1:2] or return 2
    if sliced.[0].[Ch.Right] != 22 { return 3 }

    // 列挙型添字式の副作用は維持される
    fix calls = new (0 as i32)
    if cube.[pick_wave(calls)].[1].[Ch.Right] != 22 || .calls != 1 { return 4 }

    // 外側が0、内側が列挙型（len == 0、反復0回、範囲外はor）
    fix empty_outer = new #[0; 0, Ch]
    var outer_iters: len_t = 0
    for i, row in empty_outer {
        outer_iters = outer_iters + 1
    }
    if len empty_outer != 0 || outer_iters != 0 { return 6 }
    fix miss = empty_outer.[0].[Ch.Left] or 77
    if miss != 77 { return 7 }

    // 定数 SoA 多次元列挙配列
    fix csoa: soa .[Frame; Wave, Ch] = soa .[
        Wave.Saw:  [Ch.Right: Frame { l: 4, r: 40 }, Ch.Left: Frame { l: 3, r: 30 }],
        Wave.Sine: [Ch.Left: Frame { l: 1, r: 10 }, Ch.Right: Frame { l: 2, r: 20 }],
    ]
    fix rcol: .[i32; Wave, Ch] = csoa.r
    if rcol.[Wave.Sine].[Ch.Right] != 20 || rcol.[Wave.Saw].[Ch.Left] != 30 { return 8 }

    // 2変数反復（外側が整数長、内側が列挙型）
    var acc: i32 = 0
    for i, row in saw_plane {
        acc = acc + row.[Ch.Right]
    }
    if acc != 22 { return 10 }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "multi-enum-array.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 拒否ケース
    for (code, rule) in [
        // 内側の行の長さが不一致
        (
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\nfix a = new #[Wave.Sine: [1, 2], Wave.Saw: [1]]\nreturn 0\n}",
            "array.enumeration",
        ),
        // 内側の行にセミコロン
        (
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\nfix a = new #[Wave.Sine: [0; 2], Wave.Saw: [0; 2]]\nreturn 0\n}",
            "array.enumeration",
        ),
        // 同じ深さで異なる列挙型
        (
            "enum Wave: u8 { Sine, Saw }\nenum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[[Wave.Sine: 1, Wave.Saw: 2], [Ch.Left: 3, Ch.Right: 4]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 内側の行で列挙子が欠落（長さが違っても欠落として array.enum-init）
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[[Ch.Left: 1, Ch.Right: 2], [Ch.Left: 3]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 全行で同じ列挙子が欠落
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[[Ch.Left: 1], [Ch.Left: 2]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 同じ角括弧内でキー付きとキーなしを混在
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[Ch.Left: 1, 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 要求型と次元順が異なる
        (
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\nfix a: #[i32; Wave, _] = new #[0; 2, Wave]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 内側の列挙型次元に整数添字
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[0; 2, Ch]\nfix x = a.[0].[0]\nreturn 0\n}",
            "array.enum-index",
        ),
        // nil 許容の列挙型多次元配列に直接 len
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a: #[i32; Ch, _]? = nil\nfix n = len a\nreturn 0\n}",
            "len.targets",
        ),
        // 保証のない整数次元を含む len buf.[i] は or を要求する
        (
            "enum Ch: u8 { Left, Right }\nfn f(buf: .[i32; _, Ch], i: len_t) -> len_t {\nreturn len buf.[i]\n}\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn bulk_write_step1_covers_ops_aliases_evaluation_order_and_restrict() {
    let source = r#"
fn scale(log_count: mut i64) -> f32 {
    #log_count = .log_count + 1
    return 0.5
}

fn fallback(calls: mut i64) -> i64 {
    #calls = .calls + 1
    return -1
}

fn mix(out: #[f32; n], a: .[f32; n], b: .[f32; n], k: len_t) -> void {
    out#[] = a * 0.5 + b
    if k <= n {
        out#[0:k] += a.[0:k]
    }
}

fn main() -> u8 {
    fix out: #[f32] = new #[0.0; 4]
    fix a: .[f32] = .[2.0, 4.0, 6.0, 8.0]
    fix b: .[f32] = .[1.0, 1.0, 1.0, 1.0]
    mix(out, a, b, 2)
    if out.[0] != 4.0 || out.[1] != 7.0 || out.[2] != 4.0 || out.[3] != 5.0 { return 1 }

    // スカラーは長さ0でも1回だけ評価される
    fix calls = new 0
    fix empty: #[f32] = new #[0.0; 0]
    empty#[] = scale(calls)
    if .calls != 1 { return 2 }

    // 要素ごとの or 代替値は失敗した要素でのみ評価される
    fix fb_calls = new 0
    fix num = new #[10, 20, 30]
    fix den = new #[2, 0, 5]
    fix quo = new #[0; 3]
    quo#[] = num / den or fallback(fb_calls)
    if quo.[0] != 5 || quo.[1] != -1 || quo.[2] != 6 || .fb_calls != 1 { return 3 }

    // ラップ演算・飽和演算・as%・as|
    fix u = new #[250 as u8, 10 as u8]
    fix v = new #[20 as u8, 30 as u8]
    fix w = new #[0 as u8; 2]
    w#[] = u +% v
    if w.[0] != 14 || w.[1] != 40 { return 4 }
    w#[] = u +| v
    if w.[0] != 255 || w.[1] != 40 { return 5 }

    // 完全一致とずれた重なり
    fix same = new #[1, 2, 3, 4]
    same#[] = same * 3
    if same.[0] != 3 || same.[1] != 6 || same.[2] != 9 || same.[3] != 12 { return 6 }
    fix shift = new #[1, 2, 3, 4]
    shift#[1:4] = shift.[0:3]
    if shift.[0] != 1 || shift.[1] != 1 || shift.[2] != 1 || shift.[3] != 1 { return 7 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).expect("STEP 1 bulk write compiles");
    // 非重複分岐では restrict を使用し、完全一致分岐では独立 restrict ポインタを作らない
    assert!(
        c.contains("*restrict suz_bulk_dst_"),
        "missing restrict dst:\n{c}"
    );
    assert!(
        c.contains("*restrict suz_bulk_in_"),
        "missing restrict in:\n{c}"
    );
    // 共通寸法名 n を持つ mix では長さ不一致パニックを生成しない
    let mix_only = r#"
fn mix(out: #[f32; n], a: .[f32; n], b: .[f32; n]) -> void {
    out#[] = a * 0.5 + b
}
fn main() -> u8 {
    fix out: #[f32] = new #[0.0; 4]
    fix a: .[f32] = .[1.0, 2.0, 3.0, 4.0]
    fix b: .[f32] = .[1.0, 1.0, 1.0, 1.0]
    mix(out, a, b)
    return 0
}
"#;
    let mix_c = suz::compile(mix_only.as_bytes()).expect("mix_only compiles");
    assert!(
        !mix_c.contains("array bulk length mismatch"),
        "expected static length proof in mix:\n{mix_c}"
    );
    let output = compile_and_run_c23(source, "bulk_write_step1.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 拒否ケース
    for (code, rule) in [
        (
            "fn main() -> u8 {\nfix out = new #[0 as u8; 2]\nfix src = new #[1, 2]\nout#[] = src as u8\nreturn 0\n}",
            "expr.cast-handler",
        ),
        (
            "fn main() -> u8 {\nfix out = new #[0; 2]\nfix a = new #[1, 2]\nfix b = new #[1, 0]\nout#[] = a / b or return 1\nreturn 0\n}",
            "array.bulk-handler",
        ),
        (
            "fn main() -> u8 {\nfix out: .[i32] = .[1, 2]\nout#[] = 0\nreturn 0\n}",
            "array.write",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn bulk_write_step2_covers_masks_and_masked_compound_assignments() {
    let source = r#"
fn fallback(calls: mut i64) -> i64 {
    #calls = .calls + 1
    return -1
}

fn main() -> u8 {
    fix a = new #[10, 20, 30, 40]
    fix b = new #[2, 0, 5, 0]
    fix out = new #[99, 99, 99, 99]
    out#[b != 0] = a / b
    if out.[0] != 5 || out.[1] != 99 || out.[2] != 6 || out.[3] != 99 { return 1 }

    // マスク付き複合代入：偽の位置は読み書きせず、0除算も起きない
    fix m = new #[1, 0, 1]
    fix div = new #[2, 0, 5]
    fix acc = new #[10, 20, 30]
    acc#[m != 0] /= div
    if acc.[0] != 5 || acc.[1] != 20 || acc.[2] != 6 { return 2 }

    // 偽の位置では or 代替値を評価しない
    fix calls = new 0
    fix out2 = new #[0, 0, 0]
    out2#[m != 0] = acc / div or fallback(calls)
    if out2.[0] != 2 || out2.[1] != 0 || out2.[2] != 1 || .calls != 0 { return 3 }

    // | と ^ のマスク組み合わせ
    fix p = new #[1, 2, 3, 4]
    fix dst = new #[0, 0, 0, 0]
    dst#[(p == 1) | (p == 4)] = 10
    dst#[(p <= 2) ^ (p >= 2)] += 5
    if dst.[0] != 15 || dst.[1] != 0 || dst.[2] != 5 || dst.[3] != 15 { return 4 }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "bulk_write_step2.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn bulk_write_step3_covers_operator_methods_and_enum_arrays() {
    let enum_source = r#"
enum Wave: u8 { Saw, Square, Triangle }

fn mix_waves(out: #[f32; Wave], a: .[f32; Wave], b: .[f32; Wave]) -> void {
    out#[] = a * 0.5 + b
    out#[a > 2.0] += 10.0
}

fn main() -> u8 {
    fix out: #[f32; Wave] = new #[0.0; Wave]
    fix a: .[f32; Wave] = .[Wave.Saw: 2.0, Wave.Square: 4.0, Wave.Triangle: 6.0]
    fix b: .[f32; Wave] = .[Wave.Saw: 1.0, Wave.Square: 1.0, Wave.Triangle: 1.0]
    mix_waves(out, a, b)
    if out.[Wave.Saw] != 2.0 || out.[Wave.Square] != 13.0 || out.[Wave.Triangle] != 14.0 { return 1 }
    return 0
}
"#;
    let c = suz::compile(enum_source.as_bytes()).expect("enum bulk write compiles");
    // 同じ列挙型の配列同士では実行時の長さ検査を生成しない
    assert!(
        !c.contains("array bulk length mismatch"),
        "expected no runtime length check for enum-indexed bulk write:\n{c}"
    );
    let output = compile_and_run_c23(enum_source, "bulk_write_step3_enum.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 混在・切り出し・未定義演算子メソッドの拒否
    for (code, rule) in [
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix out: #[f32; Wave] = new #[0.0; Wave]\nfix xs: .[f32] = .[1.0, 2.0]\nout#[] = xs\nreturn 0\n}",
            "array.bulk",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix out: #[f32] = new #[0.0; 2]\nfix w: .[f32; Wave] = .[Wave.Saw: 1.0, Wave.Square: 2.0]\nout#[] = w\nreturn 0\n}",
            "array.bulk",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix out: #[f32; Wave] = new #[0.0; Wave]\nfix o: .[f32; Other] = .[Other.A: 1.0, Other.B: 2.0]\nout#[] = o\nreturn 0\n}",
            "array.bulk",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix out: #[f32; Wave] = new #[0.0; Wave]\nout#[0:1] = 1.0\nreturn 0\n}",
            "array.enum-index",
        ),
        (
            "struct Plain { v: i32 }\nfn main() -> u8 {\nfix a = new #[Plain { v: 1 }; 2]\nfix b = new #[Plain { v: 2 }; 2]\nfix out = new #[Plain { v: 0 }; 2]\nout#[] = a + b\nreturn 0\n}",
            "operator.overload",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn bulk_write_review_fixes_cover_or_literals_and_partial_same_restrict() {
    // 指摘4: or付きリテラル式と飽和演算の組み合わせ
    // 指摘9: out#[] = out * 0.5 + b で out を書き込み先ポインタへ統合し b に restrict を付ける
    let source = r#"
fn apply(out: #[i32; n], c: .[i32; n]) -> void {
    out#[] = (3 * 5 or 1) +| c
    out#[] = c +| (3 * 2147483647 or 1)
}

fn mix_inplace(out: #[f32; n], b: .[f32; n]) -> void {
    out#[] = out * 0.5 + b
}

fn main() -> u8 {
    fix out: #[i32] = new #[0; 2]
    fix c: .[i32] = .[10, 20]
    apply(out, c)
    if out.[0] != 11 || out.[1] != 21 { return 1 }

    fix buf: #[f32] = new #[2.0, 4.0]
    fix add: .[f32] = .[1.0, 3.0]
    mix_inplace(buf, add)
    if buf.[0] != 2.0 || buf.[1] != 5.0 { return 2 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).expect("review fix cases compile");
    // mix_inplace では out を書き込み先ポインタに統合し、b だけ restrict 入力にする（else if の第3分岐は出ない）
    assert!(
        c.contains("*restrict suz_bulk_dst_"),
        "missing restrict dst:\n{c}"
    );
    assert!(
        c.contains("*restrict suz_bulk_in_"),
        "missing restrict in:\n{c}"
    );
    assert!(!c.contains("else if ("), "unexpected 3rd branch:\n{c}");
    let output = compile_and_run_c23(source, "bulk_write_review_fixes.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn bulk_write_round2_fixes_omit_restrict_with_operator_methods_and_dedup_inputs() {
    // 指摘1: 演算子メソッドを含む一括書き込みでは書き込み先にも restrict を付けない（C23 §6.7.3.1）
    let method_alias = r#"
struct Cell { v: i64, all: #[Cell]? }
fn Cell.+(k: i64) -> Cell {
    let a = self.all {
        if len a == 2 {
            a#[1] = Cell { v: 100, all: nil }
        }
    }
    return Cell { v: self.v + k, all: nil }
}
fn main() -> u8 {
    fix cells = new #[Cell { v: 1, all: nil }, Cell { v: 2, all: nil }]
    cells.[0]#all = cells
    cells#[] = cells + 1
    if cells.[0].v != 2 || cells.[1].v != 101 { return 1 }
    return 0
}
"#;
    let c_method = suz::compile(method_alias.as_bytes()).expect("Cell.+ bulk write compiles");
    assert!(
        !c_method.contains("*restrict suz_bulk_dst_"),
        "operator method bulk write must not put restrict on dst:\n{c_method}"
    );
    let out_method = compile_and_run_c23(method_alias, "bulk_write_round2_method.suz");
    assert_eq!(
        out_method.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out_method.stderr)
    );

    // 指摘8: 同じ不変ローカル入力の重複排除（a, b を2回ずつ使っても raw ポインタは2本だけ）
    let dedup_source = r#"
fn calc(out: #[f32; n], a: .[f32; n], b: .[f32; n]) -> void {
    out#[] = a * b + a - b * 0.5 + out
}
fn main() -> u8 {
    fix out: #[f32] = new #[1.0, 2.0]
    fix a: .[f32] = .[2.0, 3.0]
    fix b: .[f32] = .[4.0, 6.0]
    calc(out, a, b)
    if out.[0] != 9.0 || out.[1] != 20.0 { return 1 }
    return 0
}
"#;
    let c_dedup = suz::compile(dedup_source.as_bytes()).expect("dedup bulk write compiles");
    let raw_in_decls = c_dedup.matches("*const suz_bulk_in_raw_").count();
    assert_eq!(
        raw_in_decls, 2,
        "expected deduplicated raw input pointers (2), got {raw_in_decls}:\n{c_dedup}"
    );
    let out_dedup = compile_and_run_c23(dedup_source, "bulk_write_round2_dedup.suz");
    assert_eq!(
        out_dedup.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out_dedup.stderr)
    );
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

#[test]
fn masked_bulk_write_uses_branchless_select_only_for_pure_infallible_forms() {
    // 失敗も副作用もないスカラー要素の形（f32・f64・i32ラップ・飽和・ビット演算・失敗しないas・SoA列）は
    // 最適化ビルド向け（__OPTIMIZE__）に条件分岐のない選択書き込みを、-O0向けに条件付き書き込みを出力する。
    let pure_source = r#"
struct Vec2 { x: f32, y: f32 }
struct Particle { pos: Vec2, vel: Vec2, life: f32 }

fn step_f32(d: #[f32; n], v: .[f32; n], life: .[f32; n], dt: f32) -> void {
    d#[life > 0.0] += v * dt
}

fn step_f64(d: #[f64; n], v: .[f64; n], life: .[f64; n], dt: f64) -> void {
    d#[life > 0.0] += v * dt
}

fn step_i32_wrap(d: #[i32; n], v: .[i32; n], k: .[i32; n]) -> void {
    d#[k > 0] = d +% v
}

fn step_i32_sat_and_cast(out: #[f64; n], a: .[i32; n], b: .[i32; n], k: .[i32; n]) -> void {
    out#[k > 0] = ((a +| b) & 255) as f64
}

fn step_soa(particles: soa #[Particle; n], dt: f32) -> void {
    particles.pos.x#[particles.life > 0.0] += particles.vel.x * dt
}

fn main() -> u8 {
    fix d32: #[f32] = new #[1.0, 2.0, 3.0, 4.0]
    fix v32: .[f32] = .[10.0, 20.0, 30.0, 40.0]
    fix l32: .[f32] = .[1.0, 0.0, 1.0, -1.0]
    step_f32(d32, v32, l32, 0.5)
    if d32.[0] != 6.0 || d32.[1] != 2.0 || d32.[2] != 18.0 || d32.[3] != 4.0 { return 1 }

    fix d64: #[f64] = new #[1.0, 2.0, 3.0, 4.0]
    fix v64: .[f64] = .[10.0, 20.0, 30.0, 40.0]
    fix l64: .[f64] = .[1.0, 0.0, 1.0, -1.0]
    step_f64(d64, v64, l64, 0.5)
    if d64.[0] != 6.0 || d64.[1] != 2.0 || d64.[2] != 18.0 || d64.[3] != 4.0 { return 2 }

    fix di: #[i32] = new #[2147483647, 2, 3, 4]
    fix vi: .[i32] = .[1, 20, 30, 40]
    fix ki: .[i32] = .[1, 0, 2, -1]
    step_i32_wrap(di, vi, ki)
    if di.[0] != -2147483648 || di.[1] != 2 || di.[2] != 33 || di.[3] != 4 { return 3 }

    fix out64: #[f64] = new #[99.0, 99.0, 99.0, 99.0]
    step_i32_sat_and_cast(out64, di, vi, ki)
    if out64.[0] != 1.0 || out64.[1] != 99.0 || out64.[2] != 63.0 || out64.[3] != 99.0 { return 4 }

    fix ps: soa #[Particle] = new soa #[
        Particle { pos: Vec2 { x: 1.0, y: 0.0 }, vel: Vec2 { x: 2.0, y: 0.0 }, life: 1.0 },
        Particle { pos: Vec2 { x: 5.0, y: 0.0 }, vel: Vec2 { x: 4.0, y: 0.0 }, life: 0.0 },
    ]
    step_soa(ps, 0.5)
    if ps.pos.x.[0] != 2.0 || ps.pos.x.[1] != 5.0 { return 5 }

    // 重なりのある切り出し経路でも、偽の位置に現在値を書き戻すため後続の読み取りは変わらない。
    fix aliased: #[f32] = new #[10.0, 20.0, 30.0, 40.0]
    fix mask: .[f32] = .[1.0, 0.0, 1.0]
    fix dst = aliased.[1:4]
    fix src = aliased.[0:3]
    dst#[mask > 0.0] = src
    if aliased.[0] != 10.0 || aliased.[1] != 10.0 || aliased.[2] != 30.0 || aliased.[3] != 30.0 { return 6 }

    // 偽の位置に幅以上のシフト量・0除算/剰余・NaNからのas|があっても未定義動作や値の破壊が起きない。
    fix sh_out: #[i32] = new #[10, 20]
    fix sh_a: .[i32] = .[1, 3]
    fix sh_b: .[i32] = .[40, 2]
    fix sh_m: .[i32] = .[0, 1]
    sh_out#[sh_m > 0] = sh_a <<% sh_b
    if sh_out.[0] != 10 || sh_out.[1] != 12 { return 7 }

    fix f_out: #[f64] = new #[-0.0, 0.0 / 0.0, 5.0]
    fix f_num: .[f64] = .[1.0, 2.0, 6.0]
    fix f_den: .[f64] = .[0.0, 0.0, 2.0]
    fix f_m: .[i32] = .[0, 0, 1]
    f_out#[f_m > 0] = (f_num / f_den) + (f_num % f_den)
    if (1.0 / f_out.[0]) >= 0.0 || f_out.[1] == f_out.[1] || f_out.[2] != 3.0 { return 8 }

    fix sat_out: #[i32] = new #[42, 42]
    fix sat_in: .[f64] = .[0.0 / 0.0, 12.0]
    sat_out#[sh_m > 0] = sat_in as| i32
    if sat_out.[0] != 42 || sat_out.[1] != 12 { return 9 }

    // マスクが書き込み先を読む形とマスク論理演算の組み合わせ。
    fix self_d: #[f32] = new #[-1.0, 2.0, 10.0]
    self_d#[(self_d > 0.0) & ~(self_d > 5.0)] += 1.0
    if self_d.[0] != -1.0 || self_d.[1] != 3.0 || self_d.[2] != 10.0 { return 10 }

    return 0
}
"#;
    fn extract_loop_body(loop_tail: &str) -> &str {
        let Some(open) = loop_tail.find('{') else {
            return "";
        };
        let mut depth = 0usize;
        for (offset, ch) in loop_tail[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &loop_tail[open + 1..open + offset];
                    }
                }
                _ => {}
            }
        }
        &loop_tail[open + 1..]
    }
    let pure_c = suz::compile(pure_source.as_bytes()).expect("pure masked bulk writes compile");
    let loop_count = pure_c.matches("for (size_t suz_bulk_i_").count();
    assert!(
        loop_count > 0,
        "expected bulk loops in generated C:\n{pure_c}"
    );
    // すべてのマスク付き一括書き込みループで、__OPTIMIZE__側は分岐なし三項選択で書き込み、
    // #else側は条件付き書き込みになることを、一時変数名や字下げ・空白に頼らず構造で確認する。
    for block in pure_c.split("for (size_t suz_bulk_i_").skip(1) {
        let body = extract_loop_body(block);
        let Some(opt_rest) = body.split("#if defined(__OPTIMIZE__)").nth(1) else {
            panic!("expected #if defined(__OPTIMIZE__) branch in pure masked bulk loop:\n{body}");
        };
        let Some((opt_body, after_else)) = opt_rest.split_once("#else") else {
            panic!("expected #else branch in pure masked bulk loop:\n{body}");
        };
        let Some((unopt_body, _)) = after_else.split_once("#endif") else {
            panic!("expected #endif in pure masked bulk loop:\n{body}");
        };
        assert!(
            !opt_body.contains("if ("),
            "optimized masked bulk loop must not contain conditional store:\n{opt_body}"
        );
        assert!(
            opt_body.contains('?') && opt_body.contains("] ="),
            "optimized masked bulk loop must assign via ternary select:\n{opt_body}"
        );
        assert!(
            unopt_body.contains("if (") && unopt_body.contains("] ="),
            "unoptimized masked bulk loop must keep conditional store:\n{unopt_body}"
        );
    }
    let pure_out = compile_and_run_c23(pure_source, "masked_bulk_branchless_pure.suz");
    assert_eq!(
        pure_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&pure_out.stderr)
    );

    // 失敗しうる演算・or・失敗しうるas・演算子メソッド・失敗しうるマスク・非スカラー要素（構造体）は
    // 常に条件付き書き込み（if の中での書き込み）を維持する。
    for (name, source) in [
        (
            "checked_add",
            r#"
fn main() -> u8 {
    fix d: #[i32] = new #[2147483647, 1]
    fix v: .[i32] = .[1, 2]
    fix m: .[i32] = .[0, 1]
    d#[m > 0] = d + v
    if d.[0] != 2147483647 || d.[1] != 3 { return 1 }
    return 0
}
"#,
        ),
        (
            "int_div",
            r#"
fn main() -> u8 {
    fix out: #[i32] = new #[9, 9]
    fix a: .[i32] = .[10, 20]
    fix b: .[i32] = .[0, 4]
    out#[b != 0] = a / b
    if out.[0] != 9 || out.[1] != 5 { return 1 }
    return 0
}
"#,
        ),
        (
            "fallible_cast_or",
            r#"
fn bump(c: mut i64) -> i32 {
    #c = .c + 1
    return -1
}
fn main() -> u8 {
    fix calls = new 0
    fix out: #[i32] = new #[7, 7]
    fix x: .[f64] = .[1.0e20, 3.0]
    fix m: .[i32] = .[0, 1]
    out#[m > 0] = x as i32 or bump(calls)
    if out.[0] != 7 || out.[1] != 3 || .calls != 0 { return 1 }
    return 0
}
"#,
        ),
        (
            "operator_method",
            r#"
struct Boxed { v: i32 }
fn Boxed.+(other: Boxed) -> Boxed {
    return Boxed { v: self.v + other.v }
}
fn main() -> u8 {
    fix a = new #[Boxed { v: 2147483647 }, Boxed { v: 1 }]
    fix b = new #[Boxed { v: 1 }, Boxed { v: 2 }]
    fix m: .[i32] = .[0, 1]
    a#[m > 0] = a + b
    if a.[0].v != 2147483647 || a.[1].v != 3 { return 1 }
    return 0
}
"#,
        ),
        (
            "fallible_mask",
            r#"
fn main() -> u8 {
    fix a: .[i32] = .[0, 5]
    fix b: .[i32] = .[0, 2]
    fix dst: #[i32] = new #[9, 9]
    dst#[0 < a < (10 / b)] = 1
    if dst.[0] != 9 || dst.[1] != 9 { return 1 }
    return 0
}
"#,
        ),
        (
            "struct_element",
            r#"
struct Pt { x: f32, y: f32 }
fn main() -> u8 {
    fix out = new #[Pt { x: 1.0, y: 2.0 }, Pt { x: 3.0, y: 4.0 }]
    fix src: .[Pt] = .[Pt { x: 10.0, y: 20.0 }, Pt { x: 30.0, y: 40.0 }]
    fix m: .[i32] = .[0, 1]
    out#[m > 0] = src
    if out.[0].x != 1.0 || out.[1].x != 30.0 || out.[1].y != 40.0 { return 1 }
    return 0
}
"#,
        ),
    ] {
        let c = suz::compile(source.as_bytes()).expect(name);
        let loops: Vec<&str> = c.split("for (size_t suz_bulk_i_").skip(1).collect();
        assert!(!loops.is_empty(), "{name}: expected bulk loop:\n{c}");
        for loop_tail in loops {
            let body = extract_loop_body(loop_tail);
            assert!(
                !body.contains("#if defined(__OPTIMIZE__)"),
                "{name} must not emit branchless __OPTIMIZE__ path:\n{body}"
            );
            let Some((_, inside_if)) = body.split_once("if (") else {
                panic!("{name} must keep conditional if store inside bulk loop:\n{body}");
            };
            assert!(
                inside_if.contains("] ="),
                "{name} must perform the element store inside if:\n{body}"
            );
        }
        let out = compile_and_run_c23(source, &format!("masked_bulk_conditional_{name}.suz"));
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn nd_array_bulk_write_covers_axes_eval_order_conditionals_empty_soa_and_restrict() {
    // 1. 準備評価の回数・要素ごとの呼び出し回数・条件付きアクセス・境界証明・空形状 O(N+1)・SoA 混在
    let runtime_source = r#"
enum Wave: u8 { Saw, Square }
struct Pt { x: i32, y: i32 }

fn pick_frame(frames: .[i64; _, _, _], calls: #[i32]) -> .[i64; _, _, _] {
    calls#[0] += 1
    return frames
}

fn pick_t(t: len_t, calls: #[i32]) -> len_t {
    calls#[1] += 1
    return t
}

fn scale(calls: #[i32]) -> i64 {
    calls#[2] += 1
    return 10
}

fn gain_of(w: Wave) -> i32 {
    return matchexpr w {
        Wave.Saw => 2
        Wave.Square => 5
    }
}

fn copy_with_proven_cond(out: #[i64; h, w], same: .[i64; h, w], small: .[i64; _, _]) -> void {
    // same は共通寸法名 (h, w) のため条件付きアクセスでも or 不要
    // small は異なる形状でも条件付きアクセスのため事前形状検査せず or で処理
    out#[y, x] = ifexpr y == 0 { same.[y, x] } else { small.[y, x] or -1 }
}

fn main() -> u8 {
    // 評価回数: 準備評価対象（配列参照・固定添字）は 1 回、要素式内の scale() は要素ごと（2*3 = 6 回）
    fix calls = new #[0 as i32; 3]
    fix frames: .[i64; _, _, _] = .[[[1, 2, 3], [4, 5, 6]], [[10, 20, 30], [40, 50, 60]]]
    fix out = new #[0; 2, 3]
    out#[y, x] = pick_frame(frames, calls).[pick_t(1, calls), y, x] + scale(calls) + (y + x) as i64
    if calls.[0] != 1 || calls.[1] != 1 || calls.[2] != 6 { return 1 }
    if out.[0].[0] != 20 || out.[0].[2] != 42 || out.[1].[0] != 51 || out.[1].[2] != 73 { return 2 }

    // 空形状 (1000000000, 0) でも O(N + 1) で即終了し、要素式内の scale() は 0 回、準備評価は 1 回
    fix empty_calls = new #[0 as i32; 3]
    fix huge_empty = new #[0; 1000000000, 0]
    fix huge_src = new #[0; 1000000000, 0]
    huge_empty#[y, x] = huge_src.[y, x] + scale(empty_calls)
    if empty_calls.[2] != 0 { return 3 }
    huge_empty#[] = huge_src

    // 条件付きアクセス（分岐の腕・短絡評価・or 代替値）と [array.bounds-proof]
    fix dst = new #[0; 2, 2]
    fix same: .[i64; _, _] = .[[10, 20], [30, 40]]
    fix small: .[i64; _, _] = .[[99]]
    copy_with_proven_cond(dst, same, small)
    if dst.[0].[0] != 10 || dst.[0].[1] != 20 || dst.[1].[0] != -1 || dst.[1].[1] != -1 { return 4 }

    // && / || の右辺は準備評価しない（small は (1, 1) で dst (2, 2) と形状不一致だがパニックしない）
    fix cond_out = new #[false; 2, 2]
    cond_out#[y, x] = (y == 0 && x == 0) && ((small.[y, x] or 0) == 99)
    if not cond_out.[0].[0] || cond_out.[0].[1] || cond_out.[1].[0] || cond_out.[1].[1] { return 5 }

    // 軸変数を関数引数へ渡す（列挙型次元）
    fix wbuf = new #[0 as i32; Wave, 2]
    wbuf#[w, i] = gain_of(w) + i as i32
    if wbuf.[Wave.Saw].[0] != 2 || wbuf.[Wave.Saw].[1] != 3 || wbuf.[Wave.Square].[0] != 5 || wbuf.[Wave.Square].[1] != 6 { return 6 }

    // SoA 多次元配列と通常多次元配列の混在（無添字 & 軸束縛転置）
    fix soa_in = new soa #[Pt { x: 0, y: 0 }; 2, 3]
    soa_in.[0]#[1] = Pt { x: 10, y: 20 }
    soa_in.[1]#[2] = Pt { x: 30, y: 40 }
    fix normal_tr = new #[Pt { x: 0, y: 0 }; 3, 2]
    normal_tr#[x, y] = soa_in.[y, x]
    if normal_tr.[1].[0].x != 10 || normal_tr.[1].[0].y != 20 || normal_tr.[2].[1].x != 30 || normal_tr.[2].[1].y != 40 { return 7 }
    fix soa_out = new soa #[Pt { x: 0, y: 0 }; 3, 2]
    soa_out#[] = normal_tr
    if soa_out.[1].[0].x != 10 || soa_out.[2].[1].y != 40 { return 8 }

    // 自己転置（[[1, 2], [3, 4]] -> [[1, 3], [3, 4]]）
    fix sq = new #[[1, 2], [3, 4]]
    sq#[x, y] = sq.[y, x]
    if sq.[0].[0] != 1 || sq.[0].[1] != 3 || sq.[1].[0] != 3 || sq.[1].[1] != 4 { return 9 }
    return 0
}
"#;
    let out = compile_and_run_c23(runtime_source, "nd_array_bulk_runtime.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. [runtime.array-bulk]: 非重複時は restrict を使い、呼び出しや条件付き読み出しを含む場合は restrict を付けない
    let c_disjoint = suz::compile(
        br#"
fn tr(dst: #[f32; _, _], src: .[f32; _, _]) -> void {
    dst#[x, y] = src.[y, x]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        c_disjoint.contains("*restrict suz_bulk_dst_"),
        "expected restrict fast path for disjoint transpose:\n{c_disjoint}"
    );
    assert!(
        c_disjoint.contains("suz_bulk_dst_lo_"),
        "expected runtime disjointness check for transpose:\n{c_disjoint}"
    );

    let c_same_dst = suz::compile(
        br#"
fn k(out: #[f32; h, w], a: .[f32; h, w]) -> void {
    out#[y, x] = a.[y, x] * 0.5 + out.[y, x]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        c_same_dst.contains("suz_bulk_dst_0[suz_bulk_out_i_0] =")
            && c_same_dst.contains("+ (suz_bulk_dst_0[suz_bulk_out_i_0])"),
        "expected same-order self read to reuse suz_bulk_out_i_0:\n{c_same_dst}"
    );

    let c_with_call = suz::compile(
        br#"
fn f(x: f32) -> f32 { return x }
fn tr(dst: #[f32; _, _], src: .[f32; _, _]) -> void {
    dst#[x, y] = f(src.[y, x])
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c_with_call.contains("*restrict"),
        "must omit restrict when element expression contains a call:\n{c_with_call}"
    );

    // 3. [arena.loop-allocation]: 軸束縛の本体内の確保に警告が出る
    let alloc_warnings = suz::check_source(
        br#"
struct Boxed { v: i64 }
fn main() -> u8 {
    fix out = new #[0 as i64; 2, 2]
    out#[y, x] = (new Boxed { v: (y + x) as i64 }).v
    return 0
}
"#,
        suz::ArithmeticMode::Default,
    )
    .unwrap();
    assert!(
        alloc_warnings
            .iter()
            .any(|w| w.rule() == "arena.loop-allocation"),
        "expected arena.loop-allocation warning, got: {alloc_warnings:?}"
    );

    // 4. 空形状の軸束縛でも形状不一致・固定添字範囲外はパニックする
    for (name, src, expected_substr) in [
        (
            "empty_axis_mismatch",
            r#"
fn main() -> u8 {
    fix out = new #[0; 0, 2]
    fix src = new #[0; 0, 3]
    out#[y, x] = src.[y, x]
    return 0
}
"#,
            "[rt.array-bounds]",
        ),
        (
            "empty_fixed_oob",
            r#"
fn main() -> u8 {
    fix out = new #[0; 0, 2]
    fix frames = new #[0; 1, 0, 2]
    fix t: len_t = 1
    out#[y, x] = frames.[t, y, x]
    return 0
}
"#,
            "[rt.array-bounds]",
        ),
    ] {
        let out = compile_and_run_c23(src, &format!("{name}.suz"));
        assert_eq!(out.status.code(), Some(101), "{name}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected_substr), "{name}: {stderr}");
    }

    // 5. コンパイルエラー網羅
    for (name, src, rule) in [
        (
            "duplicate_axis",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n out#[i, i] = 1\n return 0 }",
            "decl.duplicate",
        ),
        (
            "shadow_local",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix y: len_t = 0\n out#[y, x] = 1\n return 0 }",
            "decl.shadowing",
        ),
        (
            "rank_mismatch_axes",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n out#[z, y, x] = 1\n return 0 }",
            "array.write",
        ),
        (
            "no_axis_in_multi_index",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix m = new #[1; 2, 2]\n out#[y, x] = m.[0, 1]\n return 0 }",
            "array.index",
        ),
        (
            "stencil_2d",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2, 2]\n out#[y, x] = a.[y + 1, x]\n return 0 }",
            "array.index",
        ),
        (
            "stencil_1d",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix b = new #[1; 2]\n out#[y, x] = b.[y + 1]\n return 0 }",
            "array.index",
        ),
        (
            "multi_index_outside",
            "fn main() -> u8 { fix m = new #[1; 2, 2]\n fix v = m.[0, 1] or 0\n return 0 }",
            "array.index",
        ),
        (
            "pre_eval_or_handler",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2, 2]\n out#[y, x] = a.[y, x] or 0\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "pre_eval_target_uses_axis",
            "fn get(i: len_t, a: .[i64]) -> .[i64] { return a }\nfn main() -> u8 { fix out = new #[0; 2, 2]\n fix b = new #[1; 2]\n out#[y, x] = get(y, b).[x]\n return 0 }",
            "array.index",
        ),
        (
            "or_return_in_axis_bulk",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2, 2]\n out#[y, x] = (10 / a.[y, x]) or return 1\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "enum_length_mismatch",
            "enum Kind: u8 { A, B }\nfn main() -> u8 { fix out = new #[0; Kind, 2]\n fix a = new #[1; 2, 2]\n out#[e, x] = a.[e, x]\n return 0 }",
            "array.enum-index",
        ),
        (
            "unindexed_rank_mismatch",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2]\n out#[] = a\n return 0 }",
            "array.bulk",
        ),
        (
            "unindexed_enum_slice",
            "enum Kind: u8 { A, B }\nfn main() -> u8 { fix out = new #[0; Kind, 2]\n out#[0:1] = 1\n return 0 }",
            "array.enum-index",
        ),
    ] {
        let err = suz::compile(src.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{name}: {err}");
    }
}

#[test]
fn bulk_array_init_covers_unindexed_axes_explicit_lengths_one_pass_and_errors() {
    // 1. 生成Cの1パス走査検証（memset なし、単一 suz_arena_alloc、restrict 付与）
    let c_unindexed = suz::compile(
        br#"
fn make_scaled(a: .[f32; n], b: .[f32; n]) -> #[f32] {
    return new #[=> a * 0.5 + b]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c_unindexed.contains("memset("),
        "unindexed bulk init must not zero-initialize:\n{c_unindexed}"
    );
    assert!(
        c_unindexed.contains("*restrict suz_bi_dst_")
            && c_unindexed.contains("*restrict suz_bi_in_"),
        "expected restrict pointers for freshly allocated bulk init:\n{c_unindexed}"
    );

    let c_axes = suz::compile(
        br#"
fn make_2d(a: .[f32; h, w], b: .[f32; h]) -> #[f32; _, _] {
    return new #[y, x => a.[y, x] * 0.5 + b.[y]]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c_axes.contains("memset("),
        "axis bulk init must not zero-initialize:\n{c_axes}"
    );
    assert!(
        c_axes.contains("*restrict suz_bi_dst_") && c_axes.contains("*restrict suz_bi_in_"),
        "expected restrict pointers for axis bulk init:\n{c_axes}"
    );

    // 2. 実行時動作（評価順・要素ごとの呼び出し/確保・空形状 O(N+1)・条件付きパディング・SoA・nilable/readonly変換）
    let runtime_src = r#"
enum Ch: u8 { Left, Right }
struct Node { x: i32 }
struct Pt { x: i32, y: i32 }

fn next_len(v: len_t, calls: #[i32]) -> len_t {
    calls#[0] += 1
    return v
}

fn make_item(calls: #[i32]) -> i32 {
    calls#[1] += 1
    return calls.[1] or 0
}

fn main() -> u8 {
    // 明示長は1回、要素式内の関数呼び出しは n 回
    fix calls = new #[0 as i32; 2]
    fix seq = new #[i: next_len(4, calls) => make_item(calls) + i as i32]
    if calls.[0] != 1 || calls.[1] != 4 { return 1 }
    if (seq.[0] or -1) != 1 || (seq.[3] or -1) != 7 { return 2 }

    // 要素ごとに new で別実体を確保
    fix nodes = new #[i: 3 => new Node { x: (i * 10) as i32 }]
    fix n0 = nodes.[0] or return 10
    n0#x = 99
    fix v0 = (nodes.[0] or new Node { x: -1 }).x
    fix v1 = (nodes.[1] or new Node { x: -1 }).x
    if v0 != 99 || v1 != 10 { return 3 }

    // 空形状 (1000000000, 0) でも O(N + 1) で即終了し要素式は 0 回
    fix empty_calls = new #[0 as i32; 2]
    fix huge = new #[y: 1000000000, x: 0 => make_item(empty_calls)]
    if empty_calls.[1] != 0 || len huge != 1000000000 { return 4 }

    // 固定添字（整数・列挙型）と nilable への暗黙変換
    fix samples = new #[0 as i32; 2, 2, Ch]
    samples.[1].[0]#[Ch.Right] = 42
    fix right: .[i32; _, _]? = new #[y, x => samples.[y, x, Ch.Right]]
    let r = right {
        if (r.[1].[0] or -1) != 42 || (r.[0].[0] or -1) != 0 { return 5 }
    } else {
        return 6
    }

    // SoA の軸なし一括生成（コピー）
    fix s1 = new soa #[i: 2 => Pt { x: (i + 1) as i32, y: (i + 10) as i32 }]
    fix s2 = new soa #[=> s1]
    fix p1 = s2.[1] or Pt { x: -1, y: -1 }
    if p1.x != 2 || p1.y != 11 { return 7 }

    // 丸括弧で囲んだ一括配列生成をその場で添字で読む（軸指定・軸なし・二項演算内）
    fix base = .[1, 2, 3]
    fix w1 = (new #[j => base.[j]]).[0] or 0
    fix w2 = (new #[=> base + 1]).[0] or 0
    fix w3 = 1 + ((new #[j => base.[j]]).[1] or 0)
    if w1 != 1 || w2 != 2 || w3 != 3 { return 8 }
    return 0
}
"#;
    let out = compile_and_run_c23(runtime_src, "bulk_array_init_runtime.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2b. クロージャによる軸変数の明示捕捉（受理）と未捕捉の拒否（[closure.scope]）
    let closure_capture_ok = r#"
fnshape Get() -> len_t
fn call(f: fn Get) -> len_t {
    return f()
}
fn main() -> u8 {
    fix a = .[1, 2, 3]
    fix r = new #[i => a.[i] + (call(fn [i]() -> len_t { return i }) as i64)]
    if (r.[2] or 0) != 5 { return 1 }
    return 0
}
"#;
    let out = compile_and_run_c23(closure_capture_ok, "bulk_init_closure_capture.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "closure capture stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let err = suz::compile(
        br#"
fnshape Get() -> len_t
fn call(f: fn Get) -> len_t {
    return f()
}
fn main() -> u8 {
    fix a = .[1, 2, 3]
    fix r = new #[i => a.[i] + (call(fn []() -> len_t { return i }) as i64)]
    return 0
}
"#,
    )
    .unwrap_err();
    assert_eq!(err.rule(), "closure.scope", "uncaptured axis: {err}");

    // 3. [arena.loop-allocation]: 配列要素に保存する new は警告なし、破棄する一時 new は警告あり
    let no_warn = suz::check_source(
        br#"
struct Node { x: i32 }
fn main() -> u8 {
    fix nodes = new #[i: 3 => new Node { x: i as i32 }]
    if len nodes != 3 { return 1 }
    return 0
}
"#,
        suz::ArithmeticMode::Default,
    )
    .unwrap();
    assert!(
        !no_warn.iter().any(|w| w.rule() == "arena.loop-allocation"),
        "stored node allocation must not trigger arena.loop-allocation: {no_warn:?}"
    );

    let with_warn = suz::check_source(
        br#"
struct Node { x: i32 }
fn main() -> u8 {
    fix vals = new #[i: 3 => (new Node { x: i as i32 }).x]
    if len vals != 3 { return 1 }
    return 0
}
"#,
        suz::ArithmeticMode::Default,
    )
    .unwrap();
    assert!(
        with_warn
            .iter()
            .any(|w| w.rule() == "arena.loop-allocation"),
        "discarded temp allocation must trigger arena.loop-allocation: {with_warn:?}"
    );

    // 4. 実行時パニック（確保前）
    for (name, src, expected) in [
        (
            "explicit_len_mismatch",
            "fn main() -> u8 {\n fix a = .[1, 2, 3]\n fix b = new #[i: 5 => a.[i]]\n return 0\n}",
            "[rt.array-bounds]",
        ),
        (
            "negative_explicit_len",
            "fn main() -> u8 {\n fix n: i32 = -1\n fix b = new #[i: n => 0]\n return 0\n}",
            "[rt.array-size]",
        ),
        (
            "empty_shape_mismatch",
            "fn main() -> u8 {\n fix a = new #[0; 0, 2]\n fix b = new #[0; 0, 3]\n fix c = new #[y, x => a.[y, x] + b.[y, x]]\n return 0\n}",
            "[rt.array-bounds]",
        ),
        (
            "fixed_index_oob",
            "fn main() -> u8 {\n fix f = new #[0; 2, 2, 2]\n fix t: len_t = 2\n fix c = new #[y, x => f.[t, y, x]]\n return 0\n}",
            "[rt.array-bounds]",
        ),
    ] {
        let out = compile_and_run_c23(src, &format!("bulk_init_{name}.suz"));
        assert_eq!(out.status.code(), Some(101), "{name}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{name}: {stderr}");
    }

    // 5. コンパイルエラー網羅
    for (name, src, rule) in [
        (
            "no_new",
            "fn main() -> u8 { fix a = .[1, 2]\n fix b = .[=> a]\n return 0 }",
            "array.bulk",
        ),
        (
            "no_array_ref",
            "fn main() -> u8 { fix a = new #[=> 1]\n return 0 }",
            "array.bulk",
        ),
        (
            "uninferrable_axis",
            "fn main() -> u8 { fix a = new #[i => i]\n return 0 }",
            "array.bulk",
        ),
        (
            "conditional_only_axis",
            "fn main() -> u8 { fix a = .[1, 2]\n fix b = new #[i => ifexpr true { a.[i] or 0 } else { 0 }]\n return 0 }",
            "array.bulk",
        ),
        (
            "duplicate_axis",
            "fn main() -> u8 { fix a = new #[i: 2, i: 2 => 0]\n return 0 }",
            "decl.duplicate",
        ),
        (
            "shadow_axis",
            "fn main() -> u8 { fix i: len_t = 0\n fix a = new #[i: 2 => 0]\n return 0 }",
            "decl.shadowing",
        ),
        (
            "trailing_comma",
            "fn main() -> u8 { fix a = new #[i: 2, => 0]\n return 0 }",
            "array.bulk",
        ),
        (
            "or_return_unindexed",
            "fn main() -> u8 { fix a = .[10, 20]\n fix b = .[2, 0]\n fix c = new #[=> a / b or return 1]\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "or_return_axes",
            "fn main() -> u8 { fix c = new #[i: 2 => (10 / i) or return 1]\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "void_element",
            "fn noop() -> void {}\nfn main() -> u8 { fix a = new #[i: 2 => noop()]\n return 0 }",
            "array.type",
        ),
        (
            "soa_non_struct",
            "fn main() -> u8 { fix a = new soa #[i: 2 => 1]\n return 0 }",
            "array.soa-type",
        ),
        (
            "layout_mismatch",
            "struct Pt { x: i32 }\nfn main() -> u8 { fix a: #[Pt] = new soa #[i: 2 => Pt { x: 0 }]\n return 0 }",
            "array.initializer-type",
        ),
        (
            "const_negative_explicit_len",
            "fn main() -> u8 { fix a = new #[i: -1 => 0]\n return 0 }",
            "array.layout",
        ),
        (
            "rank_mismatch",
            "fn main() -> u8 { fix a: #[i64; _, _] = new #[i: 2 => 0]\n return 0 }",
            "array.initializer-type",
        ),
    ] {
        let err = suz::compile(src.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{name}: {err}");
    }
}

#[test]
fn array_reduction_covers_exact_int_8lane_float_nan_short_circuit_nesting_and_errors() {
    let runtime_source = r#"
enum Axis: u8 { A, B }
struct Vec2 { x: f64, y: f64 }

fn Vec2.*(other: Vec2) -> f64 {
    return self.x * other.x + self.y * other.y
}

fn ref_sum8_f32(a: .[f32]) -> f32 {
    var l0: f32 = 0.0
    var l1: f32 = 0.0
    var l2: f32 = 0.0
    var l3: f32 = 0.0
    var l4: f32 = 0.0
    var l5: f32 = 0.0
    var l6: f32 = 0.0
    var l7: f32 = 0.0
    var i: len_t = 0
    while i < len a {
        fix v = a.[i] or 0.0
        fix lane = i % 8
        if lane == 0 { l0 = l0 + v } elif lane == 1 { l1 = l1 + v } elif lane == 2 { l2 = l2 + v } elif lane == 3 { l3 = l3 + v } elif lane == 4 { l4 = l4 + v } elif lane == 5 { l5 = l5 + v } elif lane == 6 { l6 = l6 + v } else { l7 = l7 + v }
        i = i + 1
    }
    fix t0 = l0 + l4
    fix t1 = l1 + l5
    fix t2 = l2 + l6
    fix t3 = l3 + l7
    return (t0 + t2) + (t1 + t3)
}

fn ref_sum8_2d_f32(m: .[f32; _, _], rows: len_t, cols: len_t) -> f32 {
    var l0: f32 = 0.0
    var l1: f32 = 0.0
    var l2: f32 = 0.0
    var l3: f32 = 0.0
    var l4: f32 = 0.0
    var l5: f32 = 0.0
    var l6: f32 = 0.0
    var l7: f32 = 0.0
    var idx: len_t = 0
    var y: len_t = 0
    while y < rows {
        var x: len_t = 0
        while x < cols {
            fix v = m.[y].[x] or 0.0
            fix lane = idx % 8
            if lane == 0 { l0 = l0 + v } elif lane == 1 { l1 = l1 + v } elif lane == 2 { l2 = l2 + v } elif lane == 3 { l3 = l3 + v } elif lane == 4 { l4 = l4 + v } elif lane == 5 { l5 = l5 + v } elif lane == 6 { l6 = l6 + v } else { l7 = l7 + v }
            idx = idx + 1
            x = x + 1
        }
        y = y + 1
    }
    fix t0 = l0 + l4
    fix t1 = l1 + l5
    fix t2 = l2 + l6
    fix t3 = l3 + l7
    return (t0 + t2) + (t1 + t3)
}

fn record_f64(log_arr: #[i64], count: mut len_t, idx: len_t, val: f64) -> f64 {
    fix c = .count
    if c < len log_arr {
        log_arr#[c] = idx as i64
    }
    #count = c + 1
    return val
}

fn min_or_return_f64(buf: .[f64]) -> f64 {
    fix m = min[=> buf] or return -99.0
    return m
}

fn max_or_return_i64(buf: .[i64]) -> i64 {
    fix m = max[=> buf] or return -88
    return m
}

fn proven_nonempty_1d(buf: .[f64]) -> f64 {
    if len buf > 0 {
        return max[=> buf]
    }
    return -1.0
}

fn sum[T](x: T) -> T {
    return x
}

fn main() -> u8 {
    // 1. 整数正確な和（u8平均・128bit必要ケース・min/max正確な比較）
    fix bytes: .[u8] = .[200, 200, 200]
    fix avg: u8 = sum[=> bytes] / len bytes
    if avg != 200 { return 1 }

    fix big: .[i64] = .[5000000000000000000, 5000000000000000000]
    fix half: i64 = sum[=> big] / 2
    if half != 5000000000000000000 { return 2 }

    fix u8s: .[u8] = .[250, 200, 240]
    fix mn_plus: u16 = min[=> u8s + 20]
    fix mx_plus: u16 = max[=> u8s + 20]
    if mn_plus != 220 || mx_plus != 270 { return 3 }

    // 2. 浮動小数点 sum の 8 レーン固定加算木一致（長さ 0, 1, 3, 7, 8, 9, 15, 16, 17）
    fix lens: .[len_t] = .[0, 1, 3, 7, 8, 9, 15, 16, 17]
    for n in lens {
        fix arr = new #[i: n => ((i as f32) + 1.0) * 0.125 + (ifexpr i % 3 == 0 { 1.0e6 } else { -0.3 })]
        fix got = sum[=> arr]
        fix exp = ref_sum8_f32(arr)
        if got != exp { return 4 }
    }

    // 3. 多次元境界での 8 レーン一致（2x3, 2x10, 3x5）
    fix m23 = new #[y: 2, x: 3 => ((y * 3 + x) as f32) * 0.375 + 1.0e5]
    if sum[=> m23] != ref_sum8_2d_f32(m23, 2, 3) { return 5 }
    fix m210 = new #[y: 2, x: 10 => ((y * 10 + x) as f32) * 0.25 + (ifexpr (y + x) % 2 == 0 { 1.0e6 } else { -1.0e6 })]
    if sum[=> m210] != ref_sum8_2d_f32(m210, 2, 10) { return 6 }
    fix m35 = new #[y: 3, x: 5 => ((y * 5 + x) as f32) * 0.125]
    if sum[=> m35] != ref_sum8_2d_f32(m35, 3, 5) { return 7 }

    // 4. 副作用の評価順（8要素ブロック化しても走査順 0..9 を維持、min/maxはNaN後も継続）
    fix order = new #[0; 10]
    fix cnt = new (0 as len_t)
    fix s_side = sum[i: 10 => record_f64(order, cnt, i, (i as f64) + 1.0)]
    if s_side != 55.0 || .cnt != 10 { return 8 }
    var k: len_t = 0
    while k < 10 {
        if (order.[k] or -1) != (k as i64) { return 9 }
        k = k + 1
    }

    fix nan_cnt = new (0 as len_t)
    fix nan_vals = .[1.0, nan, 3.0, 4.0]
    fix mn_nan = min[i => record_f64(order, nan_cnt, i, nan_vals.[i])]
    if mn_nan == mn_nan || .nan_cnt != 4 { return 10 }

    // 5. all / any の短絡評価
    fix sc_cnt = new (0 as len_t)
    fix sc_vals = .[1.0, 2.0, 3.0, 4.0]
    fix has_two = any[i => record_f64(order, sc_cnt, i, sc_vals.[i]) == 2.0]
    if not has_two || .sc_cnt != 2 { return 11 }

    // 6. 空配列と or return、非空証明、列挙型全軸非空
    fix empty_f: .[f64] = new #[0.0; 0]
    if min_or_return_f64(empty_f) != -99.0 { return 12 }
    fix empty_i: .[i64] = new #[0; 0]
    if max_or_return_i64(empty_i) != -88 { return 13 }
    if proven_nonempty_1d(.[3.0, 7.0, 2.0]) != 7.0 { return 14 }
    if proven_nonempty_1d(empty_f) != -1.0 { return 15 }

    fix enum_arr = new #[10; Axis, Axis]
    enum_arr.[Axis.A]#[Axis.B] = 42
    if max[=> enum_arr] != 42 { return 16 }

    // 7. 空の巨大多次元 (1000000000, 0) で本体 0 回
    fix huge_empty = new #[0.0; 1000000000, 0]
    if sum[=> huge_empty] != 0.0 { return 17 }
    if not all[=> huge_empty == 1.0] { return 18 }
    if any[=> huge_empty == 0.0] { return 19 }

    // 8. 演算子メソッドの結果（数値）の集約
    fix v1 = .[Vec2 { x: 1.0, y: 2.0 }, Vec2 { x: 3.0, y: 4.0 }]
    fix v2 = .[Vec2 { x: 5.0, y: 6.0 }, Vec2 { x: 7.0, y: 8.0 }]
    if sum[=> v1 * v2] != 70.0 { return 20 }

    // 9. 通常変数名・汎用関数呼び出しとの非衝突・静的既知長 new #[...] の min/max（or 不要）
    fix min = 10
    fix max = 20
    fix all = true
    fix any = false
    if min + max != 30 || not all || any { return 21 }
    if sum[i64](99) != 99 { return 22 }
    fix known_new = new #[1.0, 2.0]
    if max[=> known_new] != 2.0 { return 23 }
    return 0
}
"#;
    let out = compile_and_run_c23(runtime_source, "array_reduction_runtime.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 生成 C の契約 [runtime.array-reduction] を確認（128bit ベクトル累積・8 要素ブロック加算・% 8 なし）
    let c_sum = suz::compile(
        br#"
fn f(a: .[f32]) -> f32 {
    return sum[=> a]
}
fn main() -> u8 { return 0 }
"#,
    )
    .expect("compile float sum");
    assert!(
        c_sum.contains("suz_f32x4"),
        "expected 128-bit vector type suz_f32x4 in C"
    );
    assert!(
        c_sum.contains("+ 8 <="),
        "expected 8-element block loop in C"
    );
    assert!(!c_sum.contains("% 8"), "must not use % 8 lane indexing");

    // 64 ビット整数の sum は要素式が失敗しないとき _BitInt(128) で累積し suz_exact_add を呼ばない
    let c_i64_sum = suz::compile(
        br#"
fn si(a: .[i64]) -> i64 {
    return sum[=> a] or 0
}
fn main() -> u8 { return 0 }
"#,
    )
    .expect("compile i64 sum");
    assert!(
        c_i64_sum.contains("signed _BitInt(128)"),
        "expected signed _BitInt(128) accumulator for i64 sum"
    );
    assert!(
        !c_i64_sum.contains("suz_exact_add"),
        "must not call suz_exact_add per element when element cannot fail"
    );

    // 3 重入れ子の浮動小数点 sum でも生成 C が指数爆発しない
    let c_nested3 = suz::compile(
        br#"
fn s3(a: .[f64; x, y, z]) -> f64 {
    return sum[i: x => sum[j: y => sum[k: z => a.[i, j, k]]]]
}
fn main() -> u8 { return 0 }
"#,
    )
    .expect("compile 3-level nested float sum");
    assert!(
        c_nested3.len() < 32_000,
        "3-level nested float sum generated unexpectedly large C: {} bytes",
        c_nested3.len()
    );

    // 非空保証済みの min/max に付いた冗長な or は警告 [array.redundant-handler]（コンパイルエラーではない）
    for src in [
        "fn main() -> u8 { fix a = .[1.0, 2.0]\n fix x = min[=> a] or 0.0\n return 0 }",
        "fn main() -> u8 { fix a = new #[1.0, 2.0]\n fix x = max[=> a] or 0.0\n return 0 }",
    ] {
        let warnings = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        assert_eq!(warnings.len(), 1, "{src}: {warnings:?}");
        assert_eq!(warnings[0].rule(), "array.redundant-handler", "{src}");
    }

    // 拒否されるべきケース
    for (name, src, rule) in [
        (
            "min_missing_or_1d",
            "fn f(a: .[f64]) -> f64 { return min[=> a] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_axis_explicit",
            "fn f(n: len_t) -> len_t { return max[i: n => i] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_axis_inferred",
            "fn f(b: .[f64]) -> f64 { return max[i => b.[i]] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_2d_only_first_proven",
            "fn f(m: .[f64; _, _]) -> f64 { if len m > 0 { return max[=> m] }\n return 0.0 }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_2d_partial_enum",
            "enum Kind: u8 { A, B }\nfn f(m: .[f64; Kind, _]) -> f64 { return max[=> m] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "sum_f64_to_f32_type_mismatch",
            "fn main() -> u8 { fix a: .[f64] = .[16777217.0, 0.0]\n fix t: f32 = sum[=> a]\n return 0 }",
            "type.expected",
        ),
        (
            "sum_non_numeric_bool",
            "fn main() -> u8 { fix a = .[true, false]\n fix x = sum[=> a]\n return 0 }",
            "array.reduction",
        ),
        (
            "sum_non_numeric_struct",
            "struct Pt { x: i32 }\nfn main() -> u8 { fix a = .[Pt { x: 1 }]\n fix x = sum[=> a]\n return 0 }",
            "array.reduction",
        ),
        (
            "all_non_bool",
            "fn main() -> u8 { fix a = .[1, 2]\n fix x = all[=> a]\n return 0 }",
            "type.expected",
        ),
        (
            "unindexed_no_array",
            "fn main() -> u8 { fix x = sum[=> 1]\n return 0 }",
            "array.bulk",
        ),
        (
            "or_return_in_element",
            "fn main() -> u8 { fix a = .[1, 2]\n fix b = .[1, 0]\n fix x = sum[=> a / b or return 1]\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "sum_width_overflow_3d_i64",
            "fn f(a: .[i64; _, _, _]) -> i64 { return sum[=> a] or 0 }\nfn main() -> u8 { return 0 }",
            "arith.width",
        ),
        (
            "reduction_in_const",
            "fix C = sum[=> .[1, 2, 3]]\nfn main() -> u8 { return 0 }",
            "const.expression",
        ),
    ] {
        let err = suz::compile(src.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{name}: {err}");
    }

    // 空になりうる軸指定 sum[i: n => 1] は 0 を含み、10 / sum[i: n => 1] はゼロ除算検査が効く（or -1 で -1 を返す）
    let div_zero_src = r#"
fn f(n: len_t) -> i64 {
    return 10 / sum[i: n => 1] or -1
}
fn main() -> u8 {
    if f(0) != -1 { return 1 }
    if f(2) != 5 { return 2 }
    return 0
}
"#;
    let out = compile_and_run_c23(div_zero_src, "array_reduction_div_zero.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 段階2指摘2: 軸なしリダクションの後ろで証明済み条件を失わない
    let keep_facts_src = r#"
fn g1(a: .[i64]) -> i64 {
    if len a >= 1 { return max[=> a] + a.[0] }
    return 0
}
fn g2(a: .[i64]) -> i64 {
    if len a >= 1 { return max[=> a] + min[i => a.[i]] }
    return 0
}
fn g3(a: .[i64]) -> i64 {
    if len a >= 1 {
        fix x: i64 = sum[=> a] or 0
        return a.[0] + x
    }
    return 0
}
fn main() -> u8 {
    fix a = .[10, 20, 5]
    if g1(a) != 30 || g2(a) != 25 || g3(a) != 45 { return 1 }
    return 0
}
"#;
    let out = compile_and_run_c23(keep_facts_src, "array_reduction_keep_facts.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 段階2指摘3: 固定添字を含むリダクションが C コンパイル通り、範囲外で [rt.array-bounds] パニックする
    for (name, body) in [
        ("sum_fixed_oob", "fix r: i64 = sum[y => m.[y, 5]] or 0"),
        ("max_fixed_oob", "fix r: i64 = max[y => m.[y, 5]] or 0"),
        ("all_fixed_oob", "fix r: bool = all[y => m.[y, 5] > 0]"),
    ] {
        let src = format!(
            "fn g(m: .[i64; h, w]) -> void {{\n    {body}\n}}\nfn main() -> u8 {{\n    fix m = .[[1, 2], [3, 4]]\n    g(m)\n    return 0\n}}\n"
        );
        let out = compile_and_run_c23(&src, &format!("{name}.suz"));
        assert_ne!(out.status.code(), Some(0), "{name}: expected panic");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("[rt.array-bounds]"),
            "{name}: expected [rt.array-bounds], got: {stderr}"
        );
    }

    // 段階2指摘4: 集約に入らない要素式の算術（sum/all/new #[...]）が [diagnostic.arithmetic] の対象になる
    for (name, stmt) in [
        ("sum_elem_arith", "fix s = sum[i: n => g(a.[i] * 2)]"),
        ("all_elem_arith", "fix s = all[i: n => g(a.[i] * 2) > 0.0]"),
        (
            "bulk_init_elem_arith",
            "fix s = new #[i: n => g(a.[i] * 2)]",
        ),
    ] {
        let src = format!(
            "fn g(x: u8) -> f64 {{ return 1.0 }}\nfn f(a: .[u8], n: len_t) -> void {{\n    if n > len a {{ return }}\n    {stmt}\n}}\nfn main() -> u8 {{ return 0 }}\n"
        );
        let warnings = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.rule() == "diagnostic.arithmetic" && w.line == 4),
            "{name}: expected diagnostic.arithmetic warning on line 4, got: {warnings:?}"
        );
    }

    // 段階2指摘5: 冗長な or の警告に根拠条件の関連診断が付く
    let redundant_note_src = r#"
fn f(a: .[f64]) -> f64 {
    if len a > 0 {
        return max[=> a] or 0.0
    }
    return 0.0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(redundant_note_src.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].rule(), "array.redundant-handler");
    assert!(
        warnings[0]
            .related
            .iter()
            .any(|r| r.rule() == "array.bounds-proof" && r.line == 3),
        "expected related diagnostic on line 3, got: {:?}",
        warnings[0].related
    );

    // 段階3指摘1: 集約に入る要素式の算術はリダクション全体で1件だけ数え、or 処理済みなら0件
    let handled_nested_arith = r#"
fn f(a: .[u8], n: len_t) -> u8 {
    if n > len a { return 0 }
    fix s3: u8 = sum[i: n => sum[j: n => a.[j] + 1]] or 0
    fix s1: u8 = sum[=> a * 2] or 0
    fix m1: u8 = (max[i: n => a.[i] + 1] or 0) or 0
    return (s3 + s1 or 0) + m1 or 0
}
fn main() -> u8 { return f(.[200, 100], 2) }
"#;
    let warnings =
        suz::check_source(handled_nested_arith.as_bytes(), suz::ArithmeticMode::Deny).unwrap();
    assert!(
        warnings.is_empty(),
        "expected no arithmetic diagnostics when handled, got: {warnings:?}"
    );

    let unhandled_single_arith = r#"
fn f(a: .[u8]) -> u8 {
    fix s1: u8 = sum[=> a * 2]
    return s1
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(unhandled_single_arith.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
    assert_eq!(
        warnings.len(),
        1,
        "expected exactly 1 arithmetic warning for sum[=> a * 2], got: {warnings:?}"
    );
    assert_eq!(warnings[0].rule(), "diagnostic.arithmetic");

    // 段階3指摘2: 配列の列挙・反復初期化の要素と長さの算術も [diagnostic.arithmetic] の対象になる
    let array_init_arith = r#"
fn f(k: i64) -> i64 {
    fix p = new #[k * 2, 3]
    fix q = new #[k * 2; 2]
    return (p.[0] or 0) + (q.[0] or 0) or 0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(array_init_arith.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
    let lines: Vec<usize> = warnings
        .iter()
        .filter(|w| w.rule() == "diagnostic.arithmetic")
        .map(|w| w.line)
        .collect();
    assert_eq!(
        lines,
        vec![3, 4],
        "expected arithmetic warnings on lines 3 and 4, got: {warnings:?}"
    );

    // 段階4指摘1: min/max の代替値の中の算術も [diagnostic.arithmetic] の対象になる
    let reduction_fallback_arith = r#"
fn f(a: .[i64], k: i64) -> i64 {
    fix m = max[=> a] or k + 1
    return m
}
fn main() -> u8 { return 0 }
"#;
    let warnings = suz::check_source(
        reduction_fallback_arith.as_bytes(),
        suz::ArithmeticMode::Warn,
    )
    .unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.rule() == "diagnostic.arithmetic" && w.line == 3),
        "expected arithmetic warning on line 3 for max fallback k + 1, got: {warnings:?}"
    );

    // 段階4指摘2: 配列の添字・切り出しの代替値の中の算術も [diagnostic.arithmetic] の対象になる
    let array_fallback_arith = r#"
fn f(a: .[i64], k: i64) -> i64 {
    fix x = a.[0] or k + 1
    fix s = a.[0:1] or new #[k + 2]
    return (x + (s.[0] or 0)) or 0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(array_fallback_arith.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
    let lines: Vec<usize> = warnings
        .iter()
        .filter(|w| w.rule() == "diagnostic.arithmetic")
        .map(|w| w.line)
        .collect();
    assert_eq!(
        lines,
        vec![3, 4],
        "expected arithmetic warnings on lines 3 and 4 for array fallbacks, got: {warnings:?}"
    );
}

#[test]
fn range_indexed_array_semantics_and_edge_cases() {
    let source = r#"
range Solo: u8 = 5..=5
range Month: u8 = 1..<13
range Step: i8 = -1..=1
range HighU64: u64 = 18446744073709551614..<18446744073709551616
range LowI64: i64 = -9223372036854775808..=-9223372036854775807

fix DAYS: .[u8; Month] = .[31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
fix PLAIN: .[i32] = .[100, 200, 300]

fn bump(c: mut i32, v: i32) -> i32 {
    #c = .c + 1 or 0
    return v
}

fn make_days(c: mut i32) -> .[u8; Month] {
    #c = .c + 10 or 0
    return DAYS
}

fn write_next_or_first(a: #[i32; Month], m: Month, c: mut i32) -> void {
    a#[m + 1 or 1] = bump(c, 99)
}

fn runtime_read_plain(m: Month) -> i32 {
    return PLAIN.[m] or -1
}

fn main() -> u8 {
    // 1要素の値域制限型
    fix solo: #[i32; Solo] = new #[42]
    if len solo != 1 || solo.[5] != 42 { return 1 }
    solo#[5] = 99
    if solo.[5] != 99 { return 2 }

    // len の対象式評価・副作用の維持
    fix c = new (0 as i32)
    if len make_days(c) != 12 || .c != 10 { return 3 }

    // 添字位置の算術式 + or 代替値（配列アクセス自体は境界検査不要）
    fix table: #[i32; Month] = new #[0; Month]
    write_next_or_first(table, 12, c)
    if .c != 11 || table.[1] != 99 { return 4 }
    write_next_or_first(table, 11, c)
    if .c != 12 || table.[12] != 99 { return 5 }

    // 長さ次元配列を値域制限型の値で添字するときは 0 始まり（下限を引かない）
    fix m1: Month = 1
    if (PLAIN.[m1] or -1) != 200 || runtime_read_plain(m1) != 200 { return 6 }

    // 負の下限の for/rev で負の値がそのまま保たれる（非負扱いされない）
    fix step_vals: .[i32; Step] = .[10, 20, 30]
    var neg_seen: i32 = 0
    for s, v in step_vals {
        if s < 0 {
            neg_seen = v
        }
    }
    if neg_seen != 10 { return 7 }

    // 浮動小数点 sum の 8 レーン割り当ては走査順の 0 始まり（Month=1 がレーン 0）
    fix f_range: .[f32; Month] = .[
        1.0e7, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0,
        1.0, 0.25, 0.5, 0.75,
    ]
    fix f_plain: .[f32] = .[
        1.0e7, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0,
        1.0, 0.25, 0.5, 0.75,
    ]
    fix s_range: f32 = sum[m: Month => f_range.[m]]
    fix s_plain: f32 = sum[i: 12 => f_plain.[i]]
    if s_range != s_plain { return 8 }

    // u64::MAX / i64::MIN 付近の実行時添字・一括初期化・for
    fix hi: #[i32; HighU64] = new #[k: HighU64 => k - 18446744073709551614]
    if hi.[18446744073709551614] != 0 || hi.[18446744073709551615] != 1 { return 9 }
    var hi_sum: i32 = 0
    for k, v in hi {
        if k == 18446744073709551615 {
            hi_sum = hi_sum + v + 10 or return 10
        }
    }
    if hi_sum != 11 { return 11 }

    fix lo = new #[k: LowI64 => ifexpr k == -9223372036854775808 { 1 as i32 } else { 2 as i32 }]
    if lo.[-9223372036854775808] != 1 || lo.[-9223372036854775807] != 2 { return 12 }
    var lo_rev: i32 = 0
    rev k, v in lo {
        lo_rev = lo_rev * 10 + v or return 13
    }
    if lo_rev != 21 { return 14 }

    return 0
}
"#;
    let output = compile_and_run_c23(source, "range_indexed_semantics.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn range_indexed_array_rejections() {
    let cases: &[(&str, &str)] = &[
        // 1. 要素数が len_t 上限超（型注釈）
        (
            "range Huge: u64 = 0..=18446744073709551615\nfn f(a: .[u8; Huge]) -> void {}\nfn main() -> u8 { return 0 }\n",
            "array.layout",
        ),
        // 2. 他次元が長さ 0 でも len_t 上限超は拒否
        (
            "range Huge: i64 = -2147483648..=2147483647\nfn main() -> u8 {\n    fix a = new #[0 as u8; 0, Huge]\n    return 0\n}\n",
            "array.layout",
        ),
        // 3. 一括配列生成の軸指定でも len_t 上限超は拒否
        (
            "range Huge: u64 = 0..=2147483648\nfn main() -> u8 {\n    fix a = new #[r: Huge => 0 as u8]\n    return 0\n}\n",
            "array.layout",
        ),
        // 4. 反復初期化で整数長は拒否
        (
            "range Month: u8 = 1..=12\nfn main() -> u8 {\n    fix a: .[u8; Month] = .[0; 12]\n    return 0\n}\n",
            "array.enum-init",
        ),
        // 5. 位置列挙の要素数不一致
        (
            "range Month: u8 = 1..=12\nfn main() -> u8 {\n    fix a: .[u8; Month] = .[1, 2, 3]\n    return 0\n}\n",
            "array.enum-init",
        ),
        // 6. 整数キー付き構文は拒否
        (
            "range Step: i8 = -1..=1\nfn main() -> u8 {\n    fix a: .[i32; Step] = .[0: 1, 1: 2, 2: 3]\n    return 0\n}\n",
            "array.enum-init",
        ),
        // 7. 既存の長さ次元配列参照から値域制限型添字配列への暗黙変換は拒否
        (
            "range Step: i8 = -1..=1\nfn main() -> u8 {\n    fix p: .[i32] = .[1, 2, 3]\n    fix r: .[i32; Step] = p\n    return 0\n}\n",
            "type.expected",
        ),
        // 8. 通常整数による添字は拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: .[u8; Month], i: u8) -> u8 { return a.[i] }\nfn main() -> u8 { return 0 }\n",
            "type.expected",
        ),
        // 9. 範囲外リテラル添字は拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: .[u8; Month]) -> u8 { return a.[0] }\nfn main() -> u8 { return 0 }\n",
            "lit.range",
        ),
        // 10. スライス a.[:] は拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: .[u8; Month]) -> .[u8; Month] { return a.[:] }\nfn main() -> u8 { return 0 }\n",
            "array.enum-index",
        ),
        // 11. 一括切り出し書き込みは拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: #[u8; Month]) -> void { a#[0:2] = 0 }\nfn main() -> u8 { return 0 }\n",
            "array.enum-index",
        ),
        // 12. 別の値域制限型同士の一括演算混在は拒否
        (
            "range StepA: i8 = -1..=1\nrange StepB: i8 = -1..=1\nfn f(a: #[i32; StepA], b: .[i32; StepB]) -> void { a#[] = b }\nfn main() -> u8 { return 0 }\n",
            "array.bulk",
        ),
    ];

    for (idx, (src, expected_rule)) in cases.iter().enumerate() {
        let err = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Default).unwrap_err();
        assert_eq!(
            err.rule(),
            *expected_rule,
            "case #{idx} expected [{expected_rule}], got: {err:?}"
        );
    }

    // 要素数上限超の診断位置は宣言ではなく「添字の型として書いた寸法の位置」を指す
    let dim_loc_cases: &[(&str, usize, usize)] = &[
        (
            "range Rr: i64 = -9223372036854775808..=9223372036854775807\nfn main() -> u8 {\n    fix a: #[u8; Rr]? = nil\n    return 0\n}\n",
            3,
            18,
        ),
        (
            "range Huge: u64 = 0..=18446744073709551615\nfn f(a: .[u8; Huge]) -> void {}\nfn main() -> u8 { return 0 }\n",
            2,
            15,
        ),
        (
            "range Huge: u64 = 0..=18446744073709551615\nfix A: .[u8; Huge]? = nil\nfn main() -> u8 { return 0 }\n",
            2,
            14,
        ),
    ];
    for (idx, (src, line, col)) in dim_loc_cases.iter().enumerate() {
        let err = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Default).unwrap_err();
        assert_eq!(err.rule(), "array.layout", "dim_loc #{idx}: {err:?}");
        assert_eq!(
            (err.line, err.column),
            (*line, *col),
            "dim_loc #{idx} expected {line}:{col}, got {}:{} ({err:?})",
            err.line,
            err.column
        );
    }

    // 一括書き込みで別の値域制限型を混ぜた診断文は index-typed を使う
    let mix_err = suz::check_source(
        b"range Ma: u8 = 1..=3\nrange Mb: u8 = 1..=3\nfn main() -> u8 {\n    fix a = new #[0; Ma]\n    fix b = new #[0; Mb]\n    a#[] = b\n    return 0\n}\n",
        suz::ArithmeticMode::Default,
    )
    .unwrap_err();
    assert_eq!(mix_err.rule(), "array.bulk");
    assert!(
        mix_err.message().contains("index-typed") && !mix_err.message().contains("enum-indexed"),
        "expected index-typed in message, got: {}",
        mix_err.message()
    );

    // 13. 不要な or に対する [array.redundant-handler] 警告
    let redundant_or = r#"
range Month: u8 = 1..=12
fn f(a: .[u8; Month], m: Month) -> u8 {
    return a.[m] or 0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(redundant_or.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.rule() == "array.redundant-handler"),
        "expected [array.redundant-handler], got: {warnings:?}"
    );
}

#[test]
fn range_indexed_array_generated_c_omits_lengths_and_bounds_checks() {
    let source = r#"
range Month: u8 = 1..=12
range LowI64: i64 = -9223372036854775808..=-9223372036854775807

fn read_month(a: .[i32; Month], m: Month) -> i32 {
    return a.[m]
}

fn read_low(a: .[i32; LowI64], k: LowI64) -> i32 {
    return a.[k]
}

fn read_mixed(a: .[i32; _, Month], i: len_t, m: Month) -> i32 {
    return a.[i].[m] or 0
}

fn main() -> u8 {
    fix m = new #[0 as i32; Month]
    fix l = new #[0 as i32; LowI64]
    fix x = new #[0 as i32; 2, Month]
    fix r = read_month(m, 1) + read_low(l, -9223372036854775808) + read_mixed(x, 0, 12) or 0
    if r != 0 { return 1 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).unwrap();
    // 値域制限型のみの配列記述子に lengths フィールドを持たせない
    assert!(
        c.contains("typedef struct { const void *data; } suz_readonly_array_"),
        "expected range-only array descriptor without lengths field in:\n{c}"
    );
    // 長さ次元 + 値域制限型次元の記述子は lengths[1] のみ
    assert!(
        c.contains("int32_t lengths[1];"),
        "expected mixed [_, Month] array descriptor with lengths[1] in:\n{c}"
    );
    // 非ゼロ下限のオフセットは符号なし64ビット減算で正確に計算する
    assert!(
        c.contains("UINT64_C(1)"),
        "expected exact unsigned offset subtraction for Month in:\n{c}"
    );
    assert!(
        c.contains("UINT64_C(9223372036854775808)"),
        "expected exact unsigned offset subtraction for LowI64 (INT64_MIN) in:\n{c}"
    );
}
