//! Cへ渡す `interrupt fn` の関数ポインタ。nil許容の受け渡し、Cからの呼び出しと、
//! 呼び出し元の浮動小数点環境の保存・復元、Cから呼ばれた本体のパニック、Cから受け取った
//! データポインタの参照・配列への変換。
//! 主な対象規則: `[interrupt.pass]`、`[interrupt.convert]`、`[runtime.interrupt]`、
//! `[runtime.interrupt-convert]`、`[runtime.ffi-types]`。
use crate::test_util::TemporaryDirectory;
use std::{fs, process::Command};

/// Cから呼ばれた本体は既定の丸めで計算し、戻った後の呼び出し元の丸めと例外フラグは変わらない。
/// 呼び出し元が立てたフラグは残り、本体で立ったフラグは呼び出し元へ漏れない。
#[test]
fn c_calls_interrupt_fn_with_default_float_environment() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("handlers.h"),
        r#"#include <fenv.h>
#include <stdint.h>
#pragma STDC FENV_ACCESS ON
static int32_t (*stored)(int32_t);
static double (*divider)(double, double);
static inline void register_handler(int32_t (*handler)(int32_t)) { stored = handler; }
static inline int32_t fire(int32_t code) { return stored ? stored(code) : -1; }
static inline void register_divider(double (*handler)(double, double)) { divider = handler; }
/* 呼び出し側は切り上げの丸めと FE_DIVBYZERO で呼び、戻った後も同じかを確かめる。 */
static inline int32_t divide_upward(void) {
    volatile double one = 1.0, three = 3.0;
    double nearest = one / three;
    feclearexcept(FE_ALL_EXCEPT);
    feraiseexcept(FE_DIVBYZERO);
    fesetround(FE_UPWARD);
    double result = divider(one, three);
    int restored = fegetround() == FE_UPWARD;
    int flags = fetestexcept(FE_DIVBYZERO) != 0 && fetestexcept(FE_INEXACT) == 0;
    fesetround(FE_TONEAREST);
    feclearexcept(FE_ALL_EXCEPT);
    return (result == nearest) * 4 + flags * 2 + restored;
}
"#,
    )
    .unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"fnshape Handler(i32) -> i32
fnshape Divider(f64, f64) -> f64

extern "handlers.h" {
    fn register_handler(handler: interrupt fn Handler?) -> void
    fn fire(code: i32) -> i32
    fn register_divider(handler: interrupt fn Divider) -> void
    fn divide_upward() -> i32
}

interrupt fn twice(code: i32) -> i32 {
    return code * 2
}

interrupt fn divide(a: f64, b: f64) -> f64 {
    return a / b
}

fn main() -> u8 {
    trusted {
        register_handler(fn twice)
        if fire(21) != 42 { return 1 }
        register_handler(nil)
        if fire(1) != -1 { return 2 }
        register_divider(fn divide)
        if divide_upward() != 7 { return 3 }
    }
    return 0
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = Command::new(env!("CARGO_BIN_EXE_suz"))
            .current_dir(&directory.0)
            .args(["run", optimization, "main.suz", "--include-dir", "."])
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
    }
}

/// Cから呼ばれた本体のパニックは、[rt.panic] と同じく位置と理由を出力し、終了コード 101 で終える。
#[test]
fn panic_in_interrupt_fn_called_from_c_exits_with_101() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("handlers.h"),
        r#"#include <stdint.h>
static inline int32_t call(int32_t (*handler)(int32_t), int32_t code) { return handler(code); }
"#,
    )
    .unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"fnshape Handler(i32) -> i32

extern "handlers.h" {
    fn call(handler: interrupt fn Handler, code: i32) -> i32
}

interrupt fn boom(code: i32) -> i32 {
    if code > 0 { panic "boom ${code}" }
    return code
}

fn main() -> u8 {
    trusted { fix r = call(fn boom, 7) }
    return 0
}
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .current_dir(&directory.0)
        .args(["run", "main.suz", "--include-dir", "."])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(101), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("main.suz:8:19") && stderr.contains("boom 7"),
        "{stderr}"
    );
}

/// Cが渡した状態と出力バッファを変換して書き込む。NULL・整列していない先・負の長さは失敗として
/// `or return` へ進み、何も書かない（[interrupt.convert]）。
#[test]
fn c_data_pointers_convert_to_references_and_arrays() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("audio.h"),
        r#"#include <stdint.h>
#include <stddef.h>
struct state { int32_t count; };
static void (*callback)(void *, uint8_t *, int);
static inline void register_fill(void (*h)(void *, uint8_t *, int)) { callback = h; }
/* 状態と出力バッファを渡して呼び、書き込まれた値の合計を返す。 */
static inline int32_t run_fill(int32_t times) {
    static struct state s;
    static _Alignas(float) uint8_t buffer[16];
    for (int32_t i = 0; i < times; ++i) callback(&s, buffer, 4);
    callback(NULL, buffer, 4);       /* 状態がNULLなら何もしない */
    callback(&s, NULL, 4);           /* 出力がNULLなら何もしない */
    callback(&s, buffer + 1, 4);     /* 整列していなければ何もしない */
    callback(&s, buffer, -1);        /* 負の長さなら何もしない */
    float *values = (float *)buffer;
    return s.count * 100 + (int32_t)(values[0] + values[1] + values[2] + values[3]);
}
"#,
    )
    .unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"fnshape Fill(*void?, *u8?, _int) -> void
extern "audio.h" {
    struct state as State { count: i32 }
    fn register_fill(handler: interrupt fn Fill) -> void
    fn run_fill(times: i32) -> i32
}
interrupt fn fill(userdata: *void?, stream: *u8?, length: _int) -> void {
    trusted {
        fix state = userdata as mut State or return
        fix out = c_array(stream, length) as #[f32] or return
        state#count = state.count + 1
        for i, x in out {
            out#[i] = (i as f32) + 1.0
        }
    }
}
fn main() -> u8 {
    var total = 0
    trusted {
        register_fill(fn fill)
        total = run_fill(3)
    }
    if total != 310 { return 1 }
    return 0
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = Command::new(env!("CARGO_BIN_EXE_suz"))
            .current_dir(&directory.0)
            .args(["run", optimization, "main.suz", "--include-dir", "."])
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
    }
}

/// `extern` 構造体の関数ポインタとデータポインタのフィールドに、`interrupt fn` と利用者データを
/// 入れてCへ渡す。Cが保持した組で呼ばれた本体は、利用者データを元の構造体へ戻して更新する
/// （[interrupt.pass]・[interrupt.pointer]・[interrupt.convert]）。
#[test]
fn extern_struct_fields_carry_callback_and_userdata() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("audio.h"),
        r#"#include <stdint.h>
struct spec { int32_t freq; void (*callback)(void *, uint8_t *, int); void *userdata; };
static struct spec saved;
static inline int32_t open_device(const struct spec *s) { saved = *s; return saved.callback != 0; }
static inline void run(int32_t times) {
    static _Alignas(float) uint8_t buffer[16];
    for (int32_t i = 0; i < times; ++i) saved.callback(saved.userdata, buffer, 16);
}
"#,
    )
    .unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"fnshape Fill(*void?, *u8?, _int) -> void
extern "audio.h" {
    struct spec as Spec {
        freq: i32,
        callback: interrupt fn Fill?,
        userdata: *void?,
    }
    fn open_device(s: *const Spec) -> i32
    fn run(times: i32) -> void
}
struct Synth { count: i32, phase: f32 }
interrupt fn fill(userdata: *void?, stream: *u8?, length: _int) -> void {
    trusted {
        fix synth = userdata as mut Synth or return
        fix bytes = length as i32 or return
        fix out = c_array(stream, bytes / 4) as #[f32] or return
        synth#count = synth.count + 1
        for i, x in out {
            synth#phase = synth.phase + 0.5
            out#[i] = synth.phase
        }
    }
}
fn main() -> u8 {
    fix synth = new Synth { count: 0, phase: 0.0 }
    fix spec = new Spec { freq: 48000, callback: fn fill, userdata: synth }
    trusted {
        if open_device(spec) != 1 { return 1 }
        run(3)
    }
    if synth.count != 3 { return 2 }
    if synth.phase != 6.0 { return 3 }
    return 0
}
"#,
    )
    .unwrap();
    for optimization in ["-O0", "-O2"] {
        let output = Command::new(env!("CARGO_BIN_EXE_suz"))
            .current_dir(&directory.0)
            .args(["run", optimization, "main.suz", "--include-dir", "."])
            .output()
            .unwrap();
        assert!(output.status.success(), "{optimization}: {output:?}");
    }
}
