#include <string.h>
#include "suz_arena.h"
#include "suz_runtime.h"
#include "suz_text.h"
#include <assert.h>
#include <stdatomic.h>

suz_arena_state suz_arena;
_Thread_local suz_arena_chunk **suz_arena_chain;
/* parallelの子が共有する回収済みのブロックの列。総容量の集計とともにlockで排他する。
   parallelを含まないプログラムでは常に空で、拡張の経路で1回の読み取りだけが増える。 */
static suz_arena_chunk *pool;
static atomic_bool pooled;
static atomic_bool lock;

/* ワーカーを起動する前はほかのスレッドがないので、ロックを取らない（[runtime.parallel-shared]）。
   起動は主スレッドがロックを持たない間に行うため、取得と解放の判定は食い違わない。 */
static void acquire(void) {
    if (atomic_load_explicit(&suz_threaded, memory_order_relaxed)) suz_lock_acquire(&lock);
}

static void release(void) {
    if (atomic_load_explicit(&suz_threaded, memory_order_relaxed)) suz_lock_release(&lock);
}

static suz_arena_chunk **head(void) {
    return suz_arena_chain ? suz_arena_chain : &suz_arena.first;
}

void suz_arena_pool_put(suz_arena_chunk *list) {
    if (list == NULL) return;
    suz_arena_chunk *last = list;
    while (last->next) last = last->next;
    acquire();
    last->next = pool;
    pool = list;
    atomic_store_explicit(&pooled, true, memory_order_relaxed);
    release();
}

/* 共有の列から収まるブロックを取り出す。 */
static suz_arena_chunk *take(size_t size) {
    if (!atomic_load_explicit(&pooled, memory_order_relaxed)) return NULL;
    acquire();
    suz_arena_chunk **candidate = &pool;
    while (*candidate && (*candidate)->capacity < size) candidate = &(*candidate)->next;
    suz_arena_chunk *chunk = *candidate;
    if (chunk) *candidate = chunk->next;
    atomic_store_explicit(&pooled, pool != NULL, memory_order_relaxed);
    release();
    return chunk;
}

/* 添字の符号を別に渡し、u64の最大値と負のi64の双方を切り詰めず診断する。 */
_Noreturn void suz_array_bounds(const char *source, size_t line, size_t column, size_t dimension, uint64_t index, bool negative, int32_t length) {
    suz_panic_begin(source, line, column);
    suz_log_text("array index out of bounds: dimension=", sizeof("array index out of bounds: dimension=") - 1);
    suz_log_u64(dimension);
    suz_log_text(" index=", sizeof(" index=") - 1);
    if (negative) {
        suz_log_text("-", 1);
        index = UINT64_C(0) - index;
    }
    suz_log_u64(index);
    suz_log_text(" length=", sizeof(" length=") - 1);
    suz_log_u64((uint64_t)length);
    suz_log_text(" [rt.array-bounds]", sizeof(" [rt.array-bounds]") - 1);
    suz_panic_end();
}

/* 切り出しを含む書き込み経路では、失敗した範囲の両端を元の符号で報告する。 */
_Noreturn void suz_array_slice_bounds(const char *source, size_t line, size_t column, uint64_t start, bool start_negative, uint64_t end, bool end_negative, int32_t length) {
    suz_panic_begin(source, line, column);
    suz_log_text("array slice out of bounds: start=", sizeof("array slice out of bounds: start=") - 1);
    if (start_negative) {
        suz_log_text("-", 1);
        start = UINT64_C(0) - start;
    }
    suz_log_u64(start);
    suz_log_text(" end=", sizeof(" end=") - 1);
    if (end_negative) {
        suz_log_text("-", 1);
        end = UINT64_C(0) - end;
    }
    suz_log_u64(end);
    suz_log_text(" length=", sizeof(" length=") - 1);
    suz_log_u64((uint64_t)length);
    suz_log_text(" [rt.array-bounds]", sizeof(" [rt.array-bounds]") - 1);
    suz_panic_end();
}

/* 実引数をすべて評価した後、本体の入口で同じ寸法名の一致を検査する。 */
_Noreturn void suz_array_dimensions(const char *source, size_t line, size_t column, const char *name, int32_t expected, int32_t actual) {
    suz_panic_begin(source, line, column);
    suz_log_text("array dimensions differ: ", sizeof("array dimensions differ: ") - 1);
    suz_log_text(name, strlen(name));
    suz_log_text(" expected=", sizeof(" expected=") - 1);
    suz_log_u64((uint64_t)expected);
    suz_log_text(" actual=", sizeof(" actual=") - 1);
    suz_log_u64((uint64_t)actual);
    suz_log_text(" [rt.array-dimensions]", sizeof(" [rt.array-dimensions]") - 1);
    suz_panic_end();
}

/* mainが返ってから全ブロックを解放する。明示的なarenaの巻き戻しは再利用のため
   記憶領域を保持するが、プログラムの終了境界では保持する必要がない。 */
void suz_arena_destroy(void) {
    for (suz_arena_chunk *chunk = suz_arena.first; chunk != NULL;) {
        suz_arena_chunk *next = chunk->next;
        suz_env_free(chunk);
        chunk = next;
    }
    for (suz_arena_chunk *chunk = pool; chunk != NULL;) {
        suz_arena_chunk *next = chunk->next;
        suz_env_free(chunk);
        chunk = next;
    }
    pool = NULL;
    atomic_store_explicit(&pooled, false, memory_order_relaxed);
    suz_arena = (suz_arena_state){0};
}

_Noreturn void suz_arena_overflow(const char *source, size_t line, size_t column) {
    suz_panic(source, line, column, "arena size calculation overflow [rt.arena-allocation]");
}

static _Noreturn void allocation_failed(uint64_t capacity, const char *source, size_t line, size_t column) {
    suz_panic_begin(source, line, column);
    suz_log_text("arena allocation failed: requested=", sizeof("arena allocation failed: requested=") - 1);
    suz_log_u64(capacity);
    suz_log_text(" [rt.arena-storage]", sizeof(" [rt.arena-storage]") - 1);
    suz_panic_end();
}

static suz_arena_chunk *allocate(uint64_t capacity, const char *source, size_t line, size_t column) {
    size_t bytes;
    if (capacity > SIZE_MAX || ckd_add(&bytes, (size_t)capacity, offsetof(suz_arena_chunk, bytes))) {
        suz_arena_overflow(source, line, column);
    }
    suz_arena_chunk *chunk = suz_env_alloc(bytes);
    if (chunk == NULL) allocation_failed(capacity, source, line, column);
    chunk->next = NULL;
    chunk->capacity = (size_t)capacity;
#ifdef SUZ_ARENA_ASAN
    __asan_poison_memory_region(chunk->bytes, chunk->capacity);
#endif
    return chunk;
}

#ifdef SUZ_ARENA_ASAN
void suz_arena_poison_reclaimed(suz_arena_chunk *saved, size_t used, suz_arena_cursor current) {
    if (current.current == NULL) return;
    suz_arena_chunk *chunk = saved ? saved : *head();
    /* 途中のブロックには使用位置を保存していない。既に毒の未使用部分も含めて
       末尾まで塗り直す。現在のブロックは使用位置まででよく、単一ブロック内の
       小さなarenaの回収で大容量の未使用領域を毎回塗り直すことを避ける。 */
    for (;;) {
        size_t end = chunk == current.current ? current.used : chunk->capacity;
        __asan_poison_memory_region(chunk->bytes + used, end - used);
        if (chunk == current.current) break;
        chunk = chunk->next;
        used = 0;
    }
}
#endif

suz_arena_cursor suz_arena_storage_init(uint64_t initial, uint64_t grow, uint64_t limit, const char *source, size_t line, size_t column) {
    assert(suz_arena.first == NULL);
    if (limit != 0 && initial > limit) initial = limit;
    suz_arena.grow = grow;
    suz_arena.limit = limit;
    if (initial == 0) return (suz_arena_cursor){0};
    suz_arena_chunk *chunk = allocate(initial, source, line, column);
    suz_arena.first = chunk;
    suz_arena.total = initial;
    suz_arena.blocks = 1;
    return (suz_arena_cursor){chunk->bytes, chunk->capacity, 0, chunk};
}

_Noreturn void suz_arena_capacity_exceeded(size_t size, const char *source, size_t line, size_t column) {
    suz_panic_begin(source, line, column);
    suz_log_text("arena capacity exceeded: reserved=", sizeof("arena capacity exceeded: reserved=") - 1);
    suz_log_u64(suz_arena.total);
    suz_log_text(", limit=", sizeof(", limit=") - 1);
    if (suz_arena.limit) suz_log_u64(suz_arena.limit);
    else suz_log_text("unlimited", sizeof("unlimited") - 1);
    suz_log_text(", grow=", sizeof(", grow=") - 1);
    suz_log_u64(suz_arena.grow);
    suz_log_text(", requested=", sizeof(", requested=") - 1);
    suz_log_u64(size);
    suz_log_text(" [rt.arena-allocation]", sizeof(" [rt.arena-allocation]") - 1);
    suz_panic_end();
}

suz_arena_cursor suz_arena_expand(suz_arena_chunk *current, size_t size, const char *source, size_t line, size_t column) {
    if (size > SIZE_MAX - offsetof(suz_arena_chunk, bytes)) suz_arena_overflow(source, line, column);
    suz_arena_chunk **unused = current ? &current->next : head();
    suz_arena_chunk **candidate = unused;
    while (*candidate && (*candidate)->capacity < size) candidate = &(*candidate)->next;
    suz_arena_chunk *chunk = *candidate;
    if (chunk) {
        /* 未使用の列から適合するものだけを取り出す。小さいブロックも後続で再利用できる。 */
        *candidate = chunk->next;
    } else if ((chunk = take(size)) == NULL) {
        if (suz_arena.grow == 0) suz_arena_capacity_exceeded(size, source, line, column);
        uint64_t capacity = size > suz_arena.grow ? size : suz_arena.grow;
        /* 上限の検査と集計を一体で行い、子が同時に上限を超えて確保しないようにする。 */
        acquire();
        uint64_t remaining = (suz_arena.limit ? suz_arena.limit : UINT64_MAX) - suz_arena.total;
        if (capacity > remaining) capacity = remaining;
        if (capacity < size) {
            release();
            suz_arena_capacity_exceeded(size, source, line, column);
        }
        suz_arena.total += capacity;
        ++suz_arena.blocks;
        release();
        chunk = allocate(capacity, source, line, column);
    }
    chunk->next = *unused;
    *unused = chunk;
    return (suz_arena_cursor){chunk->bytes, chunk->capacity, size, chunk};
}

_Noreturn void suz_textbuf_length_failure(uint64_t scalars, suz_text_location location) {
    suz_panic_begin(location.source, location.line, location.column);
    suz_log_text("text length exceeded: scalars=", sizeof("text length exceeded: scalars=") - 1);
    suz_log_u64(scalars);
    suz_log_text(" limit=2147483647 [rt.arena-allocation]", sizeof(" limit=2147483647 [rt.arena-allocation]") - 1);
    suz_panic_end();
}
