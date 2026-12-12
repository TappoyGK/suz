#include "suz_parallel.h"
#include "suz_runtime.h"
#include <pthread.h>
#include <sched.h>
#include <time.h>
#include <unistd.h>

/* 試験用：同期の境界でほかのスレッドへ譲り、取得・完了・睡眠の競合を起こしやすくする。
   通常のビルドでは何もしない。 */
#ifdef SUZ_PARALLEL_STRESS
#define STRESS_POINT() sched_yield()
#else
#define STRESS_POINT() ((void)0)
#endif

/* 1回の `parallel`・`parallel for` の子の集まり（[runtime.parallel-schedule]）。呼び出し元のスタックに置く。 */
typedef struct group group;
struct group {
    suz_parallel_task *tasks;
    size_t count;
    /* 次に取る子の位置。原子的な加算で取り、1つの子を1回だけ割り当てる。
       count 以上なら、取れる子はもう残っていない（実行中の子は残りうる）。 */
    atomic_size_t next;
    /* 以下は mutex で保護する。 */
    group *previous;
    group *following;
    /* 公開中の一覧にあるか。外した後は、ワーカーが新しく参加しない。 */
    bool listed;
    /* 参加中のワーカーの数。参加したワーカーは、取った子をすべて終えてから抜ける。 */
    size_t participants;
    /* 呼び出し元が、参加中のワーカーが抜けるのを待って眠っているか。 */
    bool waiting;
    pthread_cond_t finished;
};

/* 公開中の一覧・参加と離脱・睡眠と起床・ワーカーの起動は、このミューテックスで保護する。
   子の取得と実行では取らない（[runtime.parallel-schedule]）。 */
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t work = PTHREAD_COND_INITIALIZER;
static group *head;
static group *tail;
static size_t degree = 1;
static bool started;
/* 仕事を待って眠っているワーカーの数と、そのうち起こしたがまだ起きていないものの数。
   起こしたワーカーを数えておき、同じワーカーを別の集まりのために重ねて起こさない。 */
static size_t sleeping;
static size_t wakeups;
/* 公開中の集まりの数。眠る前に待つワーカーが、mutexを取らずに読む。 */
static atomic_size_t listed;
/* 眠る前に短く待っているワーカーがいるか。待つワーカーは多くても1つに限る。mutexを保持して読み書きする。 */
static bool spinning;
/* 眠る前に新しい公開を待つ時間の上限（ナノ秒）。 */
#define SPIN_NANOSECONDS 50000

static inline void relax(void) {
#if defined(__aarch64__)
    __asm__ __volatile__("yield");
#elif defined(__x86_64__)
    __asm__ __volatile__("pause");
#endif
}

static uint64_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

/* ログの出力とシンボルプールの登録の排他（[runtime.parallel-shared]）。保持する時間は1回の受け渡しか
   1回の登録なので、空くまで少しの回数だけ読み取りで待ち、それでも空かなければ条件変数で眠って待つ。
   解放のたびに眠っているスレッドを起こすと、短い保持のたびに眠りと起床が起き、並列度1より遅くなる。
   そこで、起こしたスレッドがまだ取得を試していない間は、次の解放では起こさない。獲得の順は保証しない。 */
/* 眠る前に読み取りで待つ回数。 */
#define SPIN 128
typedef struct {
    atomic_bool held;
    /* 起こしたが、まだ取得を試していないスレッドがある。 */
    atomic_bool waking;
    atomic_size_t sleepers;
    pthread_mutex_t mutex;
    pthread_cond_t wake;
} shared_lock;
static shared_lock shared[2] = {
    {false, false, 0, PTHREAD_MUTEX_INITIALIZER, PTHREAD_COND_INITIALIZER},
    {false, false, 0, PTHREAD_MUTEX_INITIALIZER, PTHREAD_COND_INITIALIZER},
};

static void acquire_shared(suz_shared_lock which) {
    shared_lock *lock = &shared[which];
    for (int i = 0; i < SPIN; ++i) {
        if (!atomic_load_explicit(&lock->held, memory_order_relaxed) &&
            !atomic_exchange_explicit(&lock->held, true, memory_order_acquire)) return;
        relax();
    }
    /* 眠る数は、このミューテックスを保持して増減する。数に入ったスレッドは、ミューテックスを
       保持しているか、条件変数で眠っているかのどちらかなので、解放する側がミューテックスを取って
       起こせば、必ず眠っているスレッドに届く。 */
    pthread_mutex_lock(&lock->mutex);
    atomic_fetch_add_explicit(&lock->sleepers, 1, memory_order_seq_cst);
    while (atomic_exchange_explicit(&lock->held, true, memory_order_seq_cst)) {
        pthread_cond_wait(&lock->wake, &lock->mutex);
        /* 起こされたスレッドは、取得を試す前に知らせを戻す。失敗すれば、次の解放で再び起こされる。 */
        atomic_store_explicit(&lock->waking, false, memory_order_seq_cst);
    }
    atomic_fetch_sub_explicit(&lock->sleepers, 1, memory_order_relaxed);
    pthread_mutex_unlock(&lock->mutex);
}

static void release_shared(suz_shared_lock which) {
    shared_lock *lock = &shared[which];
    atomic_store_explicit(&lock->held, false, memory_order_seq_cst);
    /* 起こしたスレッドがまだ取得を試していない間は、起こさない。そのスレッドが取得に失敗すれば、
       その時点の保持者の解放で起こす。 */
    if (atomic_load_explicit(&lock->sleepers, memory_order_seq_cst) == 0 ||
        atomic_load_explicit(&lock->waking, memory_order_seq_cst)) return;
    pthread_mutex_lock(&lock->mutex);
    if (atomic_load_explicit(&lock->sleepers, memory_order_relaxed) != 0 &&
        !atomic_load_explicit(&lock->waking, memory_order_relaxed)) {
        atomic_store_explicit(&lock->waking, true, memory_order_relaxed);
        pthread_cond_signal(&lock->wake);
    }
    pthread_mutex_unlock(&lock->mutex);
}

/* 子の本体は通常のC関数として再帰や外部関数を呼ぶため、主スレッドに近い大きさのスタックを使う。 */
#define STACK_SIZE ((size_t)8 * 1024 * 1024)

static inline size_t claim(group *g) {
    /* 子の記録と環境は、公開（mutex）の前に書いてあり、参加（mutex）で見える。
       番号の取得そのものには順序の制約が要らない。 */
    return atomic_fetch_add_explicit(&g->next, 1, memory_order_relaxed);
}

/* mutexを保持して呼ぶ。眠っていて、まだ起こしていないワーカーがいれば1つだけ起こす。 */
static void wake_one(void) {
    /* 短く待っているワーカーがいれば、そのワーカーが公開を見つけるので起こさない。 */
    if (spinning || sleeping <= wakeups) return;
    ++wakeups;
    pthread_cond_signal(&work);
}

/* mutexを保持して呼ぶ。 */
static void unlist(group *g) {
    if (!g->listed) return;
    if (g->previous) g->previous->following = g->following;
    else head = g->following;
    if (g->following) g->following->previous = g->previous;
    else tail = g->previous;
    g->previous = g->following = NULL;
    g->listed = false;
    atomic_fetch_sub_explicit(&listed, 1, memory_order_relaxed);
}

static void *worker(void *unused) {
    (void)unused;
    pthread_mutex_lock(&mutex);
    for (;;) {
        group *g = head;
        if (g == NULL && !spinning) {
            /* 眠る前に、上限の時間まで、mutexを取らずに新しい公開を待つ。待つのは1つのワーカーだけで、
               上限を過ぎたら眠る。待ち終えたら、mutexの下で一覧を確かめ直す。 */
            spinning = true;
            pthread_mutex_unlock(&mutex);
            uint64_t deadline = now() + SPIN_NANOSECONDS;
            for (unsigned n = 1; atomic_load_explicit(&listed, memory_order_relaxed) == 0; ++n) {
                relax();
                if (n % 64 == 0 && now() >= deadline) break;
            }
            pthread_mutex_lock(&mutex);
            spinning = false;
            continue;
        }
        if (g == NULL) {
            ++sleeping;
            pthread_cond_wait(&work, &mutex);
            --sleeping;
            /* 擬似的な起床でも、起こした数の見込みを減らす。多めに起こすことはあっても、取りこぼしはない
               （子は呼び出し元が自分で進めるので、起床は進行に要らない）。 */
            if (wakeups > 0) --wakeups;
            continue;
        }
        size_t i = claim(g);
        if (i >= g->count) {
            /* 取れる子が残っていない。一覧から外し、次の集まりを探す。 */
            unlist(g);
            continue;
        }
        ++g->participants;
        /* 取れる子がまだ残っていれば、本体を実行する前に、次のワーカーを1つ起こす（連鎖の起床）。 */
        if (i + 1 < g->count) wake_one();
        pthread_mutex_unlock(&mutex);
        STRESS_POINT();
        do {
            g->tasks[i].invoke(&g->tasks[i]);
            STRESS_POINT();
        } while ((i = claim(g)) < g->count);
        pthread_mutex_lock(&mutex);
        unlist(g);
        /* 子の結果・エラー・確保先は、このmutexの解放で呼び出し元へ見える。 */
        if (--g->participants == 0 && g->waiting) pthread_cond_signal(&g->finished);
    }
    return NULL;
}

static void start(const char *source, uint32_t line, uint32_t column) {
    if (started) return;
    started = true;
    /* 排他の関数とsuz_threadedはワーカーより前に設定し、ワーカーの作成で後続のスレッドへ見えるようにする。 */
    suz_shared_acquire = acquire_shared;
    suz_shared_release = release_shared;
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
    /* 子が1つか並列度が1なら、公開も起床も待機もせず、呼び出し元だけで実行する。 */
    bool published = degree > 1 && count > 1;
    group g = {.tasks = tasks, .count = count};
    /* 公開する前に、呼び出し元が最初の子を自分の分として取っておく。 */
    atomic_init(&g.next, published ? 1 : 0);
    if (published) {
        pthread_mutex_lock(&mutex);
        start(source, line, column);
        g.previous = tail;
        if (tail) tail->following = &g;
        else head = &g;
        tail = &g;
        g.listed = true;
        atomic_fetch_add_explicit(&listed, 1, memory_order_relaxed);
        /* 起こすのは1つだけにする。起きたワーカーは、子が残っていれば次の1つを起こす。
           小さい仕事は、起きたワーカーが参加する前に呼び出し元が終えることが多い。 */
        wake_one();
        pthread_mutex_unlock(&mutex);
    }
    /* ワーカーを待たずに、最初の子と、まだ取られていない子を取って実行する。入れ子の `parallel` で待つ
       スレッドも、自分が待つ集まりの子をここで進めるので、ワーカーが足りなくても止まらない。 */
    if (published) {
        tasks[0].invoke(&tasks[0]);
        STRESS_POINT();
    }
    for (size_t i; (i = claim(&g)) < count;) {
        tasks[i].invoke(&tasks[i]);
        STRESS_POINT();
    }
    if (!published) return;
    pthread_mutex_lock(&mutex);
    /* 新しい参加を止めてから、参加中のワーカーが取った子を終えて抜けるのを待つ。
       抜けた後は、どのワーカーもこの集まりを指さないので、スタックから外してよい。 */
    unlist(&g);
    if (g.participants > 0) {
        pthread_cond_init(&g.finished, NULL);
        g.waiting = true;
        while (g.participants > 0) pthread_cond_wait(&g.finished, &mutex);
        pthread_cond_destroy(&g.finished);
    }
    pthread_mutex_unlock(&mutex);
}
