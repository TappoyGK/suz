//! `match type`・`matchexpr type` の照合と、分岐ごとの型引数の置き換え。
//!
//! 対象の型が型引数を含まなければ、一致した分岐だけを選ぶ。型引数を含む汎用定義の検査では、
//! 各分岐の中で対象の型引数をパターンの型に置き換えて、すべての分岐を検査する。
//! 主な対象規則: `[match.type]`、`[match.type-pattern]`、`[match.type-exhaustive]`、
//! `[match.type-check]`、`[generic.needs-in]`。

use super::scope::{NamedTypes, Scope};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Location, Type, TypeArm,
        generics::{Need, RequiredOperation},
    },
};
use std::{collections::BTreeMap, rc::Rc};

/// 照合のための置き換えは失敗を捨てるので、位置を使わない。
const NOWHERE: Location = Location { line: 0, column: 0 };

/// 一つの分岐を検査するときの型の置き換えと、分岐で束縛した型引数の集合の制約。
pub(super) struct ArmScope {
    pub index: usize,
    substitution: Rc<Vec<Type>>,
    needs: Vec<Need>,
    /// 汎用定義の検査では、束縛済みの値と戻り値の型も分岐の置き換えに合わせる。
    retype: bool,
}

/// 検査する分岐。対象の型が決まっていれば一つ、型引数を含めば全分岐。
pub(super) struct Plan {
    pub arms: Vec<ArmScope>,
    pub selected: bool,
}

pub(super) fn plan<T>(
    subject: Type,
    arms: &[TypeArm<T>],
    location: Location,
    scope: &Scope,
) -> Result<Plan, Diagnostic> {
    let error = |location: Location, message: String| {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("match.type-exhaustive", "{message}"),
        )
    };
    if let Some(arm) = arms[..arms.len().saturating_sub(1)]
        .iter()
        .find(|arm| arm.pattern.is_none())
    {
        return Err(error(
            arm.location,
            "the _ arm of match type must be the last arm".into(),
        ));
    }
    let subject = scope.resolve_type_at(subject, location)?;
    let patterns = arms
        .iter()
        .map(|arm| {
            arm.pattern
                .map(|p| scope.resolve_type_at(p, arm.location))
                .transpose()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let variables = parameters(subject, scope);
    let current = |arm: &TypeArm<T>| -> Vec<Type> {
        (0..arm.first)
            .map(|i| {
                scope
                    .named
                    .substitution
                    .as_ref()
                    .and_then(|s| s.get(i).copied())
                    .unwrap_or(Type::Parameter(i))
            })
            .collect()
    };
    let binds =
        |arm: &TypeArm<T>, k: usize| (arm.first..arm.first + arm.bindings.len()).contains(&k);
    let fallback = arms.last().filter(|arm| arm.pattern.is_none());
    if variables.is_empty() {
        if scope.named.type_arguments.is_none() {
            overlaps(arms, &patterns, None, scope)?;
        }
        for (index, (arm, pattern)) in arms.iter().zip(&patterns).enumerate() {
            let map = match pattern {
                None => Some(BTreeMap::new()),
                Some(pattern) => unify(subject, *pattern, &|k| binds(arm, k), scope),
            };
            if let Some(map) = map {
                let substitution = extend(current(arm), arm, &map, scope, location)?;
                return Ok(Plan {
                    arms: vec![ArmScope {
                        index,
                        substitution: Rc::new(substitution),
                        needs: Vec::new(),
                        retype: false,
                    }],
                    selected: true,
                });
            }
        }
        return Err(error(
            location,
            format!(
                "no arm of this match type matches type {}",
                scope.type_name(subject)
            ),
        ));
    }
    let candidates = candidates(subject, &variables, scope, location)?;
    let mut plan = Vec::new();
    for (index, (arm, pattern)) in arms.iter().zip(&patterns).enumerate() {
        let Some(pattern) = pattern else {
            plan.push(ArmScope {
                index,
                substitution: Rc::new(current(arm)),
                needs: Vec::new(),
                retype: true,
            });
            continue;
        };
        let Some(map) = unify(
            subject,
            *pattern,
            &|k| variables.contains(&k) || binds(arm, k),
            scope,
        ) else {
            return Err(error(
                arm.location,
                format!("this arm never matches type {}", scope.type_name(subject)),
            ));
        };
        // 添字の型の次元で束縛した型引数は、添字の型である事実を持つ（[match.type-check]）。
        let mut needs: Vec<Need> = index_bindings(*pattern, arm, scope)
            .into_iter()
            .map(|k| Need {
                parameter: k,
                operation: RequiredOperation::Index,
                parameters: Vec::new(),
                result: Type::Void,
                errors: Vec::new(),
                location: arm.bindings[k - arm.first].location,
                definition: arm.bindings[k - arm.first].location,
            })
            .collect();
        if let Some(candidates) = &candidates {
            let matched: Vec<_> = candidates
                .iter()
                .filter_map(|c| unify(*c, *pattern, &|k| binds(arm, k), scope))
                .collect();
            if matched.is_empty() {
                return Err(error(
                    arm.location,
                    format!(
                        "this arm matches none of the types allowed for {}",
                        scope.type_name(subject)
                    ),
                ));
            }
            // 集合の制約から一致した配列の要素型は、その束縛の集合として引き継ぐ。
            for (offset, binding) in arm.bindings.iter().enumerate() {
                let k = arm.first + offset;
                let mut allowed = Vec::new();
                for map in &matched {
                    if let Some(ty) = map.get(&k)
                        && !allowed.contains(ty)
                    {
                        allowed.push(*ty);
                    }
                }
                needs.push(Need {
                    parameter: k,
                    operation: RequiredOperation::In,
                    parameters: allowed,
                    result: Type::Void,
                    errors: Vec::new(),
                    location: binding.location,
                    definition: binding.location,
                });
            }
            // 複数の束縛は、一致した型ごとの組を保ち、独立な直積へ広げない。
            if arm.bindings.len() > 1 {
                let columns: Vec<usize> = (arm.first..arm.first + arm.bindings.len()).collect();
                let mut rows: Vec<Type> = Vec::new();
                for map in &matched {
                    let row: Vec<Type> = columns
                        .iter()
                        .map(|k| map.get(k).copied().unwrap_or(Type::Parameter(*k)))
                        .collect();
                    if !rows.chunks(columns.len()).any(|r| r == row.as_slice()) {
                        rows.extend(row);
                    }
                }
                needs.push(Need {
                    parameter: arm.first,
                    operation: RequiredOperation::Joint(columns),
                    parameters: rows,
                    result: Type::Void,
                    errors: Vec::new(),
                    location: arm.location,
                    definition: arm.location,
                });
            }
        }
        let substitution = extend(current(arm), arm, &map, scope, location)?;
        plan.push(ArmScope {
            index,
            substitution: Rc::new(substitution),
            needs,
            retype: true,
        });
    }
    match &candidates {
        Some(candidates) => {
            overlaps(arms, &patterns, Some(candidates), scope)?;
            if fallback.is_none()
                && let Some(missing) = candidates.iter().find(|c| {
                    !arms.iter().zip(&patterns).any(|(arm, p)| {
                        p.is_some_and(|p| unify(**c, p, &|k| binds(arm, k), scope).is_some())
                    })
                })
            {
                return Err(error(
                    location,
                    format!(
                        "match type has no arm for type {} allowed by in(...)",
                        scope.type_name(*missing)
                    ),
                ));
            }
        }
        None => {
            overlaps(arms, &patterns, None, scope)?;
            if fallback.is_none() {
                return Err(error(
                    location,
                    format!(
                        "match type on {} requires a final _ arm unless in(...) limits its type parameters",
                        scope.type_name(subject)
                    ),
                ));
            }
        }
    }
    Ok(Plan {
        arms: plan,
        selected: false,
    })
}

/// 分岐の置き換えを有効にし、元の状態を返す。束縛済みの値の型も置き換える。
pub(super) fn enter<T>(
    arm: &ArmScope,
    source: &TypeArm<T>,
    scope: &mut Scope,
) -> Result<Saved, Diagnostic> {
    let saved = Saved {
        named: Rc::clone(&scope.named),
        locals: scope
            .locals
            .iter()
            .map(|(name, binding)| (name.clone(), binding.ty))
            .collect(),
        result: scope.result,
    };
    let mut type_parameters = scope.named.type_parameters.as_ref().clone();
    if type_parameters.len() == source.first {
        type_parameters.extend(source.bindings.iter().cloned());
    }
    let mut needs = scope.named.needs.to_vec();
    needs.extend(arm.needs.iter().cloned());
    scope.named = Rc::new(NamedTypes {
        type_arguments: scope.named.type_arguments.clone(),
        type_parameters: Rc::new(type_parameters),
        needs: Rc::new(needs.into()),
        instantiation_path: Rc::clone(&scope.named.instantiation_path),
        substitution: Some(Rc::clone(&arm.substitution)),
    });
    if arm.retype {
        let location = source.location;
        for binding in scope.locals.values_mut() {
            binding.ty = scope
                .structs
                .resolve(binding.ty, &arm.substitution, location)?;
        }
        scope.result = scope
            .structs
            .resolve(scope.result, &arm.substitution, location)?;
    }
    Ok(saved)
}

pub(super) struct Saved {
    named: Rc<NamedTypes>,
    locals: Vec<(String, Type)>,
    result: Type,
}

pub(super) fn leave(saved: Saved, scope: &mut Scope) {
    scope.named = saved.named;
    for (name, ty) in saved.locals {
        if let Some(binding) = scope.locals.get_mut(&name) {
            binding.ty = ty;
        }
    }
    scope.result = saved.result;
}

/// 外側の置き換えに分岐の照合結果を重ね、分岐が束縛した型引数を末尾に足す。
fn extend<T>(
    current: Vec<Type>,
    arm: &TypeArm<T>,
    map: &BTreeMap<usize, Type>,
    scope: &Scope,
    location: Location,
) -> Result<Vec<Type>, Diagnostic> {
    let table = table(map, arm.first + arm.bindings.len());
    let mut result = current
        .into_iter()
        .map(|ty| scope.structs.resolve(ty, &table, location))
        .collect::<Result<Vec<_>, _>>()?;
    result.extend((arm.first..arm.first + arm.bindings.len()).map(|k| table[k]));
    Ok(result)
}

fn table(map: &BTreeMap<usize, Type>, length: usize) -> Vec<Type> {
    let length = map.keys().next_back().map_or(length, |k| length.max(k + 1));
    (0..length)
        .map(|i| map.get(&i).copied().unwrap_or(Type::Parameter(i)))
        .collect()
}

/// 型に現れる型引数の番号。
fn parameters(ty: Type, scope: &Scope) -> Vec<usize> {
    let mut found = Vec::new();
    collect(ty, scope, &mut found);
    found
}

fn collect(ty: Type, scope: &Scope, found: &mut Vec<usize>) {
    match ty {
        Type::Parameter(k) => {
            if !found.contains(&k) {
                found.push(k);
            }
        }
        Type::ArrayRef { id, .. } | Type::Array(id) => {
            let array = scope.structs.arrays.borrow().get(id).clone();
            for dim in array.dims.iter().flatten() {
                if let crate::ast::arrays::ArrayIndexType::Parameter(k) = *dim
                    && !found.contains(&k)
                {
                    found.push(k);
                }
            }
            collect(array.element, scope, found);
        }
        Type::Struct(id) => {
            if let Some(application) = scope.structs.get(id).application.clone() {
                for argument in application.arguments {
                    collect(argument, scope, found);
                }
            }
        }
        Type::Pointer { .. } => {
            if let Some(pointee) = ty.pointee() {
                collect(pointee, scope, found);
            }
        }
        _ => {}
    }
}

/// 対象の型引数がすべて `in(...)` を持てば、対象が取りうる具体型を列挙する。
fn candidates(
    subject: Type,
    variables: &[usize],
    scope: &Scope,
    location: Location,
) -> Result<Option<Vec<Type>>, Diagnostic> {
    let mut sets = Vec::new();
    for &variable in variables {
        let Some(need) = scope
            .named
            .needs
            .iter()
            .find(|n| n.parameter == variable && n.operation == RequiredOperation::In)
        else {
            return Ok(None);
        };
        sets.push(super::type_parameters::allowed_types(need, scope)?);
    }
    let mut result = Vec::new();
    let mut choice = vec![0; variables.len()];
    loop {
        let mut map = BTreeMap::new();
        for (i, &variable) in variables.iter().enumerate() {
            map.insert(variable, sets[i][choice[i]]);
        }
        let size = variables.iter().max().map_or(0, |m| m + 1);
        if joint(&map, scope) {
            let ty = scope
                .structs
                .resolve(subject, &table(&map, size), location)?;
            if !result.contains(&ty) {
                result.push(ty);
            }
        }
        let mut position = 0;
        loop {
            if position == variables.len() {
                return Ok(Some(result));
            }
            choice[position] += 1;
            if choice[position] < sets[position].len() {
                break;
            }
            choice[position] = 0;
            position += 1;
        }
    }
}

/// 外側の腕で束縛した型引数の組の制約に、選んだ型と分岐の置き換えが合うか。
/// 列のうち、選んだ型も置き換えもない型引数は任意の型とする。
fn joint(map: &BTreeMap<usize, Type>, scope: &Scope) -> bool {
    scope.named.needs.iter().all(|need| {
        let RequiredOperation::Joint(columns) = &need.operation else {
            return true;
        };
        let current = |k: usize| {
            map.get(&k).copied().or_else(|| {
                scope
                    .named
                    .substitution
                    .as_ref()
                    .and_then(|s| s.get(k).copied())
                    .filter(|ty| *ty != Type::Parameter(k))
            })
        };
        need.parameters.chunks(columns.len()).any(|row| {
            columns
                .iter()
                .zip(row)
                .all(|(k, ty)| current(*k).is_none_or(|actual| actual == *ty))
        })
    })
}

/// パターンの配列の添字の型の次元で、その腕が新しく束縛した型引数。
fn index_bindings<T>(pattern: Type, arm: &TypeArm<T>, scope: &Scope) -> Vec<usize> {
    let mut found = Vec::new();
    let mut pending = vec![pattern];
    while let Some(ty) = pending.pop() {
        match ty {
            Type::ArrayRef { id, .. } | Type::Array(id) => {
                let array = scope.structs.arrays.borrow().get(id).clone();
                for dim in array.dims.iter().flatten() {
                    if let crate::ast::arrays::ArrayIndexType::Parameter(k) = *dim
                        && bound_by(arm, k)
                        && !found.contains(&k)
                    {
                        found.push(k);
                    }
                }
                pending.push(array.element);
            }
            Type::Pointer { .. } => pending.extend(ty.pointee()),
            _ => {}
        }
    }
    found
}

/// 同じ型に一致しうる2つの分岐を拒否する。集合の制約があれば、列挙した型で判定する。
/// どちらの場合も、最も前で重なる腕と、それより前で最初に重なる腕を示す。
fn overlaps<T>(
    arms: &[TypeArm<T>],
    patterns: &[Option<Type>],
    candidates: Option<&Vec<Type>>,
    scope: &Scope,
) -> Result<(), Diagnostic> {
    let pair = match candidates {
        // 一覧の型ごとに一致する腕を1回だけ求め、腕の数と型の数の積に比例させる。
        Some(candidates) => {
            let matching: Vec<Vec<usize>> = candidates
                .iter()
                .map(|candidate| {
                    patterns
                        .iter()
                        .enumerate()
                        .filter(|(index, pattern)| {
                            pattern.is_some_and(|pattern| {
                                unify(*candidate, pattern, &|k| bound_by(&arms[*index], k), scope)
                                    .is_some()
                            })
                        })
                        .map(|(index, _)| index)
                        .collect()
                })
                .collect();
            matching
                .iter()
                .filter_map(|arms| arms.get(1).copied())
                .min()
                .map(|later| {
                    let earlier = matching
                        .iter()
                        .filter(|arms| arms[1..].contains(&later))
                        .map(|arms| arms[0])
                        .min()
                        .expect("an overlapping candidate");
                    (later, earlier)
                })
        }
        None => patterns.iter().enumerate().find_map(|(later, pattern)| {
            let pattern = (*pattern)?;
            patterns[..later]
                .iter()
                .position(|other| other.is_some_and(|other| overlapping(other, pattern, scope)))
                .map(|earlier| (later, earlier))
        }),
    };
    let Some((later, earlier)) = pair else {
        return Ok(());
    };
    let mut diagnostic = arms[later].location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "match.type-exhaustive",
            "this arm can match the same type as an earlier arm"
        ),
    );
    diagnostic.related.push(arms[earlier].location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("match.type-exhaustive", "earlier arm"),
    ));
    Err(diagnostic)
}

fn bound_by<T>(arm: &TypeArm<T>, k: usize) -> bool {
    (arm.first..arm.first + arm.bindings.len()).contains(&k)
}

/// 型引数を任意の型として、2つのパターンが同じ型に一致しうるか。`in(...)` を持つ型引数は、
/// 一覧の型に限る。
fn overlapping(a: Type, b: Type, scope: &Scope) -> bool {
    let Some(map) = unify(a, b, &|_| true, scope) else {
        return false;
    };
    map.iter().all(|(&k, &ty)| {
        let Some(need) = scope
            .named
            .needs
            .iter()
            .find(|n| n.parameter == k && n.operation == RequiredOperation::In)
        else {
            return true;
        };
        let Ok(allowed) = super::type_parameters::allowed_types(need, scope) else {
            return true;
        };
        let ty = resolved(ty, &map, scope);
        !parameters(ty, scope).is_empty() || allowed.contains(&ty)
    })
}

fn resolved(ty: Type, map: &BTreeMap<usize, Type>, scope: &Scope) -> Type {
    let mut ty = ty;
    for _ in 0..=map.len() {
        let size = map.keys().next_back().map_or(0, |k| k + 1);
        let Ok(next) = scope.structs.resolve(ty, &table(map, size), NOWHERE) else {
            return ty;
        };
        if next == ty {
            break;
        }
        ty = next;
    }
    ty
}

/// 型の同一性で照合する。`variable` の型引数だけを置き換えの対象にし、それ以外の型引数は
/// その型引数自身とだけ一致させる。暗黙の変換では一致させない。
fn unify(
    a: Type,
    b: Type,
    variable: &dyn Fn(usize) -> bool,
    scope: &Scope,
) -> Option<BTreeMap<usize, Type>> {
    let mut map = BTreeMap::new();
    if !unify_into(a, b, variable, scope, &mut map) {
        return None;
    }
    let keys: Vec<_> = map.keys().copied().collect();
    for k in keys {
        let ty = resolved(map[&k], &map, scope);
        map.insert(k, ty);
    }
    Some(map)
}

fn unify_into(
    a: Type,
    b: Type,
    variable: &dyn Fn(usize) -> bool,
    scope: &Scope,
    map: &mut BTreeMap<usize, Type>,
) -> bool {
    let a = follow(a, map);
    let b = follow(b, map);
    if a == b {
        return true;
    }
    match (a, b) {
        (Type::Parameter(k), other) | (other, Type::Parameter(k)) if variable(k) => {
            if parameters(resolved(other, map, scope), scope).contains(&k) {
                return false;
            }
            map.insert(k, other);
            true
        }
        (
            Type::ArrayRef {
                id: left,
                mutable: left_mutable,
                nilable: left_nilable,
            },
            Type::ArrayRef {
                id: right,
                mutable: right_mutable,
                nilable: right_nilable,
            },
        ) => {
            if left_mutable != right_mutable || left_nilable != right_nilable {
                return false;
            }
            let (left, right) = {
                let arrays = scope.structs.arrays.borrow();
                (arrays.get(left).clone(), arrays.get(right).clone())
            };
            left.soa == right.soa
                && left.dims.len() == right.dims.len()
                && left
                    .dims
                    .iter()
                    .zip(&right.dims)
                    .all(|(l, r)| match (l, r) {
                        // 長さの次元は長さの次元とだけ一致し、型引数の次元には吸収しない。
                        (None, None) => true,
                        (Some(l), Some(r)) => unify_into(l.ty(), r.ty(), variable, scope, map),
                        _ => false,
                    })
                && unify_into(left.element, right.element, variable, scope, map)
        }
        (Type::Struct(left), Type::Struct(right)) => {
            let (Some(left), Some(right)) = (
                scope.structs.get(left).application.clone(),
                scope.structs.get(right).application.clone(),
            ) else {
                return false;
            };
            left.declaration == right.declaration
                && left
                    .arguments
                    .iter()
                    .zip(&right.arguments)
                    .all(|(l, r)| unify_into(*l, *r, variable, scope, map))
        }
        _ => false,
    }
}

fn follow(ty: Type, map: &BTreeMap<usize, Type>) -> Type {
    let mut ty = ty;
    while let Type::Parameter(k) = ty
        && let Some(next) = map.get(&k)
    {
        if *next == ty {
            break;
        }
        ty = *next;
    }
    ty
}
