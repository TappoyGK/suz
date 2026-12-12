#include "suz_runtime.h"
#include "suz_env.h"

#include <fenv.h>
#include <signal.h>
#include <stdlib.h>
#include <limits.h>
#include <stdatomic.h>
#include <stdckdint.h>
#include <stdio.h>
#include <string.h>

atomic_bool suz_threaded;

_Static_assert(CHAR_BIT == 8, "Suz requires 8-bit bytes");
_Static_assert(UINT8_MAX == 255, "Suz requires uint8_t");

void suz_runtime_init(void) {
#pragma STDC FENV_ACCESS ON
    /* 丸めだけでなく、例外マスクとフラグも初期化する。
       fesetroundだけでは、継承した浮動小数点トラップが有効なまま残る。 */
    if (fesetenv(FE_DFL_ENV) != 0) abort();
#ifdef SIGPIPE
    /* 閉じたパイプへの出力をエラーとして扱う。ログごとの設定を避け、起動時に済ませる。 */
    (void)signal(SIGPIPE, SIG_IGN);
#endif
}

bool suz_try_add_i64(int64_t a, int64_t b, int64_t min, int64_t max, int64_t *result) {
    int64_t value;
    if (ckd_add(&value, a, b) || value < min || value > max) return false;
    *result = value;
    return true;
}

bool suz_try_sub_i64(int64_t a, int64_t b, int64_t min, int64_t max, int64_t *result) {
    int64_t value;
    if (ckd_sub(&value, a, b) || value < min || value > max) return false;
    *result = value;
    return true;
}

bool suz_try_mul_i64(int64_t a, int64_t b, int64_t min, int64_t max, int64_t *result) {
    int64_t value;
    if (ckd_mul(&value, a, b) || value < min || value > max) return false;
    *result = value;
    return true;
}

bool suz_try_div_i64(int64_t a, int64_t b, int64_t min, int64_t max, int64_t *result) {
    (void)max; /* maxを明示的に捨てて未使用引数の警告を抑える。値の変更や検査は行わない。 */
    if (b == 0 || (a == min && b == -1)) return false;
    *result = a / b;
    return true;
}

bool suz_try_rem_i64(int64_t a, int64_t b, int64_t min, int64_t max, int64_t *result) {
    (void)max;
    if (b == 0 || (a == min && b == -1)) return false;
    *result = a % b;
    return true;
}

bool suz_try_add_u64(uint64_t a, uint64_t b, uint64_t max, uint64_t *result) {
    uint64_t value;
    if (ckd_add(&value, a, b) || value > max) return false;
    *result = value;
    return true;
}

bool suz_try_sub_u64(uint64_t a, uint64_t b, uint64_t max, uint64_t *result) {
    uint64_t value;
    if (ckd_sub(&value, a, b) || value > max) return false;
    *result = value;
    return true;
}

bool suz_try_mul_u64(uint64_t a, uint64_t b, uint64_t max, uint64_t *result) {
    uint64_t value;
    if (ckd_mul(&value, a, b) || value > max) return false;
    *result = value;
    return true;
}

bool suz_try_div_u64(uint64_t a, uint64_t b, uint64_t max, uint64_t *result) {
    (void)max;
    if (b == 0) return false;
    *result = a / b;
    return true;
}

bool suz_try_rem_u64(uint64_t a, uint64_t b, uint64_t max, uint64_t *result) {
    (void)max;
    if (b == 0) return false;
    *result = a % b;
    return true;
}

bool suz_try_shl_i64(int64_t a, uint64_t count, unsigned width, int64_t *result) {
    if (count >= width) return false;
    /* 負の符号付き値をシフトせず、乗算で処理する。
       64ビットの全オペランドと有効なシフト量は、この中間表現に正確に収まる。 */
    _BitInt(128) value = (_BitInt(128))a * ((_BitInt(128))1 << count);
    _BitInt(128) limit = (_BitInt(128))1 << (width - 1);
    if (value < -limit || value >= limit) return false;
    *result = (int64_t)value;
    return true;
}

bool suz_try_shr_i64(int64_t a, uint64_t count, unsigned width, int64_t *result) {
    if (count >= width) return false;
    /* 非負の値をシフトしてから符号を戻す。
       Cで処理系定義の負数シフトに頼らず、算術右シフトを実現する。 */
    *result = a < 0 ? -1 - (int64_t)((uint64_t)(-(a + 1)) >> count)
                    : (int64_t)((uint64_t)a >> count);
    return true;
}

bool suz_try_lshr_i64(int64_t a, uint64_t count, unsigned width, int64_t *result) {
    if (count >= width) return false;
    /* 対象ビット幅の下位ビットを符号なしとして論理右シフトし、2の補数へ戻す。 */
    uint64_t mask = UINT64_MAX >> (64 - width);
    uint64_t bits = ((uint64_t)a & mask) >> count;
    uint64_t max_signed = mask >> 1;
    *result = bits <= max_signed ? (int64_t)bits : -INT64_C(1) - (int64_t)(mask ^ bits);
    return true;
}

bool suz_try_shl_u64(uint64_t a, uint64_t count, unsigned width, uint64_t *result) {
    if (count >= width) return false;
    uint64_t max = UINT64_MAX >> (64 - width);
    if (a > (max >> count)) return false;
    *result = a << count;
    return true;
}

bool suz_try_shr_u64(uint64_t a, uint64_t count, unsigned width, uint64_t *result) {
    if (count >= width) return false;
    *result = a >> count;
    return true;
}

/* 1件の出力（接頭辞・本文・末尾の改行）を組み立てるバッファの容量（[runtime.log-fragments]）。
   収まる出力は1回のsuz_env_logで渡し、収まらない出力はUTF-8の文字境界で分けて渡す。 */
#define SUZ_LOG_BUFFER 4096

/* 組み立て中の1件の出力の状態。 */
typedef struct {
    suz_log_level level;
    /* 出力のロックを保持しているか。 */
    bool locked;
    /* 保持しているのが、ワーカーの起動後の眠って待つロックか。 */
    bool blocking;
    size_t used;
    char buffer[SUZ_LOG_BUFFER];
} suz_output_state;

/* ワーカーを起動する前の出力の状態。output_lockを保持している間だけアクセスする。 */
static suz_output_state shared_state;
/* ワーカーを起動した後の出力の状態。スレッドごとに組み立て、ロックは渡すときだけ取る。 */
static _Thread_local suz_output_state thread_state;

static atomic_flag output_lock = ATOMIC_FLAG_INIT;

void (*suz_shared_acquire)(suz_shared_lock lock);
void (*suz_shared_release)(suz_shared_lock lock);

static bool threaded(void) {
    return atomic_load_explicit(&suz_threaded, memory_order_relaxed);
}

static suz_output_state *output_state(void) {
    return threaded() ? &thread_state : &shared_state;
}

/* ワーカーを起動する前の出力は、組み立ての前にこのロックを取る。Suzのプログラムでは競合しない。
   ほかのスレッドからの出力（言語仕様の対象外）とも混ぜないよう、取得できるまで繰り返す。 */
static void lock_shared(void) {
    while (atomic_flag_test_and_set_explicit(&output_lock, memory_order_acquire)) {}
    shared_state.locked = true;
    shared_state.blocking = false;
}

/* 渡す直前にロックを取る。ワーカーの起動後は、眠って待つロックを使う。 */
static void lock_output(suz_output_state *state) {
    if (state->locked) return;
    suz_shared_acquire(SUZ_SHARED_OUTPUT);
    state->blocking = true;
    state->locked = true;
}

static void unlock_output(suz_output_state *state) {
    state->locked = false;
    if (state->blocking) suz_shared_release(SUZ_SHARED_OUTPUT);
    else atomic_flag_clear_explicit(&output_lock, memory_order_release);
}

/* バッファがいっぱいで、続きの先頭がnextのとき、文字境界までを渡して残りを前へ詰める。 */
static void spill(suz_output_state *state, unsigned char next) {
    size_t cut = SUZ_LOG_BUFFER;
    if ((next & 0xc0) == 0x80) {
        /* 続きが文字の途中なら、その文字の先頭のバイトの前で分ける。不正なバイト列では分けない。 */
        size_t lead = SUZ_LOG_BUFFER;
        while (lead > SUZ_LOG_BUFFER - 3 && ((unsigned char)state->buffer[lead - 1] & 0xc0) == 0x80) --lead;
        if (((unsigned char)state->buffer[lead - 1] & 0xc0) == 0xc0) cut = lead - 1;
    }
    lock_output(state);
    suz_env_log(state->level, state->buffer, cut);
    state->used = SUZ_LOG_BUFFER - cut;
    memmove(state->buffer, state->buffer + cut, state->used);
}

static void put(suz_output_state *state, const char *text, size_t len) {
    while (len > SUZ_LOG_BUFFER - state->used) {
        size_t space = SUZ_LOG_BUFFER - state->used;
        memcpy(state->buffer + state->used, text, space);
        state->used = SUZ_LOG_BUFFER;
        text += space;
        len -= space;
        spill(state, (unsigned char)text[0]);
    }
    if (len != 0) memcpy(state->buffer + state->used, text, len);
    state->used += len;
}

static void write_text(suz_output_state *state, const char *text) {
    put(state, text, strlen(text));
}

static void write_position(suz_output_state *state, size_t value) {
    /* 1バイトにつき最大3桁の十進数字と、終端のNULが必要。 */
    char text[3 * sizeof(size_t) + 1];
    int len = snprintf(text, sizeof(text), "%zu", value);
    if (len > 0) put(state, text, (size_t)len);
}

/* 組み立てた残りと末尾の改行を渡す。ロックは保持したまま戻る。 */
static void finish(suz_output_state *state) {
    put(state, "\n", 1);
    lock_output(state);
    suz_env_log(state->level, state->buffer, state->used);
    state->used = 0;
}

static suz_output_state *begin(suz_log_level level) {
    suz_output_state *state = output_state();
    /* ワーカーを起動する前は、ほかのスレッドと状態を共有するので、組み立ての前にロックを取る。 */
    if (state == &shared_state) lock_shared();
    state->level = level;
    state->used = 0;
    return state;
}

void suz_log_begin(suz_log_level level, const char *source, size_t line) {
    suz_output_state *state = begin(level);
    if (source == NULL) return; /* 計測結果など、位置接頭辞を付けない出力。 */
    switch (level) {
        case SUZ_LOG_DEBUG: write_text(state, "debug"); break;
        case SUZ_LOG_INFO: write_text(state, "info"); break;
        case SUZ_LOG_WARN: write_text(state, "warn"); break;
        case SUZ_LOG_IGNORE: write_text(state, "ignore"); break;
        case SUZ_LOG_ERROR: write_text(state, "error"); break;
        case SUZ_LOG_PANIC: abort(); /* panicは専用の開始処理を使う。 */
    }
    write_text(state, " ");
    write_text(state, source);
    write_text(state, ":");
    write_position(state, line);
    write_text(state, ": ");
}

void suz_log_text(const char *text, size_t len) {
    put(output_state(), text, len);
}

void suz_log_u64(uint64_t value) {
    char text[20];
    size_t start = sizeof(text);
    do {
        text[--start] = (char)('0' + value % 10);
        value /= 10;
    } while (value != 0);
    put(output_state(), text + start, sizeof(text) - start);
}

void suz_log_i64(int64_t value) {
    if (value < 0) put(output_state(), "-", 1);
    suz_log_u64(value < 0 ? UINT64_C(0) - (uint64_t)value : (uint64_t)value);
}

void suz_log_bool(bool value) {
    write_text(output_state(), value ? "true" : "false");
}

void suz_log_end(void) {
    suz_output_state *state = output_state();
    finish(state);
    unlock_output(state);
}

void suz_panic_begin(const char *source, size_t line, size_t column) {
    suz_output_state *state = begin(SUZ_LOG_PANIC);
    write_text(state, "panic ");
    write_text(state, source);
    write_text(state, ":");
    write_position(state, line);
    write_text(state, ":");
    write_position(state, column);
    write_text(state, ": ");
}

_Noreturn void suz_panic_end(void) {
    // 終了までロックを保持し、パニック診断の後に別の出力を挟まない。
    finish(output_state());
    suz_env_panic();
}

_Noreturn void suz_panic(const char *source, size_t line, size_t column, const char *reason) {
    suz_panic_begin(source, line, column);
    write_text(output_state(), reason);
    suz_panic_end();
}

int suz_exact_compare_float(suz_exact a, double b) {
    uint64_t bits;
    memcpy(&bits, &b, sizeof(bits));
    unsigned exponent = (unsigned)((bits >> 52) & 2047);
    uint64_t mantissa = bits & ((UINT64_C(1) << 52) - 1);
    bool negative = (bits >> 63) != 0;
    if (exponent == 2047) return mantissa != 0 ? 2 : (negative ? 1 : -1);
    if (exponent != 0) mantissa |= UINT64_C(1) << 52;
    if (mantissa == 0) negative = false;
    if (a.negative != negative) return a.negative ? -1 : 1;
    int shift = exponent == 0 ? -1074 : (int)exponent - 1023 - 52;
    int order;
    if (shift >= 0) {
        if (shift > 75) order = -1;
        else {
            unsigned _BitInt(128) integer = (unsigned _BitInt(128))mantissa << shift;
            order = (a.magnitude > integer) - (a.magnitude < integer);
        }
    } else {
        unsigned right = (unsigned)-shift;
        uint64_t integer = right >= 64 ? 0 : mantissa >> right;
        bool fraction = right >= 64 ? mantissa != 0 : (mantissa & ((UINT64_C(1) << right) - 1)) != 0;
        order = (a.magnitude > integer) - (a.magnitude < integer);
        if (order == 0 && fraction) order = -1;
    }
    return negative ? -order : order;
}
size_t suz_format_exact(suz_exact a, char text[40]) {
    size_t start = 40;
    do {
        text[--start] = (char)('0' + a.magnitude % 10);
        a.magnitude /= 10;
    } while (a.magnitude != 0);
    if (a.negative) text[--start] = '-';
    size_t length = 40 - start;
    memmove(text, text + start, length);
    return length;
}
void suz_log_exact(suz_exact a) {
    char text[40];
    size_t length = suz_format_exact(a, text);
    suz_log_text(text, length);
}
