//! `sealed struct` のフィールドを、宣言したモジュールの外から扱えないこと。
//! 主な対象規則: `[sealed.decl]`、`[sealed.self-module]`、`[sealed.allowed]`、`[sealed.hidden]`、
//! `[sealed.nested-cast]`。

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

const LIB_SIF: &str = "fnshape Probe(Voice) -> i32

sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }

fn voice(pitch: i32) -> Voice
fn probe(v: Voice, f: fn Probe) -> i32
fn Voice.+(other: Voice) -> Voice
";

const LIB_SUZ: &str = "impl fn voice(pitch: i32) -> Voice {
    return Voice { pitch: pitch }
}

impl fn probe(v: Voice, f: fn Probe) -> i32 {
    return f(v) + v.pitch
}

impl fn Voice.+(other: Voice) -> Voice {
    return Voice { pitch: self.pitch + other.pitch }
}
";

/// `lib` の `sealed struct Voice` を使う `main.suz`。`declarations` は関数の外、`body` は
/// `main` の本体に置く。
fn entry(declarations: &str, body: &str) -> String {
    format!(
        "use lib

struct Envelope {{
    voice: lib.Voice,
    gain: i32,
}}
{declarations}
fn main() -> u8 {{
{body}
    return 0
}}
"
    )
}

#[test]
fn operations_on_whole_values_are_allowed_outside_the_module() {
    let directory = TemporaryDirectory::new();
    write_all(&directory.0, &[("lib.sif", LIB_SIF), ("lib.suz", LIB_SUZ)]);
    // 外側の構造体のフィールドの全体の読み書き、外側の構造体の `with`、演算子メソッド、
    // クロージャへの受け渡し、型引数への適用、ポインタの先の全体の読み書き。
    let source = entry(
        "
fn first[T](a: T, b: T) -> T {
    return a
}
",
        "    var e = Envelope { voice: lib.DEFAULT, gain: 1 }
    e#voice = lib.voice(220)
    fix louder = e with { voice: e.voice + lib.DEFAULT, gain: 2 }
    fix chosen = first(louder.voice, e.voice)
    fix total = lib.probe(chosen, fn [](v: lib.Voice) -> i32 { return 1 })
    if total != 661 { return 1 }
    if chosen == e.voice { return 2 }
    fix p = new lib.DEFAULT
    #p = chosen
    if .p != chosen { return 3 }",
    );
    write_all(&directory.0, &[("main.suz", &source)]);
    assert_eq!(check(&directory.0, "main.suz"), "");
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn every_way_to_reach_a_field_is_rejected_outside_the_module() {
    let directory = TemporaryDirectory::new();
    write_all(&directory.0, &[("lib.sif", LIB_SIF), ("lib.suz", LIB_SUZ)]);
    let field = "fields of sealed struct 'lib.Voice' can be accessed only in the module that declares it [sealed.hidden]";
    let construct = "sealed struct 'lib.Voice' can be constructed only in the module that declares it [sealed.hidden]";
    let with = "sealed struct 'lib.Voice' can be updated by with only in the module that declares it [sealed.hidden]";
    let cases: &[(&str, &str, String)] = &[
        // 構築。外側の構造体のリテラルの中でも同じ。
        (
            "",
            "    fix e = Envelope { voice: lib.Voice { pitch: 1 }, gain: 1 }",
            format!("main.suz:9:31: {construct}"),
        ),
        // 外側の構造体のフィールドを経由した代入と `with`。
        (
            "",
            "    var e = Envelope { voice: lib.DEFAULT, gain: 1 }\n    e.voice#pitch = 2",
            format!("main.suz:10:5: {field}"),
        ),
        (
            "",
            "    fix e = Envelope { voice: lib.DEFAULT, gain: 1 }\n    fix v = e.voice with { pitch: 2 }",
            format!("main.suz:10:21: {with}"),
        ),
        // 配列の要素への複合代入。主位置は代入先の式の先頭。
        (
            "",
            "    fix voices = new #[lib.DEFAULT; 2]\n    voices.[0]#pitch += 1",
            format!("main.suz:10:5: {field}"),
        ),
        // 仮引数と戻り値を経由した参照。
        (
            "\nfn pitch_of(v: lib.Voice) -> i32 {\n    return v.pitch\n}\n",
            "",
            format!("main.suz:9:14: {field}"),
        ),
        ("", "    fix p = lib.voice(1).pitch", format!("main.suz:9:26: {field}")),
        // 参照とポインタを経由した参照と代入。
        (
            "\nfn write(v: mut lib.Voice) -> void {\n    v#pitch = 1\n}\n",
            "",
            format!("main.suz:9:5: {field}"),
        ),
        (
            "\nfn read(v: ref lib.Voice) -> i32 {\n    return v.pitch\n}\n",
            "",
            format!("main.suz:9:14: {field}"),
        ),
        (
            "",
            "    fix p = new lib.DEFAULT\n    p#pitch = 3",
            format!("main.suz:10:5: {field}"),
        ),
        (
            "",
            "    fix p = new lib.DEFAULT\n    fix n = (.p).pitch",
            format!("main.suz:10:18: {field}"),
        ),
        (
            "",
            "    fix p = new lib.Voice { pitch: 1 }",
            format!("main.suz:9:17: {construct}"),
        ),
        // クロージャの本体は、書いたモジュールの操作である。
        (
            "",
            "    fix n = lib.probe(lib.DEFAULT, fn [](v: lib.Voice) -> i32 { return v.pitch })",
            format!("main.suz:9:74: {field}"),
        ),
        // 条件と、失敗処理の代替値の中。
        (
            "",
            "    if lib.DEFAULT.pitch > 0 { return 1 }",
            format!("main.suz:9:20: {field}"),
        ),
        (
            "",
            "    fix n = \"x\" as i32 or lib.DEFAULT.pitch",
            format!("main.suz:9:39: {field}"),
        ),
        // 変換先そのものと、フィールドに含む場合の文面。
        (
            "",
            "    fix v = \"x\" as lib.Voice or lib.DEFAULT",
            "main.suz:9:17: sealed struct 'lib.Voice' can be converted from text only in the module that declares it [sealed.hidden]".into(),
        ),
        (
            "",
            "    fix s: symbol = \"x\"\n    fix e = s as Envelope or Envelope { voice: lib.DEFAULT, gain: 0 }",
            "main.suz:10:15: struct 'Envelope' contains sealed struct 'lib.Voice', which can be converted from symbol only in the module that declares it [sealed.nested-cast]".into(),
        ),
    ];
    for (declarations, body, expected) in cases {
        write_all(&directory.0, &[("main.suz", &entry(declarations, body))]);
        assert_eq!(
            &check(&directory.0, "main.suz"),
            expected,
            "{declarations}{body}"
        );
    }
}

#[test]
fn access_is_decided_by_the_module_of_the_position() {
    // エントリの `.sif` の `sealed struct` は、エントリの `.suz` では扱え、エントリを `use` した
    // モジュールでは扱えない。
    let directory = TemporaryDirectory::new();
    let guard =
        |body: &str| format!("use main\n\nimpl fn pass(t: main.Token) -> i32 {{\n{body}\n}}\n");
    write_all(
        &directory.0,
        &[
            (
                "main.sif",
                "sealed struct Token {\n    id: i32,\n}\n\nfn token() -> Token\n",
            ),
            (
                "main.suz",
                "use guard\n\nimpl fn token() -> Token {\n    return Token { id: 7 }\n}\n\nfn main() -> u8 {\n    fix t = token()\n    return (t.id + guard.pass(t)) as u8 or 0\n}\n",
            ),
            ("guard.sif", "use main\n\nfn pass(t: main.Token) -> i32\n"),
            (
                "guard.suz",
                &guard("    fix copy = t\n    if copy == t { return 5 }\n    return 0"),
            ),
        ],
    );
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(12), "{output:?}");
    write_all(&directory.0, &[("guard.suz", &guard("    return t.id"))]);
    assert_eq!(
        check(&directory.0, "main.suz"),
        "guard.suz:4:14: fields of sealed struct 'Token' can be accessed only in the module that declares it [sealed.hidden]"
    );
    // 2つのモジュールが、互いの `sealed struct` を値として持てるが、フィールドは扱えない。
    let directory = TemporaryDirectory::new();
    let wallet =
        |body: &str| format!("use bank\n\nimpl fn peek(w: Wallet) -> i32 {{\n{body}\n}}\n");
    write_all(
        &directory.0,
        &[
            (
                "bank.sif",
                "sealed struct Account {\n    balance: i32,\n}\n\nfn open(amount: i32) -> Account\nfn Account.total() -> i32\n",
            ),
            (
                "bank.suz/open.suz",
                "impl fn open(amount: i32) -> Account {\n    return Account { balance: amount }\n}\n",
            ),
            (
                "bank.suz/total.suz",
                "impl fn Account.total() -> i32 {\n    return self.balance\n}\n",
            ),
            (
                "wallet.sif",
                "use bank\n\nsealed struct Wallet {\n    account: bank.Account,\n}\n\nfn wallet(amount: i32) -> Wallet\nfn peek(w: Wallet) -> i32\n",
            ),
            (
                "wallet.suz",
                &format!(
                    "{}\nimpl fn wallet(amount: i32) -> Wallet {{\n    return Wallet {{ account: bank.open(amount) }}\n}}\n",
                    wallet("    return w.account.total()")
                ),
            ),
            (
                "main.suz",
                "use wallet\n\nfn main() -> u8 {\n    return wallet.peek(wallet.wallet(9)) as u8 or 0\n}\n",
            ),
        ],
    );
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(output.status.code(), Some(9), "{output:?}");
    // `wallet` は自分の `Wallet` のフィールドは読めるが、その先の `bank.Account` のフィールドは読めない。
    write_all(
        &directory.0,
        &[(
            "wallet.suz",
            &format!(
                "{}\nimpl fn wallet(amount: i32) -> Wallet {{\n    return Wallet {{ account: bank.open(amount) }}\n}}\n",
                wallet("    return w.account.balance")
            ),
        )],
    );
    assert_eq!(
        check(&directory.0, "main.suz"),
        "wallet.suz:4:22: fields of sealed struct 'bank.Account' can be accessed only in the module that declares it [sealed.hidden]"
    );
}

#[test]
fn sealed_is_only_written_before_a_struct_in_a_sif_file() {
    let main = "use lib\n\nfn main() -> u8 {\n    return 0\n}\n";
    let cases: &[(&[(&str, &str)], &str)] = &[
        // `sealed` と `struct` の間の改行。
        (
            &[("lib.sif", "sealed\nstruct Voice {\n    pitch: i32,\n}\n")],
            "lib.sif:1:7: sealed must be followed by a struct declaration [sealed.decl]",
        ),
        (
            &[(
                "lib.sif",
                "sealed sealed struct Voice {\n    pitch: i32,\n}\n",
            )],
            "lib.sif:1:8: sealed must be followed by a struct declaration [sealed.decl]",
        ),
        (
            &[("lib.sif", "sealed fn zero() -> u8\n")],
            "lib.sif:1:8: sealed must be followed by a struct declaration [sealed.decl]",
        ),
        // 要求は `sealed` の前に書く。
        (
            &[(
                "lib.sif",
                "sealed @needs T: ${}\nstruct Box[T] {\n    value: T,\n}\n",
            )],
            "lib.sif:1:8: sealed must be followed by a struct declaration [sealed.decl]",
        ),
        // 分割フォルダの `.suz/` の構成ファイル。
        (
            &[
                ("lib.sif", "fix LIMIT: i32 = 1\n"),
                (
                    "lib.suz/a.suz",
                    "sealed struct Voice {\n    pitch: i32,\n}\n",
                ),
            ],
            "lib.suz/a.suz:1:1: a sealed struct must be declared in a .sif file [sealed.decl]",
        ),
        // `sealed struct` にも、通常の構造体の宣言の規則を適用する。
        (
            &[("lib.sif", "sealed struct Voice {\n}\n")],
            "lib.sif:1:15: struct requires at least one field [struct.nonempty]",
        ),
        (
            &[("lib.sif", "sealed struct voice {\n    pitch: i32,\n}\n")],
            "lib.sif:1:15: invalid name 'voice': type names must start with an uppercase letter, contain only letters and digits, include a lowercase letter, and have no adjacent uppercase letters [name.type]",
        ),
        (
            &[("lib.sif", "sealed struct Voice {\n    next: Voice,\n}\n")],
            "lib.sif:1:15: struct contains itself by value [struct.recursion]",
        ),
    ];
    for (files, expected) in cases {
        let directory = TemporaryDirectory::new();
        write_all(&directory.0, files);
        write_all(&directory.0, &[("main.suz", main)]);
        assert_eq!(&check(&directory.0, "main.suz"), expected, "{files:?}");
    }
    // `sealed` はキーワードで、名前には使えない。関数の中にも宣言できない。
    for (source, expected) in [
        (
            "fn main() -> u8 {\n    fix sealed = 1\n    return 0\n}\n",
            "main.suz:2:9: expected a non-reserved identifier [src.ident]",
        ),
        (
            "fn main() -> u8 {\n    sealed struct Local {\n        x: i32,\n    }\n    return 0\n}\n",
            "main.suz:2:5: functions and types must be declared at top level [decl.location]",
        ),
        (
            "extern \"math.h\" {\n    sealed struct div_t { quot: _int, rem: _int }\n}\n\nfn main() -> u8 {\n    return 0\n}\n",
            "main.suz:2:5: expected 'fn' [syntax.grammar]",
        ),
    ] {
        let directory = TemporaryDirectory::new();
        write_all(&directory.0, &[("main.suz", source)]);
        assert_eq!(check(&directory.0, "main.suz"), expected, "{source}");
    }
}
