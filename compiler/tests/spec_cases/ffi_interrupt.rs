//! Cへ渡す `interrupt fn` の関数ポインタ。nil許容の受け渡し、Cからの呼び出しと、
//! 呼び出し元の浮動小数点環境の保存・復元（同時・入れ子の呼び出しを含む）、Cから呼ばれた本体のパニック、Cから受け取った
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

/// Cが渡した状態と出力バッファを変換して書き込む。NULL・負の長さ・`len_t` の上限を超える長さは
/// 失敗として `or return` へ進み、何も書かない（[interrupt.convert]）。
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
    callback(&s, buffer, -1);        /* 負の長さなら何もしない */
    float *values = (float *)buffer;
    return s.count * 100 + (int32_t)(values[0] + values[1] + values[2] + values[3]);
}
static void (*callback64)(uint8_t *, int64_t);
static inline void register_fill64(void (*h)(uint8_t *, int64_t)) { callback64 = h; }
/* len_tの上限を超える長さでは何も書かず、収まる長さではその数だけ書く。 */
static inline int32_t run_long(void) {
    static _Alignas(float) uint8_t buffer[16];
    float *values = (float *)buffer;
    callback64(buffer, (int64_t)INT32_MAX + 1);
    int32_t before = (int32_t)(values[0] + values[1] + values[2]);
    callback64(buffer, 2);
    return before * 100 + (int32_t)(values[0] + values[1] + values[2]);
}
"#,
    )
    .unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"fnshape Fill(*void?, *u8?, _int) -> void
fnshape Fill64(*u8?, i64) -> void
extern "audio.h" {
    struct state as State { count: i32 }
    fn register_fill(handler: interrupt fn Fill) -> void
    fn run_fill(times: i32) -> i32
    fn register_fill64(handler: interrupt fn Fill64) -> void
    fn run_long() -> i32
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
interrupt fn fill64(stream: *u8?, length: i64) -> void {
    trusted {
        fix out = c_array(stream, length) as #[f32] or return
        for i, x in out {
            out#[i] = 9.0
        }
    }
}
fn main() -> u8 {
    var total = 0
    var long = 0
    trusted {
        register_fill(fn fill)
        total = run_fill(3)
        register_fill64(fn fill64)
        long = run_long()
    }
    if total != 310 { return 1 }
    if long != 18 { return 2 }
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
    // バイト数が `size_t` で表せない長さは、要素の大きさが `SIZE_MAX / INT32_MAX` を超える型が
    // なければ起きず、実行では確かめられない。生成Cの検査の式を確かめる。
    let output = Command::new(env!("CARGO_BIN_EXE_suz"))
        .current_dir(&directory.0)
        .args(["emit-c", "main.suz", "--include-dir", ".", "-o", "out"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let c = fs::read_to_string(directory.0.join("out/program.c")).unwrap();
    assert!(
        c.contains("<= (uint64_t)INT32_MAX")
            && c.contains("<= (uint64_t)(SIZE_MAX / sizeof(float))"),
        "the length check is missing in the generated C"
    );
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

/// Cの2つのスレッドが、別の丸めと別の利用者データで同時に呼んでも、本体は呼び出しごとに既定の
/// 浮動小数点環境で計算し、戻った後はそれぞれの呼び出し元の丸めに戻る。本体から `@interrupt_safe`
/// のC関数を通して、別の利用者データで同じ関数を入れ子に呼んでも、内側の呼び出しの後に
/// 入れ子の呼び出し元の丸めへ戻る（[runtime.interrupt]）。
#[test]
fn concurrent_and_nested_calls_restore_float_environment_per_call() {
    let directory = TemporaryDirectory::new();
    fs::write(
        directory.0.join("env.h"),
        r#"#include <fenv.h>
#include <pthread.h>
#include <stdint.h>
#pragma STDC FENV_ACCESS ON
typedef double (*suz_ratio_fn)(void *, double, double);
static suz_ratio_fn ratio;
static inline void register_ratio(suz_ratio_fn f) { ratio = f; }
struct worker { void *userdata; int mode; int32_t ok; };
/* 各スレッドが別の丸めで、別の利用者データを渡して同時に呼ぶ。 */
static void *worker_main(void *argument) {
    struct worker *w = argument;
    volatile double one = 1.0, three = 3.0;
    double nearest;
    fesetround(FE_TONEAREST);
    nearest = one / three;
    fesetround(w->mode);
    w->ok = 1;
    for (int32_t i = 0; i < 20000; ++i) {
        double r = ratio(w->userdata, one, three);
        if (r != nearest || fegetround() != w->mode) w->ok = 0;
    }
    fesetround(FE_TONEAREST);
    return 0;
}
static inline int32_t run_concurrently(void *a, void *b) {
    struct worker wa = { a, FE_UPWARD, 0 }, wb = { b, FE_DOWNWARD, 0 };
    pthread_t ta, tb;
    pthread_create(&ta, 0, worker_main, &wa);
    pthread_create(&tb, 0, worker_main, &wb);
    pthread_join(ta, 0);
    pthread_join(tb, 0);
    return wa.ok + wb.ok * 2;
}
/* 本体から呼ばれ、切り下げの丸めで、別の利用者データを渡して同じ関数を入れ子に呼ぶ。 */
static inline int32_t nest(void *userdata) {
    volatile double one = 1.0, three = 3.0;
    fesetround(FE_TONEAREST);
    double nearest = one / three;
    fesetround(FE_DOWNWARD);
    double r = ratio(userdata, one, three);
    int restored = fegetround() == FE_DOWNWARD;
    fesetround(FE_TONEAREST);
    return (r == nearest) * 2 + restored;
}
static inline double call_upward(void *userdata) {
    fesetround(FE_UPWARD);
    volatile double one = 1.0, three = 3.0;
    double r = ratio(userdata, one, three);
    int restored = fegetround() == FE_UPWARD;
    fesetround(FE_TONEAREST);
    return restored ? r : -1.0;
}
"#,
    )
    .unwrap();
    fs::write(
        directory.0.join("main.suz"),
        r#"fnshape Ratio(*void?, f64, f64) -> f64
extern "env.h" {
    fn register_ratio(f: interrupt fn Ratio) -> void
    fn run_concurrently(a: *void, b: *void) -> i32
    @interrupt_safe
    fn nest(userdata: *void) -> i32
    fn call_upward(userdata: *void) -> f64
}
struct Counter {
    calls: i32,
    child: mut? Counter,
    nested: i32,
}
interrupt fn ratio(userdata: *void?, a: f64, b: f64) -> f64 {
    trusted {
        fix counter = userdata as mut Counter or return -1.0
        counter#calls = counter.calls +% 1
        fix result = a / b
        let child = counter.child {
            counter#nested = nest(child)
        }
        return result
    }
}
fn main() -> u8 {
    fix first = new Counter { calls: 0, child: nil, nested: 0 }
    fix second = new Counter { calls: 0, child: nil, nested: 0 }
    fix inner = new Counter { calls: 0, child: nil, nested: 0 }
    fix outer = new Counter { calls: 0, child: inner, nested: 0 }
    trusted {
        register_ratio(fn ratio)
        if run_concurrently(first, second) != 3 { return 1 }
        if call_upward(outer) != 1.0 / 3.0 { return 2 }
    }
    if first.calls != 20000 || second.calls != 20000 { return 3 }
    if outer.nested != 3 || outer.calls != 1 || inner.calls != 1 { return 4 }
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
