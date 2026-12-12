# ファイルの埋め込み

[目次と書式](../spec-cases.md)

この分野の例は、保存した各例のソースファイル自身を埋め込む。内容を用意する必要がある例（BOM・CRLF・NUL・不正なUTF-8・空ファイル・シンボリックリンク・大きさの上限・出力の自己完結）は `compiler/tests/spec_cases/embeds.rs` で検証する。

### embed-001 ソースファイル自身を埋め込む
- 主根拠：`[embed.decl]`
- 補助根拠：`[embed.type]`・`[embed.text]`
- 結果：正常終了 102

パスは、式を書いたソースファイルのあるディレクトリを基準に解決する。この例は自身のソースファイルを `text` と `.[u8]` の両方で埋め込む。内容はASCIIだけなので、スカラー値の個数とバイト数は等しい。先頭のバイトは `f`（102）である。

```suz
fix SOURCE: text = embed_text "embed-001.suz"
fix BYTES = embed_bytes "embed-001.suz"

fn main() -> u8 {
    if len SOURCE != len BYTES {
        return 1
    }
    return BYTES.[0]
}
```

### embed-002 埋め込みの定数を切り出す
- 主根拠：`[embed.const]`
- 補助根拠：`[embed.bytes]`
- 結果：正常終了 123

埋め込みは定数式であり、トップレベルの `fix` で切り出せる。`HEAD` は先頭の3バイト `fix` で、長さは3である。`x`（120）に長さを足した123を返す。

```suz
fix BYTES = embed_bytes "embed-002.suz"
fix HEAD = BYTES.[0:3]

fn main() -> u8 {
    fix name: text = embed_text "embed-002.suz"
    if (name.[0:3] or "") != "fix" {
        return 1
    }
    return HEAD.[2] + (len HEAD as u8 or 0)
}
```

### embed-003 範囲外の定数添字を拒否する
- 主根拠：`[embed.bytes]`
- 補助根拠：`[array.constant-index]`
- 結果：コンパイルエラー `[array.constant-index]` 4:17

埋め込んだバイト列の長さはコンパイル時に分かる。このファイルより大きな定数の添字は、`or` がなければコンパイルエラーである。

```suz
fix BYTES = embed_bytes "embed-003.suz"

fn main() -> u8 {
    return BYTES.[100000]
}
```

### embed-004 存在しないファイルを拒否する
- 主根拠：`[embed.file]`
- 補助根拠：`[embed.const]`
- 結果：コンパイルエラー `[embed.file]` 2:16

関数の中の埋め込みも、検査の前に解決する。主診断位置は埋め込みのキーワードである。

```suz
fn main() -> u8 {
    fix data = embed_bytes "missing.bin"
    return 0
}
```

### embed-005 親ディレクトリへのパスを拒否する
- 主根拠：`[embed.path]`
- 補助根拠：`[ffi.header]`
- 結果：コンパイルエラー `[embed.path]` 1:24

パスの要素に `..` を書けない。主診断位置は開き二重引用符である。

```suz
fix DATA = embed_bytes "../embed-005.suz"

fn main() -> u8 {
    return 0
}
```

### embed-006 絶対パスを拒否する
- 主根拠：`[embed.path]`
- 結果：コンパイルエラー `[embed.path]` 1:24

パスは相対パスに限る。

```suz
fix DATA = embed_bytes "/etc/hosts"

fn main() -> u8 {
    return 0
}
```

### embed-007 パスに式を書けない
- 主根拠：`[embed.path]`
- 補助根拠：`[embed.decl]`
- 結果：コンパイルエラー `[embed.path]` 2:23

パスは式ではなく、キーワードの直後に二重引用符で書く字句である。定数名を書いても、その値をパスとして使わない。主診断位置はキーワードの次のトークンである。

```suz
fix NAME = "embed-007.suz"
fix DATA = embed_text NAME

fn main() -> u8 {
    return 0
}
```

### embed-008 大文字・小文字の違う綴りを拒否する
- 主根拠：`[embed.file]`
- 補助根拠：`[embed.path]`
- 結果：コンパイルエラー `[embed.file]` 1:12

パスの各要素は、ディレクトリの項目名とバイト単位で一致しなければならない。大文字・小文字を区別しないファイルシステムでも、この綴りは拒否する。

```suz
fix DATA = embed_bytes "EMBED-008.suz"

fn main() -> u8 {
    return 0
}
```

### embed-009 呼び出さない関数の実行しない分岐も検査する
- 主根拠：`[embed.const]`
- 補助根拠：`[embed.file]`
- 結果：コンパイルエラー `[embed.file]` 3:20

ファイルの解決は、呼び出さない関数や実行しない分岐に書いた式にも行う。

```suz
fn unused() -> i64 {
    if false {
        return len embed_bytes "missing.bin"
    }
    return 0
}

fn main() -> u8 {
    return 0
}
```

### embed-010 埋め込みの違反を本体の違反より先に選ぶ
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[embed.file]`
- 結果：コンパイルエラー `[embed.file]` 2:12

埋め込みの段階は本体の段階より先である。1行目の型の違反より後ろにあっても、埋め込むファイルの違反を主エラーとする。

```suz
fix WRONG: u8 = true
fix DATA = embed_bytes "missing.bin"

fn main() -> u8 {
    return 0
}
```

### embed-011 埋め込んだバイト列に書き込めない
- 主根拠：`[embed.type]`
- 補助根拠：`[array.readonly]`
- 結果：コンパイルエラー `[array.readonly]` 3:10

`embed_bytes` の値は読み取り専用の配列参照である。

```suz
fn main() -> u8 {
    fix data = embed_bytes "embed-011.suz"
    data#[0] = 1
    return 0
}
```

### embed-012 埋め込んだバイト列を反復と実行時の添字で読む
- 主根拠：`[embed.bytes]`
- 補助根拠：`[array.lifetime]`
- 結果：正常終了 10

埋め込んだバイト列は、ほかの読み取り専用の配列と同じく、反復と実行時の添字で読める。最後のバイトは、ソースファイル末尾の改行（10）である。

```suz
fix BYTES = embed_bytes "embed-012.suz"

fn main() -> u8 {
    for i in 0..<len BYTES {
        if BYTES.[i] == 0 {
            return 1
        }
    }
    return BYTES.[len BYTES - 1]
}
```

### embed-013 埋め込みの長さを値域制限型の上限にする
- 主根拠：`[embed.const]`
- 補助根拠：`[range.bounds]`・`[const.expression]`
- 結果：正常終了

埋め込みの式は定数式なので、値域制限型の上下限にも書ける。値域制限型の宣言にだけ書いた埋め込みも、ほかの埋め込みと同じに解決する。

```suz
range Offset: u32 = 0..<(len embed_bytes "embed-013.suz" as u32 or 1)

fn main() -> u8 {
    fix first: Offset = 0
    if first != 0 {
        return 1
    }
    return 0
}
```

### embed-014 値域制限型の上限の埋め込みが見つからない
- 主根拠：`[embed.file]`
- 補助根拠：`[range.bounds]`
- 結果：コンパイルエラー `[embed.file]` 1:30

値域制限型の上下限に書いた埋め込みにも、ファイルの解決の規則を適用する。

```suz
range Offset: u32 = 0..<(len embed_bytes "missing.bin" as u32 or 1)

fn main() -> u8 {
    return 0
}
```
