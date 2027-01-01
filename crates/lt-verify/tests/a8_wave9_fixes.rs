// Regression tests for the wave-9 A8 IR interpreter review findings.
use lt_verify::frontend::parse_program;
use lt_verify::int::{IntType, IntValue};
use lt_verify::runtime::{canonical, fixed, int, int128, new_ctx, none, some, Runtime, Val};
use std::collections::BTreeMap;

fn call(src: &str, name: &str, args: Vec<Val>) -> Val {
    let pkg = parse_program(src).expect("strict parse");
    assert!(pkg.ir_program.is_some(), "compiler IR must be attached");
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200000);
    rt.call_fn(name, args, &mut ctx).expect("runtime call")
}

fn fixedv(ty: IntType, value: IntValue) -> Val {
    fixed(ty, value)
}

fn pair(first: Val, second: Val) -> Val {
    let mut fields = BTreeMap::new();
    fields.insert("first".to_string(), first);
    fields.insert("second".to_string(), second);
    Val::Struct {
        ty: "Pair".to_string(),
        fields,
    }
}

const CONV_SRC: &str = r#"wave9_conv :: package {
  i8_to_u16 :: () -> U16 {
    i: I8 := -6
    i.to_U16()
  }
  i8_neg1_to_i16 :: () -> I16 {
    i: I8 := -1
    i.to_I16()
  }
  u8_to_i8 :: () -> I8 {
    a: U8 := 250
    a.to_I8()
  }
  i128_neg1_to_u128 :: () -> U128 {
    b: I128 := -1
    b.to_U128()
  }
  u128_max_to_i8 :: () -> I8 {
    u: U128 := 340282366920938463463374607431768211455
    u.to_I8()
  }
  u8_try_to_i8 :: () -> Option<I8> {
    a: U8 := 250
    a.try_to_I8()
  }
  u8_try_to_u16 :: () -> Option<U16> {
    a: U8 := 250
    a.try_to_U16()
  }
  i8_try_to_u8 :: () -> Option<U8> {
    i: I8 := -6
    i.try_to_U8()
  }
  i8_try_to_i16 :: () -> Option<I16> {
    i: I8 := -6
    i.try_to_I16()
  }
  i128_neg1_try_to_i16 :: () -> Option<I16> {
    b: I128 := -1
    b.try_to_I16()
  }
  i128_neg1_try_to_u16 :: () -> Option<U16> {
    b: I128 := -1
    b.try_to_U16()
  }
  u128_max_try_to_i128 :: () -> Option<I128> {
    u: U128 := 340282366920938463463374607431768211455
    u.try_to_I128()
  }
  u128_max_try_to_u128 :: () -> Option<U128> {
    u: U128 := 340282366920938463463374607431768211455
    u.try_to_U128()
  }
  max_i64_try_to_i32 :: () -> Option<I32> {
    x: I64 := 9223372036854775807
    x.try_to_I32()
  }
  max_i64_try_to_i64 :: () -> Option<I64> {
    x: I64 := 9223372036854775807
    x.try_to_I64()
  }

  expose { i128_neg1_to_u128, i128_neg1_try_to_i16, i128_neg1_try_to_u16, i8_neg1_to_i16, i8_to_u16, i8_try_to_i16, i8_try_to_u8, max_i64_try_to_i32, max_i64_try_to_i64, u128_max_to_i8, u128_max_try_to_i128, u128_max_try_to_u128, u8_to_i8, u8_try_to_i8, u8_try_to_u16 }
}"#;

#[test]
fn fixed_wrap_conversions_mask_and_sign_extend_to_target() {
    // S2: target-width wrapping, not source mask.
    assert_eq!(
        canonical(&call(CONV_SRC, "i8_to_u16", vec![])),
        canonical(&fixedv(IntType::U16, IntValue::Unsigned(65530)))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "i8_neg1_to_i16", vec![])),
        canonical(&fixedv(IntType::I16, IntValue::Signed(-1)))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "u8_to_i8", vec![])),
        canonical(&fixedv(IntType::I8, IntValue::Signed(-6)))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "i128_neg1_to_u128", vec![])),
        canonical(&fixedv(IntType::U128, IntValue::Unsigned(u128::MAX)))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "u128_max_to_i8", vec![])),
        canonical(&fixedv(IntType::I8, IntValue::Signed(-1)))
    );

    // S3: checked conversions branch on unsigned values instead of narrowing
    // through i128.
    assert_eq!(
        canonical(&call(CONV_SRC, "u8_try_to_i8", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "u8_try_to_u16", vec![])),
        canonical(&some(fixedv(IntType::U16, IntValue::Unsigned(250))))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "i8_try_to_u8", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "i8_try_to_i16", vec![])),
        canonical(&some(fixedv(IntType::I16, IntValue::Signed(-6))))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "i128_neg1_try_to_i16", vec![])),
        canonical(&some(fixedv(IntType::I16, IntValue::Signed(-1))))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "i128_neg1_try_to_u16", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "u128_max_try_to_i128", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "u128_max_try_to_u128", vec![])),
        canonical(&some(fixedv(IntType::U128, IntValue::Unsigned(u128::MAX))))
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "max_i64_try_to_i32", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(CONV_SRC, "max_i64_try_to_i64", vec![])),
        canonical(&some(fixedv(
            IntType::I64,
            IntValue::Signed(i64::MAX as i128)
        )))
    );
}

const CMP_SRC: &str = r#"wave9_cmp :: package {
  gt_max_u128 :: () -> Bool {
    x: U128 := 340282366920938463463374607431768211455
    x > 170141183460469231731687303715884105727
  }
  le_boundary :: () -> Bool {
    x: U128 := 170141183460469231731687303715884105727
    x <= 170141183460469231731687303715884105727
  }
  ordering_u128 :: () -> Bool {
    big: U128 := 340282366920938463463374607431768211455
    mid: U128 := 170141183460469231731687303715884105728
    big >= mid && mid < big
  }
  Big :: refine U128 where self > 170141183460469231731687303715884105727
  check_big_ok :: (n: U128) -> Option<Big> { check_big(n) }

  expose { Big, check_big_ok, gt_max_u128, le_boundary, ordering_u128 }
}"#;

#[test]
fn comparisons_and_refinements_handle_large_u128_values() {
    assert_eq!(
        canonical(&call(CMP_SRC, "gt_max_u128", vec![])),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(CMP_SRC, "le_boundary", vec![])),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(CMP_SRC, "ordering_u128", vec![])),
        canonical(&Val::Bool(true))
    );

    let max = fixedv(IntType::U128, IntValue::Unsigned(u128::MAX));
    let boundary = fixedv(IntType::U128, IntValue::Unsigned(i128::MAX as u128));
    let zero = fixedv(IntType::U128, IntValue::Unsigned(0));
    assert_eq!(
        canonical(&call(CMP_SRC, "check_big_ok", vec![max.clone()])),
        canonical(&some(max))
    );
    assert_eq!(
        canonical(&call(CMP_SRC, "check_big_ok", vec![boundary])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(CMP_SRC, "check_big_ok", vec![zero])),
        canonical(&none())
    );
}

const MIN_SRC: &str = r#"wave9_min :: package {
  I8Min :: refine I8 where self >= -128
  I8EqMin :: refine I8 where self == -128
  I64Min :: refine I64 where self >= -9223372036854775808
  check_i8_min_ok :: (n: I8) -> Option<I8Min> { check_i8_min(n) }
  check_i8_eq_ok :: (n: I8) -> Option<I8EqMin> { check_i8_eq_min(n) }
  check_i64_min_ok :: (n: I64) -> Option<I64Min> { check_i64_min(n) }

  expose { I64Min, I8EqMin, I8Min, check_i64_min_ok, check_i8_eq_ok, check_i8_min_ok }
}"#;

const MIN_I128_SRC: &str = r#"wave9_min128 :: package {
  I128Min :: refine I128 where self >= -170141183460469231731687303715884105728
  check_i128_min_ok :: (n: I128) -> Option<I128Min> { check_i128_min(n) }

  expose { I128Min, check_i128_min_ok }
}"#;

#[test]
fn negated_minimum_signed_literals_in_predicates() {
    assert_eq!(
        canonical(&call(MIN_SRC, "check_i8_min_ok", vec![int(-128)])),
        canonical(&some(fixedv(IntType::I8, IntValue::Signed(-128))))
    );
    assert_eq!(
        canonical(&call(MIN_SRC, "check_i8_min_ok", vec![int(127)])),
        canonical(&some(fixedv(IntType::I8, IntValue::Signed(127))))
    );
    assert_eq!(
        canonical(&call(MIN_SRC, "check_i8_eq_ok", vec![int(-128)])),
        canonical(&some(fixedv(IntType::I8, IntValue::Signed(-128))))
    );
    assert_eq!(
        canonical(&call(MIN_SRC, "check_i8_eq_ok", vec![int(-127)])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(
            MIN_SRC,
            "check_i64_min_ok",
            vec![int128(i64::MIN as i128)]
        )),
        canonical(&some(fixedv(
            IntType::I64,
            IntValue::Signed(i64::MIN as i128)
        )))
    );
    // The HIR predicate subset marks >64-bit negation unsupported; the lenient
    // engine path still lowers/executes the IR predicate, where the combined
    // negative literal must range-check as I128::MIN rather than overflowing.
    let pkg = lt_verify::frontend::parse_program_lenient(MIN_I128_SRC).expect("lenient parse");
    assert!(pkg.ir_program.is_some());
    let mut rt = Runtime::new(&pkg);
    let mut ctx = new_ctx(200000);
    let out = rt
        .call_fn("check_i128_min_ok", vec![int128(i128::MIN)], &mut ctx)
        .expect("runtime call");
    assert_eq!(
        canonical(&out),
        canonical(&some(fixedv(IntType::I128, IntValue::Signed(i128::MIN))))
    );
}

const ORDER_SRC: &str = r#"wave9_order :: package {
  list { List }, ord { Ordering } :: use "std"
  Grade :: enum {
    Low
    Mid
    High
  }
  PairOrder :: struct {
    z: I64
    a: I64
  }
  grade_high_low :: () -> Ordering { ord.cmp(Grade.High, Grade.Low) }
  grade_low_mid :: () -> Ordering { ord.cmp(Grade.Low, Grade.Mid) }
  grade_equal :: () -> Ordering { ord.cmp(Grade.Mid, Grade.Mid) }
  sorted_grades :: () -> List<Grade> { [Grade.High, Grade.Low, Grade.Mid].sort() }
  list_cmp :: () -> Ordering { ord.cmp([Grade.High], [Grade.Low]) }
  field_cmp :: () -> Ordering {
    ord.cmp(PairOrder(z: 1, a: 9), PairOrder(z: 2, a: 0))
  }
  field_cmp_second :: () -> Ordering {
    ord.cmp(PairOrder(z: 1, a: 9), PairOrder(z: 1, a: 10))
  }
  nested_field_cmp :: () -> Ordering {
    ord.cmp([PairOrder(z: 1, a: 9)], [PairOrder(z: 2, a: 0)])
  }

  expose { Grade, PairOrder, field_cmp, field_cmp_second, grade_equal, grade_high_low, grade_low_mid, list_cmp, nested_field_cmp, sorted_grades }
}"#;

#[test]
fn ord_cmp_uses_declaration_order_for_enums_structs_and_containers() {
    let pkg = parse_program(ORDER_SRC).expect("strict parse");
    assert!(pkg.ir_program.is_some());
    let order = |name: &str| Val::Variant {
        ty: "Ordering".to_string(),
        variant: name.to_string(),
        payload: vec![],
    };
    assert_eq!(
        canonical(&call(ORDER_SRC, "grade_high_low", vec![])),
        canonical(&order("Greater"))
    );
    assert_eq!(
        canonical(&call(ORDER_SRC, "grade_low_mid", vec![])),
        canonical(&order("Less"))
    );
    assert_eq!(
        canonical(&call(ORDER_SRC, "grade_equal", vec![])),
        canonical(&order("Equal"))
    );
    let tag = pkg.enum_tag("Grade").expect("Grade tag");
    let grade = |variant: &str| Val::Variant {
        ty: tag.clone(),
        variant: variant.to_string(),
        payload: vec![],
    };
    assert_eq!(
        canonical(&call(ORDER_SRC, "sorted_grades", vec![])),
        canonical(&Val::List(vec![grade("Low"), grade("Mid"), grade("High")]))
    );
    assert_eq!(
        canonical(&call(ORDER_SRC, "list_cmp", vec![])),
        canonical(&order("Greater"))
    );
    assert_eq!(
        canonical(&call(ORDER_SRC, "field_cmp", vec![])),
        canonical(&order("Less"))
    );
    assert_eq!(
        canonical(&call(ORDER_SRC, "field_cmp_second", vec![])),
        canonical(&order("Less"))
    );
    assert_eq!(
        canonical(&call(ORDER_SRC, "nested_field_cmp", vec![])),
        canonical(&order("Less"))
    );
}

const STDLIB_SRC: &str = r#"wave9_stdlib :: package {
  list { List }, utf8 :: use "std"
  trims :: () -> Utf8 { "  hi \n".trim() }
  trim_indented :: () -> Utf8 {
    s: Utf8 := "\n    a\n      b\n"
    s.trim_indent()
  }
  lowers :: () -> Utf8 { "AbC".lower() }
  uppers :: () -> Utf8 { "AbC".upper() }
  chars :: () -> List<Utf8> { "aé".chars() }
  sliced :: () -> Utf8 { "abcdef".slice(1, 4) }
  splits :: () -> List<Utf8> { "a,b,c".split(",") }
  split_empty :: () -> List<Utf8> { "ab".split("") }
  starts_ends :: () -> Bool { "hello".starts_with("he") && "hello".ends_with("lo") }
  contains_ok :: () -> Bool { "hello".contains("ell") }
  replaced :: () -> Utf8 { "a-b-a".replace("a", "x") }
  replaced_empty :: () -> Utf8 { "abc".replace("", "x") }
  parse_ok :: () -> Option<I64> { " -42 ".parse_int() }
  parse_plus :: () -> Option<I64> { "+17".parse_int() }
  parse_bad :: () -> Option<I64> { "12x".parse_int() }
  parse_over :: () -> Option<I64> { "9223372036854775808".parse_int() }
  convert_utf8 :: () -> Option<Utf8> { "abc".to_utf8() }
  convert_ascii_ok :: () -> Option<Ascii> { "abc".to_ascii() }
  convert_ascii_fail :: () -> Option<Ascii> { "é".to_ascii() }
  list_sort_by :: () -> List<Utf8> {
    ["bbb", "a", "cc"].sort_by((s) => s.len())
  }
  list_enumerate :: (xs: List<Utf8>) -> List<Pair<U64, Utf8>> { xs.enumerate() }
  list_zip :: (a: List<I64>, b: List<Utf8>) -> List<Pair<I64, Utf8>> { a.zip(b) }

  expose { chars, contains_ok, convert_ascii_fail, convert_ascii_ok, convert_utf8, list_enumerate, list_sort_by, list_zip, lowers, parse_bad, parse_ok, parse_over, parse_plus, replaced, replaced_empty, sliced, split_empty, splits, starts_ends, trim_indented, trims, uppers }
}"#;

#[test]
fn string_and_list_stdlib_methods_execute_in_ir_interpreter() {
    assert_eq!(
        canonical(&call(STDLIB_SRC, "trims", vec![])),
        canonical(&Val::Str("hi".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "trim_indented", vec![])),
        canonical(&Val::Str("a\n  b".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "lowers", vec![])),
        canonical(&Val::Str("abc".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "uppers", vec![])),
        canonical(&Val::Str("ABC".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "chars", vec![])),
        canonical(&Val::List(vec![
            Val::Str("a".to_string()),
            Val::Str("é".to_string())
        ]))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "sliced", vec![])),
        canonical(&Val::Str("bcd".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "splits", vec![])),
        canonical(&Val::List(vec![
            Val::Str("a".to_string()),
            Val::Str("b".to_string()),
            Val::Str("c".to_string())
        ]))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "split_empty", vec![])),
        canonical(&Val::List(vec![
            Val::Str("a".to_string()),
            Val::Str("b".to_string())
        ]))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "starts_ends", vec![])),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "contains_ok", vec![])),
        canonical(&Val::Bool(true))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "replaced", vec![])),
        canonical(&Val::Str("x-b-x".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "replaced_empty", vec![])),
        canonical(&Val::Str("abc".to_string()))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "parse_ok", vec![])),
        canonical(&some(fixedv(IntType::I64, IntValue::Signed(-42))))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "parse_plus", vec![])),
        canonical(&some(fixedv(IntType::I64, IntValue::Signed(17))))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "parse_bad", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "parse_over", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "convert_utf8", vec![])),
        canonical(&some(Val::Str("abc".to_string())))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "convert_ascii_ok", vec![])),
        canonical(&some(Val::Str("abc".to_string())))
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "convert_ascii_fail", vec![])),
        canonical(&none())
    );
    assert_eq!(
        canonical(&call(STDLIB_SRC, "list_sort_by", vec![])),
        canonical(&Val::List(vec![
            Val::Str("a".to_string()),
            Val::Str("cc".to_string()),
            Val::Str("bbb".to_string())
        ]))
    );
    let words = Val::List(vec![Val::Str("a".to_string()), Val::Str("b".to_string())]);
    assert_eq!(
        canonical(&call(STDLIB_SRC, "list_enumerate", vec![words])),
        canonical(&Val::List(vec![
            pair(
                fixedv(IntType::U64, IntValue::Unsigned(0)),
                Val::Str("a".to_string())
            ),
            pair(
                fixedv(IntType::U64, IntValue::Unsigned(1)),
                Val::Str("b".to_string())
            ),
        ]))
    );
    assert_eq!(
        canonical(&call(
            STDLIB_SRC,
            "list_zip",
            vec![
                Val::List(vec![int(1), int(2), int(3)]),
                Val::List(vec![Val::Str("x".to_string()), Val::Str("y".to_string()),]),
            ]
        )),
        canonical(&Val::List(vec![
            pair(int(1), Val::Str("x".to_string())),
            pair(int(2), Val::Str("y".to_string())),
        ]))
    );
}

const COLLECTION_ORDER_SRC: &str = r#"wave9_coll_order :: package {
  list { List }, map { Map, Entry }, set { Set } :: use "std"
  Grade :: enum {
    Low
    Mid
    High
  }
  PairOrder :: struct {
    z: I64
    a: I64
  }

  enum_map_keys :: () -> List<Grade> {
    m: Map<Grade, Utf8> := map.empty()
    m = m.insert(Grade.High, "high")
    m = m.insert(Grade.Low, "low")
    m = m.insert(Grade.Mid, "mid")
    m.keys()
  }
  enum_map_get_remove :: () -> Option<Utf8> {
    m: Map<Grade, Utf8> := map.empty()
    m = m.insert(Grade.High, "high")
    m = m.insert(Grade.Low, "low")
    m = m.insert(Grade.Mid, "mid")
    m = m.remove(Grade.Low)
    m.get(Grade.High)
  }
  enum_map_remove_keys :: () -> List<Grade> {
    m: Map<Grade, Utf8> := map.empty()
    m = m.insert(Grade.High, "high")
    m = m.insert(Grade.Low, "low")
    m = m.insert(Grade.Mid, "mid")
    m = m.remove(Grade.Low)
    m.keys()
  }
  enum_map_from_keys :: () -> List<Grade> {
    m: Map<Grade, Utf8> := map.from([
      Entry(key: Grade.High, value: "high"),
      Entry(key: Grade.Low, value: "low"),
      Entry(key: Grade.Mid, value: "mid")
    ])
    m.keys()
  }
  enum_set_items :: () -> List<Grade> {
    s: Set<Grade> := set.empty()
    s = s.insert(Grade.High)
    s = s.insert(Grade.Low)
    s = s.insert(Grade.Mid)
    out: List<Grade> := []
    for item in s {
      out = out.push(item)
    }
    out
  }
  enum_set_union_items :: () -> List<Grade> {
    left: Set<Grade> := set.empty().insert(Grade.High)
    right: Set<Grade> := set.empty().insert(Grade.Low)
    joined := left.union(right)
    out: List<Grade> := []
    for item in joined {
      out = out.push(item)
    }
    out
  }
  enum_set_remove_items :: () -> List<Grade> {
    s: Set<Grade> := set.empty().insert(Grade.High).insert(Grade.Low).insert(Grade.Mid)
    removed := s.remove(Grade.Low)
    out: List<Grade> := []
    for item in removed {
      out = out.push(item)
    }
    out
  }
  enum_sort :: () -> List<Grade> {
    [Grade.High, Grade.Low, Grade.Mid].sort()
  }

  struct_map_keys :: () -> List<PairOrder> {
    m: Map<PairOrder, Utf8> := map.empty()
    m = m.insert(PairOrder(z: 2, a: 0), "two")
    m = m.insert(PairOrder(z: 1, a: 9), "one")
    m.keys()
  }
  struct_map_get :: () -> Option<Utf8> {
    m: Map<PairOrder, Utf8> := map.empty()
    m = m.insert(PairOrder(z: 2, a: 0), "two")
    m = m.insert(PairOrder(z: 1, a: 9), "one")
    m.get(PairOrder(z: 1, a: 9))
  }
  struct_map_remove_keys :: () -> List<PairOrder> {
    m: Map<PairOrder, Utf8> := map.empty()
    m = m.insert(PairOrder(z: 2, a: 0), "two")
    m = m.insert(PairOrder(z: 1, a: 9), "one")
    m = m.remove(PairOrder(z: 1, a: 9))
    m.keys()
  }
  struct_map_from_keys :: () -> List<PairOrder> {
    m: Map<PairOrder, Utf8> := map.from([
      Entry(key: PairOrder(z: 2, a: 0), value: "two"),
      Entry(key: PairOrder(z: 1, a: 9), value: "one")
    ])
    m.keys()
  }
  struct_set_items :: () -> List<PairOrder> {
    s: Set<PairOrder> := set.empty()
    s = s.insert(PairOrder(z: 2, a: 0))
    s = s.insert(PairOrder(z: 1, a: 9))
    out: List<PairOrder> := []
    for item in s {
      out = out.push(item)
    }
    out
  }
  struct_sort :: () -> List<PairOrder> {
    [PairOrder(z: 2, a: 0), PairOrder(z: 1, a: 9)].sort()
  }

  expose { Grade, PairOrder, enum_map_from_keys, enum_map_get_remove, enum_map_keys, enum_map_remove_keys, enum_set_items, enum_set_remove_items, enum_set_union_items, enum_sort, struct_map_from_keys, struct_map_get, struct_map_keys, struct_map_remove_keys, struct_set_items, struct_sort }
}"#;

fn pair_order(pkg: &lt_verify::ast::Package, z: i64, a: i64) -> Val {
    let tag = pkg.struct_tag("PairOrder").expect("PairOrder tag");
    let mut fields = BTreeMap::new();
    fields.insert("z".to_string(), int(z));
    fields.insert("a".to_string(), int(a));
    Val::Struct { ty: tag, fields }
}

#[test]
fn runtime_map_and_set_ordering_uses_declaration_order() {
    let pkg = parse_program(COLLECTION_ORDER_SRC).expect("strict parse");
    assert!(pkg.ir_program.is_some(), "compiler IR must be attached");
    let grade_tag = pkg.enum_tag("Grade").expect("Grade tag");
    let grade = |variant: &str| Val::Variant {
        ty: grade_tag.clone(),
        variant: variant.to_string(),
        payload: vec![],
    };
    let lows_mids_highs = canonical(&Val::List(vec![grade("Low"), grade("Mid"), grade("High")]));
    let mid_high = canonical(&Val::List(vec![grade("Mid"), grade("High")]));
    let low_high = canonical(&Val::List(vec![grade("Low"), grade("High")]));

    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_map_keys", vec![])),
        lows_mids_highs
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_map_get_remove", vec![])),
        canonical(&some(Val::Str("high".to_string())))
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_map_remove_keys", vec![])),
        mid_high
    );
    // map.from sorts keys by declaration order, not variant name.
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_map_from_keys", vec![])),
        lows_mids_highs
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_set_items", vec![])),
        lows_mids_highs
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_set_union_items", vec![])),
        low_high
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_set_remove_items", vec![])),
        mid_high
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "enum_sort", vec![])),
        lows_mids_highs
    );

    let one = pair_order(&pkg, 1, 9);
    let two = pair_order(&pkg, 2, 0);
    let z_first = canonical(&Val::List(vec![one.clone(), two.clone()]));
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "struct_map_keys", vec![])),
        z_first
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "struct_map_get", vec![])),
        canonical(&some(Val::Str("one".to_string())))
    );
    assert_eq!(
        canonical(&call(
            COLLECTION_ORDER_SRC,
            "struct_map_remove_keys",
            vec![]
        )),
        canonical(&Val::List(vec![two.clone()]))
    );
    // map.from with struct keys compares declaration field z before a.
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "struct_map_from_keys", vec![])),
        z_first
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "struct_set_items", vec![])),
        z_first
    );
    assert_eq!(
        canonical(&call(COLLECTION_ORDER_SRC, "struct_sort", vec![])),
        z_first
    );
}
