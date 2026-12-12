#include "suz_parallel.h"
#include "suz_runtime.h"
#include <pthread.h>
#include <unistd.h>

/* 待ち行列・完了の通知・ワーカーの起動は、すべてこのミューテックスで保護する
   （[runtime.parallel-schedule]）。 */
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t work = PTHREAD_COND_INITIALIZER;
static pthread_cond_t finished = PTHREAD_COND_INITIALIZER;
static suz_parallel_task *head;
static suz_parallel_task *tail;
static size_t degree = 1;
static bool started;
/* 完了を待って眠っているスレッドの数。0なら完了の通知を省く。 */
static size_t waiting;
/* 仕事を待って眠っているワーカーの数。 */
static size_t idle;

/* 子の本体は通常のC関数として再帰や外部関数を呼ぶため、主スレッドに近い大きさのスタックを使う。 */
#define STACK_SIZE ((size_t)8 * 1024 * 1024)

static void unlink_task(suz_parallel_task *task) {
    if (task->previous) task->previous->next = task->next;
    else head = task->next;
    if (task->next) task->next->previous = task->previous;
    else tail = task->previous;
    task->previous = task->next = NULL;
    task->queued = false;
}

/* 呼び出し時にmutexを保持し、戻るときも保持している。取得できなければ何もしない。 */
static void execute(suz_parallel_task *task) {
    if (task->queued) unlink_task(task);
    bool expected = false;
    if (!atomic_compare_exchange_strong(&task->claimed, &expected, true)) return;
    pthread_mutex_unlock(&mutex);
    task->invoke(task);
    pthread_mutex_lock(&mutex);
    task->done = true;
    if (waiting > 0) pthread_cond_broadcast(&finished);
}

static void *worker(void *unused) {
    (void)unused;
    pthread_mutex_lock(&mutex);
    for (;;) {
        while (head == NULL) {
            ++idle;
            pthread_cond_wait(&work, &mutex);
            --idle;
        }
        execute(head);
    }
    return NULL;
}

static void start(const char *source, uint32_t line, uint32_t column) {
    if (started) return;
    started = true;
    /* ワーカーより前に立て、ワーカーの作成で後続のスレッドへ見えるようにする。 */
    atomic_store_explicit(&suz_threaded, true, memory_order_relaxed);
    pthread_attr_t attributes;
    if (pthread_attr_init(&attributes) != 0) suz_panic(source, line, column, "cannot start parallel workers [rt.parallel-start]");
    pthread_attr_setstacksize(&attributes, STACK_SIZE);
    pthread_attr_setdetachstate(&attributes, PTHREAD_CREATE_DETACHED);
    for (size_t i = 1; i < degree; ++i) {
        pthread_t thread;
        if (pthread_create(&thread, &attributes, worker, NULL) != 0) {
            suz_panic(source, line, column, "cannot start parallel workers [rt.parallel-start]");
        }
    }
    pthread_attr_destroy(&attributes);
}

void suz_parallel_init(uint64_t requested, bool prestart, const char *source, uint32_t line,
                       uint32_t column) {
    if (requested == 0) {
        long online = sysconf(_SC_NPROCESSORS_ONLN);
        requested = online > 0 ? (uint64_t)online : 1;
    }
    degree = (size_t)requested;
    if (prestart && degree > 1) {
        pthread_mutex_lock(&mutex);
        start(source, line, column);
        pthread_mutex_unlock(&mutex);
    }
}

size_t suz_parallel_chunks(size_t count) {
    /* 並列度は suz_parallel_init で決まり、その後は変わらない。 */
    size_t chunks = degree > 1 ? degree * 4 : 1;
    if (chunks > 1024) chunks = 1024;
    if (chunks > count) chunks = count;
    return chunks == 0 ? 1 : chunks;
}

void suz_parallel_execute(suz_parallel_task *tasks, size_t count, const char *source, uint32_t line,
                          uint32_t column) {
    pthread_mutex_lock(&mutex);
    if (degree > 1 && count > 1) {
        start(source, line, column);
        for (size_t i = 1; i < count; ++i) {
            tasks[i].previous = tail;
            tasks[i].next = NULL;
            if (tail) tail->next = &tasks[i];
            else head = &tasks[i];
            tail = &tasks[i];
            tasks[i].queued = true;
        }
        /* 積んだ子の数と眠っているワーカーの数の小さい方だけ起こす。全員を起こすなら1回で済ませる。 */
        size_t wake = count - 1 < degree - 1 ? count - 1 : degree - 1;
        if (wake >= idle) {
            if (idle > 0) pthread_cond_broadcast(&work);
        } else {
            for (size_t i = 0; i < wake; ++i) pthread_cond_signal(&work);
        }
    }
    /* 自分の子のうち、まだ誰も取っていないものを記述順に実行する。 */
    for (size_t i = 0; i < count; ++i) execute(&tasks[i]);
    /* ほかのスレッドが実行中の子だけを待つ。 */
    for (size_t i = 0; i < count; ++i) {
        while (!tasks[i].done) {
            ++waiting;
            pthread_cond_wait(&finished, &mutex);
            --waiting;
        }
    }
    pthread_mutex_unlock(&mutex);
}
