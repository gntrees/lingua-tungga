//! Which runtime domains a program needs. Emitters use this to emit only the
//! per-domain runtime modules that the generated package can reference.

use lt_hir::Ty;

use crate::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Domains {
    pub str_: bool,
    pub text: bool,
    pub bytes: bool,
    pub decimal: bool,
    pub fixed: bool,
    pub num: bool,
    pub list: bool,
    pub map: bool,
    pub dict: bool,
    pub set: bool,
    pub array: bool,
    pub option: bool,
    pub result: bool,
    pub ord: bool,
    pub json: bool,
    pub json_number: bool,
    pub expect: bool,
}

pub fn used_domains(program: &IrProgram) -> Domains {
    let mut d = Domains {
        str_: false,
        ..Domains::default()
    };
    for module in &program.modules {
        if module.is_stdlib {
            continue;
        }
        // The prelude defines Value with List/Dict payloads even when the
        // program never uses collections; it is emitted only when referenced.
        if module.is_prelude {
            continue;
        }
        if module.has_runtime_checks() {
            // Generated `check_<type>` constructors return `Option`.
            d.option = true;
        }
        for refine in &module.refines {
            visit_ty(&refine.base, &mut d);
        }
        for strukt in &module.structs {
            for field in &strukt.fields {
                visit_ty(&field.ty, &mut d);
            }
        }
        for enumeration in &module.enums {
            for variant in &enumeration.variants {
                for payload in &variant.payload {
                    visit_ty(payload, &mut d);
                }
            }
        }
        for function in &module.functions {
            for param in &function.params {
                visit_ty(&param.ty, &mut d);
            }
            visit_ty(&function.ret, &mut d);
            visit_block(&function.body, &mut d);
        }
        for binding in &module.bindings {
            visit_ty(&binding.ty, &mut d);
            visit_expr(&binding.value, &mut d);
        }
        for test in &module.tests {
            visit_block(&test.body, &mut d);
        }
    }
    d
}

fn visit_ty(ty: &Ty, d: &mut Domains) {
    match ty {
        Ty::Str => d.str_ = true,
        Ty::Text(_) => d.text = true,
        Ty::Bytes => d.bytes = true,
        Ty::Decimal | Ty::DecimalFixed { .. } => d.decimal = true,
        Ty::JsonNumber => d.json_number = true,
        Ty::Fixed(_) => d.fixed = true,
        Ty::List(inner) => {
            d.list = true;
            visit_ty(inner, d);
        }
        Ty::Map(key, value) => {
            d.map = true;
            visit_ty(key, d);
            visit_ty(value, d);
        }
        Ty::Dict(inner) => {
            d.dict = true;
            visit_ty(inner, d);
        }
        Ty::Set(inner) => {
            d.set = true;
            visit_ty(inner, d);
        }
        Ty::Array(inner, _) => {
            d.array = true;
            visit_ty(inner, d);
        }
        Ty::Option(inner) => {
            d.option = true;
            visit_ty(inner, d);
        }
        Ty::Result(ok, err) => {
            d.result = true;
            visit_ty(ok, d);
            visit_ty(err, d);
        }
        Ty::Named(_, args) => {
            for arg in args {
                visit_ty(arg, d);
            }
        }
        Ty::Generic(_) | Ty::Error | Ty::Var(_) | Ty::Int | Ty::Bool => {}
        Ty::Unit | Ty::Handle(_) => {}
        Ty::Fn(params, ret) | Ty::FnPtr(params, ret) => {
            for param in params {
                visit_ty(param, d);
            }
            visit_ty(ret, d);
        }
    }
}

fn visit_block(block: &IrBlock, d: &mut Domains) {
    visit_ty(&block.ty, d);
    for stmt in &block.stmts {
        visit_stmt(stmt, d);
    }
}

fn visit_stmt(stmt: &IrStmt, d: &mut Domains) {
    match stmt {
        IrStmt::Let { ty, value, .. } => {
            visit_ty(ty, d);
            visit_expr(value, d);
        }
        IrStmt::Assign { value, .. } => visit_expr(value, d),
        IrStmt::Return(Some(value)) | IrStmt::Expr(value) => visit_expr(value, d),
        IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
        IrStmt::For { ty, iter, body, .. } => {
            visit_ty(ty, d);
            visit_expr(iter, d);
            visit_block(body, d);
        }
        IrStmt::While { cond, body } => {
            visit_expr(cond, d);
            visit_block(body, d);
        }
    }
}

fn visit_expr(expr: &IrExpr, d: &mut Domains) {
    match expr {
        IrExpr::Decimal(_) | IrExpr::DecimalFixed { .. } => d.decimal = true,
        IrExpr::FixedInt { .. } => d.fixed = true,
        IrExpr::Int(_) | IrExpr::Bool(_) | IrExpr::Var(_) => {}
        IrExpr::Str { ty, .. } | IrExpr::Bytes { ty, .. } => visit_ty(ty, d),
        IrExpr::List { items, ty } => {
            visit_ty(ty, d);
            for item in items {
                visit_expr(item, d);
            }
        }
        IrExpr::DictLit { entries, ty } => {
            visit_ty(ty, d);
            for (key, value) in entries {
                visit_expr(key, d);
                visit_expr(value, d);
            }
        }
        IrExpr::OrdCmp {
            left, right, ty, ..
        } => {
            d.ord = true;
            visit_ty(ty, d);
            visit_expr(left, d);
            visit_expr(right, d);
        }
        IrExpr::CallValue { callee, args, ty } => {
            visit_ty(ty, d);
            visit_expr(callee, d);
            for arg in args {
                visit_expr(arg, d);
            }
        }
        IrExpr::MapFrom {
            entries,
            key_ty,
            value_ty,
            ty,
            ..
        } => {
            d.map = true;
            visit_ty(key_ty, d);
            visit_ty(value_ty, d);
            visit_ty(ty, d);
            visit_expr(entries, d);
        }
        IrExpr::Json { args, ty, .. } => {
            d.json = true;
            d.json_number = true;
            visit_ty(ty, d);
            for arg in args {
                visit_expr(arg, d);
            }
        }
        IrExpr::EmptyCollection { ty } => visit_ty(ty, d),
        IrExpr::BindingRef { ty, .. } | IrExpr::FnRef { ty, .. } => visit_ty(ty, d),
        IrExpr::Field { base, ty, .. }
        | IrExpr::Upcast {
            value: base, ty, ..
        } => {
            visit_ty(ty, d);
            visit_expr(base, d);
        }
        IrExpr::WrapFnPtr { value, ty } => {
            visit_ty(ty, d);
            visit_expr(value, d);
        }
        IrExpr::StructNew { args, ty, .. } => {
            visit_ty(ty, d);
            for (_, value) in args {
                visit_expr(value, d);
            }
        }
        IrExpr::NewVariant {
            target, args, ty, ..
        } => {
            match target {
                VariantRef::Option => d.option = true,
                VariantRef::Result => d.result = true,
                VariantRef::Enum { .. } => {}
            }
            visit_ty(ty, d);
            for arg in args {
                visit_expr(arg, d);
            }
        }
        IrExpr::FnCall {
            args,
            type_args,
            ty,
            ..
        } => {
            visit_ty(ty, d);
            for arg in type_args {
                visit_ty(arg, d);
            }
            for arg in args {
                visit_expr(arg, d);
            }
        }
        IrExpr::Builtin {
            kind,
            receiver,
            recv_ty,
            args,
            ty,
        } => {
            let text_receiver = matches!(recv_ty, Ty::Text(_));
            match kind {
                Builtin::StrLen
                | Builtin::StrTrim
                | Builtin::StrTrimIndent
                | Builtin::StrLower
                | Builtin::StrUpper
                | Builtin::StrSplit
                | Builtin::StrStartsWith
                | Builtin::StrEndsWith
                | Builtin::StrContains
                | Builtin::StrReplace
                | Builtin::StrSlice
                | Builtin::StrChars
                | Builtin::StrParseInt
                | Builtin::StrParseDecimal
                | Builtin::StrParseBool
                | Builtin::StrParseFixed(_)
                | Builtin::StrByteLen
                | Builtin::StrUtf16Len
                | Builtin::StrFind
                | Builtin::StrLines
                | Builtin::StrRepeat
                | Builtin::StrChar
                | Builtin::TextChars => {
                    if text_receiver {
                        d.text = true
                    } else {
                        d.str_ = true
                    }
                    if matches!(kind, Builtin::StrParseDecimal) {
                        d.decimal = true;
                    }
                    if matches!(kind, Builtin::StrParseFixed(_)) {
                        d.fixed = true;
                    }
                }
                Builtin::TextLen
                | Builtin::TextSlice
                | Builtin::TextGet
                | Builtin::TextIndex
                | Builtin::TextConvert { .. } => d.text = true,
                Builtin::TextToBytes { .. } => {
                    d.text = true;
                    d.bytes = true;
                }
                Builtin::BytesToText { .. } => {
                    d.text = true;
                    d.bytes = true;
                }
                Builtin::LegacyStrToUtf8 | Builtin::Utf8ToLegacyStr => {
                    d.text = true;
                    d.str_ = true;
                }
                Builtin::IntAdd
                | Builtin::IntSub
                | Builtin::IntMul
                | Builtin::IntDiv
                | Builtin::IntRem
                | Builtin::IntNeg => d.num = true,
                Builtin::FixedAdd(_)
                | Builtin::FixedSub(_)
                | Builtin::FixedMul(_)
                | Builtin::FixedDiv(_)
                | Builtin::FixedRem(_)
                | Builtin::FixedNeg(_)
                | Builtin::FixedAbs(_)
                | Builtin::FixedBitAnd(_)
                | Builtin::FixedBitOr(_)
                | Builtin::FixedBitXor(_)
                | Builtin::FixedBitNot(_)
                | Builtin::FixedShl(_)
                | Builtin::FixedShr(_)
                | Builtin::FixedTo { .. }
                | Builtin::FixedTryTo { .. }
                | Builtin::BytesGetEndian { .. }
                | Builtin::BytesPutEndian { .. } => d.fixed = true,
                Builtin::DecimalFromInt
                | Builtin::DecimalToInt
                | Builtin::DecimalScale
                | Builtin::DecimalAdd
                | Builtin::DecimalSub
                | Builtin::DecimalMul
                | Builtin::DecimalDiv
                | Builtin::DecimalRem
                | Builtin::DecimalNeg
                | Builtin::DecimalAbs
                | Builtin::DecimalRound
                | Builtin::DecimalAddRound
                | Builtin::DecimalSubRound
                | Builtin::DecimalMulRound
                | Builtin::DecimalDivRound
                | Builtin::DecimalFixedFromInt { .. }
                | Builtin::DecimalFixedFromJsonNumber { .. }
                | Builtin::DecimalFixedAdd { .. }
                | Builtin::DecimalFixedSub { .. }
                | Builtin::DecimalFixedMul { .. }
                | Builtin::DecimalFixedDiv { .. }
                | Builtin::DecimalFixedRem { .. }
                | Builtin::DecimalFixedNeg { .. }
                | Builtin::DecimalFixedAbs { .. }
                | Builtin::DecimalFixedRound { .. }
                | Builtin::DecimalFixedAddRound { .. }
                | Builtin::DecimalFixedSubRound { .. }
                | Builtin::DecimalFixedMulRound { .. }
                | Builtin::DecimalFixedDivRound { .. } => d.decimal = true,
                Builtin::JsonNumber => d.json_number = true,
                Builtin::BytesFromStr
                | Builtin::BytesToStr
                | Builtin::BytesLen
                | Builtin::BytesGet
                | Builtin::BytesSlice
                | Builtin::BytesConcat
                | Builtin::HexEncode
                | Builtin::HexDecode
                | Builtin::Base64Encode
                | Builtin::Base64Decode => {
                    d.bytes = true;
                    d.text = true;
                }
                Builtin::ListLen
                | Builtin::ListGet
                | Builtin::ListPush
                | Builtin::ListPushMut
                | Builtin::ListPop
                | Builtin::ListMap
                | Builtin::ListFilter
                | Builtin::ListFold
                | Builtin::ListAny
                | Builtin::ListAll
                | Builtin::ListSort
                | Builtin::ListSortBy
                | Builtin::ListEnumerate
                | Builtin::ListZip
                | Builtin::ListReverse
                | Builtin::ListConcat
                | Builtin::ListSlice
                | Builtin::ListTake
                | Builtin::ListDrop
                | Builtin::ListFlatMap
                | Builtin::ListUnique
                | Builtin::ListMin
                | Builtin::ListMax
                | Builtin::ListContains
                | Builtin::ListIndexOf
                | Builtin::ListJoin => d.list = true,
                Builtin::ArrayLen | Builtin::ArrayGet => d.array = true,
                Builtin::MapEntries
                | Builtin::MapLen
                | Builtin::MapGet
                | Builtin::MapInsert
                | Builtin::MapRemove
                | Builtin::MapInsertMut
                | Builtin::MapRemoveMut
                | Builtin::MapKeys
                | Builtin::MapValues
                | Builtin::MapContainsKey => d.map = true,
                Builtin::DictEntries
                | Builtin::DictLen
                | Builtin::DictGet
                | Builtin::DictInsert
                | Builtin::DictRemove
                | Builtin::DictInsertMut
                | Builtin::DictRemoveMut
                | Builtin::DictKeys
                | Builtin::DictValues
                | Builtin::DictContainsKey => d.dict = true,
                Builtin::SetLen
                | Builtin::SetInsert
                | Builtin::SetRemove
                | Builtin::SetContains
                | Builtin::SetUnion
                | Builtin::SetIntersect
                | Builtin::SetDifference
                | Builtin::SetIsSubset
                | Builtin::SetIsSuperset
                | Builtin::SetSymmetricDifference
                | Builtin::SetItems => d.set = true,
                Builtin::OptionIsSome
                | Builtin::OptionIsNone
                | Builtin::OptionUnwrapOr
                | Builtin::OptionMap
                | Builtin::OptionAndThen
                | Builtin::OptionFilter
                | Builtin::OptionOrElse => d.option = true,
                Builtin::OptionOkOr => {
                    d.option = true;
                    d.result = true;
                }
                Builtin::ResultIsOk
                | Builtin::ResultIsErr
                | Builtin::ResultUnwrapOr
                | Builtin::ResultMap
                | Builtin::ResultMapErr
                | Builtin::ResultAndThen
                | Builtin::ResultOrElse
                | Builtin::ResultUnwrapOrElse => d.result = true,
            }
            visit_ty(recv_ty, d);
            visit_ty(ty, d);
            visit_expr(receiver, d);
            for arg in args {
                visit_expr(arg, d);
            }
        }
        IrExpr::Expect { args, tys, .. } => {
            d.expect = true;
            for ty in tys {
                visit_ty(ty, d);
            }
            for arg in args {
                visit_expr(arg, d);
            }
        }
        IrExpr::Print { value } => visit_expr(value, d),
        IrExpr::ToStr { value, ty, out } => {
            visit_ty(ty, d);
            visit_ty(out, d);
            visit_expr(value, d);
        }
        IrExpr::Template { exprs, ty, .. } => {
            visit_ty(ty, d);
            for inner in exprs {
                visit_expr(inner, d);
            }
        }
        IrExpr::Try {
            value,
            source_ty,
            ty,
        } => {
            visit_ty(source_ty, d);
            visit_ty(ty, d);
            match source_ty {
                Ty::Option(_) => d.option = true,
                Ty::Result(_, _) => d.result = true,
                _ => {}
            }
            visit_expr(value, d);
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ty,
        } => {
            visit_ty(ty, d);
            visit_expr(cond, d);
            visit_block(then_block, d);
            match else_branch {
                Some(IrElse::Block(block)) => visit_block(block, d),
                Some(IrElse::If(inner)) => visit_expr(inner, d),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee,
            arms,
            ty,
        } => {
            visit_ty(ty, d);
            visit_expr(scrutinee, d);
            for arm in arms {
                visit_pattern(&arm.pattern, d);
                if let Some(guard) = &arm.guard {
                    visit_expr(guard, d);
                }
                visit_block(&arm.body, d);
            }
        }
        IrExpr::Bin { lhs, rhs, ty, .. } => {
            visit_ty(ty, d);
            visit_expr(lhs, d);
            visit_expr(rhs, d);
        }
        IrExpr::Un { value, ty, .. } => {
            visit_ty(ty, d);
            visit_expr(value, d);
        }
        IrExpr::Lambda { params, ret, body } => {
            for param in params {
                visit_ty(&param.ty, d);
            }
            visit_ty(ret, d);
            match body {
                IrLambdaBody::Expr(expr) => visit_expr(expr, d),
                IrLambdaBody::Block(block) => visit_block(block, d),
            }
        }
    }
}

fn visit_pattern(pattern: &IrPattern, d: &mut Domains) {
    match pattern {
        IrPattern::Wildcard => {}
        IrPattern::Binding { ty, .. } => visit_ty(ty, d),
        IrPattern::Struct { ty, fields } => {
            visit_ty(ty, d);
            for (_, field_ty, child) in fields {
                visit_ty(field_ty, d);
                visit_pattern(child, d);
            }
        }
        IrPattern::Variant { args, .. } => {
            for arg in args {
                visit_pattern(arg, d);
            }
        }
        IrPattern::Literal { ty, .. } => visit_ty(ty, d),
    }
}
