//! 実引数から名前付き型引数を決める。確定型を先に集め、リテラルの既定型は後で使う。
use super::super::{
    expression,
    scope::{Scope, Signature},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FloatType, IntegerType, Location, Type},
};

#[derive(Clone, Copy)]
struct Candidate {
    ty: Type,
    location: Location,
    template_only: bool,
}

impl Candidate {
    fn argument(ty: Type, expr: &Expression) -> Self {
        let mut direct = expr;
        while let ExpressionKind::Group(inner) = &direct.kind {
            direct = inner;
        }
        Self {
            ty,
            location: expr.location,
            template_only: matches!(direct.kind, ExpressionKind::Template(_)),
        }
    }
}

pub(super) struct Inferred {
    pub types: Vec<Type>,
    /// 直接テンプレートだけから決まった型。実行時テンプレートだけなら拒否する。
    pub template_only: Vec<bool>,
}

pub(super) fn resolve(
    signature: &Signature,
    arguments: &[Expression],
    scope: &Scope,
    location: Location,
    defer_checks: bool,
) -> Result<Inferred, Diagnostic> {
    resolve_after(signature, arguments, scope, location, defer_checks, &[])
}

/// 先頭の型引数を`receiver`で固定し、残りを実引数から決める。メソッド固有の型引数では、
/// 受け手の型引数を受け手の型から固定し、受け手の実引数は推論に使わない。
pub(super) fn resolve_after(
    signature: &Signature,
    arguments: &[Expression],
    scope: &Scope,
    location: Location,
    defer_checks: bool,
    receiver: &[Type],
) -> Result<Inferred, Diagnostic> {
    let mut candidates: Vec<_> = signature
        .type_parameter_names
        .as_deref()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .enumerate()
        .map(|(index, name)| {
            (
                name.as_str(),
                receiver.get(index).map(|&ty| Candidate {
                    ty,
                    location,
                    template_only: false,
                }),
            )
        })
        .collect();
    let skip = usize::from(!receiver.is_empty());
    let known: Vec<_> = arguments
        .iter()
        .enumerate()
        .map(|(index, arg)| {
            if index < skip {
                None
            } else {
                known_type(arg, scope)
            }
        })
        .collect();
    for ((argument, parameter), actual) in arguments.iter().zip(&signature.parameters).zip(&known) {
        if let Some(actual) = actual {
            constrain(
                *parameter,
                Candidate::argument(*actual, argument),
                scope,
                &mut candidates,
                &[],
                defer_checks,
            )?;
        }
    }
    // この集合は既定型を選ぶ前に固定する。先に置かれたリテラルの既定型を、
    // 後ろのリテラルへの要求型として使うと、引数順で結果が変わってしまう。
    let fixed: Vec<_> = candidates
        .iter()
        .map(|(_, candidate)| candidate.is_some())
        .collect();
    if fixed.iter().any(|fixed| !fixed) {
        for (index, ((argument, parameter), known)) in arguments
            .iter()
            .zip(&signature.parameters)
            .zip(known)
            .enumerate()
        {
            if index >= skip
                && known.is_none()
                && let Some(actual) = defaulted(argument, scope)
            {
                constrain(
                    *parameter,
                    Candidate::argument(actual, argument),
                    scope,
                    &mut candidates,
                    &fixed,
                    defer_checks,
                )?;
            }
        }
    }

    let template_only = candidates
        .iter()
        .map(|(_, candidate)| candidate.is_some_and(|c| c.template_only))
        .collect();
    let types = candidates
        .into_iter()
        .map(|(name, candidate)| {
            candidate.map(|c| c.ty).ok_or_else(|| {
                location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "generic.inference",
                        "cannot infer type parameter {}; specify all type arguments explicitly",
                        name
                    ),
                )
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Inferred {
        types,
        template_only,
    })
}

// 仮引数の型構造だけを分解する。固定部分の変換可否は、型引数の決定後に
// 通常の引数検査で確認し、構造体の型引数には暗黙変換を適用しない。
fn constrain(
    parameter: Type,
    actual: Candidate,
    scope: &Scope,
    candidates: &mut [(&str, Option<Candidate>)],
    fixed: &[bool],
    defer_checks: bool,
) -> Result<(), Diagnostic> {
    let mut constraints = Constraints {
        location: actual.location,
        template_only: actual.template_only,
        scope,
        candidates,
        fixed,
        defer_checks,
        seen: Default::default(),
        functions: Vec::new(),
    };
    if let Type::Parameter(id) = parameter {
        return constraints.parameter(id, actual.ty);
    }
    constraints.apply(parameter, actual.ty)?;
    while let Some((parameter, actual)) = constraints.functions.pop() {
        let expected = scope.function_types.borrow()[parameter].clone();
        let actual = scope.function_types.borrow()[actual].clone();
        if expected.parameters.len() == actual.parameters.len() && expected.errors == actual.errors
        {
            for (&parameter, &actual) in expected
                .parameters
                .iter()
                .chain([&expected.result])
                .zip(actual.parameters.iter().chain([&actual.result]))
            {
                constraints.apply(parameter, actual)?;
            }
        }
    }
    Ok(())
}

// 構造体・ポインタは型構造を直接たどる。循環しうる関数型だけ訪問済みの組を記録する。
struct Constraints<'a, 'n> {
    location: Location,
    template_only: bool,
    scope: &'a Scope,
    candidates: &'a mut [(&'n str, Option<Candidate>)],
    fixed: &'a [bool],
    defer_checks: bool,
    seen: std::collections::BTreeSet<(usize, usize)>,
    functions: Vec<(usize, usize)>,
}
impl Constraints<'_, '_> {
    fn apply(&mut self, parameter: Type, actual: Type) -> Result<(), Diagnostic> {
        if let Type::Parameter(id) = parameter {
            return self.parameter(id, actual);
        }
        if let (Some(parameter), Some(actual)) = (parameter.pointee(), actual.pointee()) {
            return self.apply(parameter, actual);
        }
        match (parameter, actual) {
            (Type::Array(parameter), Type::Array(actual)) => {
                self.array(parameter, actual)?;
            }
            (
                Type::ArrayRef {
                    id: parameter,
                    mutable: p_mut,
                    ..
                },
                Type::ArrayRef {
                    id: actual,
                    mutable: a_mut,
                    ..
                },
            ) if !p_mut || a_mut => {
                self.array(parameter, actual)?;
            }
            (
                Type::StaticFunction(parameter) | Type::Function(parameter),
                Type::StaticFunction(actual) | Type::Function(actual),
            ) => {
                if !self.seen.insert((parameter, actual)) {
                    return Ok(());
                }
                self.functions.push((parameter, actual));
            }
            (Type::Knob(parameter), Type::Knob(actual)) => {
                return self.apply(parameter.ty(), actual.ty());
            }
            (Type::Struct(parameter), Type::Struct(actual)) => {
                let parameter = self.scope.structs.get(parameter);
                let actual = self.scope.structs.get(actual);
                if let (Some(parameter), Some(actual)) =
                    (&parameter.application, &actual.application)
                    && parameter.declaration == actual.declaration
                {
                    for (&parameter, &actual) in parameter.arguments.iter().zip(&actual.arguments) {
                        self.apply(parameter, actual)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// 配列の要素型と、添字の型の次元に書いた型引数を照合する。型引数の次元は実引数の添字の型から
    /// 決め、長さの次元（実行時の長さ）からは決めない（[generic.needs-index]）。
    fn array(&mut self, parameter: usize, actual: usize) -> Result<(), Diagnostic> {
        use crate::ast::arrays::ArrayIndexType;
        let (p, a) = {
            let arrays = self.scope.structs.arrays.borrow();
            (arrays.get(parameter).clone(), arrays.get(actual).clone())
        };
        if p.soa != a.soa || p.rank() != a.rank() {
            return Ok(());
        }
        let mut bound = Vec::new();
        for (p_dim, a_dim) in p.dims.iter().zip(&a.dims) {
            match (p_dim, a_dim) {
                (Some(ArrayIndexType::Parameter(id)), Some(index)) => bound.push((*id, index.ty())),
                (p_dim, a_dim) if p_dim == a_dim => {}
                _ => return Ok(()),
            }
        }
        for (id, ty) in bound {
            self.parameter(id, ty)?;
        }
        self.apply(p.element, a.element)
    }
    #[inline]
    fn parameter(&mut self, id: usize, actual: Type) -> Result<(), Diagnostic> {
        if actual.leaf() == Type::Void {
            return Err(self.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.type-arguments",
                    "type arguments must be complete value types"
                ),
            ));
        }
        if self.fixed.get(id) == Some(&true) {
            return Ok(());
        }
        let (name, candidate) = &mut self.candidates[id];
        if let Some(candidate) = candidate.as_mut() {
            candidate.template_only &= self.template_only;
        }
        if let Some(previous) = *candidate {
            if previous.ty != actual {
                let conflict = |a, b| {
                    let mut error = self.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.inference",
                            "conflicting types {} and {} for type parameter {}",
                            self.scope.type_name(a),
                            self.scope.type_name(b),
                            name
                        ),
                    );
                    error.related.push(previous.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.inference",
                            "this argument requires {}",
                            self.scope.type_name(a)
                        ),
                    ));
                    error
                };
                // 既存のint・floatの定義検査では、一部の具体型だけが矛盾することがある。
                // 通常の数値汎用検査と同じく、その組み合わせを使用時まで保留する。
                let domain =
                    super::super::generic::domain::judge(previous.ty, actual, |a, b| a == b);
                if !domain.possible() {
                    return Err(conflict(previous.ty, actual));
                }
                if self.defer_checks {
                    self.scope.defer_rule(|i| {
                        let a = super::super::generic::domain::at(previous.ty, i)?;
                        let b = super::super::generic::domain::at(actual, i)?;
                        (a != b).then(|| conflict(a, b))
                    });
                }
            }
        } else {
            *candidate = Some(Candidate {
                ty: actual,
                location: self.location,
                template_only: self.template_only,
            });
        }
        Ok(())
    }
}

/// 型ヒントのない式にも、既存の数値の既定型を適用する。nilには型を作らない。
fn defaulted(expr: &Expression, scope: &Scope) -> Option<Type> {
    if let Some(ty) = known_type(expr, scope) {
        return Some(ty);
    }
    match &expr.kind {
        ExpressionKind::Integer { .. } => Some(Type::Integer(IntegerType::I64)),
        ExpressionKind::Float(_) => Some(Type::Float(FloatType::F64)),
        ExpressionKind::Group(inner)
        | ExpressionKind::Negate(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::ArithmeticHandler { operand: inner, .. } => defaulted(inner, scope),
        ExpressionKind::New(inner) => defaulted(inner, scope).map(Type::pointer),
        ExpressionKind::Binary {
            left,
            right,
            operator,
        } => {
            let a = defaulted(left, scope)?;
            let b = defaulted(right, scope)?;
            if operator.is_shift() {
                Some(a)
            } else if a.is_float() || b.is_float() {
                Some(Type::Float(FloatType::F64))
            } else {
                expression::joined_type([Some(a), Some(b)].into_iter())
            }
        }
        ExpressionKind::Block { statements, value } => {
            defaulted(value, &expression::blocks::local_hints(statements, scope))
        }
        ExpressionKind::If {
            branches,
            otherwise,
        } => join_defaults(
            branches
                .iter()
                .map(|(_, value)| defaulted(value, scope))
                .chain([defaulted(otherwise, scope)]),
        ),
        ExpressionKind::Match { arms, .. } => {
            join_defaults(arms.iter().map(|arm| defaulted(&arm.body, scope)))
        }
        _ => None,
    }
}

// クロージャの引数と戻り値は宣言に明示されている。本体を検査し直さずに形を使い、
// キャプチャーと呼び出し中限定の制約は、決まった仮引数への通常の検査に任せる。
fn known_type(expr: &Expression, scope: &Scope) -> Option<Type> {
    if let ExpressionKind::Closure(closure) = &expr.kind {
        let function = &closure.function;
        let ty = scope.intern_function(crate::ast::FunctionType {
            parameters: function
                .parameters
                .iter()
                .map(|p| scope.resolve_type_at(p.ty, p.location).ok())
                .collect::<Option<_>>()?,
            result: scope
                .resolve_type_at(function.result, function.location)
                .ok()?,
            errors: function.errors.clone(),
        });
        let Type::StaticFunction(id) = ty else {
            unreachable!()
        };
        return Some(Type::Function(id));
    }
    if let ExpressionKind::Group(inner) = &expr.kind {
        return known_type(inner, scope);
    }
    expression::operand_type(expr, scope)
}

fn join_defaults(types: impl Iterator<Item = Option<Type>>) -> Option<Type> {
    let types: Vec<_> = types.flatten().collect();
    if types.iter().any(|ty| ty.is_float())
        && types.iter().all(|ty| ty.is_float() || ty.is_integer())
    {
        Some(Type::Float(FloatType::F64))
    } else {
        expression::joined_type(types.into_iter().map(Some))
    }
}
