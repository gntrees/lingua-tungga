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
    fn list_lit(&self, items: &[String]) -> String {
        if items.is_empty() {
            "ltvListN(NULL, 0)".to_string()
        } else {
            format!(
                "ltvListN((LVal[]){{{}}}, {})",
                items.join(", "),
                items.len()
            )
        }
    }
    fn variant_lit(&self, name: &str, tag: &str, payload: &[String]) -> String {
        if payload.is_empty() {
            format!(
                "ltvVariantN({}, {}, NULL, 0)",
                self.quote(name),
                self.quote(tag)
            )
        } else {
            format!(
                "ltvVariantN({}, {}, (LVal[]){{{}}}, {})",
                self.quote(name),
                self.quote(tag),
                payload.join(", "),
                payload.len()
            )
        }
    }
}

const LIB: &str = r#"
typedef __int128 ltv_i128;
typedef unsigned __int128 ltv_u128;

typedef struct {
    bool neg;
    ltv_u128 mag;
} LtvInt;

static LtvInt ltvIntFromMag(bool neg, ltv_u128 mag) {
    LtvInt out;
    out.neg = neg && mag != 0;
    out.mag = mag;
    return out;
}
static LtvInt ltvIntFromI128(ltv_i128 n) {
    if (n < 0) return ltvIntFromMag(true, (ltv_u128)(-(n + 1)) + 1);
    return ltvIntFromMag(false, (ltv_u128)n);
}
static LtvInt ltvIntFromU128(ltv_u128 n) { return ltvIntFromMag(false, n); }
static ltv_i128 ltvIntAsI128(LtvInt v) {
    if (v.neg) return -(ltv_i128)v.mag;
    return (ltv_i128)v.mag;
}
static ltv_u128 ltvIntAsU128(LtvInt v) { return v.mag; }
static LtvInt ltvIntParse(const char *s) {
    bool neg = false;
    if (*s == '-') { neg = true; s++; }
    else if (*s == '+') { s++; }
    ltv_u128 acc = 0;
    while (*s) {
        if (*s >= '0' && *s <= '9') acc = acc * 10 + (ltv_u128)(*s - '0');
        s++;
    }
    return ltvIntFromMag(neg, acc);
}
static void ltvU128Format(ltv_u128 mag, char *buf, size_t cap) {
    char tmp[64];
    int i = 0;
    if (mag == 0) tmp[i++] = '0';
    while (mag > 0) {
        tmp[i++] = (char)('0' + (int)(mag % 10));
        mag /= 10;
    }
    size_t j = 0;
    while (i > 0 && j + 1 < cap) buf[j++] = tmp[--i];
    if (cap > 0) buf[j] = '\0';
}
static void ltvIntFormat(LtvInt v, char *buf, size_t cap) {
    size_t pos = 0;
    if (v.neg && cap > 1) buf[pos++] = '-';
    ltvU128Format(v.mag, buf + pos, cap > pos ? cap - pos : 0);
}
static int ltvIntCmp(LtvInt a, LtvInt b) {
    if (a.neg != b.neg) return a.neg ? -1 : 1;
    if (a.mag == b.mag) return 0;
    if (a.neg) return a.mag > b.mag ? -1 : 1;
    return a.mag < b.mag ? -1 : 1;
}
static LtvInt ltvIntNeg(LtvInt a) { return ltvIntFromMag(!a.neg, a.mag); }
static LtvInt ltvIntAdd(LtvInt a, LtvInt b) {
    if (a.neg == b.neg) return ltvIntFromMag(a.neg, a.mag + b.mag);
    if (a.mag >= b.mag) return ltvIntFromMag(a.neg, a.mag - b.mag);
    return ltvIntFromMag(b.neg, b.mag - a.mag);
}
static LtvInt ltvIntSub(LtvInt a, LtvInt b) { return ltvIntAdd(a, ltvIntNeg(b)); }
static LtvInt ltvIntMul(LtvInt a, LtvInt b) { return ltvIntFromMag(a.neg != b.neg, a.mag * b.mag); }
static LtvInt ltvIntDiv(LtvInt a, LtvInt b) {
    if (b.mag == 0) { fprintf(stderr, "division by zero\n"); exit(2); }
    return ltvIntFromMag(a.neg != b.neg, a.mag / b.mag);
}
static LtvInt ltvIntRem(LtvInt a, LtvInt b) {
    if (b.mag == 0) { fprintf(stderr, "division by zero\n"); exit(2); }
    return ltvIntFromMag(a.neg, a.mag % b.mag);
}

static ltv_u128 ltvStructBitsU(lt_u128 x) { return ((ltv_u128)x.hi << 64) | (ltv_u128)x.lo; }
static ltv_u128 ltvStructBitsI(lt_i128 x) { return ((ltv_u128)x.hi << 64) | (ltv_u128)x.lo; }
static lt_u128 ltvToU128Val(LtvInt v) {
    ltv_u128 u = ltvIntAsU128(v);
    lt_u128 out;
    out.lo = (uint64_t)u;
    out.hi = (uint64_t)(u >> 64);
    return out;
}
static lt_i128 ltvToI128Val(LtvInt v) {
    ltv_u128 u = (ltv_u128)ltvIntAsI128(v);
    lt_i128 out;
    out.lo = (uint64_t)u;
    out.hi = (uint64_t)(u >> 64);
    return out;
}
static LtvInt ltvFromI128Val(lt_i128 x) {
    ltv_u128 u = ltvStructBitsI(x);
    if (x.hi >> 63) {
        ltv_u128 mag = (~u) + 1;
        return ltvIntFromMag(true, mag);
    }
    return ltvIntFromMag(false, u);
}
static LtvInt ltvFromU128Val(lt_u128 x) { return ltvIntFromMag(false, ltvStructBitsU(x)); }

typedef struct LVal LVal;
typedef struct { LVal *items; int len; int cap; } LValList;
typedef struct { char **names; LVal *vals; int len; int cap; } LValFields;

struct LVal {
    int k;
    LtvInt n;
    bool b;
    char *s;
    LValList items;
    char *name;
    LValFields fields;
    char *tag;
    LValList payload;
};

#define LTV_K_INT 0
#define LTV_K_BOOL 1
#define LTV_K_STR 2
#define LTV_K_UNIT 3
#define LTV_K_LIST 4
#define LTV_K_STRUCT 5
#define LTV_K_VARIANT 6

static char *ltvDup(const char *s) {
    if (s == NULL) s = "";
    size_t n = strlen(s) + 1;
    char *out = (char *)malloc(n);
    if (out == NULL) { fprintf(stderr, "out of memory\n"); exit(2); }
    memcpy(out, s, n);
    return out;
}
static void ltvListAdd(LValList *list, LVal v) {
    if (list->len >= list->cap) {
        int cap = list->cap == 0 ? 4 : list->cap * 2;
        list->items = (LVal *)realloc(list->items, sizeof(LVal) * (size_t)cap);
        if (list->items == NULL) { fprintf(stderr, "out of memory\n"); exit(2); }
        list->cap = cap;
    }
    list->items[list->len++] = v;
}
static void ltvFieldsAdd(LValFields *fields, const char *name, LVal v) {
    if (fields->len >= fields->cap) {
        int cap = fields->cap == 0 ? 4 : fields->cap * 2;
        fields->names = (char **)realloc(fields->names, sizeof(char *) * (size_t)cap);
        fields->vals = (LVal *)realloc(fields->vals, sizeof(LVal) * (size_t)cap);
        if (fields->names == NULL || fields->vals == NULL) { fprintf(stderr, "out of memory\n"); exit(2); }
        fields->cap = cap;
    }
    fields->names[fields->len] = ltvDup(name);
    fields->vals[fields->len] = v;
    fields->len++;
}
static LVal ltvListN(const LVal *items, int n) {
    LVal out;
    memset(&out, 0, sizeof(out));
    out.k = LTV_K_LIST;
    for (int i = 0; i < n; i++) ltvListAdd(&out.items, items[i]);
    return out;
}
static LVal ltvIntV(LtvInt n) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_INT; v.n = n; return v;
}
static LVal ltvIntN(ltv_i128 n) { return ltvIntV(ltvIntFromI128(n)); }
static LVal ltvIntU(ltv_u128 n) { return ltvIntV(ltvIntFromU128(n)); }
static LVal ltvIntS(const char *s) { return ltvIntV(ltvIntParse(s)); }
static LVal ltvBool(bool b) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_BOOL; v.b = b; return v;
}
static LVal ltvStr(const char *s) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_STR; v.s = ltvDup(s); return v;
}
static LVal ltvUnit(void) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_UNIT; return v;
}
static LVal ltvList(void) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_LIST; return v;
}
static LVal ltvStruct(const char *name) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_STRUCT; v.name = ltvDup(name); return v;
}
static LVal ltvVariant(const char *name, const char *tag) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_VARIANT; v.name = ltvDup(name); v.tag = ltvDup(tag); return v;
}
static LVal ltvVariantN(const char *name, const char *tag, const LVal *payload, int n) {
    LVal v = ltvVariant(name, tag);
    for (int i = 0; i < n; i++) ltvListAdd(&v.payload, payload[i]);
    return v;
}
static LVal ltvSome(LVal x) { LVal v = ltvVariant("Option", "Some"); ltvListAdd(&v.payload, x); return v; }
static LVal ltvNone(void) { return ltvVariant("Option", "None"); }
static LVal ltvOk(LVal x) { LVal v = ltvVariant("Result", "Ok"); ltvListAdd(&v.payload, x); return v; }
static LVal ltvErr(LVal x) { LVal v = ltvVariant("Result", "Err"); ltvListAdd(&v.payload, x); return v; }

static LtvInt ltvNum(LVal v) {
    if (v.k != LTV_K_INT) { fprintf(stderr, "expected int LVal\n"); exit(2); }
    return v.n;
}
static bool ltvTruth(LVal v) {
    if (v.k != LTV_K_BOOL) { fprintf(stderr, "expected bool LVal\n"); exit(2); }
    return v.b;
}
static const char *ltvStrVal(const LVal *v) {
    if (v->k != LTV_K_STR) { fprintf(stderr, "expected str LVal\n"); exit(2); }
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
    if (v.k == LTV_K_LIST) return ltvIntN((ltv_i128)v.items.len);
    fprintf(stderr, "len unsupported on this value\n"); exit(2);
}
static LVal ltvField(LVal v, const char *name) {
    if (v.k == LTV_K_STRUCT) {
        for (int i = 0; i < v.fields.len; i++) {
            if (strcmp(v.fields.names[i], name) == 0) return v.fields.vals[i];
        }
    }
    fprintf(stderr, "field unsupported on this value: %s\n", name); exit(2);
}
static LVal ltvIndex(LVal v, LVal idx) {
    LtvInt raw = ltvNum(idx);
    if (raw.neg) return ltvNone();
    if (v.k == LTV_K_LIST) {
        if (raw.mag >= (ltv_u128)v.items.len) return ltvNone();
        return ltvSome(v.items.items[(size_t)raw.mag]);
    }
    if (v.k == LTV_K_STR) {
        const unsigned char *p = (const unsigned char *)v.s;
        ltv_u128 count = 0;
        while (*p) {
            if (count == raw.mag) {
                const unsigned char *start = p;
                p++;
                while ((*p & 0xC0) == 0x80) p++;
                size_t len = (size_t)(p - start);
                char buf[8];
                if (len >= sizeof(buf)) len = sizeof(buf) - 1;
                memcpy(buf, start, len);
                buf[len] = '\0';
                return ltvSome(ltvStr(buf));
            }
            p++;
            while ((*p & 0xC0) == 0x80) p++;
            count++;
        }
        return ltvNone();
    }
    fprintf(stderr, "index unsupported on this value\n"); exit(2);
}
static bool ltvEqRaw(const LVal *a, const LVal *b) {
    if (a->k != b->k) return false;
    switch (a->k) {
        case LTV_K_INT: return ltvIntCmp(a->n, b->n) == 0;
        case LTV_K_BOOL: return a->b == b->b;
        case LTV_K_STR: return strcmp(a->s, b->s) == 0;
        case LTV_K_UNIT: return true;
        case LTV_K_LIST:
            if (a->items.len != b->items.len) return false;
            for (int i = 0; i < a->items.len; i++)
                if (!ltvEqRaw(&a->items.items[i], &b->items.items[i])) return false;
            return true;
        case LTV_K_STRUCT:
            if (strcmp(a->name, b->name) != 0 || a->fields.len != b->fields.len) return false;
            for (int i = 0; i < a->fields.len; i++)
                if (strcmp(a->fields.names[i], b->fields.names[i]) != 0 ||
                    !ltvEqRaw(&a->fields.vals[i], &b->fields.vals[i])) return false;
            return true;
        default:
            if (strcmp(a->name, b->name) != 0 || strcmp(a->tag, b->tag) != 0 ||
                a->payload.len != b->payload.len) return false;
            for (int i = 0; i < a->payload.len; i++)
                if (!ltvEqRaw(&a->payload.items[i], &b->payload.items[i])) return false;
            return true;
    }
}
static LVal ltvEq(LVal a, LVal b) { return ltvBool(ltvEqRaw(&a, &b)); }
static LVal ltvNot(LVal a) { return ltvBool(!ltvTruth(a)); }
static LVal ltvNe(LVal a, LVal b) { return ltvNot(ltvEq(a, b)); }
static int64_t ltvCmp(LVal a, LVal b) {
    if (a.k == LTV_K_INT && b.k == LTV_K_INT) return (int64_t)ltvIntCmp(a.n, b.n);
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
static LVal ltvAdd(LVal a, LVal b) { return ltvIntV(ltvIntAdd(ltvNum(a), ltvNum(b))); }
static LVal ltvSub(LVal a, LVal b) { return ltvIntV(ltvIntSub(ltvNum(a), ltvNum(b))); }
static LVal ltvMul(LVal a, LVal b) { return ltvIntV(ltvIntMul(ltvNum(a), ltvNum(b))); }
static LVal ltvDiv(LVal a, LVal b) { return ltvIntV(ltvIntDiv(ltvNum(a), ltvNum(b))); }
static LVal ltvRem(LVal a, LVal b) { return ltvIntV(ltvIntRem(ltvNum(a), ltvNum(b))); }
static LVal ltvNeg(LVal a) { return ltvIntV(ltvIntNeg(ltvNum(a))); }

typedef struct { uint32_t a; } LtvRng;
static LtvRng ltvNewRng(uint32_t seed) { LtvRng r; r.a = seed; return r; }
static double ltvNext(LtvRng *r) {
    r->a = r->a + UINT32_C(0x6d2b79f5);
    uint32_t t = r->a;
    t = (t ^ (t >> 15)) * (t | UINT32_C(1));
    t = t ^ (t + ((t ^ (t >> 7)) * (t | UINT32_C(61))));
    return (double)(t ^ (t >> 14)) / 4294967296.0;
}

typedef struct LtvDesc LtvDesc;
typedef struct { const char *name; const LtvDesc *desc; } LtvFieldDesc;
typedef struct { const char *name; const LtvDesc *const *payload; int payload_count; } LtvVariantDesc;
struct LtvDesc {
    int kind; /* 0 num, 1 bool, 2 str, 3 unit, 4 option, 5 result, 6 list, 7 struct, 8 enum */
    ltv_i128 edges[16];
    int edge_count;
    bool special;
    bool unsigned_;
    ltv_i128 min;
    ltv_i128 max;
    const LtvDesc *item;
    const LtvDesc *ok;
    const LtvDesc *err;
    const char *name;
    const LtvFieldDesc *fields;
    int field_count;
    const LtvVariantDesc *variants;
    int variant_count;
};

static int ltvPickIndex(LtvRng *r, int n) {
    int idx = (int)(ltvNext(r) * (double)n);
    if (idx >= n) idx = n - 1;
    return idx;
}
static LVal ltvGen(LtvRng *r, const LtvDesc *d) {
    switch (d->kind) {
        case 0: {
            if (ltvNext(r) < 0.55) {
                LVal edges[16];
                int count = d->edge_count > 0 ? d->edge_count : 1;
                for (int i = 0; i < d->edge_count && i < 16; i++) edges[i] = ltvIntN(d->edges[i]);
                if (d->edge_count == 0) edges[0] = ltvIntN(0);
                return edges[ltvPickIndex(r, count)];
            }
            ltv_i128 v = (ltv_i128)(ltvNext(r) * 21.0) - 10;
            if (d->unsigned_) { if (v < 0) v = -v; }
            else if (!d->special) {
                if (v < d->min) v = d->min;
                if (v > d->max) v = d->max;
            }
            return ltvIntN(v);
        }
        case 1: return ltvBool(ltvNext(r) < 0.5);
        case 2: {
            static const char *opts[] = {"", "a", "ab", "abc", "hello"};
            return ltvStr(opts[ltvPickIndex(r, 5)]);
        }
        case 3: return ltvUnit();
        case 4:
            if (ltvNext(r) < 0.25) return ltvNone();
            return ltvSome(ltvGen(r, d->item));
        case 5:
            if (ltvNext(r) < 0.6) return ltvOk(ltvGen(r, d->ok));
            return ltvErr(ltvGen(r, d->err));
        case 6: {
            int n = 0;
            if (ltvNext(r) >= 0.25) n = (int)(ltvNext(r) * 3.0) + 1;
            LVal out = ltvList();
            for (int i = 0; i < n; i++) ltvListAdd(&out.items, ltvGen(r, d->item));
            return out;
        }
        case 7: {
            LVal out = ltvStruct(d->name);
            for (int i = 0; i < d->field_count; i++)
                ltvFieldsAdd(&out.fields, d->fields[i].name, ltvGen(r, d->fields[i].desc));
            return out;
        }
        case 8: {
            if (strcmp(d->name, "NumError") == 0 && d->variant_count == 4) {
                const char *tag = ltvNext(r) < 0.5 ? "Overflow" : "DivisionByZero";
                return ltvVariant(d->name, tag);
            }
            int vi = ltvPickIndex(r, d->variant_count);
            LVal out = ltvVariant(d->name, d->variants[vi].name);
            for (int i = 0; i < d->variants[vi].payload_count; i++)
                ltvListAdd(&out.payload, ltvGen(r, d->variants[vi].payload[i]));
            return out;
        }
    }
    return ltvUnit();
}

static bool ltvListHas(const LValList *list, LVal cand) {
    for (int i = 0; i < list->len; i++)
        if (ltvEqRaw(&list->items[i], &cand)) return true;
    return false;
}
static void ltvShrinkNum(LVal v, const LtvDesc *d, LValList *out) {
    LtvInt n = ltvNum(v);
    LtvInt zero = ltvIntFromI128(0);
    LtvInt one = ltvIntFromI128(1);
    LtvInt two = ltvIntFromI128(2);
    LtvInt neg_one = ltvIntFromI128(-1);
    LtvInt lo = ltvIntFromI128(d->min);
    LtvInt hi = ltvIntFromI128(d->max);
    LtvInt raw[4]; int raw_count = 0;
    if (ltvIntCmp(n, zero) != 0) raw[raw_count++] = zero;
    if (d->unsigned_) {
        if (ltvIntCmp(n, one) > 0) {
            raw[raw_count++] = ltvIntDiv(n, two);
            raw[raw_count++] = ltvIntSub(n, one);
        }
    } else {
        if (ltvIntCmp(n, one) != 0 && ltvIntCmp(n, neg_one) != 0) raw[raw_count++] = ltvIntDiv(n, two);
        if (ltvIntCmp(n, one) > 0 || ltvIntCmp(n, neg_one) < 0)
            raw[raw_count++] = n.neg ? ltvIntAdd(n, one) : ltvIntSub(n, one);
    }
    for (int i = 0; i < raw_count; i++) {
        LtvInt x = raw[i];
        if (ltvIntCmp(x, n) == 0) continue;
        if (d->unsigned_ && x.neg) continue;
        if (!d->special && (ltvIntCmp(x, lo) < 0 || ltvIntCmp(x, hi) > 0)) continue;
        LVal cand = ltvIntV(x);
        if (!ltvListHas(out, cand)) ltvListAdd(out, cand);
    }
}
static LValList ltvShrinkValue(LVal v, const LtvDesc *d) {
    LValList out; memset(&out, 0, sizeof(out));
    switch (d->kind) {
        case 0: ltvShrinkNum(v, d, &out); break;
        case 1:
            if (v.k == LTV_K_BOOL && v.b) ltvListAdd(&out, ltvBool(false));
            break;
        case 2:
            if (v.k == LTV_K_STR && v.s[0] != '\0') {
                ltvListAdd(&out, ltvStr(""));
                size_t len = strlen(v.s);
                if (len > 1) {
                    char *trunc = ltvDup(v.s);
                    trunc[len - 1] = '\0';
                    ltvListAdd(&out, ltvStr(trunc));
                }
            }
            break;
        case 4:
            if (v.k == LTV_K_VARIANT && strcmp(v.tag, "Some") == 0) {
                ltvListAdd(&out, ltvNone());
                LValList inner = ltvShrinkValue(v.payload.items[0], d->item);
                for (int i = 0; i < inner.len; i++) ltvListAdd(&out, ltvSome(inner.items[i]));
            }
            break;
        case 5:
            if (v.k == LTV_K_VARIANT) {
                const LtvDesc *pd = strcmp(v.tag, "Ok") == 0 ? d->ok : d->err;
                LValList inner = ltvShrinkValue(v.payload.items[0], pd);
                for (int i = 0; i < inner.len; i++) {
                    LVal nv = ltvVariant("Result", v.tag);
                    ltvListAdd(&nv.payload, inner.items[i]);
                    ltvListAdd(&out, nv);
                }
            }
            break;
        case 8:
            if (v.k == LTV_K_VARIANT) {
                for (int vi = 0; vi < d->variant_count; vi++) {
                    if (strcmp(d->variants[vi].name, v.tag) != 0) continue;
                    for (int pi = 0; pi < v.payload.len; pi++) {
                        LValList inner = ltvShrinkValue(v.payload.items[pi], d->variants[vi].payload[pi]);
                        for (int ci = 0; ci < inner.len; ci++) {
                            LVal nv = ltvVariant(v.name, v.tag);
                            for (int j = 0; j < v.payload.len; j++)
                                ltvListAdd(&nv.payload, j == pi ? inner.items[ci] : v.payload.items[j]);
                            ltvListAdd(&out, nv);
                        }
                    }
                    break;
                }
            }
            break;
        case 6:
            if (v.k == LTV_K_LIST && v.items.len > 0) {
                ltvListAdd(&out, ltvList());
                LVal trunc = ltvList();
                for (int i = 0; i < v.items.len - 1; i++) ltvListAdd(&trunc.items, v.items.items[i]);
                ltvListAdd(&out, trunc);
                for (int i = 0; i < v.items.len; i++) {
                    LValList inner = ltvShrinkValue(v.items.items[i], d->item);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nv = ltvList();
                        for (int j = 0; j < v.items.len; j++)
                            ltvListAdd(&nv.items, j == i ? inner.items[ci] : v.items.items[j]);
                        ltvListAdd(&out, nv);
                    }
                }
            }
            break;
        case 7:
            if (v.k == LTV_K_STRUCT) {
                for (int i = 0; i < v.fields.len; i++) {
                    LValList inner = ltvShrinkValue(v.fields.vals[i], d->fields[i].desc);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nv = ltvStruct(v.name);
                        for (int j = 0; j < v.fields.len; j++)
                            ltvFieldsAdd(&nv.fields, v.fields.names[j],
                                         j == i ? inner.items[ci] : v.fields.vals[j]);
                        ltvListAdd(&out, nv);
                    }
                }
            }
            break;
    }
    return out;
}

typedef struct { char *data; size_t len; size_t cap; } LtvBuf;
static void ltvBufInit(LtvBuf *b) { b->cap = 64; b->len = 0; b->data = (char *)malloc(b->cap); b->data[0] = '\0'; }
static void ltvBufGrow(LtvBuf *b, size_t need) {
    while (b->len + need + 1 > b->cap) {
        b->cap *= 2;
        b->data = (char *)realloc(b->data, b->cap);
    }
}
static void ltvBufAppendN(LtvBuf *b, const char *s, size_t n) {
    ltvBufGrow(b, n);
    memcpy(b->data + b->len, s, n);
    b->len += n;
    b->data[b->len] = '\0';
}
static void ltvBufAppend(LtvBuf *b, const char *s) { ltvBufAppendN(b, s, strlen(s)); }
static void ltvBufQuote(LtvBuf *b, const char *s) {
    ltvBufAppend(b, "\"");
    for (const char *p = s; *p; p++) {
        unsigned char c = (unsigned char)*p;
        char tmp[8];
        if (c == '"') ltvBufAppend(b, "\\\"");
        else if (c == '\\') ltvBufAppend(b, "\\\\");
        else if (c == '\n') ltvBufAppend(b, "\\n");
        else if (c == '\r') ltvBufAppend(b, "\\r");
        else if (c == '\t') ltvBufAppend(b, "\\t");
        else if (c < 0x20) {
            snprintf(tmp, sizeof(tmp), "\\u%04x", (unsigned)c);
            ltvBufAppend(b, tmp);
        } else {
            char one[2]; one[0] = (char)c; one[1] = '\0';
            ltvBufAppend(b, one);
        }
    }
    ltvBufAppend(b, "\"");
}
static void ltvJsonAppend(LtvBuf *b, const LVal *v, const LtvDesc *d) {
    switch (d->kind) {
        case 0: {
            char num[64];
            ltvIntFormat(v->n, num, sizeof(num));
            ltvBufQuote(b, num);
            break;
        }
        case 1: ltvBufAppend(b, v->b ? "true" : "false"); break;
        case 2: ltvBufQuote(b, v->s); break;
        case 3: ltvBufAppend(b, "null"); break;
        case 4:
            if (strcmp(v->tag, "None") == 0 || strcmp(v->tag, "none") == 0) ltvBufAppend(b, "null");
            else ltvJsonAppend(b, &v->payload.items[0], d->item);
            break;
        case 5:
            if (strcmp(v->tag, "Ok") == 0 || strcmp(v->tag, "ok") == 0) {
                ltvJsonAppend(b, &v->payload.items[0], d->ok);
            } else {
                ltvBufAppend(b, "{\"Err\":");
                ltvJsonAppend(b, &v->payload.items[0], d->err);
                ltvBufAppend(b, "}");
            }
            break;
        case 6:
            ltvBufAppend(b, "[");
            for (int i = 0; i < v->items.len; i++) {
                if (i > 0) ltvBufAppend(b, ",");
                ltvJsonAppend(b, &v->items.items[i], d->item);
            }
            ltvBufAppend(b, "]");
            break;
        case 7:
            ltvBufAppend(b, "{");
            for (int i = 0; i < d->field_count && i < v->fields.len; i++) {
                if (i > 0) ltvBufAppend(b, ",");
                ltvBufQuote(b, d->fields[i].name);
                ltvBufAppend(b, ":");
                ltvJsonAppend(b, &v->fields.vals[i], d->fields[i].desc);
            }
            ltvBufAppend(b, "}");
            break;
        default:
            if (v->payload.len == 0) {
                char namebuf[256];
                snprintf(namebuf, sizeof(namebuf), "%s.%s", d->name, v->tag);
                ltvBufQuote(b, namebuf);
            } else {
                ltvBufAppend(b, "{");
                ltvBufQuote(b, v->tag);
                ltvBufAppend(b, ":[");
                const LtvVariantDesc *vd = NULL;
                for (int i = 0; i < d->variant_count; i++)
                    if (strcmp(d->variants[i].name, v->tag) == 0) vd = &d->variants[i];
                for (int i = 0; i < v->payload.len; i++) {
                    if (i > 0) ltvBufAppend(b, ",");
                    ltvJsonAppend(b, &v->payload.items[i], vd->payload[i]);
                }
                ltvBufAppend(b, "]}");
            }
            break;
    }
}
static char *ltvJsonVal(const LVal *v, const LtvDesc *d) {
    LtvBuf b; ltvBufInit(&b);
    ltvJsonAppend(&b, v, d);
    return b.data;
}
static char *ltvJsonArr(const LVal *vals, const LtvDesc *const *descs, int n) {
    LtvBuf b; ltvBufInit(&b);
    ltvBufAppend(&b, "[");
    for (int i = 0; i < n; i++) {
        if (i > 0) ltvBufAppend(&b, ",");
        ltvJsonAppend(&b, &vals[i], descs[i]);
    }
    ltvBufAppend(&b, "]");
    return b.data;
}
static char *ltvJsonObjN(const char *const *names, const LVal *vals, const LtvDesc *const *descs, int n) {
    LtvBuf b; ltvBufInit(&b);
    ltvBufAppend(&b, "{");
    for (int i = 0; i < n; i++) {
        if (i > 0) ltvBufAppend(&b, ",");
        ltvBufQuote(&b, names[i]);
        ltvBufAppend(&b, ":");
        ltvJsonAppend(&b, &vals[i], descs[i]);
    }
    ltvBufAppend(&b, "}");
    return b.data;
}
static void ltvEmitResult(const char *id, const char *status, int64_t seed, int64_t attempts, int64_t accepted, int64_t minAcc, const char *shrunk, bool hasShrunk, const char *witness, bool hasWitness, const char *reason, bool hasReason) {
    LtvBuf b; ltvBufInit(&b);
    ltvBufAppend(&b, "LT_VERIFY_RESULT {");
    ltvBufAppend(&b, "\"obligation_id\":"); ltvBufQuote(&b, id);
    ltvBufAppend(&b, ",\"target\":"); ltvBufQuote(&b, "c");
    ltvBufAppend(&b, ",\"status\":"); ltvBufQuote(&b, status);
    char num[256];
    snprintf(num, sizeof(num), ",\"seed\":%lld,\"attempts\":%lld,\"accepted\":%lld,\"min_accepted\":%lld",
             (long long)seed, (long long)attempts, (long long)accepted, (long long)minAcc);
    ltvBufAppend(&b, num);
    if (hasShrunk) { ltvBufAppend(&b, ",\"shrunk_input\":"); ltvBufAppend(&b, shrunk); }
    if (hasWitness) { ltvBufAppend(&b, ",\"witness_input\":"); ltvBufAppend(&b, witness); }
    if (hasReason) { ltvBufAppend(&b, ",\"reason\":"); ltvBufQuote(&b, reason); }
    ltvBufAppend(&b, "}");
    fputs(b.data, stdout);
    fputc('\n', stdout);
}
static int64_t ltvFailedCount = 0;
"#;

fn c_i128_lit(v: i128) -> String {
    let bits = v as u128;
    let hi = (bits >> 64) as u64;
    let lo = bits as u64;
    format!(
        "((ltv_i128)(((ltv_u128)0x{:x}ULL << 64) | (ltv_u128)0x{:x}ULL))",
        hi, lo
    )
}

fn c_desc_lit(n: &DescNode) -> String {
    match &n.desc {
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
        Desc::Option(inner) => format!("(LtvDesc){{ .kind = 4, .item = &{} }}", c_desc_lit(inner)),
        Desc::Result(ok, err) => format!(
            "(LtvDesc){{ .kind = 5, .ok = &{}, .err = &{} }}",
            c_desc_lit(ok),
            c_desc_lit(err)
        ),
        Desc::List(inner) => format!("(LtvDesc){{ .kind = 6, .item = &{} }}", c_desc_lit(inner)),
        Desc::Struct { name, fields, .. } => {
            let field_lits: Vec<String> = fields
                .iter()
                .map(|(fname, fdesc)| {
                    format!("{{ {}, &{} }}", double_quote(fname), c_desc_lit(fdesc))
                })
                .collect();
            let arr = if field_lits.is_empty() {
                "NULL".to_string()
            } else {
                format!("(const LtvFieldDesc[]){{{}}}", field_lits.join(", "))
            };
            format!(
                "(LtvDesc){{ .kind = 7, .name = {}, .fields = {}, .field_count = {} }}",
                double_quote(name),
                arr,
                fields.len()
            )
        }
        Desc::Enum { name, variants, .. } => {
            let variant_lits: Vec<String> = variants
                .iter()
                .map(|(vname, payload)| {
                    let payload_lits: Vec<String> = payload
                        .iter()
                        .map(|p| format!("&{}", c_desc_lit(p)))
                        .collect();
                    let arr = if payload_lits.is_empty() {
                        "NULL".to_string()
                    } else {
                        format!("(const LtvDesc *const[]){{{}}}", payload_lits.join(", "))
                    };
                    format!("{{ {}, {}, {} }}", double_quote(vname), arr, payload.len())
                })
                .collect();
            let arr = if variant_lits.is_empty() {
                "NULL".to_string()
            } else {
                format!("(const LtvVariantDesc[]){{{}}}", variant_lits.join(", "))
            };
            format!(
                "(LtvDesc){{ .kind = 8, .name = {}, .variants = {}, .variant_count = {} }}",
                double_quote(name),
                arr,
                variants.len()
            )
        }
    }
}

fn c_desc_ptr(n: &DescNode) -> String {
    format!("&{}", c_desc_lit(n))
}

fn package_last(module_name: &str) -> &str {
    module_name.rsplit('/').next().unwrap_or(module_name)
}

fn c_struct_name(name: &str, module_name: &str, is_api: bool) -> String {
    lt_emit_c::named_base(package_last(module_name), name, is_api)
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

fn c_to_body(nodes: &[DescNode], id: usize, prefix: &str) -> String {
    let node = &nodes[id];
    let v = "v";
    match &node.desc {
        Desc::Num { .. } => {
            let ty = node.target_ty.as_str();
            match &node.ty {
                lt_hir::Ty::Fixed(ft) if ft.name() == "I128" => {
                    format!("return ltvToI128Val(ltvNum(*{v}));")
                }
                lt_hir::Ty::Fixed(ft) if ft.name() == "U128" => {
                    format!("return ltvToU128Val(ltvNum(*{v}));")
                }
                lt_hir::Ty::Fixed(ft) if !ft.signed() => {
                    format!("return ({ty})(ltvIntAsU128(ltvNum(*{v})));")
                }
                _ => {
                    format!("return ({ty})(ltvIntAsI128(ltvNum(*{v})));")
                }
            }
        }
        Desc::Bool => format!("return ltvTruth(*{v});"),
        Desc::Str => {
            if node.target_ty == "lt_utf8" {
                format!("return lt_utf8_from_cstr(ltvStrVal({v}));")
            } else {
                format!("return ltvStrVal({v});")
            }
        }
        Desc::Unit => "return;".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            let ety = inner.target_ty.clone();
            let out_ty = node.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_LIST) {{ fprintf(stderr, \"expected list\\n\"); exit(2); }}\n    {out_ty} out = lt_list_new(sizeof({ety}));\n    for (int i = 0; i < {v}->items.len; i++) {{\n        {ety} item = {prefix}{cid}(&{v}->items.items[i]);\n        out = lt_list_push(out, &item);\n    }}\n    return out;"
            )
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            let ty = node.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_VARIANT) {{ fprintf(stderr, \"expected option\\n\"); exit(2); }}\n    if (strcmp({v}->tag, \"Some\") == 0) {{\n        {ty} out = {{0}};\n        out.tag = 1;\n        out.value = {prefix}{cid}(&{v}->payload.items[0]);\n        return out;\n    }}\n    {ty} none = {{0}};\n    return none;"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            let ty = node.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_VARIANT) {{ fprintf(stderr, \"expected result\\n\"); exit(2); }}\n    {ty} out = {{0}};\n    if (strcmp({v}->tag, \"Ok\") == 0) {{\n        out.tag = 0;\n        out.ok = {prefix}{oid}(&{v}->payload.items[0]);\n    }} else {{\n        out.tag = 1;\n        out.err = {prefix}{eid}(&{v}->payload.items[0]);\n    }}\n    return out;"
            )
        }
        Desc::Struct {
            name,
            module_name,
            is_api,
            fields,
            ..
        } => {
            let ty = c_struct_name(name, module_name, *is_api);
            let mut stmts = String::new();
            for (i, (fname, fdesc)) in fields.iter().enumerate() {
                let cid = child_id(nodes, fdesc);
                stmts.push_str(&format!(
                    "    out.{} = {prefix}{cid}(&{v}->fields.vals[{i}]);\n",
                    lt_emit_c::field(fname)
                ));
            }
            format!(
                "if ({v}->k != LTV_K_STRUCT) {{ fprintf(stderr, \"expected struct\\n\"); exit(2); }}\n    {ty} out = {{0}};\n{stmts}    return out;"
            )
        }
        Desc::Enum {
            name: _, variants, ..
        } => {
            let ty = node.target_ty.clone();
            let mut arms = String::new();
            for (idx, (vname, payload)) in variants.iter().enumerate() {
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "    if (strcmp({v}->tag, {}) == 0) {{ {ty} out = {{0}}; out.tag = {}; return out; }}\n",
                        double_quote(vname),
                        idx
                    ));
                } else {
                    let mut init = String::new();
                    let member = lt_emit_c::c_ident(vname);
                    for (i, p) in payload.iter().enumerate() {
                        let cid = child_id(nodes, p);
                        let access = if payload.len() == 1 {
                            format!("out.u.{member}")
                        } else {
                            format!("out.u.{member}.value{i}")
                        };
                        init.push_str(&format!(
                            "{access} = {prefix}{cid}(&{v}->payload.items[{i}]); "
                        ));
                    }
                    arms.push_str(&format!(
                        "    if (strcmp({v}->tag, {}) == 0) {{ {ty} out = {{0}}; out.tag = {}; {}return out; }}\n",
                        double_quote(vname),
                        idx,
                        init
                    ));
                }
            }
            format!(
                "if ({v}->k != LTV_K_VARIANT) {{ fprintf(stderr, \"expected variant\\n\"); exit(2); }}\n{arms}    fprintf(stderr, \"unknown variant %s\\n\", {v}->tag); exit(2);"
            )
        }
    }
}

fn c_from_body(nodes: &[DescNode], id: usize, prefix: &str) -> String {
    let node = &nodes[id];
    let x = "x";
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) if ft.name() == "I128" => {
                format!("return ltvIntV(ltvFromI128Val({x}));")
            }
            lt_hir::Ty::Fixed(ft) if ft.name() == "U128" => {
                format!("return ltvIntV(ltvFromU128Val({x}));")
            }
            lt_hir::Ty::Fixed(ft) if !ft.signed() => {
                format!("return ltvIntU((ltv_u128){x});")
            }
            _ => format!("return ltvIntN((ltv_i128){x});"),
        },
        Desc::Bool => format!("return ltvBool({x});"),
        Desc::Str => {
            if node.target_ty == "lt_utf8" {
                format!("return ltvStr(lt_utf8_to_cstr({x}));")
            } else {
                format!("return ltvStr({x});")
            }
        }
        Desc::Unit => "return ltvUnit();".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            let ety = inner.target_ty.clone();
            format!(
                "LVal out = ltvList();\n    lt_list lx = {x};\n    for (size_t i = 0; i < lt_list_len(&lx); i++) {{\n        {ety} item;\n        memcpy(&item, lt_list_at(&lx, i), sizeof(item));\n        ltvListAdd(&out.items, {prefix}{cid}(item));\n    }}\n    return out;"
            )
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "if ({x}.tag == 1) return ltvSome({prefix}{cid}({x}.value));\n    return ltvNone();"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!(
                "if ({x}.tag == 0) return ltvOk({prefix}{oid}({x}.ok));\n    return ltvErr({prefix}{eid}({x}.err));"
            )
        }
        Desc::Struct { name, fields, .. } => {
            let mut body = format!("LVal out = ltvStruct({});\n", double_quote(name));
            for (fname, fdesc) in fields {
                let cid = child_id(nodes, fdesc);
                body.push_str(&format!(
                    "    ltvFieldsAdd(&out.fields, {}, {prefix}{cid}({x}.{}));\n",
                    double_quote(fname),
                    lt_emit_c::field(fname)
                ));
            }
            body.push_str("    return out;");
            body
        }
        Desc::Enum { name, variants, .. } => {
            let mut body = String::from("switch (x.tag) {\n");
            for (idx, (vname, payload)) in variants.iter().enumerate() {
                if payload.is_empty() {
                    body.push_str(&format!(
                        "        case {}: return ltvVariant({}, {});\n",
                        idx,
                        double_quote(name),
                        double_quote(vname)
                    ));
                } else {
                    let member = lt_emit_c::c_ident(vname);
                    body.push_str(&format!(
                        "        case {}: {{\n            LVal out = ltvVariant({}, {});\n",
                        idx,
                        double_quote(name),
                        double_quote(vname)
                    ));
                    for (i, p) in payload.iter().enumerate() {
                        let cid = child_id(nodes, p);
                        let access = if payload.len() == 1 {
                            format!("{x}.u.{member}")
                        } else {
                            format!("{x}.u.{member}.value{i}")
                        };
                        body.push_str(&format!(
                            "            ltvListAdd(&out.payload, {prefix}{cid}({access}));\n"
                        ));
                    }
                    body.push_str("            return out;\n        }\n");
                }
            }
            body.push_str("    }\n    fprintf(stderr, \"unknown variant tag\\n\"); exit(2);");
            body
        }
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

    let mut nodes: Vec<DescNode> = Vec::new();
    for p in &proc.params {
        collect_nodes(&p.node, &mut nodes);
    }
    collect_nodes(&proc.ret_node, &mut nodes);
    for (nid, node) in nodes.iter().enumerate() {
        let ty = if matches!(node.desc, Desc::Unit) {
            "void".to_string()
        } else {
            node.target_ty.clone()
        };
        out.push_str(&format!("static {ty} ltvTo_{idx}_{nid}(const LVal *v);\n"));
        out.push_str(&format!("static LVal ltvFrom_{idx}_{nid}({ty} x);\n"));
    }
    for nid in 0..nodes.len() {
        let ty = if matches!(nodes[nid].desc, Desc::Unit) {
            "void".to_string()
        } else {
            nodes[nid].target_ty.clone()
        };
        if ty == "void" {
            out.push_str(&format!(
                "static void ltvTo_{idx}_{nid}(const LVal *v) {{\n    (void)v;\n}}\n"
            ));
            out.push_str(&format!(
                "static LVal ltvFrom_{idx}_{nid}(void) {{\n    return ltvUnit();\n}}\n"
            ));
            continue;
        }
        out.push_str(&format!(
            "static {ty} ltvTo_{idx}_{nid}(const LVal *v) {{\n    {}\n}}\n",
            c_to_body(&nodes, nid, &format!("ltvTo_{idx}_"))
        ));
        out.push_str(&format!(
            "static LVal ltvFrom_{idx}_{nid}({ty} x) {{\n    {}\n}}\n",
            c_from_body(&nodes, nid, &format!("ltvFrom_{idx}_"))
        ));
    }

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
        let nid = child_id(&nodes, &p.node);
        if matches!(p.node.desc, Desc::Unit) {
            arg_exprs.push(format!("ltvTo_{idx}_{nid}(&a{})", i));
        } else {
            arg_exprs.push(format!("ltvTo_{idx}_{nid}(&a{})", i));
        }
    }
    let call = format!("{}({})", c_sym, arg_exprs.join(", "));
    let is_unit = matches!(proc.ret_node.desc, Desc::Unit);
    if is_unit {
        out.push_str(&format!("    {};\n    LVal outv = ltvUnit();\n", call));
    } else {
        let rid = child_id(&nodes, &proc.ret_node);
        let ret_ty = proc.ret_node.target_ty.clone();
        out.push_str(&format!("    {ret_ty} tmp_res = {};\n", call));
        out.push_str(&format!("    LVal outv = ltvFrom_{idx}_{rid}(tmp_res);\n"));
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
    out.push_str(&format!(
        "    LVal best[{}];\n    LVal trial[{}];\n    if (n > 0) memcpy(best, args, sizeof(LVal) * (size_t)n);\n",
        slots, slots
    ));
    out.push_str("    const LtvDesc *descs[] = {");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| c_desc_ptr(&p.node))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if proc.params.is_empty() {
        out.push_str("(const LtvDesc *)&(LtvDesc){ .kind = 3 }");
    }
    out.push_str("};\n");
    out.push_str("    for (int iter = 0; iter < 50; iter++) {\n        bool improved = false;\n        for (int i = 0; i < n; i++) {\n");
    out.push_str("            LValList cands = ltvShrinkValue(best[i], descs[i]);\n            for (int ci = 0; ci < cands.len; ci++) {\n");
    out.push_str("                memcpy(trial, best, sizeof(LVal) * (size_t)n);\n                trial[i] = cands.items[ci];\n");
    out.push_str(&format!(
        "                bool ok, req;\n                ltvRun_{}(trial, &ok, &req);\n",
        idx
    ));
    out.push_str("                if (req && !ok) {\n                    memcpy(best, trial, sizeof(LVal) * (size_t)n);\n                    improved = true;\n                    break;\n                }\n");
    out.push_str("            }\n            if (improved) break;\n        }\n        if (!improved) break;\n    }\n");
    out.push_str("    if (n > 0) memcpy(out, best, sizeof(LVal) * (size_t)n);\n}\n");

    out.push_str(&format!("static void ltvObligation_{}() {{\n", idx));
    out.push_str(&format!(
        "    LtvRng rng = ltvNewRng(UINT32_C({}));\n",
        proc.seed
    ));
    out.push_str("    const LtvDesc *descs[] = {");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| c_desc_ptr(&p.node))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if proc.params.is_empty() {
        out.push_str("(const LtvDesc *)&(LtvDesc){ .kind = 3 }");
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
    out.push_str("    const LtvDesc *argDescs[] = {");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| c_desc_ptr(&p.node))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if proc.params.is_empty() {
        out.push_str("(const LtvDesc *)&(LtvDesc){ .kind = 3 }");
    }
    out.push_str("};\n");
    out.push_str("    char *shrunkJson = NULL;\n    if (hasShrunk) shrunkJson = n > 0 ? ltvJsonObjN(names, shrunk, argDescs, n) : ltvDup(\"{}\");\n");
    if proc.api {
        out.push_str("    char *witnessJson = NULL;\n    bool hasWitness = false;\n    if (hasFirst) { witnessJson = n > 0 ? ltvJsonObjN(names, first, argDescs, n) : ltvDup(\"{}\"); hasWitness = true; }\n");
    } else {
        out.push_str("    char *witnessJson = NULL;\n    bool hasWitness = false;\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "    ltvEmitResult({}, reqStatus, {}, attemptsDone, accepted, {}, \"\", false, witnessJson == NULL ? \"\" : witnessJson, hasWitness, reqReason, reqHasReason);\n    if (strcmp(reqStatus, \"failed\") == 0) ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "    ltvEmitResult({}, status, {}, attemptsDone, accepted, {}, shrunkJson == NULL ? \"\" : shrunkJson, hasShrunk, witnessJson == NULL ? \"\" : witnessJson, hasWitness, reason, hasReason);\n    if (strcmp(status, \"failed\") == 0) ltvFailedCount += 1;\n",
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
    let header = format!(
        "/* Generated by lt-verify (Tier 1 native property tests).\n * target: c\n * deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n * seeds: {} attempts\n * source: {}\n */\n",
        spec.attempts, spec.file
    );
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("#define _POSIX_C_SOURCE 200809L\n#include <stdbool.h>\n#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include \"lt_api.h\"\n\n");
    body.push_str(LIB);
    for (idx, proc) in spec.procs.iter().enumerate() {
        let c_sym = proc.target_symbol.clone();
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &c_sym)?);
    }
    body.push_str("static bool ltvDumpCandidates(int n) {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!(
            "    LtvRng rng = ltvNewRng(UINT32_C({}));\n",
            first.seed
        ));
        body.push_str("    const LtvDesc *descs[] = {");
        body.push_str(
            &first
                .params
                .iter()
                .map(|p| c_desc_ptr(&p.node))
                .collect::<Vec<_>>()
                .join(", "),
        );
        if first.params.is_empty() {
            body.push_str("(const LtvDesc *)&(LtvDesc){ .kind = 3 }");
        }
        body.push_str("};\n");
        body.push_str(&format!("    int np = {};\n", first.params.len()));
        body.push_str("    for (int k = 0; k < n; k++) {\n        LVal args[16];\n        for (int i = 0; i < np; i++) args[i] = ltvGen(&rng, descs[i]);\n");
        body.push_str("        char *json = ltvJsonArr(args, descs, np);\n");
        body.push_str(
            "        printf(\"LT_VERIFY_CANDIDATE %s\\n\", json);\n    }\n    return true;\n}\n",
        );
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
