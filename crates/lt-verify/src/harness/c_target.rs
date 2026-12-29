use super::*;

struct CSyntax;

impl Syntax for CSyntax {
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
        format!("({} ? ({}) : ltvBool(false))", l, r)
    }
    fn or_expr(&self, l: &str, r: &str) -> String {
        format!("({} ? ltvBool(true) : ({}))", l, r)
    }
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String {
        format!("({} ? ({}) : ({}))", c, t, f)
    }
}

const LIB: &str = r#"
typedef __int128 ltv_i128;
typedef unsigned __int128 ltv_u128;

typedef struct {
    int k;
    ltv_i128 n;
    bool b;
    char s[256];
} LVal;

#define LTV_K_INT 0
#define LTV_K_BOOL 1
#define LTV_K_STR 2
#define LTV_K_UNIT 3

static ltv_i128 ltvParseI128(const char *s) {
    bool neg = false;
    if (*s == '-') { neg = true; s++; }
    else if (*s == '+') { s++; }
    ltv_u128 acc = 0;
    while (*s) {
        if (*s >= '0' && *s <= '9') {
            acc = acc * 10 + (ltv_u128)(*s - '0');
        }
        s++;
    }
    if (neg) return -(ltv_i128)acc;
    return (ltv_i128)acc;
}
static void ltvFormatI128(ltv_i128 v, char *buf, size_t cap) {
    char tmp[64];
    int i = 0;
    ltv_u128 mag;
    bool neg = v < 0;
    if (neg) mag = (ltv_u128)(-(v + 1)) + 1;
    else mag = (ltv_u128)v;
    if (mag == 0) tmp[i++] = '0';
    while (mag > 0) {
        tmp[i++] = (char)('0' + (int)(mag % 10));
        mag /= 10;
    }
    size_t j = 0;
    if (cap == 0) return;
    if (neg && j + 1 < cap) buf[j++] = '-';
    while (i > 0 && j + 1 < cap) buf[j++] = tmp[--i];
    buf[j] = '\0';
}
static LVal ltvIntN(ltv_i128 n) {
    LVal v;
    memset(&v, 0, sizeof(v));
    v.k = LTV_K_INT;
    v.n = n;
    return v;
}
static LVal ltvIntS(const char *s) {
    return ltvIntN(ltvParseI128(s));
}
static LVal ltvBool(bool b) {
    LVal v;
    memset(&v, 0, sizeof(v));
    v.k = LTV_K_BOOL;
    v.b = b;
    return v;
}
static LVal ltvStr(const char *s) {
    LVal v;
    memset(&v, 0, sizeof(v));
    v.k = LTV_K_STR;
    if (s == NULL) s = "";
    snprintf(v.s, sizeof(v.s), "%s", s);
    return v;
}
static LVal ltvUnit(void) {
    LVal v;
    memset(&v, 0, sizeof(v));
    v.k = LTV_K_UNIT;
    return v;
}
static ltv_i128 ltvNum(LVal v) {
    if (v.k != LTV_K_INT) {
        fprintf(stderr, "expected int LVal\n");
        exit(2);
    }
    return v.n;
}
static bool ltvTruth(LVal v) {
    if (v.k != LTV_K_BOOL) {
        fprintf(stderr, "expected bool LVal\n");
        exit(2);
    }
    return v.b;
}
static const char *ltvStrVal(const LVal *v) {
    if (v->k != LTV_K_STR) {
        fprintf(stderr, "expected str LVal\n");
        exit(2);
    }
    return v->s;
}
static LVal ltvLen(LVal v) {
    if (v.k == LTV_K_STR) {
        size_t n = 0;
        const unsigned char *p = (const unsigned char *)v.s;
        while (*p) {
            if ((*p & 0xC0) != 0x80) n++;
            p++;
        }
        return ltvIntN((ltv_i128)n);
    }
    fprintf(stderr, "len unsupported on this value\n");
    exit(2);
}
static LVal ltvEq(LVal a, LVal b) {
    if (a.k != b.k) return ltvBool(false);
    switch (a.k) {
        case LTV_K_INT: return ltvBool(a.n == b.n);
        case LTV_K_BOOL: return ltvBool(a.b == b.b);
        case LTV_K_STR: return ltvBool(strcmp(a.s, b.s) == 0);
        default: return ltvBool(true);
    }
}
static LVal ltvNot(LVal a);
static LVal ltvNe(LVal a, LVal b) { return ltvNot(ltvEq(a, b)); }
static int64_t ltvCmp(LVal a, LVal b) {
    if (a.k == LTV_K_INT && b.k == LTV_K_INT) {
        return a.n < b.n ? -1 : (a.n > b.n ? 1 : 0);
    }
    if (a.k == LTV_K_STR && b.k == LTV_K_STR) {
        int c = strcmp(a.s, b.s);
        return c < 0 ? -1 : (c > 0 ? 1 : 0);
    }
    if (a.k == LTV_K_BOOL && b.k == LTV_K_BOOL) {
        return a.b == b.b ? 0 : (a.b ? 1 : -1);
    }
    return 0;
}
static LVal ltvLt(LVal a, LVal b) { return ltvBool(ltvCmp(a, b) < 0); }
static LVal ltvLe(LVal a, LVal b) { return ltvBool(ltvCmp(a, b) <= 0); }
static LVal ltvGt(LVal a, LVal b) { return ltvBool(ltvCmp(a, b) > 0); }
static LVal ltvGe(LVal a, LVal b) { return ltvBool(ltvCmp(a, b) >= 0); }
static LVal ltvAdd(LVal a, LVal b) { return ltvIntN(ltvNum(a) + ltvNum(b)); }
static LVal ltvSub(LVal a, LVal b) { return ltvIntN(ltvNum(a) - ltvNum(b)); }
static LVal ltvMul(LVal a, LVal b) { return ltvIntN(ltvNum(a) * ltvNum(b)); }
static LVal ltvDiv(LVal a, LVal b) {
    ltv_i128 x = ltvNum(a), y = ltvNum(b);
    if (y == 0) { fprintf(stderr, "division by zero\n"); exit(2); }
    return ltvIntN(x / y);
}
static LVal ltvRem(LVal a, LVal b) {
    ltv_i128 x = ltvNum(a), y = ltvNum(b);
    if (y == 0) { fprintf(stderr, "division by zero\n"); exit(2); }
    return ltvIntN(x % y);
}
static LVal ltvNeg(LVal a) { return ltvIntN(-ltvNum(a)); }
static LVal ltvNot(LVal a) { return ltvBool(!ltvTruth(a)); }

typedef struct { uint32_t a; } LtvRng;
static LtvRng ltvNewRng(uint32_t seed) { LtvRng r; r.a = seed; return r; }
static double ltvNext(LtvRng *r) {
    r->a = r->a + UINT32_C(0x6d2b79f5);
    uint32_t t = r->a;
    t = (t ^ (t >> 15)) * (t | UINT32_C(1));
    t = t ^ (t + ((t ^ (t >> 7)) * (t | UINT32_C(61))));
    return (double)(t ^ (t >> 14)) / 4294967296.0;
}

typedef struct {
    int kind; /* 0 num, 1 bool, 2 str, 3 unit */
    ltv_i128 edges[16];
    int edge_count;
    bool special;
    bool unsigned_;
    ltv_i128 min;
    ltv_i128 max;
} LtvDesc;

static LVal ltvPickVal(LtvRng *r, const LVal *xs, int n) {
    int idx = (int)(ltvNext(r) * (double)n);
    if (idx >= n) idx = n - 1;
    return xs[idx];
}
static const char *ltvPickStr(LtvRng *r, const char *const *xs, int n) {
    int idx = (int)(ltvNext(r) * (double)n);
    if (idx >= n) idx = n - 1;
    return xs[idx];
}
static LVal ltvGen(LtvRng *r, LtvDesc d) {
    if (d.kind == 0) {
        if (ltvNext(r) < 0.55) {
            LVal edges[16];
            int i;
            for (i = 0; i < d.edge_count; i++) edges[i] = ltvIntN(d.edges[i]);
            return ltvPickVal(r, edges, d.edge_count > 0 ? d.edge_count : 1);
        }
        ltv_i128 v = (ltv_i128)(ltvNext(r) * 21.0) - 10;
        if (d.unsigned_) {
            if (v < 0) v = -v;
        } else if (!d.special) {
            if (v < d.min) v = d.min;
            if (v > d.max) v = d.max;
        }
        return ltvIntN(v);
    }
    if (d.kind == 1) return ltvBool(ltvNext(r) < 0.5);
    if (d.kind == 2) {
        static const char *opts[] = {"", "a", "ab", "abc", "hello"};
        return ltvStr(ltvPickStr(r, opts, 5));
    }
    return ltvUnit();
}

typedef struct { LVal items[8]; int len; } LValList;
static void ltvListAdd(LValList *out, LVal v) {
    int i;
    for (i = 0; i < out->len; i++) {
        if (ltvEq(out->items[i], v).b) return;
    }
    if (out->len < 8) out->items[out->len++] = v;
}
static LValList ltvShrinkValue(LVal v, LtvDesc d) {
    LValList out;
    out.len = 0;
    if (d.kind == 0) {
        ltv_i128 n = ltvNum(v);
        ltv_i128 cand[4];
        int nc = 0;
        if (0 != n) cand[nc++] = 0;
        if (d.unsigned_) {
            if (n > 1) { cand[nc++] = n / 2; cand[nc++] = n - 1; }
        } else {
            if (n != 1 && n != -1) cand[nc++] = n / 2;
            if (n > 1 || n < -1) cand[nc++] = n > 0 ? n - 1 : n + 1;
        }
        int i;
        for (i = 0; i < nc; i++) {
            ltv_i128 x = cand[i];
            if (x == n) continue;
            if (d.unsigned_ && x < 0) continue;
            if (!d.special && (x < d.min || x > d.max)) continue;
            ltvListAdd(&out, ltvIntN(x));
        }
    } else if (d.kind == 1) {
        if (v.k == LTV_K_BOOL && v.b) ltvListAdd(&out, ltvBool(false));
    } else if (d.kind == 2) {
        if (v.k == LTV_K_STR && v.s[0] != '\0') {
            ltvListAdd(&out, ltvStr(""));
            size_t len = strlen(v.s);
            if (len > 1) {
                char trunc[256];
                memcpy(trunc, v.s, len - 1);
                trunc[len - 1] = '\0';
                ltvListAdd(&out, ltvStr(trunc));
            }
        }
    }
    return out;
}

static void ltvBufAppend(char *out, size_t cap, size_t *len, const char *s) {
    size_t n = strlen(s);
    if (*len + n >= cap) n = cap > *len ? cap - *len - 1 : 0;
    memcpy(out + *len, s, n);
    *len += n;
    out[*len] = '\0';
}
static void ltvJsonQuote(char *out, size_t cap, size_t *len, const char *s) {
    const char *p;
    ltvBufAppend(out, cap, len, "\"");
    for (p = s; *p; p++) {
        char tmp[8];
        unsigned char c = (unsigned char)*p;
        if (c == '"') ltvBufAppend(out, cap, len, "\\\"");
        else if (c == '\\') ltvBufAppend(out, cap, len, "\\\\");
        else if (c == '\n') ltvBufAppend(out, cap, len, "\\n");
        else if (c == '\r') ltvBufAppend(out, cap, len, "\\r");
        else if (c == '\t') ltvBufAppend(out, cap, len, "\\t");
        else if (c < 0x20) {
            snprintf(tmp, sizeof(tmp), "\\u%04x", (unsigned)c);
            ltvBufAppend(out, cap, len, tmp);
        } else {
            char one[2];
            one[0] = (char)c;
            one[1] = '\0';
            ltvBufAppend(out, cap, len, one);
        }
    }
    ltvBufAppend(out, cap, len, "\"");
}
static void ltvJsonVal(LVal v, char *out, size_t cap) {
    size_t len = 0;
    out[0] = '\0';
    if (v.k == LTV_K_INT) {
        char num[64];
        ltvFormatI128(v.n, num, sizeof(num));
        ltvJsonQuote(out, cap, &len, num);
    } else if (v.k == LTV_K_BOOL) {
        ltvBufAppend(out, cap, &len, v.b ? "true" : "false");
    } else if (v.k == LTV_K_STR) {
        ltvJsonQuote(out, cap, &len, v.s);
    } else {
        ltvBufAppend(out, cap, &len, "null");
    }
}
static void ltvJsonObjN(const char *const *names, const LVal *vals, int n, char *out, size_t cap) {
    size_t len = 0;
    int i;
    out[0] = '\0';
    ltvBufAppend(out, cap, &len, "{");
    for (i = 0; i < n; i++) {
        char valbuf[512];
        if (i > 0) ltvBufAppend(out, cap, &len, ",");
        ltvJsonQuote(out, cap, &len, names[i]);
        ltvBufAppend(out, cap, &len, ":");
        ltvJsonVal(vals[i], valbuf, sizeof(valbuf));
        ltvBufAppend(out, cap, &len, valbuf);
    }
    ltvBufAppend(out, cap, &len, "}");
}
static void ltvPrintJsonStr(const char *s) {
    char buf[1024];
    size_t len = 0;
    buf[0] = '\0';
    ltvJsonQuote(buf, sizeof(buf), &len, s);
    fputs(buf, stdout);
}
static void ltvEmitResult(const char *id, const char *status, int64_t seed, int64_t attempts, int64_t accepted, int64_t minAcc, const char *shrunk, bool hasShrunk, const char *witness, bool hasWitness, const char *reason, bool hasReason) {
    fputs("LT_VERIFY_RESULT {", stdout);
    fputs("\"obligation_id\":", stdout); ltvPrintJsonStr(id);
    fputs(",\"target\":", stdout); ltvPrintJsonStr("c");
    fputs(",\"status\":", stdout); ltvPrintJsonStr(status);
    printf(",\"seed\":%lld,\"attempts\":%lld,\"accepted\":%lld,\"min_accepted\":%lld",
        (long long)seed, (long long)attempts, (long long)accepted, (long long)minAcc);
    if (hasShrunk) {
        fputs(",\"shrunk_input\":", stdout);
        fputs(shrunk, stdout);
    }
    if (hasWitness) {
        fputs(",\"witness_input\":", stdout);
        fputs(witness, stdout);
    }
    if (hasReason) {
        fputs(",\"reason\":", stdout);
        ltvPrintJsonStr(reason);
    }
    fputs("}\n", stdout);
}
static int64_t ltvFailedCount = 0;
"#;

fn c_i128_lit(v: i128) -> String {
    if v < 0 {
        format!("(-((ltv_i128){}ULL))", v.unsigned_abs())
    } else {
        format!("((ltv_i128){}ULL)", v as u128)
    }
}

fn desc_lit(d: &Desc) -> String {
    match d {
        Desc::Num {
            edges,
            special,
            unsigned,
            min,
            max,
        } => {
            let edge_count = edges.len();
            let edges = edges
                .iter()
                .map(|e| c_i128_lit(*e))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "(LtvDesc){{ .kind = 0, .edges = {{{}}}, .edge_count = {}, .special = {}, .unsigned_ = {}, .min = {}, .max = {} }}",
                edges,
                edge_count,
                if *special { "true" } else { "false" },
                if *unsigned { "true" } else { "false" },
                c_i128_lit(*min),
                c_i128_lit(*max)
            )
        }
        Desc::Bool => "(LtvDesc){ .kind = 1 }".to_string(),
        Desc::Str => "(LtvDesc){ .kind = 2 }".to_string(),
        Desc::Unit => "(LtvDesc){ .kind = 3 }".to_string(),
    }
}

fn c_type(ft: IntType) -> &'static str {
    match ft {
        IntType::U8 => "uint8_t",
        IntType::U16 => "uint16_t",
        IntType::U32 => "uint32_t",
        IntType::U64 => "uint64_t",
        IntType::I8 => "int8_t",
        IntType::I16 => "int16_t",
        IntType::I32 => "int32_t",
        IntType::I64 => "int64_t",
        _ => "int64_t",
    }
}

fn to_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(ft)) => format!("({})(ltvNum({}))", c_type(ft), expr),
        Some(ScalarKind::Int) => format!("(int64_t)(ltvNum({}))", expr),
        Some(ScalarKind::Bool) => format!("ltvTruth({})", expr),
        Some(ScalarKind::Str) => {
            if ty == "Utf8" {
                format!("lt_utf8_from_cstr(ltvStrVal(&{}))", expr)
            } else {
                format!("ltvStrVal(&{})", expr)
            }
        }
        _ => "0".to_string(),
    }
}

fn from_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => {
            format!("ltvIntN((ltv_i128)({}))", expr)
        }
        Some(ScalarKind::Bool) => format!("ltvBool({})", expr),
        Some(ScalarKind::Str) => {
            if ty == "Utf8" {
                format!("ltvStr(lt_utf8_to_cstr({}))", expr)
            } else {
                format!("ltvStr({})", expr)
            }
        }
        _ => "ltvUnit()".to_string(),
    }
}

fn render_proc(
    syntax: &CSyntax,
    spec: &HarnessSpec,
    proc: &ProcSpec,
    pkg: &Package,
    idx: usize,
    c_sym: &str,
) -> Result<String, String> {
    let mut out = String::new();
    let mut bindings = BTreeMap::new();
    for (i, p) in proc.params.iter().enumerate() {
        bindings.insert(p.name.clone(), format!("a{}", i));
    }
    let mut ensure_bindings = bindings.clone();
    ensure_bindings.insert("out".to_string(), "outv".to_string());

    out.push_str(&format!(
        "static void ltvRun_{}(const LVal *args, bool *okOut, bool *reqOut) {{\n",
        idx
    ));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("    LVal a{} = args[{}];\n", i, i));
    }
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "    if (!ltvTruth({})) {{ *okOut = true; *reqOut = false; return; }}\n",
                code
            ));
        }
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if (!ltvTruth({})) {{ *okOut = true; *reqOut = false; return; }}\n",
            code
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        arg_exprs.push(to_target(&p.base_type, &format!("a{}", i)));
    }
    let call = format!("{}({})", c_sym, arg_exprs.join(", "));
    let is_unit = proc.ret_type.as_deref() == Some("Unit");
    if is_unit {
        out.push_str(&format!("    {};\n    LVal outv = ltvUnit();\n", call));
    } else {
        let ret_ty = proc.ret_type.as_deref().unwrap_or("Unit");
        let decl_ty = match scalar_kind(ret_ty) {
            Some(ScalarKind::Fixed(ft)) => c_type(ft),
            Some(ScalarKind::Int) => "int64_t",
            Some(ScalarKind::Bool) => "bool",
            Some(ScalarKind::Str) if ret_ty == "Utf8" => "lt_utf8",
            Some(ScalarKind::Str) => "const char *",
            _ => "int64_t",
        };
        out.push_str(&format!("    {} tmp_res = {};\n", decl_ty, call));
        out.push_str(&format!(
            "    LVal outv = {};\n",
            from_target(ret_ty, "tmp_res")
        ));
    }
    out.push_str("    (void)outv;\n");
    if proc.ensures.is_empty() {
        out.push_str("    *okOut = true; *reqOut = true;\n}\n");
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
        out.push_str(&format!("    *okOut = {}; *reqOut = true;\n}}\n", expr));
    }

    let n = proc.params.len();
    let slots = n.max(1);
    out.push_str(&format!(
        "static void ltvShrink_{}(const LVal *args, LVal *out, int n) {{\n",
        idx
    ));
    // need array size n compile-time? use VLA? use fixed max args based on proc
    // n is known caller but use VLA for C11:
    out.push_str(&format!(
        "    LVal best[{}];\n    LVal trial[{}];\n    if (n > 0) memcpy(best, args, sizeof(LVal) * (size_t)n);\n",
        slots, slots
    ));
    out.push_str("    LtvDesc descs[] = {");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if proc.params.is_empty() {
        out.push_str("(LtvDesc){ .kind = 3 }");
    }
    out.push_str("};\n");
    out.push_str("    for (int iter = 0; iter < 50; iter++) {\n        bool improved = false;\n        for (int i = 0; i < n; i++) {\n");
    out.push_str("            LValList cands = ltvShrinkValue(best[i], descs[i]);\n            for (int ci = 0; ci < cands.len; ci++) {\n");
    out.push_str("                memcpy(trial, best, sizeof(LVal) * n);\n                trial[i] = cands.items[ci];\n");
    out.push_str(&format!(
        "                bool ok, req;\n                ltvRun_{}(trial, &ok, &req);\n",
        idx
    ));
    out.push_str("                if (req && !ok) {\n                    memcpy(best, trial, sizeof(LVal) * n);\n                    improved = true;\n                    break;\n                }\n");
    out.push_str("            }\n            if (improved) break;\n        }\n        if (!improved) break;\n    }\n");
    out.push_str("    if (n > 0) memcpy(out, best, sizeof(LVal) * (size_t)n);\n}\n");

    out.push_str(&format!("static void ltvObligation_{}() {{\n", idx));
    out.push_str(&format!(
        "    LtvRng rng = ltvNewRng(UINT32_C({}));\n",
        proc.seed
    ));
    out.push_str("    LtvDesc descs[] = {");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if proc.params.is_empty() {
        out.push_str("(LtvDesc){ .kind = 3 }");
    }
    out.push_str("};\n");
    out.push_str(&format!(
        "    int n = {};\n    (void)n;\n    LVal args[{}];\n    LVal first[{}];\n    LVal shrunk[{}];\n    bool hasFirst = false;\n    bool hasShrunk = false;\n",
        n, slots, slots, slots
    ));
    out.push_str("    int64_t accepted = 0, attemptsDone = 0;\n    bool failed = false;\n");
    out.push_str(&format!(
        "    for (int64_t attempt = 0; attempt < {}; attempt++) {{\n",
        spec.attempts
    ));
    out.push_str("        attemptsDone += 1;\n");
    out.push_str("        for (int i = 0; i < n; i++) args[i] = ltvGen(&rng, descs[i]);\n");
    out.push_str(&format!(
        "        bool ok, req;\n        ltvRun_{}(args, &ok, &req);\n",
        idx
    ));
    out.push_str("        if (!req) continue;\n        accepted += 1;\n");
    out.push_str(
        "        if (!hasFirst) { if (n > 0) memcpy(first, args, sizeof(LVal) * (size_t)n); hasFirst = true; }\n",
    );
    out.push_str(&format!("        if (!ok) {{ failed = true; ltvShrink_{}(args, shrunk, n); hasShrunk = true; break; }}\n", idx));
    out.push_str("    }\n");
    out.push_str("    const char *status = \"tested\";\n    const char *reason = \"\";\n    bool hasReason = false;\n");
    out.push_str(&format!(
        "    if (failed && hasShrunk) {{ status = \"failed\"; }} else if (accepted == 0) {{ status = \"failed\"; reason = \"no_accepted_samples\"; hasReason = true; }} else if (accepted < {}) {{ status = \"unknown\"; reason = \"under-sampled\"; hasReason = true; }}\n",
        spec.min_accepted
    ));
    out.push_str("    const char *reqStatus = \"tested\";\n    const char *reqReason = \"\";\n    bool reqHasReason = false;\n");
    out.push_str(&format!(
        "    if (accepted == 0) {{ reqStatus = \"failed\"; reqReason = \"no_accepted_samples\"; reqHasReason = true; }} else if (accepted < {}) {{ reqStatus = \"unknown\"; reqReason = \"under-sampled\"; reqHasReason = true; }}\n",
        spec.min_accepted
    ));
    if proc.assumption_count > 0 {
        out.push_str("    if (strcmp(status, \"tested\") == 0) status = \"assumed\";\n");
        out.push_str("    if (strcmp(reqStatus, \"tested\") == 0) reqStatus = \"assumed\";\n");
    }
    let names: Vec<String> = proc.params.iter().map(|p| double_quote(&p.name)).collect();
    out.push_str(&format!(
        "    const char *names[] = {{{}}};\n",
        if names.is_empty() {
            "NULL".to_string()
        } else {
            names.join(", ")
        }
    ));
    out.push_str("    char shrunkJson[4096] = \"{}\";\n    if (hasShrunk && n > 0) ltvJsonObjN(names, shrunk, n, shrunkJson, sizeof(shrunkJson));\n");
    if proc.api {
        out.push_str("    char witnessJson[4096] = \"{}\";\n    bool hasWitness = false;\n    if (hasFirst) { if (n > 0) ltvJsonObjN(names, first, n, witnessJson, sizeof(witnessJson)); hasWitness = true; }\n");
    } else {
        out.push_str("    char witnessJson[1] = \"\";\n    bool hasWitness = false;\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "    ltvEmitResult({}, reqStatus, {}, attemptsDone, accepted, {}, \"\", false, witnessJson, hasWitness, reqReason, reqHasReason);\n    if (strcmp(reqStatus, \"failed\") == 0) ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "    ltvEmitResult({}, status, {}, attemptsDone, accepted, {}, shrunkJson, hasShrunk, witnessJson, hasWitness, reason, hasReason);\n    if (strcmp(status, \"failed\") == 0) ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

pub fn render(spec: &HarnessSpec, pkg: &Package) -> Result<String, String> {
    let syntax = CSyntax;
    // Build C function symbols for each proc.
    let header = format!(
        "/* Generated by lt-verify (Tier 1 native property tests).\n * target: c\n * deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n * seeds: {} attempts\n * source: {}\n */\n",
        spec.attempts, spec.file
    );
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("#define _POSIX_C_SOURCE 200809L\n#include <stdbool.h>\n#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include \"lt_api.h\"\n\n");
    body.push_str(LIB);
    let mut c_syms = Vec::new();
    for (idx, proc) in spec.procs.iter().enumerate() {
        // target_symbol already is C symbol from lt_emit_c::function_base.
        let c_sym = proc.target_symbol.clone();
        c_syms.push(c_sym.clone());
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &c_sym)?);
    }
    body.push_str("static bool ltvDumpCandidates(int n) {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!(
            "    LtvRng rng = ltvNewRng(UINT32_C({}));\n",
            first.seed
        ));
        body.push_str("    LtvDesc descs[] = {");
        body.push_str(
            &first
                .params
                .iter()
                .map(|p| desc_lit(&p.desc))
                .collect::<Vec<_>>()
                .join(", "),
        );
        if first.params.is_empty() {
            body.push_str("(LtvDesc){ .kind = 3 }");
        }
        body.push_str("};\n");
        body.push_str("    int np = ");
        body.push_str(&first.params.len().to_string());
        body.push_str(";\n    for (int k = 0; k < n; k++) {\n        LVal args[16];\n        for (int i = 0; i < np; i++) args[i] = ltvGen(&rng, descs[i]);\n");
        body.push_str("        printf(\"LT_VERIFY_CANDIDATE [\");\n        for (int i = 0; i < np; i++) {\n            char buf[512];\n            if (i > 0) printf(\",\");\n            ltvJsonVal(args[i], buf, sizeof(buf));\n            fputs(buf, stdout);\n        }\n        printf(\"]\\n\");\n    }\n    return true;\n}\n");
    } else {
        body.push_str("    (void)n; return false;\n}\n");
    }
    body.push_str("static void ltvRunAll(void) {\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("    ltvObligation_{}();\n", idx));
    }
    body.push_str("}\n");
    body.push_str("int main(void) {\n    const char *dump = getenv(\"LT_VERIFY_DUMP_CANDIDATES\");\n    if (dump != NULL && dump[0] != '\\0') {\n        if (ltvDumpCandidates(atoi(dump))) return 0;\n    }\n    ltvRunAll();\n    return ltvFailedCount > 0 ? 1 : 0;\n}\n");
    Ok(body)
}
