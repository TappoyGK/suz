#ifndef SUZ_PARALLEL_H
#define SUZ_PARALLEL_H

/* parallelを含む生成Cだけが取り込む（[runtime.parallel]）。確保位置は生成Cの翻訳単位の
   スレッドごとの変数なので、子の確保先の切り替えと引き継ぎはこのヘッダーのinline関数で行う。 */
#include "suz_arena.h"
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct suz_parallel_task suz_parallel_task;
struct suz_parallel_task {
    /* 生成Cの翻訳単位で子を実行する入口。確保位置を子専用の列へ切り替える。 */
    void (*invoke)(suz_parallel_task *task);
    void (*run)(void *environment, uint64_t *error);
    void *environment;
    uint64_t error;
    /* 子が使ったブロックの列と、戻ったときの確保位置。 */
    suz_arena_chunk *first;
    suz_arena_cursor cursor;
    /* 待ち行列と完了の状態。suz_parallel.cのミューテックスで保護する。 */
    suz_parallel_task *previous;
    suz_parallel_task *next;
    atomic_bool claimed;
    bool queued;
    bool done;
};

/* ワーカーを起動できない場合は、与えた位置で [rt.parallel-start] のパニックとする。 */
void suz_parallel_init(uint64_t degree, bool prestart, const char *source, uint32_t line,
                       uint32_t column);
/* parallel for の1つのチャンク（[runtime.parallel-for]）。反復の位置 [start, end) を記述順に実行する。 */
typedef struct {
    void *environment;
    size_t start;
    size_t end;
} suz_parallel_range;
/* 反復数 count を分けるチャンクの数（1以上 count 以下）。 */
size_t suz_parallel_chunks(size_t count);
/* 子をすべて実行し、完了を待つ。呼び出し元のスレッドも記述順に子を取って実行する。 */
void suz_parallel_execute(suz_parallel_task *tasks, size_t count, const char *source, uint32_t line,
                          uint32_t column);

static void suz_parallel_invoke(suz_parallel_task *task) {
    suz_arena_cursor saved = suz_arena_position;
    suz_arena_chunk **saved_chain = suz_arena_chain;
#ifdef SUZ_LOG_ARENA
    /* 親の計測には子の確保を含めない（[runtime.parallel-shared]）。 */
    size_t saved_report = suz_arena_report_position;
    size_t saved_peak = suz_arena_report_peak;
#endif
    task->first = NULL;
    suz_arena_chain = &task->first;
    suz_arena_position = (suz_arena_cursor){0};
    task->run(task->environment, &task->error);
    task->cursor = suz_arena_position;
    suz_arena_position = saved;
    suz_arena_chain = saved_chain;
#ifdef SUZ_LOG_ARENA
    suz_arena_report_position = saved_report;
    suz_arena_report_peak = saved_peak;
#endif
}

/* 記述順で最初の0でないエラーを返す。0ならすべての子が成功した（[runtime.parallel-fail]）。 */
static inline uint64_t suz_parallel(suz_parallel_task *tasks, size_t count, const char *source,
                                    uint32_t line, uint32_t column) {
    /* 親の回収済みのブロックを子へ渡す。 */
    suz_arena_chunk **parent = suz_arena_chain ? suz_arena_chain : &suz_arena.first;
    suz_arena_chunk **unused = suz_arena_position.current ? &suz_arena_position.current->next : parent;
    suz_arena_pool_put(*unused);
    *unused = NULL;
    for (size_t i = 0; i < count; ++i) {
        tasks[i].invoke = suz_parallel_invoke;
        tasks[i].error = 0;
        tasks[i].first = NULL;
        tasks[i].previous = NULL;
        tasks[i].next = NULL;
        atomic_init(&tasks[i].claimed, false);
        tasks[i].queued = false;
        tasks[i].done = false;
    }
    suz_parallel_execute(tasks, count, source, line, column);
    /* 子の列を記述順に親の現在のブロックの直後へつなぎ、確保位置を最後の子へ進める。 */
    uint64_t error = 0;
    for (size_t i = 0; i < count; ++i) {
        if (error == 0) error = tasks[i].error;
        suz_arena_chunk *last = tasks[i].cursor.current;
        if (last == NULL) {
            suz_arena_pool_put(tasks[i].first);
            continue;
        }
        suz_arena_pool_put(last->next);
        last->next = NULL;
        *unused = tasks[i].first;
        unused = &last->next;
        suz_arena_position = tasks[i].cursor;
    }
    return error;
}

#endif
