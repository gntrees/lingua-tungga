use super::*;

struct RsSyntax;

impl Syntax for RsSyntax {
    fn quote(&self, s: &str) -> String {
        double_quote(s)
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
    Struct { name: String, fields: Vec<(String, LVal)> },
    Variant { name: String, tag: String, payload: Vec<LVal> },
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
fn ltvSome(v: LVal) -> LVal { ltvVariant("Option", "Some", vec![v]) }
fn ltvNone() -> LVal { ltvVariant("Option", "None", Vec::new()) }
fn ltvOk(v: LVal) -> LVal { ltvVariant("Result", "Ok", vec![v]) }
fn ltvErr(v: LVal) -> LVal { ltvVariant("Result", "Err", vec![v]) }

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
    let n = ltvNum(idx).as_i128();
    match v {
        LVal::List(items) => {
            if n < 0 || n as usize >= items.len() {
                panic!("list index out of range");
            }
            items[n as usize].clone()
        }
        LVal::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            if n < 0 || n as usize >= chars.len() {
                panic!("string index out of range");
            }
            ltvStr(chars[n as usize].to_string())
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
fn ltvCmp(a: LVal, b: LVal) -> i128 {
    match (a, b) {
        (LVal::Int(x), LVal::Int(y)) => x.cmp_val(&y),
        (LVal::Str(x), LVal::Str(y)) => {
            if x < y { -1 } else if x > y { 1 } else { 0 }
        }
        (LVal::Bool(x), LVal::Bool(y)) => {
            if x == y { 0 } else if x { 1 } else { -1 }
        }
        _ => 0,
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
    Struct { name: String, fields: Vec<(String, LtvDesc)> },
    Enum { name: String, variants: Vec<(String, Vec<LtvDesc>)> },
}

fn ltvPick<T: Clone>(rng: &mut LtvRng, xs: &[T]) -> T {
    let mut idx = (rng.next() * xs.len() as f64).floor() as usize;
    if idx >= xs.len() { idx = xs.len() - 1; }
    xs[idx].clone()
}
fn ltvGen(rng: &mut LtvRng, d: &LtvDesc) -> LVal {
    match d {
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
            if rng.next() < 0.25 {
                ltvNone()
            } else {
                ltvSome(ltvGen(rng, inner))
            }
        }
        LtvDesc::Result(ok, err) => {
            if rng.next() < 0.6 {
                ltvOk(ltvGen(rng, ok))
            } else {
                ltvErr(ltvGen(rng, err))
            }
        }
        LtvDesc::List(inner) => {
            let n = if rng.next() < 0.25 { 0 } else { (rng.next() * 3.0).floor() as usize + 1 };
            let mut items = Vec::with_capacity(n);
            for _ in 0..n { items.push(ltvGen(rng, inner)); }
            ltvList(items)
        }
        LtvDesc::Struct { name, fields } => {
            let mut out = Vec::with_capacity(fields.len());
            for (fname, fdesc) in fields {
                out.push((fname.clone(), ltvGen(rng, fdesc)));
            }
            LVal::Struct { name: name.clone(), fields: out }
        }
        LtvDesc::Enum { name, variants } => {
            if name == "NumError" && variants.len() == 4 {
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
        LtvDesc::Struct { fields, .. } => {
            if let LVal::Struct { fields: vals, .. } = v {
                let mut parts = Vec::new();
                for i in 0..fields.len().min(vals.len()) {
                    parts.push(format!("{}:{}", ltvJsonQuote(&fields[i].0), ltvJsonVal(&vals[i].1, &fields[i].1)));
                }
                format!("{{{}}}", parts.join(","))
            } else { panic!("expected struct LVal"); }
        }
        LtvDesc::Enum { name, variants } => {
            if let LVal::Variant { tag, payload, .. } = v {
                if payload.is_empty() {
                    ltvJsonQuote(&format!("{}.{}", name, tag))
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
        Desc::Enum { name, variants, .. } => {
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
                double_quote(name),
                variants
            )
        }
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
        Desc::Option(inner) => format!("Option<{}>", rs_ty(inner, root)),
        Desc::Result(ok, err) => format!("Result<{}, {}>", rs_ty(ok, root), rs_ty(err, root)),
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
    }
}

fn collect_nodes(node: &DescNode, nodes: &mut Vec<DescNode>) -> usize {
    if let Some(i) = nodes.iter().position(|n| n == node) {
        return i;
    }
    let id = nodes.len();
    nodes.push(node.clone());
    match &node.desc {
        Desc::Option(inner) | Desc::List(inner) => {
            collect_nodes(inner, nodes);
        }
        Desc::Result(ok, err) => {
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
        Desc::Struct { name, module_name, fields, .. } => {
            let path = rs_type_path(root, module_name, name);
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
        Desc::Enum { name, module_name, variants, .. } => {
            let path = if name == "NumError" || name == "Rounding" {
                format!("{}::lt::{}", root, name)
            } else {
                rs_type_path(root, module_name, name)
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
        Desc::Enum { name, variants, .. } => {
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
                        double_quote(name),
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
                        double_quote(name),
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!("match {x} {{ {arms} }}")
        }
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
        "fn ltvRun_{}(args: &[LVal]) -> (bool, bool) {{\n",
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
                "    if !ltvTruth({}) {{ return (true, false); }}\n",
                code
            ));
        }
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if !ltvTruth({}) {{ return (true, false); }}\n",
            code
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
        out.push_str("    (true, true)\n}\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        let expr = checks
            .iter()
            .map(|c| format!("ltvTruth({})", c))
            .collect::<Vec<_>>()
            .join(" && ");
        out.push_str(&format!("    ({}, true)\n}}\n", expr));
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
        "fn ltvShrink_{}(args: &[LVal]) -> Vec<LVal> {{\n",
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
        "                let (ok, req) = ltvRun_{}(&trial);\n",
        idx
    ));
    out.push_str("                if req && !ok { best = trial; improved = true; break; }\n            }\n            if improved { break; }\n        }\n        if !improved { break; }\n    }\n    best\n}\n");

    out.push_str(&format!("fn ltvObligation_{}() -> u64 {{\n", idx));
    out.push_str(&format!("    let mut rng = LtvRng::new({});\n", proc.seed));
    out.push_str(&format!("    let descs: Vec<LtvDesc> = {};\n", descs_lit));
    out.push_str("    let mut accepted: u64 = 0;\n    let mut attempts_done: u64 = 0;\n    let mut failed = false;\n    let mut shrunk: Option<Vec<LVal>> = None;\n    let mut first: Option<Vec<LVal>> = None;\n");
    out.push_str(&format!("    for _attempt in 0..{}u64 {{\n", spec.attempts));
    out.push_str("        attempts_done += 1;\n        let mut args: Vec<LVal> = Vec::new();\n        for d in &descs { args.push(ltvGen(&mut rng, d)); }\n");
    out.push_str(&format!("        let (ok, req) = ltvRun_{}(&args);\n", idx));
    out.push_str("        if !req { continue; }\n        accepted += 1;\n        if first.is_none() { first = Some(args.clone()); }\n");
    out.push_str(&format!(
        "        if !ok {{ failed = true; shrunk = Some(ltvShrink_{}(&args)); break; }}\n",
        idx
    ));
    out.push_str("    }\n");
    out.push_str("    let mut status = \"tested\";\n    let mut reason: Option<&str> = None;\n");
    out.push_str(&format!("    if failed && shrunk.is_some() {{ status = \"failed\"; }} else if accepted == 0 {{ status = \"failed\"; reason = Some(\"no_accepted_samples\"); }} else if accepted < {}u64 {{ status = \"unknown\"; reason = Some(\"under-sampled\"); }}\n", spec.min_accepted));
    out.push_str(
        "    let mut req_status = \"tested\";\n    let mut req_reason: Option<&str> = None;\n",
    );
    out.push_str(&format!("    if accepted == 0 {{ req_status = \"failed\"; req_reason = Some(\"no_accepted_samples\"); }} else if accepted < {}u64 {{ req_status = \"unknown\"; req_reason = Some(\"under-sampled\"); }}\n", spec.min_accepted));
    if proc.assumption_count > 0 {
        out.push_str("    if status == \"tested\" { status = \"assumed\"; }\n");
        out.push_str("    if req_status == \"tested\" { req_status = \"assumed\"; }\n");
    }
    out.push_str("    let mut failed_count: u64 = 0;\n");
    let param_pairs: Vec<String> = proc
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
    out.push_str(&format!(
        "    let shrunk_json = shrunk.as_ref().map(|s| ltvJsonObj(&[{}]));\n",
        param_pairs.join(", ")
    ));
    if proc.api {
        out.push_str(&format!(
            "    let witness_json = first.as_ref().map(|s| ltvJsonObj(&[{}]));\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("    let witness_json: Option<String> = None;\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "    ltvEmitResult({}, \"rs\", req_status, {}, attempts_done, accepted, {}, None, witness_json.as_deref(), req_reason);\n    if req_status == \"failed\" {{ failed_count += 1; }}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "    ltvEmitResult({}, \"rs\", status, {}, attempts_done, accepted, {}, shrunk_json.as_deref(), witness_json.as_deref(), reason);\n    if status == \"failed\" {{ failed_count += 1; }}\n",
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
    body.push_str("#![allow(dead_code, unused_variables, unused_mut, unused_assignments, unused_parens, non_snake_case, non_camel_case_types, unreachable_patterns, unused_imports, clippy::all)]\n");
    body.push_str(LIB);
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
