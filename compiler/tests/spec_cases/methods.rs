#[test]
fn hash_in_receiver_fields_reports_method_call_syntax() {
    for call in [
        "v#pos#shift(1)",
        "(v)#pos#shift(1)",
        "v#pos.read()",
        "v#inner.pos#shift(1)",
        "fix n = v#pos.read()",
    ] {
        let source = format!(
            "struct Pos {{ x: i32 }}\nstruct Ve {{ pos: Pos }}\nfn Pos#shift(d: i32) -> void {{ self#x += d }}\nfn Pos.read() -> i32 {{ return self.x }}\nfn main() -> u8 {{\nvar v = Ve {{ pos: Pos {{ x: 1 }} }}\n{call}\nreturn 0\n}}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "method.call", "{call}: {error}");
        assert!(
            error
                .to_string()
                .contains("use . to access receiver fields before calling a method"),
            "{error}"
        );
    }
    // 同じ記号の並びでも、代入先なら既存の代入規則で診断する。
    let error = suz::compile(
        b"struct Pos { x: i32 }\nstruct Ve { pos: Pos }\nfn main() -> u8 {\nvar v = Ve { pos: Pos { x: 1 } }\nv#pos#x = 2\nreturn 0\n}",
    )
    .unwrap_err();
    assert_eq!(error.rule(), "assign.target");
}

#[test]
fn methods_reject_invalid_receivers_names_and_writes() {
    for (declaration, body, rule) in [
        ("fn Counter.value() -> i32 { return 0 }", "", "method.name"),
        ("fn Counter.get() -> i32 { return 0 }", "", "method.name"),
        ("fn Counter#get() -> void {}", "", "method.name"),
        ("fn i32.get() -> i32 { return 0 }", "", "method.target-type"),
        (
            "fn Counter.bad() -> void { self#value = 1 }",
            "",
            "fn.parameter",
        ),
        (
            "",
            "fix c = Counter { value: 1 }\nc#add(1)",
            "method.write-target",
        ),
        ("", "(Counter { value: 1 })#add(1)", "method.write-target"),
        ("", "fix c = Counter { value: 1 }\nc.add(1)", "method.call"),
        ("", "var c = Counter { value: 1 }\nc#get()", "method.call"),
        (
            "",
            "fix c = Counter { value: 1 }\nc.unknown()",
            "method.call",
        ),
        ("", "fix n = self", "method.self-keyword"),
        (
            "",
            "arena { fix p: mut? Counter = new Counter { value: 1 }\np#add(1) }",
            "arena.nil-deref",
        ),
        (
            "",
            "var c = Counter { value: 1 }\nc#value = expr { c#add(1)\n2 }",
            "assign.rhs-write",
        ),
        (
            "fn bad(c: Counter) -> void { c#add(1) }",
            "",
            "method.write-target",
        ),
    ] {
        let source = format!(
            "struct Counter {{ value: i32 }}\nfn Counter.get() -> i32 {{ return self.value }}\nfn Counter#add(n: i32) -> void {{ self#value += n }}\n{declaration}\nfn main() -> u8 {{ {body}\nreturn 0 }}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), rule, "{declaration}\n{body}: {error}");
    }
}

#[test]
fn method_receivers_keep_lifetimes_capture_and_range_restrictions() {
    for (declarations, body, rule) in [
        ("fn Node#clear() -> void { self#next = nil }", "", "accept"),
        (
            "fn Node#clear() -> void { self = Node { value: 0, next: nil } }",
            "",
            "accept",
        ),
        (
            "fn Node.bad() -> mut? Node { return self.next }",
            "",
            "accept",
        ),
        (
            "fn Node.read() -> i32 { return invoke(fn []() -> i32 { return self.value }) }",
            "",
            "closure.scope",
        ),
        (
            "fn Node.read() -> i32 { return invoke(fn [var self]() -> i32 { return self.value }) }",
            "",
            "closure.capture-list",
        ),
        (
            "fn Node#bad() -> i32 { return invoke(fn [self]() -> i32 { self#value = 2\nreturn self.value }) }",
            "",
            "closure.capture-value",
        ),
        ("", "fix f = fn Node.count", "method.no-fn-value"),
        (
            "",
            "fix n = Node { value: 1, next: nil }\nfix f = fn n.count",
            "method.no-fn-value",
        ),
        (
            "",
            "var n = Node { value: 1, next: nil }\nfor i in 0..<n.count() {}\nn#bump()",
            "for.bound-reference",
        ),
        (
            "",
            "var n = Node { value: 1, next: nil }\nfor i in 0..<n#bump() {}",
            "for.bound-reference",
        ),
        (
            "",
            "arena { fix outer = new Node { value: 1, next: nil }\narena { outer#append() } }",
            "arena.store",
        ),
        ("fn Node .bad() -> void {}", "", "method.decl"),
    ] {
        let source = format!(
            "struct Node {{ value: i32, next: mut? Node }}\nfnshape Read() -> i32\nfn invoke(f: fn Read) -> i32 {{ return f() }}\nfn Node.count() -> i32 {{ return self.value }}\nfn Node#bump() -> i32 {{ self#value += 1\nreturn self.value }}\nfn Node#append() -> void {{ self#next = new Node {{ value: 2, next: nil }} }}\n{declarations}\nfn main() -> u8 {{ {body}\nreturn 0 }}"
        );
        if rule == "accept" {
            suz::compile(source.as_bytes()).unwrap();
        } else {
            let error = suz::compile(source.as_bytes()).unwrap_err();
            assert_eq!(error.rule(), rule, "{declarations}\n{body}: {error}");
        }
    }
}

#[test]
fn migrated_method_write_target_error_derivatives() {
    let error = suz::compile(
        r##"struct Vec2 { x: f32, y: f32 }
fn Vec2#add(other: Vec2) -> void { self#x += other.x
    self#y += other.y }
fn update(p: Vec2) -> void { p#add(p) }
fn main() -> u8 {

    return 0
}
"##
        .as_bytes(),
    )
    .unwrap_err();
    assert_eq!(
        error.kind,
        suz::ErrorKind::InvalidSource,
        "method-015: {error}"
    );
    assert_eq!(error.rule(), "method.write-target", "method-015: {error}");
    assert_eq!((error.line, error.column), (4, 30), "method-015: {error}");
}

#[test]
fn range_methods_follow_receiver_lookup_operator_and_contract_rules() {
    let prelude = "range Col: i8 = 0..<24\nfn Col.next() -> Col { return ifexpr self < 23 { self + 1 } else { 0 } }\nfn Col#advance() -> void { if self < 23 { self = self + 1 } else { self = 0 } }\n";
    for (declaration, body, rule) in [
        (
            "fn bad(c: Col) -> void { c#advance() }",
            "",
            "method.write-target",
        ),
        (
            "fn bad(c: ref Col) -> void { c#advance() }",
            "",
            "method.write-target",
        ),
        ("", "(3 as Col)#advance()", "method.write-target"),
        ("", "var c: Col = 1\nc.advance()\nc = 2", "method.call"),
        ("", "fix c: Col = 1\nfix n = c#next()", "method.call"),
        ("", "fix c: i8 = 1\nfix n = c.next()", "method.call"),
        ("fn Col.-() -> Col { return self }", "", "operator.method"),
        (
            "fn Col.<(other: Col) -> bool { return true }",
            "",
            "operator.method",
        ),
        (
            "fn Col.==(other: Col) -> bool { return true }",
            "",
            "operator.no-equality",
        ),
        ("fn Col.next() -> Col { return self }", "", "method.name"),
        (
            "@expects(self < 23)\nfn Col.safe() -> Col { return self + 1 }\n@needs T: .safe() -> T\nfn g[T](x: T) -> T { return x.safe() }",
            "fix c: Col = 4\nfix n = g(c)",
            "contract.needs",
        ),
        (
            "",
            "arena { fix a = new .[0 as i32; 10]\nvar c: Col = 5\nif c < 10 { c#advance()\nfix x = a.[c] } }",
            "array.access-handler",
        ),
        (
            "",
            "arena { fix s: #[Col] = new #[1 as Col, 2]\ns#[0] = expr { s.[0]#advance()\n3 } }",
            "assign.rhs-write",
        ),
        (
            "fn bad(s: .[Col]) -> void { s.[0]#advance() }",
            "",
            "method.write-target",
        ),
        // SoA配列の要素とそのフィールドは受け手にしない。
        (
            "struct Cell { hits: i32, col: Col }\nfn Cell#hit() -> void { self#hits += 1 }",
            "arena { fix cells: soa #[Cell] = new soa #[Cell { hits: 0, col: 1 }; 2]\ncells.[1]#hit() }",
            "method.write-target",
        ),
        (
            "struct Cell { hits: i32, col: Col }",
            "arena { fix cells: soa #[Cell] = new soa #[Cell { hits: 0, col: 1 }; 2]\ncells.[1].col#advance() }",
            "method.write-target",
        ),
        // 配列の要素をたどる途中の#は、フィールドの場合と同じく拒否する。
        (
            "",
            "arena { fix s: #[Col] = new #[1 as Col, 2]\ns#[0]#advance() }",
            "method.call",
        ),
    ] {
        let source = format!("{prelude}{declaration}\nfn main() -> u8 {{ {body}\nreturn 0 }}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), rule, "{declaration}\n{body}: {error}");
    }
    // 値域制限型のメソッドも@needsのメソッド要求を満たし、契約は受け手の範囲で証明できる。
    for (declaration, body) in [
        (
            "@needs T: .next() -> T\nfn g[T](x: T) -> T { return x.next() }",
            "fix c: Col = 4\nfix n: Col = g(c)",
        ),
        (
            "@expects(self < 23)\n@ensures(return > self)\nfn Col.safe() -> Col { return self + 1 }",
            "fix c: Col = 4\nfix n = c.safe()",
        ),
        (
            "fn Col#wrap() -> void { self = self + 1 or 0 }",
            "var c: Col = 23\nc#wrap()",
        ),
        // mutポインタの要素では、受け手は参照先である。読み取り専用の配列でもよい。
        (
            "struct Cell { v: i32 }\nfn Cell#inc() -> void { self#v += 1 }\nfn bump(ro: .[mut Cell]) -> void { if len ro > 0 { ro.[0]#inc() } }",
            "arena { fix a = new Cell { v: 1 }\nfix ps: #[mut Cell] = new #[a]\nps.[0]#inc()\nbump(ps) }",
        ),
    ] {
        let source = format!("{prelude}{declaration}\nfn main() -> u8 {{ {body}\nreturn 0 }}");
        suz::compile(source.as_bytes()).unwrap_or_else(|e| panic!("{declaration}\n{body}: {e}"));
    }
}

#[test]
fn readonly_array_element_receivers_point_at_the_array_binding() {
    let source = b"range Col: i8 = 0..<24\nfn Col#advance() -> void { self = 0 }\nfn main() -> u8 {\n    arena {\n        fix slots: .[Col] = new .[1 as Col, 2]\n        slots.[0]#advance()\n    }\n    return 0\n}";
    let error = suz::compile(source).unwrap_err();
    assert_eq!(error.rule(), "method.write-target", "{error}");
    let note = error.related[0].to_string();
    assert!(
        note.contains("the array is declared here as fix with type .[Col]"),
        "{note}"
    );
    assert_eq!((error.related[0].line, error.related[0].column), (5, 13));
}
