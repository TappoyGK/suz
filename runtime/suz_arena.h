#ifndef SUZ_ARENA_H
#define SUZ_ARENA_H

#include "suz_config.h"
#include <stdckdint.h>
#include <stddef.h>
#include <stdint.h>

#if defined(__has_feature)
#if __has_feature(address_sanitizer)
#define SUZ_ARENA_ASAN 1
#endif
#endif
#if defined(__SANITIZE_ADDRESS__) && !defined(SUZ_ARENA_ASAN)
#define SUZ_ARENA_ASAN 1
#endif
#ifdef SUZ_ARENA_ASAN
#include <sanitizer/asan_interface.h>
/* 対応環境のASanは8バイトを1単位として管理する。実体同士で単位を共有しない。 */
#define SUZ_ARENA_ASAN_UNIT 8
static_assert(alignof(max_align_t) >= SUZ_ARENA_ASAN_UNIT);
#endif

/* ブロックを追加しても既存の実体を移動しない。currentより後ろは回収済みで再利用できる。
   容量の上限は管理情報を除く全ブロックの合計に適用し、整列の余白も容量を消費する。 */
typedef struct suz_arena_chunk {
    struct suz_arena_chunk *next;
    size_t capacity;
    alignas(max_align_t) unsigned char bytes[];
} suz_arena_chunk;
typedef struct {
    unsigned char *bytes;
    size_t capacity;
    size_t used;
    suz_arena_chunk *current;
} suz_arena_cursor;
/* parallelを含む生成Cでは、確保位置と計測をスレッドごとに持つ（[runtime.parallel-arena]）。 */
#ifdef SUZ_PARALLEL
#define SUZ_ARENA_THREAD _Thread_local
#else
#define SUZ_ARENA_THREAD
#endif
/* 生成Cは1つの翻訳単位。確保位置のアドレスを外部へ渡さず、拡張関数には値で渡す。
   外部呼出しでこの状態が書き換わらないため、通常経路ではレジスタに保持できる。 */
static SUZ_ARENA_THREAD suz_arena_cursor suz_arena_position;
typedef struct {
    suz_arena_chunk *first;
    uint64_t total;
    /* 確保したブロックの数。親・子・回収済みの列のどこにあっても数える（[tool.arena-parallel]）。 */
    uint64_t blocks;
    uint64_t grow;
    uint64_t limit; /* 0は無制限。 */
} suz_arena_state;
extern suz_arena_state suz_arena;
/* 現在のスレッドが確保するブロックの列の先頭。NULLなら親の列（suz_arena.first）。
   parallelの子を実行する間だけ、子専用の列を指す。 */
extern _Thread_local suz_arena_chunk **suz_arena_chain;
/* 子へ渡せる回収済みのブロックを、共有の空きブロックの列へ移す。listはnextでつながった列。 */
void suz_arena_pool_put(suz_arena_chunk *list);

#if defined(SUZ_ARENA_GROW) && SUZ_ARENA_GROW == 0
/* 拡張禁止の生成Cではブロックが変わらないため、使用位置だけを保存する。 */
typedef size_t suz_arena_mark;
#else
typedef struct {
    suz_arena_chunk *chunk;
    size_t used;
} suz_arena_mark;
#endif

/* arenaを使うプログラムだけがmainの前に呼ぶ。initial=0なら最初の要求まで確保しない。
   grow=0は追加確保禁止。初期容量は有限のlimitを超えないように抑える。 */
void suz_arena_destroy(void);
_Noreturn __attribute__((cold)) void suz_array_bounds(const char *source, size_t line, size_t column, size_t dimension, uint64_t index, bool negative, int32_t length);
_Noreturn __attribute__((cold)) void suz_array_slice_bounds(const char *source, size_t line, size_t column, uint64_t start, bool start_negative, uint64_t end, bool end_negative, int32_t length);
_Noreturn __attribute__((cold)) void suz_array_dimensions(const char *source, size_t line, size_t column, const char *name, int32_t expected, int32_t actual);
suz_arena_cursor suz_arena_storage_init(uint64_t initial, uint64_t grow, uint64_t limit, const char *source, size_t line, size_t column);
_Noreturn __attribute__((cold)) void suz_arena_overflow(const char *source, size_t line, size_t column);
_Noreturn __attribute__((cold)) void suz_arena_capacity_exceeded(size_t size, const char *source, size_t line, size_t column);
/* 現在のブロックに入らない実体は、回収済みのブロックか新しいブロックの先頭に置く。 */
suz_arena_cursor suz_arena_expand(suz_arena_chunk *current, size_t size, const char *source, size_t line, size_t column);
#ifdef SUZ_ARENA_ASAN
/* 保存位置以後の実体を無効化する。ブロックの管理情報には触れない。 */
void suz_arena_poison_reclaimed(suz_arena_chunk *saved, size_t used, suz_arena_cursor current);
#endif

#ifdef SUZ_LOG_ARENA
/* ブロック境界の余りを除いて、単一ブロックに置く場合の必要容量を測る。
   生成Cだけに置くため、無効時の確保経路には計測用の呼出しも状態も残らない。 */
static SUZ_ARENA_THREAD size_t suz_arena_report_position;
static SUZ_ARENA_THREAD size_t suz_arena_report_peak;
static SUZ_ARENA_THREAD bool suz_arena_report_allocated;
static bool suz_arena_report_initial_block;
void suz_arena_report_summary(size_t peak, bool initial_block);
static inline void suz_arena_report_restore(size_t *position) {
    suz_arena_report_position = *position;
}
#ifdef SUZ_ARENA_REPORT_FORMAT
#include "suz_arena_report.h"
static suz_arena_tree suz_arena_report_tree;
static inline void suz_arena_report_leave(suz_arena_report_frame *frame) {
    suz_arena_tree_leave(&suz_arena_report_tree, frame);
    suz_arena_report_position = frame->base;
}
#endif
static inline void suz_arena_report(void) {
    if (suz_arena_report_allocated) {
#ifdef SUZ_ARENA_REPORT_FORMAT
        suz_arena_tree_output(&suz_arena_report_tree, suz_arena_report_peak, suz_arena_report_initial_block, SUZ_ARENA_REPORT_FORMAT);
#else
        suz_arena_report_summary(suz_arena_report_peak, suz_arena_report_initial_block);
#endif
    }
#ifdef SUZ_ARENA_REPORT_FORMAT
    suz_arena_tree_destroy(&suz_arena_report_tree);
#endif
}
#endif

static inline void suz_arena_init(uint64_t initial, uint64_t grow, uint64_t limit, const char *source, size_t line, size_t column) {
    suz_arena_position = suz_arena_storage_init(initial, grow, limit, source, line, column);
#ifdef SUZ_LOG_ARENA
    suz_arena_report_position = 0;
    suz_arena_report_peak = 0;
    suz_arena_report_allocated = false;
    suz_arena_report_initial_block = suz_arena_position.current != NULL;
#ifdef SUZ_ARENA_REPORT_FORMAT
    suz_arena_tree_init(&suz_arena_report_tree, SUZ_ARENA_REPORT_CAPACITY, source, line, column);
#endif
#endif
}

/* 初期値は呼出し前に評価済み。size>0、alignmentは2のべき乗でmax_align_t以下。 */
static inline __attribute__((always_inline)) void *suz_arena_alloc(size_t size, size_t alignment, const char *source, size_t line, size_t column) {
#ifdef SUZ_ARENA_ASAN
    size_t object_size = size;
    if (ckd_add(&size, size, SUZ_ARENA_ASAN_UNIT - 1)) suz_arena_overflow(source, line, column);
    size &= ~(size_t)(SUZ_ARENA_ASAN_UNIT - 1);
    if (alignment < SUZ_ARENA_ASAN_UNIT) alignment = SUZ_ARENA_ASAN_UNIT;
#endif
#ifdef SUZ_LOG_ARENA
    size_t virtual_padding = (-suz_arena_report_position) & (alignment - 1);
    size_t virtual_end;
    if (ckd_add(&virtual_end, suz_arena_report_position, virtual_padding) ||
        ckd_add(&virtual_end, virtual_end, size)) {
        suz_arena_overflow(source, line, column);
    }
    suz_arena_report_position = virtual_end;
    if (virtual_end > suz_arena_report_peak) suz_arena_report_peak = virtual_end;
    suz_arena_report_allocated = true;
#ifdef SUZ_ARENA_REPORT_FORMAT
    if (suz_arena_report_tree.active && virtual_end > suz_arena_report_tree.active->peak) {
        suz_arena_report_tree.active->peak = virtual_end;
    }
#endif
#endif
    size_t padding = (-suz_arena_position.used) & (alignment - 1);
    size_t additional, end;
#if defined(SUZ_ARENA_GROW) && SUZ_ARENA_GROW == 0
    /* 設定が固定なら、失敗経路から戻らないことまでCコンパイラへ伝える。
       確保ごとの外部呼出しやブロックの再読込みを通常経路に残さない。 */
    if (__builtin_expect(ckd_add(&additional, padding, size) || ckd_add(&end, suz_arena_position.used, additional), 0)) {
        suz_arena_overflow(source, line, column);
    }
    if (__builtin_expect(end > suz_arena_position.capacity, 0)) {
        suz_arena_capacity_exceeded(size, source, line, column);
    }
#else
    /* 現在のブロック内の加算があふれても、新しいブロックなら収まる場合がある。 */
    if (__builtin_expect(ckd_add(&additional, padding, size) || ckd_add(&end, suz_arena_position.used, additional) || end > suz_arena_position.capacity, 0)) {
        suz_arena_position = suz_arena_expand(suz_arena_position.current, size, source, line, column);
#ifdef SUZ_ARENA_ASAN
        __asan_unpoison_memory_region(suz_arena_position.bytes, object_size);
#endif
        return suz_arena_position.bytes;
    }
#endif
    void *result = suz_arena_position.bytes + suz_arena_position.used + padding;
    suz_arena_position.used = end;
#ifdef SUZ_ARENA_ASAN
    __asan_unpoison_memory_region(result, object_size);
#endif
    return result;
}

static inline __attribute__((always_inline)) suz_arena_mark suz_arena_save(void) {
#if defined(SUZ_ARENA_GROW) && SUZ_ARENA_GROW == 0
    return suz_arena_position.used;
#else
    return (suz_arena_mark){suz_arena_position.current, suz_arena_position.used};
#endif
}

/* cleanupは通常終了・return・break・continue・外向きgotoに適用する。
   内容の消去や解放は行わず、保存したブロックと使用位置へ戻す。 */
static inline __attribute__((always_inline)) void suz_arena_restore(suz_arena_mark *mark) {
#if defined(SUZ_ARENA_GROW) && SUZ_ARENA_GROW == 0
#ifdef SUZ_ARENA_ASAN
    suz_arena_poison_reclaimed(suz_arena_position.current, *mark, suz_arena_position);
#endif
    suz_arena_position.used = *mark;
#else
#ifdef SUZ_ARENA_ASAN
    suz_arena_poison_reclaimed(mark->chunk, mark->used, suz_arena_position);
#endif
    if (__builtin_expect(suz_arena_position.current != mark->chunk, 0)) {
        suz_arena_position.current = mark->chunk;
        suz_arena_position.bytes = mark->chunk ? mark->chunk->bytes : NULL;
        suz_arena_position.capacity = mark->chunk ? mark->chunk->capacity : 0;
    }
    suz_arena_position.used = mark->used;
#endif
}

#endif
