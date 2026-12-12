//! 構文解析で作るASTと、ソース位置・型・演算子の共通表現を定義する。名前や式の型が未確定の木を保持し、意味検査へ渡す。
//!
//! 利用元: [`crate::parser`]、[`crate::check`]。

pub(crate) mod arrays;
pub(crate) mod generics;
mod patch;
mod pointer_shape;
mod types;
pub(crate) mod visit;
pub(crate) use types::*;

use crate::{Diagnostic, ErrorKind};

/// ソース内の1始まりの行・列。構文解析後も診断の位置として保持する。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Location {
    pub line: usize,
    pub column: usize,
}

impl Location {
    pub fn error(self, kind: ErrorKind, message: crate::DiagnosticMessage) -> Diagnostic {
        Diagnostic::new(kind, self.line, self.column, message.rule, message.text)
    }
}

/// 構造体のフィールド宣言。名前・型と、その宣言のソース位置。
#[derive(Clone)]
pub(crate) struct StructField {
    pub name: String,
    pub ty: Type,
    pub location: Location,
}

/// 構造体の宣言。宣言順のフィールドとトークン範囲を持つ。
#[derive(Clone)]
pub(crate) struct StructDeclaration {
    pub type_parameters: Vec<generics::TypeParameter>,
    pub needs: Vec<generics::Need>,
    pub application: Option<generics::Application>,
    pub symbolic: bool,
    pub external: Option<ExternStruct>,
    /// `sealed struct` の、宣言したモジュールのファイルの行の範囲（[sealed.self-module]）。
    pub sealed: Option<Sealed>,
    pub name: String,
    pub location: Location,
    pub fields: Vec<StructField>,
    pub start: usize,
    pub end: usize,
}

/// `sealed struct` を宣言したモジュールのファイルの、通しの行の範囲（両端を含む）。
/// この範囲の外では、構築とフィールドの参照を認めない（[sealed.hidden]）。
#[derive(Clone, Debug, Default)]
pub(crate) struct Sealed(pub std::rc::Rc<[(usize, usize)]>);

impl Sealed {
    /// `location` が、宣言したモジュールの外にあるか。
    /// 範囲は行の順に並び、重ならず、続いている範囲はまとめてある（`Layout::module_lines`）。
    pub fn hides_from(&self, location: Location) -> bool {
        let index = self.0.partition_point(|(first, _)| *first <= location.line);
        !index
            .checked_sub(1)
            .is_some_and(|index| location.line <= self.0[index].1)
    }
}

/// ヘッダーのstructタグとの照合に使うC側の名前。
#[derive(Clone)]
pub(crate) struct ExternStruct {
    pub header: String,
    pub c_name: String,
}

/// 構造体リテラルに書いたフィールド名・初期化式・位置。意味検査でフィールド番号へ解決する。
#[derive(Clone)]
pub(crate) struct FieldInitializer {
    pub name: String,
    pub value: Expression,
    pub location: Location,
}

/// トップレベルのfixの宣言。省略可能な型注釈と、まだ評価していない初期化式。
#[derive(Clone)]
pub(crate) struct TopLevelBinding {
    pub name: String,
    pub location: Location,
    pub annotation: Option<Type>,
    pub initializer: Expression,
}

/// エラー集合の要素。型番号とバリアント番号をソートして関数の形を比較する。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ErrorVariant {
    pub type_id: usize,
    pub variant: usize,
}

/// 関数値の型。同じ仮引数・戻り値の組を一つの番号へまとめる。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FunctionType {
    pub parameters: Vec<Type>,
    pub result: Type,
    pub errors: Vec<ErrorVariant>,
}

/// fnshapeの名前と宣言位置。型の同一性は名前ではなく仮引数と戻り値の型で決まる。
#[derive(Clone)]
pub(crate) struct FnShapeDeclaration {
    /// 型引数のない名前の型適用番号。使用位置での再登録を省く。
    pub plain_application: Option<usize>,
    pub type_parameters: Vec<generics::TypeParameter>,
    pub needs: Vec<generics::Need>,
    pub name: String,
    pub location: Location,
    pub start: usize,
    pub end: usize,
    /// Program.function_typesの署名番号。直接の依存先から順に並ぶ。
    pub type_id: usize,
}

/// 構文解析の結果全体。型宣言・トップレベル束縛・関数とallowの範囲を保持する。
/// [`crate::check`] が検査して [`crate::check::ir::CheckedProgram`] へ変換する。
#[derive(Clone)]
pub(crate) struct Program {
    /// ファイルの先頭の `use`（[module.use-syntax]）。
    pub uses: Vec<UseDeclaration>,
    pub arrays: arrays::Types,
    pub need_groups: Vec<generics::NeedGroup>,
    pub applications: Vec<generics::Application>,
    /// `typeof(式)` の式。`Type::StaticOf` の番号で参照する。
    pub typeofs: Vec<Expression>,
    /// `embed_text`・`embed_bytes` の式。
    pub embeds: Vec<crate::embed::Use>,
    pub externs: Vec<ExternFunction>,
    pub fnshapes: Vec<FnShapeDeclaration>,
    pub function_types: Vec<FunctionType>,
    pub allows: Vec<crate::warnings::AllowScope>,
    pub structs: Vec<StructDeclaration>,
    pub enums: Vec<EnumDeclaration>,
    pub ranges: Vec<RangeDeclaration>,
    pub bindings: Vec<TopLevelBinding>,
    pub functions: Vec<Function>,
    /// `use` のモジュールの解決の違反（[module.files]・[module.namespaces]・
    /// [module.use-cycle]）。[diagnostic.stage] の段階4なので、宣言の段階までの違反がない
    /// ときに、埋め込みの違反と合わせて報告する。
    pub resolution: Option<crate::Diagnostic>,
}

/// `use パス` と `use パス as 別名`（[module.use-syntax]）。
#[derive(Clone, Debug)]
pub(crate) struct UseDeclaration {
    /// 探索先の接頭辞（`suz`・`std`）。
    pub namespace: Option<String>,
    /// `/` で区切ったパスの各部分。
    pub path: Vec<String>,
    /// モジュールを区別する鍵。パスの各部分で、接頭辞があれば最初の部分に含める
    /// （`std:text/fmt` なら `["std:text", "fmt"]`。[`crate::modules::Module::path`] と同じ形）。
    pub key: Vec<String>,
    pub alias: Option<String>,
    /// `use` の位置。
    pub location: Location,
    /// パスの先頭の位置。
    pub path_location: Location,
    /// 参照名（別名、またはパスの末尾）の位置。
    pub name_location: Location,
}

impl UseDeclaration {
    /// 接頭辞とパスの部分から、モジュールを区別する鍵を作る。
    pub fn module_key(namespace: Option<&str>, path: &[String]) -> Vec<String> {
        let mut key = path.to_vec();
        if let (Some(namespace), Some(first)) = (namespace, key.first_mut()) {
            *first = format!("{namespace}:{first}");
        }
        key
    }
    /// ファイル内で束縛される参照名（[module.name]）。
    pub fn name(&self) -> &str {
        self.alias
            .as_deref()
            .unwrap_or_else(|| self.path.last().expect("a use path has a part"))
    }
    /// 探索先の接頭辞を含む完全な論理パス（[module.diagnostics]）。
    pub fn logical_path(&self) -> String {
        let path = self.path.join("/");
        match &self.namespace {
            Some(namespace) => format!("{namespace}:{path}"),
            None => path,
        }
    }
}

/// 関数の仮引数。ソース上の名前・型注釈・位置を保持する。
#[derive(Clone)]
pub(crate) struct Parameter {
    pub dimensions: Vec<arrays::Dimension>,
    pub name: String,
    pub ty: Type,
    pub location: Location,
}

/// 関数の契約（事前条件 `@expects` / 事後条件 `@ensures`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContractKind {
    Expects,
    Ensures,
}

#[derive(Clone)]
pub(crate) struct Contract {
    pub kind: ContractKind,
    pub condition: Expression,
    pub location: Location,
}

/// 関数の構文。仮引数・戻り値型・本体の文と、宣言の開始・終了位置を保持する。
#[derive(Clone)]
pub(crate) struct Function {
    pub type_parameters: Vec<generics::TypeParameter>,
    pub needs: Vec<generics::Need>,
    pub contracts: Vec<Contract>,
    pub method: Option<Method>,
    /// `interrupt fn` の `interrupt` の位置（[interrupt.decl]）。
    pub interrupt: Option<Location>,
    /// `impl fn` の `impl` の位置（[module.impl-fn]）。
    pub implementation: Option<Location>,
    /// `.sif` に書いた、本体のない宣言（[module.sif-items]）。
    pub signature: bool,
    /// `impl fn` に書いた戻り値型。宣言か定義の戻り値型が `typeof(式)` のとき、`result` には
    /// `.sif` の宣言の型を置き、定義の型は、解決した後で宣言の型と比べる（[module.impl-fn]）。
    pub implemented_result: Option<Type>,
    /// `.sif` に宣言していないメソッドを宣言したモジュールの、ファイルの行の範囲（通しの行、
    /// 両端を含む）と、`.sif` のファイルか。呼べるのは、そのモジュールの `.suz` からだけ
    /// （[module.qualified]）。`None` ならどこからでも呼べる。
    pub visible_lines: Option<std::rc::Rc<[(usize, usize, bool)]>>,
    /// `suz:` のモジュールの関数の、コンパイラの実装（[module.namespaces]）。
    /// 生成Cの関数の本体に置くCの文の並び。
    pub builtin: Option<std::rc::Rc<str>>,
    pub keyword_location: Location,
    pub name: String,
    pub location: Location,
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub errors: Vec<ErrorVariant>,
    pub statements: Vec<Statement>,
    pub end: Location,
}

/// メソッドの受け手。暗黙の第1仮引数selfの型と更新の可否を保持する。
#[derive(Clone, Copy)]
pub(crate) struct Method {
    pub operator: Option<&'static str>,
    pub owner: Type,
    pub mutable: bool,
}

impl Function {
    pub fn declares_numeric(&self, ty: Type) -> bool {
        self.result.leaf() == ty
            || self
                .parameters
                .iter()
                .any(|parameter| parameter.ty.leaf() == ty)
    }
}

/// matchの一つのパターン。Wildcardは`_`、Valueは個別定数、Rangeは`LO..=HI`または`LO..<HI`。
#[derive(Clone)]
pub(crate) enum MatchPattern {
    Wildcard,
    Value(Expression),
    Range {
        start: Box<Expression>,
        end: Box<Expression>,
        inclusive: bool,
    },
}

impl MatchPattern {
    pub fn height(&self) -> usize {
        match self {
            Self::Wildcard => 0,
            Self::Value(expr) => expr.height,
            Self::Range { start, end, .. } => start.height.max(end.height),
        }
    }
}

/// matchの一つの分岐。
/// 本体は文の列または値の式であり、Tで区別する。
#[derive(Clone)]
pub(crate) struct MatchArm<T = Vec<Statement>> {
    pub pattern: MatchPattern,
    pub location: Location,
    pub body: T,
}

/// `match type`・`matchexpr type` の一つの分岐。本体は文の列または値の式であり、Tで区別する。
#[derive(Clone)]
pub(crate) struct TypeArm<T = Vec<Statement>> {
    /// 照合する型。`None` は `_`。
    pub pattern: Option<Type>,
    /// パターンが新たに束縛した型引数。番号は `first` から順に振る。
    pub bindings: Vec<generics::TypeParameter>,
    pub first: usize,
    pub location: Location,
    pub body: T,
}

/// 出力文のレベル。Panicはpanic文でのみ使い、出力後に終了する。
#[derive(Clone, Copy, Debug)]
pub(crate) enum LogLevel {
    Debug,
    Error,
    Info,
    Warn,
    Panic,
}

/// `for`・`rev` 文の反復対象。
#[derive(Clone)]
pub(crate) enum ForTarget {
    Range {
        start: Expression,
        // メモリ効率を高めるため、終了式をBoxに置き、Forを含まない文の格納サイズも抑える。
        end: Box<Expression>,
        inclusive: bool,
    },
    Expression(Expression),
    Type {
        name: String,
        location: Location,
    },
}

/// `for`・`rev` 文。`Statement` 全体のサイズを抑えるため `Box` で保持する。
#[derive(Clone)]
pub(crate) struct ForStatement {
    pub loop_location: Location,
    pub index: Option<(String, Location)>,
    pub name: String,
    pub location: Location,
    pub target: ForTarget,
    pub reverse: bool,
    pub body: Vec<Statement>,
}

/// 構文解析済みの文。束縛やフィールドの参照はまだソース上の名前で保持する。
/// バイナリ分解の文。要素の書式と境界は検査で解釈する。
#[derive(Clone)]
pub(crate) struct BinaryLet {
    /// 開き角括弧の位置。
    pub location: Location,
    pub elements: Vec<BinaryElement>,
    pub value: Expression,
    pub body: Vec<Statement>,
    pub otherwise: Vec<Statement>,
}

#[derive(Clone)]
pub(crate) enum BinaryElement {
    /// 束縛・読み飛ばし・定数一致。書式のない定数は1バイト、またはASCII文字列である。
    Field {
        target: BinaryTarget,
        format: Option<BinaryFormat>,
        location: Location,
    },
    /// `..名前` または `..`。
    Rest {
        name: Option<String>,
        location: Location,
    },
}

#[derive(Clone)]
pub(crate) enum BinaryTarget {
    Bind(String),
    Skip,
    Value(Box<Expression>),
}

/// `u4`・`u16be`・`f32le`・`bytes(長さ式)` などの書式指定。
#[derive(Clone)]
pub(crate) struct BinaryFormat {
    pub name: String,
    pub location: Location,
    pub length: Option<Box<Expression>>,
}

/// `parallel` の本体に書く `spawn { ... }`。
#[derive(Clone)]
pub(crate) struct Spawn {
    pub body: Vec<Statement>,
}

#[derive(Clone)]
pub(crate) enum Statement {
    Arena {
        location: Location,
        body: Vec<Statement>,
        end: Location,
    },
    Let {
        name: String,
        location: Location,
        value: Box<Expression>,
        body: Vec<Statement>,
        otherwise: Vec<Statement>,
    },
    /// `let [要素, ...] = 式 { ... } else { ... }` のバイナリ分解。
    BinaryLet(Box<BinaryLet>),
    Store {
        target: Box<Expression>,
        value: Box<Expression>,
        operator: Option<AssignmentOperator>,
        location: Location,
    },
    ArrayBulkWrite(Box<ArrayBulkWrite>),

    Trusted(Vec<Statement>),
    Objection(Vec<Statement>),
    /// `defer { ... }`・`errdefer { ... }`。`error` は `errdefer` を表す。
    Defer {
        error: bool,
        location: Location,
        body: Vec<Statement>,
    },
    /// `parallel { spawn { ... } ... }`。子は記述順に並べる。
    Parallel {
        location: Location,
        spawns: Vec<Spawn>,
    },
    /// `parallel for x in a { ... }`・`parallel for i, x in a { ... }`（[parallel.for]）。
    ParallelFor {
        location: Location,
        body: Box<ForStatement>,
    },
    Log {
        level: LogLevel,
        body: Expression,
        location: Location,
    },
    Expression(Expression),
    Match {
        target: Expression,
        arms: Vec<MatchArm>,
        location: Location,
    },
    /// `match type T { ... }`。
    MatchType {
        subject: Type,
        arms: Vec<TypeArm>,
        location: Location,
    },
    For(Box<ForStatement>),
    Loop {
        location: Location,
        condition: Option<Expression>,
        body: Vec<Statement>,
    },
    Break(Location),
    Continue(Location),
    If {
        branches: Vec<(Expression, Vec<Statement>)>,
        otherwise: Option<Vec<Statement>>,
    },
    Block(Vec<Statement>),
    Binding {
        mutable: bool,
        name: String,
        location: Location,
        annotation: Option<Type>,
        dimensions: Vec<arrays::Dimension>,
        // 型とソース位置の追加で全ての文が肥大化しないよう、初期値を別に保持する。
        initializer: Box<Expression>,
    },
    Assign {
        compound: bool,
        name: String,
        fields: Vec<String>,
        location: Location,
        value: Expression,
    },
    /// 値と、キーワードの位置。
    Return(Expression, Location),
    Fail(Expression, Location),
    Recover(Expression, Location),
    Ignore(Box<Ignore>),
}

/// 1次元配列への一括書き込み文（`out#[] = 式`、`out#[s:e] = 式`、複合代入）。
#[derive(Clone)]
pub(crate) struct ArrayBulkWrite {
    pub access_location: Location,
    pub target: Expression,
    pub selector: BulkSelector,
    pub value: Expression,
    pub operator: Option<AssignmentOperator>,
    pub location: Location,
}

/// 配列一括書き込みの対象範囲指定。
#[derive(Clone)]
pub(crate) enum BulkSelector {
    All,
    Slice {
        start: Option<Box<Expression>>,
        end: Option<Box<Expression>>,
    },
    Axes(Vec<(String, Location)>),
}

/// 一括生成配列（`new #[軸, ... => 式]`）の1つの軸指定。
#[derive(Clone)]
pub(crate) struct BulkInitAxis {
    pub name: String,
    pub location: Location,
    pub length: Option<Expression>,
}

/// 代入文の読み出しと右辺を、算術またはtext追記として組み立てる。
#[derive(Clone, Copy)]
pub(crate) enum AssignmentOperator {
    Binary(BinaryOperator),
    Append,
}
impl AssignmentOperator {
    pub fn expression(self, left: Expression, right: Expression) -> ExpressionKind {
        match self {
            Self::Binary(operator) => ExpressionKind::Binary {
                operator,
                left: Box::new(left),
                right: Box::new(right),
            },
            Self::Append => ExpressionKind::TextAppend {
                left: Box::new(left),
                right: Box::new(right),
            },
        }
    }
}

/// 構文解析済みの式とソース位置。型は意味検査で決定する。
#[derive(Clone)]
pub(crate) struct Expression {
    pub kind: ExpressionKind,
    pub location: Location,
    /// 構文上の高さ。後置・左結合の演算を追加する前の上限検査に使う。
    pub height: usize,
}

impl Expression {
    /// 式全体への要求は、演算子や後置構文の位置ではなく式の先頭を指す。
    /// 左結合の長い式でも呼び出しスタックを増やさない。
    pub fn start_location(&self) -> Location {
        let mut expression = self;
        loop {
            expression = match &expression.kind {
                ExpressionKind::Binary { left, .. }
                | ExpressionKind::Logical { left, .. }
                | ExpressionKind::TextAppend { left, .. } => left,
                ExpressionKind::Comparison { operands, .. } => {
                    let Some(first) = operands.first() else {
                        return expression.location;
                    };
                    first
                }
                ExpressionKind::MethodCall { target, .. }
                | ExpressionKind::Receiver { target, .. }
                | ExpressionKind::Invoke { target, .. }
                | ExpressionKind::Slice { target, .. }
                | ExpressionKind::MultiIndex { target, .. }
                | ExpressionKind::With { target, .. }
                | ExpressionKind::Field { target, .. } => target,
                ExpressionKind::ArithmeticHandler { operand, .. }
                | ExpressionKind::Cast { operand, .. } => operand,
                _ => return expression.location,
            };
        }
    }
}

/// 文字列テンプレートの文字列部分、または補間する値。
/// TはASTでは [`Expression`]、IRでは [`crate::check::ir::CheckedExpression`]。
#[derive(Clone)]
pub(crate) enum TemplatePart<T> {
    Text(String),
    Value(T),
}

/// 短絡評価する論理演算子（&&または||）。
#[derive(Clone, Copy)]
pub(crate) enum LogicalOperator {
    And,
    Or,
}

impl LogicalOperator {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::And => "&&",
            Self::Or => "||",
        }
    }
}

/// 等値・順序比較の演算子。比較の連鎖では各境界の演算子として保持する。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum ComparisonOperator {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl ComparisonOperator {
    pub fn from_symbol(symbol: &str) -> Option<Self> {
        match symbol {
            "==" => Some(Self::Equal),
            "!=" => Some(Self::NotEqual),
            "<" => Some(Self::Less),
            "<=" => Some(Self::LessEqual),
            ">" => Some(Self::Greater),
            ">=" => Some(Self::GreaterEqual),
            _ => None,
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
        }
    }
    pub fn direction(self) -> Option<bool> {
        match self {
            Self::Less | Self::LessEqual => Some(true),
            Self::Greater | Self::GreaterEqual => Some(false),
            _ => None,
        }
    }
    pub fn is_equality(self) -> bool {
        matches!(self, Self::Equal | Self::NotEqual)
    }
}

/// 算術・ラップ・シフト・ビット演算の二項演算子。構文の優先順位もここで定める。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    EuclideanRemainder,
    ShiftLeft,
    ShiftRight,
    LogicalShiftRight,
    WrapAdd,
    WrapSubtract,
    WrapMultiply,
    WrapShiftLeft,
    WrapShiftRight,
    WrapLogicalShiftRight,
    SaturatingAdd,
    SaturatingSubtract,
    SaturatingMultiply,
    SaturatingShiftLeft,
    Or,
    Xor,
    And,
}
impl BinaryOperator {
    pub fn is_shift(self) -> bool {
        matches!(
            self,
            Self::ShiftLeft
                | Self::ShiftRight
                | Self::LogicalShiftRight
                | Self::WrapShiftLeft
                | Self::WrapShiftRight
                | Self::WrapLogicalShiftRight
                | Self::SaturatingShiftLeft
        )
    }
    pub fn is_arithmetic(self) -> bool {
        matches!(
            self,
            Self::Add
                | Self::Subtract
                | Self::Multiply
                | Self::Divide
                | Self::Remainder
                | Self::EuclideanRemainder
                | Self::ShiftLeft
                | Self::ShiftRight
                | Self::LogicalShiftRight
                | Self::SaturatingShiftLeft
        )
    }
    pub fn from_symbol(symbol: &str) -> Option<Self> {
        match symbol {
            "+" => Some(Self::Add),
            "-" => Some(Self::Subtract),
            "*" => Some(Self::Multiply),
            "/" => Some(Self::Divide),
            "%" => Some(Self::Remainder),
            "%%" => Some(Self::EuclideanRemainder),
            "<<" => Some(Self::ShiftLeft),
            ">>" => Some(Self::ShiftRight),
            ">>>" => Some(Self::LogicalShiftRight),
            "|" => Some(Self::Or),
            "^" => Some(Self::Xor),
            "&" => Some(Self::And),
            "+%" => Some(Self::WrapAdd),
            "-%" => Some(Self::WrapSubtract),
            "*%" => Some(Self::WrapMultiply),
            "<<%" => Some(Self::WrapShiftLeft),
            ">>%" => Some(Self::WrapShiftRight),
            ">>>%" => Some(Self::WrapLogicalShiftRight),
            "+|" => Some(Self::SaturatingAdd),
            "-|" => Some(Self::SaturatingSubtract),
            "*|" => Some(Self::SaturatingMultiply),
            "<<|" => Some(Self::SaturatingShiftLeft),
            _ => None,
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::EuclideanRemainder => "%%",
            Self::ShiftLeft => "<<",
            Self::ShiftRight => ">>",
            Self::LogicalShiftRight => ">>>",
            Self::WrapAdd => "+%",
            Self::WrapSubtract => "-%",
            Self::WrapMultiply => "*%",
            Self::WrapShiftLeft => "<<%",
            Self::WrapShiftRight => ">>%",
            Self::WrapLogicalShiftRight => ">>>%",
            Self::SaturatingAdd => "+|",
            Self::SaturatingSubtract => "-|",
            Self::SaturatingMultiply => "*|",
            Self::SaturatingShiftLeft => "<<|",
            Self::Or => "|",
            Self::Xor => "^",
            Self::And => "&",
        }
    }
    // 値が大きいほど強く結合する。加算と減算は同じ優先順位。
    pub fn precedence(self) -> u8 {
        match self {
            Self::Or => 0,
            Self::Xor => 1,
            Self::And => 2,
            Self::ShiftLeft
            | Self::ShiftRight
            | Self::LogicalShiftRight
            | Self::WrapShiftLeft
            | Self::WrapShiftRight
            | Self::WrapLogicalShiftRight
            | Self::SaturatingShiftLeft => 3,
            Self::WrapAdd
            | Self::WrapSubtract
            | Self::SaturatingAdd
            | Self::SaturatingSubtract
            | Self::Add
            | Self::Subtract => 4,
            Self::WrapMultiply
            | Self::SaturatingMultiply
            | Self::Multiply
            | Self::Divide
            | Self::Remainder
            | Self::EuclideanRemainder => 5,
        }
    }
    pub fn c_symbol(self) -> &'static str {
        match self {
            Self::Divide => "/",
            Self::Remainder | Self::EuclideanRemainder => "%",
            Self::ShiftLeft | Self::WrapShiftLeft | Self::SaturatingShiftLeft => "<<",
            Self::ShiftRight
            | Self::LogicalShiftRight
            | Self::WrapShiftRight
            | Self::WrapLogicalShiftRight => ">>",
            Self::Or => "|",
            Self::Xor => "^",
            Self::And => "&",
            Self::WrapAdd | Self::SaturatingAdd | Self::Add => "+",
            Self::WrapSubtract | Self::SaturatingSubtract | Self::Subtract => "-",
            Self::WrapMultiply | Self::SaturatingMultiply | Self::Multiply => "*",
        }
    }
}

/// errorハンドラーの腕。ブロックだけがrecoverを文として使える。
#[derive(Clone)]
pub(crate) enum ErrorArmBody {
    Value(Box<Expression>),
    Statements { body: Vec<Statement>, block: bool },
}

#[derive(Clone)]
pub(crate) struct ErrorHandler {
    pub arms: Vec<MatchArm<ErrorArmBody>>,
    pub location: Location,
}

/// 失敗時に値を返す処理、または関数からreturnする処理の構文。
#[derive(Clone)]
pub(crate) enum FailureHandler {
    // 腕のない通常の式まで大きくしないよう、分岐の内容をまとめて保持する。
    Errors(Box<ErrorHandler>),
    Fail {
        value: Option<Box<Expression>>,
        location: Location,
    },
    Ignore(Box<Ignore>),
    Value(Box<Expression>),
    Return {
        value: Box<Expression>,
        location: Location,
    },
}

/// 明示した値・参照のキャプチャーと、独立した仮引数・戻り先を持つクロージャ。
#[derive(Clone)]
pub(crate) struct Closure {
    pub captures: Vec<Capture>,
    pub function: Function,
}

/// キャプチャー一覧の名前と診断位置。型と参照先は外側のスコープで解決する。
#[derive(Clone)]
pub(crate) struct Capture {
    pub by_reference: bool,
    pub name: String,
    pub location: Location,
    /// 名前の位置（`var h` では `h`）。
    pub name_location: Location,
}

/// 型変換の種別（検査あり `as`・ラップ `as%`・飽和 `as|`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CastKind {
    Checked,
    Wrap,
    Saturating,
}

/// 式の構文ごとの内容。名前・リテラルの綴り・子の式を保持し、意味検査で [`crate::check::ir::Value`] へ変換する。
#[derive(Clone)]
pub(crate) enum ExpressionKind {
    MethodCall {
        target: Box<Expression>,
        name: String,
        mutable: bool,
        /// メソッド固有の型引数の明示。受け手の型引数は含まない。
        type_arguments: Vec<Type>,
        arguments: Vec<Expression>,
    },
    /// メソッド呼び出しを通常の呼び出しへ渡す際の受け手。ソースからは直接作らない。
    Receiver {
        target: Box<Expression>,
        mutable: bool,
    },
    ArrayInit {
        values: Vec<Expression>,
        lengths: Vec<Expression>,
        key_groups: Vec<Option<Vec<Vec<Expression>>>>,
        repeated: bool,
        readonly: bool,
        soa: bool,
    },
    /// 一括演算による新しい配列の確保と初期化（`new #[=> 式]`、`new #[y, x => 式]` 等）。
    ArrayBulkInit {
        axes: Vec<BulkInitAxis>,
        value: Box<Expression>,
        readonly: bool,
        soa: bool,
    },
    /// 配列のリダクション（`sum[=> 式]`、`min[i => 式] or 0`、`all[=> 式]` 等）。
    ArrayReduction(Box<ArrayReduction>),
    New(Box<Expression>),
    /// `atomic 式`。原子セルを最終的な保存場所へ直接初期化する（[atomic.init]）。
    AtomicInit(Box<Expression>),
    /// `knob 式`。つまみを最終的な保存場所へ直接初期化する（[atomic.init]）。
    KnobInit(Box<Expression>),
    /// 追記文の型検査用。ソースから値式として書くことはできない。
    TextAppend {
        left: Box<Expression>,
        right: Box<Expression>,
    },
    TextBuffer {
        capacity: Option<Box<Expression>>,
        value: Box<Expression>,
    },
    Deref(Box<Expression>),
    Nil,
    /// or panicの内部表現。通常の値式としては構文から作らない。
    Panic(Box<Expression>),
    Closure(Box<Closure>),
    FunctionValue {
        name: String,
        type_arguments: Vec<Type>,
    },
    Invoke {
        target: Box<Expression>,
        arguments: Vec<Expression>,
    },
    Slice {
        target: Box<Expression>,
        start: Option<Box<Expression>>,
        end: Option<Box<Expression>>,
        index: bool,
        fallback: Option<FailureHandler>,
        fallback_location: Option<Location>,
    },
    /// 軸束縛の一括書き込み内だけで許すカンマ区切りの多次元添字（`a.[y, x]`）。
    MultiIndex {
        target: Box<Expression>,
        indices: Vec<Expression>,
        fallback: Option<FailureHandler>,
        fallback_location: Option<Location>,
    },
    Char(u32),
    Template(Vec<TemplatePart<Expression>>),
    Struct {
        ty: Type,
        fields: Vec<FieldInitializer>,
    },
    With {
        target: Box<Expression>,
        fields: Vec<FieldInitializer>,
    },
    Field {
        target: Box<Expression>,
        name: String,
    },
    Variant {
        enum_name: String,
        variant: String,
    },
    Void,
    Call {
        type_arguments: Vec<Type>,
        name: String,
        arguments: Vec<Expression>,
    },
    Block {
        statements: Vec<Statement>,
        value: Box<Expression>,
    },
    Match {
        target: Box<Expression>,
        arms: Vec<MatchArm<Expression>>,
    },
    /// `matchexpr type T { ... }`。
    MatchType {
        subject: Type,
        arms: Vec<TypeArm<Expression>>,
    },
    ArithmeticHandler {
        operand: Box<Expression>,
        fallback: Option<FailureHandler>,
    },
    Cast {
        kind: CastKind,
        operand: Box<Expression>,
        target: Type,
        fallback: Option<FailureHandler>,
    },
    CBytes(Box<Expression>),
    CByteLen(Box<Expression>),
    /// `embed_text`・`embed_bytes` とパス。内容はコンパイル時に読み、[`Program::embeds`] に置く。
    Embed {
        text: bool,
        path: String,
    },
    Len(Box<Expression>),
    /// `disjoint(a, b)`。2つの配列のビューの格納範囲が重ならないか（[array.disjoint]）。
    Disjoint(Box<Expression>, Box<Expression>),
    Negate(Box<Expression>),
    Float(String),
    If {
        branches: Vec<(Expression, Expression)>,
        otherwise: Box<Expression>,
    },
    BitNot(Box<Expression>),
    WrapNegate(Box<Expression>),
    SaturatingNegate(Box<Expression>),
    Binary {
        operator: BinaryOperator,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Integer {
        digits: String,
        negative: bool,
    },
    Bool(bool),
    Not(Box<Expression>),
    Logical {
        operator: LogicalOperator,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Comparison {
        locations: Vec<Location>,
        operators: Vec<ComparisonOperator>,
        operands: Vec<Expression>,
    },
    Name(String),
    Group(Box<Expression>),
}

/// 配列のリダクション式本体（`ExpressionKind` のサイズ肥大を防ぐため Box 化）。
#[derive(Clone)]
pub(crate) struct ArrayReduction {
    pub kind: ArrayReductionKind,
    pub axes: Vec<BulkInitAxis>,
    pub value: Box<Expression>,
    pub bracket_location: Location,
    pub fallback: Option<FailureHandler>,
    pub fallback_location: Option<Location>,
}

/// 配列のリダクション種別。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayReductionKind {
    Sum,
    Min,
    Max,
    All,
    Any,
}

impl ArrayReductionKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sum" => Some(Self::Sum),
            "min" => Some(Self::Min),
            "max" => Some(Self::Max),
            "all" => Some(Self::All),
            "any" => Some(Self::Any),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Sum => "sum",
            Self::Min => "min",
            Self::Max => "max",
            Self::All => "all",
            Self::Any => "any",
        }
    }

    pub fn is_boolean(self) -> bool {
        matches!(self, Self::All | Self::Any)
    }

    pub fn is_extremum(self) -> bool {
        matches!(self, Self::Min | Self::Max)
    }
}

/// ignoreの実行位置と、補間・評価しない理由。記録を有効にした場合だけCへ出力する。
#[derive(Clone)]
pub(crate) struct Ignore {
    pub location: Location,
    pub reason: String,
}

/// 本体をCヘッダーとリンカーから得る、ファイル内の関数宣言。
#[derive(Clone)]
pub(crate) struct ExternFunction {
    pub header: String,
    pub c_name: String,
    pub name: String,
    /// 宣言を書いたファイルの番号（[`crate::modules::Layout::index`]）。Cの名前の重複は、
    /// ファイルごとに調べる（[ffi.duplicate]）。
    pub file: Option<usize>,
    pub parameters: Vec<ExternParameter>,
    pub result: Type,
    pub location: Location,
    /// `@interrupt_safe` の位置（[interrupt.safe]）。
    pub interrupt_safe: Option<Location>,
}

/// 外部関数の仮引数。型付きCポインタはSuz側では非nilのptr Tとして検査する。
#[derive(Clone)]
pub(crate) struct ExternParameter {
    /// Cが呼び出し後も参照を保持する。蓄積警告の逃避先として使う。
    pub keep: bool,
    pub name: String,
    pub ty: Type,
    pub location: Location,
    /// 型付きポインタの参照先にCのconstを付ける。Suzのptr型自体は変更しない。
    pub read_only: bool,
}
