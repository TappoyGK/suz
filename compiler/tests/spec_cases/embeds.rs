//! `embed_text`・`embed_bytes` のファイル解決・内容の保持・出力の自己完結・出力保護。
//! 主な対象規則: `[embed.path]`、`[embed.text]`、`[embed.limit]`、`[tool.embed]`、`[runtime.embed]`。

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

fn write(directory: &Path, name: &str, bytes: &[u8]) {
    let path = directory.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

const RAW: &[u8] = b"\xef\xbb\xbfA\x00\r\n\xff";
const TEMPLATE: &[u8] = b"\xef\xbb\xbf${name}\r\n\x00x\n";

#[test]
fn embedded_contents_are_kept_byte_for_byte() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "assets/raw.bin", RAW);
    write(&directory.0, "assets/template.txt", TEMPLATE);
    write(&directory.0, "assets/empty", b"");
    write(
        &directory.0,
        "src/main.suz",
        br#"fix RAW = embed_bytes "../assets/raw.bin"
fix TEXT: text = embed_text "../assets/template.txt"

fn sum(bytes: .[u8]) -> i64 {
    var total = 0
    for b in bytes {
        total += b as i64
    }
    return total
}

fn main() -> u8 {
    fix empty_text: text = embed_text "../assets/empty"
    fix empty_bytes = embed_bytes "../assets/empty"
    fix same = embed_bytes "../assets/template.txt"
    log info "${len RAW} ${sum(RAW)} ${RAW.[0]} ${RAW.[7]}"
    log info "${len TEXT} ${len same} ${sum(same)} ${TEXT.[1] or \z}"
    log info "[${empty_text}] ${len empty_text} ${len empty_bytes}"
    return RAW.[3]
}
"#,
    );
    // パスにディレクトリ要素がない形を許さないため、`..` を含むソースは拒否される。
    let rejected = suz(&directory.0, &["check", "src/main.suz"]);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("[embed.path]"));
    let source = fs::read_to_string(directory.0.join("src/main.suz"))
        .unwrap()
        .replace("../assets/", "assets/");
    write(&directory.0, "main.suz", source.as_bytes());
    let result = suz(&directory.0, &["run", "main.suz"]);
    assert_eq!(result.status.code(), Some(65), "{result:?}");
    let expected_sum: u64 = RAW.iter().map(|&b| u64::from(b)).sum();
    let template_sum: u64 = TEMPLATE.iter().map(|&b| u64::from(b)).sum();
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        format!(
            "info main.suz:16: 8 {expected_sum} 239 255\ninfo main.suz:17: 13 15 {template_sum} $\ninfo main.suz:18: [] 0 0\n"
        )
    );
}

#[test]
fn files_are_resolved_before_checking_every_function() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "assets/raw.bin", RAW);
    write(&directory.0, "assets/Upper.txt", b"x");
    fs::create_dir_all(directory.0.join("assets/folder")).unwrap();
    std::os::unix::fs::symlink("missing.bin", directory.0.join("assets/broken")).unwrap();
    std::os::unix::fs::symlink("loop", directory.0.join("assets/loop")).unwrap();
    std::os::unix::fs::symlink("raw.bin", directory.0.join("assets/link")).unwrap();
    let fifo = std::ffi::CString::new(
        directory
            .0
            .join("assets/fifo")
            .as_os_str()
            .as_encoded_bytes(),
    )
    .unwrap();
    // SAFETY: 終端のあるパスを渡し、作成したFIFOは読み取らずに検査する。
    assert_eq!(unsafe { mkfifo(fifo.as_ptr(), 0o600) }, 0);
    // 実際の内容を読まずに、大きさの情報で上限を超えることが分かるファイル。
    fs::File::create(directory.0.join("assets/huge"))
        .unwrap()
        .set_len(1 << 31)
        .unwrap();
    let cases: &[(&str, &str)] = &[
        (
            "fix T: text = embed_text \"assets/raw.bin\"",
            "[embed.text]",
        ),
        ("fix T = embed_bytes \"assets/upper.txt\"", "[embed.file]"),
        ("fix T = embed_bytes \"ASSETS/Upper.txt\"", "[embed.file]"),
        ("fix T = embed_bytes \"assets/none\"", "[embed.file]"),
        ("fix T = embed_bytes \"assets/folder\"", "[embed.file]"),
        ("fix T = embed_bytes \"assets/broken\"", "[embed.file]"),
        ("fix T = embed_bytes \"assets/loop\"", "[embed.file]"),
        ("fix T = embed_bytes \"assets/fifo\"", "[embed.file]"),
        ("fix T = embed_bytes \"assets/huge\"", "[embed.limit]"),
        ("fix T = embed_bytes \"/etc/hosts\"", "[embed.path]"),
        ("fix T = embed_bytes \"assets/./raw.bin\"", "[embed.path]"),
        ("fix T = embed_bytes \"assets//raw.bin\"", "[embed.path]"),
        ("fix T = embed_bytes \"assets\\\\raw.bin\"", "[embed.path]"),
        ("fix T = embed_bytes \"\"", "[embed.path]"),
        (
            "fn unused() -> i64 {\n    if false {\n        return len embed_bytes \"assets/none\"\n    }\n    return 0\n}",
            "[embed.file]",
        ),
        (
            "fix T = embed_bytes \"assets/raw.bin\"\nfix X = T.[8]",
            "[array.constant-index]",
        ),
    ];
    for (declaration, rule) in cases {
        write(
            &directory.0,
            "input.suz",
            format!("{declaration}\n\nfn main() -> u8 {{\n    return 0\n}}\n").as_bytes(),
        );
        // `check` はClangを使わない。
        let mut command = Command::new(env!("CARGO_BIN_EXE_suz"));
        let result = command
            .current_dir(&directory.0)
            .env("PATH", "")
            .args(["check", "input.suz"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{declaration}: {stderr}");
        assert!(stderr.contains(rule), "{declaration}: {stderr}");
    }
    write(
        &directory.0,
        "input.suz",
        b"fix T = embed_bytes \"assets/link\"\nfix U: text = embed_text \"assets/Upper.txt\"\n\nfn main() -> u8 {\n    return T.[3] + (len U as u8 or 0)\n}\n",
    );
    let result = suz(&directory.0, &["run", "input.suz"]);
    assert_eq!(result.status.code(), Some(66), "{result:?}");
}

unsafe extern "C" {
    fn mkfifo(path: *const std::ffi::c_char, mode: u16) -> i32;
}

#[test]
fn compiler_api_requires_a_base_directory_for_embeds() {
    let source = b"fix T = embed_bytes \"data.bin\"\n\nfn main() -> u8 {\n    return 0\n}\n";
    let error = suz::check_source(source, suz::ArithmeticMode::Default).unwrap_err();
    assert_eq!(error.rule(), "embed.base", "{error}");
    assert_eq!((error.line, error.column), (1, 9));
    let directory = TemporaryDirectory::new();
    write(&directory.0, "data.bin", b"\x07");
    let compiled = suz::compile_in(
        source,
        "input.suz",
        &suz::CompilationOptions::default(),
        Some(&directory.0),
    )
    .unwrap();
    assert_eq!(compiled.embedded_files.len(), 1);
    assert!(compiled.embedded_files[0].path.starts_with("embed/"));
    assert_eq!(compiled.embedded_files[0].bytes(), b"\x07");
}

#[test]
fn one_compilation_reads_each_file_once_and_shares_the_bytes() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "data.txt", b"same");
    std::os::unix::fs::symlink("data.txt", directory.0.join("alias")).unwrap();
    write(
        &directory.0,
        "input.suz",
        b"fix A: text = embed_text \"data.txt\"\nfix B = embed_bytes \"alias\"\nfix C = embed_bytes \"data.txt\"\n\nfn main() -> u8 {\n    return B.[0] - C.[0] + (len A as u8 or 0)\n}\n",
    );
    let result = suz(&directory.0, &["emit-c", "input.suz", "-o", "out"]);
    assert!(result.status.success(), "{result:?}");
    let names: Vec<_> = fs::read_dir(directory.0.join("out/embed"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1);
}

#[test]
fn emitted_directory_builds_without_the_original_files() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "assets/data.bin", b"\x01\x02\x03");
    write(&directory.0, "assets/empty", b"");
    write(
        &directory.0,
        "input.suz",
        b"fix DATA = embed_bytes \"assets/data.bin\"\nfix EMPTY: text = embed_text \"assets/empty\"\n\nfn main() -> u8 {\n    log info \"[${EMPTY}]\"\n    return DATA.[0] + DATA.[2]\n}\n",
    );
    let result = suz(&directory.0, &["emit-c", "input.suz", "-o", "out"]);
    assert!(result.status.success(), "{result:?}");
    fs::rename(directory.0.join("assets"), directory.0.join("moved")).unwrap();
    let moved = directory.0.join("out-moved");
    fs::rename(directory.0.join("out"), &moved).unwrap();
    let built = Command::new(moved.join("scripts/build-c.sh"))
        .current_dir(&moved)
        .args(["program.c", "-o", "program"])
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let result = Command::new(moved.join("program")).output().unwrap();
    assert_eq!(result.status.code(), Some(4), "{result:?}");
    assert_eq!(result.stderr, b"info input.suz:5: []\n");
    // 次のコンパイルは、大きさが同じでも変更後の内容を読み直す。
    fs::rename(directory.0.join("moved"), directory.0.join("assets")).unwrap();
    write(&directory.0, "assets/data.bin", b"\x05\x02\x06");
    let result = suz(&directory.0, &["run", "input.suz"]);
    assert_eq!(result.status.code(), Some(11), "{result:?}");
    // 範囲内だった定数添字も、ファイルが短くなると検査で拒否する。
    write(&directory.0, "assets/data.bin", b"\x05\x02");
    let result = suz(&directory.0, &["check", "input.suz"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("[array.constant-index]"));
}

#[test]
fn build_does_not_overwrite_embedded_sources() {
    let directory = TemporaryDirectory::new();
    write(&directory.0, "data.bin", b"\x07");
    fs::hard_link(directory.0.join("data.bin"), directory.0.join("alias")).unwrap();
    write(
        &directory.0,
        "input.suz",
        b"fix DATA = embed_bytes \"data.bin\"\n\nfn main() -> u8 {\n    return DATA.[0]\n}\n",
    );
    for target in ["data.bin", "alias"] {
        let result = suz(
            &directory.0,
            &["build", "input.suz", "-o", target, "--force"],
        );
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("[tool.output]"));
        assert_eq!(fs::read(directory.0.join(target)).unwrap(), b"\x07");
    }
}

/// 定数の`text`の内容は、使った回数によらず生成Cに1回だけ置く。
/// 埋め込みだけのテンプレートは、埋め込みの配列を指す。
#[test]
fn constant_text_contents_are_emitted_once() {
    let directory = TemporaryDirectory::new();
    let content = "q".repeat(1000);
    write(&directory.0, "data.txt", content.as_bytes());
    let mut source = format!(
        "fix T: text = \"{content}\"\nfix E: text = embed_text \"data.txt\"\n\nfn main() -> u8 {{\n    var s: i64 = 0\n"
    );
    for _ in 0..20 {
        source.push_str("    s = s + len T + len \"<${T}>\" + len \"${E}\" + len \"x${E}\"\n");
    }
    source.push_str("    if s == 20 * (1000 + 1002 + 1000 + 1001) { return 0 }\n    return 1\n}\n");
    write(&directory.0, "main.suz", source.as_bytes());
    let output = suz(&directory.0, &["emit-c", "main.suz", "-o", "out"]);
    assert!(output.status.success(), "{output:?}");
    let c = fs::read_to_string(directory.0.join("out/program.c")).unwrap();
    for (needle, count) in [
        (format!("\"{content}\""), 1),
        (format!("\"<{content}>\""), 1),
        (format!("\"x{content}\""), 1),
    ] {
        assert_eq!(c.matches(&needle).count(), count, "{}", &needle[..12]);
    }
    // `"${E}"`は内容の複製を置かない。
    assert_eq!(c.matches(&content).count(), 3);
    let output = suz(&directory.0, &["run", "main.suz"]);
    assert!(output.status.success(), "{output:?}");
}
