use crate::test_util::TemporaryDirectory;
use std::{fs, process::Command};

fn run(directory: &TemporaryDirectory) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_suz"))
        .current_dir(&directory.0)
        .args(["run", "main.suz", "--include-dir", "."])
        .output()
        .unwrap()
}

/// 配列の各形状を、コピーせずに先頭ポインタとしてCへ渡す（[ffi.arena-pointer]・[ffi.bytes]）。
#[test]
fn arrays_pass_their_first_element_to_c_without_copies() {
    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("data.bin"), [1u8, 2, 3]).unwrap();
    fs::write(directory.0.join("fixture.h"), r#"#include <stdint.h>
#include <stddef.h>
struct pair { int32_t a; int32_t b; };
static inline void fill_u8(uint8_t *p, uint8_t v, size_t n) { for (size_t i = 0; i < n; i++) p[i] = v; }
static inline uint32_t sum_u8(const uint8_t *p, size_t n) { uint32_t s = 0; for (size_t i = 0; i < n; i++) s += p[i]; return s; }
static inline float sum_f32(const float *p, size_t n) { float s = 0; for (size_t i = 0; i < n; i++) s += p[i]; return s; }
static inline void scale_f32(float *p, size_t n) { for (size_t i = 0; i < n; i++) p[i] *= 2; }
static inline int32_t sum_pairs(const struct pair *p, size_t n) { int32_t s = 0; for (size_t i = 0; i < n; i++) s += p[i].a * p[i].b; return s; }
static inline void raw_fill(void *p, size_t n) { uint8_t *b = p; for (size_t i = 0; i < n; i++) b[i] = 1; }
static inline uint32_t sum_bytes(const void *p, size_t n) { const uint8_t *b = p; uint32_t s = 0; for (size_t i = 0; i < n; i++) s += b[i]; return s; }
static inline int32_t valid_u32(const uint32_t *p) { return p != NULL && (uintptr_t)p % _Alignof(uint32_t) == 0; }
static inline int32_t valid_bytes(const void *p) { return p != NULL; }
static const uint8_t *held;
static inline void hold(const uint8_t *p) { held = p; }
static inline uint8_t held_first(void) { return held[0]; }
"#).unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"extern "fixture.h" {
    struct pair as Pair { a: i32, b: i32 }
    fn fill_u8(p: *u8, v: u8, n: _size_t) -> void
    fn sum_u8(p: *const u8, n: _size_t) -> u32
    fn sum_f32(p: *const f32, n: _size_t) -> f32
    fn scale_f32(p: *f32, n: _size_t) -> void
    fn sum_pairs(p: *const Pair, n: _size_t) -> i32
    fn raw_fill(p: *void, n: _size_t) -> void
    fn sum_bytes(p: *const void, n: _size_t) -> u32
    fn valid_u32(p: *const u32) -> i32
    fn valid_bytes(p: *const void) -> i32
    fn hold(keep p: *const u8) -> void
    fn held_first() -> u8
}
enum Channel: u8 { Left, Right }
struct Particle { x: f32, life: f32 }
fix BYTES = embed_bytes "data.bin"
fix TABLE: .[u8] = .[4, 5, 6]

fn main() -> u8 {
    arena {
        fix data = new #[0 as u8; 4]
        fix alias = data
        trusted {
            fill_u8(data, 5, len data)
            if sum_u8(data, len data) != 20 || alias.[3] != 5 { return 1 }
            fill_u8(data.[1:3], 7, 2)
            if data.[0] != 5 || data.[1] != 7 || data.[2] != 7 || data.[3] != 5 { return 2 }
            if sum_u8(TABLE, len TABLE) != 15 || sum_u8(BYTES, len BYTES) != 6 { return 3 }
        }
        fix grid = new #[1.0 as f32; 2, 3]
        fix channels: #[f32; Channel] = new #[1.5; Channel]
        fix ps = new soa #[Particle { x: 2.0, life: 0.0 }; 3]
        trusted {
            scale_f32(grid.[1], 3)
            if sum_f32(grid, 6) != 9.0 || grid.[0].[2] != 1.0 || grid.[1].[0] != 2.0 { return 4 }
            scale_f32(channels, 2)
            if channels.[Channel.Right] != 3.0 { return 5 }
            scale_f32(ps.x, len ps)
            if sum_f32(ps.x, len ps) != 12.0 || ps.[2].x != 4.0 { return 6 }
        }
        fix pairs: .[Pair] = .[Pair { a: 2, b: 3 }, Pair { a: 4, b: 5 }]
        fix words = new #[0 as u16; 2]
        trusted {
            if sum_pairs(pairs, len pairs) != 26 { return 7 }
            raw_fill(words, c_byte_len words)
            if words.[0] != 257 || words.[1] != 257 { return 8 }
            fix view = c_bytes data
            data#[0] = 100
            if sum_bytes(view, c_byte_len data) != 119 { return 9 }
        }
        fix empty: .[u32] = .[]
        fix zero = new #[0 as u32; 0]
        fix flat = new #[0 as u32; 3, 0]
        fix full = new #[0 as u32; 4]
        trusted {
            if valid_u32(empty) == 0 || valid_u32(zero) == 0 || valid_u32(flat) == 0 { return 10 }
            if valid_u32(full.[4:4]) == 0 || valid_bytes(c_bytes zero) == 0 { return 11 }
            if c_byte_len flat != 0 || c_byte_len full.[4:4] != 0 { return 12 }
            hold(data)
            data#[0] = 42
            if held_first() != 42 { return 13 }
        }
    }
    return 0
}
"#,
    )
    .unwrap();
    let output = run(&directory);
    assert!(output.status.success(), "{output:?}");
}

/// keepのある仮引数へ渡した配列は、Cが保持する実体として蓄積警告の対象から外す（[ffi.keep]）。
#[test]
fn kept_array_arguments_are_not_reported_as_loop_allocations() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("fixture.h"),
        "#include <stdint.h>\nstatic inline void hold(const uint8_t *p) { (void)p; }\n",
    )
    .unwrap();
    for (modifier, warned) in [("", true), ("keep ", false)] {
        fs::write(
            directory.0.join("main.suz"),
            format!(
                "extern \"fixture.h\" {{ fn hold({modifier}p: *const u8) -> void }}\nfn main() -> u8 {{\n    arena {{\n        for i in 0..<3 {{\n            fix data = new #[0 as u8; 4]\n            trusted {{ hold(data) }}\n        }}\n    }}\n    return 0\n}}\n"
            ),
        )
        .unwrap();
        let output = run(&directory);
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("[arena.loop-allocation]"),
            warned,
            "{stderr}"
        );
    }
}

/// `*void` はヘッダーの `void *` と照合し、`const void *` とは区別する。
#[test]
fn writable_void_pointers_match_the_c_header() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("fixture.h"),
        "#include <stddef.h>\nvoid writable(void *, size_t);\nvoid readable(const void *, size_t);\n",
    )
    .unwrap();
    for (signature, accepted) in [
        ("fn writable(p: *void, n: _size_t) -> void", true),
        ("fn writable(p: *const void, n: _size_t) -> void", false),
        ("fn readable(p: *const void, n: _size_t) -> void", true),
        ("fn readable(p: *void, n: _size_t) -> void", false),
    ] {
        let source =
            format!("extern \"fixture.h\" {{\n{signature}\n}}\nfn main() -> u8 {{ return 0 }}");
        fs::write(
            directory.0.join("program.c"),
            suz::compile(source.as_bytes()).unwrap(),
        )
        .unwrap();
        let output = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()))
            .args(["-std=c23", "-fsyntax-only", "-I", ".", "-I"])
            .arg(env!("CARGO_MANIFEST_DIR").to_owned() + "/../runtime")
            .arg("program.c")
            .current_dir(&directory.0)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), accepted, "{signature}: {output:?}");
        if !accepted {
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("tool.ffi-header"),
                "{output:?}"
            );
        }
    }
}

/// `len_t`から`_size_t`への変換は、`or`を付けても範囲を検査しない（[len.type-widen]）。
#[test]
fn length_to_size_casts_with_fallback_emit_no_range_check() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("main.suz"),
        "fn main() -> u8 {\n    fix xs = new #[0 as u8; 4]\n    fix s: _size_t = len xs as _size_t or 0\n    if s == 4 { return 0 }\n    return 1\n}\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .current_dir(&directory.0)
        .args(["emit-c", "main.suz", "-o", "out"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let c = fs::read_to_string(directory.0.join("out/program.c")).unwrap();
    let line = c
        .lines()
        .find(|line| line.contains("const size_t suz_local_"))
        .unwrap_or_else(|| panic!("{c}"));
    assert!(
        !line.contains("SIZE_MAX") && line.contains(", 1 ?"),
        "{line}"
    );
    assert!(run(&directory).status.success());
}
