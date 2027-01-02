use super::*;

struct RsSyntax;

impl Syntax for RsSyntax {
    fn quote(&self, s: &str) -> String {
        let mut out = String::from("\"");
        for ch in s.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
    fn bool_lit(&self, b: bool) -> String {
        if b {
            "true".to_string()
        } else {
            "false".to_string()
        }
    }
    fn and_expr(&self, l: &str, r: &str) -> String {
        format!("if {} {{ {} }} else {{ ltvBool(false) }}", l, r)
    }
    fn or_expr(&self, l: &str, r: &str) -> String {
        format!("if {} {{ ltvBool(true) }} else {{ {} }}", l, r)
    }
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String {
        format!("if {} {{ {} }} else {{ {} }}", c, t, f)
    }
    fn var_ref(&self, v: &str) -> String {
        format!("{}.clone()", v)
    }
    fn list_lit(&self, items: &[String]) -> String {
        format!("ltvList(vec![{}])", items.join(", "))
    }
    fn variant_lit(&self, name: &str, tag: &str, payload: &[String]) -> String {
        format!(
            "ltvVariant({}, {}, vec![{}])",
            self.quote(name),
            self.quote(tag),
            payload.join(", ")
        )
    }
    fn struct_lit(&self, name: &str, fields: &[(String, String)]) -> String {
        let fields = fields
            .iter()
            .map(|(fname, val)| format!("({}, {})", double_quote(fname), val))
            .collect::<Vec<_>>()
            .join(", ");
        format!("ltvStruct({}, vec![{}])", self.quote(name), fields)
    }
    fn let_expr(&self, name: &str, value: &str, body: &str) -> String {
        format!("{{ let {name}: LVal = {value}; {body} }}")
    }
    fn clause_eval(&self, code: &str) -> String {
        format!("ltvClause(|| {{ {code} }})")
    }
    fn lambda_expr(&self, id: usize, body: &str, captures: &[String]) -> String {
        format!(
            "{{ fn __ltv_lam_{id}(args: &[LVal], env: &[LVal]) -> LVal {{ {body} }} ltvClosure(__ltv_lam_{id}, vec![{}]) }}",
            captures.join(", ")
        )
    }
    fn lambda_arg_ref(&self, index: usize) -> String {
        format!("ltvArg(args, {index})")
    }
    fn lambda_env_ref(&self, index: usize) -> String {
        format!("ltvEnv(env, {index})")
    }
    fn capture_ref(&self, value: &str) -> String {
        format!("{}.clone()", value)
    }
}

const LIB: &str = r#"
#[derive(Clone, Debug, PartialEq, Eq)]
struct LtvInt {
    neg: bool,
    mag: u128,
}
impl LtvInt {
    fn new(neg: bool, mag: u128) -> Self {
        LtvInt { neg: neg && mag != 0, mag }
    }
    fn from_i128(n: i128) -> Self {
        LtvInt::new(n < 0, n.unsigned_abs())
    }
    fn from_u128(n: u128) -> Self {
        LtvInt::new(false, n)
    }
    fn parse(s: &str) -> Self {
        let mut text = s.trim();
        let mut neg = false;
        if let Some(rest) = text.strip_prefix('-') {
            neg = true;
            text = rest;
        } else if let Some(rest) = text.strip_prefix('+') {
            text = rest;
        }
        let mag = text.parse::<u128>().unwrap_or_else(|_| panic!("invalid int literal"));
        LtvInt::new(neg, mag)
    }
    fn to_dec(&self) -> String {
        if self.neg {
            format!("-{}", self.mag)
        } else {
            self.mag.to_string()
        }
    }
    fn cmp_val(&self, other: &LtvInt) -> i128 {
        if self.neg != other.neg {
            return if self.neg { -1 } else { 1 };
        }
        let ord = self.mag.cmp(&other.mag);
        if self.neg {
            match ord {
                std::cmp::Ordering::Less => 1,
                std::cmp::Ordering::Greater => -1,
                std::cmp::Ordering::Equal => 0,
            }
        } else {
            match ord {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Greater => 1,
                std::cmp::Ordering::Equal => 0,
            }
        }
    }
    fn neg_val(&self) -> Self {
        LtvInt::new(!self.neg, self.mag)
    }
    fn abs_val(&self) -> Self {
        LtvInt::new(false, self.mag)
    }
    fn add_val(&self, other: &LtvInt) -> Self {
        if self.neg == other.neg {
            let mag = self.mag.checked_add(other.mag).expect("integer overflow");
            LtvInt::new(self.neg, mag)
        } else if self.mag >= other.mag {
            LtvInt::new(self.neg, self.mag - other.mag)
        } else {
            LtvInt::new(other.neg, other.mag - self.mag)
        }
    }
    fn sub_val(&self, other: &LtvInt) -> Self {
        self.add_val(&other.neg_val())
    }
    fn mul_val(&self, other: &LtvInt) -> Self {
        let mag = self.mag.checked_mul(other.mag).expect("integer overflow");
        LtvInt::new(self.neg != other.neg, mag)
    }
    fn div_val(&self, other: &LtvInt) -> Self {
        if other.mag == 0 {
            panic!("division by zero");
        }
        LtvInt::new(self.neg != other.neg, self.mag / other.mag)
    }
    fn rem_val(&self, other: &LtvInt) -> Self {
        if other.mag == 0 {
            panic!("division by zero");
        }
        LtvInt::new(self.neg, self.mag % other.mag)
    }
    fn as_i128(&self) -> i128 {
        if self.neg {
            -(self.mag as i128)
        } else {
            self.mag as i128
        }
    }
    fn as_u128(&self) -> u128 {
        self.mag
    }
}

#[derive(Clone, Debug, PartialEq)]
enum LVal {
    Int(LtvInt),
    Bool(bool),
    Str(String),
    Unit,
    List(Vec<LVal>),
    Map(Vec<(LVal, LVal)>),
    Dict(Vec<(LVal, LVal)>),
    Set(Vec<LVal>),
    Struct { name: String, fields: Vec<(String, LVal)> },
    Variant { name: String, tag: String, payload: Vec<LVal> },
    Closure { fnp: fn(&[LVal], &[LVal]) -> LVal, env: Vec<LVal> },
}

fn ltvIntN(n: i128) -> LVal { LVal::Int(LtvInt::from_i128(n)) }
fn ltvIntU(n: u128) -> LVal { LVal::Int(LtvInt::from_u128(n)) }
fn ltvIntS(s: &str) -> LVal { LVal::Int(LtvInt::parse(s)) }
fn ltvBool(b: bool) -> LVal { LVal::Bool(b) }
fn ltvStr(s: impl Into<String>) -> LVal { LVal::Str(s.into()) }
fn ltvUnit() -> LVal { LVal::Unit }
fn ltvList(items: Vec<LVal>) -> LVal { LVal::List(items) }
fn ltvStruct(name: &str, fields: Vec<(&str, LVal)>) -> LVal {
    LVal::Struct {
        name: name.to_string(),
        fields: fields.into_iter().map(|(n, v)| (n.to_string(), v)).collect(),
    }
}
fn ltvVariant(name: &str, tag: &str, payload: Vec<LVal>) -> LVal {
    LVal::Variant { name: name.to_string(), tag: tag.to_string(), payload }
}
fn ltvClosure(fnp: fn(&[LVal], &[LVal]) -> LVal, env: Vec<LVal>) -> LVal {
    LVal::Closure { fnp, env }
}
fn ltvCall(closure: &LVal, args: &[LVal]) -> LVal {
    match closure {
        LVal::Closure { fnp, env } => fnp(args, env),
        _ => panic!("expected closure"),
    }
}
fn ltvArg(args: &[LVal], index: usize) -> LVal { args[index].clone() }
fn ltvEnv(env: &[LVal], index: usize) -> LVal { env[index].clone() }
fn ltvEnumShort(name: &str) -> &str { name.rsplit("::").next().unwrap_or(name) }
fn ltvSome(v: LVal) -> LVal { ltvVariant("Option", "Some", vec![v]) }
fn ltvNone() -> LVal { ltvVariant("Option", "None", Vec::new()) }
fn ltvOk(v: LVal) -> LVal { ltvVariant("Result", "Ok", vec![v]) }
fn ltvErr(v: LVal) -> LVal { ltvVariant("Result", "Err", vec![v]) }
fn ltvMapInsert(entries: &mut Vec<(LVal, LVal)>, key: LVal, value: LVal) {
    if let Some(index) = entries.iter().position(|(k, _)| ltvEqRaw(k, &key)) {
        entries[index] = (key, value);
        return;
    }
    let mut index = 0;
    while index < entries.len() && ltvCmp(entries[index].0.clone(), key.clone()) < 0 {
        index += 1;
    }
    entries.insert(index, (key, value));
}
fn ltvDictInsert(entries: &mut Vec<(LVal, LVal)>, key: LVal, value: LVal) {
    if let Some(index) = entries.iter().position(|(k, _)| ltvEqRaw(k, &key)) {
        entries[index] = (key, value);
    } else {
        entries.push((key, value));
    }
}
fn ltvMapOf(entries: Vec<(LVal, LVal)>) -> LVal {
    let mut out = Vec::new();
    for (key, value) in entries { ltvMapInsert(&mut out, key, value); }
    LVal::Map(out)
}
fn ltvDictOf(entries: Vec<(LVal, LVal)>) -> LVal {
    let mut out = Vec::new();
    for (key, value) in entries { ltvDictInsert(&mut out, key, value); }
    LVal::Dict(out)
}
fn ltvSetOf(items: Vec<LVal>) -> LVal {
    let mut out: Vec<LVal> = Vec::new();
    for item in items {
        if !out.iter().any(|existing| ltvEqRaw(existing, &item)) {
            out.push(item);
        }
    }
    out.sort_by(|a, b| ltvCmp(a.clone(), b.clone()).cmp(&0));
    LVal::Set(out)
}
fn ltvMapFrom(items: LVal) -> LVal {
    let LVal::List(items) = items else { panic!("map.from expects a list of entries") };
    let mut entries: Vec<(LVal, LVal)> = Vec::new();
    for item in items {
        match item {
            LVal::Struct { fields, .. } => {
                let mut key: Option<LVal> = None;
                let mut value: Option<LVal> = None;
                for (name, val) in fields {
                    if name == "key" || (name == "first" && key.is_none()) { key = Some(val); }
                    else if name == "value" || (name == "second" && value.is_none()) { value = Some(val); }
                }
                let (Some(k), Some(v)) = (key, value) else {
                    panic!("map.from entry is missing key/value")
                };
                entries.push((k, v));
            }
            LVal::List(pair) if pair.len() == 2 => {
                entries.push((pair[0].clone(), pair[1].clone()));
            }
            _ => panic!("map.from expects Entry(key, value) values"),
        }
    }
    ltvMapOf(entries)
}
fn ltvPatNullary(v: LVal, name: &str) -> bool {
    match &v {
        LVal::Variant { name: en, tag, .. } => ltv_enum_order(en, name) < 0 || tag == name,
        _ => true,
    }
}
fn ltvPatVariant(v: LVal, tag: &str, argc: usize) -> bool {
    matches!(&v, LVal::Variant { tag: t, payload, .. } if t == tag && payload.len() == argc)
}
fn ltvPatNone(v: LVal) -> bool {
    matches!(&v, LVal::Variant { name, tag, .. } if name == "Option" && tag == "None")
}
fn ltvPatStruct(v: LVal) -> bool { matches!(&v, LVal::Struct { .. }) }
fn ltvHasField(v: LVal, name: &str) -> bool {
    matches!(&v, LVal::Struct { fields, .. } if fields.iter().any(|(f, _)| f == name))
}
fn ltvPatField(v: LVal, name: &str) -> LVal { ltvField(v, name) }
fn ltvPatPayload(v: LVal, index: usize) -> LVal {
    match &v {
        LVal::Variant { payload, .. } if index < payload.len() => payload[index].clone(),
        _ => panic!("expected variant payload"),
    }
}
fn ltvMatchFail() -> LVal { panic!("non-exhaustive match in contract") }
struct LtvPropagate;
static LTV_PANIC_HOOK: std::sync::Once = std::sync::Once::new();
fn ltvInitPanicHook() {
    LTV_PANIC_HOOK.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<LtvPropagate>().is_none() {
                prev(info);
            }
        }));
    });
}
fn ltvTry(v: LVal) -> LVal {
    match &v {
        LVal::Variant { name, tag, payload }
            if (name == "Option" && tag == "Some") || (name == "Result" && tag == "Ok") =>
        {
            payload[0].clone()
        }
        LVal::Variant { name, tag, .. }
            if (name == "Option" && tag == "None") || (name == "Result" && tag == "Err") =>
        {
            std::panic::panic_any(LtvPropagate)
        }
        _ => panic!("`?` expects Option or Result"),
    }
}
fn ltvClause<F: FnOnce() -> LVal>(f: F) -> bool {
    ltvInitPanicHook();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => ltvTruth(v),
        Err(e) => {
            if e.downcast_ref::<LtvPropagate>().is_some() {
                false
            } else {
                std::panic::resume_unwind(e)
            }
        }
    }
}
fn ltvMap(items: LVal) -> LVal {
    let items = match items { LVal::List(items) => items, _ => panic!("expected list for map literal") };
    let entries: Vec<(LVal, LVal)> = items.into_iter().map(|pair| {
        match pair {
            LVal::List(mut parts) if parts.len() == 2 => {
                let value = parts.pop().unwrap();
                let key = parts.pop().unwrap();
                (key, value)
            }
            _ => panic!("expected map entry pair"),
        }
    }).collect();
    ltvMapOf(entries)
}
fn ltvDict(items: LVal) -> LVal {
    let items = match items { LVal::List(items) => items, _ => panic!("expected list for dict literal") };
    let entries: Vec<(LVal, LVal)> = items.into_iter().map(|pair| {
        match pair {
            LVal::List(mut parts) if parts.len() == 2 => {
                let value = parts.pop().unwrap();
                let key = parts.pop().unwrap();
                (key, value)
            }
            _ => panic!("expected dict entry pair"),
        }
    }).collect();
    ltvDictOf(entries)
}
fn ltvSet(items: LVal) -> LVal {
    match items { LVal::List(items) => ltvSetOf(items), _ => panic!("expected list for set literal") }
}

fn ltvNum(v: LVal) -> LtvInt {
    match v {
        LVal::Int(n) => n,
        _ => panic!("expected int LVal"),
    }
}
fn ltvTruth(v: LVal) -> bool {
    match v {
        LVal::Bool(b) => b,
        _ => panic!("expected bool LVal"),
    }
}
fn ltvStrVal(v: LVal) -> String {
    match v {
        LVal::Str(s) => s,
        _ => panic!("expected str LVal"),
    }
}
fn ltvLen(v: LVal) -> LVal {
    match v {
        LVal::Str(s) => ltvIntN(s.chars().count() as i128),
        LVal::List(items) => ltvIntN(items.len() as i128),
        LVal::Map(entries) | LVal::Dict(entries) => ltvIntN(entries.len() as i128),
        LVal::Set(items) => ltvIntN(items.len() as i128),
        _ => panic!("len unsupported on this value"),
    }
}
fn ltvField(v: LVal, name: &str) -> LVal {
    if let LVal::Struct { fields, .. } = &v {
        for (fname, fval) in fields {
            if fname == name {
                return fval.clone();
            }
        }
    }
    panic!("field unsupported on this value: {}", name);
}
fn ltvIndex(v: LVal, idx: LVal) -> LVal {
    match v {
        LVal::List(items) => {
            let n = ltvNum(idx);
            if n.neg || n.mag >= items.len() as u128 {
                return ltvNone();
            }
            ltvSome(items[n.mag as usize].clone())
        }
        LVal::Str(s) => {
            let n = ltvNum(idx);
            let chars: Vec<char> = s.chars().collect();
            if n.neg || n.mag >= chars.len() as u128 {
                return ltvNone();
            }
            ltvSome(ltvStr(chars[n.mag as usize].to_string()))
        }
        LVal::Map(entries) | LVal::Dict(entries) => {
            for (key, value) in entries {
                if ltvEqRaw(&key, &idx) { return ltvSome(value); }
            }
            ltvNone()
        }
        _ => panic!("index unsupported on this value"),
    }
}
fn ltvEqRaw(a: &LVal, b: &LVal) -> bool {
    match (a, b) {
        (LVal::Int(x), LVal::Int(y)) => x.cmp_val(y) == 0,
        (LVal::Bool(x), LVal::Bool(y)) => x == y,
        (LVal::Str(x), LVal::Str(y)) => x == y,
        (LVal::Unit, LVal::Unit) => true,
        (LVal::List(x), LVal::List(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| ltvEqRaw(a, b))
        }
        (LVal::Map(x), LVal::Map(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|((ak, av), (bk, bv))| ltvEqRaw(ak, bk) && ltvEqRaw(av, bv))
        }
        (LVal::Dict(x), LVal::Dict(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(ok, ov)| ltvEqRaw(k, ok) && ltvEqRaw(v, ov)))
        }
        (LVal::Set(x), LVal::Set(y)) => {
            x.len() == y.len() && x.iter().all(|item| y.iter().any(|other| ltvEqRaw(item, other)))
        }
        (LVal::Struct { name: an, fields: af }, LVal::Struct { name: bn, fields: bf }) => {
            an == bn && af.len() == bf.len() && af.iter().zip(bf.iter()).all(|((an, av), (bn, bv))| an == bn && ltvEqRaw(av, bv))
        }
        (LVal::Variant { name: an, tag: at, payload: ap }, LVal::Variant { name: bn, tag: bt, payload: bp }) => {
            an == bn && at == bt && ap.len() == bp.len() && ap.iter().zip(bp.iter()).all(|(a, b)| ltvEqRaw(a, b))
        }
        _ => false,
    }
}
fn ltvEq(a: LVal, b: LVal) -> LVal { ltvBool(ltvEqRaw(&a, &b)) }
fn ltvNe(a: LVal, b: LVal) -> LVal { ltvBool(!ltvEqRaw(&a, &b)) }
fn ltvRank(v: &LVal) -> i32 {
    match v {
        LVal::Int(_) => 0,
        LVal::Bool(_) => 1,
        LVal::Str(_) => 2,
        LVal::Unit => 3,
        LVal::List(_) => 4,
        LVal::Map(_) => 5,
        LVal::Dict(_) => 6,
        LVal::Set(_) => 7,
        LVal::Struct { .. } => 8,
        LVal::Variant { .. } => 9,
        LVal::Closure { .. } => 10,
    }
}
fn ltvCmpSeq(xs: &[LVal], ys: &[LVal]) -> i128 {
    for (x, y) in xs.iter().zip(ys.iter()) {
        let c = ltvCmp(x.clone(), y.clone());
        if c != 0 { return c; }
    }
    if xs.len() < ys.len() { -1 } else if xs.len() > ys.len() { 1 } else { 0 }
}
fn ltvCmpPairs(xs: &[(LVal, LVal)], ys: &[(LVal, LVal)]) -> i128 {
    for ((ak, av), (bk, bv)) in xs.iter().zip(ys.iter()) {
        let k = ltvCmp(ak.clone(), bk.clone());
        if k != 0 { return k; }
        let v = ltvCmp(av.clone(), bv.clone());
        if v != 0 { return v; }
    }
    if xs.len() < ys.len() { -1 } else if xs.len() > ys.len() { 1 } else { 0 }
}
fn ltvCmp(a: LVal, b: LVal) -> i128 {
    let ra = ltvRank(&a);
    let rb = ltvRank(&b);
    if ra != rb { return if ra < rb { -1 } else { 1 }; }
    match (a, b) {
        (LVal::Int(x), LVal::Int(y)) => x.cmp_val(&y),
        (LVal::Bool(x), LVal::Bool(y)) => if x == y { 0 } else if x { 1 } else { -1 },
        (LVal::Str(x), LVal::Str(y)) => if x < y { -1 } else if x > y { 1 } else { 0 },
        (LVal::Unit, LVal::Unit) => 0,
        (LVal::List(x), LVal::List(y)) => ltvCmpSeq(&x, &y),
        (LVal::Map(x), LVal::Map(y)) => ltvCmpPairs(&x, &y),
        (LVal::Dict(mut x), LVal::Dict(mut y)) => {
            x.sort_by(|a, b| ltvCmp(a.0.clone(), b.0.clone()).cmp(&0));
            y.sort_by(|a, b| ltvCmp(a.0.clone(), b.0.clone()).cmp(&0));
            ltvCmpPairs(&x, &y)
        }
        (LVal::Set(x), LVal::Set(y)) => ltvCmpSeq(&x, &y),
        (LVal::Struct { name: an, fields: af }, LVal::Struct { name: bn, fields: bf }) => {
            if an < bn { return -1; }
            if an > bn { return 1; }
            let av: Vec<LVal> = af.into_iter().map(|(_, v)| v).collect();
            let bv: Vec<LVal> = bf.into_iter().map(|(_, v)| v).collect();
            ltvCmpSeq(&av, &bv)
        }
        (LVal::Variant { name: an, tag: at, payload: ap }, LVal::Variant { name: bn, tag: bt, payload: bp }) => {
            if an < bn { return -1; }
            if an > bn { return 1; }
            let ao = ltv_enum_order(&an, &at);
            let bo = ltv_enum_order(&bn, &bt);
            let ord = if ao >= 0 && bo >= 0 {
                if ao < bo { -1 } else if ao > bo { 1 } else { 0 }
            } else if at < bt { -1 } else if at > bt { 1 } else { 0 };
            if ord != 0 { return ord; }
            ltvCmpSeq(&ap, &bp)
        }
        _ => 0,
    }
}
fn ltv_trim_ascii(value: &str) -> &str {
    value.trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'))
}
fn ltv_is_ws(ch: char) -> bool {
    let cp = ch as u32;
    (0x0009..=0x000D).contains(&cp) || cp == 0x0020 || cp == 0x0085 || cp == 0x00A0 ||
        cp == 0x1680 || (0x2000..=0x200A).contains(&cp) ||
        matches!(cp, 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}
fn ltv_blank_line(line: &str) -> bool { line.chars().all(ltv_is_ws) }
fn ltv_ws_count(line: &str) -> usize { line.chars().take_while(|ch| ltv_is_ws(*ch)).count() }
fn ltvParseFixed(base: LVal, bits: u32, signed: bool) -> LVal {
    let LVal::Str(text) = base else { panic!("parse expects Utf8") };
    let t = ltv_trim_ascii(&text);
    if t.is_empty() { return ltvNone(); }
    let (neg, body) = if let Some(rest) = t.strip_prefix('-') {
        (true, rest)
    } else {
        (false, t.strip_prefix('+').unwrap_or(t))
    };
    if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
        return ltvNone();
    }
    if !signed && neg { return ltvNone(); }
    let sig = body.trim_start_matches('0');
    let sig = if sig.is_empty() { "0" } else { sig };
    if sig.len() > 39 { return ltvNone(); }
    let Ok(mag) = sig.parse::<u128>() else { return ltvNone(); };
    if signed {
        let limit = 1u128 << (bits - 1);
        if neg {
            if mag > limit { return ltvNone(); }
        } else if mag >= limit {
            return ltvNone();
        }
    } else {
        let max = if bits >= 128 { u128::MAX } else { (1u128 << bits) - 1 };
        if mag > max { return ltvNone(); }
    }
    ltvSome(LVal::Int(LtvInt::new(neg, mag)))
}
fn ltvMethod(base: LVal, name: &str, arg_list: LVal) -> LVal {
    let args = match arg_list { LVal::List(items) => items, _ => panic!("expected method args") };
    if name == "slice" {
        if let LVal::List(items) = &base {
            let len = items.len() as i128;
            let start = ltvNum(args[0].clone()).as_i128().clamp(0, len) as usize;
            let end = ltvNum(args[1].clone()).as_i128().clamp(0, len) as usize;
            return if start > end { ltvList(Vec::new()) } else { ltvList(items[start..end].to_vec()) };
        }
    }
    match name {
        "len" => ltvLen(base),
        "get" => match base {
            LVal::Str(s) => {
                let n = ltvNum(args[0].clone());
                let chars: Vec<char> = s.chars().collect();
                if n.neg || n.mag >= chars.len() as u128 {
                    ltvNone()
                } else {
                    ltvSome(ltvIntN(chars[n.mag as usize] as i128))
                }
            }
            _ => ltvIndex(base, args[0].clone()),
        },
        "contains" => match base {
            LVal::List(items) => ltvBool(items.iter().any(|item| ltvEqRaw(item, &args[0]))),
            LVal::Map(entries) | LVal::Dict(entries) => ltvBool(entries.iter().any(|(k, _)| ltvEqRaw(k, &args[0]))),
            LVal::Set(items) => ltvBool(items.iter().any(|item| ltvEqRaw(item, &args[0]))),
            LVal::Str(s) => match &args[0] {
                LVal::Str(needle) => ltvBool(s.contains(needle)),
                _ => panic!("contains expects str"),
            },
            _ => panic!("contains unsupported on this value"),
        },
        "contains_key" => match base {
            LVal::Map(entries) | LVal::Dict(entries) => ltvBool(entries.iter().any(|(k, _)| ltvEqRaw(k, &args[0]))),
            _ => panic!("contains_key expects Map or Dict"),
        },
        "keys" => match base {
            LVal::Map(entries) | LVal::Dict(entries) => ltvList(entries.into_iter().map(|(k, _)| k).collect()),
            _ => panic!("keys expects Map or Dict"),
        },
        "values" => match base {
            LVal::Map(entries) | LVal::Dict(entries) => ltvList(entries.into_iter().map(|(_, v)| v).collect()),
            _ => panic!("values expects Map or Dict"),
        },
        "entries" => match base {
            LVal::Map(entries) | LVal::Dict(entries) => ltvList(entries.into_iter().map(|(k, v)| {
                ltvStruct("Pair", vec![("first", k), ("second", v)])
            }).collect()),
            _ => panic!("entries expects Map or Dict"),
        },
        "insert" => match base {
            LVal::Map(entries) if args.len() == 2 => {
                let mut next = entries.clone();
                ltvMapInsert(&mut next, args[0].clone(), args[1].clone());
                ltvMapOf(next)
            }
            LVal::Dict(entries) if args.len() == 2 => {
                let mut next = entries;
                ltvDictInsert(&mut next, args[0].clone(), args[1].clone());
                ltvDictOf(next)
            }
            LVal::Set(items) if args.len() == 1 => {
                let mut next = items;
                next.push(args[0].clone());
                ltvSetOf(next)
            }
            _ => panic!("insert unsupported on this value"),
        },
        "remove" => match base {
            LVal::Map(entries) => ltvMapOf(entries.into_iter().filter(|(k, _)| !ltvEqRaw(k, &args[0])).collect()),
            LVal::Dict(entries) => ltvDictOf(entries.into_iter().filter(|(k, _)| !ltvEqRaw(k, &args[0])).collect()),
            LVal::Set(items) => ltvSetOf(items.into_iter().filter(|item| !ltvEqRaw(item, &args[0])).collect()),
            _ => panic!("remove unsupported on this value"),
        },
        "union" | "intersect" | "difference" => match base {
            LVal::Set(items) => {
                let right = match &args[0] { LVal::Set(r) => r.clone(), _ => panic!("set operation expects Set") };
                match name {
                    "union" => ltvSetOf(items.into_iter().chain(right).collect()),
                    "intersect" => ltvSetOf(items.into_iter().filter(|item| right.iter().any(|o| ltvEqRaw(item, o))).collect()),
                    _ => ltvSetOf(items.into_iter().filter(|item| !right.iter().any(|o| ltvEqRaw(item, o))).collect()),
                }
            }
            _ => panic!("set operation expects Set"),
        },
        "is_some" => match base { LVal::Variant { name, tag, .. } => ltvBool(name == "Option" && tag == "Some"), _ => ltvBool(false) },
        "is_none" => match base { LVal::Variant { name, tag, .. } => ltvBool(name == "Option" && tag == "None"), _ => ltvBool(false) },
        "is_ok" => match base { LVal::Variant { name, tag, .. } => ltvBool(name == "Result" && tag == "Ok"), _ => ltvBool(false) },
        "is_err" => match base { LVal::Variant { name, tag, .. } => ltvBool(name == "Result" && tag == "Err"), _ => ltvBool(false) },
        "unwrap_or" => match base {
            LVal::Variant { name, tag, payload } => {
                if (name == "Option" && tag == "Some") || (name == "Result" && tag == "Ok") { payload[0].clone() } else { args[0].clone() }
            }
            _ => panic!("unwrap_or expects Option or Result"),
        },
        "push" => match base {
            LVal::List(mut items) if args.len() == 1 => { items.push(args[0].clone()); ltvList(items) }
            _ => panic!("push expects List"),
        },
        "pop" => match base {
            LVal::List(mut items) if args.is_empty() => items.pop().map(ltvSome).unwrap_or_else(ltvNone),
            _ => panic!("pop expects List"),
        },
        "reverse" => match base {
            LVal::List(mut items) if args.is_empty() => { items.reverse(); ltvList(items) }
            _ => panic!("reverse expects List"),
        },
        "concat" => match base {
            LVal::List(mut items) if args.len() == 1 => {
                match &args[0] {
                    LVal::List(right) => { items.extend(right.iter().cloned()); ltvList(items) }
                    _ => panic!("concat expects List"),
                }
            }
            _ => panic!("concat expects List"),
        },
        "take" => match base {
            LVal::List(items) if args.len() == 1 => {
                let end = ltvNum(args[0].clone()).as_i128().clamp(0, items.len() as i128) as usize;
                ltvList(items[..end].to_vec())
            }
            _ => panic!("take expects List"),
        },
        "drop" => match base {
            LVal::List(items) if args.len() == 1 => {
                let start = ltvNum(args[0].clone()).as_i128().clamp(0, items.len() as i128) as usize;
                ltvList(items[start..].to_vec())
            }
            _ => panic!("drop expects List"),
        },
        "flat_map" => match base {
            LVal::List(items) if args.len() == 1 => {
                let mut out = Vec::new();
                for item in items {
                    match ltvCall(&args[0], &[item]) {
                        LVal::List(produced) => out.extend(produced),
                        _ => panic!("flat_map mapper must return List"),
                    }
                }
                ltvList(out)
            }
            _ => panic!("flat_map expects List"),
        },
        "unique" => match base {
            LVal::List(items) if args.is_empty() => {
                let mut out: Vec<LVal> = Vec::new();
                for item in items {
                    if !out.iter().any(|seen| ltvEqRaw(seen, &item)) { out.push(item); }
                }
                ltvList(out)
            }
            _ => panic!("unique expects List"),
        },
        "min" | "max" => match base {
            LVal::List(items) if args.is_empty() => {
                let Some(first) = items.first() else { return ltvNone(); };
                let mut best = first;
                let want_min = name == "min";
                for item in items.iter().skip(1) {
                    let order = ltvCmp(item.clone(), best.clone());
                    if (want_min && order < 0) || (!want_min && order > 0) { best = item; }
                }
                ltvSome(best.clone())
            }
            _ => panic!("min/max expects List"),
        },
        "index_of" => match base {
            LVal::List(items) if args.len() == 1 => {
                items.iter().position(|item| ltvEqRaw(item, &args[0]))
                    .map(|i| ltvSome(ltvIntN(i as i128))).unwrap_or_else(ltvNone)
            }
            _ => panic!("index_of expects List"),
        },
        "join" => match base {
            LVal::List(items) if args.len() == 1 => {
                let sep = match &args[0] { LVal::Str(s) => s.clone(), _ => panic!("join expects Utf8") };
                let parts: Vec<String> = items.into_iter().map(|item| ltvStrVal(item)).collect();
                ltvStr(parts.join(&sep))
            }
            _ => panic!("join expects List"),
        },
        "map" => if args.len() == 1 {
            match base {
                LVal::List(items) => ltvList(items.into_iter().map(|item| ltvCall(&args[0], &[item])).collect()),
                LVal::Variant { name, tag, payload } if name == "Option" => {
                    if tag == "Some" { ltvSome(ltvCall(&args[0], &[payload[0].clone()])) } else { ltvNone() }
                }
                LVal::Variant { name, tag, payload } if name == "Result" => {
                    if tag == "Ok" { ltvOk(ltvCall(&args[0], &[payload[0].clone()])) }
                    else { LVal::Variant { name, tag, payload } }
                }
                _ => panic!("map expects List, Option, or Result"),
            }
        } else { panic!("map expects 1 argument") },
        "filter" => match base {
            LVal::List(items) if args.len() == 1 => {
                let mut out = Vec::new();
                for item in items {
                    if ltvTruth(ltvCall(&args[0], &[item.clone()])) { out.push(item); }
                }
                ltvList(out)
            }
            _ => panic!("filter expects List"),
        },
        "fold" => match base {
            LVal::List(items) if args.len() == 2 => {
                let mut acc = args[0].clone();
                for item in items { acc = ltvCall(&args[1], &[acc, item]); }
                acc
            }
            _ => panic!("fold expects List"),
        },
        "any" | "all" => match base {
            LVal::List(items) if args.len() == 1 => {
                let mut result = name == "all";
                for item in items {
                    let ok = ltvTruth(ltvCall(&args[0], &[item]));
                    if name == "any" && ok { result = true; break; }
                    if name == "all" && !ok { result = false; break; }
                }
                ltvBool(result)
            }
            _ => panic!("any/all expects List"),
        },
        "sort" => match base {
            LVal::List(mut items) if args.is_empty() => {
                items.sort_by(|a, b| ltvCmp(a.clone(), b.clone()).cmp(&0));
                ltvList(items)
            }
            _ => panic!("sort expects List"),
        },
        "sort_by" => match base {
            LVal::List(items) if args.len() == 1 => {
                let mut keyed: Vec<(LVal, LVal)> = items.into_iter()
                    .map(|item| (ltvCall(&args[0], &[item.clone()]), item)).collect();
                keyed.sort_by(|a, b| ltvCmp(a.0.clone(), b.0.clone()).cmp(&0));
                ltvList(keyed.into_iter().map(|(_, item)| item).collect())
            }
            _ => panic!("sort_by expects List"),
        },
        "enumerate" => match base {
            LVal::List(items) if args.is_empty() => ltvList(items.into_iter().enumerate()
                .map(|(i, item)| ltvStruct("Pair", vec![("first", ltvIntN(i as i128)), ("second", item)]))
                .collect()),
            _ => panic!("enumerate expects List"),
        },
        "zip" => match base {
            LVal::List(left) if args.len() == 1 => match &args[0] {
                LVal::List(right) => ltvList(left.into_iter().zip(right.iter().cloned())
                    .map(|(a, b)| ltvStruct("Pair", vec![("first", a), ("second", b)])).collect()),
                _ => panic!("zip expects List"),
            },
            _ => panic!("zip expects List"),
        },
        "and_then" => if args.len() == 1 {
            match base {
                LVal::Variant { name, tag, payload } if name == "Option" => {
                    if tag == "Some" { ltvCall(&args[0], &[payload[0].clone()]) } else { ltvNone() }
                }
                LVal::Variant { name, tag, payload } if name == "Result" => {
                    if tag == "Ok" { ltvCall(&args[0], &[payload[0].clone()]) }
                    else { LVal::Variant { name, tag, payload } }
                }
                _ => panic!("and_then expects Option or Result"),
            }
        } else { panic!("and_then expects 1 argument") },
        "map_err" => match base {
            LVal::Variant { name, tag, payload } if name == "Result" && args.len() == 1 => {
                if tag == "Err" { ltvErr(ltvCall(&args[0], &[payload[0].clone()])) }
                else { LVal::Variant { name, tag, payload } }
            }
            _ => panic!("map_err expects Result"),
        },
        _ => {
            if let LVal::Str(text) = &base {
                match name {
                    "trim" => return ltvStr(ltv_trim_ascii(text).to_string()),
                    "trim_indent" => {
                        let mut lines: Vec<&str> = text.split('\n').collect();
                        if lines.first().is_some_and(|line| line.is_empty()) {
                            lines.remove(0);
                        }
                        while lines.last().is_some_and(|line| ltv_blank_line(line)) {
                            lines.pop();
                        }
                        let cut = lines.iter().filter(|line| !ltv_blank_line(line))
                            .map(|line| ltv_ws_count(line))
                            .min().unwrap_or(0);
                        let out: Vec<String> = lines.into_iter()
                            .map(|line| line.chars().skip(cut).collect())
                            .collect();
                        return ltvStr(out.join("\n"));
                    }
                    "lower" => return ltvStr(text.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c }).collect::<String>()),
                    "upper" => return ltvStr(text.chars().map(|c| if c.is_ascii_lowercase() { c.to_ascii_uppercase() } else { c }).collect::<String>()),
                    "chars" => return ltvList(text.chars().map(|c| ltvStr(c.to_string())).collect()),
                    "split" if args.len() == 1 => {
                        let sep = match &args[0] { LVal::Str(s) => s.clone(), _ => panic!("split expects Utf8") };
                        let parts: Vec<LVal> = if sep.is_empty() {
                            text.chars().map(|c| ltvStr(c.to_string())).collect()
                        } else {
                            text.split(&sep).map(ltvStr).collect()
                        };
                        return ltvList(parts);
                    }
                    "starts_with" | "ends_with" if args.len() == 1 => {
                        let needle = match &args[0] { LVal::Str(s) => s.clone(), _ => panic!("expects Utf8") };
                        return ltvBool(if name == "starts_with" { text.starts_with(&needle) } else { text.ends_with(&needle) });
                    }
                    "replace" if args.len() == 2 => {
                        let (from, to) = match (&args[0], &args[1]) {
                            (LVal::Str(a), LVal::Str(b)) => (a.clone(), b.clone()),
                            _ => panic!("replace expects Utf8"),
                        };
                        return ltvStr(if from.is_empty() { text.clone() } else { text.replace(&from, &to) });
                    }
                    "slice" if args.len() == 2 => {
                        let chars: Vec<char> = text.chars().collect();
                        let mut start = ltvNum(args[0].clone()).as_i128();
                        let mut end = ltvNum(args[1].clone()).as_i128();
                        let len = chars.len() as i128;
                        if start < 0 { start += len; }
                        if end < 0 { end += len; }
                        start = start.clamp(0, len);
                        end = end.clamp(0, len);
                        if start > end { start = end; }
                        return ltvStr(chars[start as usize..end as usize].iter().collect::<String>());
                    }
                    "parse_int" if args.is_empty() => {
                        return match ltv_trim_ascii(text).parse::<i64>() {
                            Ok(n) => ltvSome(ltvIntN(n as i128)),
                            Err(_) => ltvNone(),
                        };
                    }
                    "to_ascii" | "to_utf8" | "to_utf16" | "to_utf32" if args.is_empty() => {
                        if name == "to_ascii" && text.chars().any(|c| (c as u32) > 0x7f) {
                            return ltvNone();
                        }
                        return ltvSome(ltvStr(text.clone()));
                    }
                    _ => {}
                }
            }
            let _ = ();
            match (name, &base) {
                ("abs", LVal::Int(n)) if args.is_empty() => return LVal::Int(n.abs_val()),
                ("ok_or", LVal::Variant { name: tn, tag, payload }) if args.len() == 1 && tn == "Option" => {
                    return if tag == "Some" { ltvOk(payload[0].clone()) } else { ltvErr(args[0].clone()) };
                }
                ("filter", LVal::Variant { name: tn, tag, payload }) if args.len() == 1 && tn == "Option" => {
                    if tag == "None" { return ltvNone(); }
                    return if ltvTruth(ltvCall(&args[0], &[payload[0].clone()])) { base.clone() } else { ltvNone() };
                }
                ("or_else", LVal::Variant { name: tn, tag, payload }) if args.len() == 1 && (tn == "Option" || tn == "Result") => {
                    if (tn == "Option" && tag == "Some") || (tn == "Result" && tag == "Ok") { return base.clone(); }
                    let call_args = if tn == "Result" { vec![payload[0].clone()] } else { vec![] };
                    return ltvCall(&args[0], &call_args);
                }
                ("unwrap_or_else", LVal::Variant { name: tn, tag, payload }) if args.len() == 1 && tn == "Result" => {
                    return if tag == "Ok" { payload[0].clone() } else { ltvCall(&args[0], &[payload[0].clone()]) };
                }
                (m, LVal::Variant { name: tn, tag, .. }) if args.is_empty() && m.starts_with("expect_") => {
                    let (want_name, want_tag) = match m {
                        "expect_some" => ("Option", "Some"),
                        "expect_none" => ("Option", "None"),
                        "expect_ok" => ("Result", "Ok"),
                        _ => ("Result", "Err"),
                    };
                    if tn != want_name || tag != want_tag { panic!("expectation failed"); }
                    return ltvUnit();
                }
                ("is_subset" | "is_superset" | "symmetric_difference", LVal::Set(left)) if args.len() == 1 => {
                    let LVal::Set(right) = &args[0] else { panic!("set operation expects Set") };
                    let has = |xs: &Vec<LVal>, item: &LVal| xs.iter().any(|o| ltvEqRaw(item, o));
                    if name == "is_subset" { return ltvBool(left.iter().all(|i| has(right, i))); }
                    if name == "is_superset" { return ltvBool(right.iter().all(|i| has(left, i))); }
                    let mut out: Vec<LVal> = left.iter().filter(|i| !has(right, i)).cloned().collect();
                    out.extend(right.iter().filter(|i| !has(left, i)).cloned());
                    return ltvSetOf(out);
                }
                ("byte_len" | "utf16_len" | "find" | "lines" | "repeat" | "parse_bool", LVal::Str(text)) => {
                    if name == "byte_len" && args.is_empty() { return ltvIntN(text.len() as i128); }
                    if name == "utf16_len" && args.is_empty() {
                        let units: usize = text.chars().map(|c| if (c as u32) > 0xFFFF { 2 } else { 1 }).sum();
                        return ltvIntN(units as i128);
                    }
                    if name == "find" && args.len() == 1 {
                        let LVal::Str(needle) = &args[0] else { panic!("find expects Utf8") };
                        return match text.find(needle) {
                            Some(byte_idx) => ltvSome(ltvIntN(text[..byte_idx].chars().count() as i128)),
                            None => ltvNone(),
                        };
                    }
                    if name == "lines" && args.is_empty() {
                        if text.is_empty() { return ltvList(Vec::new()); }
                        let mut parts: Vec<&str> = text.split('\n').collect();
                        if text.ends_with('\n') { parts.pop(); }
                        return ltvList(parts.into_iter().map(|p| ltvStr(p.strip_suffix('\r').unwrap_or(p))).collect());
                    }
                    if name == "repeat" && args.len() == 1 {
                        let n = ltvNum(args[0].clone()).as_i128();
                        if n <= 0 || text.is_empty() { return ltvStr(""); }
                        return ltvStr(text.repeat(n as usize));
                    }
                    if name == "parse_bool" && args.is_empty() {
                        return match ltv_trim_ascii(text) {
                            "true" => ltvSome(ltvBool(true)),
                            "false" => ltvSome(ltvBool(false)),
                            _ => ltvNone(),
                        };
                    }
                }
                _ => {}
            }
            panic!("unsupported method {}", name)
        }
    }
}
fn ltvLt(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) < 0) }
fn ltvLe(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) <= 0) }
fn ltvGt(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) > 0) }
fn ltvGe(a: LVal, b: LVal) -> LVal { ltvBool(ltvCmp(a, b) >= 0) }
fn ltvAdd(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a).add_val(&ltvNum(b))) }
fn ltvSub(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a).sub_val(&ltvNum(b))) }
fn ltvMul(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a).mul_val(&ltvNum(b))) }
fn ltvDiv(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a).div_val(&ltvNum(b))) }
fn ltvRem(a: LVal, b: LVal) -> LVal { LVal::Int(ltvNum(a).rem_val(&ltvNum(b))) }
fn ltvNeg(a: LVal) -> LVal { LVal::Int(ltvNum(a).neg_val()) }
fn ltvNot(a: LVal) -> LVal { ltvBool(!ltvTruth(a)) }

struct LtvRng { a: u32 }
impl LtvRng {
    fn new(seed: u32) -> Self { LtvRng { a: seed } }
    fn next(&mut self) -> f64 {
        self.a = self.a.wrapping_add(0x6d2b79f5);
        let mut t = self.a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

#[derive(Clone)]
enum LtvDesc {
    Num { edges: Vec<i128>, special: bool, unsigned: bool, min: i128, max: i128 },
    Bool,
    Str,
    Unit,
    Option(Box<LtvDesc>),
    Result(Box<LtvDesc>, Box<LtvDesc>),
    List(Box<LtvDesc>),
    Map(Box<LtvDesc>, Box<LtvDesc>),
    Dict(Box<LtvDesc>),
    Set(Box<LtvDesc>),
    Struct { name: String, fields: Vec<(String, LtvDesc)> },
    Enum { name: String, variants: Vec<(String, Vec<LtvDesc>)> },
    Stop,
}

fn ltvPick<T: Clone>(rng: &mut LtvRng, xs: &[T]) -> T {
    let mut idx = (rng.next() * xs.len() as f64).floor() as usize;
    if idx >= xs.len() { idx = xs.len() - 1; }
    xs[idx].clone()
}
fn ltvGen(rng: &mut LtvRng, d: &LtvDesc) -> LVal {
    match d {
        LtvDesc::Stop => panic!("recursive descriptor cutoff sampled directly"),
        LtvDesc::Num { edges, special, unsigned, min, max } => {
            if rng.next() < 0.55 {
                let edge = ltvPick(rng, edges);
                return ltvIntN(edge);
            }
            let mut v = (rng.next() * 21.0).floor() as i128 - 10;
            if *unsigned {
                if v < 0 { v = -v; }
            } else if !*special {
                if v < *min { v = *min; }
                if v > *max { v = *max; }
            }
            ltvIntN(v)
        }
        LtvDesc::Bool => ltvBool(rng.next() < 0.5),
        LtvDesc::Str => {
            let opts = ["", "a", "ab", "abc", "hello"];
            ltvStr(ltvPick(rng, &opts))
        }
        LtvDesc::Unit => ltvUnit(),
        LtvDesc::Option(inner) => {
            if matches!(**inner, LtvDesc::Stop) {
                return ltvNone();
            }
            if rng.next() < 0.25 {
                ltvNone()
            } else {
                ltvSome(ltvGen(rng, inner))
            }
        }
        LtvDesc::Result(ok, err) => {
            if matches!(**ok, LtvDesc::Stop) {
                if matches!(**err, LtvDesc::Stop) {
                    panic!("recursive descriptor cutoff sampled directly");
                }
                return ltvErr(ltvGen(rng, err));
            }
            if matches!(**err, LtvDesc::Stop) {
                return ltvOk(ltvGen(rng, ok));
            }
            if rng.next() < 0.6 {
                ltvOk(ltvGen(rng, ok))
            } else {
                ltvErr(ltvGen(rng, err))
            }
        }
        LtvDesc::List(inner) => {
            if matches!(**inner, LtvDesc::Stop) {
                return ltvList(Vec::new());
            }
            let n = if rng.next() < 0.25 { 0 } else { (rng.next() * 3.0).floor() as usize + 1 };
            let mut items = Vec::with_capacity(n);
            for _ in 0..n { items.push(ltvGen(rng, inner)); }
            ltvList(items)
        }
        LtvDesc::Map(key, value) => {
            if matches!(**key, LtvDesc::Stop) || matches!(**value, LtvDesc::Stop) {
                return ltvMapOf(Vec::new());
            }
            let n = if rng.next() < 0.25 { 0 } else { (rng.next() * 3.0).floor() as usize + 1 };
            let mut entries = Vec::new();
            for _ in 0..n {
                let k = ltvGen(rng, key);
                let v = ltvGen(rng, value);
                entries.push((k, v));
            }
            ltvMapOf(entries)
        }
        LtvDesc::Dict(value) => {
            if matches!(**value, LtvDesc::Stop) {
                return ltvDictOf(Vec::new());
            }
            let n = if rng.next() < 0.25 { 0 } else { (rng.next() * 3.0).floor() as usize + 1 };
            let mut entries = Vec::new();
            for i in 0..n {
                let v = ltvGen(rng, value);
                entries.push((ltvStr(format!("k{}", i)), v));
            }
            ltvDictOf(entries)
        }
        LtvDesc::Set(inner) => {
            if matches!(**inner, LtvDesc::Stop) {
                return ltvSetOf(Vec::new());
            }
            let n = if rng.next() < 0.25 { 0 } else { (rng.next() * 3.0).floor() as usize + 1 };
            let mut items = Vec::with_capacity(n);
            for _ in 0..n { items.push(ltvGen(rng, inner)); }
            ltvSetOf(items)
        }
        LtvDesc::Struct { name, fields } => {
            let mut out = Vec::with_capacity(fields.len());
            for (fname, fdesc) in fields {
                out.push((fname.clone(), ltvGen(rng, fdesc)));
            }
            LVal::Struct { name: name.clone(), fields: out }
        }
        LtvDesc::Enum { name, variants } => {
            if ltvEnumShort(name) == "NumError" && variants.len() == 4 {
                let tag = if rng.next() < 0.5 { "Overflow" } else { "DivisionByZero" };
                return ltvVariant(name, tag, Vec::new());
            }
            let (tag, pdescs) = ltvPick(rng, variants);
            let payload = pdescs.iter().map(|pd| ltvGen(rng, pd)).collect();
            ltvVariant(name, &tag, payload)
        }
    }
}

fn ltvShrinkDesc(v: &LVal, d: &LtvDesc) -> Vec<LVal> {
    let mut out: Vec<LVal> = Vec::new();
    match d {
        LtvDesc::Stop => {}
        LtvDesc::Num { special, unsigned, min, max, .. } => {
            let n = ltvNum(v.clone());
            let mut add = |x: LtvInt| {
                if x.cmp_val(&n) == 0 { return; }
                if *unsigned && x.neg { return; }
                if !*special {
                    if x.cmp_val(&LtvInt::from_i128(*min)) < 0 || x.cmp_val(&LtvInt::from_i128(*max)) > 0 { return; }
                }
                let cand = LVal::Int(x);
                if out.contains(&cand) { return; }
                out.push(cand);
            };
            add(LtvInt::from_i128(0));
            let one = LtvInt::from_i128(1);
            let neg_one = LtvInt::from_i128(-1);
            if *unsigned {
                if n.cmp_val(&one) > 0 {
                    add(n.div_val(&LtvInt::from_i128(2)));
                    add(n.sub_val(&one));
                }
            } else {
                if n.cmp_val(&one) != 0 && n.cmp_val(&neg_one) != 0 {
                    add(n.div_val(&LtvInt::from_i128(2)));
                }
                if n.cmp_val(&one) > 0 || n.cmp_val(&neg_one) < 0 {
                    if !n.neg { add(n.sub_val(&one)); } else { add(n.add_val(&one)); }
                }
            }
        }
        LtvDesc::Bool => {
            if let LVal::Bool(true) = v { out.push(ltvBool(false)); }
        }
        LtvDesc::Str => {
            if let LVal::Str(s) = v {
                if !s.is_empty() {
                    out.push(ltvStr(""));
                    let chars: Vec<char> = s.chars().collect();
                    if chars.len() > 1 {
                        out.push(ltvStr(chars[..chars.len() - 1].iter().collect::<String>()));
                    }
                }
            }
        }
        LtvDesc::Option(inner) => {
            if let LVal::Variant { tag, payload, .. } = v {
                if tag == "Some" {
                    out.push(ltvNone());
                    for cand in ltvShrinkDesc(&payload[0], inner) {
                        out.push(ltvSome(cand));
                    }
                }
            }
        }
        LtvDesc::Result(ok, err) => {
            if let LVal::Variant { tag, payload, .. } = v {
                let pd = if tag == "Ok" { ok } else { err };
                for cand in ltvShrinkDesc(&payload[0], pd) {
                    out.push(ltvVariant("Result", tag, vec![cand]));
                }
            }
        }
        LtvDesc::Enum { variants, .. } => {
            if let LVal::Variant { name, tag, payload } = v {
                if let Some((_, pdescs)) = variants.iter().find(|(t, _)| t == tag) {
                    for i in 0..payload.len() {
                        for cand in ltvShrinkDesc(&payload[i], &pdescs[i]) {
                            let mut next = payload.clone();
                            next[i] = cand;
                            out.push(ltvVariant(name, tag, next));
                        }
                    }
                }
            }
        }
        LtvDesc::List(inner) => {
            if let LVal::List(items) = v {
                if !items.is_empty() {
                    out.push(ltvList(Vec::new()));
                    out.push(ltvList(items[..items.len() - 1].to_vec()));
                    for i in 0..items.len() {
                        for cand in ltvShrinkDesc(&items[i], inner) {
                            let mut next = items.clone();
                            next[i] = cand;
                            out.push(ltvList(next));
                        }
                    }
                }
            }
        }
        LtvDesc::Map(key, value) => {
            if let LVal::Map(entries) = v {
                if !entries.is_empty() {
                    out.push(ltvMapOf(Vec::new()));
                    for i in 0..entries.len() {
                        let mut removed = entries.clone();
                        removed.remove(i);
                        out.push(ltvMapOf(removed));
                        for cand in ltvShrinkDesc(&entries[i].0, key) {
                            let mut next = Vec::new();
                            for (j, (k, val)) in entries.iter().enumerate() {
                                if j == i { next.push((cand.clone(), val.clone())); }
                                else { next.push((k.clone(), val.clone())); }
                            }
                            out.push(ltvMapOf(next));
                        }
                        for cand in ltvShrinkDesc(&entries[i].1, value) {
                            let mut next = entries.clone();
                            next[i].1 = cand;
                            out.push(ltvMapOf(next));
                        }
                    }
                }
            }
        }
        LtvDesc::Dict(value) => {
            if let LVal::Dict(entries) = v {
                if !entries.is_empty() {
                    out.push(ltvDictOf(Vec::new()));
                    for i in 0..entries.len() {
                        let mut removed = entries.clone();
                        removed.remove(i);
                        out.push(LVal::Dict(removed));
                        for cand in ltvShrinkDesc(&entries[i].0, &LtvDesc::Str) {
                            let mut next = entries.clone();
                            next[i].0 = cand;
                            out.push(LVal::Dict(next));
                        }
                        for cand in ltvShrinkDesc(&entries[i].1, value) {
                            let mut next = entries.clone();
                            next[i].1 = cand;
                            out.push(LVal::Dict(next));
                        }
                    }
                }
            }
        }
        LtvDesc::Set(inner) => {
            if let LVal::Set(items) = v {
                if !items.is_empty() {
                    out.push(ltvSetOf(Vec::new()));
                    for i in 0..items.len() {
                        let mut removed = items.clone();
                        removed.remove(i);
                        out.push(ltvSetOf(removed));
                        for cand in ltvShrinkDesc(&items[i], inner) {
                            let mut next = Vec::new();
                            for (j, item) in items.iter().enumerate() {
                                if j == i { next.push(cand.clone()); }
                                else { next.push(item.clone()); }
                            }
                            out.push(ltvSetOf(next));
                        }
                    }
                }
            }
        }
        LtvDesc::Struct { fields, .. } => {
            if let LVal::Struct { name, fields: vals } = v {
                for i in 0..vals.len() {
                    for cand in ltvShrinkDesc(&vals[i].1, &fields[i].1) {
                        let mut next = vals.clone();
                        next[i].1 = cand;
                        out.push(LVal::Struct { name: name.clone(), fields: next });
                    }
                }
            }
        }
        LtvDesc::Unit => {}
    }
    out
}
fn ltvShrinkValue(v: &LVal, d: &LtvDesc) -> Vec<LVal> { ltvShrinkDesc(v, d) }

fn ltvJsonQuote(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn ltvJsonVal(v: &LVal, d: &LtvDesc) -> String {
    match d {
        LtvDesc::Stop => panic!("recursive descriptor cutoff in JSON"),
        LtvDesc::Num { .. } => ltvJsonQuote(&ltvNum(v.clone()).to_dec()),
        LtvDesc::Bool => if ltvTruth(v.clone()) { "true".to_string() } else { "false".to_string() },
        LtvDesc::Str => ltvJsonQuote(&ltvStrVal(v.clone())),
        LtvDesc::Unit => "null".to_string(),
        LtvDesc::List(inner) => {
            if let LVal::List(items) = v {
                let parts: Vec<String> = items.iter().map(|item| ltvJsonVal(item, inner)).collect();
                format!("[{}]", parts.join(","))
            } else { panic!("expected list LVal"); }
        }
        LtvDesc::Option(inner) => {
            if let LVal::Variant { tag, payload, .. } = v {
                if tag == "None" { "null".to_string() } else { ltvJsonVal(&payload[0], inner) }
            } else { panic!("expected option LVal"); }
        }
        LtvDesc::Result(ok, err) => {
            if let LVal::Variant { tag, payload, .. } = v {
                if tag == "Ok" { ltvJsonVal(&payload[0], ok) } else { format!("{{\"Err\":{}}}", ltvJsonVal(&payload[0], err)) }
            } else { panic!("expected result LVal"); }
        }
        LtvDesc::Map(key, value) => {
            if let LVal::Map(entries) = v {
                let parts: Vec<String> = entries.iter().map(|(k, val)| {
                    format!("[{},{}]", ltvJsonVal(k, key), ltvJsonVal(val, value))
                }).collect();
                format!("[{}]", parts.join(","))
            } else { panic!("expected map LVal"); }
        }
        LtvDesc::Dict(value) => {
            if let LVal::Dict(entries) = v {
                let parts: Vec<String> = entries.iter().map(|(k, val)| {
                    format!("[{},{}]", ltvJsonVal(k, &LtvDesc::Str), ltvJsonVal(val, value))
                }).collect();
                format!("[{}]", parts.join(","))
            } else { panic!("expected dict LVal"); }
        }
        LtvDesc::Set(inner) => {
            if let LVal::Set(items) = v {
                let parts: Vec<String> = items.iter().map(|item| ltvJsonVal(item, inner)).collect();
                format!("[{}]", parts.join(","))
            } else { panic!("expected set LVal"); }
        }
        LtvDesc::Struct { fields, .. } => {
            if let LVal::Struct { fields: vals, .. } = v {
                let mut pairs: Vec<(String, String)> = Vec::new();
                for i in 0..fields.len().min(vals.len()) {
                    pairs.push((fields[i].0.clone(), ltvJsonVal(&vals[i].1, &fields[i].1)));
                }
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                let parts: Vec<String> = pairs.into_iter().map(|(name, val)| format!("{}:{}", ltvJsonQuote(&name), val)).collect();
                format!("{{{}}}", parts.join(","))
            } else { panic!("expected struct LVal"); }
        }
        LtvDesc::Enum { name, variants } => {
            if let LVal::Variant { tag, payload, .. } = v {
                if payload.is_empty() {
                    ltvJsonQuote(&format!("{}.{}", ltvEnumShort(name), tag))
                } else {
                    let pdescs = variants.iter().find(|(t, _)| t == tag).map(|(_, p)| p).expect("variant");
                    let mut parts = Vec::new();
                    for i in 0..payload.len() {
                        parts.push(ltvJsonVal(&payload[i], &pdescs[i]));
                    }
                    format!("{{{}:[{}]}}", ltvJsonQuote(tag), parts.join(","))
                }
            } else { panic!("expected variant LVal"); }
        }
    }
}
fn ltvJsonObj(pairs: &[(&str, &LVal, &LtvDesc)]) -> String {
    let mut out = String::from("{");
    for (i, (name, value, desc)) in pairs.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&ltvJsonQuote(name));
        out.push(':');
        out.push_str(&ltvJsonVal(value, desc));
    }
    out.push('}');
    out
}
fn ltvJsonArr(vals: &[LVal], descs: &[LtvDesc]) -> String {
    let mut out = String::from("[");
    for (i, v) in vals.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&ltvJsonVal(v, &descs[i]));
    }
    out.push(']');
    out
}
fn ltvEmitResult(id: &str, target: &str, status: &str, seed: u32, attempts: u64, accepted: u64, min_accepted: u64, shrunk: Option<&str>, witness: Option<&str>, reason: Option<&str>) {
    let mut parts: Vec<String> = vec![
        format!("\"obligation_id\":{}", ltvJsonQuote(id)),
        format!("\"target\":{}", ltvJsonQuote(target)),
        format!("\"status\":{}", ltvJsonQuote(status)),
        format!("\"seed\":{}", seed),
        format!("\"attempts\":{}", attempts),
        format!("\"accepted\":{}", accepted),
        format!("\"min_accepted\":{}", min_accepted),
    ];
    if let Some(s) = shrunk { parts.push(format!("\"shrunk_input\":{}", s)); }
    if let Some(w) = witness { parts.push(format!("\"witness_input\":{}", w)); }
    if let Some(r) = reason { parts.push(format!("\"reason\":{}", ltvJsonQuote(r))); }
    println!("LT_VERIFY_RESULT {{{}}}", parts.join(","));
}
"#;

fn rs_desc_lit(n: &DescNode) -> String {
    match &n.desc {
        Desc::Num {
            edges,
            special,
            unsigned,
            min,
            max,
        } => {
            let edges = edges
                .iter()
                .map(|e| format!("{}i128", e))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "LtvDesc::Num {{ edges: vec![{}], special: {}, unsigned: {}, min: {}i128, max: {}i128 }}",
                edges,
                if *special { "true" } else { "false" },
                if *unsigned { "true" } else { "false" },
                min,
                max
            )
        }
        Desc::Bool => "LtvDesc::Bool".to_string(),
        Desc::Str => "LtvDesc::Str".to_string(),
        Desc::Unit => "LtvDesc::Unit".to_string(),
        Desc::Option(inner) => format!("LtvDesc::Option(Box::new({}))", rs_desc_lit(inner)),
        Desc::Result(ok, err) => format!(
            "LtvDesc::Result(Box::new({}), Box::new({}))",
            rs_desc_lit(ok),
            rs_desc_lit(err)
        ),
        Desc::List(inner) => format!("LtvDesc::List(Box::new({}))", rs_desc_lit(inner)),
        Desc::Map(key, value) => format!(
            "LtvDesc::Map(Box::new({}), Box::new({}))",
            rs_desc_lit(key),
            rs_desc_lit(value)
        ),
        Desc::Dict(value) => format!("LtvDesc::Dict(Box::new({}))", rs_desc_lit(value)),
        Desc::Set(inner) => format!("LtvDesc::Set(Box::new({}))", rs_desc_lit(inner)),
        Desc::Struct { name, fields, .. } => {
            let fields = fields
                .iter()
                .map(|(fname, fdesc)| {
                    format!(
                        "({}.to_string(), {})",
                        double_quote(fname),
                        rs_desc_lit(fdesc)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "LtvDesc::Struct {{ name: {}.to_string(), fields: vec![{}] }}",
                double_quote(name),
                fields
            )
        }
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
            let variants = variants
                .iter()
                .map(|(vname, payload)| {
                    let payload = payload
                        .iter()
                        .map(rs_desc_lit)
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("({}.to_string(), vec![{}])", double_quote(vname), payload)
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "LtvDesc::Enum {{ name: {}.to_string(), variants: vec![{}] }}",
                double_quote(qualified_name),
                variants
            )
        }

        Desc::Stop => "LtvDesc::Stop".to_string(),
    }
}

fn package_last(module_name: &str) -> &str {
    module_name.rsplit('/').next().unwrap_or(module_name)
}

fn package_ident(module_name: &str) -> String {
    rust_ident(package_last(module_name))
}

fn rs_type_path(root: &str, module_name: &str, ty_name: &str) -> String {
    format!(
        "{}::{}::{}",
        root,
        package_ident(module_name),
        rust_ident(ty_name)
    )
}

fn rs_target_ty(node: &DescNode, root: &str) -> String {
    node.target_ty.replace("crate::", &format!("{root}::"))
}

fn rs_expr_path(node: &DescNode, root: &str) -> String {
    let base = match &node.desc {
        Desc::Struct {
            name, module_name, ..
        } => rs_type_path(root, module_name, name),
        Desc::Enum {
            name, module_name, ..
        } => {
            if name == "NumError" || name == "Rounding" {
                format!("{}::lt::{}", root, name)
            } else {
                rs_type_path(root, module_name, name)
            }
        }
        _ => rs_target_ty(node, root),
    };
    let args: Vec<String> = match &node.desc {
        Desc::Struct { type_args, .. } | Desc::Enum { type_args, .. } => type_args
            .iter()
            .map(|arg| arg.replace("crate::", &format!("{root}::")))
            .collect(),
        _ => Vec::new(),
    };
    if args.is_empty() {
        base
    } else {
        format!("{}::<{}>", base, args.join(", "))
    }
}

fn rs_ty(node: &DescNode, root: &str) -> String {
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) => ft.name().to_lowercase(),
            _ => "i64".to_string(),
        },
        Desc::Bool => "bool".to_string(),
        Desc::Str => match &node.ty {
            lt_hir::Ty::Text(lt_hir::TextType::Utf8) => format!("{}::lt::Utf8", root),
            lt_hir::Ty::Text(lt_hir::TextType::Ascii) => format!("{}::lt::Ascii", root),
            _ => "std::string::String".to_string(),
        },
        Desc::Unit => "()".to_string(),
        Desc::List(inner) => format!("std::vec::Vec<{}>", rs_ty(inner, root)),
        Desc::Map(key, value) => format!(
            "std::collections::BTreeMap<{}, {}>",
            rs_ty(key, root),
            rs_ty(value, root)
        ),
        Desc::Dict(value) => format!("{}::lt::LtDict<{}>", root, rs_ty(value, root)),
        Desc::Set(inner) => format!("std::collections::BTreeSet<{}>", rs_ty(inner, root)),
        Desc::Option(inner) => format!("Option<{}>", rs_ty(inner, root)),
        Desc::Result(ok, err) => format!("Result<{}, {}>", rs_ty(ok, root), rs_ty(err, root)),
        Desc::Struct { .. } => rs_target_ty(node, root),
        Desc::Enum { name, .. } => {
            if name == "NumError" || name == "Rounding" {
                format!("{}::lt::{}", root, name)
            } else {
                rs_target_ty(node, root)
            }
        }
        Desc::Stop => rs_target_ty(node, root),
    }
}

fn collect_nodes(node: &DescNode, nodes: &mut Vec<DescNode>) -> usize {
    if let Some(i) = nodes.iter().position(|n| n == node) {
        return i;
    }
    let id = nodes.len();
    nodes.push(node.clone());
    match &node.desc {
        Desc::Option(inner) | Desc::List(inner) | Desc::Dict(inner) | Desc::Set(inner) => {
            collect_nodes(inner, nodes);
        }
        Desc::Result(ok, err) | Desc::Map(ok, err) => {
            collect_nodes(ok, nodes);
            collect_nodes(err, nodes);
        }
        Desc::Struct { fields, .. } => {
            for (_, f) in fields {
                collect_nodes(f, nodes);
            }
        }
        Desc::Enum { variants, .. } => {
            for (_, ps) in variants {
                for p in ps {
                    collect_nodes(p, nodes);
                }
            }
        }
        _ => {}
    }
    id
}

fn child_id(nodes: &[DescNode], child: &DescNode) -> usize {
    nodes
        .iter()
        .position(|n| n == child)
        .expect("interned child")
}

fn rs_to_body(nodes: &[DescNode], id: usize, root: &str, prefix: &str) -> String {
    let node = &nodes[id];
    let v = "v";
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) if ft.signed() => {
                format!("match {v} {{ LVal::Int(n) => (n.as_i128() as {}), _ => panic!(\"expected int LVal\") }}", rs_ty(node, root))
            }
            lt_hir::Ty::Fixed(_) => {
                format!("match {v} {{ LVal::Int(n) => (n.as_u128() as {}), _ => panic!(\"expected int LVal\") }}", rs_ty(node, root))
            }
            _ => format!("match {v} {{ LVal::Int(n) => (n.as_i128() as i64), _ => panic!(\"expected int LVal\") }}"),
        },
        Desc::Bool => format!("ltvTruth({v}.clone())"),
        Desc::Str => {
            let ty = rs_ty(node, root);
            if ty.ends_with("::Utf8") || ty.ends_with("::Ascii") {
                format!("{}(ltvStrVal({v}.clone()))", ty)
            } else {
                format!("ltvStrVal({v}.clone())")
            }
        }
        Desc::Unit => "()".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "match {v} {{ LVal::List(items) => items.iter().map(|item| {prefix}{cid}(item)).collect(), _ => panic!(\"expected list\") }}"
            )
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            format!(
                "match {v} {{ LVal::Map(entries) => {{ let mut out = std::collections::BTreeMap::new(); for (k, val) in entries.iter() {{ out.insert({prefix}{kid}(k), {prefix}{vid}(val)); }} out }}, _ => panic!(\"expected map\") }}"
            )
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!(
                "match {v} {{ LVal::Dict(entries) => {{ let mut out = {root}::lt::LtDict::new(); for (k, val) in entries.iter() {{ out = out.insert({root}::lt::Utf8(ltvStrVal(k.clone())), {prefix}{vid}(val)); }} out }}, _ => panic!(\"expected dict\") }}"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            format!(
                "match {v} {{ LVal::Set(items) => items.iter().map(|item| {prefix}{iid}(item)).collect(), _ => panic!(\"expected set\") }}"
            )
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "match {v} {{ LVal::Variant {{ tag, payload, .. }} => if tag == \"Some\" {{ Some({prefix}{cid}(&payload[0])) }} else {{ None }}, _ => panic!(\"expected option\") }}"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!(
                "match {v} {{ LVal::Variant {{ tag, payload, .. }} => if tag == \"Ok\" {{ Ok({prefix}{oid}(&payload[0])) }} else {{ Err({prefix}{eid}(&payload[0])) }}, _ => panic!(\"expected result\") }}"
            )
        }
        Desc::Struct { fields, .. } => {
            let path = rs_expr_path(node, root);
            let parts: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, (fname, fdesc))| {
                    let cid = child_id(nodes, fdesc);
                    format!("{}: {prefix}{cid}(&fields[{i}].1)", rust_ident(fname))
                })
                .collect();
            format!(
                "match {v} {{ LVal::Struct {{ fields, .. }} => {path} {{ {} }}, _ => panic!(\"expected struct\") }}",
                parts.join(", ")
            )
        }
        Desc::Enum { name, variants, .. } => {
            let path = if name == "NumError" || name == "Rounding" {
                format!("{}::lt::{}", root, name)
            } else {
                rs_expr_path(node, root)
            };
            let mut arms = String::new();
            for (vname, payload) in variants {
                if payload.is_empty() {
                    arms.push_str(&format!("{} => {}::{},\n", double_quote(vname), path, vname));
                } else {
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            format!("{prefix}{cid}(&payload[{i}])")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "{} => {}::{}({}),\n",
                        double_quote(vname),
                        path,
                        vname,
                        args.join(", ")
                    ));
                }
            }
            format!(
                "match {v} {{ LVal::Variant {{ tag, payload, .. }} => match tag.as_str() {{ {arms} _ => panic!(\"unknown variant\"), }}, _ => panic!(\"expected variant\") }}"
            )
        }
        Desc::Stop => "panic!(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn rs_from_body(nodes: &[DescNode], id: usize, root: &str, prefix: &str) -> String {
    let node = &nodes[id];
    let x = "x";
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) if !ft.signed() => {
                format!("ltvIntU({x} as u128)")
            }
            _ => format!("ltvIntN({x} as i128)"),
        },
        Desc::Bool => format!("ltvBool({x})"),
        Desc::Str => match &node.ty {
            lt_hir::Ty::Text(lt_hir::TextType::Utf8)
            | lt_hir::Ty::Text(lt_hir::TextType::Ascii) => {
                format!("ltvStr({x}.0.clone())")
            }
            _ => format!("ltvStr({x})"),
        },
        Desc::Unit => "ltvUnit()".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!("ltvList({x}.into_iter().map(|item| {prefix}{cid}(item)).collect())")
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            format!(
                "ltvMapOf({x}.into_iter().map(|(k, v)| ({prefix}{kid}(k), {prefix}{vid}(v))).collect())"
            )
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!(
                "ltvDictOf({x}.entries.into_iter().map(|(k, v)| (ltvStr(k.0), {prefix}{vid}(v))).collect())"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            format!("ltvSetOf({x}.into_iter().map(|item| {prefix}{iid}(item)).collect())")
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "match {x} {{ Some(inner) => ltvSome({prefix}{cid}(inner)), None => ltvNone() }}"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!(
                "match {x} {{ Ok(inner) => ltvOk({prefix}{oid}(inner)), Err(inner) => ltvErr({prefix}{eid}(inner)) }}"
            )
        }
        Desc::Struct { name, fields, .. } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(fname, fdesc)| {
                    let cid = child_id(nodes, fdesc);
                    format!(
                        "({}, {prefix}{cid}({x}.{}))",
                        double_quote(fname),
                        rust_ident(fname)
                    )
                })
                .collect();
            format!(
                "ltvStruct({}, vec![{}])",
                double_quote(name),
                parts.join(", ")
            )
        }
        Desc::Enum {
            name,
            qualified_name,
            variants,
            ..
        } => {
            let mut arms = String::new();
            for (vname, payload) in variants {
                let enum_path = if name == "NumError" || name == "Rounding" {
                    format!("{}::lt::{}", root, name)
                } else {
                    rs_type_path(root, &node_module_name(node), name)
                };
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "{}::{vname} => ltvVariant({}, {}, Vec::new()),\n",
                        enum_path,
                        double_quote(qualified_name),
                        double_quote(vname)
                    ));
                } else {
                    let binders: Vec<String> =
                        (0..payload.len()).map(|i| format!("p{i}")).collect();
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            format!("{prefix}{cid}(p{i})")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "{}::{vname}({}) => ltvVariant({}, {}, vec![{}]),\n",
                        enum_path,
                        binders.join(", "),
                        double_quote(qualified_name),
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!("match {x} {{ {arms} }}")
        }
        Desc::Stop => "panic!(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn node_module_name(node: &DescNode) -> String {
    match &node.desc {
        Desc::Enum { module_name, .. } => module_name.clone(),
        Desc::Struct { module_name, .. } => module_name.clone(),
        _ => String::new(),
    }
}

fn render_proc(
    syntax: &RsSyntax,
    spec: &HarnessSpec,
    proc: &ProcSpec,
    pkg: &Package,
    idx: usize,
) -> Result<String, String> {
    let mut out = String::new();
    let mut bindings = BTreeMap::new();
    for (i, p) in proc.params.iter().enumerate() {
        bindings.insert(p.name.clone(), format!("a{}", i));
    }
    let mut ensure_bindings = bindings.clone();
    ensure_bindings.insert("out".to_string(), "outv".to_string());
    let root = proc.target_import.clone();

    let mut nodes: Vec<DescNode> = Vec::new();
    for p in &proc.params {
        collect_nodes(&p.node, &mut nodes);
    }
    collect_nodes(&proc.ret_node, &mut nodes);
    for nid in 0..nodes.len() {
        out.push_str(&format!(
            "fn ltvTo_{idx}_{nid}(v: &LVal) -> {} {{\n    {}\n}}\n",
            rs_ty(&nodes[nid], &root),
            rs_to_body(&nodes, nid, &root, &format!("ltvTo_{idx}_"))
        ));
        out.push_str(&format!(
            "fn ltvFrom_{idx}_{nid}(x: {}) -> LVal {{\n    {}\n}}\n",
            rs_ty(&nodes[nid], &root),
            rs_from_body(&nodes, nid, &root, &format!("ltvFrom_{idx}_"))
        ));
    }

    out.push_str(&format!(
        "fn ltvRun_{}(args: &[LVal]) -> (i64, i64, bool) {{\n",
        idx
    ));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("    let a{} = args[{}].clone();\n", i, i));
    }
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "    if !{} {{ return (0, 0, false); }}\n",
                syntax.clause_eval(&code)
            ));
        }
    }
    out.push_str("    let mut req_mask: i64 = 0;\n");
    for (k, c) in proc.requires.iter().enumerate() {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if {} {{ req_mask |= {}; }}\n",
            syntax.clause_eval(&code),
            1usize << k
        ));
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if !{} {{ return (0, req_mask, false); }}\n",
            syntax.clause_eval(&code)
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        let nid = child_id(&nodes, &p.node);
        arg_exprs.push(format!("ltvTo_{idx}_{nid}(&a{})", i));
    }
    let fn_path = format!("{}::{}", proc.target_import, proc.target_symbol);
    let call = format!("{}({})", fn_path, arg_exprs.join(", "));
    let is_unit = matches!(proc.ret_node.desc, Desc::Unit);
    if is_unit {
        out.push_str(&format!(
            "    {};\n    let outv = ltvUnit();\n    let _ = &outv;\n",
            call
        ));
    } else {
        let rid = child_id(&nodes, &proc.ret_node);
        out.push_str(&format!("    let res = {};\n", call));
        out.push_str(&format!(
            "    let outv = ltvFrom_{idx}_{rid}(res);\n    let _ = &outv;\n"
        ));
    }
    if proc.ensures.is_empty() {
        out.push_str("    (0, req_mask, true)\n}\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        out.push_str("    let mut fail: i64 = 0;\n");
        for (k, c) in checks.iter().enumerate() {
            out.push_str(&format!(
                "    if !{} {{ fail |= {}; }}\n",
                syntax.clause_eval(c),
                1usize << k
            ));
        }
        out.push_str("    (fail, req_mask, true)\n}\n");
    }

    let descs_lit = if proc.params.is_empty() {
        "Vec::new()".to_string()
    } else {
        format!(
            "vec![{}]",
            proc.params
                .iter()
                .map(|p| rs_desc_lit(&p.node))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    out.push_str(&format!(
        "fn ltvShrink_{}(args: &[LVal], target_mask: i64) -> Vec<LVal> {{\n",
        idx
    ));
    out.push_str("    let mut best: Vec<LVal> = args.to_vec();\n");
    out.push_str(&format!("    let descs: Vec<LtvDesc> = {};\n", descs_lit));
    out.push_str("    for _iter in 0..50 {\n        let mut improved = false;\n        for i in 0..args.len() {\n");
    out.push_str("            let cands = ltvShrinkValue(&best[i], &descs[i]);\n            for cand in cands {\n");
    out.push_str(
        "                let mut trial = best.clone();\n                trial[i] = cand;\n",
    );
    out.push_str(&format!(
        "                let (fail, _req_mask, req) = ltvRun_{}(&trial);\n",
        idx
    ));
    out.push_str("                if req && (fail & target_mask) != 0 { best = trial; improved = true; break; }\n            }\n            if improved { break; }\n        }\n        if !improved { break; }\n    }\n    best\n}\n");

    out.push_str(&format!("fn ltvObligation_{}() -> u64 {{\n", idx));
    out.push_str(&format!("    let mut rng = LtvRng::new({});\n", proc.seed));
    out.push_str(&format!("    let descs: Vec<LtvDesc> = {};\n", descs_lit));
    out.push_str("    let mut accepted: u64 = 0;\n    let mut attempts_done: u64 = 0;\n    let mut first: Option<Vec<LVal>> = None;\n");
    for k in 0..proc.requires.len() {
        out.push_str(&format!("    let mut req_satisfied_{k}: u64 = 0;\n"));
    }
    for k in 0..proc.ensures.len() {
        out.push_str(&format!(
            "    let mut failed_{k} = false;\n    let mut shrunk_{k}: Option<Vec<LVal>> = None;\n"
        ));
    }
    out.push_str(&format!("    for _attempt in 0..{}u64 {{\n", spec.attempts));
    out.push_str("        attempts_done += 1;\n        let mut args: Vec<LVal> = Vec::new();\n        for d in &descs { args.push(ltvGen(&mut rng, d)); }\n");
    out.push_str(&format!(
        "        let (fail, req_mask, req) = ltvRun_{}(&args);\n",
        idx
    ));
    for k in 0..proc.requires.len() {
        out.push_str(&format!(
            "        if (req_mask & {}) != 0 {{ req_satisfied_{k} += 1; }}\n",
            1usize << k
        ));
    }
    out.push_str("        if !req { continue; }\n        accepted += 1;\n        if first.is_none() { first = Some(args.clone()); }\n");
    for k in 0..proc.ensures.len() {
        let mask = 1usize << k;
        out.push_str(&format!(
            "        if !failed_{k} && (fail & {mask}) != 0 {{ failed_{k} = true; shrunk_{k} = Some(ltvShrink_{idx}(&args, {mask})); }}\n"
        ));
    }
    if !proc.ensures.is_empty() {
        let all: Vec<String> = (0..proc.ensures.len())
            .map(|k| format!("failed_{k}"))
            .collect();
        out.push_str(&format!("        if {} {{ break; }}\n", all.join(" && ")));
    }
    out.push_str("    }\n");
    out.push_str("    let mut failed_count: u64 = 0;\n");
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            format!(
                "({}, &s[{}], &{})",
                double_quote(&p.name),
                i,
                rs_desc_lit(&p.node)
            )
        })
        .collect();
    if proc.api {
        out.push_str(&format!(
            "    let witness_json = first.as_ref().map(|s| ltvJsonObj(&[{}]));\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("    let witness_json: Option<String> = None;\n");
    }
    for (k, c) in proc.requires.iter().enumerate() {
        out.push_str(&format!(
            "    let mut req_status_{k} = \"tested\";\n    let mut req_reason_{k}: Option<&str> = None;\n"
        ));
        out.push_str(&format!(
            "    if req_satisfied_{k} == 0 {{ req_status_{k} = \"failed\"; req_reason_{k} = Some(\"no_accepted_samples\"); }} else if req_satisfied_{k} < {}u64 {{ req_status_{k} = \"unknown\"; req_reason_{k} = Some(\"under-sampled\"); }}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "    if req_status_{k} == \"tested\" {{ req_status_{k} = \"assumed\"; }}\n"
            ));
        }
        out.push_str(&format!(
            "    ltvEmitResult({}, \"rs\", req_status_{k}, {}, attempts_done, accepted, {}, None, witness_json.as_deref(), req_reason_{k});\n    if req_status_{k} == \"failed\" {{ failed_count += 1; }}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for (k, c) in proc.ensures.iter().enumerate() {
        out.push_str(&format!(
            "    let mut status_{k} = \"tested\";\n    let mut reason_{k}: Option<&str> = None;\n"
        ));
        out.push_str(&format!(
            "    if failed_{k} && shrunk_{k}.is_some() {{ status_{k} = \"failed\"; }} else if accepted == 0 {{ status_{k} = \"failed\"; reason_{k} = Some(\"no_accepted_samples\"); }} else if accepted < {}u64 {{ status_{k} = \"unknown\"; reason_{k} = Some(\"under-sampled\"); }}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "    if status_{k} == \"tested\" {{ status_{k} = \"assumed\"; }}\n"
            ));
        }
        let shrunk_pairs: Vec<String> = proc
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    "({}, &s[{}], &{})",
                    double_quote(&p.name),
                    i,
                    rs_desc_lit(&p.node)
                )
            })
            .collect();
        out.push_str(&format!(
            "    let shrunk_json_{k} = shrunk_{k}.as_ref().map(|s| ltvJsonObj(&[{}]));\n",
            shrunk_pairs.join(", ")
        ));
        out.push_str(&format!(
            "    ltvEmitResult({}, \"rs\", status_{k}, {}, attempts_done, accepted, {}, shrunk_json_{k}.as_deref(), witness_json.as_deref(), reason_{k});\n    if status_{k} == \"failed\" {{ failed_count += 1; }}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("    failed_count\n}\n");
    Ok(out)
}

fn sanitize_test_name(file: &str) -> String {
    let mut out = String::from("contracts_");
    for ch in file.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

pub fn render(spec: &HarnessSpec, pkg: &Package) -> Result<String, String> {
    let syntax = RsSyntax;
    let header = format!(
        "// Generated by lt-verify (Tier 1 native property tests).\n// target: rs\n// deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n// seeds: {} attempts\n// source: {}\n",
        spec.attempts, spec.file
    );
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("#![allow(dead_code, unused_variables, unused_mut, unused_assignments, unused_parens, non_snake_case, non_camel_case_types, unreachable_patterns, unused_imports, unpredictable_function_pointer_comparisons, clippy::all)]\n");
    body.push_str(LIB);
    body.push_str("fn ltv_enum_order(name: &str, tag: &str) -> i32 {\n    match (name, tag) {\n");
    for (name, tags) in enum_order_table(spec, pkg) {
        for (idx, tag) in tags.iter().enumerate() {
            body.push_str(&format!(
                "        ({}, {}) => {},\n",
                double_quote(&name),
                double_quote(tag),
                idx
            ));
        }
    }
    body.push_str("        _ => -1,\n    }\n}\n");
    for (idx, proc) in spec.procs.iter().enumerate() {
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx)?);
    }
    body.push_str("fn ltvDumpCandidates(n: usize) -> bool {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("    let mut rng = LtvRng::new({});\n", first.seed));
        let descs = if first.params.is_empty() {
            "Vec::new()".to_string()
        } else {
            format!(
                "vec![{}]",
                first
                    .params
                    .iter()
                    .map(|p| rs_desc_lit(&p.node))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        body.push_str(&format!("    let descs: Vec<LtvDesc> = {};\n", descs));
        body.push_str("    for _ in 0..n {\n        let mut args: Vec<LVal> = Vec::new();\n        for d in &descs { args.push(ltvGen(&mut rng, d)); }\n");
        body.push_str(
            "        println!(\"LT_VERIFY_CANDIDATE {}\", ltvJsonArr(&args, &descs));\n    }\n    true\n",
        );
    } else {
        body.push_str("    let _ = n; false\n");
    }
    body.push_str("}\nfn ltvRunAll() -> u64 {\n");
    body.push_str("    if let Ok(dump) = std::env::var(\"LT_VERIFY_DUMP_CANDIDATES\") {\n        if let Ok(n) = dump.parse::<usize>() {\n            if ltvDumpCandidates(n) { return 0; }\n        }\n    }\n");
    body.push_str("    let mut failed = 0u64;\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("    failed += ltvObligation_{}();\n", idx));
    }
    body.push_str("    failed\n}\n");
    body.push_str(&format!(
        "#[test]\nfn {}() {{\n    assert_eq!(ltvRunAll(), 0, \"failed obligations for target rs\");\n}}\n",
        sanitize_test_name(&spec.file)
    ));
    Ok(body)
}
