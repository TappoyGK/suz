#ifndef SUZ_CONFIG_H
#define SUZ_CONFIG_H

#if !defined(__clang__)
#error "Clang required [runtime.c-check]"
#endif
#if !defined(__STDC_VERSION__) || __STDC_VERSION__ < 202311L
#error "C23 required; compile with -std=c23 [runtime.c-check]"
#endif

#include <float.h>
#include <limits.h>
#include <stdint.h>
#include <stdckdint.h>

#if !defined(BITINT_MAXWIDTH) || BITINT_MAXWIDTH < 128
#error "Clang with 128-bit _BitInt support required [runtime.c-check]"
#endif
#if !defined(__STDC_VERSION_STDCKDINT_H__) || __STDC_VERSION_STDCKDINT_H__ < 202311L
#error "C23 checked integer arithmetic required [runtime.c-check]"
#endif
#if !defined(__has_embed)
#error "C23 #embed required [runtime.c-check]"
#endif
/* len_t から size_t への変換を、常に成功する拡大変換にする（[len.type-widen]）。 */
#if SIZE_MAX < 2147483647
#error "size_t must represent every len_t value [runtime.c-check]"
#endif

/* 原子セル（[runtime.atomic]）は、ARMv8.1 の LSE 命令とロックのない原子操作で実装する。 */
#if !defined(__ARM_FEATURE_ATOMICS)
#error "ARMv8.1 LSE atomic instructions required [runtime.c-check]"
#endif
#include <stdatomic.h>
#if ATOMIC_BOOL_LOCK_FREE != 2 || ATOMIC_CHAR_LOCK_FREE != 2 || ATOMIC_SHORT_LOCK_FREE != 2 || \
    ATOMIC_INT_LOCK_FREE != 2 || ATOMIC_LLONG_LOCK_FREE != 2
#error "lock-free atomics for 8-, 16-, 32- and 64-bit values required [runtime.c-check]"
#endif

/* フラグの指定履歴ではなく、最終的に危険な設定が残っている場合を拒否する。 */
#if defined(__FAST_MATH__) || (defined(__FINITE_MATH_ONLY__) && __FINITE_MATH_ONLY__ > 0)
#error "unsafe floating-point optimization [runtime.unsafe-math]"
#endif

/* 入口で初期化した環境に従い、各演算を分離したまま実行する。
   pragmaだけではNaN・無限大を無視する設定やcontract=fastを抑止できない。
   ビルド時に-fhonor-nans、-fhonor-infinities、-ffp-contract=offも指定する。 */
#pragma float_control(precise, on)
#pragma STDC FP_CONTRACT OFF

_Static_assert(CHAR_BIT == 8, "8-bit bytes required [runtime.c-target]");
_Static_assert(FLT_RADIX == 2 && FLT_MANT_DIG == 24 && FLT_MAX_EXP == 128 &&
               FLT_MIN_EXP == -125 && sizeof(float) == sizeof(uint32_t),
               "IEEE binary32 required [runtime.c-target]");
_Static_assert(DBL_MANT_DIG == 53 && DBL_MAX_EXP == 1024 && DBL_MIN_EXP == -1021 &&
               sizeof(double) == sizeof(uint64_t),
               "IEEE binary64 required [runtime.c-target]");
_Static_assert(FLT_EVAL_METHOD == 0,
               "evaluation at the expression type's precision required [runtime.float-environment]");
_Static_assert(FLT_HAS_SUBNORM == 1 && DBL_HAS_SUBNORM == 1,
               "subnormal values required [runtime.c-target]");

#endif
