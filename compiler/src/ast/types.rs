//! 整数・浮動小数点・列挙・値域制限・汎用数値・ポインタ・C整数などの型表現を定義する。
//!
//! 利用元: [`crate::ast`]。
use super::{Expression, Location, pointer_shape::PointerShape};

/// Suzの具体的な整数型。格納範囲と対応するC型を定める。Lenはビット演算を持たない個数用の型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum IntegerType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Len,
}

impl IntegerType {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "i8" => Some(Self::I8),
            "i16" => Some(Self::I16),
            "i32" => Some(Self::I32),
            "i64" => Some(Self::I64),
            "u8" => Some(Self::U8),
            "u16" => Some(Self::U16),
            "u32" => Some(Self::U32),
            "u64" => Some(Self::U64),
            "len_t" => Some(Self::Len),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Len => "len_t",
        }
    }
    pub fn c_name(self) -> &'static str {
        match self {
            Self::I8 => "int8_t",
            Self::I16 => "int16_t",
            Self::I32 => "int32_t",
            Self::I64 => "int64_t",
            Self::U8 => "uint8_t",
            Self::U16 => "uint16_t",
            Self::U32 => "uint32_t",
            Self::U64 => "uint64_t",
            Self::Len => "int32_t",
        }
    }
    /// 生成Cの格納型の符号。値域が非負でもlen_tのint32_tは符号付き。
    pub fn c_signed(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::Len
        )
    }
    // len_t の31は値域のビット数。言語上のビット幅ではなく、Cではint32_tを使う。
    pub fn bits(self) -> u32 {
        match self {
            Self::Len => 31,
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 => 64,
        }
    }
    pub fn bounds(self) -> (i128, i128) {
        let bits = self.bits();
        let signed = matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64);
        if signed {
            (-(1_i128 << (bits - 1)), (1_i128 << (bits - 1)) - 1)
        } else {
            (0, (1_i128 << bits) - 1)
        }
    }
}

/// Suzの具体的な浮動小数点型（f32またはf64）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FloatType {
    F32,
    F64,
}
impl FloatType {
    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
    pub fn c_name(self) -> &'static str {
        match self {
            Self::F32 => "float",
            Self::F64 => "double",
        }
    }
}

/// 列挙型の識別番号、整数の基底型、列挙子数。番号はプログラム内の宣言を参照する。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EnumType {
    pub id: usize,
    pub base: IntegerType,
    pub count: usize,
    /// error宣言は整数との変換を持たない。
    pub is_error: bool,
}

/// 列挙型の宣言。列挙子の名前と、宣言を読み飛ばすためのトークン範囲を保持する。
#[derive(Clone)]
pub(crate) struct EnumDeclaration {
    pub name: String,
    pub location: Location,
    pub ty: EnumType,
    pub variants: Vec<String>,
    pub start: usize,
    pub end: usize,
}

/// 値域制限型の識別番号、整数の基底型、宣言された最小値・最大値（両端含む）。
/// `Type` のサイズを増やさないよう、上下限は基底型の符号付き／符号なし表現として64ビットで保持する。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RangeType {
    pub id: usize,
    pub base: IntegerType,
    min_bits: u64,
    max_bits: u64,
    resolved: bool,
}

impl RangeType {
    pub fn is_resolved(self) -> bool {
        self.resolved
    }
    pub fn unresolved(id: usize, base: IntegerType) -> Self {
        Self {
            id,
            base,
            min_bits: 0,
            max_bits: 0,
            resolved: false,
        }
    }
    pub fn set_bounds(&mut self, min: i128, max: i128) {
        if self.base.bounds().0 < 0 {
            self.min_bits = (min as i64) as u64;
            self.max_bits = (max as i64) as u64;
        } else {
            self.min_bits = min as u64;
            self.max_bits = max as u64;
        }
        self.resolved = true;
    }
    pub fn bounds(self) -> (i128, i128) {
        debug_assert!(self.resolved, "unresolved range type {}", self.id);
        if self.base.bounds().0 < 0 {
            (
                i128::from(self.min_bits as i64),
                i128::from(self.max_bits as i64),
            )
        } else {
            (i128::from(self.min_bits), i128::from(self.max_bits))
        }
    }
}

/// 値域制限型の宣言。上下限の定数式と、宣言を読み飛ばすためのトークン範囲を保持する。
#[derive(Clone)]
pub(crate) struct RangeDeclaration {
    pub name: String,
    pub location: Location,
    pub ty: RangeType,
    pub start_expr: Expression,
    pub end_expr: Expression,
    pub inclusive: bool,
    pub start: usize,
    pub end: usize,
}

/// 汎用数値型を具体化した一つの整数型または浮動小数点型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ScalarType {
    Integer(IntegerType),
    Float(FloatType),
}

// 内部の型関数で扱う、独立したintとfloatの型代入の組み合わせ数。
pub(crate) const NUMERIC_COMBINATIONS: usize = 18;

/// ASTと意味検査で共有する型表現。
/// 具体的な型に加え、汎用のint・float、型の組み合わせごとの結果、内部の正確な整数を表す。
/// Structの番号は構造体宣言、Functionの番号は共通化した関数値の型を参照する。汎用の型はC生成までに具体化する。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Type {
    /// 未定義の型名を読んだ後も構文を解析するための印。意味検査へは渡さない。
    Unresolved,
    /// 配列への参照値。`mutable=true` は `#[T]`、`false` は `.[T]`。`nilable=true` は `?` 付き。
    ArrayRef {
        id: usize,
        mutable: bool,
        nilable: bool,
    },
    Array(usize), // 寿命グラフ内部の配列本体専用。単独の値型としては使わない。
    Pointer {
        leaf: PointerLeaf,
        shape: PointerShape,
    },
    CPointer,
    CInteger(CIntegerType),
    Parameter(usize),
    Application(usize), // 構文中の構造体への型適用。
    StaticOf(usize),    // 構文中の `typeof(式)`。意味検査で式の型へ置き換える。
    StaticShape(usize), // 構文中の保存可能なfnshapeへの型適用。
    Shape(usize),       // 構文中の呼び出し専用fnshapeへの型適用。
    /// 構文中の `interrupt fn Shape`（`?` 付きならnil許容）。番号はfnshapeへの型適用。
    InterruptShape(usize, bool),
    GenericInt,
    GenericFloat,
    Numeric([Option<ScalarType>; NUMERIC_COMBINATIONS]), // intとfloatの内部の型関数。
    Exact, // 内部の数学的な整数。ソースで指定する格納型ではない。
    Struct(usize),
    StaticFunction(usize), // 保存・返却できるトップレベルの関数値。
    Function(usize),       // 呼び出しと転送だけができる仮引数。
    /// Cへ渡す `interrupt fn` の関数ポインタ（[interrupt.pass]）。番号は関数値の型、真ならnil許容。
    Interrupt(usize, bool),
    /// Cから受け取ったデータポインタ（[interrupt.pointer]）。由来を追跡しないので、
    /// 変換（[interrupt.convert]）を通してだけSuzの参照にする。末端は数値型・C構造体・void。
    CData(CDataLeaf),
    /// 待たずに値を受け渡すスカラの原子セル `atomic T`（[atomic.type]）。
    Atomic(AtomicLeaf),
    /// 複合値を受け渡すトリプルバッファ `knob T`（[knob.type]）。
    Knob(KnobLeaf),
    Enum(EnumType),
    Range(RangeType),
    Void,
    Float(FloatType),
    Integer(IntegerType),
    Bool,
    Char,
    Symbol,
    Text,
}

/// `atomic T` の値の型。64ビット以下のスカラに限る。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AtomicLeaf {
    Integer(IntegerType),
    Float(FloatType),
    Bool,
    Char,
    Enum(EnumType),
    Range(RangeType),
}

impl AtomicLeaf {
    pub fn ty(self) -> Type {
        match self {
            Self::Integer(ty) => Type::Integer(ty),
            Self::Float(ty) => Type::Float(ty),
            Self::Bool => Type::Bool,
            Self::Char => Type::Char,
            Self::Enum(ty) => Type::Enum(ty),
            Self::Range(ty) => Type::Range(ty),
        }
    }
    pub fn from_type(ty: Type) -> Option<Self> {
        Some(match ty {
            Type::Integer(ty) if ty != IntegerType::Len => Self::Integer(ty),
            Type::Float(ty) => Self::Float(ty),
            Type::Bool => Self::Bool,
            Type::Char => Self::Char,
            Type::Enum(ty) if !ty.is_error => Self::Enum(ty),
            Type::Range(ty) => Self::Range(ty),
            _ => return None,
        })
    }
}

/// `knob T` の値の型。スカラ・`symbol`・`static fn` と、それらだけからなる構造体。
/// 構造体のフィールドの制約は意味検査で確かめる。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum KnobLeaf {
    Scalar(AtomicLeaf),
    Symbol,
    StaticFunction(usize),
    Struct(usize),
    /// 構文中の `knob static fn Shape`。番号はfnshapeへの型適用。意味検査で解決する。
    Shape(usize),
    /// 構文中の `knob Box[i32]`。番号は構造体への型適用。意味検査で構造体へ解決する。
    Application(usize),
}

impl KnobLeaf {
    pub fn ty(self) -> Type {
        match self {
            Self::Scalar(leaf) => leaf.ty(),
            Self::Symbol => Type::Symbol,
            Self::StaticFunction(id) => Type::StaticFunction(id),
            Self::Struct(id) => Type::Struct(id),
            Self::Shape(id) => Type::StaticShape(id),
            Self::Application(id) => Type::Application(id),
        }
    }
    pub fn from_type(ty: Type) -> Option<Self> {
        Some(match ty {
            Type::Symbol => Self::Symbol,
            Type::StaticShape(id) => Self::Shape(id),
            Type::Application(id) => Self::Application(id),
            Type::StaticFunction(id) => Self::StaticFunction(id),
            Type::Struct(id) => Self::Struct(id),
            ty => Self::Scalar(AtomicLeaf::from_type(ty)?),
        })
    }
    /// 生成Cでのセルの型名。スカラはCの型、ほかは型の番号で区別する。
    pub fn c_name(self) -> String {
        match self {
            Self::Scalar(leaf) => format!("suz_knob_{}", leaf.ty().c_name()),
            Self::Symbol => "suz_knob_symbol".into(),
            Self::StaticFunction(id) => format!("suz_knob_f{id}"),
            Self::Struct(id) => format!("suz_knob_s{id}"),
            Self::Shape(_) | Self::Application(_) => {
                unreachable!("unresolved knob type reached code generation")
            }
        }
    }
}

/// Cから受け取ったデータポインタの指す先。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CDataLeaf {
    /// 指す先の型。`void` は型を持たないバイト列。
    pub target: CDataTarget,
    pub readonly: bool,
    pub nilable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CDataTarget {
    Void,
    Integer(IntegerType),
    Float(FloatType),
    CInteger(CIntegerType),
    Struct(usize),
}

impl CDataTarget {
    pub fn ty(self) -> Type {
        match self {
            Self::Void => Type::Void,
            Self::Integer(ty) => Type::Integer(ty),
            Self::Float(ty) => Type::Float(ty),
            Self::CInteger(ty) => Type::CInteger(ty),
            Self::Struct(id) => Type::Struct(id),
        }
    }
    pub fn from_type(ty: Type) -> Option<Self> {
        Some(match ty {
            Type::Void => Self::Void,
            Type::Integer(ty) if ty != IntegerType::Len => Self::Integer(ty),
            Type::Float(ty) => Self::Float(ty),
            Type::CInteger(ty) => Self::CInteger(ty),
            Type::Struct(id) => Self::Struct(id),
            _ => return None,
        })
    }
}

/// ポインタの末端の値型。各段のnil許容性はPointerShapeで別に持つ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PointerLeaf {
    ArrayRef {
        id: usize,
        mutable: bool,
        nilable: bool,
    },
    Array(usize),
    CPointer,
    CInteger(CIntegerType),
    Parameter(usize),
    Application(usize),
    StaticOf(usize),
    StaticShape(usize),
    Shape(usize),
    InterruptShape(usize, bool),
    GenericInt,
    GenericFloat,
    Numeric([Option<ScalarType>; NUMERIC_COMBINATIONS]),
    Exact,
    Struct(usize),
    StaticFunction(usize),
    Function(usize),
    Interrupt(usize, bool),
    CData(CDataLeaf),
    Atomic(AtomicLeaf),
    Knob(KnobLeaf),
    Enum(EnumType),
    Range(RangeType),
    Void,
    Float(FloatType),
    Integer(IntegerType),
    Bool,
    Char,
    Symbol,
    Text,
}
impl Type {
    pub fn array_id(self) -> Option<usize> {
        match self {
            Self::ArrayRef { id, .. } => Some(id),
            _ => None,
        }
    }
    pub fn is_writable_array(self) -> bool {
        matches!(self, Self::ArrayRef { mutable: true, .. })
    }
    pub fn is_readonly_array(self) -> bool {
        matches!(self, Self::ArrayRef { mutable: false, .. })
    }
    /// 部分配列でも、元の参照の書き込み可否を引き継ぐ。
    pub fn array_reference(self, readonly: bool) -> Self {
        let Self::Array(id) = self else {
            unreachable!("array storage type")
        };
        Self::ArrayRef {
            id,
            mutable: !readonly,
            nilable: false,
        }
    }
    pub fn pointer(self) -> Self {
        let leaf = match self {
            Self::Unresolved => return Self::Unresolved,
            Self::Pointer { leaf, shape } => {
                return Self::Pointer {
                    leaf,
                    shape: shape.push(),
                };
            }
            Self::ArrayRef {
                id,
                mutable,
                nilable,
            } => PointerLeaf::ArrayRef {
                id,
                mutable,
                nilable,
            },
            Self::Array(id) => PointerLeaf::Array(id),
            Self::CPointer => PointerLeaf::CPointer,
            Self::CInteger(v) => PointerLeaf::CInteger(v),
            Self::Parameter(id) => PointerLeaf::Parameter(id),
            Self::Application(id) => PointerLeaf::Application(id),
            Self::StaticOf(id) => PointerLeaf::StaticOf(id),
            Self::StaticShape(id) => PointerLeaf::StaticShape(id),
            Self::Shape(id) => PointerLeaf::Shape(id),
            Self::GenericInt => PointerLeaf::GenericInt,
            Self::GenericFloat => PointerLeaf::GenericFloat,
            Self::Numeric(v) => PointerLeaf::Numeric(v),
            Self::Exact => PointerLeaf::Exact,
            Self::Struct(v) => PointerLeaf::Struct(v),
            Self::StaticFunction(v) => PointerLeaf::StaticFunction(v),
            Self::Function(v) => PointerLeaf::Function(v),
            Self::InterruptShape(v, n) => PointerLeaf::InterruptShape(v, n),
            Self::Interrupt(v, n) => PointerLeaf::Interrupt(v, n),
            Self::CData(v) => PointerLeaf::CData(v),
            Self::Atomic(v) => PointerLeaf::Atomic(v),
            Self::Knob(v) => PointerLeaf::Knob(v),
            Self::Enum(v) => PointerLeaf::Enum(v),
            Self::Range(v) => PointerLeaf::Range(v),
            Self::Void => PointerLeaf::Void,
            Self::Float(v) => PointerLeaf::Float(v),
            Self::Integer(v) => PointerLeaf::Integer(v),
            Self::Bool => PointerLeaf::Bool,
            Self::Char => PointerLeaf::Char,
            Self::Symbol => PointerLeaf::Symbol,
            Self::Text => PointerLeaf::Text,
        };
        Self::Pointer {
            leaf,
            shape: PointerShape::new(),
        }
    }
    pub fn is_reference(self) -> bool {
        matches!(self, Self::Pointer { .. } | Self::ArrayRef { .. })
    }
    pub fn is_nilable(self) -> bool {
        matches!(self, Self::Pointer { shape, .. } if shape.is_nilable())
            || matches!(self, Self::ArrayRef { nilable: true, .. })
    }
    pub fn is_readonly_pointer(self) -> bool {
        matches!(self, Self::Pointer { shape, .. } if shape.is_readonly())
    }
    pub fn is_nonnil(self) -> bool {
        self.is_reference() && !self.is_nilable()
    }
    pub fn with_nilable(self, enabled: bool) -> Self {
        match self {
            Self::Pointer { leaf, shape } => Self::Pointer {
                leaf,
                shape: shape.with_nilable(enabled),
            },
            Self::ArrayRef { id, mutable, .. } => Self::ArrayRef {
                id,
                mutable,
                nilable: enabled,
            },
            _ => self,
        }
    }
    pub fn with_readonly(self, enabled: bool) -> Self {
        match self {
            Self::Pointer { leaf, shape } => Self::Pointer {
                leaf,
                shape: shape.with_readonly(enabled),
            },
            _ => self,
        }
    }
    /// 最外側のnil許容性・読み取り専用性を広げる。要素型と実体は保つ。
    pub fn lifts_to(self, to: Self) -> bool {
        match (self, to) {
            (Self::Pointer { .. }, Self::Pointer { .. }) => {
                let from_ro = self.is_readonly_pointer();
                let to_ro = to.is_readonly_pointer();
                let from_nil = self.is_nilable();
                let to_nil = to.is_nilable();
                self.pointee() == to.pointee()
                    && (!from_ro || to_ro)
                    && (!from_nil || to_nil)
                    && (from_ro != to_ro || from_nil != to_nil)
            }
            (
                Self::ArrayRef {
                    id: from_id,
                    mutable: from_mut,
                    nilable: from_nil,
                },
                Self::ArrayRef {
                    id: to_id,
                    mutable: to_mut,
                    nilable: to_nil,
                },
            ) => {
                from_id == to_id
                    && (from_mut || !to_mut)
                    && (!from_nil || to_nil)
                    && (from_mut != to_mut || from_nil != to_nil)
            }
            _ => false,
        }
    }
    pub fn pointee(self) -> Option<Self> {
        let Self::Pointer { leaf, shape } = self else {
            return None;
        };
        if shape.depth() > 1 {
            return Some(Self::Pointer {
                leaf,
                shape: shape.pop(),
            });
        }
        Some(match leaf {
            PointerLeaf::ArrayRef {
                id,
                mutable,
                nilable,
            } => Self::ArrayRef {
                id,
                mutable,
                nilable,
            },
            PointerLeaf::Array(id) => Self::Array(id),
            PointerLeaf::CPointer => Self::CPointer,
            PointerLeaf::CInteger(v) => Self::CInteger(v),
            PointerLeaf::Parameter(id) => Self::Parameter(id),
            PointerLeaf::Application(id) => Self::Application(id),
            PointerLeaf::StaticOf(id) => Self::StaticOf(id),
            PointerLeaf::StaticShape(id) => Self::StaticShape(id),
            PointerLeaf::Shape(id) => Self::Shape(id),
            PointerLeaf::GenericInt => Self::GenericInt,
            PointerLeaf::GenericFloat => Self::GenericFloat,
            PointerLeaf::Numeric(v) => Self::Numeric(v),
            PointerLeaf::Exact => Self::Exact,
            PointerLeaf::Struct(v) => Self::Struct(v),
            PointerLeaf::StaticFunction(v) => Self::StaticFunction(v),
            PointerLeaf::Function(v) => Self::Function(v),
            PointerLeaf::InterruptShape(v, n) => Self::InterruptShape(v, n),
            PointerLeaf::Interrupt(v, n) => Self::Interrupt(v, n),
            PointerLeaf::CData(v) => Self::CData(v),
            PointerLeaf::Atomic(v) => Self::Atomic(v),
            PointerLeaf::Knob(v) => Self::Knob(v),
            PointerLeaf::Enum(v) => Self::Enum(v),
            PointerLeaf::Range(v) => Self::Range(v),
            PointerLeaf::Void => Self::Void,
            PointerLeaf::Float(v) => Self::Float(v),
            PointerLeaf::Integer(v) => Self::Integer(v),
            PointerLeaf::Bool => Self::Bool,
            PointerLeaf::Char => Self::Char,
            PointerLeaf::Symbol => Self::Symbol,
            PointerLeaf::Text => Self::Text,
        })
    }
}

impl Type {
    /// ポインタの深さを除いた型。汎用数値型と関数型の宣言を調べるときに使う。
    pub fn leaf(mut self) -> Self {
        while let Some(inner) = self.pointee() {
            self = inner;
        }
        self
    }
    pub fn generic(self) -> bool {
        matches!(self, Self::GenericInt | Self::GenericFloat)
    }
    pub fn symbolic(self) -> bool {
        self.generic() || matches!(self, Self::Numeric(_))
    }
    /// 取りうる結果がすべて整数である記号的な型も含む。
    pub fn is_integer(self) -> bool {
        match self {
            Self::Integer(_) | Self::Range(_) | Self::GenericInt => true,
            Self::Numeric(types) => types
                .iter()
                .flatten()
                .all(|ty| matches!(ty, ScalarType::Integer(_))),
            _ => false,
        }
    }
    /// 取りうる結果がすべて浮動小数点型である記号的な型も含む。
    pub fn is_float(self) -> bool {
        match self {
            Self::Float(_) | Self::GenericFloat => true,
            Self::Numeric(types) => types
                .iter()
                .flatten()
                .all(|ty| matches!(ty, ScalarType::Float(_))),
            _ => false,
        }
    }
    /// 具体型と記号的な整数・浮動小数点型を含む。
    pub fn is_numeric(self) -> bool {
        matches!(self, Self::Numeric(_)) || self.is_integer() || self.is_float()
    }
    pub fn is_text(self) -> bool {
        matches!(self, Self::Symbol | Self::Text)
    }
    pub fn integer_bounds(self) -> Option<(i128, i128)> {
        match self {
            Self::Char => Some((0, 0x10ffff)),
            Self::Integer(ty) => Some(ty.bounds()),
            Self::Range(ty) => Some(ty.bounds()),
            Self::Enum(ty) => Some((0, ty.count as i128 - 1)),
            _ => None,
        }
    }
    pub fn integer_storage(self) -> Option<IntegerType> {
        match self {
            Self::Char => Some(IntegerType::U32),
            Self::Integer(ty) => Some(ty),
            Self::Range(ty) => Some(ty.base),
            Self::Enum(ty) => Some(ty.base),
            _ => None,
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        if let Some(ty) = CIntegerType::from_name(name) {
            Some(Self::CInteger(ty))
        } else if name == "int" {
            Some(Self::GenericInt)
        } else if name == "float" {
            Some(Self::GenericFloat)
        } else if name == "char" {
            Some(Self::Char)
        } else if name == "symbol" {
            Some(Self::Symbol)
        } else if name == "text" {
            Some(Self::Text)
        } else if name == "void" {
            Some(Self::Void)
        } else if name == "bool" {
            Some(Self::Bool)
        } else if name == "f32" {
            Some(Self::Float(FloatType::F32))
        } else if name == "f64" {
            Some(Self::Float(FloatType::F64))
        } else {
            IntegerType::from_name(name).map(Self::Integer)
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Unresolved => "unresolved type",
            Self::Pointer { .. } => match (self.is_readonly_pointer(), self.is_nilable()) {
                (false, false) => "mut",
                (false, true) => "mut?",
                (true, false) => "ref",
                (true, true) => "ref?",
            },
            Self::ArrayRef {
                mutable: false,
                nilable: false,
                ..
            } => "readonly array",
            Self::ArrayRef {
                mutable: false,
                nilable: true,
                ..
            } => "nilable readonly array",
            Self::ArrayRef {
                mutable: true,
                nilable: false,
                ..
            } => "array",
            Self::ArrayRef {
                mutable: true,
                nilable: true,
                ..
            } => "nilable array",
            Self::Array(_) => "array",
            Self::CPointer => "*const void",
            Self::CInteger(ty) => ty.name(),
            Self::Parameter(_) => "type parameter",
            Self::StaticShape(_) => "static fn",
            Self::Shape(_) => "fn",
            Self::Application(_) => "generic struct",
            Self::StaticOf(_) => "typeof",
            Self::Exact => "exact integer",
            Self::GenericInt => "int",
            Self::GenericFloat => "float",
            Self::Numeric(_) => {
                if self.is_integer() {
                    "int"
                } else {
                    "float"
                }
            }
            Self::Integer(ty) => ty.name(),
            Self::Float(ty) => ty.name(),
            Self::Char => "char",
            Self::Symbol => "symbol",
            Self::Text => "text",
            Self::Bool => "bool",
            Self::Void => "void",
            Self::Enum(_) => "enum",
            Self::Range(_) => "range",
            Self::Struct(_) => "struct",
            Self::StaticFunction(_) | Self::Function(_) => "function",
            Self::InterruptShape(..) | Self::Interrupt(..) => "interrupt fn",
            Self::CData(_) => "C pointer",
            Self::Atomic(_) => "atomic",
            Self::Knob(_) => "knob",
        }
    }
    pub fn c_name(self) -> String {
        match self {
            Self::Unresolved => unreachable!("unresolved type reached code generation"),
            Self::ArrayRef {
                id, mutable: true, ..
            } => format!("suz_array_{id}"),
            Self::ArrayRef {
                id, mutable: false, ..
            } => format!("suz_readonly_array_{id}"),
            Self::Array(_) => unreachable!("array storage has no standalone C value type"),
            Self::Pointer { .. } => format!("typeof({} *)", self.pointee().unwrap().c_name()),
            Self::CPointer => "suz_ffi_bytes".into(),
            Self::CInteger(ty) => ty.c_name().into(),
            Self::Exact => "suz_exact".into(),
            Self::Parameter(_)
            | Self::StaticShape(_)
            | Self::Shape(_)
            | Self::Application(_)
            | Self::StaticOf(_)
            | Self::GenericInt
            | Self::GenericFloat
            | Self::Numeric(_) => {
                unreachable!("generic types are resolved before code generation")
            }
            Self::Struct(id) => format!("suz_struct_{id}"),
            Self::StaticFunction(id) => format!("suz_fntype_{id}"),
            Self::Function(id) => format!("suz_callback_{id}"),
            Self::Interrupt(id, _) => format!("suz_fntype_{id}"),
            Self::Atomic(leaf) => leaf.ty().c_name(),
            Self::Knob(leaf) => leaf.c_name(),
            Self::CData(leaf) => {
                let target = match leaf.target {
                    CDataTarget::Void => "void".to_owned(),
                    target => target.ty().c_name(),
                };
                // 宣言の先頭の const がポインタ自体に掛かるよう、typeof で1つの型にする。
                format!(
                    "typeof({}{target} *)",
                    if leaf.readonly { "const " } else { "" }
                )
            }
            Self::InterruptShape(..) => {
                unreachable!("interrupt fn types are resolved before code generation")
            }
            Self::Integer(ty) => ty.c_name().into(),
            Self::Float(ty) => ty.c_name().into(),
            Self::Char => "uint32_t".into(),
            Self::Symbol => "suz_text".into(),
            Self::Text => "suz_text_view".into(),
            Self::Bool => "_Bool".into(),
            Self::Void => "void".into(),
            Self::Enum(ty) => ty.base.c_name().into(),
            Self::Range(ty) => ty.base.c_name().into(),
        }
    }
    pub fn patch_ranges(&mut self, ranges: &[RangeDeclaration]) {
        match self {
            Self::Range(ty) => *ty = ranges[ty.id].ty,
            Self::Pointer {
                leaf: PointerLeaf::Range(ty),
                ..
            } => *ty = ranges[ty.id].ty,
            Self::Atomic(AtomicLeaf::Range(ty))
            | Self::Knob(KnobLeaf::Scalar(AtomicLeaf::Range(ty)))
            | Self::Pointer {
                leaf:
                    PointerLeaf::Atomic(AtomicLeaf::Range(ty))
                    | PointerLeaf::Knob(KnobLeaf::Scalar(AtomicLeaf::Range(ty))),
                ..
            } => *ty = ranges[ty.id].ty,
            _ => {}
        }
    }
}

/// C環境で幅や符号が決まる整数型。Suzの演算型と分けて保持する。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CIntegerType {
    Int,
    Uint,
    Long,
    Ulong,
    Size,
    Char,
}
impl CIntegerType {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "_int" => Self::Int,
            "_uint" => Self::Uint,
            "_long" => Self::Long,
            "_ulong" => Self::Ulong,
            "_size_t" => Self::Size,
            "_char" => Self::Char,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Int => "_int",
            Self::Uint => "_uint",
            Self::Long => "_long",
            Self::Ulong => "_ulong",
            Self::Size => "_size_t",
            Self::Char => "_char",
        }
    }
    pub fn c_name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Uint => "unsigned int",
            Self::Long => "long",
            Self::Ulong => "unsigned long",
            Self::Size => "size_t",
            Self::Char => "char",
        }
    }
    pub fn limits(self) -> (&'static str, &'static str) {
        match self {
            Self::Int => ("INT_MIN", "INT_MAX"),
            Self::Uint => ("0", "UINT_MAX"),
            Self::Long => ("LONG_MIN", "LONG_MAX"),
            Self::Ulong => ("0", "ULONG_MAX"),
            Self::Size => ("0", "SIZE_MAX"),
            Self::Char => ("CHAR_MIN", "CHAR_MAX"),
        }
    }
}
