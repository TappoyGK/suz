//! 等式追跡・配列長・疎密の関係・入れ子合流を比較する共通の測定入力。
pub fn source(kind: &str, count: usize) -> String {
    if matches!(kind, "exclusions_branches" | "exclusions_joins") {
        let mut source = String::from("fn f(a: i64, b: i64, c: bool) -> i64 {\nvar s: i64 = 0\n");
        let guards = if kind == "exclusions_branches" {
            1
        } else {
            count
        };
        for i in 0..guards {
            source.push_str(&format!("if a == {i} {{ return 0 }}\n"));
        }
        for i in 0..count {
            if kind == "exclusions_branches" {
                source.push_str(&format!(
                    "fix x{i} = a +% {i}\nif x{i} < b {{ return 0 }}\n"
                ));
            } else {
                source.push_str(&format!("if c {{ s = {i} }} else {{ s = a }}\n"));
            }
            source.push_str("s +%= 100 / a\n");
        }
        source.push_str("return s\n}\nfn main() -> u8 { return 0 }\n");
        return source;
    }
    if matches!(kind, "exclusions" | "exclusions_required") {
        let mut source = String::from(
            "@expects(a >= 0 && a < 1000000)\nfn f(a: i64) -> i64 {\nfix t = new .[0 as i64; 1000000]\nvar s: i64 = 0\n",
        );
        for i in 0..count {
            source.push_str(&format!("if a == {i} {{ return 0 }}\n"));
            let index = if kind == "exclusions_required" {
                format!("a - {}", i + 1)
            } else {
                "a".into()
            };
            source.push_str(&format!("s +%= t.[{index}]\n"));
        }
        source.push_str("return s\n}\nfn main() -> u8 { return 0 }\n");
        return source;
    }
    if kind == "dense" {
        let parameters = (0..count)
            .map(|i| format!("x{i}: i32"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut guards = String::new();
        for i in 0..count {
            for j in (i + 1)..count {
                guards.push_str(&format!("if x{i} > x{j} {{ return 0 }}\n"));
            }
        }
        return format!(
            "fn f({parameters}) -> i32 {{ {guards}return x0 }}\nfn main() -> u8 {{ return 0 }}\n"
        );
    }
    if kind == "nested_join" {
        let mut value = String::from("a");
        for _ in 0..count {
            value = format!("ifexpr c {{ {value} }} else {{ a }}");
        }
        return format!(
            "fn f(a: i32, c: bool) -> i32 {{ return {value} }}\nfn main() -> u8 {{ return 0 }}\n"
        );
    }
    let mut source = match kind {
        "len" | "len_if" => String::from("fn f(t: .[i32]) -> i32 {\nvar s: i32 = 0\n"),
        "closure" => String::from(
            "fnshape Get() -> i64\nfn run(g: fn Get) -> i64 { return g() }\nfn f(a: i64) -> i64 {\nvar s: i64 = 0\n",
        ),
        "nested_if" | "match_different" | "store_if" => {
            String::from("fn f(a: i64, c: bool) -> i64 {\nvar s: i64 = 0\n")
        }
        "match" => String::from("fn f(a: i64, c: u8) -> i64 {\nvar s: i64 = 0\n"),
        _ => String::from("fn f(a: i64, c: bool) -> i64 {\nvar s: i64 = a\n"),
    };
    if kind == "len" {
        source.push_str("if len t > 0 {\n");
    }
    for i in 0..count {
        let statement = match kind {
            "same" => format!("fix x{i} = a\n"),
            "chain" if i == 0 => String::from("fix x0 = a\n"),
            "chain" => format!("fix x{i} = x{}\n", i - 1),
            "len" => format!("fix n{i} = len t\ns +%= t.[n{i} - 1]\n"),
            "len_if" => format!("fix n{i} = len t\nif n{i} > 0 {{ s +%= t.[n{i} - 1] }}\n"),
            "assign_if" => format!("fix x{i} = s\nif c {{ s = x{i} }}\n"),
            "store_if" => format!("fix x{i} = a\nif c {{ s = x{i} }}\n"),
            "match" => format!(
                "fix x{i} = a\nmatch c {{\n0 => {{ s = x{i} }}\n1 => {{ s = x{i} }}\n_ => {{ s = x{i} }}\n}}\n"
            ),
            "match_different" => format!(
                "fix x{i} = a\nmatch a {{\n0 => {{ s = x{i} }}\n1 => {{ s = a }}\n_ => {{}}\n}}\n"
            ),
            "nested_if" => {
                format!("fix x{i} = a\nif c {{ if a > {i} {{ s = x{i} }} else {{ s = a }} }}\n")
            }
            "closure" => format!("fix x{i} = a\ns +%= run(fn [x{i}]() -> i64 {{ return x{i} }})\n"),
            _ => unreachable!(),
        };
        source.push_str(&statement);
    }
    if kind == "len" {
        source.push_str("}\n");
    }
    if kind == "chain" || kind == "same" {
        source.push_str(&format!("s = x{}\n", count - 1));
    }
    source.push_str("return s\n}\nfn main() -> u8 { return 0 }\n");
    source
}
