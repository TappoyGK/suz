//! モジュールの分割フォルダ（`名前.sif/`・`名前.suz/`）。
//! 主な対象規則: `[module.dir]`、`[module.dir-empty]`、`[module.dir-entry]`、
//! `[module.dir-filename]`、`[module.dir-scope]`、`[module.dir-file-local]`、`[module.dir-cycle]`、
//! `[module.dir-impl]`、`[module.dir-order-diagnostics]`。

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

fn write_all(directory: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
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

/// `suz run` の終了コード。
fn run(directory: &Path, entry: &str) -> Option<i32> {
    let output = suz(directory, &["run", entry]);
    assert!(
        output.stderr.is_empty() || output.status.code() != Some(0),
        "{output:?}"
    );
    output.status.code()
}

const SIF: &str =
    "struct Voice { pitch: i32 }\nfn make(p: i32) -> Voice\nfn Voice.twice() -> i32\n";
const MAKE: &str = "impl fn make(p: i32) -> Voice { return Voice { pitch: helper(p) } }\n";
const TWICE: &str = "fn helper(p: i32) -> i32 { return p + 1 }\nimpl fn Voice.twice() -> i32 { return self.pitch * 2 }\n";
const MAIN: &str = "use audio/synth\nfn main() -> u8 {\n    fix v = synth.make(4)\n    return v.twice() as u8 or 0\n}\n";

#[test]
fn sif_and_suz_can_each_be_split_into_folders() {
    let cases: [&[(&str, &str)]; 3] = [
        &[
            ("audio/synth.sif", SIF),
            ("audio/synth.suz/make.suz", MAKE),
            ("audio/synth.suz/twice.suz", TWICE),
        ],
        &[
            ("audio/synth.sif/types.sif", "struct Voice { pitch: i32 }\n"),
            (
                "audio/synth.sif/fns.sif",
                "fn make(p: i32) -> Voice\nfn Voice.twice() -> i32\n",
            ),
            ("audio/synth.suz", &[MAKE, TWICE].concat()),
        ],
        &[
            ("audio/synth.sif/types.sif", "struct Voice { pitch: i32 }\n"),
            (
                "audio/synth.sif/fns.sif",
                "fn make(p: i32) -> Voice\nfn Voice.twice() -> i32\n",
            ),
            ("audio/synth.suz/make.suz", MAKE),
            ("audio/synth.suz/twice.suz", TWICE),
        ],
    ];
    for files in cases {
        let directory = TemporaryDirectory::new();
        write_all(&directory.0, files);
        write_all(&directory.0, &[("main.suz", MAIN)]);
        assert_eq!(run(&directory.0, "main.suz"), Some(10), "{files:?}");
    }
    // 実装のないモジュール（`.sif/` だけ）。
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("lib/k.sif/a.sif", "fix LIMIT: i32 = 7\n"),
            ("lib/k.sif/b.sif", "fix TWICE: i32 = LIMIT * 2\n"),
            (
                "main.suz",
                "use lib/k\nfn main() -> u8 { return k.TWICE as u8 or 0 }\n",
            ),
        ],
    );
    assert_eq!(run(&directory.0, "main.suz"), Some(14));
}

#[test]
fn the_entry_can_be_a_folder() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("app.sif/api.sif", "fn twice(n: i32) -> i32\n"),
            (
                "app.suz/main.suz",
                "fn main() -> u8 { return twice(helper()) as u8 or 0 }\n",
            ),
            (
                "app.suz/util.suz",
                "impl fn twice(n: i32) -> i32 { return n * 2 }\nfn helper() -> i32 { return 3 }\n",
            ),
        ],
    );
    assert_eq!(run(&directory.0, "app.suz"), Some(6));
    assert_eq!(run(&directory.0, "app.suz/"), Some(6));
    write_all(
        &directory.0,
        &[("app.suz/other.suz", "fn main() -> u8 { return 1 }\n")],
    );
    assert_eq!(
        check(&directory.0, "app.suz"),
        "app.suz/other.suz:1:4: duplicate declaration 'main' [prog.main]"
    );
}

/// `.suz` で終わらない名前のフォルダは、分割フォルダとせず入力の誤りとする（[tool.commands]）。
#[test]
fn folders_not_ending_in_suz_are_input_errors() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("foo/a.suz", "fn main() -> u8 { return 4 }\n"),
            ("bar.txt/a.suz", "fn main() -> u8 { return 4 }\n"),
            ("lib.sif/a.sif", "fn h() -> i32\n"),
            ("lib.sif/m.suz", "fn main() -> u8 { return 6 }\n"),
        ],
    );
    for (input, name) in [
        ("foo", "foo"),
        ("bar.txt", "bar.txt"),
        ("lib.sif", "lib.sif"),
    ] {
        for (command, rule) in [("check", "tool.check"), ("run", "tool.build")] {
            let output = suz(&directory.0, &[command, input]);
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(2), "{command} {input}: {stderr}");
            assert!(
                stderr.starts_with(&format!("suz: {name}: "))
                    && stderr.trim_end().ends_with(&format!("[{rule}]")),
                "{command} {input}: {stderr}"
            );
        }
    }
}

#[test]
fn folder_entries_are_ignored_or_checked_by_name() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            (
                "app.suz/main.suz",
                "fn main() -> u8 { return value() as u8 or 0 }\n",
            ),
            // キーワード・組み込み型名の綴りのファイル名も書ける。
            ("app.suz/loop.suz", "fn value() -> i32 { return 5 }\n"),
            ("app.suz/text.suz", "fn other() -> i32 { return 1 }\n"),
            // 隠し項目、ほかの拡張子、実際のサブフォルダは読まない。
            ("app.suz/.draft.suz", "broken {\n"),
            ("app.suz/.#voice.suz", "broken {\n"),
            ("app.suz/README.md", "broken {\n"),
            ("app.suz/sub.suz/inner.suz", "broken {\n"),
        ],
    );
    assert_eq!(run(&directory.0, "app.suz"), Some(5));
    for (name, expected) in [
        (
            "Voice.suz",
            "invalid module file name 'app.suz/Voice.suz': file names must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores [module.dir-filename]",
        ),
        (
            "voice-mix.suz",
            "invalid module file name 'app.suz/voice-mix.suz': file names must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores [module.dir-filename]",
        ),
    ] {
        write_all(
            &directory.0,
            &[(&format!("app.suz/{name}"), "fn x() -> i32 { return 1 }\n")],
        );
        assert_eq!(check(&directory.0, "app.suz"), expected);
        fs::remove_file(directory.0.join("app.suz").join(name)).unwrap();
    }
    // 隠し項目だけのフォルダは空とする。
    write_all(
        &directory.0,
        &[("empty.suz/.draft.suz", "fn main() -> u8 { return 0 }\n")],
    );
    assert_eq!(
        check(&directory.0, "empty.suz"),
        "module folder empty.suz has no .suz file [module.dir-empty]"
    );
}

#[cfg(unix)]
#[test]
fn symbolic_links_must_resolve_to_files() {
    use std::os::unix::fs::symlink;
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("shared/value.suz", "fn value() -> i32 { return 4 }\n"),
            (
                "app.suz/main.suz",
                "fn main() -> u8 { return value() as u8 or 0 }\n",
            ),
        ],
    );
    let app = directory.0.join("app.suz");
    symlink("../shared/value.suz", app.join("value.suz")).unwrap();
    assert_eq!(run(&directory.0, "app.suz"), Some(4));
    for (name, target, message) in [
        (
            "broken.suz",
            "missing.suz",
            "the symbolic link cannot be resolved",
        ),
        (
            "cycle.suz",
            "cycle.suz",
            "the symbolic link cannot be resolved",
        ),
        (
            "folder.suz",
            "../shared",
            "a symbolic link in a module folder must refer to a file",
        ),
    ] {
        symlink(target, app.join(name)).unwrap();
        assert_eq!(
            check(&directory.0, "app.suz"),
            format!("app.suz/{name}: {message} [module.dir-filename]")
        );
        fs::remove_file(app.join(name)).unwrap();
    }
}

#[test]
fn folder_errors_of_used_modules_are_reported_at_the_use() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("lib/q.suz/.hidden.suz", "fn f() -> i32 { return 1 }\n"),
            ("main.suz", "use lib/q\nfn main() -> u8 { return 0 }\n"),
        ],
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "main.suz:1:5: module folder lib/q.suz has no .suz file [module.dir-empty]"
    );
}

#[test]
fn files_of_a_folder_share_declarations_but_not_use_or_extern() {
    let cases: [(&[(&str, &str)], &str); 5] = [
        // `use` は書いたファイルの中だけで使える。
        (
            &[
                ("lib/x.sif", "fix X_VAL: i32 = 1\n"),
                (
                    "app.suz/a.suz",
                    "use lib/x\nfn main() -> u8 { return x.X_VAL as u8 or 0 }\n",
                ),
                ("app.suz/b.suz", "fn b() -> i32 { return x.X_VAL }\n"),
            ],
            "app.suz/b.suz:1:24: binding 'x' is not in scope [decl.local-scope]",
        ),
        // ほかのファイルの宣言と、`use` の参照名は衝突する。
        (
            &[
                ("lib/first.sif", "fix X_VAL: i32 = 1\n"),
                (
                    "app.suz/a.suz",
                    "use lib/first as dep\nfn main() -> u8 { return 0 }\n",
                ),
                ("app.suz/b.suz", "fn dep() -> i32 { return 1 }\n"),
            ],
            "app.suz/a.suz:1:18: module name 'dep' conflicts with a declaration of the same name; give it an alias with as [module.use-unique]",
        ),
        // `extern` の項目は、書いたファイルの中だけで使える。
        (
            &[
                (
                    "app.suz/a.suz",
                    "fn main() -> u8 {\n    trusted { if abs(-7) != 7 { return 1 } }\n    return 0\n}\n",
                ),
                (
                    "app.suz/b.suz",
                    "extern \"stdlib.h\" { fn abs(value: _int) -> _int }\n",
                ),
            ],
            "app.suz/a.suz:2:18: unknown function [fn.call]",
        ),
        // 各ファイルは、そのファイルの中で宣言を閉じる。
        (
            &[
                (
                    "app.suz/a.suz",
                    "fn main() -> u8 { return 0 }\nfn b() -> i32 {\n",
                ),
                ("app.suz/b.suz", "    return 1\n}\n"),
            ],
            "app.suz/a.suz:2:16: the declaration is not closed before the end of this file [syntax.grammar]",
        ),
        // 複数のファイルの重複は、ファイル名の順で後の宣言を主位置にする。
        (
            &[
                ("app.suz/b.suz", "fn value() -> i32 { return 2 }\n"),
                (
                    "app.suz/a.suz",
                    "fn main() -> u8 { return 0 }\nfn value() -> i32 { return 1 }\n",
                ),
            ],
            "app.suz/b.suz:1:4: duplicate declaration 'value' [decl.duplicate]",
        ),
    ];
    for (files, expected) in cases {
        let directory = TemporaryDirectory::new();
        write_all(&directory.0, files);
        assert_eq!(check(&directory.0, "app.suz"), expected, "{files:?}");
    }
}

#[test]
fn files_of_a_folder_refer_to_each_other_in_any_order() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            (
                "app.suz/a.suz",
                "fn main() -> u8 {\n    if even(10) { return 0 }\n    return 1\n}\nfn odd(n: i32) -> bool {\n    if n == 0 { return false }\n    return even(n - 1)\n}\n",
            ),
            (
                "app.suz/b.suz",
                "fn even(n: i32) -> bool {\n    if n == 0 { return true }\n    return odd(n - 1)\n}\n",
            ),
            (
                "app.suz/c.suz",
                "struct Box[T] { v: T }\nfn first[T](b: Box[T]) -> T { return b.v }\n",
            ),
            (
                "app.suz/d.suz",
                "fn boxed() -> i32 { return first(Box[i32] { v: 3 }) }\n",
            ),
            // 同じC関数を、別のファイルでそれぞれ宣言できる。
            (
                "app.suz/e.suz",
                "extern \"stdlib.h\" { fn abs(value: _int) -> _int }\nfn e() -> i32 { trusted { return abs(-2) as i32 or 0 } }\n",
            ),
            (
                "app.suz/f.suz",
                "extern \"stdlib.h\" { fn abs(value: _int) -> _int }\nfn f() -> i32 { trusted { return abs(-3) as i32 or 0 } }\n",
            ),
        ],
    );
    assert_eq!(check(&directory.0, "app.suz"), "");
}

#[test]
fn runtime_locations_name_the_file_in_the_folder() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("lib/guard.sif", "fn check(n: i32) -> i32\n"),
            (
                "lib/guard.suz/check.suz",
                "impl fn check(n: i32) -> i32 {\n    log info \"checking ${n}\"\n    if n > 3 { panic \"too big\" }\n    return n\n}\n",
            ),
            (
                "main.suz",
                "use lib/guard\nfn main() -> u8 {\n    fix a = guard.check(2)\n    return guard.check(5) as u8 or 0\n}\n",
            ),
        ],
    );
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(101), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("info lib/guard.suz/check.suz:2: checking 2"),
        "{stderr}"
    );
    assert!(
        stderr.contains("panic lib/guard.suz/check.suz:3:16: too big"),
        "{stderr}"
    );
}

#[test]
fn sif_folders_are_one_header_for_impl_and_cycles() {
    let cases: [(&[(&str, &str)], &str); 3] = [
        (
            &[
                ("lib/k.sif/a.sif", "fn f() -> i32\n"),
                ("lib/k.sif/b.sif", "fn g() -> i32\n"),
                ("lib/k.suz", "impl fn f() -> i32 { return 1 }\n"),
                ("main.suz", "use lib/k\nfn main() -> u8 { return 0 }\n"),
            ],
            "lib/k.sif/b.sif:1:4: fn 'g' declared in the .sif file requires an impl fn in the module's .suz file [module.impl-fn]",
        ),
        (
            &[
                ("lib/k.sif/a.sif", "fn f() -> i32\n"),
                ("lib/k.suz/a.suz", "impl fn f() -> i32 { return 1 }\n"),
                ("lib/k.suz/b.suz", "impl fn f() -> i32 { return 2 }\n"),
                ("main.suz", "use lib/k\nfn main() -> u8 { return 0 }\n"),
            ],
            "lib/k.suz/b.suz:1:1: fn 'f' already has an impl fn [module.impl-fn]",
        ),
        // `.sif/` の `use` は、構成ファイルを合わせて循環を調べる。
        (
            &[
                ("a.sif/x.sif", "fix A_VAL: i32 = 1\n"),
                ("a.sif/y.sif", "use b\n"),
                ("b.sif", "use a\n"),
                ("main.suz", "use a\nfn main() -> u8 { return 0 }\n"),
            ],
            "a.sif/y.sif:1:5: use cycle between .sif files: a -> b -> a [module.use-cycle]",
        ),
    ];
    for (files, expected) in cases {
        let directory = TemporaryDirectory::new();
        write_all(&directory.0, files);
        assert_eq!(check(&directory.0, "main.suz"), expected, "{files:?}");
    }
}

#[test]
fn embeds_in_folder_files_use_the_folder() {
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("a.txt", "root"),
            ("audio/a.txt", "audio"),
            ("audio/synth.suz/a.txt", "folder"),
            ("audio/synth.sif", "fn name() -> text\n"),
            (
                "audio/synth.suz/main.suz",
                "impl fn name() -> text { return embed_text \"a.txt\" }\n",
            ),
            (
                "main.suz",
                "use audio/synth\nfn main() -> u8 {\n    log info synth.name()\n    return 0\n}\n",
            ),
            ("app.suz/a.txt", "entry"),
            (
                "app.suz/main.suz",
                "fn main() -> u8 {\n    log info embed_text \"a.txt\"\n    return 0\n}\n",
            ),
        ],
    );
    // 構成ファイルの埋め込みは、そのファイルのある分割フォルダを基準にする（[embed.path]）。
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "info main.suz:3: folder\n"
    );
    // 構成ファイルが1つだけのエントリのフォルダでも、位置は構成ファイルのパスで出す。
    let output = suz(&directory.0, &["run", "app.suz"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "info app.suz/main.suz:2: entry\n"
    );
}

/// `suz check` の標準エラーの全体。
fn check_all(directory: &Path, entry: &str) -> String {
    let output = suz(directory, &["check", entry]);
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

/// 置くファイル、期待する主位置の行、期待する関連位置の行。
type DuplicateCase<'a> = (&'a [(&'a str, &'a str)], &'a str, &'a str);

#[test]
fn duplicates_across_folder_files_name_the_first_declaration() {
    // 重複の宣言は、ファイル名の順で後の宣言を主位置とし、先の宣言を関連位置とする。
    let cases: [DuplicateCase; 2] = [
        (
            &[
                ("lib/k.sif", "fn f() -> i32\n"),
                (
                    "lib/k.suz/a.suz",
                    "fn helper() -> i32 { return 1 }\nimpl fn f() -> i32 { return helper() }\n",
                ),
                ("lib/k.suz/b.suz", "\nfn helper() -> i32 { return 2 }\n"),
                ("main.suz", "use lib/k\nfn main() -> u8 { return 0 }\n"),
            ],
            "lib/k.suz/b.suz:2:4: duplicate declaration 'helper' [decl.duplicate]",
            "note: lib/k.suz/a.suz:1:4: first declared here [decl.duplicate]",
        ),
        (
            &[
                ("lib/k.sif/a.sif", "\nfn f() -> i32\n"),
                ("lib/k.sif/b.sif", "fn f() -> i32\n"),
                ("lib/k.suz", "impl fn f() -> i32 { return 1 }\n"),
                ("main.suz", "use lib/k\nfn main() -> u8 { return 0 }\n"),
            ],
            "lib/k.sif/b.sif:1:4: duplicate declaration 'f' [decl.duplicate]",
            "note: lib/k.sif/a.sif:2:4: first declared here [decl.duplicate]",
        ),
    ];
    for (files, primary, related) in cases {
        let directory = TemporaryDirectory::new();
        write_all(&directory.0, files);
        let stderr = check_all(&directory.0, "main.suz");
        assert_eq!(stderr.lines().next(), Some(primary), "{stderr}");
        assert!(
            stderr.lines().any(|line| line.trim_start() == related),
            "{stderr}"
        );
    }
}

#[test]
fn folder_entries_report_sif_files_first() {
    // 分割エントリでも、`.sif/` の構成ファイルの違反を `.suz/` より先に報告する。
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("app.sif/a.sif", "fn f() -> i32\n"),
            ("app.sif/b.sif", "fix B: bool = 1\nfix C: i32 = 0\n"),
            (
                "app.suz/a.suz",
                "impl fn f() -> i32 { return 1 }\nfn main() -> u8 { return true }\n",
            ),
        ],
    );
    assert_eq!(
        check(&directory.0, "app.suz"),
        "app.sif/b.sif:1:15: an integer literal requires a numeric type [type.expected]"
    );
    // `.sif/` の違反を直すと、`.suz/` の違反を報告する。
    write_all(&directory.0, &[("app.sif/b.sif", "fix C: i32 = 0\n")]);
    assert_eq!(
        check(&directory.0, "app.suz"),
        "app.suz/a.suz:2:26: expected u8, found bool [type.expected]"
    );
}

#[test]
fn generated_c_names_the_file_in_the_folder() {
    // 生成Cの `log` とパニックの位置の文字列は、構成ファイルのパスとする（[module.dir-codegen]）。
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            ("lib/guard.sif", "fn check(n: i32) -> i32\n"),
            (
                "lib/guard.suz/check.suz",
                "impl fn check(n: i32) -> i32 {\n    log info \"checking ${n}\"\n    if n > 3 { panic \"too big\" }\n    return n\n}\n",
            ),
            (
                "main.suz",
                "use lib/guard\nfn main() -> u8 { return guard.check(5) as u8 or 0 }\n",
            ),
        ],
    );
    let output = suz(&directory.0, &["emit-c", "main.suz", "-o", "out"]);
    assert!(output.status.success(), "{output:?}");
    let program = fs::read_to_string(directory.0.join("out/program.c")).unwrap();
    assert!(
        program.contains("suz_log_begin(SUZ_LOG_INFO, \"lib/guard.suz/check.suz\", 2)"),
        "{program}"
    );
    assert!(
        program.contains("suz_panic_begin(\"lib/guard.suz/check.suz\", 3, 16)"),
        "{program}"
    );
}

#[test]
fn folder_entry_runtime_names_do_not_depend_on_the_command_path() {
    // 分割エントリの `log` の位置は、コマンドに渡したパスの形によらず、フォルダの名前から書く。
    let directory = TemporaryDirectory::new();
    write_all(
        &directory.0,
        &[
            (
                "work/app.suz/a.suz",
                "fn main() -> u8 {\n    log info \"hi\"\n    return helper()\n}\n",
            ),
            ("work/app.suz/b.suz", "fn helper() -> u8 { return 0 }\n"),
        ],
    );
    let absolute = directory.0.join("work/app.suz");
    for (base, entry) in [
        ("work", "app.suz"),
        ("work", "./app.suz/"),
        (".", "work/app.suz"),
        (".", absolute.to_str().unwrap()),
    ] {
        let output = suz(&directory.0.join(base), &["run", entry]);
        assert_eq!(output.status.code(), Some(0), "{entry}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "info app.suz/a.suz:2: hi\n",
            "{entry}"
        );
    }
}
