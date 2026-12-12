//! つまみ `knob T`（[knob.ops]・[runtime.knob]）を、別のスレッドから読む並行の実行と、
//! ThreadSanitizer・生成コードの命令で検査する。
use crate::test_util::TemporaryDirectory;
use std::fs;

const HEADER: &str = r#"#include <pthread.h>
#include <stdint.h>
static void (*suz_test_callback)(void *);
static void *suz_test_userdata;
static pthread_t suz_test_thread;
static void *suz_test_loop(void *argument) {
    (void)argument;
    for (int32_t i = 0; i < 200000; ++i) suz_test_callback(suz_test_userdata);
    return 0;
}
static inline void start_reader(void (*callback)(void *), void *userdata) {
    suz_test_callback = callback;
    suz_test_userdata = userdata;
    pthread_create(&suz_test_thread, 0, suz_test_loop, 0);
}
static inline void join_reader(void) { pthread_join(suz_test_thread, 0); }
"#;

const SOURCE: &str = r#"fnshape Tick(*void?) -> void
extern "k.h" {
    fn start_reader(callback: interrupt fn Tick, userdata: *void) -> void
    fn join_reader() -> void
}
struct Pair { a: i64, b: i64, name: symbol }
struct Shared {
    pair: knob Pair,
    last: atomic i64,
    broken: atomic bool,
    level: atomic f64,
}
interrupt fn reader(userdata: *void?) -> void {
    trusted {
        fix shared = userdata as mut Shared or return
        fix value = shared.pair#latest()
        if value.a != value.b || value.a < shared.last.load() || shared.level.load() < 0.0 {
            shared.broken#store(true)
        }
        shared.last#store(value.a)
    }
}
fn main() -> u8 {
    arena {
        fix shared = new Shared {
            pair: knob Pair { a: 0, b: 0, name: "start" },
            last: atomic 0,
            broken: atomic false,
            level: atomic 0.0,
        }
        trusted {
            start_reader(fn reader, shared)
            for i in 1..=200000 {
                shared.pair#set(Pair { a: i, b: i, name: "step" })
                shared.level#store(i as f64)
            }
            join_reader()
        }
        if shared.broken.load() {
            return 1
        }
        log info "${shared.pair#latest().a}"
    }
    return 0
}
"#;

fn prepare() -> TemporaryDirectory {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("k.h"), HEADER).unwrap();
    fs::write(directory.0.join("main.suz"), SOURCE).unwrap();
    directory
}

/// 書き手が高速に続けて公開し、別のスレッドの読み手が毎回取り込む。読み手は、フィールドが
/// そろった値だけを見て、以前に返した値より古い値へ戻らない。
#[test]
fn knob_values_stay_consistent_across_threads() {
    let directory = prepare();
    for optimization in ["-O0", "-O2"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_suz"))
            .current_dir(&directory.0)
            .args(["run", optimization, "main.suz", "--include-dir", "."])
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "info main.suz:42: 200000\n",
            "{optimization}"
        );
    }
}

/// 同じ実行を ThreadSanitizer で検査し、データ競合がないことを確かめる。
#[test]
fn knob_and_atomic_cells_have_no_data_race_under_thread_sanitizer() {
    let directory = prepare();
    let emitted = directory.0.join("out");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_suz"))
        .current_dir(&directory.0)
        .args(["emit-c", "main.suz", "-o"])
        .arg(&emitted)
        .args(["--include-dir", "."])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let compiler = directory.0.join("cc-tsan");
    fs::write(
        &compiler,
        "#!/bin/sh\nexec clang -fsanitize=thread \"$@\"\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&compiler).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&compiler, permissions).unwrap();
    let binary = directory.0.join("tsan");
    let output = std::process::Command::new("bash")
        .arg(emitted.join("scripts/build-c.sh"))
        .arg(emitted.join("program.c"))
        .arg("-o")
        .arg(&binary)
        .arg("-O2")
        .env("CC", &compiler)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = std::process::Command::new(&binary)
        .env("TSAN_OPTIONS", "halt_on_error=1")
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("ThreadSanitizer"), "{stderr}");
}

/// 公開と取り込みの交換は LSE の `swpal`、未読の印の読み出しは `ldapr`・`ldar` 系の単一命令になり、
/// LL/SC の再試行ループや外部関数の呼び出しが入らない（[runtime.knob]）。
#[test]
fn knob_operations_compile_to_single_lse_instructions() {
    let c = suz::compile(
        b"struct Pair { a: i64, b: i64 }\nstruct Holder { k: knob Pair }\nfn main() -> u8 {\n    arena {\n        fix h = new Holder { k: knob Pair { a: 1, b: 2 } }\n        h.k#set(Pair { a: 3, b: 4 })\n        fix v = h.k#latest()\n    }\n    return 0\n}\n",
    )
    .unwrap();
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("knob.c");
    fs::write(&path, c).unwrap();
    for optimization in ["-O0", "-O2"] {
        let output =
            std::process::Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
                .args(["-std=c23", optimization, "-S", "-I"])
                .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime"))
                .arg(&path)
                .args(["-o", "-"])
                .output()
                .unwrap();
        assert!(output.status.success(), "{output:?}");
        let assembly = String::from_utf8(output.stdout).unwrap();
        let instructions: Vec<&str> = assembly
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        for forbidden in ["ldaxr", "stlxr", "ldxr", "stxr"] {
            assert!(
                !instructions.contains(&forbidden),
                "{optimization}: {forbidden}"
            );
        }
        assert!(!assembly.contains("___atomic"), "{optimization}");
        assert!(instructions.contains(&"swpal"), "{optimization}");
        assert!(
            instructions
                .iter()
                .any(|i| i.starts_with("ldapr") || i.starts_with("ldar")),
            "{optimization}"
        );
    }
}

/// `#set` の値が、すでにある値を指す形（束縛の名前・参照外し・フィールドの読み出し）とリテラルなら、
/// 一時変数を経由せずに書き手のバッファへ書く。呼び出しと構造体リテラルは、評価し終えてから
/// 書き手のバッファを決めるので、一時変数を経由する（[runtime.knob]・[knob.cost]）。
#[test]
fn set_copies_existing_values_once_and_evaluated_values_through_a_temporary() {
    let c = suz::compile(
        b"struct Pt { x: i64, y: i64, z: i64 }
struct Hold { k: knob Pt, s: knob i32, src: Pt }
fn make(v: i64) -> Pt { return Pt { x: v, y: v, z: v } }
fn put(h: mut Hold, v: Pt, p: mut Pt) -> void {
    h.k#set(v)
    h.k#set(.p)
    h.k#set(h.src)
    h.s#set(3)
    h.k#set(make(4))
    h.k#set(Pt { x: 1, y: 2, z: 3 })
}
fn main() -> u8 { return 0 }
",
    )
    .unwrap();
    let direct = c.matches("_slot(suz_knob_cell) = (").count();
    let through_temporary = c.matches("_slot(suz_knob_cell) = suz_knob_value;").count();
    assert_eq!((direct, through_temporary), (4, 2), "{c}");
}
