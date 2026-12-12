use crate::{integer_bounds::INTEGER_BOUNDS, support::batch::Batch, test_util::TemporaryDirectory};
use std::{fs, process::Command};

#[test]
fn missing_output_bodies_keep_the_statement_diagnostic() {
    for (prefix, rule) in [("log info", "log.syntax"), ("panic", "panic.stmt")] {
        for suffix in ["\nreturn 0\n}", "\n\nreturn 0\n}", "}", ""] {
            let source = format!("fn main() -> u8 {{\n    {prefix}{suffix}");
            let error = suz::compile(source.as_bytes()).unwrap_err();
            assert_eq!(error.rule(), rule, "{source}: {error}");
            assert_eq!((error.line, error.column), (2, 5 + prefix.len()));
        }
    }
}

#[test]
fn output_templates_omit_empty_literal_fragments_on_every_panic_path() {
    for statement in ["log info", "panic", "risky() or panic"] {
        for body in ["\"\"", "\"${n}\"", "\"${n}:${n}\""] {
            let source = format!(
                "error Err {{ Bad }}\nfn risky() -> u8 or Err {{ fail Err.Bad }}\nfn main() -> u8 {{ fix n: i64 = 5\n{statement} {body}\nreturn 0 }}"
            );
            let c = suz::compile(source.as_bytes()).unwrap();
            assert!(!c.contains("suz_log_text(\"\", 0)"), "{source}\n{c}");
            assert_eq!(
                c.matches("suz_log_i64(").count(),
                body.matches("${n}").count(),
                "{source}"
            );
            assert_eq!(
                c.contains("suz_log_text(\":\", 1)"),
                body.contains(':'),
                "{source}"
            );
        }
    }
}

#[test]
fn logs_preserve_integer_boundaries_boolean_values_and_utf8_bytes() {
    let mut source = String::from("fn main() -> u8 {\n");
    let mut expected = String::new();
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!(
            "{{\nfix low: {ty} = {min}\nfix high: {ty} = {max}\n"
        ));
        source.push_str(
            "fix yes = true\nfix no = false\nfix selected = ifexpr low < high { 7 } else { 9 }\n",
        );
        let line = source.lines().count() + 1;
        source.push_str("log info \"値=${low},${high}; ${yes}/${no}; ${selected}\"\n}\n");
        expected.push_str(&format!(
            "info values.suz:{line}: 値={min},{max}; true/false; 7\n"
        ));
    }
    let line = source.lines().count() + 1;
    source.push_str("log info \"`\\\"\\\\\\$\\t\\r\\n\"\nreturn 0\n}\n");
    expected.push_str(&format!("info values.suz:{line}: `\"\\$\t\r\n\n"));
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("values.c");
    fs::write(
        &path,
        suz::compile_with_source_name(
            source.as_bytes(),
            suz::ArithmeticMode::Default,
            "/some/path/values.suz",
        )
        .unwrap()
        .c,
    )
    .unwrap();
    let batch = Batch::build(&directory.0, &[(0, path)], 1).unwrap();
    let output = batch.run(0).unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, expected.as_bytes());
}

#[test]
fn templates_validate_syntax_escapes_and_embedded_expressions() {
    for (body, rule) in [
        ("log info \"${}\"", "symbol.interpolation"),
        ("log info \"${1 2}\"", "symbol.interpolation"),
        ("log info \"bad\\q\"", "symbol.escape"),
        ("log info \"bad\\`\"", "symbol.escape"),
        ("log info `old`", "syntax.grammar"),
        ("log info \"first\nsecond\"", "symbol.template-line"),
        ("log info \"${1 // comment}\"", "symbol.template-line"),
        ("log off \"text\"", "log.level"),
        ("log info 1", "type.expected"),
        (
            "fix n: u16 = 2\nlog info \"${n as u8 or return 1}\"",
            "expr.or-return-position",
        ),
        ("log info \"a\" log info \"b\"", "src.statement-end"),
    ] {
        let source = format!("fn main() -> u8 {{\n{body}\nreturn 0\n}}\n");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(
            error.kind,
            suz::ErrorKind::InvalidSource,
            "{source}: {error:?}"
        );
        assert!(error.message().contains(rule), "{source}: {error:?}");
    }
}

#[test]
fn runtime_keeps_log_fragments_atomic_across_threads() {
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("atomic.c");
    fs::write(
        &path,
        r#"#include "suz_runtime.h"
#include "suz_env.h"
#include <assert.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
/* 1件の出力は、接頭辞・本文・改行をまとめた断片で渡される。容量を超える出力も、
   ほかの出力と混ぜず、各断片をUTF-8の文字境界で分けて渡す（[runtime.log-fragments]）。 */
enum { WRITERS = 5, RECORDS = 60, CAPACITY = 16384 };
static _Thread_local int writer;
static _Thread_local char expected[CAPACITY], actual[CAPACITY];
static _Thread_local size_t expected_length, actual_length;
static atomic_int owner;
static atomic_int lines;
static atomic_int calls;
static const suz_log_level levels[] = { SUZ_LOG_DEBUG, SUZ_LOG_INFO, SUZ_LOG_WARN, SUZ_LOG_ERROR, SUZ_LOG_IGNORE };
static const char *names[] = { "debug", "info", "warn", "error", "ignore" };
static void check_utf8(const unsigned char *text, size_t len) {
    for (size_t i = 0; i < len;) {
        size_t width = text[i] < 0x80 ? 1 : text[i] >= 0xf0 ? 4 : text[i] >= 0xe0 ? 3 : 2;
        assert((text[i] & 0xc0) != 0x80 && i + width <= len);
        for (size_t j = 1; j < width; ++j) assert((text[i + j] & 0xc0) == 0x80);
        i += width;
    }
}
void suz_env_log(suz_log_level level, const char *text, size_t len) {
    assert(level == levels[writer - 1] && len != 0);
    check_utf8((const unsigned char *)text, len);
    int free = 0;
    if (actual_length == 0) assert(atomic_compare_exchange_strong(&owner, &free, writer));
    assert(atomic_load(&owner) == writer);
    assert(actual_length + len <= CAPACITY);
    memcpy(actual + actual_length, text, len);
    actual_length += len;
    atomic_fetch_add(&calls, 1);
    if (text[len - 1] == '\n') {
        assert(actual_length == expected_length && memcmp(actual, expected, actual_length) == 0);
        actual_length = 0;
        atomic_fetch_add(&lines, 1);
        atomic_store(&owner, 0);
    }
}
_Noreturn void suz_env_panic(void) { abort(); }
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static void acquire(suz_shared_lock lock) { assert(lock == SUZ_SHARED_OUTPUT); pthread_mutex_lock(&mutex); }
static void release(suz_shared_lock lock) { assert(lock == SUZ_SHARED_OUTPUT); pthread_mutex_unlock(&mutex); }
static void append(const char *text, size_t len) {
    memcpy(expected + expected_length, text, len);
    expected_length += len;
}
static void *work(void *arg) {
    writer = *(int *)arg;
    /* 2・3・4バイトの文字を並べ、ASCIIの長さを変えて、容量の境界が文字のあらゆる位置に来るようにする。 */
    static const char wide[] = "\xc3\xa9\xe2\x82\xac\xf0\x9f\x98\x80";
    for (int i = 0; i < RECORDS; ++i) {
        size_t ascii = (size_t)(i * 37 + writer) % 64;
        int repeat = i % 3 == 0 ? 1 : 700;
        char number[32];
        expected_length = 0;
        append(names[writer - 1], strlen(names[writer - 1]));
        append(" thread.suz:1: ", 15);
        snprintf(number, sizeof(number), "-%d", i);
        append(number, i == 0 ? 1 : strlen(number));
        if (i == 0) expected[expected_length - 1] = '0';
        append("true1.25-2.5", 12);
        for (size_t j = 0; j < ascii; ++j) append("x", 1);
        for (int j = 0; j < repeat; ++j) append(wide, sizeof(wide) - 1);
        append("\n", 1);
        suz_log_begin(levels[writer - 1], "thread.suz", 1);
        suz_log_i64(-i);
        suz_log_bool(true);
        suz_log_f32(1.25f);
        suz_log_f64(-2.5);
        for (size_t j = 0; j < ascii; ++j) suz_log_text("x", 1);
        for (int j = 0; j < repeat; ++j) suz_log_text(wide, sizeof(wide) - 1);
        suz_log_end();
    }
    return NULL;
}
int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1) {
        /* ワーカーの起動後の経路。組み立てはスレッドごとに行い、ロックは渡すときだけ取る。 */
        suz_shared_acquire = acquire;
        suz_shared_release = release;
        atomic_store(&suz_threaded, true);
    }
    pthread_t threads[WRITERS];
    int writers[] = {1, 2, 3, 4, 5};
    for (int i = 0; i < WRITERS; ++i) assert(pthread_create(&threads[i], NULL, work, &writers[i]) == 0);
    for (int i = 0; i < WRITERS; ++i) assert(pthread_join(threads[i], NULL) == 0);
    assert(atomic_load(&lines) == WRITERS * RECORDS);
    /* 容量に収まる出力（3件に1件）は1回で渡し、収まらない出力だけを分ける。 */
    assert(atomic_load(&calls) < WRITERS * RECORDS * 3);
    return 0;
}
"#,
    )
    .unwrap();
    let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime");
    let executable = directory.0.join("atomic");
    let mut command = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    super::support::float_runtime::link(&mut command, &runtime);
    let built = command
        .args(["-std=c23", "-Wall", "-Wextra", "-Werror", "-pthread"])
        .arg("-I")
        .arg(&runtime)
        .arg(&path)
        .arg(runtime.join("suz_runtime.c"))
        .arg("-lm")
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for args in [vec![], vec!["threaded"]] {
        let output = Command::new(&executable).args(&args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }
}

#[test]
fn output_interpolations_allow_names_fields_and_captures() {
    let source = r#"
struct Position { x: u8 }
struct Player { pos: Position }
enum State: u8 { Ready }
error Problem { Missing }
fix CONSTANT = 6
fnshape Show() -> void
fn invoke(f: fn Show) -> void { f() }
fn show(parameter: u8) -> void {
    fix debug = 1
    var info: u8 = 2
    info = 3
    fix warn = Player { pos: Position { x: 4 } }
    log debug "${debug} ${info} ${warn.pos.x} ${parameter}"
    log info "${CONSTANT} ${State.Ready} ${Problem.Missing}"
    for i in 0..<1 { log warn "${i}" }
    invoke(fn [debug, var info]() -> void { log error "${debug} ${info}" })
    log info "continued"
}
fn main() -> u8 {
    show(5)
    return 0
}
"#;
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("levels.c");
    let options = suz::CompilationOptions {
        log_level: suz::LogLevel::Debug,
        ..suz::CompilationOptions::default()
    };
    fs::write(
        &path,
        suz::compile_with_options(source.as_bytes(), "levels.suz", &options)
            .unwrap()
            .c,
    )
    .unwrap();
    let output = Batch::build(&directory.0, &[(0, path)], 1)
        .unwrap()
        .run(0)
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("debug levels.suz:14: 1 3 4 5\n"),
        "{stderr}"
    );
    assert!(stderr.contains(": 6 Ready Missing\n"), "{stderr}");
    assert!(stderr.contains("warn levels.suz:16: 0\n"), "{stderr}");
    assert!(stderr.contains("error levels.suz:17: 1 3\n"), "{stderr}");
    assert!(stderr.ends_with(": continued\n"), "{stderr}");
}

#[test]
fn output_interpolations_accept_computation_for_logs_and_both_panic_forms() {
    let declarations = "error Err { Bad }\nstruct Point { x: u8 }\nfn Point.read() -> u8 { return self.x }\nfn Point.+(other: Point) -> u8 { return self.x + other.x }\nfnshape Action() -> u8\nfn call(f: fn Action) -> u8 { return f() }\nfn read() -> u8 { return 1 }\nfn risky() -> u8 or Err { fail Err.Bad }\n";
    for expression in [
        "read()",
        "point.read()",
        "point + point",
        "f()",
        "call(fn []() -> u8 { return 1 })",
        "n + 1",
        "n == 1",
        "true && false",
        "not true",
        "n as u16",
        "n as% u8",
        "message.[0:1] or \"\"",
        "message.[0] or \\?",
        "len message",
        "\"nested\"",
        "ifexpr true { 1 } else { 2 }",
        "matchexpr n { _ => 1 }",
        "expr { 1 }",
        "1",
        "true",
        "(n)",
    ] {
        for output in [
            "log debug",
            "log info",
            "log warn",
            "log error",
            "panic",
            "risky() or panic",
        ] {
            let source = format!(
                "{declarations}fn main() -> u8 {{ fix n = 1\nfix message: symbol = \"x\"\nfix point = Point {{ x: 1 }}\nfix f: static fn Action = fn read\n{output} \"${{{expression}}}\"\nreturn 0 }}"
            );
            suz::compile(source.as_bytes()).unwrap_or_else(|error| panic!("{source}\n{error}"));
        }
    }
    // 通常のsymbolテンプレートは、計算した値を整形する用途を引き続き持つ。
    let source = format!(
        "{declarations}fn main() -> u8 {{ fix message: symbol = \"${{read() + 2}}\"\nlog info \"${{message}}\"\nreturn 0 }}"
    );
    let output = crate::test_util::compile_and_run_c23(&source, "symbol.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).ends_with(": 3\n"));
}

#[test]
fn c_string_trigraph_sequences_preserve_output_bytes() {
    // Cの三文字表記9種類を、同じ変換を使う各出力経路で確認する。
    let text = "日本語 ??= ??( ??) ??/ ??' ??< ??> ??! ??-";
    let source = format!(
        "error Err {{ Bad }}\nfn send() -> void or Err {{ fail Err.Bad }}\nfn main() -> u8 {{\nsend() or ignore [{text}]\nfix value = \"{text}\"\nlog info \"${{value}}\"\nlog info \"{text}\"\npanic \"{text}\"\n}}"
    );
    let c = suz::compile_with_options(
        source.as_bytes(),
        "trigraph.suz",
        &suz::CompilationOptions {
            log_ignore: true,
            ..Default::default()
        },
    )
    .unwrap()
    .c;
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("trigraph.c");
    fs::write(&path, c).unwrap();
    let batch = Batch::build(&directory.0, &[(0, path)], 1).unwrap();
    let output = batch.run(0).unwrap();
    assert_eq!(output.status.code(), Some(101), "{output:?}");
    assert_eq!(output.stderr, format!(
        "ignore trigraph.suz:4: {text}\ninfo trigraph.suz:6: {text}\ninfo trigraph.suz:7: {text}\npanic trigraph.suz:8:1: {text}\n"
    ).as_bytes());
}

#[test]
fn migrated_log_escape_error_derivatives() {
    let error = suz::compile(
        r##"fn main() -> u8 {
    log info "invalid: \`"
    return 0
}
"##
        .as_bytes(),
    )
    .unwrap_err();
    assert_eq!(
        error.kind,
        suz::ErrorKind::InvalidSource,
        "log-015: {error}"
    );
    assert_eq!(error.rule(), "symbol.escape", "log-015: {error}");
    assert_eq!((error.line, error.column), (2, 24), "log-015: {error}");
}

fn run_display(source: &str) -> std::process::Output {
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("display.suz");
    fs::write(&path, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_suz"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap()
}

#[test]
fn panic_paths_display_arrays_and_structs() {
    let prelude =
        "struct Pt { x: i32 }\nerror Err { Bad }\nfn risky() -> i32 or Err { fail Err.Bad }\n";
    for (body, expected) in [
        (
            "panic \"p=${Pt { x: 4 }} a=${.[1, 2]}\"",
            "p=Pt { x: 4 } a=.[1, 2]",
        ),
        (
            "fix v = risky() or panic \"p=${Pt { x: 5 }}\"",
            "p=Pt { x: 5 }",
        ),
    ] {
        let source = format!("{prelude}fn main() -> u8 {{\n{body}\nreturn 0\n}}");
        let output = run_display(&source);
        assert_eq!(output.status.code(), Some(101), "{source}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{source}: {stderr}");
    }
}

#[test]
fn log_display_writes_fragments_without_building_the_body() {
    // ログでは表示関数が断片を直接書き出し、本文全体のための作業バッファを作らない。
    let c = suz::compile(
        b"struct Pt { x: i32, name: text }\nfn main() -> u8 {\nfix p = Pt { x: 1, name: \"a\" }\nlog info \"${p} ${.[1, 2]}\"\nreturn 0\n}",
    )
    .unwrap();
    assert!(c.contains("suz_display_to_log"), "{c}");
    let start = c.find("static inline uint8_t suz_fn_0(void) {").unwrap();
    let main = &c[start..start + c[start..].find("\n}\n").unwrap()];
    assert!(!main.contains("suz_text_buffer"), "{main}");
}

#[test]
fn values_that_cannot_be_displayed_are_rejected_at_the_interpolation() {
    for (declarations, value, note) in [
        (
            "struct Holder { f: static fn Act }\nfnshape Act() -> void",
            "Holder { f: fn idle }",
            Some("Holder.f"),
        ),
        (
            "struct Holder { n: _int }",
            "Holder { n: 1 }",
            Some("Holder.n"),
        ),
        (
            "struct Holder { n: i32 }",
            "new .[new Holder { n: 1 }]",
            None,
        ),
        (
            "struct Tree { kids: .[Branch]? }\nstruct Branch { tree: Tree }",
            "Tree { kids: nil }",
            Some("Branch.tree"),
        ),
    ] {
        let source = format!(
            "{declarations}\nfn idle() -> void {{}}\nfn main() -> u8 {{\narena {{\nfix v = {value}\nlog info \"${{v}}\"\n}}\nreturn 0\n}}"
        );
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "symbol.interpolation", "{source}: {error}");
        let column = source
            .lines()
            .nth(error.line - 1)
            .unwrap()
            .find("${v}")
            .unwrap()
            + 3;
        assert_eq!(error.column, column, "{source}: {error}");
        match note {
            Some(note) => assert!(error.related[0].to_string().contains(note), "{error}"),
            None => assert!(error.related.is_empty(), "{error}"),
        }
    }
    // 型引数を適用した有限の入れ子は、同じ型へ戻らない。
    suz::compile(
        b"struct Box[T] { value: T }\nfn main() -> u8 {\nfix b = Box[Box[Box[i32]]] { value: Box[Box[i32]] { value: Box[i32] { value: 1 } } }\nlog info \"${b}\"\nreturn 0\n}",
    )
    .unwrap();
}

#[test]
fn display_requirements_are_checked_even_when_logs_are_filtered_out() {
    // [generic.operations] 除外されるログ・呼び出さない関数・実行されない分岐でも、
    // 表示可能性の要求を定義の時点で検査する。
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("filtered.suz");
    fs::write(
        &path,
        "fn show[T](x: T) -> void {\n    if false { log debug \"x = ${x}\" }\n}\nfn main() -> u8 { return 0 }\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .args(["run", "--log-level", "off"])
        .arg(&path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("filtered.suz:2:33: operation '${}' on type parameter T requires a matching @needs declaration [generic.operations]"),
        "{stderr}"
    );
    assert!(
        stderr.contains("filtered.suz:1:9: type parameter declared here"),
        "{stderr}"
    );
}

#[test]
fn display_check_visits_each_nested_type_once() {
    // 同じ型のフィールドを3つずつ40段重ねる。型ごとに一度だけたどれば、すぐに終わる。
    let mut source = String::from("struct Sa0 { a: i32 }\n");
    for depth in 1..=40 {
        let previous = depth - 1;
        source.push_str(&format!(
            "struct Sa{depth} {{ a: Sa{previous}, b: Sa{previous}, c: Sa{previous} }}\n"
        ));
    }
    source.push_str(
        "fn show(x: Sa40) -> void { log debug \"${x}\" }\nfn main() -> u8 { return 0 }\n",
    );
    // C生成は対象にしない。検査だけを実行する。
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("deep.suz");
    fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .arg("check")
        .arg(&path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
