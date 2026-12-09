//! `let [要素, ...] = 式` のバイナリ分解を検査する。
//!
//! 書式・ビット境界・定数の幅・長さ式をコンパイル時に確かめ、照合の手順をIRへ並べる。
//! 主な対象規則: `[binary.target]`、`[binary.format]`、`[binary.align]`、`[binary.const]`、
//! `[binary.length]`、`[binary.rest]`、`[binary.bind]`。

use super::{
    expression,
    ir::{
        BinaryRead, CheckedBinaryElement, CheckedBinaryMatch, CheckedExpression, CheckedStatement,
        Value,
    },
    statements::{self, Binding, StatementContext},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        BinaryElement, BinaryFormat, BinaryLet, BinaryOperator, BinaryTarget, CastKind, Expression,
        ExpressionKind, FailureHandler, FloatType, IntegerType, Location, TemplatePart, Type,
    },
};

/// 書式から決まる読み方と、束縛する型。
struct Format {
    read: BinaryRead,
    ty: Type,
    /// 読み進めるビット数。`bytes(n)` と残余は0で、位置はバイト単位で進む。
    bits: u32,
}

pub(super) fn statement(
    binary: &BinaryLet,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let value = expression::expression(&binary.value, None, context.bindings)?;
    if !byte_array(value.ty, context) {
        return Err(binary.value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "binary.target",
                "a binary pattern requires a non-nil one-dimensional .[u8] or #[u8]"
            ),
        ));
    }
    let source = *context.next_id;
    *context.next_id += 1;
    let view = super::embed::ty(false, context.bindings);
    let mut bit = 0u32;
    let mut names: Vec<String> = Vec::new();
    let mut integers: Vec<String> = Vec::new();
    let mut elements = Vec::with_capacity(binary.elements.len());
    let mut exact = true;
    for (index, element) in binary.elements.iter().enumerate() {
        match element {
            BinaryElement::Rest { name, location } => {
                if index + 1 != binary.elements.len() {
                    return Err(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "binary.rest",
                            "the rest of a binary pattern must be its last element"
                        ),
                    ));
                }
                aligned(bit, *location)?;
                exact = false;
                let bind = match name {
                    Some(name) => Some((bind(name, view, *location, &mut names, context)?, view)),
                    None => None,
                };
                elements.push(CheckedBinaryElement {
                    read: BinaryRead::Rest,
                    bind,
                });
            }
            BinaryElement::Field {
                target,
                format,
                location,
            } => {
                let element = match format {
                    Some(format) => {
                        let parsed = parse_format(format, bit, *location, &integers, context)?;
                        let Format { read, ty, bits } = parsed;
                        let element = match target {
                            BinaryTarget::Bind(name) => {
                                let id = bind(name, ty, *location, &mut names, context)?;
                                if ty.is_integer() {
                                    integers.push(name.clone());
                                }
                                CheckedBinaryElement {
                                    read,
                                    bind: Some((id, ty)),
                                }
                            }
                            BinaryTarget::Skip => CheckedBinaryElement { read, bind: None },
                            BinaryTarget::Value(expected) => CheckedBinaryElement {
                                read: expect_integer(read, expected, context)?,
                                bind: None,
                            },
                        };
                        bit = (bit + bits) % 8;
                        element
                    }
                    None => {
                        let BinaryTarget::Value(expected) = target else {
                            unreachable!("the parser requires a format for bindings")
                        };
                        aligned(bit, *location)?;
                        constant_bytes(expected, context)?
                    }
                };
                elements.push(element);
            }
        }
    }
    if bit != 0 {
        return Err(binary.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "binary.align",
                "a binary pattern must end on a byte boundary"
            ),
        ));
    }
    let after_value = context.bindings.array_bounds.facts.borrow().clone();
    let body = statements::block_with_bindings(
        &binary.body,
        context.bindings,
        context.next_id,
        context.loop_depth,
        names,
    )?;
    let mut exits = Vec::new();
    if !super::arrays::bounds::block_exits(&body) {
        exits.push(context.bindings.array_bounds.facts.borrow().clone());
    }
    *context.bindings.array_bounds.facts.borrow_mut() = after_value;
    let otherwise = statements::block(
        &binary.otherwise,
        context.bindings,
        context.next_id,
        context.loop_depth,
    )?;
    if !super::arrays::bounds::block_exits(&otherwise) {
        exits.push(context.bindings.array_bounds.facts.borrow().clone());
    }
    *context.bindings.array_bounds.facts.borrow_mut() =
        super::arrays::facts::Facts::join_all(&exits);
    let source_ty = value.ty;
    let mut block = vec![CheckedStatement::Binding {
        location: binary.location,
        mutable: false,
        id: source,
        ty: source_ty,
        initializer: Box::new(value),
    }];
    // 束縛先は照合の前に初期値で宣言し、照合が一致したときだけ値を書く。
    for element in &elements {
        let Some((id, ty)) = element.bind else {
            continue;
        };
        let initial = match ty {
            Type::Float(_) => Value::Float(0),
            Type::Integer(_) => Value::Integer {
                value: 0,
                minus: None,
            },
            _ => Value::BinaryView(Box::new(CheckedExpression {
                proof: 0,
                ty: source_ty,
                value: Value::Local(source),
            })),
        };
        block.push(CheckedStatement::Binding {
            location: binary.location,
            mutable: true,
            id,
            ty,
            initializer: Box::new(CheckedExpression {
                proof: 0,
                ty,
                value: initial,
            }),
        });
    }
    block.push(CheckedStatement::If {
        branches: vec![(
            CheckedExpression {
                proof: 0,
                ty: Type::Bool,
                value: Value::BinaryMatch(Box::new(CheckedBinaryMatch {
                    source,
                    view,
                    elements,
                    exact,
                })),
            },
            body,
        )],
        otherwise: Some(otherwise),
    });
    context.output.push(CheckedStatement::Block(block));
    Ok(())
}

/// 長さ次元を持つ1次元・非nilの `.[u8]`・`#[u8]` に限る。
fn byte_array(ty: Type, context: &StatementContext<'_>) -> bool {
    let Type::ArrayRef { id, nilable, .. } = ty else {
        return false;
    };
    let arrays = context.bindings.structs.arrays.borrow();
    let array = arrays.get(id);
    !nilable
        && !array.soa
        && array.element == Type::Integer(IntegerType::U8)
        && matches!(array.dims.as_slice(), [None])
}

fn aligned(bit: u32, location: Location) -> Result<(), Diagnostic> {
    if bit == 0 {
        return Ok(());
    }
    Err(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "binary.align",
            "this element of a binary pattern must start on a byte boundary"
        ),
    ))
}

fn bind(
    name: &str,
    ty: Type,
    location: Location,
    names: &mut Vec<String>,
    context: &mut StatementContext<'_>,
) -> Result<usize, Diagnostic> {
    let bindings = &mut *context.bindings;
    if bindings.contains_key(name)
        || bindings.functions.contains_key(name)
        || bindings.is_type_name(name)
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "decl.shadowing",
                "binary pattern binding '{name}' shadows an existing name"
            ),
        ));
    }
    let id = *context.next_id;
    *context.next_id += 1;
    bindings.insert_local(
        name.to_owned(),
        Binding::local(id, ty, false, false, location),
    );
    if ty.array_id().is_some() {
        super::arrays::bounds::register(id, ty, false, vec![None], bindings);
    } else {
        super::arrays::bounds::register_nonneg(id, ty, bindings);
    }
    names.push(name.to_owned());
    Ok(id)
}

fn integer_type(width: u32, signed: bool) -> Type {
    Type::Integer(match (width, signed) {
        (..=8, false) => IntegerType::U8,
        (..=16, false) => IntegerType::U16,
        (..=32, false) => IntegerType::U32,
        (_, false) => IntegerType::U64,
        (..=8, true) => IntegerType::I8,
        (..=16, true) => IntegerType::I16,
        (..=32, true) => IntegerType::I32,
        (_, true) => IntegerType::I64,
    })
}

fn format_error(location: Location, message: String) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("binary.format", "{message}"),
    )
}

fn parse_format(
    format: &BinaryFormat,
    bit: u32,
    element: Location,
    integers: &[String],
    context: &mut StatementContext<'_>,
) -> Result<Format, Diagnostic> {
    let name = format.name.as_str();
    if name == "bytes" {
        aligned(bit, element)?;
        let length = format.length.as_ref().expect("bytes has a length");
        return Ok(Format {
            read: BinaryRead::Slice(Box::new(length_expression(length, integers, context)?)),
            ty: super::embed::ty(false, context.bindings),
            bits: 0,
        });
    }
    let (order, stem) = if let Some(stem) = name.strip_suffix("be") {
        (Some(true), stem)
    } else if let Some(stem) = name.strip_suffix("le") {
        (Some(false), stem)
    } else {
        (None, name)
    };
    let kind = stem.as_bytes().first().copied();
    let width = stem.get(1..).and_then(|digits| {
        (!digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !digits.starts_with('0'))
        .then(|| digits.parse::<u32>().ok())
        .flatten()
    });
    let (Some(kind @ (b'u' | b'i' | b'f')), Some(width)) = (kind, width) else {
        return Err(format_error(
            format.location,
            format!("unknown binary format '{name}'"),
        ));
    };
    if kind == b'f' {
        let ty = match width {
            32 => FloatType::F32,
            64 => FloatType::F64,
            _ => {
                return Err(format_error(
                    format.location,
                    format!("unknown binary format '{name}'"),
                ));
            }
        };
        let Some(big) = order else {
            return Err(format_error(
                format.location,
                format!("a floating-point format needs a byte order: write {name}be or {name}le"),
            ));
        };
        aligned(bit, element)?;
        return Ok(Format {
            read: BinaryRead::Bytes {
                count: width / 8,
                big,
                signed: false,
                float: true,
                expected: None,
            },
            ty: Type::Float(ty),
            bits: width,
        });
    }
    let signed = kind == b'i';
    match order {
        Some(big) => {
            if !(16..=64).contains(&width) || width % 8 != 0 {
                return Err(format_error(
                    format.location,
                    format!(
                        "a byte-order format must be 16, 24, 32, 40, 48, 56 or 64 bits wide, not {width}"
                    ),
                ));
            }
            aligned(bit, element)?;
            Ok(Format {
                read: BinaryRead::Bytes {
                    count: width / 8,
                    big,
                    signed,
                    float: false,
                    expected: None,
                },
                ty: integer_type(width, signed),
                bits: width,
            })
        }
        None => {
            if !(1..=64).contains(&width) {
                return Err(format_error(
                    format.location,
                    format!("a bit field must be 1 to 64 bits wide, not {width}"),
                ));
            }
            if bit == 0 && width >= 16 && width % 8 == 0 {
                return Err(format_error(
                    format.location,
                    format!(
                        "a multi-byte field on a byte boundary needs a byte order: write {name}be or {name}le"
                    ),
                ));
            }
            Ok(Format {
                read: BinaryRead::Bits {
                    start: bit,
                    width,
                    signed,
                    expected: None,
                },
                ty: integer_type(width, signed),
                bits: width,
            })
        }
    }
}

fn const_error(location: Location, message: &str) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("binary.const", "{message}"),
    )
}

fn integer_constant(
    expected: &Expression,
    context: &StatementContext<'_>,
) -> Result<i128, Diagnostic> {
    let checked = expression::expression(expected, None, context.bindings)?;
    if !checked.ty.is_integer() {
        return Err(const_error(
            expected.start_location(),
            "a value in a binary pattern must be an integer constant or an ASCII string",
        ));
    }
    super::constants::constant_integer(&checked)?.ok_or_else(|| {
        const_error(
            expected.start_location(),
            "a value in a binary pattern must be a constant expression",
        )
    })
}

fn expect_integer(
    read: BinaryRead,
    expected: &Expression,
    context: &StatementContext<'_>,
) -> Result<BinaryRead, Diagnostic> {
    let value = integer_constant(expected, context)?;
    let (width, signed) = match &read {
        BinaryRead::Bits { width, signed, .. } => (*width, *signed),
        BinaryRead::Bytes {
            count,
            signed,
            float: false,
            ..
        } => (count * 8, *signed),
        _ => {
            return Err(const_error(
                expected.start_location(),
                "only integer formats can match a constant",
            ));
        }
    };
    let (lo, hi) = if signed {
        (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
    } else {
        (0, (1i128 << width) - 1)
    };
    if value < lo || value > hi {
        return Err(const_error(
            expected.start_location(),
            &format!("the constant {value} does not fit in {width} bits"),
        ));
    }
    Ok(match read {
        BinaryRead::Bits {
            start,
            width,
            signed,
            ..
        } => BinaryRead::Bits {
            start,
            width,
            signed,
            expected: Some(value),
        },
        BinaryRead::Bytes {
            count, big, signed, ..
        } => BinaryRead::Bytes {
            count,
            big,
            signed,
            float: false,
            expected: Some(value),
        },
        _ => unreachable!(),
    })
}

/// 書式のない値は、1バイトの整数定数か、補間のないASCII文字列である。
fn constant_bytes(
    expected: &Expression,
    context: &StatementContext<'_>,
) -> Result<CheckedBinaryElement, Diagnostic> {
    if let ExpressionKind::Template(parts) = &expected.kind {
        let mut bytes = Vec::new();
        for part in parts {
            let TemplatePart::Text(text) = part else {
                return Err(const_error(
                    expected.start_location(),
                    "a string in a binary pattern cannot have interpolations",
                ));
            };
            if !text.is_ascii() {
                return Err(const_error(
                    expected.start_location(),
                    "a string in a binary pattern must be ASCII",
                ));
            }
            bytes.extend_from_slice(text.as_bytes());
        }
        return Ok(CheckedBinaryElement {
            read: BinaryRead::Text(bytes),
            bind: None,
        });
    }
    let value = integer_constant(expected, context)?;
    if !(0..=255).contains(&value) {
        return Err(const_error(
            expected.start_location(),
            &format!("the byte {value} is not in 0 to 255; add a format such as u16be"),
        ));
    }
    Ok(CheckedBinaryElement {
        read: BinaryRead::Bits {
            start: 0,
            width: 8,
            signed: false,
            expected: Some(value),
        },
        bind: None,
    })
}

fn length_error(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "binary.length",
            "a bytes length may use only integer constants, earlier integer fields and + - * / % %%"
        ),
    )
}

/// 定数と前段の整数フィールドだけからなる算術式かを確かめる。前段のフィールドを使えばtrue。
fn length_shape(expr: &Expression, integers: &[String]) -> Result<bool, Diagnostic> {
    match &expr.kind {
        ExpressionKind::Integer { .. } => Ok(false),
        ExpressionKind::Name(name) => {
            if integers.contains(name) {
                Ok(true)
            } else if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                Ok(false)
            } else {
                Err(length_error(expr.location))
            }
        }
        ExpressionKind::Group(inner) | ExpressionKind::Negate(inner) => {
            length_shape(inner, integers)
        }
        ExpressionKind::Binary {
            operator:
                BinaryOperator::Add
                | BinaryOperator::Subtract
                | BinaryOperator::Multiply
                | BinaryOperator::Divide
                | BinaryOperator::Remainder
                | BinaryOperator::EuclideanRemainder,
            left,
            right,
        } => Ok(length_shape(left, integers)? | length_shape(right, integers)?),
        _ => Err(length_error(expr.location)),
    }
}

/// 長さを正確に求め、負数・ゼロ除算・`i64` の範囲外を -1 にする。-1 は照合で不一致になる。
fn length_expression(
    length: &Expression,
    integers: &[String],
    context: &StatementContext<'_>,
) -> Result<CheckedExpression, Diagnostic> {
    let dynamic = length_shape(length, integers)?;
    if !dynamic {
        // 定数だけの長さは、失敗処理なしで評価して、ゼロ除算などの誤りをコンパイル時に示す。
        expression::expression(
            length,
            Some(Type::Integer(IntegerType::I64)),
            context.bindings,
        )?;
    }
    let minus_one = Expression {
        kind: ExpressionKind::Integer {
            digits: "1".into(),
            negative: true,
        },
        location: length.location,
        height: 1,
    };
    let fallback = Some(FailureHandler::Value(Box::new(minus_one)));
    // 算術式の失敗処理はゼロ除算と格納時の範囲超過を扱う。名前だけの長さは変換の失敗処理で扱う。
    let kind = if matches!(
        length.kind,
        ExpressionKind::Binary { .. } | ExpressionKind::Negate(_)
    ) || matches!(&length.kind, ExpressionKind::Group(inner) if !matches!(inner.kind, ExpressionKind::Name(_) | ExpressionKind::Integer { .. }))
    {
        ExpressionKind::ArithmeticHandler {
            operand: Box::new(length.clone()),
            fallback,
        }
    } else {
        ExpressionKind::Cast {
            kind: CastKind::Checked,
            operand: Box::new(length.clone()),
            target: Type::Integer(IntegerType::I64),
            fallback,
        }
    };
    let cast = Expression {
        kind,
        location: length.location,
        height: length.height + 1,
    };
    expression::expression(
        &cast,
        Some(Type::Integer(IntegerType::I64)),
        context.bindings,
    )
}
