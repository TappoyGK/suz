//! モジュールの `.sif` と `.suz`、`impl fn`、`use` の解決。
//! 主な対象規則: `[module.files]`、`[module.entry]`、`[module.sif-items]`、`[module.impl-fn]`、
//! `[module.use-syntax]`、`[module.use-unique]`、`[module.use-cycle]`、`[module.qualified]`、
//! `[module.diagnostics]`。

use crate::test_util::TemporaryDirectory;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn suz(directory: &Path, arguments: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_suz"));
    command.current_dir(directory).args(arguments);
    for name in ["CFLAGS", "CPPFLAGS", "LDFLAGS", "SUZ_CFLAGS"] {
        command.env_remove(name);
    }
    command.output().unwrap()
}

fn write(directory: &Path, name: &str, text: &str) {
    let path = directory.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// `suz check` の最初の行（診断の見出し）。成功なら空。
fn check(directory: &Path, entry: &str) -> String {
    let output = suz(directory, &["check", entry]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        output.status.success(),
        stderr.is_empty(),
        "status {:?}: {stderr}",
        output.status
    );
    stderr.lines().next().unwrap_or_default().to_owned()
}

const SIF: &str = "fix LIMIT: i32 = 8

struct Voice {
    pitch: i32,
}

@expects(lo <= hi)
fn clamp(x: i32, lo: i32, hi: i32) -> i32
fn Voice.half() -> i32
";

const SUZ: &str = "fn twice(x: i32) -> i32 {
    return x * 2
}

impl fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if x < lo { return lo }
    if x > hi { return hi }
    return x
}

impl fn Voice.half() -> i32 {
    return self.pitch / 2
}

fn main() -> u8 {
    fix v = Voice { pitch: 6 }
    return clamp(twice(v.half()), 0, LIMIT) as u8 or 1
}
";

#[test]
fn entry_sif_declarations_are_implemented_by_impl_fn() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "main.sif", SIF);
    write(&directory.0, "main.suz", SUZ);
    assert_eq!(check(&directory.0, "main.suz"), "");
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(6), "{output:?}");
}

#[test]
fn sif_contracts_apply_to_the_implementation() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "main.sif", SIF);
    write(
        &directory.0,
        "main.suz",
        &SUZ.replace(
            "clamp(twice(v.half()), 0, LIMIT)",
            "clamp(twice(v.half()), LIMIT, 0)",
        ),
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "main.suz:17:12: cannot statically prove @expects condition: lo <= hi [contract.expects]"
    );
}

#[test]
fn diagnostics_name_the_file_and_its_line() {
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "main.sif",
        &SIF.replace("pitch: i32,", "pitch: bogus,"),
    );
    write(&directory.0, "main.suz", SUZ);
    assert_eq!(
        check(&directory.0, "main.suz"),
        "main.sif:4:12: unknown type 'bogus' [type.name]"
    );
    let output = suz(&directory.0, &["check", "main.suz"]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("4 |     pitch: bogus,"), "{stderr}");
}

#[test]
fn impl_fn_must_match_its_declaration() {
    let cases = [
        (
            SIF.to_owned(),
            SUZ.replace(
                "impl fn clamp(x: i32, lo: i32, hi: i32)",
                "impl fn clamp(x: i32, lo: i32, top: i32)",
            )
            .replace("x > hi { return hi }", "x > top { return top }"),
            "main.suz:5:9: impl fn 'clamp' does not match its declaration in the .sif file [module.impl-fn]",
        ),
        (
            SIF.to_owned(),
            SUZ.replace(
                "impl fn clamp(x: i32, lo: i32, hi: i32) -> i32",
                "impl fn clamp(x: i32, lo: i32, hi: i32) -> i64",
            )
            .replace(
                "return clamp(twice(v.half()), 0, LIMIT) as u8 or 1",
                "return 0",
            ),
            "main.suz:5:9: impl fn 'clamp' does not match its declaration in the .sif file [module.impl-fn]",
        ),
        (
            SIF.to_owned(),
            SUZ.replace("fn twice", "impl fn twice"),
            "main.suz:1:1: impl fn 'twice' has no matching declaration in the module's .sif file [module.impl-fn]",
        ),
        (
            SIF.to_owned(),
            SUZ.replace("impl fn clamp", "fn clamp"),
            "main.suz:5:4: duplicate declaration 'clamp' [decl.duplicate]",
        ),
        (
            SIF.to_owned(),
            SUZ.replace("impl fn clamp", "@expects(lo <= hi)\nimpl fn clamp"),
            "main.suz:5:1: write @needs, @expects and @ensures of a public fn only in the .sif file [module.impl-fn]",
        ),
        (
            SIF.to_owned(),
            SUZ.replace("impl fn Voice.half", "impl Voice.half"),
            "main.suz:11:1: impl must be followed by fn [module.impl-fn]",
        ),
        (
            SIF.to_owned() + "fn extra() -> i32\n",
            SUZ.to_owned(),
            "main.sif:10:4: fn 'extra' declared in the .sif file requires an impl fn in the module's .suz file [module.impl-fn]",
        ),
    ];
    for (sif, suz, expected) in cases {
        let directory = TemporaryDirectory::new();
        write(&directory.0, "main.sif", &sif);
        write(&directory.0, "main.suz", &suz);
        assert_eq!(check(&directory.0, "main.suz"), expected, "{suz}");
    }
}

#[test]
fn sif_accepts_only_public_declarations() {
    let cases = [
        (
            "var COUNT: i32 = 1\n",
            "main.sif:10:1: var declarations are not allowed in a .sif file [module.sif-items]",
        ),
        (
            "extern \"stdio.h\" {\n    fn puts(s: *const u8) -> _int\n}\n",
            "main.sif:10:1: extern declarations are not allowed in a .sif file [module.sif-items]",
        ),
        (
            "impl fn other() -> i32 {\n    return 1\n}\n",
            "main.sif:10:1: impl declarations are not allowed in a .sif file [module.sif-items]",
        ),
        (
            "fn body() -> i32 {\n    return 1\n}\n",
            "main.sif:10:18: functions in a .sif file are declarations without a body [module.sif-items]",
        ),
        (
            "fn main() -> u8\n",
            "main.sif:10:4: fn main cannot be declared in a .sif file [module.entry]",
        ),
    ];
    for (extra, expected) in cases {
        let directory = TemporaryDirectory::new();
        write(&directory.0, "main.sif", &(SIF.to_owned() + extra));
        write(&directory.0, "main.suz", SUZ);
        assert_eq!(check(&directory.0, "main.suz"), expected, "{extra}");
    }
}

#[test]
fn uses_resolve_modules_from_the_build_directory() {
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "audio/synth.sif",
        "struct Voice {\n    pitch: i32,\n}\n",
    );
    write(
        &directory.0,
        "util/log.suz",
        "fn helper() -> i32 {\n    return 1\n}\n",
    );
    let main = |uses: &str| format!("{uses}\nfn main() -> u8 {{\n    return 0\n}}\n");
    let cases = [
        ("use audio/synth", ""),
        ("use util/log as logging", ""),
        ("use audio/synth\nuse util/log as logging", ""),
        (
            "use audio/missing",
            "main.suz:1:5: module 'audio/missing' not found: expected audio/missing.sif or audio/missing.suz [module.files]",
        ),
        (
            "use util/log",
            "main.suz:1:10: module name 'log' is a keyword or a built-in type name; give it an alias with as [module.name]",
        ),
        (
            "use audio/Synth",
            "main.suz:1:11: invalid module path part 'Synth': path parts must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores [module.name]",
        ),
        (
            "use audio/synth as fn",
            "main.suz:1:20: a use alias must be an identifier, not a keyword or a built-in type name [module.use-syntax]",
        ),
        (
            "use suz:math",
            "main.suz:1:5: module 'suz:math' is not bundled with this compiler [module.namespaces]",
        ),
        (
            "use lib:math",
            "main.suz:1:5: unknown module namespace 'lib'; use suz: or std: [module.namespaces]",
        ),
        (
            "use main",
            "main.suz:1:5: a file cannot use its own module [module.use-unique]",
        ),
        (
            "use audio/synth\nuse audio/synth as again",
            "main.suz:2:5: module 'audio/synth' is already used in this file [module.use-unique]",
        ),
        (
            "use audio/synth\nuse util/log as synth",
            "main.suz:2:17: module name 'synth' is already used by another use in this file; give it an alias with as [module.use-unique]",
        ),
        (
            "use util/log as main",
            "main.suz:1:17: module name 'main' conflicts with a declaration of the same name; give it an alias with as [module.use-unique]",
        ),
        (
            "fn helper() -> i32 {\n    return 1\n}\nuse audio/synth",
            "main.suz:4:1: use must precede all declarations in a file [module.use-syntax]",
        ),
    ];
    for (uses, expected) in cases {
        write(&directory.0, "main.suz", &main(uses));
        assert_eq!(check(&directory.0, "main.suz"), expected, "{uses}");
    }
}

/// ほかのモジュールの公開宣言を、修飾名で使うモジュール（[module.qualified]）。
fn write_library(directory: &Path) {
    write(
        directory,
        "audio/synth.sif",
        "fix MAX_VOICES: i32 = 4
fnshape Op(i32) -> i32
enum Wave { Sine, Square }
struct Voice { pitch: i32, wave: Wave }
struct Box[T] { v: T }
fn count(v: Voice) -> i32
fn Voice.doubled() -> i32
fn first[T](b: Box[T]) -> T
fn apply(f: fn Op, x: i32) -> i32
fn inc(x: i32) -> i32
",
    );
    write(
        directory,
        "audio/synth.suz",
        "fn secret(x: i32) -> i32 { return x + 1 }
impl fn count(v: Voice) -> i32 {
    if v.wave == Wave.Square { return v.pitch * 10 }
    return v.pitch
}
impl fn Voice.doubled() -> i32 { return self.pitch * 2 }
impl fn first[T](b: Box[T]) -> T { return b.v }
impl fn apply(f: fn Op, x: i32) -> i32 { return f(x) }
impl fn inc(x: i32) -> i32 { return secret(x) + MAX_VOICES }
",
    );
}

#[test]
fn qualified_names_reach_public_declarations() {
    let directory = TemporaryDirectory::new();
    write_library(&directory.0);
    write(
        &directory.0,
        "main.suz",
        "use audio/synth as fx
fn main() -> u8 {
    fix v = fx.Voice { pitch: 3, wave: fx.Wave.Square }
    fix b = fx.Box[i32] { v: fx.MAX_VOICES }
    fix f: static fn fx.Op = fn fx.inc
    fix s: symbol = \"Voice { pitch: 1, wave: Wave.Sine }\"
    fix parsed = s as fx.Voice or return 1
    log info \"${parsed}\"
    // 型引数がほかのモジュールの型でも、表示と変換の型名にモジュールの修飾を含めない。
    fix nested = fx.Box[fx.Box[fx.Voice]] { v: fx.Box[fx.Voice] { v: parsed } }
    log info \"${nested}\"
    fix t: symbol = \"Box[Box[Voice]] { v: Box[Voice] { v: Voice { pitch: 2, wave: Wave.Square } } }\"
    fix again = t as fx.Box[fx.Box[fx.Voice]] or return 2
    return (fx.count(v) + v.doubled() + fx.apply(f, fx.first(b)) + parsed.pitch + again.v.v.pitch) as u8 or 0
}
",
    );
    let output = suz(&directory.0, &["run", "main.suz"]);
    // 30 + 6 + (4 + 1 + 4) + 1 + 2
    assert_eq!(output.status.code(), Some(48), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("main.suz:8: Voice { pitch: 1, wave: Wave.Sine }"),
        "{stderr}"
    );
    assert!(
        stderr.contains(
            "main.suz:11: Box[Box[Voice]] { v: Box[Voice] { v: Voice { pitch: 1, wave: Wave.Sine } } }"
        ),
        "{stderr}"
    );
}

#[test]
fn module_names_are_private_and_scoped() {
    let directory = TemporaryDirectory::new();
    write_library(&directory.0);
    let entry = |body: &str| format!("use audio/synth\nfn helper() -> i32 {{ return 1 }}\n{body}");
    let cases = [
        (
            "fn main() -> u8 {\n    return synth.secret(1) as u8 or 0\n}\n",
            "main.suz:4:18: module 'audio/synth' has no public declaration 'secret' [module.qualified]",
        ),
        (
            "fn main() -> u8 {\n    return count(synth.Voice { pitch: 1, wave: synth.Wave.Sine }) as u8 or 0\n}\n",
            "main.suz:4:12: unknown function [fn.call]",
        ),
    ];
    for (body, expected) in cases {
        write(&directory.0, "main.suz", &entry(body));
        assert_eq!(check(&directory.0, "main.suz"), expected, "{body}");
    }
    // ほかのモジュールからは、エントリの宣言を参照できない。
    write(
        &directory.0,
        "audio/synth.suz",
        &fs::read_to_string(directory.0.join("audio/synth.suz"))
            .unwrap()
            .replace(
                "return secret(x) + MAX_VOICES",
                "return helper() + MAX_VOICES",
            ),
    );
    write(
        &directory.0,
        "main.suz",
        &entry("fn main() -> u8 {\n    return synth.inc(1) as u8 or 0\n}\n"),
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "audio/synth.suz:9:37: unknown function [fn.call]"
    );
    // `fn main` はエントリのモジュールにだけ書ける。
    write(&directory.0, "util.suz", "fn main() -> u8 { return 0 }\n");
    write(
        &directory.0,
        "main.suz",
        "use util\nfn main() -> u8 { return 0 }\n",
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "util.suz:1:4: fn main can only be declared in the entry module [module.entry]"
    );
}

#[test]
fn runtime_locations_name_the_module_file() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "lib/guard.sif", "fn check(n: i32) -> i32\n");
    write(
        &directory.0,
        "lib/guard.suz",
        "impl fn check(n: i32) -> i32 {\n    log info \"checking ${n}\"\n    if n > 3 { panic \"too big\" }\n    return n\n}\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use lib/guard\nfn main() -> u8 {\n    fix a = guard.check(2)\n    return guard.check(5) as u8 or 0\n}\n",
    );
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(101), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("info lib/guard.suz:2: checking 2"),
        "{stderr}"
    );
    assert!(
        stderr.contains("panic lib/guard.suz:3:16: too big"),
        "{stderr}"
    );
}

#[test]
fn sif_use_cycles_are_rejected_and_suz_cycles_are_allowed() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "a.sif", "use b\n");
    write(&directory.0, "b.sif", "use c\n");
    write(&directory.0, "c.sif", "use a\n");
    write(&directory.0, "main.sif", "use a\n");
    write(
        &directory.0,
        "main.suz",
        "fn main() -> u8 {\n    return 0\n}\n",
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "a.sif:1:5: use cycle between .sif files: a -> b -> c -> a [module.use-cycle]"
    );
    write(&directory.0, "a.sif", "use main\n");
    assert_eq!(
        check(&directory.0, "main.suz"),
        "a.sif:1:5: use cycle between .sif files: a -> main -> a [module.use-cycle]"
    );
    // `.suz` からの `use` を含む循環は認める。
    write(&directory.0, "a.sif", "fix X: i32 = 1\n");
    write(&directory.0, "a.suz", "use main\n");
    assert_eq!(check(&directory.0, "main.suz"), "");
}

#[test]
fn sif_interrupt_declarations_apply_to_the_implementation() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "main.sif", "interrupt fn h(n: i32) -> i32\n");
    write(
        &directory.0,
        "main.suz",
        "impl fn h(n: i32) -> i32 {\n    fix p = new #[n; 4]\n    return n\n}\nfn main() -> u8 { return h(3) as u8 or 0 }\n",
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "main.sif:1:1: interrupt fn 'h' can reach an allocation [interrupt.effect]"
    );
}

#[test]
fn each_file_closes_its_declarations() {
    let cases = [
        (
            "struct Pt {\n    x: i32,\n",
            "}\nfn main() -> u8 { return 0 }\n",
            "main.sif:2:12: the declaration is not closed before the end of this file [syntax.grammar]",
        ),
        (
            "fix A_VAL: i32 = 1 +\n",
            "2\nfn main() -> u8 { return 0 }\n",
            "main.sif:1:21: the declaration is not closed before the end of this file [syntax.grammar]",
        ),
        (
            "fn f() -> i32\n@expects(true)\n",
            "impl fn f() -> i32 { return 1 }\nfn main() -> u8 { return 0 }\n",
            "main.sif:2:15: a contract must precede its declaration [contract.decl]",
        ),
    ];
    for (sif, suz_text, expected) in cases {
        let directory = TemporaryDirectory::new();
        write(&directory.0, "main.sif", sif);
        write(&directory.0, "main.suz", suz_text);
        assert_eq!(check(&directory.0, "main.suz"), expected, "{sif}");
    }
}

#[test]
fn sif_rules_follow_the_agreed_module_rules() {
    let cases: [(&[(&str, &str)], &str); 7] = [
        // `.sif` の `use` は `.suz` に引き継がない。
        (
            &[
                ("audio/synth.sif", "fix X_VAL: i32 = 1\n"),
                ("main.sif", "use audio/synth\n"),
                (
                    "main.suz",
                    "fn main() -> u8 {\n    fix v = synth.X_VAL\n    return 0\n}\n",
                ),
            ],
            "main.suz:2:13: binding 'synth' is not in scope [decl.local-scope]",
        ),
        // `.sif` の `fix` は `.suz` だけの宣言を参照できない。
        (
            &[
                ("main.sif", "fix A_LIMIT: i32 = B_LIMIT\n"),
                (
                    "main.suz",
                    "fix B_LIMIT: i32 = 7\nfn main() -> u8 { return A_LIMIT as u8 or 0 }\n",
                ),
            ],
            "main.sif:1:20: a fix in a .sif file cannot refer to 'B_LIMIT', which is not declared in the .sif file [module.sif-items]",
        ),
        // `.sif` の本体付きの `fn main` は、宣言の名前で報告する。
        (
            &[
                ("main.sif", "fn main() -> u8 { return 0 }\n"),
                ("main.suz", "fn x() -> i32 { return 1 }\n"),
            ],
            "main.sif:1:4: fn main cannot be declared in a .sif file [module.entry]",
        ),
        // `use` の中の `.` は修飾名ではない。
        (
            &[(
                "main.suz",
                "use audio/synth.sif\nfn main() -> u8 { return 0 }\n",
            )],
            "main.suz:1:16: a use path and its alias cannot contain '.'; write the module path without the extension [module.use-syntax]",
        ),
        // 参照名と局所変数の衝突。
        (
            &[
                ("audio/m.sif", "fix X_VAL: i32 = 1\n"),
                (
                    "main.suz",
                    "use audio/m\nfn main() -> u8 {\n    fix m = 1\n    return 0\n}\n",
                ),
            ],
            "main.suz:1:11: module name 'm' conflicts with a declaration of the same name; give it an alias with as [module.use-unique]",
        ),
        // 綴りの違うファイルは、モジュールのファイルとしない。
        (
            &[
                ("Audio/Synth.sif", "fix X_VAL: i32 = 1\n"),
                (
                    "main.suz",
                    "use audio/synth\nfn main() -> u8 { return 0 }\n",
                ),
            ],
            "main.suz:1:5: module 'audio/synth' not found: expected audio/synth.sif or audio/synth.suz [module.files]",
        ),
        // 接頭辞の綴りの違反は [module.name]。
        (
            &[("main.suz", "use Foo:x\nfn main() -> u8 { return 0 }\n")],
            "main.suz:1:5: invalid module path part 'Foo': path parts must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores [module.name]",
        ),
    ];
    for (files, expected) in cases {
        let directory = TemporaryDirectory::new();
        for (name, text) in files {
            write(&directory.0, name, text);
        }
        assert_eq!(check(&directory.0, "main.suz"), expected, "{files:?}");
    }
}

#[test]
fn sif_lexical_errors_quote_the_sif_line() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "main.sif", "fn f() -> i32\rx\n");
    write(
        &directory.0,
        "main.suz",
        "impl fn f() -> i32 { return 1 }\nfn main() -> u8 { return 0 }\n",
    );
    let output = suz(&directory.0, &["check", "main.suz"]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with("main.sif:1:14: CR must be followed by LF [src.newline]"),
        "{stderr}"
    );
    assert!(stderr.contains("1 | fn f() -> i32"), "{stderr}");
}

/// `suz run` の終了コードと標準エラー。
fn run(directory: &Path, entry: &str) -> (Option<i32>, String) {
    let output = suz(directory, &["run", entry]);
    (
        output.status.code(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn range_and_enum_types_of_other_modules_are_usable() {
    let directory = TemporaryDirectory::new();
    // `.sif` の値域制限型を、エントリと同じモジュールの `.sif` の両方から使う。
    write(
        &directory.0,
        "lib.sif",
        "range Chan: u8 = 0..<16\nfn get() -> Chan\n",
    );
    write(
        &directory.0,
        "lib.suz",
        "impl fn get() -> Chan { return 5 }\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use lib\nfn main() -> u8 {\n    fix c: lib.Chan = 3\n    return (c as u8 or 0) + (lib.get() as u8 or 0)\n}\n",
    );
    assert_eq!(run(&directory.0, "main.suz"), (Some(8), String::new()));
    // `.suz` だけに書いた値域制限型を、同じファイルで使う。
    let directory = TemporaryDirectory::new();
    write(&directory.0, "lib.sif", "fn get() -> u8\n");
    write(
        &directory.0,
        "lib.suz",
        "range Chan: u8 = 0..<16\nimpl fn get() -> u8 {\n    fix c: Chan = 7\n    return c as u8 or 0\n}\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use lib\nfn main() -> u8 {\n    return lib.get()\n}\n",
    );
    assert_eq!(run(&directory.0, "main.suz"), (Some(7), String::new()));
    // 基底の型を書いた列挙型を、型の反復・配列の添字の型に使う。
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "kit.sif",
        "enum Kind: u8 {\n    Aa,\n    Bb,\n}\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use kit\nfix TABLE: .[u8; kit.Kind] = .[kit.Kind.Aa: 1, kit.Kind.Bb: 5]\nfn main() -> u8 {\n    var n: u8 = 0\n    for k in kit.Kind {\n        n += TABLE.[k]\n    }\n    return n\n}\n",
    );
    assert_eq!(run(&directory.0, "main.suz"), (Some(6), String::new()));
}

#[test]
fn other_modules_refer_to_public_declarations_of_the_entry() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "app.sif", "fn twice(n: i32) -> i32\n");
    write(&directory.0, "lib.sif", "fn call() -> i32\n");
    write(
        &directory.0,
        "lib.suz",
        "use app\nimpl fn call() -> i32 { return app.twice(4) }\n",
    );
    write(
        &directory.0,
        "app.suz",
        "use lib\nimpl fn twice(n: i32) -> i32 { return n * 2 }\nfn main() -> u8 { return lib.call() as u8 or 0 }\n",
    );
    assert_eq!(run(&directory.0, "app.suz"), (Some(8), String::new()));
    // エントリの非公開の宣言と `main` は、修飾名でも参照できない。
    write(
        &directory.0,
        "lib.suz",
        "use app\nimpl fn call() -> i32 { return app.main() as i32 }\n",
    );
    assert_eq!(
        check(&directory.0, "app.suz"),
        "lib.suz:2:36: module 'app' has no public declaration 'main' [module.qualified]"
    );
    // エントリの名前と同じ型引数は、ほかのモジュールの中の名前として扱う。
    let directory = TemporaryDirectory::new();
    write(&directory.0, "m.sif", "struct Box[T] {\n    v: T,\n}\n");
    write(
        &directory.0,
        "main.suz",
        "use m\nfix T: i32 = 1\nfn main() -> u8 {\n    fix b = m.Box[i32] { v: 4 }\n    return b.v as u8 or 0\n}\n",
    );
    assert_eq!(run(&directory.0, "main.suz"), (Some(4), String::new()));
}

#[test]
fn other_module_paths_do_not_depend_on_the_working_directory() {
    let directory = TemporaryDirectory::new();
    let project = directory.0.join("proj");
    write(&project, "mid.sif", "fn hello() -> void\n");
    write(
        &project,
        "mid.suz",
        "impl fn hello() -> void {\n    log info \"in mid\"\n}\n",
    );
    write(
        &project,
        "main.suz",
        "use mid\nfn main() -> u8 {\n    log info \"in main\"\n    mid.hello()\n    return 0\n}\n",
    );
    fs::create_dir(directory.0.join("sub")).unwrap();
    let expected = "info main.suz:3: in main\ninfo mid.suz:2: in mid\n";
    assert_eq!(run(&project, "main.suz"), (Some(0), expected.into()));
    assert_eq!(
        run(&directory.0.join("sub"), "../proj/main.suz"),
        (Some(0), expected.into())
    );
    write(
        &project,
        "mid.suz",
        "impl fn hello() -> void {\n    log info 1 +\n}\n",
    );
    assert!(
        check(&directory.0.join("sub"), "../proj/main.suz").starts_with("mid.suz:3:1: "),
        "the path of another module is relative to the build root"
    );
}

#[test]
fn embeds_in_other_modules_use_the_directory_of_the_file() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "a.txt", "root");
    write(&directory.0, "audio/a.txt", "sub");
    write(&directory.0, "audio/synth.sif", "fn name() -> text\n");
    write(
        &directory.0,
        "audio/synth.suz",
        "impl fn name() -> text { return embed_text \"a.txt\" }\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use audio/synth\nfn main() -> u8 {\n    log info synth.name()\n    log info embed_text \"a.txt\"\n    return 0\n}\n",
    );
    assert_eq!(
        run(&directory.0, "main.suz"),
        (
            Some(0),
            "info main.suz:3: sub\ninfo main.suz:4: root\n".into()
        )
    );
}

#[test]
fn qualified_name_violations_follow_the_stage_of_unqualified_names() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "m.sif", "fix PUB: i32 = 1\n");
    write(
        &directory.0,
        "m.suz",
        "fix HIDDEN: i32 = 2\nstruct Priv {\n    x: i32,\n}\n",
    );
    for (source, expected) in [
        // 構文の誤りは、後の行の修飾名の違反より先に報告する。
        (
            "use m\nfn main() -> u8 {\n    fix b = (1 +\n    fix a = m.HIDDEN\n    return 0\n}\n",
            "main.suz:4:5: expected an expression [syntax.grammar]",
        ),
        // 宣言の段階の違反は、本体の修飾名の違反より先に報告する。
        (
            "use m\nfn f(p: Nope) -> u8 { return 0 }\nfn main() -> u8 {\n    fix b = m.HIDDEN\n    return 0\n}\n",
            "main.suz:2:9: unknown type 'Nope' [type.name]",
        ),
        // 同じ本体の段階では、位置の順に選ぶ。
        (
            "use m\nfn main() -> u8 {\n    fix a: i32 = \"x\"\n    fix b = m.HIDDEN\n    return 0\n}\n",
            "main.suz:3:18: expected i32, found text [type.expected]",
        ),
        (
            "use m\nfn main() -> u8 {\n    fix b = m.HIDDEN\n    return 0\n}\n",
            "main.suz:3:15: module 'm' has no public declaration 'HIDDEN' [module.qualified]",
        ),
        // 型の名前の位置は、宣言の段階で報告する。
        (
            "use m\nfn f(p: m.Priv) -> u8 { return 0 }\nfn main() -> u8 {\n    fix a: i32 = \"x\"\n    return 0\n}\n",
            "main.suz:2:11: module 'm' has no public declaration 'Priv' [module.qualified]",
        ),
        // 読めないモジュールの修飾名は、その `use` の誤りとして報告する。
        (
            "use q\nfn main() -> u8 {\n    fix b = q.X\n    return 0\n}\n",
            "main.suz:1:5: module 'q' not found: expected q.sif or q.suz [module.files]",
        ),
    ] {
        write(&directory.0, "main.suz", source);
        assert_eq!(check(&directory.0, "main.suz"), expected, "{source}");
    }
}

#[test]
fn lifetimes_and_warnings_cross_module_boundaries() {
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "lib.sif",
        "fn identity(t: text) -> text\nfn fill() -> u8\n",
    );
    write(
        &directory.0,
        "lib.suz",
        "impl fn identity(t: text) -> text { return t }\nimpl fn fill() -> u8 {\n    for i in 0..<2 {\n        fix p = new (1 as i32)\n    }\n    return 0\n}\n",
    );
    // ほかのモジュールの関数の戻り値の利用期間も、呼び出し側の作業領域から延ばさない。
    write(
        &directory.0,
        "main.suz",
        "use lib\nfn invalid(t: text) -> text {\n    arena { return lib.identity(t) }\n}\nfn main() -> u8 { return 0 }\n",
    );
    assert!(
        check(&directory.0, "main.suz").starts_with("main.suz:3:20: "),
        "{}",
        check(&directory.0, "main.suz")
    );
    assert!(check(&directory.0, "main.suz").ends_with("[arena.return-lifetime]"));
    // ほかのモジュールの反復の確保は、そのファイルの位置で警告する。
    write(
        &directory.0,
        "main.suz",
        "use lib\nfn main() -> u8 {\n    return lib.fill()\n}\n",
    );
    let output = suz(&directory.0, &["check", "main.suz"]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.starts_with("lib.suz:4:17: warn: ")
            && stderr
                .lines()
                .next()
                .unwrap()
                .ends_with("[arena.loop-allocation]"),
        "{stderr}"
    );
}

#[test]
fn files_may_end_with_value_keywords() {
    // 値のキーワードで終わる宣言は閉じている。続きを待つキーワードで終わる場合だけ拒否する。
    let directory = TemporaryDirectory::new();
    write(&directory.0, "y.sif", "fix B: bool = true\n");
    write(
        &directory.0,
        "z.sif",
        "fix C: f64 = inf\nfix N: bool = false\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use y\nuse z\nfn main() -> u8 { return ifexpr y.B && not z.N { 3 } else { 0 } }\n",
    );
    assert_eq!(run(&directory.0, "main.suz").0, Some(3));
    write(
        &directory.0,
        "z.sif",
        "fix C: f64 = inf\nfix N: bool = not\n",
    );
    let message = check(&directory.0, "main.suz");
    assert!(message.starts_with("z.sif:2:18: "), "{message}");
    assert!(message.ends_with("[syntax.grammar]"), "{message}");
    // `textbuf` の後には式が続くので、`textbuf` で終わるファイルは閉じていない。
    write(
        &directory.0,
        "z.sif",
        "fix C: f64 = inf\nfix N: bool = false\n",
    );
    write(&directory.0, "y.sif", "fix X: text = textbuf");
    let message = check(&directory.0, "main.suz");
    assert!(
        message.starts_with("y.sif:1:22: the declaration is not closed"),
        "{message}"
    );
}

#[test]
fn files_may_end_with_nilable_array_types() {
    // 配列型の nil 許容の印 `?`（`.[u8]?`）で終わる宣言は閉じている。
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "lib.sif",
        "fn f() -> .[u8]?\nfnshape Maker() -> .[u8]?",
    );
    write(
        &directory.0,
        "lib.suz",
        "impl fn f() -> .[u8]? {\n    return nil\n}\nfnshape Local() -> .[u8]?\n",
    );
    write(
        &directory.0,
        "main.suz",
        "use lib\nfn g() -> .[u8]? {\n    return lib.f()\n}\nfn main() -> u8 {\n    return 4\n}\n",
    );
    assert_eq!(run(&directory.0, "main.suz").0, Some(4));
}

#[test]
fn module_paths_spelled_like_aliases_are_marked() {
    // `use` していないモジュールの論理パスが、そのファイルの参照名と同じ綴りなら `./` を付ける。
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "a.sif",
        "struct Pt { x: i32 }\nfn mk() -> Pt\n",
    );
    write(
        &directory.0,
        "a.suz",
        "impl fn mk() -> Pt { return Pt { x: 1 } }\n",
    );
    write(
        &directory.0,
        "b.sif",
        "struct Pt { y: i32 }\nfn mk() -> Pt\n",
    );
    write(
        &directory.0,
        "b.suz",
        "impl fn mk() -> Pt { return Pt { y: 1 } }\n",
    );
    write(&directory.0, "c.sif", "use a\nfn get() -> a.Pt\n");
    write(
        &directory.0,
        "c.suz",
        "use a\nimpl fn get() -> a.Pt { return a.mk() }\n",
    );
    for (entry, expected) in [
        (
            "use c\nfn main() -> u8 {\n    fix p: i32 = c.get()\n    return 0\n}\n",
            "main.suz:3:18: expected i32, found a.Pt [type.expected]",
        ),
        (
            "use c\nuse b as a\nfn main() -> u8 {\n    fix p: a.Pt = c.get()\n    return 0\n}\n",
            "main.suz:4:19: expected a.Pt, found ./a.Pt [type.expected]",
        ),
    ] {
        write(&directory.0, "main.suz", entry);
        let message = check(&directory.0, "main.suz");
        assert_eq!(message, expected, "{entry}");
    }
}

#[test]
fn entry_methods_outside_the_sif_are_private() {
    // エントリのモジュールも、`.sif` にないメソッドはほかのモジュールのファイルから呼べない
    // （[module.qualified]）。
    let directory = TemporaryDirectory::new();
    write(
        &directory.0,
        "app.sif",
        "struct Pt { v: i32 }\nfn mk() -> Pt\n",
    );
    write(&directory.0, "lib.sif", "use app\nfn g() -> app.Pt\n");
    for (body, expected) in [
        (
            "return app.Pt { v: p.secret() }",
            "lib.suz:4:26: method 'secret' is not declared in the .sif file of its module [module.qualified]",
        ),
        (
            "var q = p\n    q#bump()\n    return q",
            "lib.suz:5:7: method 'bump' is not declared in the .sif file of its module [module.qualified]",
        ),
        (
            "return p + p",
            "lib.suz:4:14: method '+' is not declared in the .sif file of its module [module.qualified]",
        ),
        (
            "if p < p { return p }\n    return p",
            "lib.suz:4:10: method '<' is not declared in the .sif file of its module [module.qualified]",
        ),
        (
            "return -p",
            "lib.suz:4:12: method '-' is not declared in the .sif file of its module [module.qualified]",
        ),
        ("return app.mk()", ""),
    ] {
        write(
            &directory.0,
            "app.suz",
            "use lib\nfn Pt.secret() -> i32 { return self.v }\nfn Pt#bump() -> void { self#v = self.v + 1 }\nfn Pt.+(o: Pt) -> Pt { return Pt { v: self.v + o.v } }\nfn Pt.-() -> Pt { return Pt { v: 0 - self.v } }\nfn Pt.<(o: Pt) -> bool { return self.v < o.v }\nimpl fn mk() -> Pt { return Pt { v: 7 } }\nfn main() -> u8 {\n  fix p: Pt = lib.g()\n  return p.v as u8 or 0\n}\n",
        );
        write(
            &directory.0,
            "lib.suz",
            &format!("use app\nimpl fn g() -> app.Pt {{\n    fix p = app.mk()\n    {body}\n}}\n"),
        );
        let message = check(&directory.0, "app.suz");
        assert_eq!(message, expected, "{body}");
    }
}
