//! Cへ渡す `interrupt fn` の関数ポインタ。nil許容の受け渡し、Cからの呼び出しと、
//! 呼び出し元の浮動小数点環境の保存・復元。
//! 主な対象規則: `[interrupt.pass]`、`[runtime.interrupt]`、`[runtime.ffi-types]`。
use crate::test_util::TemporaryDirectory;
use std::{fs, process::Command};

/// Cから呼ばれた本体は既定の丸めで計算し、戻った後の呼び出し元の丸めは変わらない。
#[test]
fn c_calls_interrupt_fn_with_default_float_environment() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("handlers.h"),
        r#"#include <fenv.h>
#include <stdint.h>
static int32_t (*stored)(int32_t);
static double (*divider)(double, double);
static inline void register_handler(int32_t (*handler)(int32_t)) { stored = handler; }
static inline int32_t fire(int32_t code) { return stored ? stored(code) : -1; }
static inline void register_divider(double (*handler)(double, double)) { divider = handler; }
/* 呼び出し側は切り上げの丸めで呼び、戻った後も切り上げのままかを確かめる。 */
static inline int32_t divide_upward(void) {
    volatile double one = 1.0, three = 3.0;
    double nearest = one / three;
    fesetround(FE_UPWARD);
    double result = divider(one, three);
    int restored = fegetround() == FE_UPWARD;
    fesetround(FE_TONEAREST);
    return (result == nearest) * 2 + restored;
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
        if divide_upward() != 3 { return 3 }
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
