#include <stdatomic.h>
#include "suz_parse.h"
#include "suz_char.h"
#include "suz_text.h"
#include "suz_runtime.h"
#include "suz_env.h"

#include <string.h>
#include <stdlib.h>

/* 開番地法の索引（[runtime.symbol-intern]）。容量とスロットを一緒に公開し、別の世代の組を読ませない。
   スロットには、内容を書き終えた実体をreleaseで公開し、検索はacquireで読む。 */
typedef struct suz_symbol_table suz_symbol_table;
struct suz_symbol_table {
    uint64_t capacity;
    /* 作り直す前の索引。検索中のスレッドが読んでいるかもしれないので解放しない（[runtime.symbol-accounting]）。 */
    suz_symbol_table *retired;
    _Atomic(suz_text) slots[];
};

/* tableは登録のロックなしで読む。それ以外は、ワーカーの起動後は登録のロックを保持して読み書きする。 */
static struct {
    _Atomic(suz_symbol_table *) table;
    uint64_t count;
    uint64_t used;
    uint64_t limit;
} pool;

static char *decimal(char *out, uint64_t value) {
    char digits[20];
    size_t count = 0;
    do {
        digits[count++] = (char)('0' + value % 10);
        value /= 10;
    } while (value != 0);
    while (count != 0) *out++ = digits[--count];
    return out;
}

static char *literal(char *out, const char *text) {
    while (*text != '\0') *out++ = *text++;
    return out;
}

static _Noreturn void length_failure(suz_text_location location) {
    suz_panic(location.source, location.line, location.column,
              "symbol length exceeds the supported range [rt.symbol-allocation]");
}

static uint64_t add(uint64_t left, uint64_t right, suz_text_location location) {
    if (right > UINT64_MAX - left) length_failure(location);
    return left + right;
}

static size_t allocation_size(uint64_t size, suz_text_location location) {
    if (size > SIZE_MAX) length_failure(location);
    return (size_t)size;
}

static void *allocate(uint64_t size, bool retained, suz_text_location location) {
    size_t request = allocation_size(size, location);
    /* 一時領域の確保では、登録のロックの外からプール使用量を読まない。 */
    uint64_t total = retained ? add(pool.used, size, location) : 0;
    if (retained && pool.limit != 0 && total > pool.limit) {
        /* 固定領域で、三つのu64値とこれらの文字列に足りる。
           メモリ不足の報告で、アロケーターへ追加のメモリを要求してはならない。 */
        char reason[192];
        char *out = literal(reason, "symbol pool limit exceeded: limit=");
        out = decimal(out, pool.limit);
        out = literal(out, ", used=");
        out = decimal(out, pool.used);
        out = literal(out, ", required=");
        out = decimal(out, size);
        out = literal(out, " [rt.symbol-allocation]");
        *out = '\0';
        suz_panic(location.source, location.line, location.column, reason);
    }
    void *memory = suz_env_alloc(request);
    if (memory == NULL) {
        suz_panic(location.source, location.line, location.column,
                  "symbol memory allocation failed [rt.symbol-allocation]");
    }
    if (retained) pool.used = total;
    return memory;
}

void suz_symbol_pool_init(uint64_t limit) {
    pool.limit = limit;
}

uint64_t suz_symbol_pool_used(void) {
    return pool.used;
}

/* [rt.len-limit] 個数はバイト長以下なのでuint64_tであふれない。
   計数とハッシュのループを終えた後、一度だけ上限を検査する。 */
static void check_scalar_count(uint64_t scalars, suz_text_location location) {
    if (scalars > INT32_MAX) length_failure(location);
}

static uint32_t hash_bytes(const char *bytes, uint64_t length, uint64_t *scalars, suz_text_location location) {
    uint32_t hash = UINT32_C(2166136261);
    *scalars = 0;
    for (uint64_t i = 0; i < length; ++i) {
        unsigned char byte = (unsigned char)bytes[i];
        if ((byte & 0xc0) != 0x80) ++*scalars;
        hash ^= byte;
        hash *= UINT32_C(16777619);
    }
    check_scalar_count(*scalars, location);
    return hash;
}

/* 同じ内容の実体か、なければ空きスロットの位置を返す。ロックなしでも、作り直し中の古い索引でも読める。 */
static uint64_t slot_for(suz_symbol_table *table, uint32_t hash, const char *bytes, uint64_t length) {
    uint64_t mask = table->capacity - 1;
    uint64_t index = hash & mask;
    for (;;) {
        suz_text entry = atomic_load_explicit(&table->slots[index], memory_order_acquire);
        if (entry == NULL) return index;
        if (entry->hash == hash && entry->length == length &&
            (length == 0 || memcmp(entry->bytes, bytes, (size_t)length) == 0)) return index;
        index = (index + 1) & mask;
    }
}

static suz_text find(suz_symbol_table *table, uint32_t hash, const char *bytes, uint64_t length) {
    if (table == NULL) return NULL;
    return atomic_load_explicit(&table->slots[slot_for(table, hash, bytes, length)], memory_order_acquire);
}

/* 登録のロックを保持して呼ぶ。新しい索引を作って公開する。古い索引は保持し、使用量から差し引かない。 */
static suz_symbol_table *grow(suz_symbol_table *old, suz_text_location location) {
    uint64_t old_capacity = old == NULL ? 0 : old->capacity;
    uint64_t capacity = old_capacity == 0 ? 16 : add(old_capacity, old_capacity, location);
    if (capacity > (UINT64_MAX - sizeof(suz_symbol_table)) / sizeof(_Atomic(suz_text))) length_failure(location);
    uint64_t size = sizeof(suz_symbol_table) + capacity * sizeof(_Atomic(suz_text));
    suz_symbol_table *table = allocate(size, true, location);
    table->capacity = capacity;
    table->retired = old;
    /* NULLの表現を全ビット0と仮定せず、NULLで初期化する。公開前なので、ほかのスレッドは読まない。 */
    for (uint64_t i = 0; i < capacity; ++i) atomic_init(&table->slots[i], NULL);
    for (uint64_t i = 0; i < old_capacity; ++i) {
        suz_text entry = atomic_load_explicit(&old->slots[i], memory_order_relaxed);
        if (entry != NULL) {
            uint64_t index = slot_for(table, entry->hash, entry->bytes, entry->length);
            atomic_store_explicit(&table->slots[index], entry, memory_order_relaxed);
        }
    }
    atomic_store_explicit(&pool.table, table, memory_order_release);
    return table;
}

/* 登録のロックを保持して呼ぶ。最新の索引でもう一度探し、なければ登録する。 */
static suz_text insert(const char *bytes, uint64_t length, uint64_t scalars, uint32_t hash,
                       bool constant, suz_text_location location) {
    suz_symbol_table *table = atomic_load_explicit(&pool.table, memory_order_relaxed);
    /* 古い索引で見つからなかった場合も、ほかのスレッドが先に登録していれば、その実体を返す。
       上限に達していても、登録済みの実体は返す（[symbol.template-evaluation]）。 */
    suz_text existing = find(table, hash, bytes, length);
    if (existing != NULL) return existing;
    if (table == NULL || pool.count >= table->capacity / 2) table = grow(table, location);
    uint64_t size = constant ? sizeof(struct suz_text_entry)
                            : add(sizeof(struct suz_text_entry), length, location);
    struct suz_text_entry *entry = allocate(size, true, location);
    entry->length = length;
    entry->scalars = scalars;
    entry->hash = hash;
    if (constant) {
        entry->bytes = bytes;
    } else {
        char *body = (char *)(entry + 1);
        if (length != 0) memcpy(body, bytes, (size_t)length);
        entry->bytes = body;
    }
    /* 内容を書き終えてから公開する。 */
    atomic_store_explicit(&table->slots[slot_for(table, hash, bytes, length)], entry, memory_order_release);
    ++pool.count;
    return entry;
}

/* 登録済みの内容は、登録のロックを取らずに探す。見つからなければ、ワーカーの起動後は登録のロックを
   取ってから登録する（[runtime.parallel-shared]）。ハッシュとスカラー値の個数は1回だけ求める。 */
suz_text suz_text_intern(const char *bytes, uint64_t length, bool constant,
                         suz_text_location location) {
    allocation_size(length, location);
    uint64_t scalars;
    uint32_t hash = hash_bytes(bytes, length, &scalars, location);
    suz_text found = find(atomic_load_explicit(&pool.table, memory_order_acquire), hash, bytes, length);
    if (found != NULL) return found;
    if (!atomic_load_explicit(&suz_threaded, memory_order_relaxed)) {
        return insert(bytes, length, scalars, hash, constant, location);
    }
    suz_shared_acquire(SUZ_SHARED_SYMBOL);
    suz_text result = insert(bytes, length, scalars, hash, constant, location);
    suz_shared_release(SUZ_SHARED_SYMBOL);
    return result;
}

const char *suz_text_bytes(suz_text value) {
    return value->bytes;
}

uint64_t suz_text_length(suz_text value) {
    return value->length;
}

int suz_text_compare(suz_text left, suz_text right) {
    if (left == right) return 0;
    uint64_t common = left->length < right->length ? left->length : right->length;
    int order = common == 0 ? 0 : memcmp(left->bytes, right->bytes, (size_t)common);
    if (order != 0) return order;
    return (left->length > right->length) - (left->length < right->length);
}

void suz_text_buffer_append(suz_text_buffer *buffer, const char *bytes,
                            uint64_t length, suz_text_location location) {
    uint64_t needed = add(buffer->length, length, location);
    allocation_size(needed, location);
    if (needed > buffer->capacity) {
        uint64_t capacity = buffer->capacity == 0 ? 64 : buffer->capacity;
        while (capacity < needed) {
            if (capacity > SIZE_MAX / 2 || capacity > UINT64_MAX / 2) {
                capacity = needed;
                break;
            }
            capacity *= 2;
        }
        char *memory = allocate(capacity, false, location);
        if (buffer->length != 0) memcpy(memory, buffer->bytes, (size_t)buffer->length);
        suz_env_free(buffer->bytes);
        buffer->bytes = memory;
        buffer->capacity = capacity;
    }
    if (length != 0) memcpy(buffer->bytes + buffer->length, bytes, (size_t)length);
    buffer->length = needed;
}

void suz_text_buffer_dispose(suz_text_buffer *buffer) {
    suz_env_free(buffer->bytes);
    *buffer = (suz_text_buffer){0};
}

size_t suz_text_format_u64(uint64_t value, char output[20]) {
    return (size_t)(decimal(output, value) - output);
}

size_t suz_text_format_i64(int64_t value, char output[20]) {
    char *cursor = output;
    if (value < 0) *cursor++ = '-';
    return (size_t)(decimal(cursor, value < 0 ? UINT64_C(0) - (uint64_t)value : (uint64_t)value) - output);
}

void suz_text_buffer_u64(suz_text_buffer *buffer, uint64_t value, suz_text_location location) {
    char digits[20];
    size_t length = (size_t)(decimal(digits, value) - digits);
    suz_text_buffer_append(buffer, digits, length, location);
}

void suz_text_buffer_i64(suz_text_buffer *buffer, int64_t value, suz_text_location location) {
    if (value < 0) suz_text_buffer_append(buffer, "-", 1, location);
    suz_text_buffer_u64(buffer, value < 0 ? UINT64_C(0) - (uint64_t)value : (uint64_t)value, location);
}

suz_text suz_text_from_parsed(const char *bytes, uint64_t length, suz_text_location location) {
    if (memchr(bytes, '\\', (size_t)length) == NULL) {
        return suz_text_intern(bytes + 1, length - 2, false, location);
    }
    suz_text_buffer buffer = {0};
    suz_text_buffer_append(&buffer, bytes, length, location);
    uint64_t consumed, decoded;
    /* 検証の段階で、この不変の範囲そのものを確認済み。 */
    bool valid = suz_parse_string(bytes, length, &consumed, buffer.bytes, &decoded);
    if (!valid || consumed != length) abort();
    suz_text result = suz_text_intern(buffer.bytes, decoded, false, location);
    suz_text_buffer_dispose(&buffer);
    return result;
}


suz_text_view suz_text_as_view(suz_text value) {
    return (suz_text_view){value->bytes, value->length, value->scalars, NULL};
}

bool suz_text_slice(suz_text_view value, uint64_t start, uint64_t end,
                    suz_text_view *output) {
    if (start > end || end > value.scalars) return false;
    if (value.length == value.scalars) {
        *output = (suz_text_view){start == 0 ? value.bytes : value.bytes + start,
                                  end - start, end - start, value.storage};
        return true;
    }
    uint64_t byte = 0;
    for (uint64_t scalar = 0; scalar < start; ++scalar) {
        do { ++byte; } while (byte < value.length &&
                              ((unsigned char)value.bytes[byte] & 0xc0) == 0x80);
    }
    uint64_t first = byte;
    if (end == value.scalars) {
        byte = value.length;
    } else {
        for (uint64_t scalar = start; scalar < end; ++scalar) {
            do { ++byte; } while (byte < value.length &&
                                  ((unsigned char)value.bytes[byte] & 0xc0) == 0x80);
        }
    }
    *output = (suz_text_view){first == 0 ? value.bytes : value.bytes + first,
                              byte - first, end - start, value.storage};
    return true;
}

bool suz_text_index(suz_text_view value, uint64_t index, uint32_t *output) {
    if (index >= value.scalars) return false;
    if (value.length == value.scalars) {
        *output = (unsigned char)value.bytes[index];
        return true;
    }
    suz_text_view scalar;
    if (!suz_text_slice(value, index, index + 1, &scalar)) return false;
    uint64_t width;
    return suz_char_decode(scalar.bytes, scalar.length, output, &width);
}

bool suz_text_view_equal(suz_text_view left, suz_text_view right) {
    return left.length == right.length &&
           (left.length == 0 || left.bytes == right.bytes ||
            memcmp(left.bytes, right.bytes, (size_t)left.length) == 0);
}

int suz_text_view_compare(suz_text_view left, suz_text_view right) {
    uint64_t common = left.length < right.length ? left.length : right.length;
    int order = common == 0 ? 0 : memcmp(left.bytes, right.bytes, (size_t)common);
    if (order != 0) return order;
    return (left.length > right.length) - (left.length < right.length);
}
