//! 原子セル `atomic T`（[atomic.type]・[atomic.ops]・[runtime.atomic]）の実行と生成コードを検査する。
use crate::test_util::TemporaryDirectory;
use std::fs;

const SOURCE: &str = r#"
enum Mode { Off, On }
range Level: u8 = 0..=10
struct Cells {
    a: atomic i8,
    b: atomic u16,
    c: atomic i32,
    d: atomic u64,
    e: atomic f32,
    f: atomic f64,
    g: atomic bool,
    h: atomic char,
    m: atomic Mode,
    l: atomic Level,
}
fn bump(c: mut Cells) -> void {
    c.d#store(c.d.load() + 1)
}
fn main() -> u8 {
    arena {
        fix c = new Cells { a: atomic -1, b: atomic 2, c: atomic 3, d: atomic 4, e: atomic 0.5, f: atomic 1.5, g: atomic true, h: atomic \x, m: atomic Mode.On, l: atomic 7 }
        c.a#store(-5)
        c.f#store(-0.0)
        c.m#store(Mode.Off)
        c.l#store(10)
        bump(c)
        fix n: mut atomic i64 = new atomic 9
        n#store(n.load() * 2)
        log info "${c.a.load()} ${c.b.load()} ${c.c.load()} ${c.d.load()} ${c.e.load()} ${c.f.load()} ${c.g.load()} ${c.h.load()} ${c.m.load()} ${c.l.load()} ${n.load()}"
    }
    return 0
}
"#;

/// 各スカラの値を読み書きし、`-0.0` の符号と値域・列挙子を保つ。
#[test]
fn atomic_cells_store_and_load_scalars() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("main.suz"), SOURCE).unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_suz"))
            .current_dir(&directory.0)
            .args(["run", optimization, "main.suz"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            stderr, "info main.suz:29: -5 2 3 5 0.5 -0.0 true x Off 10 18\n",
            "{optimization}"
        );
    }
}

/// 対象環境では、最適化の有無によらず、読み書きが LSE の取得・解放の単一命令になり、
/// LL/SC の再試行ループや外部関数の呼び出しが入らない（[runtime.atomic]）。
#[test]
fn atomic_cells_compile_to_single_lse_instructions() {
    let c = suz::compile(SOURCE.as_bytes()).unwrap();
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("atomic.c");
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
        for forbidden in [
            "ldaxr", "ldaxrb", "ldaxrh", "stlxr", "stlxrb", "stlxrh", "ldxr", "stxr",
        ] {
            assert!(
                !instructions.contains(&forbidden),
                "{optimization}: {forbidden}"
            );
        }
        assert!(!assembly.contains("___atomic"), "{optimization}");
        assert!(
            instructions
                .iter()
                .any(|i| i.starts_with("ldapr") || i.starts_with("ldar")),
            "{optimization}"
        );
        assert!(
            instructions.iter().any(|i| i.starts_with("stlr")),
            "{optimization}"
        );
    }
}
