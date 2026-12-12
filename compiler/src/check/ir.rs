//! 意味検査で得たIRを定義する。ASTの名前を番号へ解決し、式の型・値域・失敗時の処理を保持してC生成へ渡す。
//!
//! 利用元: [`crate::check`]、[`crate::codegen`]。

use crate::ast::{BinaryOperator, ComparisonOperator, Location, LogicalOperator, Type};

/// 配列専用の補助情報をまとめ、ほかの式・文のIRの格納サイズを増やさない。
#[derive(Clone)]
pub(crate) struct ArrayMetadata {
    /// 定数式を複製しても、同じ配列のlenを識別するための寸法の由来。
    pub origins: Vec<(Location, usize)>,
    /// 内側からの定数の要素数。対象C環境のsizeofでもコンパイル時に検査する。
    pub constant_counts: Vec<u64>,
    /// 列挙子キー初期化の記述順から宣言順スロット番号への対応。通常配列・反復初期化では空。
    pub slots: Vec<usize>,
    /// 各次元の下限オフセット（値域制限型次元では `L`、それ以外は `0`）。定数評価で 0 始まり添字へ換算する。
    pub dim_offsets: Vec<i128>,
}

/// 反復中の確保位置と、文のarenaを置ける反復かどうかを保持する。
pub(crate) struct ArenaWarning {
    pub location: Location,
    pub message: String,
    pub related: Vec<crate::Diagnostic>,
    pub suggest_inner_arena: bool,
}

/// [`crate::ast::Program`] の意味検査結果。
/// 型・名前を解決した関数、入口の関数番号、文字列定数と診断候補を保持する。
/// 型宣言はASTの表現を共有し、関数は必要な汎用型の具体化も含めてC生成へ渡す。
pub(crate) struct CheckedProgram {
    /// つないだソースの各ファイルの行の範囲（両端を含む）と表示名。実行時の位置に使う
    /// （[module.diagnostics]）。空ならエントリのファイルだけ。
    pub source_files: Vec<(usize, usize, String)>,
    pub arrays: crate::ast::arrays::Types,
    pub external_base: usize,
    pub externs: Vec<crate::ast::ExternFunction>,
    /// `interrupt fn` の関数番号。Cから呼ぶ入口のラッパーを作る（[interrupt.pass]）。
    pub interrupts: Vec<usize>,
    /// 作成・操作したつまみの値の型（[runtime.knob]）。
    pub knobs: std::collections::BTreeSet<crate::ast::KnobLeaf>,
    pub function_types: Vec<crate::ast::FunctionType>,
    /// 整数除算を含む浮動小数点演算の警告候補。
    pub division_warnings: Vec<Location>,
    pub float_sat_nan_warnings: Vec<Location>,
    /// 反復の外へ残らず、外側のArenaへ蓄積する確保。
    pub arena_warnings: Vec<ArenaWarning>,
    /// 保証済みの配列アクセスに付いた不要なorハンドラの警告候補。
    pub array_handler_warnings: Vec<(Location, Vec<crate::Diagnostic>)>,
    /// 定数として決まる比較の位置と結果。
    pub comparison_warnings: Vec<(Location, bool)>,
    /// 実行開始時に登録する文字列定数。
    pub constant_texts: std::collections::BTreeSet<SharedText>,
    /// C固有整数型のトップレベルfixの初期値（整数リテラル）。
    pub c_integer_constants: Vec<CheckedExpression>,
    /// 生成Cへ `#embed` で読み込むファイル。
    pub embeds: Vec<std::rc::Rc<crate::embed::File>>,
    /// 起動時の初期化失敗を報告するmainの位置。
    pub main_location: Location,
    pub structs: Vec<crate::ast::StructDeclaration>,
    pub enums: Vec<crate::ast::EnumDeclaration>,
    pub functions: Vec<CheckedFunction>,
    /// Cの入口から呼び出す関数の番号。
    pub main_id: usize,
    /// 明示的な失敗処理のない整数演算の位置。警告設定の適用に使う。
    pub unhandled_arithmetic: Vec<Location>,
}
/// [`crate::ast::Function`] を検査・具体化した関数。
/// 名前を関数番号へ置き換え、仮引数と戻り値の型、本体のIRを保持する。
#[derive(Clone)]
pub(crate) struct CheckedFunction {
    /// 計測結果に表示するソース上の関数名。
    pub name: String,
    /// 宣言の位置。具体化した関数は、型引数を持つ宣言の位置（[interrupt.effect] の候補の順）。
    /// 寿命の要約だけの項目は、行0。
    pub location: crate::ast::Location,
    /// 関数群がそろうまで保持する寿命制約。呼び出し要約の検査後に取り除く。
    pub lifetime: Option<super::arena::LifetimeBody>,
    pub mutable_receiver: bool,
    pub id: usize,
    pub parameters: Vec<Type>,
    pub result: Type,
    pub fallible: bool,
    pub statements: Vec<CheckedStatement>,
    /// `suz:` のモジュールの関数の、コンパイラの実装（[module.namespaces]）。
    /// `statements` の代わりに、生成Cの関数の本体に置くCの文の並び。
    pub builtin: Option<std::rc::Rc<str>>,
}
/// [`crate::ast::Statement`] の検査結果。
/// 束縛と参照を番号へ解決し、束縛・代入の型を確定する。
/// 式内の失敗時returnは専用の文へ移し、C生成で制御を組み立てられるようにする。
/// 型検査済みの `for`・`rev` 文の反復対象。
#[derive(Clone)]
pub(crate) enum CheckedForTarget {
    Range {
        start: Box<CheckedExpression>,
        end: Box<CheckedExpression>,
        inclusive: bool,
    },
    Array(Box<CheckedExpression>),
    Text(Box<CheckedExpression>),
    TypeRange {
        ty: Type,
        lo: i128,
        hi: i128,
    },
}

/// 型検査済みの `for`・`rev` 文。`CheckedStatement` 全体のサイズを抑えるため `Box` で保持する。
#[derive(Clone)]
pub(crate) struct CheckedFor {
    pub location: Location,
    pub index: Option<(usize, Type)>,
    pub id: usize,
    pub variable_type: Type,
    /// `_` と書いた添字・値。名前を束縛しないので、生成Cでローカル変数を作らない（[for.variable]）。
    pub discard_index: bool,
    pub discard_value: bool,
    pub target: CheckedForTarget,
    pub reverse: bool,
    pub body: Vec<CheckedStatement>,
}

/// メモリ効率を高めるため、大きな列挙子の式をBoxに置き、全ての文の格納サイズを抑える。
/// 検査済みmatchのパターン。範囲パターンは境界証明のため両端を保持し、生成Cで省略できる端をフラグで示す。
#[derive(Clone)]
pub(crate) enum CheckedMatchPattern {
    Wildcard,
    Value(CheckedExpression),
    Range {
        start: Box<CheckedExpression>,
        end: Box<CheckedExpression>,
        inclusive: bool,
        omit_start: bool,
        omit_end: bool,
    },
}

/// 失敗時returnの式は、検査中に作ったBoxをそのまま使う。
/// `parallel` の子。本体は親の関数の局所変数の番号を使い、生成Cでは別の関数へ切り出す。
#[derive(Clone)]
pub(crate) struct CheckedSpawn {
    pub statements: Vec<CheckedStatement>,
    /// 本体が使う、`parallel` より外の局所変数（番号の昇順）。
    pub captures: Vec<SpawnCapture>,
}

#[derive(Clone, Copy)]
pub(crate) struct SpawnCapture {
    pub id: usize,
    /// 親での型。
    pub outer: crate::ast::Type,
    /// 子の本体での型。書き換え可能な参照は読み取り専用になる（[parallel.share]）。
    pub inner: crate::ast::Type,
}

#[derive(Clone)]
pub(crate) enum CheckedStatement {
    Arena {
        location: Location,
        body: Vec<CheckedStatement>,
        end: Location,
    },
    Store {
        target: Box<CheckedExpression>,
        id: usize,
        value: Box<CheckedExpression>,
        body: Vec<CheckedStatement>,
        location: Location,
    },
    ArrayBulkWrite(Box<CheckedBulkWrite>),
    ArrayAxisBulkWrite(Box<CheckedAxisBulkWrite>),

    Ignore(Box<crate::ast::Ignore>),
    Recover(CheckedExpression),
    Fail(CheckedExpression),
    HandleCall {
        id: usize,
        call: Box<CheckedExpression>,
        handler: Box<CallHandler>,
    },
    SliceReturn {
        location: Location,
        id: usize,
        operation: CheckedExpression,
        return_value: Box<CheckedExpression>,
    },
    Log {
        level: crate::ast::LogLevel,
        parts: Vec<crate::ast::TemplatePart<CheckedExpression>>,
        location: Location,
        constant_texts: std::collections::BTreeSet<SharedText>,
    },
    Expression(CheckedExpression),
    Match {
        id: usize,
        target: Box<CheckedExpression>,
        arms: Vec<(CheckedMatchPattern, Vec<CheckedStatement>)>,
        pattern_warnings: Vec<Location>,
    },
    For(Box<CheckedFor>),
    ArithmeticReturn {
        location: Location,
        id: usize,
        operation: CheckedExpression,
        return_value: Box<CheckedExpression>,
    },
    CastReturn {
        return_location: Location,
        location: Location,
        kind: crate::ast::CastKind,
        id: usize,
        ty: Type,
        operand: Box<CheckedExpression>,
        return_value: Box<CheckedExpression>,
    },
    Loop {
        location: Location,
        condition: Option<CheckedExpression>,
        body: Vec<CheckedStatement>,
    },
    Break,
    Continue,
    If {
        branches: Vec<(CheckedExpression, Vec<CheckedStatement>)>,
        otherwise: Option<Vec<CheckedStatement>>,
    },
    Block(Vec<CheckedStatement>),
    Objection(Vec<CheckedStatement>),
    /// 出口で実行する後始末。生成Cでは各出口へ展開する。
    Defer {
        error: bool,
        body: Vec<CheckedStatement>,
    },
    /// 子を並行に実行し、すべての完了を待つ。失敗した子があれば記述順で最初のエラーで失敗する。
    Parallel {
        location: Location,
        spawns: Vec<CheckedSpawn>,
    },
    /// `parallel for`（[parallel.for]）。対象は開始時に一度だけ評価し、反復を並行に実行する。
    /// 失敗した反復があれば、通常の `for` の反復順で最初のエラーで失敗する。
    ParallelFor {
        location: Location,
        body: Box<CheckedFor>,
        /// 本体が使う、`parallel for` より外の局所変数（番号の昇順）。
        captures: Vec<SpawnCapture>,
    },
    Binding {
        location: Location,
        mutable: bool,
        id: usize,
        ty: Type,
        // 型とソース位置の追加で全ての文が肥大化しないよう、初期値を別に保持する。
        initializer: Box<CheckedExpression>,
    },
    Assign {
        location: Location,
        // フィールド経路の各段で、通常の構造体かC構造体かを判定するための元変数の型。
        root_type: Type,
        fields: Vec<usize>,
        id: usize,
        ty: Type,
        value: Box<CheckedExpression>,
    },
    Return {
        value: CheckedExpression,
        location: Location,
    },
}
/// 1次元配列への一括書き込みの検査済みIR。
#[derive(Clone)]
pub(crate) struct CheckedBulkWrite {
    pub target: CheckedExpression,
    pub start: Option<CheckedExpression>,
    pub end: Option<CheckedExpression>,
    pub slice: bool,
    pub slice_proven: bool,
    pub slice_location: Location,
    /// 左から右の評価順でループ前に1回だけ評価する入力（配列参照・ブロードキャストスカラー）。
    pub inputs: Vec<BulkInput>,
    /// 複合代入時に書き込み先の現在要素を参照する仮ローカルID。
    pub out_elem_id: Option<usize>,
    /// マスク付き書き込みの要素ごとの条件。
    pub mask: Option<CheckedMask>,
    /// 要素ごとの書き込み値。配列入力は`elem_id`、スカラーは`local_id`の`Local`で参照する。
    pub element_value: CheckedExpression,
    pub location: Location,
}

/// 一括書き込みのマスク条件。要素ごとの比較と論理演算（`&`・`|`・`^`・`~`）を表す。
#[derive(Clone)]
pub(crate) enum CheckedMask {
    Leaf(Box<CheckedExpression>),
    And(Box<CheckedMask>, Box<CheckedMask>),
    Or(Box<CheckedMask>, Box<CheckedMask>),
    Xor(Box<CheckedMask>, Box<CheckedMask>),
    Not(Box<CheckedMask>),
}

/// 一括書き込みのループ前に1回だけ評価する入力。
#[derive(Clone)]
pub(crate) enum BulkInput {
    Array {
        array_id: usize,
        elem_id: usize,
        expr: CheckedExpression,
        lengths_proven: Vec<bool>,
        location: Location,
    },
    Scalar {
        local_id: usize,
        expr: CheckedExpression,
    },
}

/// 軸束縛による多次元配列の一括書き込みの検査済みIR。
#[derive(Clone)]
pub(crate) struct CheckedAxisBulkWrite {
    pub iteration_location: Location,
    pub target: CheckedExpression,
    /// 左辺の軸変数（外側から内側）。
    pub axes: Vec<CheckedBulkAxis>,
    /// 準備評価の対象となる軸付きアクセス（左辺評価後、ソース左から右の順）。
    pub inputs: Vec<AxisBulkInput>,
    /// 複合代入時に書き込み先の現在要素を参照する仮ローカルID。
    pub out_elem_id: Option<usize>,
    /// 要素ごとの書き込み値。
    pub element_value: CheckedExpression,
    pub location: Location,
}

/// 軸束縛の一括書き込みにおける1つの軸変数。
#[derive(Clone)]
pub(crate) struct CheckedBulkAxis {
    pub local_id: usize,
    pub ty: Type,
}

/// 軸束縛の一括書き込みで準備評価する配列アクセス。
#[derive(Clone)]
pub(crate) struct AxisBulkInput {
    pub array_id: usize,
    pub elem_id: usize,
    pub expr: CheckedExpression,
    pub slots: Vec<AxisIndexSlot>,
    pub location: Location,
}

/// 準備評価対象の配列アクセスにおける1次元分の添字。
#[derive(Clone)]
pub(crate) enum AxisIndexSlot {
    /// 左辺で束縛した軸変数（`axis_index` は `axes` 内の添字）。
    Axis {
        axis_index: usize,
        length_proven: bool,
    },
    /// 軸変数に依存しない固定添字。
    Fixed {
        local_id: usize,
        expr: CheckedExpression,
        bounds_proven: bool,
        location: Location,
    },
}

/// 一括演算による新しい配列の確保と初期化（`new #[=> 式]`、`new #[y, x => 式]` 等）の検査済みIR。
#[derive(Clone)]
pub(crate) struct CheckedArrayBulkInit {
    pub kind: CheckedBulkInitKind,
    pub element_value: CheckedExpression,
    pub location: Location,
}

/// 一括生成配列の軸なし形と軸指定形の分岐。
#[derive(Clone)]
pub(crate) enum CheckedBulkInitKind {
    Unindexed {
        inputs: Vec<BulkInput>,
    },
    Axes {
        axes: Vec<CheckedBulkInitAxis>,
        inputs: Vec<AxisBulkInput>,
    },
}

/// 軸指定の一括生成における1つの軸の検査済み情報。
#[derive(Clone)]
pub(crate) struct CheckedBulkInitAxis {
    pub local_id: usize,
    pub ty: Type,
    /// `軸: 長さ` の明示長式（列挙型次元や推論時は `None`）。
    pub explicit_length: Option<(usize, CheckedExpression, Location)>,
    /// 長さ推論元となる `inputs` 内の `(input_idx, dim_idx)`（明示長または列挙型次元のとき `None`）。
    pub inferred_from: Option<(usize, usize)>,
}

/// 配列のリダクション（`sum[=> 式]`、`min[i => 式] or 0`、`all[=> 式]` 等）の検査済みIR。
#[derive(Clone)]
pub(crate) struct CheckedArrayReduction {
    pub kind: crate::ast::ArrayReductionKind,
    pub init_kind: CheckedBulkInitKind,
    pub dims: Vec<Option<crate::ast::arrays::ArrayIndexType>>,
    pub element_value: CheckedExpression,
    /// 整数リダクションの既定格納型（`[arith.store]` の `join` 用）。
    pub operand_ty: Type,
    /// 整数リダクションのループ内累積型（`i64` / `u64` / `Type::Exact`）。浮動小数点・`bool` のときは `None`。
    pub integer_acc_ty: Option<Type>,
    /// すべての軸が静的に非空（長さ 1 以上）と保証されているか。
    pub all_axes_nonempty: bool,
    /// `min`・`max` の空配列用ハンドラ。
    pub fallback: Option<CheckedHandler>,
    pub location: Location,
}

/// [`crate::ast::Expression`] の検査結果。
/// 推論・検査した型と、参照先を解決した [`Value`] を対にする。
/// 汎用検査中は型が記号的な場合もあり、C生成に渡す前に具体化する。
#[derive(Clone)]
pub(crate) struct CheckedExpression {
    pub ty: Type,
    pub value: Value,
    /// 評価時点の値を指す証明専用IDに1を足した値。0は未登録。実行時のIRには影響しない。
    pub proof: usize,
}
/// [`crate::ast::FailureHandler`] の検査結果。代替値または戻り値を型付きの式として保持する。
#[derive(Clone)]
pub(crate) enum CheckedHandler {
    Value(Box<CheckedExpression>),
    Return {
        value: Box<CheckedExpression>,
        location: Location,
    },
}
/// バイナリ分解の照合。`if` の条件に置き、一致すれば束縛先のローカルへ値を書いて真になる。
/// `source` は対象を1回だけ評価して保持したローカルである。
#[derive(Clone)]
pub(crate) struct CheckedBinaryMatch {
    pub source: usize,
    /// `bytes(n)`・残余で束縛する読み取り専用の `.[u8]`。
    pub view: Type,
    pub elements: Vec<CheckedBinaryElement>,
    /// 残余がなければ、末尾で入力を使い切ることを求める。
    pub exact: bool,
}
#[derive(Clone)]
pub(crate) struct CheckedBinaryElement {
    pub read: BinaryRead,
    /// 束縛先のローカルと型。
    pub bind: Option<(usize, Type)>,
}
#[derive(Clone)]
pub(crate) enum BinaryRead {
    /// 上位ビットから読むビットフィールド。開始ビットは0〜7。
    Bits {
        start: u32,
        width: u32,
        signed: bool,
        expected: Option<i128>,
    },
    /// バイト境界から読む整数・浮動小数点。
    Bytes {
        count: u32,
        big: bool,
        signed: bool,
        float: bool,
        expected: Option<i128>,
    },
    Text(Vec<u8>),
    /// 長さ式。負数・範囲外は-1になる `i64` の値である。
    Slice(Box<CheckedExpression>),
    Rest,
}
/// 定数の `text`・`symbol` の内容。複製せずに共有し、同じ実体どうしは内容をたどらずに等しいとする。
#[derive(Clone, Debug)]
pub(crate) struct SharedText(pub std::rc::Rc<str>);

impl SharedText {
    fn order(&self, other: &Self) -> std::cmp::Ordering {
        if std::rc::Rc::ptr_eq(&self.0, &other.0) {
            return std::cmp::Ordering::Equal;
        }
        self.0.cmp(&other.0)
    }
}
impl PartialEq for SharedText {
    fn eq(&self, other: &Self) -> bool {
        self.order(other).is_eq()
    }
}
impl Eq for SharedText {}
impl PartialOrd for SharedText {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for SharedText {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order(other)
    }
}
impl std::ops::Deref for SharedText {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl From<String> for SharedText {
    fn from(text: String) -> Self {
        Self(text.into())
    }
}
impl From<&str> for SharedText {
    fn from(text: &str) -> Self {
        Self(text.into())
    }
}

/// 呼び出しの失敗処理。脱出するものはC生成前に文へ持ち上げる。
#[derive(Clone)]
pub(crate) enum CallHandler {
    Branches(Vec<(Option<crate::ast::ErrorVariant>, Vec<CheckedStatement>)>),
    Value(CheckedExpression),
    Return {
        value: CheckedExpression,
        location: Location,
    },
    Fail(Option<CheckedExpression>),
    Ignore(Box<crate::ast::Ignore>),
}

/// クロージャ本体と、評価位置で順に保持する値・参照。
/// functionの仮引数列の末尾にキャプチャーを並べ、本体で使うローカル番号を割り当てる。
#[derive(Clone)]
pub(crate) struct CheckedClosure {
    /// クロージャを書いた位置。間接呼び出しの候補をたどる順に使う（[interrupt.effect]）。
    pub location: crate::ast::Location,
    pub function: CheckedFunction,
    pub captures: Vec<CheckedCapture>,
}

/// 環境へ保持する値。参照キャプチャーではvalueが外側のローカル変数を指す。
#[derive(Clone)]
pub(crate) struct CheckedCapture {
    pub value: CheckedExpression,
    pub by_reference: bool,
}

/// [`crate::ast::ExpressionKind`] の整数演算を検査した表現。
/// 正確な整数式、型付きの二項演算・符号反転、範囲を確認済みの負のリテラルを区別する。
#[derive(Clone)]
pub(crate) enum IntegerOperation {
    Exact(Box<super::exact::Exact>),
    Binary {
        operator: BinaryOperator,
        left: Box<CheckedExpression>,
        right: Box<CheckedExpression>,
    },
    Negate(Box<CheckedExpression>),
    // 直接符号を反転したリテラルは、符号付きの値で範囲を検査する。
    // 正の絶対値が型に収まる必要はない（例: i8の-128）。
    NegatedLiteral(i128),
}
// rustfmtはこのマクロ本体を整形しないため、同じ書式を手動で保つ。
macro_rules! integer_operands {
    ($name:ident, ($($mutable:tt)?), $borrow:ident) => {
        pub fn $name(&$($mutable)? self) -> impl Iterator<Item = &$($mutable)? CheckedExpression> {
            let (first, second) = match self {
                Self::Binary { left, right, .. } => (Some(left.$borrow()), Some(right.$borrow())),
                Self::Negate(operand) => (Some(operand.$borrow()), None),
                Self::NegatedLiteral(_) | Self::Exact(_) => (None, None),
            };
            first.into_iter().chain(second)
        }
    };
}
impl IntegerOperation {
    integer_operands!(operands, (), as_ref);
    integer_operands!(operands_mut, (mut), as_mut);
}

/// 原子セルとつまみの操作（[atomic.ops]・[knob.ops]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellOp {
    Load,
    Store,
    /// `knob 式`。`target` は初期値。
    KnobInit,
    KnobSet,
    KnobLatest,
}

/// [`crate::ast::ExpressionKind`] に対応する検査済みの値・演算。
/// ローカルと関数は番号、フィールドは添字で参照する。型は外側の [`CheckedExpression`] に持つ。
/// 正確な整数式には値域があり、変換・演算・切り出しには必要な失敗処理を保持する。
/// 値ブロックには捕捉した変数を、汎用リテラルには具体化まで必要な綴りを残す。
#[derive(Clone)]
pub(crate) enum Value {
    /// 呼び出しの第1引数。型は受け手の値の型だが、更新時は実体の位置を渡す。
    Receiver {
        target: Box<CheckedExpression>,
        mutable: bool,
    },
    Array {
        values: Vec<CheckedExpression>,
        lengths: Vec<CheckedExpression>,
        repeated: bool,
        metadata: Box<ArrayMetadata>,
    },
    ArrayBulkInit(Box<CheckedArrayBulkInit>),
    ArrayReduction(Box<CheckedArrayReduction>),
    /// 要素の住所。添字は書き込み先の確定時に一度だけ評価する。
    ArrayElement {
        target: Box<CheckedExpression>,
        indices: Vec<(CheckedExpression, Location, bool)>,
    },
    /// 実体を複製しない部分配列・切り出し。途中の失敗は末尾のハンドラーへ渡す。
    ArrayView {
        target: Box<CheckedExpression>,
        start: Option<Box<CheckedExpression>>,
        end: Option<Box<CheckedExpression>>,
        index: bool,
        proven: bool,
        location: Location,
        handler: Option<CheckedHandler>,
    },
    /// SoA 配列から取り出した列（葉なら通常の配列参照、入れ子構造体なら SoA 配列参照）。
    SoaColumn {
        target: Box<CheckedExpression>,
        field_index: usize,
        leaf_offset: usize,
        leaf_count: usize,
    },
    ArrayLength {
        target: Box<CheckedExpression>,
        dimension: usize,
    },
    ArrayDimensionGuard {
        name: String,
        left: Box<CheckedExpression>,
        right: Box<CheckedExpression>,
        location: Location,
    },
    ArrayRead {
        address: Box<CheckedExpression>,
        handler: Option<CheckedHandler>,
    },
    TextAppend {
        left: Box<CheckedExpression>,
        right: Box<CheckedExpression>,
        location: Location,
    },
    TextBuffer {
        capacity: Option<Box<CheckedExpression>>,
        value: Box<CheckedExpression>,
        location: Location,
    },
    New {
        value: Box<CheckedExpression>,
        location: Location,
    },
    Deref(Box<CheckedExpression>),
    /// 原子セルの読み書き（[atomic.ops]）。`value` がなければ `load`、あれば `#store`。
    /// `target` はセルを指す受け手（[`Value::Receiver`]）。
    Atomic {
        op: CellOp,
        target: Box<CheckedExpression>,
        value: Option<Box<CheckedExpression>>,
    },
    NonNil(Box<CheckedExpression>),
    Nil,

    CBytes(Box<CheckedExpression>),
    /// externの型付きポインタ仮引数へ渡す、非nil配列の先頭ポインタ（[ffi.arena-pointer]）。
    ArrayData(Box<CheckedExpression>),
    CByteLen {
        operand: Box<CheckedExpression>,
        location: Location,
    },
    /// 値は既知だが対象C環境の範囲は未確定。生成Cで静的に検査する。
    CIntegerLiteral {
        value: crate::numeric::Int,
        location: Location,
    },
    Panic {
        parts: Vec<crate::ast::TemplatePart<CheckedExpression>>,
        location: Location,
    },
    HandledCall {
        call: Box<CheckedExpression>,
        handler: Box<CallHandler>,
    },
    Function {
        id: usize,
        location: Location,
    },
    FunctionBorrow(Box<CheckedExpression>),
    Closure(Box<CheckedClosure>),
    Invoke {
        location: Location,
        target: Box<CheckedExpression>,
        arguments: Vec<CheckedExpression>,
    },
    // スカラー型によって表現が決まるまで、元の綴りを保持する。
    GenericNumericLiteral {
        text: String,
        negative: bool,
        floating: bool,
        location: Location,
    },
    Exact(Box<super::exact::Exact>),
    TextView(Box<CheckedExpression>),
    Intern {
        constant: Option<SharedText>,
        operand: Box<CheckedExpression>,
        location: Location,
    },
    Slice {
        target: Box<CheckedExpression>,
        start: Option<Box<CheckedExpression>>,
        end: Option<Box<CheckedExpression>>,
        index: bool,
        handler: Option<CheckedHandler>,
    },
    Text {
        text: String,
    },
    /// 埋め込んだファイルの内容。`text` なら全体の `text`、そうでなければ
    /// `start..end` のバイトを指す読み取り専用の `.[u8]` である。
    Embed {
        file: std::rc::Rc<crate::embed::File>,
        text: bool,
        location: Location,
        start: u64,
        end: u64,
    },
    Template {
        parts: Vec<crate::ast::TemplatePart<CheckedExpression>>,
        location: Location,
        constant: Option<SharedText>,
    },
    Struct {
        fields: Vec<(usize, CheckedExpression)>,
    },
    With {
        target: Box<CheckedExpression>,
        fields: Vec<(usize, CheckedExpression)>,
    },
    Field {
        target: Box<CheckedExpression>,
        index: usize,
    },
    Void,
    Call {
        location: Location,
        id: usize,
        arguments: Vec<CheckedExpression>,
    },
    Block {
        statements: Vec<CheckedStatement>,
        value: Box<CheckedExpression>,
        captures: Vec<(usize, Type, bool)>,
    },
    Match {
        target: Box<CheckedExpression>,
        arms: Vec<(CheckedMatchPattern, CheckedExpression)>,
        pattern_warnings: Vec<Location>,
    },
    /// バイナリ分解の照合。`CheckedStatement::If` の唯一の条件にだけ現れる。
    BinaryMatch(Box<CheckedBinaryMatch>),
    /// 照合前の束縛先の初期値。`source` と同じ配列を指す長さ0の読み取り専用の参照。
    BinaryView(Box<CheckedExpression>),
    IntegerArithmetic {
        operation: IntegerOperation,
        location: Location,
        handler: Option<CheckedHandler>,
    },
    /// `c_array(p, n)`。`as #[T]`・`as .[T]` の被演算子にだけ現れる（[interrupt.convert]）。
    /// 型は `p` のCデータポインタの型。
    CArray {
        pointer: Box<CheckedExpression>,
        length: Box<CheckedExpression>,
    },
    CastReturn {
        return_location: Location,
        location: Location,
        kind: crate::ast::CastKind,
        operand: Box<CheckedExpression>,
        return_value: Box<CheckedExpression>,
    },
    Cast(Box<CheckedExpression>),
    CheckedCast {
        location: Location,
        constant_struct: Option<Box<CheckedExpression>>,
        kind: crate::ast::CastKind,
        operand: Box<CheckedExpression>,
        fallback: Box<CheckedExpression>,
    },
    Len(Box<CheckedExpression>),
    /// `disjoint(a, b)`（[array.disjoint]）。左から右へ1回ずつ評価する。
    Disjoint {
        left: Box<CheckedExpression>,
        right: Box<CheckedExpression>,
    },
    Negate(Box<CheckedExpression>),
    Float(u64),
    If {
        branches: Vec<(CheckedExpression, CheckedExpression)>,
        otherwise: Box<CheckedExpression>,
    },
    Truncate(Box<CheckedExpression>),
    SaturatingCast(Box<CheckedExpression>),
    BitNot(Box<CheckedExpression>),
    WrapNegate(Box<CheckedExpression>),
    SaturatingNegate(Box<CheckedExpression>),
    Binary {
        operator: BinaryOperator,
        left: Box<CheckedExpression>,
        right: Box<CheckedExpression>,
    },
    Integer {
        value: i128,
        minus: Option<Location>,
    },
    Bool(bool),
    Not(Box<CheckedExpression>),
    Logical {
        operator: LogicalOperator,
        left: Box<CheckedExpression>,
        right: Box<CheckedExpression>,
    },
    Comparison {
        // 比較メソッドの呼び出しによる診断を、各演算子の位置へ対応させる。
        locations: Vec<Location>,
        // 空なら全て組み込み比較。Some(id)は比較メソッドの具体化済み関数ID。
        methods: Vec<Option<usize>>,
        operators: Vec<ComparisonOperator>,
        operands: Vec<CheckedExpression>,
    },
    Local(usize),
}

// 参照用と変更用の定数式の文法を一つの定義で保つ。違いは可変性と訪問メソッドだけ。
// rustfmtはこのマクロ本体を整形しないため、同じ書式を手動で保つ。
macro_rules! constant_children_visitor {
    ($name:ident, ($($mutable:tt)?), $walk:ident, $operands:ident) => {
        pub fn $name(
            &$($mutable)? self,
            visit: &mut impl FnMut(&$($mutable)? CheckedExpression),
            exact_node: &mut impl FnMut(&$($mutable)? super::exact::Exact),
        ) -> bool {
            let handler = |handler: &$($mutable)? Option<CheckedHandler>,
                           visit: &mut dyn FnMut(&$($mutable)? CheckedExpression)| {
                match handler {
                    None => true,
                    Some(CheckedHandler::Value(value)) => {
                        visit(value);
                        true
                    }
                    Some(CheckedHandler::Return { .. }) => false,
                }
            };
            match self {
                Self::Exact(exact) => exact.$walk(exact_node, visit),
                Self::IntegerArithmetic { operation, handler: h, .. } => {
                    match operation {
                        IntegerOperation::Exact(exact) => exact.$walk(exact_node, visit),
                        _ => operation.$operands().for_each(&mut *visit),
                    }
                    return handler(h, visit);
                }
                Self::ArrayLength { target: v, .. } | Self::Receiver { target: v, .. } | Self::New { value: v, .. } | Self::Deref(v) | Self::NonNil(v) | Self::CBytes(v) | Self::ArrayData(v) | Self::CByteLen { operand: v, .. } | Self::FunctionBorrow(v) | Self::Len(v) | Self::Cast(v) | Self::Negate(v) | Self::Truncate(v) | Self::SaturatingCast(v) | Self::BitNot(v) | Self::WrapNegate(v) | Self::SaturatingNegate(v)
                | Self::Not(v) | Self::TextView(v) | Self::Intern { operand: v, .. }
                | Self::Field { target: v, .. } => visit(v),
                // constant_structはオペランドの解析から得た具体的なキャッシュであり、ソースのオペランドではない。
                // 構造体のフィールドは具体型なので、汎用型を含まない（[num.places]）。
                Self::CheckedCast { operand, fallback, .. } => {
                    visit(operand);
                    visit(fallback);
                }
                Self::Atomic { target, value, .. } => {
                    visit(target);
                    if let Some(value) = value {
                        visit(value);
                    }
                }
                Self::Binary { left, right, .. } | Self::Logical { left, right, .. } | Self::Disjoint { left, right } | Self::CArray { pointer: left, length: right } => {
                    visit(left);
                    visit(right);
                }
                Self::Comparison { operands, methods, .. } => {
                    for value in operands {
                        visit(value);
                    }
                    return !methods.iter().any(Option::is_some);
                }
                Self::TextAppend { left, right, .. } => {
                    visit(left); visit(right); return false;
                }
                Self::BinaryView(source) => visit(source),
                Self::BinaryMatch(binary) => {
                    for element in & $($mutable)? binary.elements {
                        if let BinaryRead::Slice(length) = & $($mutable)? element.read {
                            visit(length);
                        }
                    }
                    return false;
                }
                Self::TextBuffer { capacity, value, .. } => {
                    if let Some(capacity) = capacity { visit(capacity); }
                    visit(value);
                    return false;
                }
                Self::Template { parts, .. } => {
                    for part in parts {
                        if let crate::ast::TemplatePart::Value(value) = part {
                            visit(value);
                        }
                    }
                }
                Self::With { target, fields } => {
                    visit(target);
                    for (_, value) in fields {
                        visit(value);
                    }
                }
                Self::Struct { fields } => {
                    for (_, value) in fields {
                        visit(value);
                    }
                }
                Self::Array { values, lengths, .. } => {
                    for v in values { visit(v); }
                    for v in lengths { visit(v); }
                    return true;
                }
                Self::ArrayBulkInit(bulk) => {
                    match & $($mutable)? bulk.kind {
                        CheckedBulkInitKind::Unindexed { inputs } => {
                            for input in inputs {
                                match input {
                                    BulkInput::Array { expr, .. }
                                    | BulkInput::Scalar { expr, .. } => visit(expr),
                                }
                            }
                        }
                        CheckedBulkInitKind::Axes { axes, inputs } => {
                            for axis in axes {
                                if let Some((_, expr, _)) = & $($mutable)? axis.explicit_length {
                                    visit(expr);
                                }
                            }
                            for input in inputs {
                                visit(& $($mutable)? input.expr);
                                for slot in & $($mutable)? input.slots {
                                    if let AxisIndexSlot::Fixed { expr, .. } = slot {
                                        visit(expr);
                                    }
                                }
                            }
                        }
                    }
                    visit(& $($mutable)? bulk.element_value);
                    return false;
                }
                Self::ArrayReduction(red) => {
                    match & $($mutable)? red.init_kind {
                        CheckedBulkInitKind::Unindexed { inputs } => {
                            for input in inputs {
                                match input {
                                    BulkInput::Array { expr, .. }
                                    | BulkInput::Scalar { expr, .. } => visit(expr),
                                }
                            }
                        }
                        CheckedBulkInitKind::Axes { axes, inputs } => {
                            for axis in axes {
                                if let Some((_, expr, _)) = & $($mutable)? axis.explicit_length {
                                    visit(expr);
                                }
                            }
                            for input in inputs {
                                visit(& $($mutable)? input.expr);
                                for slot in & $($mutable)? input.slots {
                                    if let AxisIndexSlot::Fixed { expr, .. } = slot {
                                        visit(expr);
                                    }
                                }
                            }
                        }
                    }
                    visit(& $($mutable)? red.element_value);
                    if let Some(handler) = & $($mutable)? red.fallback {
                        match handler {
                            CheckedHandler::Value(expr) | CheckedHandler::Return { value: expr, .. } => {
                                visit(expr);
                            }
                        }
                    }
                    return false;
                }
                Self::ArrayDimensionGuard { left, right, .. } => { visit(left); visit(right); return true; }
                Self::ArrayElement { target, indices } => {
                    visit(target);
                    for (v, _, _) in indices { visit(v); }
                    return true;
                }
                Self::ArrayRead { address, handler: h } => {
                    visit(address);
                    return handler(h, visit);
                }
                Self::SoaColumn { target, .. } => visit(target),
                Self::ArrayView { target, start, end, handler: h, .. } | Self::Slice { target, start, end, handler: h, .. } => {
                    visit(target);
                    for value in [start, end].into_iter().flatten() {
                        visit(value);
                    }
                    return handler(h, visit);
                }
                Self::Nil | Self::CIntegerLiteral { .. } | Self::GenericNumericLiteral { .. } | Self::Integer { .. } | Self::Float(_)
                | Self::Function { .. } | Self::Bool(_) | Self::Text { .. } | Self::Embed { .. } => {}
                Self::Panic { .. } | Self::HandledCall { .. } | Self::Closure(_) | Self::Local(_) | Self::Void | Self::Invoke { .. } | Self::Call { .. } | Self::Block { .. }
                | Self::Match { .. } | Self::If { .. } | Self::CastReturn { .. } => return false,
            }
            true
        }
    };
}

impl Value {
    // 正確な整数式の葉と値ハンドラーも子に含める。returnハンドラーは定数式の文法に含まれない。
    constant_children_visitor!(visit_constant_parts, (), visit, operands);
    /// 定数の `text`・`symbol` の内容。埋め込んだテキストも含む。
    pub fn constant_text(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Text { text } => Some(std::borrow::Cow::Borrowed(text)),
            Self::Template {
                constant: Some(text),
                ..
            } => Some(std::borrow::Cow::Borrowed(text)),
            Self::Embed {
                file, text: true, ..
            } => file.text().map(std::borrow::Cow::Borrowed),
            _ => None,
        }
    }
    /// 定数の `text`・`symbol` の内容を、共有できる形で返す。埋め込みはファイルごとに1回だけ複製する。
    pub fn shared_text(&self) -> Option<SharedText> {
        match self {
            Self::Text { text } => Some(SharedText::from(text.as_str())),
            Self::Template {
                constant: Some(text),
                ..
            } => Some(text.clone()),
            Self::Embed {
                file, text: true, ..
            } => file.shared_text().map(SharedText),
            _ => None,
        }
    }
    pub fn visit_constant_children(&self, visit: &mut impl FnMut(&CheckedExpression)) -> bool {
        self.visit_constant_parts(visit, &mut |_| {})
    }
    constant_children_visitor!(visit_constant_parts_mut, (mut), visit_mut, operands_mut);

    pub fn symbolic_range(&self) -> bool {
        match self {
            Self::Exact(e)
            | Self::IntegerArithmetic {
                operation: IntegerOperation::Exact(e),
                ..
            } => e.domains.is_some(),
            _ => false,
        }
    }
}
