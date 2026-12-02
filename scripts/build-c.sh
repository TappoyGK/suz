#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
fail() { printf '%s\n' "$1" >&2; exit 2; }
usage='Usage: build-c.sh INPUT.c -o OUTPUT [-O0|-O2] [--env ENV.c] [--include-dir DIR] [--library-dir DIR] [--link-library NAME] [--link-object FILE]'
[[ $# -ge 1 ]] || fail "$usage"
source_file="$1"
shift
[[ "$source_file" != -* ]] || fail "$usage"
output_file=''
optimization='-O0'
optimization_set=false
environment_file="$repo_dir/runtime/suz_env.c"
environment_set=false
# emit-cはこの配列へ絶対パス化した引数を保存する。追加指定はその後ろへ連結する。
ffi_args=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        -o)
            [[ $# -ge 2 && -z "$output_file" ]] || fail "$usage"
            output_file="$2"
            shift 2
            ;;
        -O0|-O2)
            [[ "$optimization_set" == false ]] || fail 'Duplicate optimization option.'
            optimization="$1"
            optimization_set=true
            shift
            ;;
        --include-dir|--library-dir|--link-library|--link-object)
            option="$1"
            [[ $# -ge 2 && -n "$2" && "$2" != -* ]] || fail "Expected a value after $option [tool.ffi-options]"
            value="$2"
            if [[ "$option" == --link-library ]]; then
                [[ "$value" =~ ^[a-zA-Z0-9_+.][-a-zA-Z0-9_+.]*$ ]] || fail 'Invalid library name [tool.ffi-options]'
                ffi_args+=("-l$value")
            else
                [[ "$value" == /* ]] || value="./$value"
                case "$option" in
                    --include-dir) ffi_args+=(-I "$value") ;;
                    --library-dir) ffi_args+=(-L "$value") ;;
                    --link-object) ffi_args+=(-Xlinker "$value") ;;
                esac
            fi
            shift 2
            ;;
        --env)
            [[ $# -ge 2 && "$environment_set" == false ]] || fail "$usage"
            [[ "$2" != -* ]] || fail "$usage"
            environment_file="$2"
            environment_set=true
            shift 2
            ;;
        *) fail "Unsupported C build option: $1 [tool.build-settings]" ;;
    esac
done
[[ -n "$output_file" ]] || fail "$usage"
[[ ! -e "$output_file" && ! -L "$output_file" ]] || fail 'Output path already exists.'
for variable in CFLAGS CPPFLAGS LDFLAGS; do
    [[ -z "${!variable:-}" ]] || fail "$variable is not accepted; use SUZ_CFLAGS and -O0 or -O2 [tool.build-settings]"
done
# シェルの展開は行わない。改行も区切りとし、各項目を独立した引数として保持する。
extra_flags=()
while IFS= read -r line; do
    IFS=$' \t\r\v\f' read -r -a words <<< "$line"
    for flag in "${words[@]+"${words[@]}"}"; do
        [[ -n "$flag" ]] || continue
        allowed=false
        while IFS= read -r entry; do
            [[ -n "$entry" && "$entry" != \#* ]] || continue
            if [[ "$entry" == *= ]]; then
                [[ "$flag" == "$entry"* && "$flag" != "$entry" ]] || continue
                if [[ "$entry" == '-fsanitize=' ]]; then
                    value="${flag#*=}"
                    [[ "$value" =~ ^(address|undefined)(,(address|undefined))*$ ]] || continue
                fi
                allowed=true
            elif [[ "$flag" == "$entry" ]]; then
                allowed=true
            fi
        done < "$repo_dir/scripts/cflags.txt"
        [[ "$allowed" == true ]] || fail "Unsupported SUZ_CFLAGS flag: $flag [tool.extra-flags]"
        extra_flags+=("$flag")
    done
done <<< "${SUZ_CFLAGS:-}"
# 相対ファイル名が「@」で始まっても、パスとして渡す。
[[ "$source_file" == /* ]] || source_file="./$source_file"
[[ "$environment_file" == /* ]] || environment_file="./$environment_file"
[[ "$output_file" == /* ]] || output_file="./$output_file"
runtime="$repo_dir/runtime"
# 生成Cが計測を使う場合だけ実装をリンクする。通常の実行ファイルへ計測関数を残さない。
report_sources=()
if grep -q '^#define SUZ_LOG_ARENA 1$' "$source_file"; then
    report_sources+=("$runtime/suz_arena_report.c")
fi
# Clangの既定設定に依存せず、選択中の開発環境のSDKをコンパイルとリンクに使う。
sdk_args=()
if [[ "$(uname -s)" == Darwin ]]; then
    sdk_path="$(xcrun --sdk macosx --show-sdk-path)" || fail 'Cannot locate macOS SDK using xcrun; install Xcode Command Line Tools: xcode-select --install [tool.prerequisites]'
    [[ "$sdk_path" == /* && -d "$sdk_path" ]] || fail "Invalid macOS SDK path: $sdk_path [tool.prerequisites]"
    sdk_args=(-isysroot "$sdk_path")
fi
# コンパイル用の探索引数と、順序を保つ必要のあるリンク引数を分ける。
include_args=()
link_args=()
i=0
while (( i < ${#ffi_args[@]} )); do
    option="${ffi_args[$i]}"
    if [[ "$option" == -I ]]; then
        include_args+=("$option" "${ffi_args[$((i + 1))]}")
        i=$((i + 2))
    elif [[ "$option" == -L || "$option" == -Xlinker ]]; then
        link_args+=("$option" "${ffi_args[$((i + 1))]}")
        i=$((i + 2))
    else
        link_args+=("$option")
        i=$((i + 1))
    fi
done
jobs="${SUZ_BUILD_JOBS:-}"
if [[ -z "$jobs" ]]; then
    jobs="$(getconf _NPROCESSORS_ONLN 2>/dev/null)" || jobs=1
    [[ "$jobs" =~ ^[0-9]+$ && "$jobs" == *[1-9]* ]] || jobs=1
else
    [[ "$jobs" =~ ^[0-9]+$ && "$jobs" == *[1-9]* ]] || fail "Invalid SUZ_BUILD_JOBS '$jobs': expected a positive decimal integer [tool.c-build]"
fi
# 先頭の0を除き、整数演算の桁あふれを避けて翻訳単位数で上限を取る。
jobs="${jobs#"${jobs%%[!0]*}"}"
sources=("$source_file" "$runtime/suz_runtime.c" "$runtime/suz_arena.c"
    "$runtime/suz_text.c" "$runtime/suz_parse.c" "$runtime/suz_parse_float.c"
    "$runtime/suz_parse_struct.c" "$environment_file" "$runtime/suz_float.c"
    "$runtime/suz_format_float.c" "$runtime/third_party/ryu/ryu/f2s.c"
    "$runtime/third_party/ryu/ryu/d2s.c" "${report_sources[@]+"${report_sources[@]}"}")
if (( ${#jobs} > 2 )); then jobs=${#sources[@]}; else jobs=$((10#$jobs)); fi
if (( jobs == 1 )); then
    "${CC:-clang}" "${extra_flags[@]+"${extra_flags[@]}"}" "${sdk_args[@]+"${sdk_args[@]}"}" \
        -std=c23 -Wall -Wextra -Werror "$optimization" \
        -fhonor-nans -fhonor-infinities -ffp-contract=off -fdenormal-fp-math=ieee \
        -iquote "$runtime" -iquote "$runtime/third_party/ryu" \
        "${include_args[@]+"${include_args[@]}"}" "${sources[@]}" \
        "${link_args[@]+"${link_args[@]}"}" -lm -o "$output_file" || {
        printf '%s\n' 'Clang compilation or linking failed [tool.c-compiler]' >&2
        exit 4
    }
    exit 0
fi
build_dir="$(mktemp -d "${TMPDIR:-/tmp}/suz-c-build.XXXXXX")" || fail 'Cannot create build directory [tool.temporary]'
pids=()
cleanup() {
    # 途中で終了しても、子が使っているオブジェクトや診断ファイルを先に消さない。
    for pid in "${pids[@]+"${pids[@]}"}"; do wait "$pid" || true; done
    rm -rf -- "$build_dir"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
objects=()
failed=false
batch_start=0
while (( batch_start < ${#sources[@]} )); do
    batch_end=$((batch_start + jobs))
    (( batch_end <= ${#sources[@]} )) || batch_end=${#sources[@]}
    pids=()
    for ((i=batch_start; i<batch_end; i++)); do
        object="$build_dir/unit-$i.o"
        objects+=("$object")
        # externの<...>には内部ヘッダーを公開せず、引用符のincludeだけで探索する。
        "${CC:-clang}" "${extra_flags[@]+"${extra_flags[@]}"}" "${sdk_args[@]+"${sdk_args[@]}"}" \
            -std=c23 -Wall -Wextra -Werror "$optimization" \
            -fhonor-nans -fhonor-infinities -ffp-contract=off -fdenormal-fp-math=ieee \
            -iquote "$runtime" -iquote "$runtime/third_party/ryu" \
            "${include_args[@]+"${include_args[@]}"}" -c "${sources[$i]}" -o "$object" \
            > "$build_dir/$i.log" 2>&1 &
        pids+=("$!")
    done
    for pid in "${pids[@]}"; do wait "$pid" || failed=true; done
    pids=()
    for ((i=batch_start; i<batch_end; i++)); do cat "$build_dir/$i.log" >&2; done
    batch_start=$batch_end
done
if [[ "$failed" == true ]]; then
    printf '%s\n' 'Clang compilation failed [tool.c-compiler]' >&2
    exit 4
fi
"${CC:-clang}" "${extra_flags[@]+"${extra_flags[@]}"}" "${sdk_args[@]+"${sdk_args[@]}"}" \
    "$optimization" "${objects[@]}" "${link_args[@]+"${link_args[@]}"}" -lm -o "$output_file" || {
    printf '%s\n' 'Clang linking failed [tool.c-compiler]' >&2
    exit 4
}
