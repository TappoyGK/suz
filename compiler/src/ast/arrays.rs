//! 配列の要素型・次元数・次元ごとの添字の型（列挙型・値域制限型）を共通化する。長さの次元の値は型に含めない。
use super::{EnumDeclaration, EnumType, RangeDeclaration, RangeType, Type};
use std::collections::BTreeMap;

/// 配列の「添字の型の次元」に指定できる型（列挙型または値域制限型）。
/// 汎用宣言の中では、`@needs K: index` を持つ型引数も書ける（[generic.needs-index]）。
/// 型引数の次元は具体化で列挙型または値域制限型へ置き換え、C生成へは渡さない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ArrayIndexType {
    Enum(EnumType),
    Range(RangeType),
    /// 宣言内の添字で示す型引数。
    Parameter(usize),
}

impl ArrayIndexType {
    pub fn ty(self) -> Type {
        match self {
            Self::Enum(ty) => Type::Enum(ty),
            Self::Range(ty) => Type::Range(ty),
            Self::Parameter(id) => Type::Parameter(id),
        }
    }

    /// 具体型の添字の型へ変換する。列挙型・値域制限型・型引数以外は添字の型にならない。
    pub fn from_type(ty: Type) -> Option<Self> {
        match ty {
            Type::Enum(ty) if !ty.is_error => Some(Self::Enum(ty)),
            Type::Range(ty) => Some(Self::Range(ty)),
            Type::Parameter(id) => Some(Self::Parameter(id)),
            _ => None,
        }
    }

    /// 長さが型から決まらない型引数の次元か。
    pub fn is_parameter(self) -> bool {
        matches!(self, Self::Parameter(_))
    }

    /// 次元の長さ。型引数の次元は具体化まで長さが決まらないため、呼び出し元で先に除く。
    pub fn count_i128(self) -> i128 {
        match self {
            Self::Enum(ty) => ty.count as i128,
            Self::Range(ty) => {
                let (lo, hi) = ty.bounds();
                hi - lo + 1
            }
            Self::Parameter(_) => unreachable!("type parameter dimensions have no static length"),
        }
    }

    pub fn count_len(self) -> Option<i32> {
        if self.is_parameter() {
            return None;
        }
        let count = self.count_i128();
        (count <= i128::from(i32::MAX)).then_some(count as i32)
    }

    pub fn min_value(self) -> i128 {
        match self {
            Self::Enum(_) => 0,
            Self::Range(ty) => ty.bounds().0,
            Self::Parameter(_) => unreachable!("type parameter dimensions have no static bounds"),
        }
    }

    /// 表示名。型引数は `parameter` で名前を引く。
    pub fn name(
        self,
        enums: &[EnumDeclaration],
        ranges: &[RangeDeclaration],
        parameter: &dyn Fn(usize) -> String,
    ) -> String {
        match self {
            Self::Enum(ty) => enums[ty.id].name.clone(),
            Self::Range(ty) => ranges[ty.id].name.clone(),
            Self::Parameter(id) => parameter(id),
        }
    }

    pub fn patch_ranges(&mut self, ranges: &[RangeDeclaration]) {
        if let Self::Range(ty) = self {
            *ty = ranges[ty.id].ty;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ArrayType {
    pub element: Type,
    pub dims: Vec<Option<ArrayIndexType>>,
    pub soa: bool,
}

impl ArrayType {
    pub fn rank(&self) -> usize {
        self.dims.len()
    }

    pub fn first_index_type(&self) -> Option<ArrayIndexType> {
        self.dims.first().copied().flatten()
    }

    pub fn sub_dims(&self) -> Vec<Option<ArrayIndexType>> {
        self.dims[1..].to_vec()
    }

    pub fn runtime_dim_count(&self) -> usize {
        self.dims.iter().filter(|d| d.is_none()).count()
    }

    pub fn runtime_dim_index(&self, axis: usize) -> Option<usize> {
        self.dims[axis]
            .is_none()
            .then(|| self.dims[..axis].iter().filter(|d| d.is_none()).count())
    }

    /// 次元に型引数を持つか。持つ配列型は具体化まで長さが決まらない。
    pub fn has_parameter_dim(&self) -> bool {
        self.dims.iter().flatten().any(|d| d.is_parameter())
    }

    pub fn format_dims(
        &self,
        enums: &[EnumDeclaration],
        ranges: &[RangeDeclaration],
        parameter: &dyn Fn(usize) -> String,
    ) -> Option<String> {
        if self.dims.len() == 1 && self.dims[0].is_none() {
            return None;
        }
        Some(
            self.dims
                .iter()
                .map(|d| match d {
                    Some(index_ty) => index_ty.name(enums, ranges, parameter),
                    None => "_".into(),
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    }
}

#[derive(Clone, Default)]
pub(crate) struct Types {
    pub entries: Vec<ArrayType>,
    ids: BTreeMap<ArrayType, usize>,
    /// 配列型構文の寸法位置に書かれた値域制限型 `(range_id, location)`。
    pub range_dim_uses: Vec<(usize, super::Location)>,
}
impl Types {
    pub fn intern_dims(
        &mut self,
        element: Type,
        dims: Vec<Option<ArrayIndexType>>,
        soa: bool,
    ) -> Type {
        let array = ArrayType { element, dims, soa };
        if let Some(&id) = self.ids.get(&array) {
            return Type::Array(id);
        }
        let id = self.entries.len();
        self.ids.insert(array.clone(), id);
        self.entries.push(array);
        Type::Array(id)
    }
    pub fn truncate(&mut self, length: usize) {
        self.entries.truncate(length);
        self.ids.retain(|_, id| *id < length);
    }
    pub fn get(&self, id: usize) -> &ArrayType {
        &self.entries[id]
    }
    pub fn patch_ranges(&mut self, ranges: &[super::RangeDeclaration]) {
        self.ids.clear();
        for (id, entry) in self.entries.iter_mut().enumerate() {
            entry.element.patch_ranges(ranges);
            for index_ty in entry.dims.iter_mut().flatten() {
                index_ty.patch_ranges(ranges);
            }
            self.ids.insert(entry.clone(), id);
        }
    }
}

/// 型の同一性には含めず、仮引数または不変の参照の宣言で束縛する寸法名。
#[derive(Clone)]
pub(crate) struct Dimension {
    pub name: String,
    pub index: usize,
    pub location: super::Location,
}

/// SoA 配列の葉列（元の構造体から葉までのフィールド番号経路と葉の型）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SoaLeaf {
    pub path: Vec<usize>,
    pub ty: Type,
}

/// 構造体 `struct_id` の全葉列を宣言順に展開する。
pub(crate) fn soa_leaves(
    struct_id: usize,
    get_fields: &impl Fn(usize) -> Vec<Type>,
) -> Vec<SoaLeaf> {
    fn walk(
        struct_id: usize,
        prefix: &mut Vec<usize>,
        get_fields: &impl Fn(usize) -> Vec<Type>,
        out: &mut Vec<SoaLeaf>,
    ) {
        for (i, ty) in get_fields(struct_id).into_iter().enumerate() {
            prefix.push(i);
            if let Type::Struct(sub_id) = ty {
                walk(sub_id, prefix, get_fields, out);
            } else {
                out.push(SoaLeaf {
                    path: prefix.clone(),
                    ty,
                });
            }
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    let mut prefix = Vec::new();
    walk(struct_id, &mut prefix, get_fields, &mut out);
    out
}

/// 構造体 `struct_id` の `field_index` 番目フィールドが占める葉列の範囲 `(offset, count)` を返す。
pub(crate) fn soa_field_range(
    struct_id: usize,
    field_index: usize,
    get_fields: &impl Fn(usize) -> Vec<Type>,
) -> (usize, usize) {
    fn count_leaves(ty: Type, get_fields: &impl Fn(usize) -> Vec<Type>) -> usize {
        if let Type::Struct(sub_id) = ty {
            get_fields(sub_id)
                .into_iter()
                .map(|t| count_leaves(t, get_fields))
                .sum()
        } else {
            1
        }
    }
    let fields = get_fields(struct_id);
    let mut offset = 0;
    for (i, &ty) in fields.iter().enumerate() {
        let count = count_leaves(ty, get_fields);
        if i == field_index {
            return (offset, count);
        }
        offset += count;
    }
    unreachable!("valid struct field index")
}
