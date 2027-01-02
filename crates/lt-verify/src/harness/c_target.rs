use super::*;

struct CSyntax;

fn c_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for byte in s.bytes() {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(byte as char),
            other => out.push_str(&format!("\\{:03o}", other)),
        }
    }
    out.push('"');
    out
}

impl Syntax for CSyntax {
    fn quote(&self, s: &str) -> String {
        c_quote(s)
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
    fn str_lit(&self, s: &str) -> String {
        format!("ltvStrLen({}, {})", c_quote(s), s.len())
    }
    fn struct_lit(&self, name: &str, fields: &[(String, String)]) -> String {
        if fields.is_empty() {
            format!("ltvStructN({}, NULL, NULL, 0)", self.quote(name))
        } else {
            let names = fields
                .iter()
                .map(|(fname, _)| c_quote(fname))
                .collect::<Vec<_>>()
                .join(", ");
            let vals = fields
                .iter()
                .map(|(_, val)| val.clone())
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "ltvStructN({}, (const char *[]){{{}}}, (LVal[]){{{}}}, {})",
                self.quote(name),
                names,
                vals,
                fields.len()
            )
        }
    }
    fn let_expr(&self, name: &str, value: &str, body: &str) -> String {
        format!("({{ LVal {name} = {value}; {body}; }})")
    }
    fn clause_eval(&self, code: &str) -> String {
        format!(
            "({{ volatile bool _ltvOk = false; jmp_buf _ltvJb; jmp_buf *_ltvPrev = ltvPropJmp; ltvPropJmp = &_ltvJb; if (setjmp(_ltvJb) == 0) {{ _ltvOk = ltvTruth({code}); }} ltvPropJmp = _ltvPrev; (bool)_ltvOk; }})"
        )
    }
    fn lambda_expr(&self, id: usize, body: &str, captures: &[String]) -> String {
        let init = if captures.is_empty() {
            "ltvUnit()".to_string()
        } else {
            captures.join(", ")
        };
        format!(
            "({{ LVal __ltv_fn_{id}(const LVal *args, int argc, const LVal *env) {{ (void)args; (void)argc; (void)env; return {body}; }} const LVal __ltv_cap_{id}[] = {{ {init} }}; ltvClosure(__ltv_fn_{id}, __ltv_cap_{id}, {n}); }})",
            n = captures.len()
        )
    }
    fn lambda_arg_ref(&self, index: usize) -> String {
        format!("ltvArg(args, {index})")
    }
    fn lambda_env_ref(&self, index: usize) -> String {
        format!("ltvEnv(env, {index})")
    }
}

const LIB: &str = r#"
#include <errno.h>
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
    size_t slen;
    LValList items;
    LValList keys;
    LValList vals;
    char *name;
    LValFields fields;
    char *tag;
    LValList payload;
    LVal (*fn)(const LVal *args, int argc, const LVal *env);
    LVal *env;
    int envc;
};

#define LTV_K_INT 0
#define LTV_K_BOOL 1
#define LTV_K_STR 2
#define LTV_K_UNIT 3
#define LTV_K_LIST 4
#define LTV_K_STRUCT 5
#define LTV_K_VARIANT 6
#define LTV_K_MAP 7
#define LTV_K_DICT 8
#define LTV_K_SET 9
#define LTV_K_CLOSURE 10

static char *ltvDupN(const char *s, size_t len) {
    char *out = (char *)malloc(len + 1);
    if (out == NULL) { fprintf(stderr, "out of memory\n"); exit(2); }
    if (len > 0 && s != NULL) memcpy(out, s, len);
    out[len] = '\0';
    return out;
}
static char *ltvDup(const char *s) {
    if (s == NULL) s = "";
    return ltvDupN(s, strlen(s));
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
static void ltvListInsertAt(LValList *list, int index, LVal v) {
    int old_len = list->len;
    ltvListAdd(list, v);
    for (int i = old_len; i > index; i--) list->items[i] = list->items[i - 1];
    list->items[index] = v;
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
static const char *ltvEnumShort(const char *name) {
    const char *out = name;
    for (const char *p = name; p && *p; p++) {
        if (p[0] == ':' && p[1] == ':') { out = p + 2; p++; }
    }
    return out;
}
static LVal ltvStrLen(const char *s, size_t len) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_STR; v.s = ltvDupN(s, len); v.slen = len; return v;
}
static LVal ltvStr(const char *s) {
    if (s == NULL) s = "";
    return ltvStrLen(s, strlen(s));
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
static LVal ltvStructN(const char *name, const char *const *names, const LVal *vals, int n) {
    LVal v = ltvStruct(name);
    for (int i = 0; i < n; i++) ltvFieldsAdd(&v.fields, names[i], vals[i]);
    return v;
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
typedef LVal (*LtvClosureFn)(const LVal *args, int argc, const LVal *env);
static LVal ltvClosure(LtvClosureFn fn, const LVal *env, int envc) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_CLOSURE; v.fn = fn; v.envc = envc;
    if (envc > 0) {
        v.env = (LVal *)malloc(sizeof(LVal) * (size_t)envc);
        if (v.env == NULL) { fprintf(stderr, "out of memory\n"); exit(2); }
        memcpy(v.env, env, sizeof(LVal) * (size_t)envc);
    }
    return v;
}
static LVal ltvArg(const LVal *args, int index) { return args[index]; }
static LVal ltvEnv(const LVal *env, int index) { return env[index]; }
static LVal ltvCall(LVal f, LVal args) {
    if (f.k != LTV_K_CLOSURE) { fprintf(stderr, "expected closure\n"); exit(2); }
    return f.fn(args.items.items, args.items.len, f.env);
}
static bool ltvEqRaw(const LVal *a, const LVal *b);
static int64_t ltvCmp(LVal a, LVal b);
static LVal ltvMapNew(void) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_MAP; return v;
}
static LVal ltvDictNew(void) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_DICT; return v;
}
static LVal ltvSetNew(void) {
    LVal v; memset(&v, 0, sizeof(v)); v.k = LTV_K_SET; return v;
}
static void ltvMapInsert(LVal *map, LVal key, LVal value) {
    for (int i = 0; i < map->keys.len; i++) {
        if (ltvEqRaw(&map->keys.items[i], &key)) {
            map->keys.items[i] = key;
            map->vals.items[i] = value;
            return;
        }
    }
    int index = 0;
    while (index < map->keys.len && ltvCmp(map->keys.items[index], key) < 0) index++;
    ltvListInsertAt(&map->keys, index, key);
    ltvListInsertAt(&map->vals, index, value);
}
static void ltvDictInsert(LVal *dict, LVal key, LVal value) {
    for (int i = 0; i < dict->keys.len; i++) {
        if (ltvEqRaw(&dict->keys.items[i], &key)) {
            dict->keys.items[i] = key;
            dict->vals.items[i] = value;
            return;
        }
    }
    ltvListAdd(&dict->keys, key);
    ltvListAdd(&dict->vals, value);
}
static void ltvDictAppend(LVal *dict, LVal key, LVal value) {
    ltvListAdd(&dict->keys, key);
    ltvListAdd(&dict->vals, value);
}
static void ltvSetAdd(LVal *set, LVal item) {
    for (int i = 0; i < set->items.len; i++) {
        if (ltvEqRaw(&set->items.items[i], &item)) return;
    }
    int index = 0;
    while (index < set->items.len && ltvCmp(set->items.items[index], item) < 0) index++;
    ltvListInsertAt(&set->items, index, item);
}
static LVal ltvMap(LVal items) {
    if (items.k != LTV_K_LIST) { fprintf(stderr, "expected list for map literal\n"); exit(2); }
    LVal out = ltvMapNew();
    for (int i = 0; i < items.items.len; i++) {
        LVal pair = items.items.items[i];
        if (pair.k != LTV_K_LIST || pair.items.len != 2) {
            fprintf(stderr, "expected entry pair\n"); exit(2);
        }
        ltvMapInsert(&out, pair.items.items[0], pair.items.items[1]);
    }
    return out;
}
static LVal ltvDict(LVal items) {
    if (items.k != LTV_K_LIST) { fprintf(stderr, "expected list for dict literal\n"); exit(2); }
    LVal out = ltvDictNew();
    for (int i = 0; i < items.items.len; i++) {
        LVal pair = items.items.items[i];
        if (pair.k != LTV_K_LIST || pair.items.len != 2) {
            fprintf(stderr, "expected entry pair\n"); exit(2);
        }
        ltvDictInsert(&out, pair.items.items[0], pair.items.items[1]);
    }
    return out;
}
static LVal ltvSet(LVal items) {
    if (items.k != LTV_K_LIST) { fprintf(stderr, "expected list for set literal\n"); exit(2); }
    LVal out = ltvSetNew();
    for (int i = 0; i < items.items.len; i++) ltvSetAdd(&out, items.items.items[i]);
    return out;
}
static LVal ltvMapFrom(LVal items) {
    if (items.k != LTV_K_LIST) { fprintf(stderr, "map.from expects a list of entries\n"); exit(2); }
    LVal out = ltvMapNew();
    for (int i = 0; i < items.items.len; i++) {
        LVal item = items.items.items[i];
        LVal key, value;
        bool hasKey = false, hasValue = false;
        if (item.k == LTV_K_STRUCT) {
            for (int j = 0; j < item.fields.len; j++) {
                if (strcmp(item.fields.names[j], "key") == 0) {
                    key = item.fields.vals[j]; hasKey = true;
                } else if (strcmp(item.fields.names[j], "first") == 0 && !hasKey) {
                    key = item.fields.vals[j]; hasKey = true;
                }
                if (strcmp(item.fields.names[j], "value") == 0) {
                    value = item.fields.vals[j]; hasValue = true;
                } else if (strcmp(item.fields.names[j], "second") == 0 && !hasValue) {
                    value = item.fields.vals[j]; hasValue = true;
                }
            }
            if (!hasKey || !hasValue) { fprintf(stderr, "map.from entry is missing key/value\n"); exit(2); }
        } else if (item.k == LTV_K_LIST && item.items.len == 2) {
            key = item.items.items[0]; value = item.items.items[1];
        } else {
            fprintf(stderr, "map.from expects Entry(key, value) values\n"); exit(2);
        }
        ltvMapInsert(&out, key, value);
    }
    return out;
}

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
static lt_utf8 ltvToUtf8(LVal v) {
    if (v.k != LTV_K_STR) { fprintf(stderr, "expected str LVal\n"); exit(2); }
    lt_utf8 out = { (const uint8_t *)v.s, v.slen };
    return out;
}
static lt_ascii ltvToAscii(LVal v) {
    if (v.k != LTV_K_STR) { fprintf(stderr, "expected str LVal\n"); exit(2); }
    for (size_t i = 0; i < v.slen; i++) {
        if ((unsigned char)v.s[i] > 0x7F) { fprintf(stderr, "invalid Ascii byte\n"); exit(2); }
    }
    lt_ascii out = { (const uint8_t *)v.s, v.slen };
    return out;
}
static LVal ltvFromUtf8(lt_utf8 v) {
    return ltvStrLen(v.data == NULL ? "" : (const char *)v.data, v.len);
}
static LVal ltvFromAscii(lt_ascii v) {
    for (size_t i = 0; i < v.len; i++) {
        if (v.data[i] > 0x7F) { fprintf(stderr, "invalid Ascii byte\n"); exit(2); }
    }
    return ltvStrLen(v.data == NULL ? "" : (const char *)v.data, v.len);
}
static LVal ltvLen(LVal v) {
    if (v.k == LTV_K_STR) {
        size_t n = 0;
        const unsigned char *p = (const unsigned char *)v.s;
        const unsigned char *end = p + v.slen;
        while (p < end) {
            if ((*p & 0xC0) != 0x80) n++;
            p++;
        }
        return ltvIntN((ltv_i128)n);
    }
    if (v.k == LTV_K_LIST) return ltvIntN((ltv_i128)v.items.len);
    if (v.k == LTV_K_MAP || v.k == LTV_K_DICT) return ltvIntN((ltv_i128)v.keys.len);
    if (v.k == LTV_K_SET) return ltvIntN((ltv_i128)v.items.len);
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
static bool ltvUtf8Span(const unsigned char *data, size_t len, ltv_u128 index, size_t *start, size_t *blen) {
    size_t i = 0;
    ltv_u128 count = 0;
    while (i < len) {
        size_t begin = i;
        unsigned char c = data[i++];
        if (c >= 0x80) {
            int extra = (c & 0xE0) == 0xC0 ? 1 : ((c & 0xF0) == 0xE0 ? 2 : ((c & 0xF8) == 0xF0 ? 3 : 0));
            while (extra > 0 && i < len && (data[i] & 0xC0) == 0x80) { i++; extra--; }
        }
        if (count == index) {
            if (start != NULL) *start = begin;
            if (blen != NULL) *blen = i - begin;
            return true;
        }
        count++;
    }
    return false;
}
static bool ltvUtf8CodePointAt(const char *s, size_t slen, ltv_u128 index, uint32_t *out) {
    size_t start = 0, blen = 0;
    const unsigned char *data = (const unsigned char *)s;
    if (!ltvUtf8Span(data, slen, index, &start, &blen)) return false;
    const unsigned char *p = data + start;
    size_t n = blen;
    unsigned char c = p[0];
    uint32_t cp;
    if (c < 0x80) {
        cp = c;
    } else if ((c & 0xE0) == 0xC0 && n >= 2) {
        cp = ((uint32_t)(c & 0x1F) << 6) | (uint32_t)(p[1] & 0x3F);
    } else if ((c & 0xF0) == 0xE0 && n >= 3) {
        cp = ((uint32_t)(c & 0x0F) << 12) | ((uint32_t)(p[1] & 0x3F) << 6) | (uint32_t)(p[2] & 0x3F);
    } else if ((c & 0xF8) == 0xF0 && n >= 4) {
        cp = ((uint32_t)(c & 0x07) << 18) | ((uint32_t)(p[1] & 0x3F) << 12) | ((uint32_t)(p[2] & 0x3F) << 6) | (uint32_t)(p[3] & 0x3F);
    } else {
        cp = 0xFFFD;
    }
    if (out != NULL) *out = cp;
    return true;
}
static LVal ltvIndex(LVal v, LVal idx) {
    if (v.k == LTV_K_LIST) {
        LtvInt raw = ltvNum(idx);
        if (raw.neg) return ltvNone();
        if (raw.mag >= (ltv_u128)v.items.len) return ltvNone();
        return ltvSome(v.items.items[(size_t)raw.mag]);
    }
    if (v.k == LTV_K_STR) {
        LtvInt raw = ltvNum(idx);
        if (raw.neg) return ltvNone();
        size_t start = 0, blen = 0;
        if (!ltvUtf8Span((const unsigned char *)v.s, v.slen, raw.mag, &start, &blen)) return ltvNone();
        return ltvSome(ltvStrLen(v.s + start, blen));
    }
    if (v.k == LTV_K_MAP || v.k == LTV_K_DICT) {
        for (int i = 0; i < v.keys.len; i++) {
            if (ltvEqRaw(&v.keys.items[i], &idx)) {
                return ltvSome(v.vals.items[i]);
            }
        }
        return ltvNone();
    }
    fprintf(stderr, "index unsupported on this value\n"); exit(2);
}
static int ltvEnumOrder(const char *name, const char *tag);
static int ltvStrCmpL(const char *a, size_t alen, const char *b, size_t blen) {
    size_t n = alen < blen ? alen : blen;
    int c = n > 0 ? memcmp(a, b, n) : 0;
    if (c != 0) return c < 0 ? -1 : 1;
    if (alen == blen) return 0;
    return alen < blen ? -1 : 1;
}
static int ltvStrCmp(const char *a, const char *b) {
    return ltvStrCmpL(a, strlen(a), b, strlen(b));
}
static bool ltvEqRaw(const LVal *a, const LVal *b) {
    if (a->k != b->k) return false;
    switch (a->k) {
        case LTV_K_INT: return ltvIntCmp(a->n, b->n) == 0;
        case LTV_K_BOOL: return a->b == b->b;
        case LTV_K_STR: return a->slen == b->slen && (a->slen == 0 || memcmp(a->s, b->s, a->slen) == 0);
        case LTV_K_UNIT: return true;
        case LTV_K_LIST:
            if (a->items.len != b->items.len) return false;
            for (int i = 0; i < a->items.len; i++)
                if (!ltvEqRaw(&a->items.items[i], &b->items.items[i])) return false;
            return true;
        case LTV_K_MAP:
            if (a->keys.len != b->keys.len) return false;
            for (int i = 0; i < a->keys.len; i++)
                if (!ltvEqRaw(&a->keys.items[i], &b->keys.items[i]) ||
                    !ltvEqRaw(&a->vals.items[i], &b->vals.items[i])) return false;
            return true;
        case LTV_K_DICT:
            if (a->keys.len != b->keys.len) return false;
            for (int i = 0; i < a->keys.len; i++) {
                bool found = false;
                for (int j = 0; j < b->keys.len; j++) {
                    if (ltvEqRaw(&a->keys.items[i], &b->keys.items[j]) &&
                        ltvEqRaw(&a->vals.items[i], &b->vals.items[j])) {
                        found = true; break;
                    }
                }
                if (!found) return false;
            }
            return true;
        case LTV_K_SET:
            if (a->items.len != b->items.len) return false;
            for (int i = 0; i < a->items.len; i++) {
                bool found = false;
                for (int j = 0; j < b->items.len; j++) {
                    if (ltvEqRaw(&a->items.items[i], &b->items.items[j])) { found = true; break; }
                }
                if (!found) return false;
            }
            return true;
        case LTV_K_CLOSURE: return a == b;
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
static int ltvRank(const LVal *v) {
    switch (v->k) {
        case LTV_K_INT: return 0;
        case LTV_K_BOOL: return 1;
        case LTV_K_STR: return 2;
        case LTV_K_UNIT: return 3;
        case LTV_K_LIST: return 4;
        case LTV_K_MAP: return 5;
        case LTV_K_DICT: return 6;
        case LTV_K_SET: return 7;
        case LTV_K_STRUCT: return 8;
        case LTV_K_CLOSURE: return 10;
        default: return 9;
    }
}
static int64_t ltvCmpSeq(const LValList *xs, const LValList *ys) {
    int n = xs->len < ys->len ? xs->len : ys->len;
    for (int i = 0; i < n; i++) {
        int64_t c = ltvCmp(xs->items[i], ys->items[i]);
        if (c != 0) return c;
    }
    return xs->len < ys->len ? -1 : (xs->len > ys->len ? 1 : 0);
}
static int64_t ltvCmpPairs(const LVal *a, const LVal *b) {
    int n = a->keys.len < b->keys.len ? a->keys.len : b->keys.len;
    for (int i = 0; i < n; i++) {
        int64_t k = ltvCmp(a->keys.items[i], b->keys.items[i]);
        if (k != 0) return k;
        int64_t v = ltvCmp(a->vals.items[i], b->vals.items[i]);
        if (v != 0) return v;
    }
    return a->keys.len < b->keys.len ? -1 : (a->keys.len > b->keys.len ? 1 : 0);
}
static int64_t ltvCmpDict(const LVal *a, const LVal *b) {
    int an = a->keys.len;
    int bn = b->keys.len;
    int *ao = an > 0 ? (int *)malloc(sizeof(int) * (size_t)an) : NULL;
    int *bo = bn > 0 ? (int *)malloc(sizeof(int) * (size_t)bn) : NULL;
    if ((an > 0 && ao == NULL) || (bn > 0 && bo == NULL)) {
        fprintf(stderr, "out of memory\n");
        exit(2);
    }
    for (int i = 0; i < an; i++) {
        ao[i] = i;
        for (int j = i; j > 0 && ltvCmp(a->keys.items[ao[j - 1]], a->keys.items[ao[j]]) > 0; j--) {
            int tmp = ao[j - 1];
            ao[j - 1] = ao[j];
            ao[j] = tmp;
        }
    }
    for (int i = 0; i < bn; i++) {
        bo[i] = i;
        for (int j = i; j > 0 && ltvCmp(b->keys.items[bo[j - 1]], b->keys.items[bo[j]]) > 0; j--) {
            int tmp = bo[j - 1];
            bo[j - 1] = bo[j];
            bo[j] = tmp;
        }
    }
    int n = an < bn ? an : bn;
    int64_t result = an < bn ? -1 : (an > bn ? 1 : 0);
    for (int i = 0; i < n; i++) {
        int64_t k = ltvCmp(a->keys.items[ao[i]], b->keys.items[bo[i]]);
        if (k != 0) { result = k; break; }
        int64_t v = ltvCmp(a->vals.items[ao[i]], b->vals.items[bo[i]]);
        if (v != 0) { result = v; break; }
    }
    free(ao);
    free(bo);
    return result;
}
static int64_t ltvCmp(LVal a, LVal b) {
    int ra = ltvRank(&a), rb = ltvRank(&b);
    if (ra != rb) return ra < rb ? -1 : 1;
    switch (a.k) {
        case LTV_K_INT: return (int64_t)ltvIntCmp(a.n, b.n);
        case LTV_K_BOOL: return a.b == b.b ? 0 : (a.b ? 1 : -1);
        case LTV_K_STR: return ltvStrCmpL(a.s, a.slen, b.s, b.slen);
        case LTV_K_UNIT: return 0;
        case LTV_K_LIST: return ltvCmpSeq(&a.items, &b.items);
        case LTV_K_MAP: return ltvCmpPairs(&a, &b);
        case LTV_K_DICT: return ltvCmpDict(&a, &b);
        case LTV_K_SET: return ltvCmpSeq(&a.items, &b.items);
        case LTV_K_CLOSURE: return 0;
        case LTV_K_STRUCT: {
            int64_t c = ltvStrCmp(a.name, b.name);
            if (c != 0) return c;
            int n = a.fields.len < b.fields.len ? a.fields.len : b.fields.len;
            for (int i = 0; i < n; i++) {
                c = ltvCmp(a.fields.vals[i], b.fields.vals[i]);
                if (c != 0) return c;
            }
            return a.fields.len < b.fields.len ? -1 : (a.fields.len > b.fields.len ? 1 : 0);
        }
        default: {
            int64_t c = ltvStrCmp(a.name, b.name);
            if (c != 0) return c;
            int ao = ltvEnumOrder(a.name, a.tag);
            int bo = ltvEnumOrder(b.name, b.tag);
            if (ao >= 0 && bo >= 0) {
                if (ao != bo) return ao < bo ? -1 : 1;
            } else {
                c = ltvStrCmp(a.tag, b.tag);
                if (c != 0) return c;
            }
            return ltvCmpSeq(&a.payload, &b.payload);
        }
    }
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
static bool ltvRustIsWhitespace(uint32_t cp) {
    return (cp >= 0x09 && cp <= 0x0D) || cp == 0x20 || cp == 0x85 || cp == 0xA0 ||
           cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A) || cp == 0x2028 ||
           cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000;
}
static size_t ltvUtf8CharAt(const char *s, size_t len, size_t pos, uint32_t *out) {
    unsigned char lead = (unsigned char)s[pos];
    if (lead < 0x80) { *out = lead; return 1; }
    size_t n;
    uint32_t cp;
    if ((lead >> 5) == 6) { n = 2; cp = (uint32_t)(lead & 0x1F); }
    else if ((lead >> 4) == 14) { n = 3; cp = (uint32_t)(lead & 0x0F); }
    else if ((lead >> 3) == 30) { n = 4; cp = (uint32_t)(lead & 0x07); }
    else { *out = lead; return 1; }
    if (pos + n > len) { *out = lead; return 1; }
    for (size_t i = 1; i < n; i++) {
        unsigned char c = (unsigned char)s[pos + i];
        if ((c & 0xC0) != 0x80) { *out = lead; return 1; }
        cp = (cp << 6) | (uint32_t)(c & 0x3F);
    }
    *out = cp;
    return n;
}
static bool ltvLineBlank(const char *s, size_t start, size_t end) {
    size_t pos = start;
    while (pos < end) {
        uint32_t cp;
        pos += ltvUtf8CharAt(s, end, pos, &cp);
        if (!ltvRustIsWhitespace(cp)) return false;
    }
    return true;
}
static size_t ltvLineIndentChars(const char *s, size_t start, size_t end) {
    size_t lead = 0, pos = start;
    while (pos < end) {
        uint32_t cp;
        size_t step = ltvUtf8CharAt(s, end, pos, &cp);
        if (!ltvRustIsWhitespace(cp)) break;
        pos += step;
        lead++;
    }
    return lead;
}
static LVal ltvParseFixed(LVal base, int bits, bool is_signed) {
    if (base.k != LTV_K_STR) { fprintf(stderr, "parse expects Utf8\n"); exit(2); }
    const char *text = base.s;
    size_t a = 0, b = base.slen;
    while (a < b && (text[a] == ' ' || text[a] == '\t' || text[a] == '\n' || text[a] == '\r')) a++;
    while (b > a && (text[b-1] == ' ' || text[b-1] == '\t' || text[b-1] == '\n' || text[b-1] == '\r')) b--;
    if (a >= b) return ltvNone();
    bool neg = false;
    size_t i = a;
    if (text[i] == '+' || text[i] == '-') { neg = text[i] == '-'; i++; }
    if (i >= b) return ltvNone();
    if (!is_signed && neg) return ltvNone();
    size_t sig = i;
    while (sig < b && text[sig] == '0') sig++;
    if (b - sig > 39) return ltvNone();
    ltv_u128 mag = 0;
    for (size_t j = sig; j < b; j++) {
        if (text[j] < '0' || text[j] > '9') return ltvNone();
        ltv_u128 d = (ltv_u128)(text[j] - '0');
        ltv_u128 max = ~((ltv_u128)0);
        if (mag > (max - d) / 10) return ltvNone();
        mag = mag * 10 + d;
    }
    if (is_signed) {
        ltv_u128 limit = ((ltv_u128)1) << (bits - 1);
        if (neg) {
            if (mag > limit) return ltvNone();
            return ltvSome(ltvIntV(ltvIntFromMag(true, mag)));
        }
        if (mag >= limit) return ltvNone();
        return ltvSome(ltvIntV(ltvIntFromMag(false, mag)));
    }
    ltv_u128 max = bits >= 128 ? ~((ltv_u128)0) : ((((ltv_u128)1) << bits) - 1);
    if (mag > max) return ltvNone();
    return ltvSome(ltvIntV(ltvIntFromMag(false, mag)));
}
static size_t ltvListBound(LVal value, size_t length) {
    LtvInt n = ltvNum(value);
    if (n.neg || n.mag == 0) return 0;
    if (n.mag >= (ltv_u128)length) return length;
    return (size_t)n.mag;
}
static LVal ltvMethod(LVal base, const char *name, LVal argList) {
    if (argList.k != LTV_K_LIST) { fprintf(stderr, "expected method args\n"); exit(2); }
    LVal *args = argList.items.items;
    int nargs = argList.items.len;
    if (strcmp(name, "len") == 0) return ltvLen(base);
    if (strcmp(name, "get") == 0) {
        if (base.k == LTV_K_STR) {
            LtvInt raw = ltvNum(args[0]);
            if (raw.neg) return ltvNone();
            uint32_t cp = 0;
            if (!ltvUtf8CodePointAt(base.s, base.slen, raw.mag, &cp)) return ltvNone();
            return ltvSome(ltvIntU((ltv_u128)cp));
        }
        return ltvIndex(base, args[0]);
    }
    if (strcmp(name, "contains") == 0) {
        if (base.k == LTV_K_LIST || base.k == LTV_K_SET) {
            for (int i = 0; i < base.items.len; i++)
                if (ltvEqRaw(&base.items.items[i], &args[0])) return ltvBool(true);
            return ltvBool(false);
        }
        if (base.k == LTV_K_MAP || base.k == LTV_K_DICT) {
            for (int i = 0; i < base.keys.len; i++)
                if (ltvEqRaw(&base.keys.items[i], &args[0])) return ltvBool(true);
            return ltvBool(false);
        }
        if (base.k == LTV_K_STR) {
            if (args[0].k != LTV_K_STR) { fprintf(stderr, "contains expects str\n"); exit(2); }
            const char *hay = base.s, *needle = args[0].s;
            size_t hlen = base.slen, nlen = args[0].slen;
            if (nlen == 0) return ltvBool(true);
            if (nlen > hlen) return ltvBool(false);
            for (size_t i = 0; i + nlen <= hlen; i++) {
                if (memcmp(hay + i, needle, nlen) == 0) return ltvBool(true);
            }
            return ltvBool(false);
        }
        fprintf(stderr, "contains unsupported on this value\n"); exit(2);
    }
    if (strcmp(name, "contains_key") == 0) {
        if (base.k == LTV_K_MAP || base.k == LTV_K_DICT) {
            for (int i = 0; i < base.keys.len; i++)
                if (ltvEqRaw(&base.keys.items[i], &args[0])) return ltvBool(true);
            return ltvBool(false);
        }
        fprintf(stderr, "contains_key expects Map or Dict\n"); exit(2);
    }
    if (strcmp(name, "keys") == 0) {
        if (base.k == LTV_K_MAP || base.k == LTV_K_DICT) {
            LVal out = ltvList();
            for (int i = 0; i < base.keys.len; i++) ltvListAdd(&out.items, base.keys.items[i]);
            return out;
        }
        fprintf(stderr, "keys expects Map or Dict\n"); exit(2);
    }
    if (strcmp(name, "values") == 0) {
        if (base.k == LTV_K_MAP || base.k == LTV_K_DICT) {
            LVal out = ltvList();
            for (int i = 0; i < base.vals.len; i++) ltvListAdd(&out.items, base.vals.items[i]);
            return out;
        }
        fprintf(stderr, "values expects Map or Dict\n"); exit(2);
    }
    if (strcmp(name, "entries") == 0) {
        if (base.k == LTV_K_MAP || base.k == LTV_K_DICT) {
            LVal out = ltvList();
            for (int i = 0; i < base.keys.len; i++) {
                LVal pair = ltvStruct("Pair");
                ltvFieldsAdd(&pair.fields, "first", base.keys.items[i]);
                ltvFieldsAdd(&pair.fields, "second", base.vals.items[i]);
                ltvListAdd(&out.items, pair);
            }
            return out;
        }
        fprintf(stderr, "entries expects Map or Dict\n"); exit(2);
    }
    if (strcmp(name, "insert") == 0) {
        if (base.k == LTV_K_MAP && nargs == 2) {
            LVal out = ltvMapNew();
            for (int i = 0; i < base.keys.len; i++) ltvMapInsert(&out, base.keys.items[i], base.vals.items[i]);
            ltvMapInsert(&out, args[0], args[1]);
            return out;
        }
        if (base.k == LTV_K_DICT && nargs == 2) {
            LVal out = ltvDictNew();
            for (int i = 0; i < base.keys.len; i++) ltvDictInsert(&out, base.keys.items[i], base.vals.items[i]);
            ltvDictInsert(&out, args[0], args[1]);
            return out;
        }
        if (base.k == LTV_K_SET && nargs == 1) {
            LVal out = ltvSetNew();
            for (int i = 0; i < base.items.len; i++) ltvSetAdd(&out, base.items.items[i]);
            ltvSetAdd(&out, args[0]);
            return out;
        }
        fprintf(stderr, "insert unsupported on this value\n"); exit(2);
    }
    if (strcmp(name, "remove") == 0) {
        if (base.k == LTV_K_MAP) {
            LVal out = ltvMapNew();
            for (int i = 0; i < base.keys.len; i++)
                if (!ltvEqRaw(&base.keys.items[i], &args[0])) ltvMapInsert(&out, base.keys.items[i], base.vals.items[i]);
            return out;
        }
        if (base.k == LTV_K_DICT) {
            LVal out = ltvDictNew();
            for (int i = 0; i < base.keys.len; i++)
                if (!ltvEqRaw(&base.keys.items[i], &args[0])) ltvDictInsert(&out, base.keys.items[i], base.vals.items[i]);
            return out;
        }
        if (base.k == LTV_K_SET) {
            LVal out = ltvSetNew();
            for (int i = 0; i < base.items.len; i++)
                if (!ltvEqRaw(&base.items.items[i], &args[0])) ltvSetAdd(&out, base.items.items[i]);
            return out;
        }
        fprintf(stderr, "remove unsupported on this value\n"); exit(2);
    }
    if (strcmp(name, "union") == 0 || strcmp(name, "intersect") == 0 || strcmp(name, "difference") == 0) {
        if (base.k == LTV_K_SET && args[0].k == LTV_K_SET) {
            LVal out = ltvSetNew();
            if (strcmp(name, "union") == 0) {
                for (int i = 0; i < base.items.len; i++) ltvSetAdd(&out, base.items.items[i]);
                for (int i = 0; i < args[0].items.len; i++) ltvSetAdd(&out, args[0].items.items[i]);
                return out;
            }
            for (int i = 0; i < base.items.len; i++) {
                bool found = false;
                for (int j = 0; j < args[0].items.len; j++)
                    if (ltvEqRaw(&base.items.items[i], &args[0].items.items[j])) { found = true; break; }
                if ((strcmp(name, "intersect") == 0 && found) ||
                    (strcmp(name, "difference") == 0 && !found)) {
                    ltvSetAdd(&out, base.items.items[i]);
                }
            }
            return out;
        }
        fprintf(stderr, "set operation expects Set\n"); exit(2);
    }
    if (strcmp(name, "is_some") == 0) return ltvBool(base.k == LTV_K_VARIANT && strcmp(base.name, "Option") == 0 && strcmp(base.tag, "Some") == 0);
    if (strcmp(name, "is_none") == 0) return ltvBool(base.k == LTV_K_VARIANT && strcmp(base.name, "Option") == 0 && strcmp(base.tag, "None") == 0);
    if (strcmp(name, "is_ok") == 0) return ltvBool(base.k == LTV_K_VARIANT && strcmp(base.name, "Result") == 0 && strcmp(base.tag, "Ok") == 0);
    if (strcmp(name, "is_err") == 0) return ltvBool(base.k == LTV_K_VARIANT && strcmp(base.name, "Result") == 0 && strcmp(base.tag, "Err") == 0);
    if (strcmp(name, "unwrap_or") == 0 && base.k == LTV_K_VARIANT) {
        if ((strcmp(base.name, "Option") == 0 && strcmp(base.tag, "Some") == 0) ||
            (strcmp(base.name, "Result") == 0 && strcmp(base.tag, "Ok") == 0)) {
            return base.payload.items[0];
        }
        return args[0];
    }
    if (strcmp(name, "push") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) ltvListAdd(&out.items, base.items.items[i]);
        ltvListAdd(&out.items, args[0]);
        return out;
    }
    if (strcmp(name, "pop") == 0 && base.k == LTV_K_LIST && nargs == 0) {
        if (base.items.len == 0) return ltvNone();
        return ltvSome(base.items.items[base.items.len - 1]);
    }
    if (strcmp(name, "reverse") == 0 && base.k == LTV_K_LIST && nargs == 0) {
        LVal out = ltvList();
        for (int i = base.items.len - 1; i >= 0; i--) ltvListAdd(&out.items, base.items.items[i]);
        return out;
    }
    if (strcmp(name, "concat") == 0 && base.k == LTV_K_LIST && nargs == 1 && args[0].k == LTV_K_LIST) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) ltvListAdd(&out.items, base.items.items[i]);
        for (int i = 0; i < args[0].items.len; i++) ltvListAdd(&out.items, args[0].items.items[i]);
        return out;
    }
    if (strcmp(name, "slice") == 0 && base.k == LTV_K_LIST && nargs == 2) {
        size_t length = (size_t)base.items.len;
        size_t start = ltvListBound(args[0], length);
        size_t end = ltvListBound(args[1], length);
        LVal out = ltvList();
        if (start <= end) {
            for (size_t i = start; i < end; i++) ltvListAdd(&out.items, base.items.items[i]);
        }
        return out;
    }
    if (strcmp(name, "take") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        size_t length = (size_t)base.items.len;
        size_t end = ltvListBound(args[0], length);
        LVal out = ltvList();
        for (size_t i = 0; i < end; i++) ltvListAdd(&out.items, base.items.items[i]);
        return out;
    }
    if (strcmp(name, "drop") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        size_t length = (size_t)base.items.len;
        size_t start = ltvListBound(args[0], length);
        LVal out = ltvList();
        for (size_t i = start; i < length; i++) ltvListAdd(&out.items, base.items.items[i]);
        return out;
    }
    if (strcmp(name, "flat_map") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) {
            LVal single[1] = {base.items.items[i]};
            LVal a = args[0];
            LVal produced = ltvCall(a, ltvListN(single, 1));
            if (produced.k != LTV_K_LIST) { fprintf(stderr, "flat_map mapper must return list\n"); exit(2); }
            for (int j = 0; j < produced.items.len; j++) ltvListAdd(&out.items, produced.items.items[j]);
        }
        return out;
    }
    if (strcmp(name, "unique") == 0 && base.k == LTV_K_LIST && nargs == 0) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) {
            bool seen = false;
            for (int j = 0; j < out.items.len; j++) {
                if (ltvEqRaw(&out.items.items[j], &base.items.items[i])) { seen = true; break; }
            }
            if (!seen) ltvListAdd(&out.items, base.items.items[i]);
        }
        return out;
    }
    if ((strcmp(name, "min") == 0 || strcmp(name, "max") == 0) && base.k == LTV_K_LIST && nargs == 0) {
        if (base.items.len == 0) return ltvNone();
        LVal best = base.items.items[0];
        for (int i = 1; i < base.items.len; i++) {
            int order = ltvCmp(base.items.items[i], best);
            if ((strcmp(name, "min") == 0 && order < 0) ||
                (strcmp(name, "max") == 0 && order > 0)) {
                best = base.items.items[i];
            }
        }
        return ltvSome(best);
    }
    if (strcmp(name, "index_of") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        for (int i = 0; i < base.items.len; i++)
            if (ltvEqRaw(&base.items.items[i], &args[0])) return ltvSome(ltvIntN((ltv_i128)i));
        return ltvNone();
    }
    if (strcmp(name, "join") == 0 && base.k == LTV_K_LIST && nargs == 1 && args[0].k == LTV_K_STR) {
        LtvBuf b; ltvBufInit(&b);
        for (int i = 0; i < base.items.len; i++) {
            const char *part = ltvStrVal(&base.items.items[i]);
            if (i > 0) ltvBufAppendN(&b, args[0].s, args[0].slen);
            ltvBufAppendN(&b, part, base.items.items[i].slen);
        }
        LVal out = ltvStrLen(b.data, b.len); free(b.data); return out;
    }
    if (strcmp(name, "map") == 0 && nargs == 1) {
        if (base.k == LTV_K_LIST) {
            LVal out = ltvList();
            for (int i = 0; i < base.items.len; i++) {
                LVal pair[1] = {base.items.items[i]};
                LVal a = args[0]; ltvListAdd(&out.items, ltvCall(a, ltvListN(pair, 1)));
            }
            return out;
        }
        if (base.k == LTV_K_VARIANT && strcmp(base.name, "Option") == 0) {
            if (strcmp(base.tag, "Some") == 0) {
                LVal single[1] = {base.payload.items[0]};
                LVal a = args[0]; return ltvSome(ltvCall(a, ltvListN(single, 1)));
            }
            return ltvNone();
        }
        if (base.k == LTV_K_VARIANT && strcmp(base.name, "Result") == 0) {
            if (strcmp(base.tag, "Ok") == 0) {
                LVal single[1] = {base.payload.items[0]};
                LVal a = args[0]; return ltvOk(ltvCall(a, ltvListN(single, 1)));
            }
            return base;
        }
    }
    if (strcmp(name, "filter") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) {
            LVal single[1] = {base.items.items[i]};
            LVal a = args[0]; LVal r = ltvCall(a, ltvListN(single, 1));
            if (ltvTruth(r)) ltvListAdd(&out.items, base.items.items[i]);
        }
        return out;
    }
    if (strcmp(name, "fold") == 0 && base.k == LTV_K_LIST && nargs == 2) {
        LVal acc = args[0];
        for (int i = 0; i < base.items.len; i++) {
            LVal pair[2] = {acc, base.items.items[i]};
            LVal a = args[1];
            acc = ltvCall(a, ltvListN(pair, 2));
        }
        return acc;
    }
    if ((strcmp(name, "any") == 0 || strcmp(name, "all") == 0) && base.k == LTV_K_LIST && nargs == 1) {
        bool result = strcmp(name, "all") == 0;
        for (int i = 0; i < base.items.len; i++) {
            LVal single[1] = {base.items.items[i]};
            LVal a = args[0]; bool ok = ltvTruth(ltvCall(a, ltvListN(single, 1)));
            if (strcmp(name, "any") == 0 && ok) { result = true; break; }
            if (strcmp(name, "all") == 0 && !ok) { result = false; break; }
        }
        return ltvBool(result);
    }
    if (strcmp(name, "sort") == 0 && base.k == LTV_K_LIST && nargs == 0) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) ltvListAdd(&out.items, base.items.items[i]);
        for (int i = 1; i < out.items.len; i++) {
            LVal key = out.items.items[i]; int j = i - 1;
            while (j >= 0 && ltvCmp(out.items.items[j], key) > 0) {
                out.items.items[j + 1] = out.items.items[j]; j--;
            }
            out.items.items[j + 1] = key;
        }
        return out;
    }
    if (strcmp(name, "sort_by") == 0 && base.k == LTV_K_LIST && nargs == 1) {
        LVal out = ltvList();
        LVal keys = ltvList();
        for (int i = 0; i < base.items.len; i++) {
            LVal single[1] = {base.items.items[i]};
            LVal a = args[0];
            ltvListAdd(&out.items, base.items.items[i]);
            ltvListAdd(&keys.items, ltvCall(a, ltvListN(single, 1)));
        }
        for (int i = 1; i < out.items.len; i++) {
            LVal key = out.items.items[i]; LVal kval = keys.items.items[i]; int j = i - 1;
            while (j >= 0 && ltvCmp(keys.items.items[j], kval) > 0) {
                out.items.items[j + 1] = out.items.items[j];
                keys.items.items[j + 1] = keys.items.items[j]; j--;
            }
            out.items.items[j + 1] = key; keys.items.items[j + 1] = kval;
        }
        return out;
    }
    if (strcmp(name, "enumerate") == 0 && base.k == LTV_K_LIST && nargs == 0) {
        LVal out = ltvList();
        for (int i = 0; i < base.items.len; i++) {
            LVal pair = ltvStruct("Pair");
            ltvFieldsAdd(&pair.fields, "first", ltvIntN((ltv_i128)i));
            ltvFieldsAdd(&pair.fields, "second", base.items.items[i]);
            ltvListAdd(&out.items, pair);
        }
        return out;
    }
    if (strcmp(name, "zip") == 0 && base.k == LTV_K_LIST && nargs == 1 && args[0].k == LTV_K_LIST) {
        LVal out = ltvList();
        int n = base.items.len < args[0].items.len ? base.items.len : args[0].items.len;
        for (int i = 0; i < n; i++) {
            LVal pair = ltvStruct("Pair");
            ltvFieldsAdd(&pair.fields, "first", base.items.items[i]);
            ltvFieldsAdd(&pair.fields, "second", args[0].items.items[i]);
            ltvListAdd(&out.items, pair);
        }
        return out;
    }
    if (strcmp(name, "and_then") == 0 && nargs == 1 && base.k == LTV_K_VARIANT) {
        if (strcmp(base.name, "Option") == 0) {
            if (strcmp(base.tag, "Some") == 0) {
                LVal single[1] = {base.payload.items[0]};
                LVal a = args[0]; return ltvCall(a, ltvListN(single, 1));
            }
            return ltvNone();
        }
        if (strcmp(base.name, "Result") == 0) {
            if (strcmp(base.tag, "Ok") == 0) {
                LVal single[1] = {base.payload.items[0]};
                LVal a = args[0]; return ltvCall(a, ltvListN(single, 1));
            }
            return base;
        }
    }
    if (strcmp(name, "map_err") == 0 && nargs == 1 && base.k == LTV_K_VARIANT && strcmp(base.name, "Result") == 0) {
        if (strcmp(base.tag, "Err") == 0) {
            LVal single[1] = {base.payload.items[0]};
            LVal a = args[0]; return ltvErr(ltvCall(a, ltvListN(single, 1)));
        }
        return base;
    }
    if (base.k == LTV_K_STR) {
        const char *text = base.s; size_t text_len = base.slen;
        if (strcmp(name, "trim") == 0 && nargs == 0) {
            size_t a = 0, b = text_len;
            while (a < b && (text[a] == ' ' || text[a] == '\t' || text[a] == '\n' || text[a] == '\r')) a++;
            while (b > a && (text[b-1] == ' ' || text[b-1] == '\t' || text[b-1] == '\n' || text[b-1] == '\r')) b--;
            return ltvStrLen(text + a, b - a);
        }
        if (strcmp(name, "trim_indent") == 0 && nargs == 0) {
            size_t start = 0;
            size_t first_end = 0;
            while (first_end < text_len && text[first_end] != '\n') first_end++;
            if (first_end == 0) {
                start = (0 < text_len) ? 1 : 0;
            }
            bool has_content = false;
            size_t last_end = start;
            size_t pos = start;
            while (pos <= text_len) {
                size_t end = pos;
                while (end < text_len && text[end] != '\n') end++;
                if (!ltvLineBlank(text, pos, end)) {
                    has_content = true;
                    last_end = end;
                }
                if (end == text_len) break;
                pos = end + 1;
            }
            if (!has_content) return ltvStrLen("", 0);
            int cut = -1;
            pos = start;
            while (pos <= last_end) {
                size_t end = pos;
                while (end < last_end && text[end] != '\n') end++;
                if (!ltvLineBlank(text, pos, end)) {
                    size_t n = ltvLineIndentChars(text, pos, end);
                    if (cut < 0 || (int)n < cut) cut = (int)n;
                }
                if (end >= last_end) break;
                pos = end + 1;
            }
            if (cut < 0) cut = 0;
            LtvBuf b; ltvBufInit(&b);
            bool first = true;
            pos = start;
            while (pos <= last_end) {
                size_t end = pos;
                while (end < last_end && text[end] != '\n') end++;
                size_t skipped = pos;
                int remaining = cut;
                while (remaining > 0 && skipped < end) {
                    uint32_t cp;
                    skipped += ltvUtf8CharAt(text, end, skipped, &cp);
                    remaining--;
                }
                if (!first) ltvBufAppend(&b, "\n");
                first = false;
                ltvBufAppendN(&b, text + skipped, end - skipped);
                if (end >= last_end) break;
                pos = end + 1;
            }
            LVal out = ltvStrLen(b.data, b.len); free(b.data); return out;
        }
        if (strcmp(name, "lower") == 0 && nargs == 0) {
            char *copy = ltvDupN(text, text_len);
            for (size_t i = 0; i < text_len; i++) if (copy[i] >= 'A' && copy[i] <= 'Z') copy[i] = (char)(copy[i] - 'A' + 'a');
            LVal out = ltvStrLen(copy, text_len); free(copy); return out;
        }
        if (strcmp(name, "upper") == 0 && nargs == 0) {
            char *copy = ltvDupN(text, text_len);
            for (size_t i = 0; i < text_len; i++) if (copy[i] >= 'a' && copy[i] <= 'z') copy[i] = (char)(copy[i] - 'a' + 'A');
            LVal out = ltvStrLen(copy, text_len); free(copy); return out;
        }
        if (strcmp(name, "chars") == 0 && nargs == 0) {
            LVal out = ltvList(); size_t pos = 0;
            while (pos < text_len) {
                unsigned char lead = (unsigned char)text[pos];
                size_t n = lead < 0x80 ? 1 : (lead >> 5) == 6 ? 2 : (lead >> 4) == 14 ? 3 : 4;
                if (pos + n > text_len) n = text_len - pos;
                ltvListAdd(&out.items, ltvStrLen(text + pos, n));
                pos += n;
            }
            return out;
        }
        if (strcmp(name, "split") == 0 && nargs == 1 && args[0].k == LTV_K_STR) {
            LVal out = ltvList();
            if (args[0].slen == 0) {
                size_t pos = 0;
                while (pos < text_len) {
                    unsigned char lead = (unsigned char)text[pos];
                    size_t n = lead < 0x80 ? 1 : (lead >> 5) == 6 ? 2 : (lead >> 4) == 14 ? 3 : 4;
                    if (pos + n > text_len) n = text_len - pos;
                    ltvListAdd(&out.items, ltvStrLen(text + pos, n));
                    pos += n;
                }
                return out;
            }
            size_t start = 0, i = 0;
            while (i + args[0].slen <= text_len) {
                if (memcmp(text + i, args[0].s, args[0].slen) == 0) {
                    ltvListAdd(&out.items, ltvStrLen(text + start, i - start));
                    i += args[0].slen; start = i;
                } else i++;
            }
            ltvListAdd(&out.items, ltvStrLen(text + start, text_len - start));
            return out;
        }
        if ((strcmp(name, "starts_with") == 0 || strcmp(name, "ends_with") == 0) && nargs == 1 && args[0].k == LTV_K_STR) {
            if (args[0].slen > text_len) return ltvBool(false);
            if (strcmp(name, "starts_with") == 0) return ltvBool(memcmp(text, args[0].s, args[0].slen) == 0);
            return ltvBool(memcmp(text + text_len - args[0].slen, args[0].s, args[0].slen) == 0);
        }
        if (strcmp(name, "replace") == 0 && nargs == 2 && args[0].k == LTV_K_STR && args[1].k == LTV_K_STR) {
            if (args[0].slen == 0) return ltvStrLen(text, text_len);
            LtvBuf b; ltvBufInit(&b);
            size_t start = 0, i = 0;
            while (i + args[0].slen <= text_len) {
                if (memcmp(text + i, args[0].s, args[0].slen) == 0) {
                    ltvBufAppendN(&b, text + start, i - start);
                    ltvBufAppendN(&b, args[1].s, args[1].slen);
                    i += args[0].slen; start = i;
                } else i++;
            }
            ltvBufAppendN(&b, text + start, text_len - start);
            LVal out = ltvStrLen(b.data, b.len); free(b.data); return out;
        }
        if (strcmp(name, "slice") == 0 && nargs == 2) {
            LtvInt raw_start = ltvNum(args[0]); LtvInt raw_end = ltvNum(args[1]);
            size_t count = 0;
            for (size_t pos = 0; pos < text_len; ) {
                unsigned char lead = (unsigned char)text[pos];
                size_t n = lead < 0x80 ? 1 : (lead >> 5) == 6 ? 2 : (lead >> 4) == 14 ? 3 : 4;
                if (pos + n > text_len) n = text_len - pos;
                pos += n; count++;
            }
            ltv_i128 s = raw_start.neg ? -(ltv_i128)raw_start.mag : (ltv_i128)raw_start.mag;
            ltv_i128 e = raw_end.neg ? -(ltv_i128)raw_end.mag : (ltv_i128)raw_end.mag;
            if (s < 0) s += (ltv_i128)count;
            if (e < 0) e += (ltv_i128)count;
            if (s < 0) s = 0; if (s > (ltv_i128)count) s = (ltv_i128)count;
            if (e < 0) e = 0; if (e > (ltv_i128)count) e = (ltv_i128)count;
            if (s > e) s = e;
            size_t byte_start = text_len, byte_end = text_len, ci = 0, pos = 0;
            while (pos <= text_len) {
                if ((ltv_i128)ci == s) byte_start = pos;
                if ((ltv_i128)ci == e) { byte_end = pos; break; }
                if (pos == text_len) break;
                unsigned char lead = (unsigned char)text[pos];
                size_t n = lead < 0x80 ? 1 : (lead >> 5) == 6 ? 2 : (lead >> 4) == 14 ? 3 : 4;
                if (pos + n > text_len) n = text_len - pos;
                pos += n; ci++;
            }
            if (byte_start > byte_end) byte_start = byte_end;
            return ltvStrLen(text + byte_start, byte_end - byte_start);
        }
        if (strcmp(name, "parse_int") == 0 && nargs == 0) {
            size_t a = 0, b = text_len;
            while (a < b && (text[a] == ' ' || text[a] == '\t' || text[a] == '\n' || text[a] == '\r')) a++;
            while (b > a && (text[b-1] == ' ' || text[b-1] == '\t' || text[b-1] == '\n' || text[b-1] == '\r')) b--;
            size_t len = b - a;
            size_t i = 0;
            if (len > 0 && (text[a] == '+' || text[a] == '-')) i = 1;
            bool ok = i < len;
            for (; ok && i < len; i++) {
                unsigned char c = (unsigned char)text[a + i];
                if (c < '0' || c > '9') ok = false;
            }
            if (!ok) return ltvNone();
            char *trimmed = ltvDupN(text + a, len);
            LVal out = ltvNone();
            errno = 0; char *end = NULL;
            long long n = strtoll(trimmed, &end, 10);
            if (errno == 0 && end != NULL && (size_t)(end - trimmed) == len && *end == '\0') {
                out = ltvSome(ltvIntN((ltv_i128)n));
            }
            free(trimmed); return out;
        }
        if ((strcmp(name, "to_ascii") == 0 || strcmp(name, "to_utf8") == 0 || strcmp(name, "to_utf16") == 0 || strcmp(name, "to_utf32") == 0) && nargs == 0) {
            if (strcmp(name, "to_ascii") == 0) {
                for (size_t i = 0; i < text_len; i++) if ((unsigned char)text[i] > 0x7F) return ltvNone();
            }
            return ltvSome(ltvStrLen(text, text_len));
        }
    }
    if (strcmp(name, "abs") == 0 && nargs == 0 && base.k == LTV_K_INT) {
        LtvInt n = ltvNum(base);
        if (n.neg) n = ltvIntNeg(n);
        return ltvIntV(n);
    }
    if (strcmp(name, "ok_or") == 0 && nargs == 1 && base.k == LTV_K_VARIANT && strcmp(base.name, "Option") == 0) {
        if (strcmp(base.tag, "Some") == 0) return ltvOk(base.payload.items[0]);
        return ltvErr(args[0]);
    }
    if (strcmp(name, "filter") == 0 && nargs == 1 && base.k == LTV_K_VARIANT && strcmp(base.name, "Option") == 0) {
        if (strcmp(base.tag, "None") == 0) return ltvNone();
        LVal single[1] = { base.payload.items[0] };
        if (ltvTruth(ltvCall(args[0], ltvListN(single, 1)))) return base;
        return ltvNone();
    }
    if (strcmp(name, "or_else") == 0 && nargs == 1 && base.k == LTV_K_VARIANT) {
        if (strcmp(base.name, "Option") == 0 || strcmp(base.name, "Result") == 0) {
            if (strcmp(base.tag, "Some") == 0 || strcmp(base.tag, "Ok") == 0) return base;
            if (strcmp(base.name, "Result") == 0) {
                LVal single[1] = { base.payload.items[0] };
                return ltvCall(args[0], ltvListN(single, 1));
            }
            return ltvCall(args[0], ltvListN(NULL, 0));
        }
    }
    if (strcmp(name, "unwrap_or_else") == 0 && nargs == 1 && base.k == LTV_K_VARIANT && strcmp(base.name, "Result") == 0) {
        if (strcmp(base.tag, "Ok") == 0) return base.payload.items[0];
        LVal single[1] = { base.payload.items[0] };
        return ltvCall(args[0], ltvListN(single, 1));
    }
    if ((strcmp(name, "expect_some") == 0 || strcmp(name, "expect_none") == 0 || strcmp(name, "expect_ok") == 0 || strcmp(name, "expect_err") == 0)
        && nargs == 0 && base.k == LTV_K_VARIANT) {
        const char *want_name = strncmp(name, "expect_none", 11) == 0 || strncmp(name, "expect_some", 11) == 0 ? "Option" : "Result";
        const char *want_tag = strcmp(name, "expect_some") == 0 ? "Some" : strcmp(name, "expect_none") == 0 ? "None" : strcmp(name, "expect_ok") == 0 ? "Ok" : "Err";
        if (strcmp(base.name, want_name) != 0 || strcmp(base.tag, want_tag) != 0) {
            fprintf(stderr, "assertion failed: expected %s.%s\n", want_name, want_tag); exit(2);
        }
        return ltvUnit();
    }
    if ((strcmp(name, "is_subset") == 0 || strcmp(name, "is_superset") == 0 || strcmp(name, "symmetric_difference") == 0)
        && nargs == 1 && base.k == LTV_K_SET && args[0].k == LTV_K_SET) {
        LVal out = ltvSetNew();
        bool subset = true, superset = true;
        for (int i = 0; i < base.items.len; i++) {
            bool found = false;
            for (int j = 0; j < args[0].items.len; j++) if (ltvEqRaw(&base.items.items[i], &args[0].items.items[j])) { found = true; break; }
            if (!found) { subset = false; ltvSetAdd(&out, base.items.items[i]); }
        }
        for (int j = 0; j < args[0].items.len; j++) {
            bool found = false;
            for (int i = 0; i < base.items.len; i++) if (ltvEqRaw(&args[0].items.items[j], &base.items.items[i])) { found = true; break; }
            if (!found) { superset = false; ltvSetAdd(&out, args[0].items.items[j]); }
        }
        if (strcmp(name, "is_subset") == 0) return ltvBool(subset);
        if (strcmp(name, "is_superset") == 0) return ltvBool(superset);
        return out;
    }
    if (base.k == LTV_K_STR) {
        const char *text = base.s;
        size_t text_len = base.slen;
        if (strcmp(name, "byte_len") == 0 && nargs == 0) return ltvIntN((ltv_i128)text_len);
        if (strcmp(name, "utf16_len") == 0 && nargs == 0) {
            size_t pos = 0, units = 0;
            while (pos < text_len) {
                uint32_t cp = 0;
                size_t step = ltvUtf8CharAt(text, text_len, pos, &cp);
                units += cp > 0xFFFF ? 2 : 1;
                pos += step;
            }
            return ltvIntN((ltv_i128)units);
        }
        if (strcmp(name, "find") == 0 && nargs == 1 && args[0].k == LTV_K_STR) {
            const char *needle = args[0].s;
            size_t nlen = args[0].slen;
            if (nlen == 0) return ltvSome(ltvIntN(0));
            if (nlen > text_len) return ltvNone();
            for (size_t i = 0; i + nlen <= text_len; i++) {
                if (memcmp(text + i, needle, nlen) == 0) {
                    size_t chars = 0, pos = 0;
                    while (pos < i) { uint32_t cp = 0; pos += ltvUtf8CharAt(text, text_len, pos, &cp); chars++; }
                    return ltvSome(ltvIntN((ltv_i128)chars));
                }
            }
            return ltvNone();
        }
        if (strcmp(name, "lines") == 0 && nargs == 0) {
            LVal out = ltvList();
            if (text_len == 0) return out;
            size_t start = 0;
            for (size_t i = 0; i <= text_len; i++) {
                if (i == text_len || text[i] == '\n') {
                    if (i == text_len && start == text_len) break;
                    size_t end = i;
                    if (end > start && text[end - 1] == '\r') end--;
                    ltvListAdd(&out.items, ltvStrLen(text + start, end - start));
                    start = i + 1;
                }
            }
            return out;
        }
        if (strcmp(name, "repeat") == 0 && nargs == 1) {
            LtvInt n = ltvNum(args[0]);
            if (n.neg || n.mag == 0 || text_len == 0) return ltvStr("");
            size_t count = (size_t)n.mag;
            size_t total = text_len * count;
            char *buf = (char *)malloc(total + 1);
            for (size_t i = 0; i < count; i++) memcpy(buf + i * text_len, text, text_len);
            buf[total] = '\0';
            LVal out = ltvStrLen(buf, total);
            free(buf);
            return out;
        }
        if (strcmp(name, "parse_bool") == 0 && nargs == 0) {
            size_t a = 0, b = text_len;
            while (a < b && (text[a] == ' ' || text[a] == '\t' || text[a] == '\n' || text[a] == '\r')) a++;
            while (b > a && (text[b-1] == ' ' || text[b-1] == '\t' || text[b-1] == '\n' || text[b-1] == '\r')) b--;
            if (b - a == 4 && memcmp(text + a, "true", 4) == 0) return ltvSome(ltvBool(true));
            if (b - a == 5 && memcmp(text + a, "false", 5) == 0) return ltvSome(ltvBool(false));
            return ltvNone();
        }
    }
    fprintf(stderr, "unsupported method %s\n", name); exit(2);
}
static bool ltvPatNullary(LVal v, const char *name) {
    if (v.k != LTV_K_VARIANT || ltvEnumOrder(v.name, name) < 0) return true;
    return strcmp(v.tag, name) == 0;
}
static bool ltvPatVariant(LVal v, const char *tag, int argc) {
    return v.k == LTV_K_VARIANT && strcmp(v.tag, tag) == 0 && v.payload.len == argc;
}
static bool ltvPatNone(LVal v) {
    return v.k == LTV_K_VARIANT && strcmp(v.name, "Option") == 0 && strcmp(v.tag, "None") == 0;
}
static bool ltvPatStruct(LVal v) { return v.k == LTV_K_STRUCT; }
static bool ltvHasField(LVal v, const char *name) {
    if (v.k != LTV_K_STRUCT) return false;
    for (int i = 0; i < v.fields.len; i++) {
        if (strcmp(v.fields.names[i], name) == 0) return true;
    }
    return false;
}
static LVal ltvPatField(LVal v, const char *name) { return ltvField(v, name); }
static LVal ltvPatPayload(LVal v, int index) {
    if (v.k != LTV_K_VARIANT || index < 0 || index >= v.payload.len) {
        fprintf(stderr, "expected variant payload\n"); exit(2);
    }
    return v.payload.items[index];
}
static LVal ltvMatchFail(void) {
    fprintf(stderr, "non-exhaustive match in contract\n"); exit(2);
}
static jmp_buf *ltvPropJmp = NULL;
static LVal ltvTry(LVal v) {
    if (v.k == LTV_K_VARIANT) {
        if ((strcmp(v.name, "Option") == 0 && strcmp(v.tag, "Some") == 0) ||
            (strcmp(v.name, "Result") == 0 && strcmp(v.tag, "Ok") == 0)) {
            return v.payload.items[0];
        }
        if ((strcmp(v.name, "Option") == 0 && strcmp(v.tag, "None") == 0) ||
            (strcmp(v.name, "Result") == 0 && strcmp(v.tag, "Err") == 0)) {
            if (ltvPropJmp != NULL) longjmp(*ltvPropJmp, 1);
            fprintf(stderr, "contract propagation outside clause\n"); exit(2);
        }
    }
    fprintf(stderr, "`?` expects Option or Result\n"); exit(2);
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
    int kind; /* 0 num, 1 bool, 2 str, 3 unit, 4 option, 5 result, 6 list, 7 struct, 8 enum, 9 map, 10 dict, 11 set, 12 stop */
    ltv_i128 edges[16];
    int edge_count;
    bool special;
    bool unsigned_;
    ltv_i128 min;
    ltv_i128 max;
    const LtvDesc *item;
    const LtvDesc *ok;
    const LtvDesc *err;
    const LtvDesc *key;
    const LtvDesc *value;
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
        case 12: fprintf(stderr, "recursive descriptor cutoff sampled directly\n"); exit(2);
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
            if (d->item->kind == 12) return ltvNone();
            if (ltvNext(r) < 0.25) return ltvNone();
            return ltvSome(ltvGen(r, d->item));
        case 5:
            if (d->ok->kind == 12) {
                if (d->err->kind == 12) { fprintf(stderr, "recursive descriptor cutoff sampled directly\n"); exit(2); }
                return ltvErr(ltvGen(r, d->err));
            }
            if (d->err->kind == 12) return ltvOk(ltvGen(r, d->ok));
            if (ltvNext(r) < 0.6) return ltvOk(ltvGen(r, d->ok));
            return ltvErr(ltvGen(r, d->err));
        case 6: {
            if (d->item->kind == 12) return ltvList();
            int n = 0;
            if (ltvNext(r) >= 0.25) n = (int)(ltvNext(r) * 3.0) + 1;
            LVal out = ltvList();
            for (int i = 0; i < n; i++) ltvListAdd(&out.items, ltvGen(r, d->item));
            return out;
        }
        case 9: {
            if (d->key->kind == 12 || d->value->kind == 12) return ltvMapNew();
            int n = 0;
            if (ltvNext(r) >= 0.25) n = (int)(ltvNext(r) * 3.0) + 1;
            LVal out = ltvMapNew();
            for (int i = 0; i < n; i++) {
                LVal k = ltvGen(r, d->key);
                LVal v = ltvGen(r, d->value);
                ltvMapInsert(&out, k, v);
            }
            return out;
        }
        case 10: {
            if (d->value->kind == 12) return ltvDictNew();
            int n = 0;
            if (ltvNext(r) >= 0.25) n = (int)(ltvNext(r) * 3.0) + 1;
            LVal out = ltvDictNew();
            for (int i = 0; i < n; i++) {
                char keybuf[32];
                snprintf(keybuf, sizeof(keybuf), "k%d", i);
                LVal v = ltvGen(r, d->value);
                ltvDictInsert(&out, ltvStr(keybuf), v);
            }
            return out;
        }
        case 11: {
            if (d->item->kind == 12) return ltvSetNew();
            int n = 0;
            if (ltvNext(r) >= 0.25) n = (int)(ltvNext(r) * 3.0) + 1;
            LVal out = ltvSetNew();
            for (int i = 0; i < n; i++) {
                LVal item = ltvGen(r, d->item);
                ltvSetAdd(&out, item);
            }
            return out;
        }
        case 7: {
            LVal out = ltvStruct(d->name);
            for (int i = 0; i < d->field_count; i++)
                ltvFieldsAdd(&out.fields, d->fields[i].name, ltvGen(r, d->fields[i].desc));
            return out;
        }
        case 8: {
            if (strcmp(ltvEnumShort(d->name), "NumError") == 0 && d->variant_count == 4) {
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
        case 12: break;
        case 0: ltvShrinkNum(v, d, &out); break;
        case 1:
            if (v.k == LTV_K_BOOL && v.b) ltvListAdd(&out, ltvBool(false));
            break;
        case 2:
            if (v.k == LTV_K_STR && v.slen > 0) {
                ltvListAdd(&out, ltvStr(""));
                size_t start = v.slen;
                while (start > 0 && ((unsigned char)v.s[start - 1] & 0xC0) == 0x80) start--;
                if (start > 0) start--;
                if (start > 0 && start < v.slen) {
                    ltvListAdd(&out, ltvStrLen(v.s, start));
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
        case 9:
            if (v.k == LTV_K_MAP && v.keys.len > 0) {
                ltvListAdd(&out, ltvMapNew());
                for (int i = 0; i < v.keys.len; i++) {
                    LVal removed = ltvMapNew();
                    for (int j = 0; j < v.keys.len; j++)
                        if (j != i) ltvMapInsert(&removed, v.keys.items[j], v.vals.items[j]);
                    ltvListAdd(&out, removed);
                    LValList inner = ltvShrinkValue(v.keys.items[i], d->key);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nxt = ltvMapNew();
                        for (int j = 0; j < v.keys.len; j++)
                            ltvMapInsert(&nxt, j == i ? inner.items[ci] : v.keys.items[j], v.vals.items[j]);
                        ltvListAdd(&out, nxt);
                    }
                    inner = ltvShrinkValue(v.vals.items[i], d->value);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nxt = ltvMapNew();
                        for (int j = 0; j < v.keys.len; j++)
                            ltvMapInsert(&nxt, v.keys.items[j], j == i ? inner.items[ci] : v.vals.items[j]);
                        ltvListAdd(&out, nxt);
                    }
                }
            }
            break;
        case 10:
            if (v.k == LTV_K_DICT && v.keys.len > 0) {
                ltvListAdd(&out, ltvDictNew());
                for (int i = 0; i < v.keys.len; i++) {
                    LVal removed = ltvDictNew();
                    for (int j = 0; j < v.keys.len; j++)
                        if (j != i) ltvDictAppend(&removed, v.keys.items[j], v.vals.items[j]);
                    ltvListAdd(&out, removed);
                    LtvDesc strdesc; memset(&strdesc, 0, sizeof(strdesc)); strdesc.kind = 2;
                    LValList inner = ltvShrinkValue(v.keys.items[i], &strdesc);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nxt = ltvDictNew();
                        for (int j = 0; j < v.keys.len; j++)
                            ltvDictAppend(&nxt, j == i ? inner.items[ci] : v.keys.items[j], v.vals.items[j]);
                        ltvListAdd(&out, nxt);
                    }
                    inner = ltvShrinkValue(v.vals.items[i], d->value);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nxt = ltvDictNew();
                        for (int j = 0; j < v.keys.len; j++)
                            ltvDictAppend(&nxt, v.keys.items[j], j == i ? inner.items[ci] : v.vals.items[j]);
                        ltvListAdd(&out, nxt);
                    }
                }
            }
            break;
        case 11:
            if (v.k == LTV_K_SET && v.items.len > 0) {
                ltvListAdd(&out, ltvSetNew());
                for (int i = 0; i < v.items.len; i++) {
                    LVal removed = ltvSetNew();
                    for (int j = 0; j < v.items.len; j++)
                        if (j != i) ltvSetAdd(&removed, v.items.items[j]);
                    ltvListAdd(&out, removed);
                    LValList inner = ltvShrinkValue(v.items.items[i], d->item);
                    for (int ci = 0; ci < inner.len; ci++) {
                        LVal nxt = ltvSetNew();
                        for (int j = 0; j < v.items.len; j++)
                            ltvSetAdd(&nxt, j == i ? inner.items[ci] : v.items.items[j]);
                        ltvListAdd(&out, nxt);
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

static void ltvBufQuoteN(LtvBuf *b, const char *s, size_t len) {
    ltvBufAppend(b, "\"");
    for (size_t i = 0; i < len; i++) {
        unsigned char c = (unsigned char)s[i];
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
static void ltvBufQuote(LtvBuf *b, const char *s) {
    ltvBufQuoteN(b, s, s == NULL ? 0 : strlen(s));
}
static void ltvJsonAppend(LtvBuf *b, const LVal *v, const LtvDesc *d) {
    switch (d->kind) {
        case 12: fprintf(stderr, "recursive descriptor cutoff in JSON\n"); exit(2);
        case 0: {
            char num[64];
            ltvIntFormat(v->n, num, sizeof(num));
            ltvBufQuote(b, num);
            break;
        }
        case 1: ltvBufAppend(b, v->b ? "true" : "false"); break;
        case 2: ltvBufQuoteN(b, v->s, v->slen); break;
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
        case 7: {
            int n = d->field_count < v->fields.len ? d->field_count : v->fields.len;
            int *order = (int *)malloc(sizeof(int) * (size_t)(n > 0 ? n : 1));
            if (order == NULL) { fprintf(stderr, "out of memory\n"); exit(2); }
            for (int i = 0; i < n; i++) order[i] = i;
            for (int i = 1; i < n; i++) {
                for (int j = i; j > 0 && strcmp(d->fields[order[j]].name, d->fields[order[j - 1]].name) < 0; j--) {
                    int tmp = order[j]; order[j] = order[j - 1]; order[j - 1] = tmp;
                }
            }
            ltvBufAppend(b, "{");
            for (int i = 0; i < n; i++) {
                int idx = order[i];
                if (i > 0) ltvBufAppend(b, ",");
                ltvBufQuote(b, d->fields[idx].name);
                ltvBufAppend(b, ":");
                ltvJsonAppend(b, &v->fields.vals[idx], d->fields[idx].desc);
            }
            ltvBufAppend(b, "}");
            free(order);
            break;
        }
        case 9: {
            ltvBufAppend(b, "[");
            for (int i = 0; i < v->keys.len; i++) {
                if (i > 0) ltvBufAppend(b, ",");
                ltvBufAppend(b, "[");
                ltvJsonAppend(b, &v->keys.items[i], d->key);
                ltvBufAppend(b, ",");
                ltvJsonAppend(b, &v->vals.items[i], d->value);
                ltvBufAppend(b, "]");
            }
            ltvBufAppend(b, "]");
            break;
        }
        case 10: {
            LtvDesc strdesc; memset(&strdesc, 0, sizeof(strdesc)); strdesc.kind = 2;
            ltvBufAppend(b, "[");
            for (int i = 0; i < v->keys.len; i++) {
                if (i > 0) ltvBufAppend(b, ",");
                ltvBufAppend(b, "[");
                ltvJsonAppend(b, &v->keys.items[i], &strdesc);
                ltvBufAppend(b, ",");
                ltvJsonAppend(b, &v->vals.items[i], d->value);
                ltvBufAppend(b, "]");
            }
            ltvBufAppend(b, "]");
            break;
        }
        case 11:
            ltvBufAppend(b, "[");
            for (int i = 0; i < v->items.len; i++) {
                if (i > 0) ltvBufAppend(b, ",");
                ltvJsonAppend(b, &v->items.items[i], d->item);
            }
            ltvBufAppend(b, "]");
            break;
        default:
            if (v->payload.len == 0) {
                char namebuf[256];
                snprintf(namebuf, sizeof(namebuf), "%s.%s", ltvEnumShort(d->name), v->tag);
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
        Desc::Map(key, value) => format!(
            "(LtvDesc){{ .kind = 9, .key = &{}, .value = &{} }}",
            c_desc_lit(key),
            c_desc_lit(value)
        ),
        Desc::Dict(value) => format!("(LtvDesc){{ .kind = 10, .value = &{} }}", c_desc_lit(value)),
        Desc::Set(inner) => format!("(LtvDesc){{ .kind = 11, .item = &{} }}", c_desc_lit(inner)),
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
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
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
                double_quote(qualified_name),
                arr,
                variants.len()
            )
        }

        Desc::Stop => "(LtvDesc){ .kind = 12 }".to_string(),
    }
}

fn c_desc_ptr(n: &DescNode) -> String {
    format!("&{}", c_desc_lit(n))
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

fn c_to_body(nodes: &[DescNode], id: usize, idx: usize, prefix: &str) -> String {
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
        Desc::Str => match &node.ty {
            lt_hir::Ty::Text(lt_hir::TextType::Ascii) => format!("return ltvToAscii(*{v});"),
            lt_hir::Ty::Text(lt_hir::TextType::Utf8) => format!("return ltvToUtf8(*{v});"),
            _ if node.target_ty == "lt_ascii" => format!("return ltvToAscii(*{v});"),
            _ if node.target_ty == "lt_utf8" => format!("return ltvToUtf8(*{v});"),
            _ => format!("return ltvStrVal({v});"),
        },
        Desc::Unit => "return;".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            let ety = inner.target_ty.clone();
            let out_ty = node.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_LIST) {{ fprintf(stderr, \"expected list\\n\"); exit(2); }}\n    {out_ty} out = lt_list_new(sizeof({ety}));\n    for (int i = 0; i < {v}->items.len; i++) {{\n        {ety} item = {prefix}{cid}(&{v}->items.items[i]);\n        out = lt_list_push(out, &item);\n    }}\n    return out;"
            )
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            let kty = key.target_ty.clone();
            let vty = value.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_MAP) {{ fprintf(stderr, \"expected map\\n\"); exit(2); }}\n    lt_map out = lt_map_new(sizeof({kty}), sizeof({vty}), &ltvKeyEq_{idx}_{kid}, &ltvKeyCmp_{idx}_{kid});\n    for (int i = 0; i < {v}->keys.len; i++) {{\n        {kty} k = {prefix}{kid}(&{v}->keys.items[i]);\n        {vty} val = {prefix}{vid}(&{v}->vals.items[i]);\n        out = lt_map_insert(out, &k, &val);\n    }}\n    return out;"
            )
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            let vty = value.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_DICT) {{ fprintf(stderr, \"expected dict\\n\"); exit(2); }}\n    lt_dict out = lt_dict_new(sizeof({vty}));\n    for (int i = 0; i < {v}->keys.len; i++) {{\n        lt_utf8 k = ltvToUtf8({v}->keys.items[i]);\n        {vty} val = {prefix}{vid}(&{v}->vals.items[i]);\n        out = lt_dict_insert(out, k, &val);\n    }}\n    return out;"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            let ity = inner.target_ty.clone();
            format!(
                "if ({v}->k != LTV_K_SET) {{ fprintf(stderr, \"expected set\\n\"); exit(2); }}\n    lt_set out = lt_set_new(sizeof({ity}), &ltvKeyCmp_{idx}_{iid});\n    for (int i = 0; i < {v}->items.len; i++) {{\n        {ity} item = {prefix}{iid}(&{v}->items.items[i]);\n        out = lt_set_insert(out, &item);\n    }}\n    return out;"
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
        Desc::Struct { fields, .. } => {
            let ty = node.target_ty.clone();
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
        Desc::Stop => "fprintf(stderr, \"recursive descriptor cutoff\\n\"); exit(2);".to_string(),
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
        Desc::Str => match &node.ty {
            lt_hir::Ty::Text(lt_hir::TextType::Ascii) => format!("return ltvFromAscii({x});"),
            lt_hir::Ty::Text(lt_hir::TextType::Utf8) => format!("return ltvFromUtf8({x});"),
            _ if node.target_ty == "lt_ascii" => format!("return ltvFromAscii({x});"),
            _ if node.target_ty == "lt_utf8" => format!("return ltvFromUtf8({x});"),
            _ => format!("return ltvStr({x});"),
        },
        Desc::Unit => "return ltvUnit();".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            let ety = inner.target_ty.clone();
            format!(
                "LVal out = ltvList();\n    lt_list lx = {x};\n    for (size_t i = 0; i < lt_list_len(&lx); i++) {{\n        {ety} item;\n        memcpy(&item, lt_list_at(&lx, i), sizeof(item));\n        ltvListAdd(&out.items, {prefix}{cid}(item));\n    }}\n    return out;"
            )
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            let kty = key.target_ty.clone();
            let vty = value.target_ty.clone();
            format!(
                "LVal out = ltvMapNew();\n    lt_map mx = {x};\n    for (size_t i = 0; i < mx.len; i++) {{\n        {kty} k;\n        {vty} val;\n        memcpy(&k, mx.keys + i * mx.ksize, sizeof(k));\n        memcpy(&val, mx.vals + i * mx.vsize, sizeof(val));\n        ltvMapInsert(&out, {prefix}{kid}(k), {prefix}{vid}(val));\n    }}\n    return out;"
            )
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            let vty = value.target_ty.clone();
            format!(
                "LVal out = ltvDictNew();\n    lt_dict dx = {x};\n    for (size_t i = 0; i < dx.len; i++) {{\n        {vty} val;\n        memcpy(&val, dx.vals + i * dx.vsize, sizeof(val));\n        ltvDictInsert(&out, ltvFromUtf8(dx.keys[i]), {prefix}{vid}(val));\n    }}\n    return out;"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            let ity = inner.target_ty.clone();
            format!(
                "LVal out = ltvSetNew();\n    lt_set sx = {x};\n    for (size_t i = 0; i < sx.len; i++) {{\n        {ity} item;\n        memcpy(&item, sx.data + i * sx.elem_size, sizeof(item));\n        ltvSetAdd(&out, {prefix}{iid}(item));\n    }}\n    return out;"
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
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
            let mut body = String::from("switch (x.tag) {\n");
            for (idx, (vname, payload)) in variants.iter().enumerate() {
                if payload.is_empty() {
                    body.push_str(&format!(
                        "        case {}: return ltvVariant({}, {});\n",
                        idx,
                        double_quote(qualified_name),
                        double_quote(vname)
                    ));
                } else {
                    let member = lt_emit_c::c_ident(vname);
                    body.push_str(&format!(
                        "        case {}: {{\n            LVal out = ltvVariant({}, {});\n",
                        idx,
                        double_quote(qualified_name),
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
        Desc::Stop => "fprintf(stderr, \"recursive descriptor cutoff\\n\"); exit(2);".to_string(),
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
    let mut cb_nodes: BTreeSet<usize> = BTreeSet::new();
    for node in &nodes {
        match &node.desc {
            Desc::Map(key, _) => {
                cb_nodes.insert(child_id(&nodes, key));
            }
            Desc::Set(inner) => {
                cb_nodes.insert(child_id(&nodes, inner));
            }
            _ => {}
        }
    }
    for (nid, node) in nodes.iter().enumerate() {
        let ty = if matches!(node.desc, Desc::Unit) {
            "void".to_string()
        } else {
            node.target_ty.clone()
        };
        out.push_str(&format!("static {ty} ltvTo_{idx}_{nid}(const LVal *v);\n"));
        out.push_str(&format!("static LVal ltvFrom_{idx}_{nid}({ty} x);\n"));
    }
    for cid in &cb_nodes {
        out.push_str(&format!(
            "static bool ltvKeyEq_{idx}_{cid}(const void *pa, const void *pb);\n"
        ));
        out.push_str(&format!(
            "static int ltvKeyCmp_{idx}_{cid}(const void *pa, const void *pb);\n"
        ));
    }
    for cid in &cb_nodes {
        let ty = nodes[*cid].target_ty.clone();
        if ty == "void" {
            out.push_str(&format!(
                "static bool ltvKeyEq_{idx}_{cid}(const void *pa, const void *pb) {{ (void)pa; (void)pb; return true; }}\nstatic int ltvKeyCmp_{idx}_{cid}(const void *pa, const void *pb) {{ (void)pa; (void)pb; return 0; }}\n"
            ));
        } else {
            out.push_str(&format!(
                "static bool ltvKeyEq_{idx}_{cid}(const void *pa, const void *pb) {{\n    {ty} a; {ty} b;\n    memcpy(&a, pa, sizeof({ty}));\n    memcpy(&b, pb, sizeof({ty}));\n    LVal la = ltvFrom_{idx}_{cid}(a);\n    LVal lb = ltvFrom_{idx}_{cid}(b);\n    return ltvEqRaw(&la, &lb);\n}}\nstatic int ltvKeyCmp_{idx}_{cid}(const void *pa, const void *pb) {{\n    {ty} a; {ty} b;\n    memcpy(&a, pa, sizeof({ty}));\n    memcpy(&b, pb, sizeof({ty}));\n    LVal la = ltvFrom_{idx}_{cid}(a);\n    LVal lb = ltvFrom_{idx}_{cid}(b);\n    return (int)ltvCmp(la, lb);\n}}\n"
            ));
        }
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
            c_to_body(&nodes, nid, idx, &format!("ltvTo_{idx}_"))
        ));
        out.push_str(&format!(
            "static LVal ltvFrom_{idx}_{nid}({ty} x) {{\n    {}\n}}\n",
            c_from_body(&nodes, nid, &format!("ltvFrom_{idx}_"))
        ));
    }

    out.push_str(&format!(
        "static void ltvRun_{}(const LVal *args, int64_t *failOut, int64_t *reqMaskOut, bool *reqOut) {{\n",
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
                "    if (!{}) {{ *failOut = 0; *reqMaskOut = 0; *reqOut = false; return; }}\n",
                syntax.clause_eval(&code)
            ));
        }
    }
    out.push_str("    int64_t reqMask = 0;\n");
    for (k, c) in proc.requires.iter().enumerate() {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if ({}) reqMask |= {};\n",
            syntax.clause_eval(&code),
            1usize << k
        ));
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "    if (!{}) {{ *failOut = 0; *reqMaskOut = reqMask; *reqOut = false; return; }}\n",
            syntax.clause_eval(&code)
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        let nid = child_id(&nodes, &p.node);
        arg_exprs.push(format!("ltvTo_{idx}_{nid}(&a{})", i));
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
        out.push_str("    *failOut = 0; *reqMaskOut = reqMask; *reqOut = true;\n}\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        out.push_str("    int64_t fail = 0;\n");
        for (k, c) in checks.iter().enumerate() {
            out.push_str(&format!(
                "    if (!({})) fail |= {};\n",
                syntax.clause_eval(c),
                1usize << k
            ));
        }
        out.push_str("    *failOut = fail; *reqMaskOut = reqMask; *reqOut = true;\n}\n");
    }

    let n = proc.params.len();
    let slots = n.max(1);
    out.push_str(&format!(
        "static void ltvShrink_{}(const LVal *args, LVal *out, int n, int64_t targetMask) {{\n",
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
        "                int64_t fail, reqMask;\n                bool req;\n                ltvRun_{}(trial, &fail, &reqMask, &req);\n                (void)reqMask;\n",
        idx
    ));
    out.push_str("                if (req && (fail & targetMask) != 0) {\n                    memcpy(best, trial, sizeof(LVal) * (size_t)n);\n                    improved = true;\n                    break;\n                }\n");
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
        "    int n = {};\n    (void)n;\n    LVal args[{}];\n    LVal first[{}];\n    bool hasFirst = false;\n",
        n, slots, slots
    ));
    out.push_str("    int64_t accepted = 0, attemptsDone = 0;\n");
    for k in 0..proc.requires.len() {
        out.push_str(&format!("    int64_t reqSatisfied_{k} = 0;\n"));
    }
    for k in 0..proc.ensures.len() {
        out.push_str(&format!(
            "    bool failed_{k} = false;\n    bool hasShrunk_{k} = false;\n    LVal shrunk_{k}[{}];\n",
            slots
        ));
    }
    out.push_str(&format!(
        "    for (int64_t attempt = 0; attempt < {}; attempt++) {{\n",
        spec.attempts
    ));
    out.push_str("        attemptsDone += 1;\n");
    out.push_str("        for (int i = 0; i < n; i++) args[i] = ltvGen(&rng, descs[i]);\n");
    out.push_str(&format!(
        "        int64_t fail, reqMask;\n        bool req;\n        ltvRun_{}(args, &fail, &reqMask, &req);\n        (void)fail;\n        (void)reqMask;\n",
        idx
    ));
    for k in 0..proc.requires.len() {
        out.push_str(&format!(
            "        if ((reqMask & {}) != 0) reqSatisfied_{k} += 1;\n",
            1usize << k
        ));
    }
    out.push_str("        if (!req) continue;\n        accepted += 1;\n");
    out.push_str("        if (!hasFirst) { if (n > 0) memcpy(first, args, sizeof(LVal) * (size_t)n); hasFirst = true; }\n");
    for k in 0..proc.ensures.len() {
        let mask = 1usize << k;
        out.push_str(&format!(
            "        if (!failed_{k} && (fail & {mask}) != 0) {{ failed_{k} = true; ltvShrink_{idx}(args, shrunk_{k}, n, {mask}); hasShrunk_{k} = true; }}\n"
        ));
    }
    if !proc.ensures.is_empty() {
        let all: Vec<String> = (0..proc.ensures.len())
            .map(|k| format!("failed_{k}"))
            .collect();
        out.push_str(&format!("        if ({}) break;\n", all.join(" && ")));
    }
    out.push_str("    }\n");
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
    if proc.api {
        out.push_str("    char *witnessJson = NULL;\n    bool hasWitness = false;\n    if (hasFirst) { witnessJson = n > 0 ? ltvJsonObjN(names, first, argDescs, n) : ltvDup(\"{}\"); hasWitness = true; }\n");
    } else {
        out.push_str("    char *witnessJson = NULL;\n    bool hasWitness = false;\n");
    }
    for (k, c) in proc.requires.iter().enumerate() {
        out.push_str(&format!(
            "    const char *reqStatus_{k} = \"tested\";\n    const char *reqReason_{k} = \"\";\n    bool reqHasReason_{k} = false;\n"
        ));
        out.push_str(&format!(
            "    if (reqSatisfied_{k} == 0) {{ reqStatus_{k} = \"failed\"; reqReason_{k} = \"no_accepted_samples\"; reqHasReason_{k} = true; }} else if (reqSatisfied_{k} < {}) {{ reqStatus_{k} = \"unknown\"; reqReason_{k} = \"under-sampled\"; reqHasReason_{k} = true; }}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "    if (strcmp(reqStatus_{k}, \"tested\") == 0) reqStatus_{k} = \"assumed\";\n"
            ));
        }
        out.push_str(&format!(
            "    ltvEmitResult({}, reqStatus_{k}, {}, attemptsDone, accepted, {}, \"\", false, witnessJson == NULL ? \"\" : witnessJson, hasWitness, reqReason_{k}, reqHasReason_{k});\n    if (strcmp(reqStatus_{k}, \"failed\") == 0) ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for (k, c) in proc.ensures.iter().enumerate() {
        out.push_str(&format!(
            "    const char *status_{k} = \"tested\";\n    const char *reason_{k} = \"\";\n    bool hasReason_{k} = false;\n"
        ));
        out.push_str(&format!(
            "    if (failed_{k} && hasShrunk_{k}) {{ status_{k} = \"failed\"; }} else if (accepted == 0) {{ status_{k} = \"failed\"; reason_{k} = \"no_accepted_samples\"; hasReason_{k} = true; }} else if (accepted < {}) {{ status_{k} = \"unknown\"; reason_{k} = \"under-sampled\"; hasReason_{k} = true; }}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "    if (strcmp(status_{k}, \"tested\") == 0) status_{k} = \"assumed\";\n"
            ));
        }
        out.push_str(&format!(
            "    char *shrunkJson_{k} = NULL;\n    if (hasShrunk_{k}) shrunkJson_{k} = n > 0 ? ltvJsonObjN(names, shrunk_{k}, argDescs, n) : ltvDup(\"{{}}\");\n"
        ));
        out.push_str(&format!(
            "    ltvEmitResult({}, status_{k}, {}, attemptsDone, accepted, {}, shrunkJson_{k} == NULL ? \"\" : shrunkJson_{k}, hasShrunk_{k}, witnessJson == NULL ? \"\" : witnessJson, hasWitness, reason_{k}, hasReason_{k});\n    if (strcmp(status_{k}, \"failed\") == 0) ltvFailedCount += 1;\n",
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
    body.push_str("#define _POSIX_C_SOURCE 200809L\n#include <stdbool.h>\n#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <setjmp.h>\n#include <string.h>\n#include \"lt_api.h\"\n\n");
    body.push_str(LIB);
    body.push_str("static int ltvEnumOrder(const char *name, const char *tag) {\n");
    for (name, tags) in enum_order_table(spec, pkg) {
        body.push_str(&format!(
            "    if (strcmp(name, {}) == 0) {{\n",
            double_quote(&name)
        ));
        for (idx, tag) in tags.iter().enumerate() {
            body.push_str(&format!(
                "        if (strcmp(tag, {}) == 0) return {};\n",
                double_quote(tag),
                idx
            ));
        }
        body.push_str("    }\n");
    }
    body.push_str("    return -1;\n}\n");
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn c_helpers_shrink_utf8_and_resolve_map_from_fields_by_precedence() {
        if !Command::new("cc")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            eprintln!("cc unavailable; skipping C helper unit test");
            return;
        }
        let source = format!(
            r#"#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <setjmp.h>
#include <string.h>

typedef struct {{ uint64_t hi; uint64_t lo; }} lt_i128;
typedef lt_i128 lt_u128;
typedef struct {{ const uint8_t *data; size_t len; }} lt_utf8;
typedef lt_utf8 lt_ascii;
static int ltvEnumOrder(const char *name, const char *tag) {{ (void)name; (void)tag; return -1; }}
{lib}
int main(void) {{
    LtvDesc strdesc = {{0}};
    strdesc.kind = 2;
    LVal e_acute = ltvStrLen("\xC3\xA9", 2);
    LValList shr = ltvShrinkValue(e_acute, &strdesc);
    if (shr.len != 1 || shr.items[0].k != LTV_K_STR || shr.items[0].slen != 0) return 10;
    LVal a_e_acute = ltvStrLen("a\xC3\xA9", 3);
    shr = ltvShrinkValue(a_e_acute, &strdesc);
    bool saw_empty = false, saw_a = false;
    for (int i = 0; i < shr.len; i++) {{
        if (shr.items[i].k != LTV_K_STR) return 11;
        if (shr.items[i].slen == 0) saw_empty = true;
        if (shr.items[i].slen == 1 && shr.items[i].s[0] == 'a') saw_a = true;
        if (shr.items[i].slen == 1 && (unsigned char)shr.items[i].s[0] >= 0x80) return 12;
    }}
    if (!saw_empty || !saw_a) return 13;

    LVal one = ltvIntN(1), two = ltvIntN(2);
    LVal e1 = ltvStruct("Entry");
    ltvFieldsAdd(&e1.fields, "first", one);
    ltvFieldsAdd(&e1.fields, "key", two);
    ltvFieldsAdd(&e1.fields, "second", ltvStr("first-val"));
    ltvFieldsAdd(&e1.fields, "value", ltvStr("key-val"));
    LVal entries = ltvList();
    ltvListAdd(&entries.items, e1);
    LVal map = ltvMapFrom(entries);
    if (map.k != LTV_K_MAP || map.keys.len != 1) return 20;
    if (ltvIntAsI128(map.keys.items[0].n) != 2) return 21;
    if (strcmp(ltvStrVal(&map.vals.items[0]), "key-val") != 0) return 22;

    LVal e2 = ltvStruct("Entry");
    ltvFieldsAdd(&e2.fields, "key", two);
    ltvFieldsAdd(&e2.fields, "first", one);
    ltvFieldsAdd(&e2.fields, "value", ltvStr("key-val"));
    ltvFieldsAdd(&e2.fields, "second", ltvStr("first-val"));
    entries = ltvList();
    ltvListAdd(&entries.items, e2);
    map = ltvMapFrom(entries);
    if (map.keys.len != 1 || ltvIntAsI128(map.keys.items[0].n) != 2) return 30;
    if (strcmp(ltvStrVal(&map.vals.items[0]), "key-val") != 0) return 31;

    LVal e3 = ltvStruct("Entry");
    ltvFieldsAdd(&e3.fields, "first", one);
    ltvFieldsAdd(&e3.fields, "second", ltvStr("first-val"));
    entries = ltvList();
    ltvListAdd(&entries.items, e3);
    map = ltvMapFrom(entries);
    if (map.keys.len != 1 || ltvIntAsI128(map.keys.items[0].n) != 1) return 40;
    if (strcmp(ltvStrVal(&map.vals.items[0]), "first-val") != 0) return 41;
    return 0;
}}
"#,
            lib = LIB
        );
        let dir = std::env::temp_dir().join(format!(
            "lt-verify-c-helper-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let c_path = dir.join("helper_test.c");
        let exe_path = dir.join("helper_test");
        std::fs::write(&c_path, source).unwrap();
        let compile = Command::new("cc")
            .args(["-std=c11", "-O0", "-o"])
            .arg(&exe_path)
            .arg(&c_path)
            .output()
            .unwrap();
        assert!(
            compile.status.success(),
            "C helper compile failed: {}",
            String::from_utf8_lossy(&compile.stderr)
        );
        let run = Command::new(&exe_path).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            run.status.code(),
            Some(0),
            "C helper assertions failed: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
