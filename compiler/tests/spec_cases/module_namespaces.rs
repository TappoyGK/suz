//! コンパイラに同梱する `suz:`・`std:` のモジュールの解決。
//! 主な対象規則: `[module.namespaces]`、`[module.impl-fn]`、`[module.use-unique]`、
//! `[module.use-cycle]`、`[module.qualified]`、`[module.diagnostics]`。
//!
//! このコンパイラが持つモジュールはまだないので、同梱のモジュールの表をテストから渡す。

use crate::test_util::{TemporaryDirectory, build_and_run_c};
use std::{fs, path::Path};
use suz::modules::{
    Module, ModuleFiles,
    bundled::{Bundled, Source},
};

const SUZ_DEMO_SIF: &str = "fix SCALE: i32 = 3

error DemoError {
    Negative,
}

@expects(x >= 0)
fn triple(x: i32) -> i32
fn next(x: int) -> int
@ensures(0 <= return <= 30)
fn clamp(x: i32) -> i32
";

const STD_DEMO_SIF: &str = "use suz:demo as core

fix LIMIT: i32 = core.SCALE + 4

struct Pair {
    a: i32,
    b: i32,
}

fn sum(p: Pair) -> i32
fn scaled(x: i32) -> i32
";

const STD_DEMO_SUZ: &str = "use suz:demo

fn add(a: i32, b: i32) -> i32 {
    return a + b
}

impl fn sum(p: Pair) -> i32 {
    return add(p.a, p.b)
}

impl fn scaled(x: i32) -> i32 {
    log info \"scaling ${x}\"
    if x < 0 { return 0 }
    return demo.triple(x) * demo.SCALE
}
";

const BUNDLE: &[Bundled] = &[
    Bundled {
        path: "suz:demo",
        sif: Source::File(SUZ_DEMO_SIF),
        suz: Source::Absent,
        implementations: &[
            ("triple", "    return suz_local_0 * 3;"),
            ("next", "    return suz_local_0 + 1;"),
            (
                "clamp",
                "    return suz_local_0 < 0 ? 0 : suz_local_0 > 30 ? 30 : suz_local_0;",
            ),
        ],
    },
    Bundled {
        path: "std:demo",
        sif: Source::File(STD_DEMO_SIF),
        suz: Source::File(STD_DEMO_SUZ),
        implementations: &[],
    },
    Bundled {
        path: "std:text/fmt",
        sif: Source::File("fn width() -> i32\n"),
        suz: Source::File("impl fn width() -> i32 {\n    return 80\n}\n"),
        implementations: &[],
    },
    Bundled {
        path: "std:loop_a",
        sif: Source::File("use std:loop_b\n"),
        suz: Source::Absent,
        implementations: &[],
    },
    Bundled {
        path: "std:loop_b",
        sif: Source::File("use std:loop_a\n"),
        suz: Source::Absent,
        implementations: &[],
    },
    Bundled {
        path: "std:bad",
        sif: Source::File("fn broken() -> i32\n"),
        suz: Source::File("impl fn broken() -> i32 {\n    return true\n}\n"),
        implementations: &[],
    },
    Bundled {
        path: "std:unimplemented",
        sif: Source::File("fn absent() -> i32\n"),
        suz: Source::Absent,
        implementations: &[],
    },
    Bundled {
        path: "suz:incomplete",
        sif: Source::File("fn absent(x: i32) -> i32\n"),
        suz: Source::Absent,
        implementations: &[],
    },
    Bundled {
        path: "std:embedding",
        sif: Source::File("fn content() -> text\n"),
        suz: Source::File("impl fn content() -> text {\n    return embed_text \"a.txt\"\n}\n"),
        implementations: &[],
    },
    // 分割フォルダの構成で持つモジュール。構成ファイルは、名前の順でない並びで置く。
    Bundled {
        path: "std:split",
        sif: Source::Folder(&[
            ("types.sif", "struct Point {\n    x: i32,\n    y: i32,\n}\n"),
            (
                "api.sif",
                "use suz:demo as core\n\nfix ORIGIN: i32 = core.SCALE\n\nfn norm(p: Point) -> i32\n",
            ),
        ]),
        suz: Source::Folder(&[
            (
                "norm.suz",
                "use suz:demo\n\nimpl fn norm(p: Point) -> i32 {\n    log info \"norm ${p.x}\"\n    return demo.next(p.x) + helper(p.y)\n}\n",
            ),
            (
                "helper.suz",
                "fn helper(y: i32) -> i32 {\n    return y + 1\n}\n",
            ),
        ]),
        implementations: &[],
    },
    // `use` は、書いた構成ファイルの中だけで有効とする。
    Bundled {
        path: "std:split_use",
        sif: Source::File("fn scale() -> i32\n"),
        suz: Source::Folder(&[
            (
                "a.suz",
                "use suz:demo\n\nfn first() -> i32 {\n    return demo.SCALE\n}\n",
            ),
            (
                "b.suz",
                "impl fn scale() -> i32 {\n    return demo.SCALE + first()\n}\n",
            ),
        ]),
        implementations: &[],
    },
    // 2つの構成ファイルに違反がある。
    Bundled {
        path: "std:split_bad",
        sif: Source::Absent,
        suz: Source::Folder(&[
            ("z.suz", "fn later() -> i32 {\n    return true\n}\n"),
            ("a.suz", "fn earlier() -> i32 {\n    return false\n}\n"),
        ]),
        implementations: &[],
    },
    // `sealed struct` を持つモジュールと、そのフィールドを読もうとするモジュール。
    Bundled {
        path: "std:vault",
        sif: Source::File(
            "sealed struct Key {\n    id: i32,\n}\n\nfn key(id: i32) -> Key\nfn Key.number() -> i32\n",
        ),
        suz: Source::File(
            "impl fn key(id: i32) -> Key {\n    return Key { id: id }\n}\n\nimpl fn Key.number() -> i32 {\n    return self.id\n}\n",
        ),
        implementations: &[],
    },
    Bundled {
        path: "std:peek",
        sif: Source::File("use std:vault\n\nfn peek(k: vault.Key) -> i32\n"),
        suz: Source::File(
            "use std:vault\n\nimpl fn peek(k: vault.Key) -> i32 {\n    return k.id\n}\n",
        ),
        implementations: &[],
    },
];

fn write(directory: &Path, name: &str, text: &str) {
    let path = directory.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// 診断の見出しを、コマンドと同じファイル名で作る。
fn heading(error: &suz::Diagnostic, files: &ModuleFiles<'_>) -> String {
    let names = suz::modules::sources(files, "main.suz");
    let sources: Vec<_> = names
        .iter()
        .map(|(name, bytes)| suz::diagnostics::SourceFile::new(name, bytes))
        .collect();
    let renderer = suz::diagnostics::Renderer {
        sources: &sources,
        color: false,
    };
    renderer
        .diagnostic(error)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// `directory` の `main.suz` を、同梱のモジュールの表 `BUNDLE` で検査する。成功なら空。
fn check(directory: &Path, entry: &str) -> String {
    match check_kind(directory, entry) {
        Ok(()) => String::new(),
        Err((_, heading)) => heading,
    }
}

fn check_kind(directory: &Path, entry: &str) -> Result<(), (suz::ErrorKind, String)> {
    let others = suz::modules::load_from(&[entry.as_bytes()], Some("main"), directory, BUNDLE);
    let main = Module::single(Some("main"), None, entry.as_bytes());
    let files = ModuleFiles {
        name: Some("main"),
        entry: &main,
        others: &others,
    };
    suz::check_module_in(files, &Default::default(), Some(directory))
        .map(|_| ())
        .map_err(|error| (error.kind, heading(&error, &files)))
}

/// 検査してCを生成し、ビルドして実行する。
fn run(directory: &Path, entry: &str) -> std::process::Output {
    let others = suz::modules::load_from(&[entry.as_bytes()], Some("main"), directory, BUNDLE);
    let main = Module::single(Some("main"), None, entry.as_bytes());
    let files = ModuleFiles {
        name: Some("main"),
        entry: &main,
        others: &others,
    };
    let compiled = suz::compile_module_in(files, "main.suz", &Default::default(), Some(directory))
        .unwrap_or_else(|error| panic!("{}", heading(&error, &files)));
    let c_file = directory.join("main.c");
    fs::write(&c_file, compiled.c).unwrap();
    build_and_run_c(&c_file, &directory.join("main"))
}

#[test]
fn bundled_modules_resolve_from_the_compiler() {
    let directory = TemporaryDirectory::new();
    let entry = "use std:demo
use suz:demo as core
use std:text/fmt

fn main() -> u8 {
    fix p = demo.Pair { a: 1, b: 2 }
    fix small: u8 = 4
    fix wide: i64 = 40
    fix total = demo.sum(p) + demo.scaled(2) + core.triple(1) + demo.LIMIT
    // `.sif` の `@ensures` から、`or` のない `as u8` を証明できる。
    fix clamped: u8 = core.clamp(100) as u8
    return (total + (core.next(small) as i32) + (core.next(wide) as i32 or 0) + fmt.width() + (clamped as i32)) as u8 or 0
}
";
    assert_eq!(check(&directory.0, entry), "");
    let output = run(&directory.0, entry);
    // 3 + 18 + 3 + 7 + 5 + 41 + 80 + 30
    assert_eq!(output.status.code(), Some(187), "{output:?}");
    // 実行時の位置は、接頭辞を含む論理パスに拡張子を付けた名前（[module.diagnostics]）。
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("info std:demo.suz:12: scaling 2"),
        "{stderr}"
    );
}

#[test]
fn namespaces_do_not_fall_back_to_project_files() {
    let directory = TemporaryDirectory::new();
    // プロジェクトの `std/demo` と同梱の `std:demo` は、別のモジュール。
    write(&directory.0, "std/demo.sif", "fix ORIGIN: i32 = 9\n");
    write(&directory.0, "std/missing.sif", "fix ORIGIN: i32 = 9\n");
    write(&directory.0, "suz/missing.sif", "fix ORIGIN: i32 = 9\n");
    let main = |uses: &str, value: &str| {
        format!("{uses}\n\nfn main() -> u8 {{\n    return {value} as u8 or 0\n}}\n")
    };
    for (uses, value, expected) in [
        (
            "use std/demo\nuse std:demo as bundled",
            "demo.ORIGIN + bundled.LIMIT",
            "",
        ),
        (
            "use std/demo\nuse std:demo as bundled",
            "bundled.ORIGIN",
            "main.suz:5:20: module 'std:demo' has no public declaration 'ORIGIN' [module.qualified]",
        ),
        (
            "use std/demo\nuse std:demo as bundled",
            "demo.LIMIT",
            "main.suz:5:17: module 'std/demo' has no public declaration 'LIMIT' [module.qualified]",
        ),
        (
            "use std:missing",
            "0",
            "main.suz:1:5: module 'std:missing' is not bundled with this compiler [module.namespaces]",
        ),
        (
            "use suz:missing",
            "0",
            "main.suz:1:5: module 'suz:missing' is not bundled with this compiler [module.namespaces]",
        ),
        // 同梱のモジュールのパスの途中までは、モジュールではない。
        (
            "use std:text as partial",
            "0",
            "main.suz:1:5: module 'std:text' is not bundled with this compiler [module.namespaces]",
        ),
        // 探索先が違えば、同じパスでも同じモジュールではない。
        (
            "use std:demo\nuse suz:demo as core",
            "demo.LIMIT + core.SCALE",
            "",
        ),
    ] {
        assert_eq!(
            check(&directory.0, &main(uses, value)),
            expected,
            "{uses}: {value}"
        );
    }
}

#[test]
fn bundled_modules_follow_the_module_rules() {
    let directory = TemporaryDirectory::new();
    let main = |uses: &str, value: &str| {
        format!("{uses}\n\nfn main() -> u8 {{\n    return {value} as u8 or 0\n}}\n")
    };
    for (uses, value, expected) in [
        // 非公開の宣言は、同梱のモジュールでも参照できない。
        (
            "use std:demo",
            "demo.add(1, 2)",
            "main.suz:4:17: module 'std:demo' has no public declaration 'add' [module.qualified]",
        ),
        // `.sif` の `use` は、利用する側に引き継がない。
        (
            "use std:demo",
            "core.SCALE",
            "main.suz:4:12: binding 'core' is not in scope [decl.local-scope]",
        ),
        (
            "use std:demo\nuse std:demo as again",
            "0",
            "main.suz:2:5: module 'std:demo' is already used in this file [module.use-unique]",
        ),
        (
            "use std:demo\nuse suz:demo",
            "0",
            "main.suz:2:9: module name 'demo' is already used by another use in this file; give it an alias with as [module.use-unique]",
        ),
        // 契約は `.sif` の宣言に書き、呼び出しで検査する。
        (
            "use suz:demo",
            "demo.triple(0 - 1)",
            "main.suz:4:12: cannot statically prove @expects condition: x >= 0 [contract.expects]",
        ),
        (
            "use std:loop_a",
            "0",
            "std:loop_a.sif:1:5: use cycle between .sif files: std:loop_a -> std:loop_b -> std:loop_a [module.use-cycle]",
        ),
        // 同梱のファイルの違反は、接頭辞を含む論理パスに拡張子を付けた名前で表示する。
        (
            "use std:bad",
            "bad.broken()",
            "std:bad.suz:2:12: expected i32, found bool [type.expected]",
        ),
        // `std:` のモジュールの宣言には、`impl fn` が要る。名前は、そのファイルから見た書き方。
        (
            "use std:unimplemented",
            "0",
            "std:unimplemented.sif:1:4: fn 'absent' declared in the .sif file requires an impl fn in the module's .suz file [module.impl-fn]",
        ),
    ] {
        assert_eq!(
            check(&directory.0, &main(uses, value)),
            expected,
            "{uses}: {value}"
        );
    }
}

#[test]
fn violations_are_ordered_by_the_logical_path_with_the_prefix() {
    // 論理パスは接頭辞を含めて比べる（`aaa` < `std:bad` < `zzz`）。エントリは最後。
    let entry = |uses: &str| format!("{uses}\n\nfn main() -> u8 {{\n    return true\n}}\n");
    let broken = "fn broken() -> i32 {\n    return true\n}\n";
    for (project, uses, expected) in [
        (
            "zzz.suz",
            "use zzz\nuse std:bad",
            "std:bad.suz:2:12: expected i32, found bool [type.expected]",
        ),
        (
            "aaa.suz",
            "use std:bad\nuse aaa",
            "aaa.suz:2:12: expected i32, found bool [type.expected]",
        ),
    ] {
        let directory = TemporaryDirectory::new();
        write(&directory.0, project, broken);
        assert_eq!(check(&directory.0, &entry(uses)), expected, "{uses}");
    }
}

#[test]
fn diagnostic_names_follow_the_file_of_the_location() {
    // 診断の名前は、診断の位置のファイルから見た書き方にする（[module.qualified]）。同じ
    // モジュールの宣言は修飾なし、ほかのモジュールの宣言は、そのファイルの参照名で修飾する。
    let own = TemporaryDirectory::new();
    write(&own.0, "a.sif", "struct Pt { x: i32 }\nfn f() -> i32\n");
    write(
        &own.0,
        "a.suz",
        "impl fn f() -> i32 {\n    fix p: i32 = Pt { x: 1 }\n    return 0\n}\n",
    );
    let other = TemporaryDirectory::new();
    write(&other.0, "a.sif", "struct Pt { x: i32 }\n");
    write(&other.0, "b.sif", "fn g() -> i32\n");
    write(
        &other.0,
        "b.suz",
        "use a as aa\nimpl fn g() -> i32 {\n    fix p: i32 = aa.Pt { x: 1 }\n    return 0\n}\n",
    );
    for (directory, uses, expected) in [
        (
            &own,
            "use a as q",
            "a.suz:2:18: expected i32, found Pt [type.expected]",
        ),
        (
            &other,
            "use b",
            "b.suz:3:18: expected i32, found aa.Pt [type.expected]",
        ),
        (
            &other,
            "use b\nuse a as q",
            "b.suz:3:18: expected i32, found aa.Pt [type.expected]",
        ),
    ] {
        let entry = format!("{uses}\n\nfn main() -> u8 {{\n    return 0\n}}\n");
        assert_eq!(check(&directory.0, &entry), expected, "{uses}");
    }
    let clean = TemporaryDirectory::new();
    write(
        &clean.0,
        "lib.sif",
        "struct Pt { x: i32 }\nfn helper(x: i32) -> i32\n",
    );
    write(
        &clean.0,
        "lib.suz",
        "impl fn helper(x: i32) -> i32 {\n    return x\n}\n",
    );
    for (uses, body, expected) in [
        (
            "use lib as q",
            "    fix p: i32 = q.Pt { x: 1 }\n",
            "main.suz:4:18: expected i32, found q.Pt [type.expected]",
        ),
        (
            "use lib",
            "    fix p: i32 = lib.Pt { x: 1 }\n",
            "main.suz:4:18: expected i32, found lib.Pt [type.expected]",
        ),
        (
            "use lib as lb",
            "    fix f = lb.helper\n",
            "main.suz:4:13: use fn lb.helper to create a function value [fn.value-mark]",
        ),
    ] {
        let entry = format!("{uses}\n\nfn main() -> u8 {{\n{body}    return 0\n}}\n");
        assert_eq!(check(&clean.0, &entry), expected, "{uses}");
    }
}

#[test]
fn bundle_defects_are_internal_errors() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "a.txt", "project\n");
    for (uses, expected) in [
        (
            "use suz:incomplete",
            "suz:incomplete.sif:1:4: the compiler has no implementation of fn 'absent' declared in module 'suz:incomplete' [module.namespaces]",
        ),
        (
            "use std:embedding",
            "std:embedding.suz:2:23: a module bundled with the compiler cannot embed a file [embed.path]",
        ),
    ] {
        let entry = format!("{uses}\n\nfn main() -> u8 {{\n    return 0\n}}\n");
        assert_eq!(
            check_kind(&directory.0, &entry),
            Err((suz::ErrorKind::Unsupported, expected.to_owned())),
            "{uses}"
        );
    }
}

#[test]
fn bundled_std_modules_can_be_split_folders() {
    let directory = TemporaryDirectory::new();
    let entry = "use std:split

fn main() -> u8 {
    fix p = split.Point { x: 4, y: 6 }
    return (split.norm(p) + split.ORIGIN) as u8 or 0
}
";
    let output = run(&directory.0, entry);
    assert_eq!(output.status.code(), Some(15));
    // 実行時の位置は、構成ファイルのパスで出る。
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "info std:split.suz/norm.suz:4: norm 4\n"
    );
    for (uses, expected) in [
        // `a.suz` の `use` は、`b.suz` では使えない。
        (
            "use std:split_use",
            "std:split_use.suz/b.suz:2:12: binding 'demo' is not in scope [decl.local-scope]",
        ),
        // 構成ファイルは、表に置いた順ではなく、ファイル名の順に並べる。
        (
            "use std:split_bad",
            "std:split_bad.suz/a.suz:2:12: expected i32, found bool [type.expected]",
        ),
    ] {
        let entry = format!("{uses}\n\nfn main() -> u8 {{\n    return 0\n}}\n");
        assert_eq!(check(&directory.0, &entry), expected, "{uses}");
    }
}

#[test]
fn sealed_structs_of_bundled_modules_follow_the_same_rule() {
    // `std:` のモジュールの `sealed struct` は、そのモジュールの関数で作り、メソッドで読む。
    let directory = TemporaryDirectory::new();
    let entry = "use std:vault

fn main() -> u8 {
    fix k = vault.key(7)
    return k.number() as u8 or 0
}
";
    let output = run(&directory.0, entry);
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    for (entry, expected) in [
        // 利用者のプログラムからは、構築もフィールドの参照もできない。
        (
            "use std:vault\n\nfn main() -> u8 {\n    fix k = vault.Key { id: 1 }\n    return 0\n}\n",
            "main.suz:4:13: sealed struct 'vault.Key' can be constructed only in the module that declares it [sealed.hidden]",
        ),
        (
            "use std:vault\n\nfn main() -> u8 {\n    return vault.key(7).id as u8 or 0\n}\n",
            "main.suz:4:25: fields of sealed struct 'vault.Key' can be accessed only in the module that declares it [sealed.hidden]",
        ),
        // `std:` のモジュールも、ほかの `std:` のモジュールの `sealed struct` を特別には扱えない。
        (
            "use std:peek\n\nfn main() -> u8 {\n    return 0\n}\n",
            "std:peek.suz:4:14: fields of sealed struct 'vault.Key' can be accessed only in the module that declares it [sealed.hidden]",
        ),
    ] {
        assert_eq!(check(&directory.0, entry), expected, "{entry}");
    }
}
