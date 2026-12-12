//! Cヘッダーとの型照合、C固有型の変換、文字列のバイト列取得を生成する。
use super::{ExpressionContext, expressions::expression};
use crate::{
    ast::{IntegerType, Location, Type},
    check::{CheckedExpression, ir::CheckedProgram},
};
use std::fmt::Write;

pub(super) fn declarations(c: &mut String, program: &CheckedProgram) {
    if program.externs.is_empty() && !program.structs.iter().any(|s| s.external.is_some()) {
        return;
    }
    c.push_str("#if !__has_builtin(__builtin_types_compatible_p)\n#error \"C interface type checking requires __builtin_types_compatible_p\"\n#endif\n");
    let mut headers = std::collections::BTreeSet::new();
    for header in program.externs.iter().map(|f| &f.header).chain(
        program
            .structs
            .iter()
            .filter_map(|s| s.external.as_ref().map(|s| &s.header)),
    ) {
        if headers.insert(header) {
            writeln!(c, "#include <{header}>").unwrap();
        }
    }
    for (id, declaration) in program.structs.iter().enumerate() {
        if let Some(external) = &declaration.external {
            struct_checks(c, id, declaration, external, program);
        }
    }
    for (index, f) in program.externs.iter().enumerate() {
        let id = program.external_base + index;
        let types = if f.parameters.is_empty() {
            "void".into()
        } else {
            f.parameters
                .iter()
                .map(|p| parameter_type(p, program))
                .collect::<Vec<_>>()
                .join(", ")
        };
        writeln!(
            c,
            "#ifdef {}\n#error \"[tool.ffi-header] function macros are not supported\"\n#endif",
            f.c_name
        )
        .unwrap();
        writeln!(c, "_Static_assert(__builtin_types_compatible_p(__typeof__(&{}), {} (*)({types})), \"[tool.ffi-header] incompatible C function: {}\");", f.c_name, f.result.c_name(), f.c_name).unwrap();
        let args = f
            .parameters
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{} a{i}", parameter_type(p, program)))
            .collect::<Vec<_>>()
            .join(", ");
        let names = (0..f.parameters.len())
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let args = if args.is_empty() { "void" } else { &args };
        let returned = if f.result == Type::Void {
            ""
        } else {
            "return "
        };
        // 未使用の宣言でもヘッダー照合は行うが、リンク対象は実際に呼ぶ関数だけ。
        writeln!(c, "static inline __attribute__((unused)) {} suz_fn_{id}({args}) {{ {returned}{}({names}); }}", f.result.c_name(), f.c_name).unwrap();
    }
}

/// C側のconstとSuz側のポインタ束縛を区別する。構造体はヘッダーのタグで照合する。
fn parameter_type(parameter: &crate::ast::ExternParameter, program: &CheckedProgram) -> String {
    if let Type::Interrupt(id, _) = parameter.ty {
        return interrupt_type(&program.function_types[id]);
    }
    let Some(target) = parameter.ty.pointee() else {
        return parameter.ty.c_name();
    };
    let target = if let Type::Struct(id) = target {
        format!(
            "struct {}",
            program.structs[id]
                .external
                .as_ref()
                .expect("checked C struct pointer")
                .c_name
        )
    } else {
        target.c_name()
    };
    let qualifier = if parameter.read_only { "const " } else { "" };
    format!("{qualifier}{target} *")
}

/// Cへ渡す関数ポインタの型。関数型の型宣言より前に出力するため、その場で綴る。
pub(super) fn interrupt_type(ty: &crate::ast::FunctionType) -> String {
    let parameters = if ty.parameters.is_empty() {
        "void".into()
    } else {
        ty.parameters
            .iter()
            .map(|ty| ty.c_name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!("__typeof__({} (*)({parameters}))", ty.result.c_name())
}

/// Cから呼ばれる入口。呼び出し元の浮動小数点環境を保存し、Suzの既定の環境で本体を
/// 実行してから戻す（[interrupt.pass]）。
pub(super) fn interrupt_wrappers(c: &mut String, program: &CheckedProgram) {
    if program.interrupts.is_empty() {
        return;
    }
    c.push_str("#include <fenv.h>\n");
    for &id in &program.interrupts {
        let function = program
            .functions
            .iter()
            .find(|function| function.id == id)
            .expect("checked interrupt fn");
        let parameters = function
            .parameters
            .iter()
            .enumerate()
            .map(|(i, ty)| format!("{} a{i}", ty.c_name()))
            .collect::<Vec<_>>();
        let names = (0..function.parameters.len())
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let parameters = if parameters.is_empty() {
            "void".into()
        } else {
            parameters.join(", ")
        };
        let result = function.result.c_name();
        let (store, returned) = if function.result == Type::Void {
            (String::new(), String::new())
        } else {
            (format!("{result} r = "), "\n    return r;".into())
        };
        // 本体は入口の関数へ展開させない。`FENV_ACCESS` は入口の関数全体にかかるため、展開すると
        // 本体の浮動小数点の演算も最適化されなくなる。本体は通常の関数と同じに最適化する。
        let call = if function.result == Type::Void {
            ""
        } else {
            "return "
        };
        writeln!(
            c,
            "static __attribute__((noinline, unused)) {result} suz_interrupt_body_{id}({parameters}) {{\n    {call}suz_fn_{id}({names});\n}}"
        )
        .unwrap();
        writeln!(
            c,
            "static __attribute__((unused)) {result} suz_interrupt_{id}({parameters}) {{\n    #pragma STDC FENV_ACCESS ON\n    fenv_t environment;\n    fegetenv(&environment);\n    fesetenv(FE_DFL_ENV);\n    {store}suz_interrupt_body_{id}({names});\n    fesetenv(&environment);{returned}\n}}"
        )
        .unwrap();
    }
}

/// 実体にはヘッダーの型を使い、Suzが宣言した通常のC配置との一致を検査する。
/// 同じサイズの別型へのキャストでは、Cの型に基づく別名規則を満たせない。
fn struct_checks(
    c: &mut String,
    id: usize,
    declaration: &crate::ast::StructDeclaration,
    external: &crate::ast::ExternStruct,
    program: &crate::check::ir::CheckedProgram,
) {
    let tag = &external.c_name;
    // 関数ポインタと、extern構造体を指すデータポインタのフィールドは、宣言より前に出力するので
    // 型名ではなくヘッダーの型の式で書く。
    let c_type = |ty: Type| match ty {
        Type::Interrupt(id, _) => interrupt_type(&program.function_types[id]),
        Type::CData(leaf) => match leaf.target {
            crate::ast::CDataTarget::Struct(target) => format!(
                "typeof({}struct {} *)",
                if leaf.readonly { "const " } else { "" },
                program.structs[target]
                    .external
                    .as_ref()
                    .expect("data pointers target extern structs")
                    .c_name
            ),
            _ => ty.c_name(),
        },
        ty => ty.c_name(),
    };
    writeln!(
        c,
        "#ifdef {tag}\n#error \"[tool.ffi-header] struct tag macros are not supported\"\n#endif"
    )
    .unwrap();
    writeln!(c, "struct suz_ffi_layout_{id} {{").unwrap();
    for (index, field) in declaration.fields.iter().enumerate() {
        writeln!(c, "    {} suz_field_{index};", c_type(field.ty)).unwrap();
    }
    c.push_str("};\n");
    for property in ["sizeof", "_Alignof"] {
        writeln!(c, "_Static_assert({property}(struct {tag}) == {property}(struct suz_ffi_layout_{id}), \"[tool.ffi-header] incompatible C struct layout: {tag}\");").unwrap();
    }
    for (index, field) in declaration.fields.iter().enumerate() {
        let name = &field.name;
        writeln!(c, "#ifdef {name}\n#error \"[tool.ffi-header] struct field macros are not supported\"\n#endif").unwrap();
        writeln!(c, "_Static_assert(offsetof(struct {tag}, {name}) == offsetof(struct suz_ffi_layout_{id}, suz_field_{index}), \"[tool.ffi-header] incompatible C field offset: {tag}.{name}\");").unwrap();
        writeln!(c, "_Static_assert(__builtin_types_compatible_p(__typeof__(((struct {tag} *)0)->{name}), {}), \"[tool.ffi-header] incompatible C field type: {tag}.{name}\");", c_type(field.ty)).unwrap();
        // types_compatible_pはトップレベルのconst/volatileを無視するため、アドレスの型も照合する。
        writeln!(c, "_Static_assert(__builtin_types_compatible_p(__typeof__(&((struct {tag} *)0)->{name}), {} *), \"[tool.ffi-header] incompatible C field qualifiers: {tag}.{name}\");", c_type(field.ty)).unwrap();
    }
}

fn bounds(ty: Type) -> (String, String) {
    match ty {
        Type::CInteger(t) => {
            let (lo, hi) = t.limits();
            (lo.into(), hi.into())
        }
        Type::Integer(t) => {
            let (lo, hi) = t.bounds();
            (
                format!("(-(_BitInt(128)){}ULL)", -lo),
                format!("((unsigned _BitInt(128)){hi}ULL)"),
            )
        }
        Type::Range(t) => {
            // 基底型ではなく宣言値域を使う。負の上限や正の下限も128ビットで比較する。
            let literal = |value: i128| {
                if value < 0 {
                    format!("(-(_BitInt(128)){}ULL)", value.unsigned_abs())
                } else {
                    format!("((_BitInt(128)){value}ULL)")
                }
            };
            let (lo, hi) = t.bounds();
            (literal(lo), literal(hi))
        }
        _ => unreachable!(),
    }
}

pub(super) fn exact_fits(ty: Type, value: &str) -> String {
    let (lo, hi) = bounds(ty);
    format!(
        "(!{value}.failed && ({value}.negative ? {value}.magnitude <= (unsigned _BitInt(128))(-(_BitInt(128))({lo})) : {value}.magnitude <= (unsigned _BitInt(128))({hi})))"
    )
}

pub(super) fn exact_converted(ty: Type, value: &str) -> String {
    format!(
        "({})({value}.negative ? -(_BitInt(128)){value}.magnitude : (_BitInt(128)){value}.magnitude)",
        ty.c_name()
    )
}

pub(super) fn cast_parts(
    operand: &CheckedExpression,
    target: Type,
    kind: crate::ast::CastKind,
    context: &mut ExpressionContext,
) -> (String, String, String) {
    let native_ty = super::exact::native_type(operand);
    let operand_ty = native_ty.unwrap_or(operand.ty);
    let id = context.temporaries.len();
    context.temporaries.push(operand_ty);
    let value = if let Some(ty) = native_ty {
        super::exact::emit_native(operand, ty, context)
    } else {
        expression(operand, context)
    };
    let name = format!("suz_cmp_{id}");
    let setup = format!("{name} = {value}");
    if operand_ty == Type::Exact {
        return (
            setup,
            exact_fits(target, &name),
            exact_converted(target, &name),
        );
    }
    let converted = format!("({}){name}", target.c_name());
    // 浮動小数点への変換と、len_tからsize_tへの変換（[len.type-widen]）は常に成功する。
    if matches!(target, Type::Float(_))
        || (operand_ty == Type::Integer(IntegerType::Len)
            && target == Type::CInteger(crate::ast::CIntegerType::Size))
    {
        return (setup, "1".into(), converted);
    }
    let (lo, hi) = bounds(target);
    if kind == crate::ast::CastKind::Saturating && matches!(operand_ty, Type::Float(_)) {
        context.uses_float_rem = true;
        let sat = format!(
            "((double){name} <= (double)({lo}) ? ({})({lo}) : ((double){name} >= (double)((unsigned _BitInt(128))({hi}) + 1) ? ({})({hi}) : ({}){name}))",
            target.c_name(),
            target.c_name(),
            target.c_name(),
        );
        return (setup, format!("!isnan({name})"), sat);
    }
    let condition = if matches!(operand_ty, Type::Float(_)) {
        // 0方向への丸めを考慮し、下限-1より大きい値まで受け付ける。
        // 64ビットの下限ではdoubleが下限-1を区別できないため、下限以上で検査する。
        // 上限+1は2のべき乗なのでdoubleでも正確に比較できる。
        format!(
            "(((double)((_BitInt(128))({lo}) - 1) == (double)({lo}) ? (double){name} >= (double)({lo}) : (double){name} > (double)((_BitInt(128))({lo}) - 1)) && (double){name} < (double)((unsigned _BitInt(128))({hi}) + 1))"
        )
    } else {
        format!(
            "((_BitInt(128)){name} >= (_BitInt(128))({lo}) && (_BitInt(128)){name} <= (_BitInt(128))({hi}))"
        )
    };
    (setup, condition, converted)
}

/// Cの符号付き狭小化の処理系依存動作を避け、下位ビットを符号へ写す。
pub(super) fn truncate(
    operand: &CheckedExpression,
    target: Type,
    context: &mut ExpressionContext,
) -> String {
    let id = context.temporaries.len();
    context.temporaries.push(Type::Integer(IntegerType::U64));
    let name = format!("suz_cmp_{id}");
    let value = if let Some((_, value)) = super::exact::native_value(operand, context) {
        format!("(uint64_t)({value})")
    } else if operand.ty == Type::Exact {
        format!("suz_exact_bits({})", expression(operand, context))
    } else {
        format!("(uint64_t)({})", expression(operand, context))
    };
    let (lo, hi) = bounds(target);
    let bits = format!("(sizeof({}) * CHAR_BIT)", target.c_name());
    let mask = format!("(UINT64_MAX >> (64 - {bits}))");
    let converted = format!(
        "((_BitInt(128))({lo}) < 0 && {name} > (uint64_t)({hi}) ? -(_BitInt(128))({mask} - {name}) - 1 : (_BitInt(128)){name})"
    );
    format!(
        "({name} = {value} & {mask}, ({}){converted})",
        target.c_name()
    )
}

pub(super) fn saturating_cast(
    operand: &CheckedExpression,
    target: Type,
    context: &mut ExpressionContext,
) -> String {
    let native_ty = super::exact::native_type(operand);
    let operand_ty = native_ty.unwrap_or(operand.ty);
    let id = context.temporaries.len();
    context.temporaries.push(operand_ty);
    let name = format!("suz_cmp_{id}");
    let value = if let Some(ty) = native_ty {
        super::exact::emit_native(operand, ty, context)
    } else {
        expression(operand, context)
    };
    let (lo, hi) = bounds(target);
    let c_to = target.c_name();
    let converted = if operand_ty == Type::Exact {
        format!(
            "({name}.negative ? ({name}.magnitude >= (unsigned _BitInt(128))(-(_BitInt(128))({lo})) ? ({c_to})({lo}) : ({c_to})(-(_BitInt(128)){name}.magnitude)) : ({name}.magnitude >= (unsigned _BitInt(128))({hi}) ? ({c_to})({hi}) : ({c_to}){name}.magnitude))"
        )
    } else if matches!(operand_ty, Type::Float(_)) {
        context.uses_float_rem = true;
        format!(
            "(isnan({name}) ? ({c_to})0 : ((double){name} <= (double)({lo}) ? ({c_to})({lo}) : ((double){name} >= (double)((unsigned _BitInt(128))({hi}) + 1) ? ({c_to})({hi}) : ({c_to}){name})))"
        )
    } else {
        format!(
            "((_BitInt(128)){name} < (_BitInt(128))({lo}) ? ({c_to})({lo}) : ((_BitInt(128)){name} > (_BitInt(128))({hi}) ? ({c_to})({hi}) : ({c_to}){name}))"
        )
    };
    format!("({name} = {value}, {converted})")
}

/// 宣言だけのC型も含めて検出し、FFIを使わないプログラムには制約を追加しない。
pub(super) fn checks(c: &mut String, program: &CheckedProgram, context: &ExpressionContext) {
    let uses_type = |predicate: fn(&Type) -> bool| {
        program
            .functions
            .iter()
            .any(|f| predicate(&f.result) || f.parameters.iter().any(predicate))
            || program
                .function_types
                .iter()
                .any(|f| predicate(&f.result) || f.parameters.iter().any(predicate))
            || program
                .structs
                .iter()
                .any(|s| s.fields.iter().any(|f| predicate(&f.ty)))
            || program
                .externs
                .iter()
                .any(|f| predicate(&f.result) || f.parameters.iter().any(|p| predicate(&p.ty)))
    };
    if context.uses_c_pointer || uses_type(|ty| matches!(ty, Type::CPointer)) {
        // 参照先のconstと、Suzの固定束縛に付けるconstを分離する。
        c.push_str("typedef const void *suz_ffi_bytes;\n");
    }
    let uses_c_integer = context.uses_c_integer || uses_type(|ty| matches!(ty, Type::CInteger(_)));
    if uses_c_integer || !program.externs.is_empty() {
        c.push_str("_Static_assert(sizeof(long) <= 8 && sizeof(size_t) <= 8, \"Suz FFI requires C integers of at most 64 bits\");\n");
    }
    if context.uses_c_byte_len {
        // 64ビットsize_tでは最適化なしでも呼び出しを残さず、狭い対象だけで切り詰めを防ぐ。
        c.push_str(r#"#if SIZE_MAX < UINT64_MAX
static inline size_t suz_ffi_byte_len(uint64_t length, const char *source, size_t line, size_t column) {
    if (length > SIZE_MAX) suz_panic(source, line, column, "byte length exceeds size_t [rt.ffi-byte-len]");
    return (size_t)length;
}
#else
#define suz_ffi_byte_len(length, source, line, column) ((size_t)(length))
#endif
"#);
    }
    for check in &context.c_literal_checks {
        c.push_str(check);
    }
}

/// 対象C環境が分かる段でリテラルを検査し、実行時の関数呼び出しや分岐を作らない。
pub(super) fn literal(
    value: crate::numeric::Int,
    ty: Type,
    location: Location,
    context: &mut ExpressionContext,
) -> String {
    let (lo, hi) = bounds(ty);
    let (condition, number) = if value.magnitude > u64::MAX as u128 {
        // どの対応C型にも収まらない。C自身の整数リテラルの桁数制限には依存しない。
        ("0".to_owned(), "0".to_owned())
    } else {
        let sign = if value.negative { "-" } else { "" };
        let number = format!("({sign}(_BitInt(128))UINT64_C({}))", value.magnitude);
        (
            format!("{number} >= (_BitInt(128))({lo}) && {number} <= (_BitInt(128))({hi})"),
            number,
        )
    };
    let message = super::expressions::c_string(&format!(
        "{}:{}:{}: integer literal is outside {} [ffi.literal-range]",
        context.file_name(location.line),
        context.file_line(location.line),
        location.column,
        ty.name()
    ));
    context
        .c_literal_checks
        .insert(format!("_Static_assert({condition}, {message});\n"));
    format!("({}){number}", ty.c_name())
}

/// symbolの実体またはtextのビューから、コピーせずに先頭アドレスを取り出す。
pub(super) fn bytes(operand: &CheckedExpression, context: &mut ExpressionContext) -> String {
    let value = expression(operand, context);
    if operand.ty.array_id().is_some() {
        return format!("((const void *)({value}).data)");
    }
    let bytes = if operand.ty == Type::Symbol {
        format!("({value})->bytes")
    } else {
        format!("({value}).bytes")
    };
    format!("((const void *){bytes})")
}

/// 全次元の長さの積に要素のサイズを掛ける。確保時に全体のバイト数を検査済みなので、
/// size_tの積は溢れない（[array.layout]）。
fn array_byte_len(
    operand: &CheckedExpression,
    id: usize,
    context: &mut ExpressionContext,
) -> String {
    let value = expression(operand, context);
    let array = context.arrays.get(id).clone();
    let lengths: String = (0..array.rank())
        .map(|axis| {
            format!(
                " * (size_t){}",
                super::arrays::dim_length_expr(&array, "suz_bytes_array", None, axis)
            )
        })
        .collect();
    format!(
        "({{ __typeof__({value}) suz_bytes_array = {value}; (void)suz_bytes_array; sizeof({}){lengths}; }})",
        array.element.c_name()
    )
}

/// 配列の実体をコピーせず、先頭要素のアドレスを仮引数のCの型で渡す。
pub(super) fn array_data(
    operand: &CheckedExpression,
    ty: Type,
    context: &mut ExpressionContext,
) -> String {
    let value = expression(operand, context);
    // 単一の実体の参照は、そのままCのデータポインタにする（[interrupt.pointer]）。
    if operand.ty.array_id().is_none() {
        return format!("(({})({value}))", ty.c_name());
    }
    format!("(({}){value}.data)", ty.c_name())
}

/// 文字数ではなくバイト数を読み、Cのsize_tへ切り詰めずに変換する。
pub(super) fn byte_len(
    operand: &CheckedExpression,
    location: Location,
    context: &mut ExpressionContext,
) -> String {
    if let Some(id) = operand.ty.array_id() {
        return array_byte_len(operand, id, context);
    }
    context.uses_c_byte_len = true;
    let value = expression(operand, context);
    let length = if operand.ty == Type::Symbol {
        format!("({value})->length")
    } else {
        format!("({value}).length")
    };
    format!(
        "suz_ffi_byte_len({length}, {}, {}, {})",
        super::expressions::c_string(context.file_name(location.line)),
        context.file_line(location.line),
        location.column
    )
}
