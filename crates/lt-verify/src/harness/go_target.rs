use super::*;

struct GoSyntax;

impl Syntax for GoSyntax {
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
        format!("ltvAndFn({}, func() LVal {{ return {} }})", l, r)
    }
    fn or_expr(&self, l: &str, r: &str) -> String {
        format!("ltvOrFn({}, func() LVal {{ return {} }})", l, r)
    }
    fn if_expr(&self, c: &str, t: &str, f: &str) -> String {
        format!(
            "ltvIfFn({}, func() LVal {{ return {} }}, func() LVal {{ return {} }})",
            c, t, f
        )
    }
    fn list_lit(&self, items: &[String]) -> String {
        format!("ltvList([]LVal{{{}}})", items.join(", "))
    }
    fn variant_lit(&self, name: &str, tag: &str, payload: &[String]) -> String {
        format!(
            "ltvVariant({}, {}, []LVal{{{}}})",
            self.quote(name),
            self.quote(tag),
            payload.join(", ")
        )
    }
    fn struct_lit(&self, name: &str, fields: &[(String, String)]) -> String {
        let fields = fields
            .iter()
            .map(|(fname, val)| format!("ltvPair({}, {})", double_quote(fname), val))
            .collect::<Vec<_>>()
            .join(", ");
        format!("ltvStruct({}, []LtvPair{{{}}})", self.quote(name), fields)
    }
    fn let_expr(&self, name: &str, value: &str, body: &str) -> String {
        format!("func({name} LVal) LVal {{ return {body} }}({value})")
    }
    fn clause_eval(&self, code: &str) -> String {
        format!("ltvClause(func() LVal {{ return {code} }})")
    }
    fn lambda_expr(&self, _id: usize, body: &str, captures: &[String]) -> String {
        format!(
            "ltvClosure(func(args []LVal, env []LVal) LVal {{ return {} }}, []LVal{{{}}})",
            body,
            captures.join(", ")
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
type LVal struct {
	K int
	N *big.Int
	B bool
	S string
	Items []LVal
	Entries []LtvEntry
	Name string
	Fields []LtvPair
	Tag string
	Payload []LVal
	Fn func(args []LVal, env []LVal) LVal
	Env []LVal
}

type LtvEntry struct {
	Key LVal
	Val LVal
}

const (
	ltvKInt = 0
	ltvKBool = 1
	ltvKStr = 2
	ltvKUnit = 3
	ltvKList = 4
	ltvKStruct = 5
	ltvKVariant = 6
	ltvKMap = 7
	ltvKDict = 8
	ltvKSet = 9
	ltvKClosure = 10
)

type LtvPair struct {
	Name string
	Val  LVal
}

func ltvPair(name string, v LVal) LtvPair { return LtvPair{Name: name, Val: v} }

func ltvBig(s string) *big.Int {
	n, ok := new(big.Int).SetString(s, 10)
	if !ok {
		panic("invalid integer literal: " + s)
	}
	return n
}
func ltvIntN(n *big.Int) LVal { return LVal{K: ltvKInt, N: new(big.Int).Set(n)} }
func ltvInt64(n int64) LVal { return LVal{K: ltvKInt, N: big.NewInt(n)} }
func ltvIntS(s string) LVal { return ltvIntN(ltvBig(s)) }
func ltvBool(b bool) LVal { return LVal{K: ltvKBool, B: b} }
func ltvStr(s string) LVal { return LVal{K: ltvKStr, S: s} }
func ltvUnit() LVal { return LVal{K: ltvKUnit} }
func ltvList(items []LVal) LVal { return LVal{K: ltvKList, Items: items} }
func ltvStruct(name string, fields []LtvPair) LVal { return LVal{K: ltvKStruct, Name: name, Fields: fields} }
func ltvVariant(name, tag string, payload []LVal) LVal {
	return LVal{K: ltvKVariant, Name: name, Tag: tag, Payload: payload}
}
func ltvClosure(fn func(args []LVal, env []LVal) LVal, env []LVal) LVal {
	return LVal{K: ltvKClosure, Fn: fn, Env: env}
}
func ltvCall(fn LVal, args []LVal) LVal { return fn.Fn(args, fn.Env) }
func ltvArg(args []LVal, index int) LVal { return args[index] }
func ltvEnv(env []LVal, index int) LVal { return env[index] }
func ltvEnumShort(name string) string {
	if i := strings.LastIndex(name, "::"); i >= 0 { return name[i+2:] }
	return name
}
func ltvSome(v LVal) LVal { return ltvVariant("Option", "Some", []LVal{v}) }
func ltvNone() LVal { return ltvVariant("Option", "None", nil) }
func ltvOk(v LVal) LVal { return ltvVariant("Result", "Ok", []LVal{v}) }
func ltvErr(v LVal) LVal { return ltvVariant("Result", "Err", []LVal{v}) }

func ltvMapInsert(entries *[]LtvEntry, key LVal, value LVal) {
	for i := range *entries {
		if ltvEqRaw((*entries)[i].Key, key) {
			(*entries)[i] = LtvEntry{Key: key, Val: value}
			return
		}
	}
	index := 0
	for index < len(*entries) && ltvCmp((*entries)[index].Key, key) < 0 {
		index++
	}
	*entries = append(*entries, LtvEntry{})
	copy((*entries)[index+1:], (*entries)[index:])
	(*entries)[index] = LtvEntry{Key: key, Val: value}
}

func ltvDictInsert(entries *[]LtvEntry, key LVal, value LVal) {
	for i := range *entries {
		if ltvEqRaw((*entries)[i].Key, key) {
			(*entries)[i] = LtvEntry{Key: key, Val: value}
			return
		}
	}
	*entries = append(*entries, LtvEntry{Key: key, Val: value})
}

func ltvMapOf(entries []LtvEntry) LVal {
	out := []LtvEntry{}
	for _, entry := range entries {
		ltvMapInsert(&out, entry.Key, entry.Val)
	}
	return LVal{K: ltvKMap, Entries: out}
}

func ltvDictOf(entries []LtvEntry) LVal {
	out := []LtvEntry{}
	for _, entry := range entries {
		ltvDictInsert(&out, entry.Key, entry.Val)
	}
	return LVal{K: ltvKDict, Entries: out}
}

func ltvSetOf(items []LVal) LVal {
	out := []LVal{}
	for _, item := range items {
		found := false
		for _, existing := range out {
			if ltvEqRaw(existing, item) {
				found = true
				break
			}
		}
		if !found {
			out = append(out, item)
		}
	}
	for i := 1; i < len(out); i++ {
		for j := i; j > 0 && ltvCmp(out[j], out[j-1]) < 0; j-- {
			out[j], out[j-1] = out[j-1], out[j]
		}
	}
	return LVal{K: ltvKSet, Items: out}
}

func ltvPairEntries(items LVal) []LtvEntry {
	if items.K != ltvKList {
		panic("expected list for map/dict literal")
	}
	out := make([]LtvEntry, 0, len(items.Items))
	for _, pair := range items.Items {
		if pair.K != ltvKList || len(pair.Items) != 2 {
			panic("expected entry pair")
		}
		out = append(out, LtvEntry{Key: pair.Items[0], Val: pair.Items[1]})
	}
	return out
}

func ltvMap(items LVal) LVal { return ltvMapOf(ltvPairEntries(items)) }
func ltvDict(items LVal) LVal { return ltvDictOf(ltvPairEntries(items)) }
func ltvSet(items LVal) LVal {
	if items.K != ltvKList {
		panic("expected list for set literal")
	}
	return ltvSetOf(items.Items)
}

func ltvMapFrom(items LVal) LVal {
	if items.K != ltvKList {
		panic("map.from expects a list of entries")
	}
	entries := make([]LtvEntry, 0, len(items.Items))
	for _, item := range items.Items {
		if item.K == ltvKStruct {
			var key, value LVal
			hasKey, hasValue := false, false
			for _, f := range item.Fields {
				if f.Name == "key" || (f.Name == "first" && !hasKey) {
					key, hasKey = f.Val, true
				}
				if f.Name == "value" || (f.Name == "second" && !hasValue) {
					value, hasValue = f.Val, true
				}
			}
			if !hasKey || !hasValue {
				panic("map.from entry is missing key/value")
			}
			entries = append(entries, LtvEntry{Key: key, Val: value})
		} else if item.K == ltvKList && len(item.Items) == 2 {
			entries = append(entries, LtvEntry{Key: item.Items[0], Val: item.Items[1]})
		} else {
			panic("map.from expects Entry(key, value) values")
		}
	}
	return ltvMapOf(entries)
}

func ltvPatNullary(v LVal, name string) bool {
	return !(v.K == ltvKVariant && ltvEnumOrder(v.Name, name) >= 0) || v.Tag == name
}
func ltvPatVariant(v LVal, tag string, argc int) bool {
	return v.K == ltvKVariant && v.Tag == tag && len(v.Payload) == argc
}
func ltvPatNone(v LVal) bool {
	return v.K == ltvKVariant && v.Name == "Option" && v.Tag == "None"
}
func ltvPatStruct(v LVal) bool { return v.K == ltvKStruct }
func ltvHasField(v LVal, name string) bool {
	if v.K != ltvKStruct { return false }
	for _, f := range v.Fields {
		if f.Name == name { return true }
	}
	return false
}
func ltvPatField(v LVal, name string) LVal { return ltvField(v, name) }
func ltvPatPayload(v LVal, index int) LVal {
	if v.K != ltvKVariant || index < 0 || index >= len(v.Payload) {
		panic("expected variant payload")
	}
	return v.Payload[index]
}
func ltvMatchFail() LVal { panic("non-exhaustive match in contract") }

type LtvPropagate struct{ Value LVal }

func ltvTry(v LVal) LVal {
	if v.K == ltvKVariant {
		if (v.Name == "Option" && v.Tag == "Some") || (v.Name == "Result" && v.Tag == "Ok") {
			return v.Payload[0]
		}
		if (v.Name == "Option" && v.Tag == "None") || (v.Name == "Result" && v.Tag == "Err") {
			panic(LtvPropagate{Value: v})
		}
	}
	panic("`?` expects Option or Result")
}
func ltvClause(fn func() LVal) (ok bool) {
	defer func() {
		if r := recover(); r != nil {
			if _, isProp := r.(LtvPropagate); isProp {
				ok = false
				return
			}
			panic(r)
		}
	}()
	return ltvTruth(fn())
}

func ltvNum(v LVal) *big.Int {
	if v.K != ltvKInt {
		panic("expected int LVal")
	}
	return new(big.Int).Set(v.N)
}
func ltvTruth(v LVal) bool {
	if v.K != ltvKBool {
		panic("expected bool LVal")
	}
	return v.B
}
func ltvStrVal(v LVal) string {
	if v.K != ltvKStr {
		panic("expected str LVal")
	}
	return v.S
}
func ltvLen(v LVal) LVal {
	if v.K == ltvKStr {
		return ltvInt64(int64(len([]rune(v.S))))
	}
	if v.K == ltvKList {
		return ltvInt64(int64(len(v.Items)))
	}
	if v.K == ltvKMap || v.K == ltvKDict {
		return ltvInt64(int64(len(v.Entries)))
	}
	if v.K == ltvKSet {
		return ltvInt64(int64(len(v.Items)))
	}
	panic("len unsupported on this value")
}
func ltvField(v LVal, name string) LVal {
	if v.K == ltvKStruct {
		for _, f := range v.Fields {
			if f.Name == name {
				return f.Val
			}
		}
	}
	panic("field unsupported on this value: " + name)
}
func ltvIndex(v LVal, idx LVal) LVal {
	if v.K == ltvKList {
		n := ltvNum(idx)
		if n.Sign() < 0 {
			return ltvNone()
		}
		if !n.IsInt64() || n.Int64() >= int64(len(v.Items)) {
			return ltvNone()
		}
		return ltvSome(v.Items[int(n.Int64())])
	}
	if v.K == ltvKStr {
		n := ltvNum(idx)
		if n.Sign() < 0 {
			return ltvNone()
		}
		chars := []rune(v.S)
		if !n.IsInt64() || n.Int64() >= int64(len(chars)) {
			return ltvNone()
		}
		return ltvSome(ltvStr(string(chars[int(n.Int64())])))
	}
	if v.K == ltvKMap || v.K == ltvKDict {
		for _, entry := range v.Entries {
			if ltvEqRaw(entry.Key, idx) {
				return ltvSome(entry.Val)
			}
		}
		return ltvNone()
	}
	panic("index unsupported on this value")
}
func ltvEqRaw(a, b LVal) bool {
	if a.K != b.K {
		return false
	}
	switch a.K {
	case ltvKInt:
		return a.N.Cmp(b.N) == 0
	case ltvKBool:
		return a.B == b.B
	case ltvKStr:
		return a.S == b.S
	case ltvKUnit:
		return true
	case ltvKList:
		if len(a.Items) != len(b.Items) {
			return false
		}
		for i := range a.Items {
			if !ltvEqRaw(a.Items[i], b.Items[i]) {
				return false
			}
		}
		return true
	case ltvKMap:
		if len(a.Entries) != len(b.Entries) {
			return false
		}
		for i := range a.Entries {
			if !ltvEqRaw(a.Entries[i].Key, b.Entries[i].Key) || !ltvEqRaw(a.Entries[i].Val, b.Entries[i].Val) {
				return false
			}
		}
		return true
	case ltvKDict:
		if len(a.Entries) != len(b.Entries) {
			return false
		}
		for _, entry := range a.Entries {
			found := false
			for _, other := range b.Entries {
				if ltvEqRaw(entry.Key, other.Key) && ltvEqRaw(entry.Val, other.Val) {
					found = true
					break
				}
			}
			if !found {
				return false
			}
		}
		return true
	case ltvKSet:
		if len(a.Items) != len(b.Items) {
			return false
		}
		for i := range a.Items {
			found := false
			for j := range b.Items {
				if ltvEqRaw(a.Items[i], b.Items[j]) {
					found = true
					break
				}
			}
			if !found {
				return false
			}
		}
		return true
	case ltvKStruct:
		if a.Name != b.Name || len(a.Fields) != len(b.Fields) {
			return false
		}
		for i := range a.Fields {
			if a.Fields[i].Name != b.Fields[i].Name || !ltvEqRaw(a.Fields[i].Val, b.Fields[i].Val) {
				return false
			}
		}
		return true
	default:
		if a.Name != b.Name || a.Tag != b.Tag || len(a.Payload) != len(b.Payload) {
			return false
		}
		for i := range a.Payload {
			if !ltvEqRaw(a.Payload[i], b.Payload[i]) {
				return false
			}
		}
		return true
	}
}
func ltvEq(a, b LVal) LVal { return ltvBool(ltvEqRaw(a, b)) }
func ltvNot(a LVal) LVal { return ltvBool(!ltvTruth(a)) }
func ltvNe(a, b LVal) LVal { return ltvNot(ltvEq(a, b)) }
func ltvRank(v LVal) int {
	switch v.K {
	case ltvKInt:
		return 0
	case ltvKBool:
		return 1
	case ltvKStr:
		return 2
	case ltvKUnit:
		return 3
	case ltvKList:
		return 4
	case ltvKMap:
		return 5
	case ltvKDict:
		return 6
	case ltvKSet:
		return 7
	case ltvKStruct:
		return 8
	default:
		return 9
	}
}
func ltvCmpSeq(xs, ys []LVal) int {
	n := len(xs)
	if len(ys) < n {
		n = len(ys)
	}
	for i := 0; i < n; i++ {
		if c := ltvCmp(xs[i], ys[i]); c != 0 {
			return c
		}
	}
	if len(xs) < len(ys) {
		return -1
	}
	if len(xs) > len(ys) {
		return 1
	}
	return 0
}
func ltvCmpPairs(xs, ys []LtvEntry) int {
	n := len(xs)
	if len(ys) < n {
		n = len(ys)
	}
	for i := 0; i < n; i++ {
		if c := ltvCmp(xs[i].Key, ys[i].Key); c != 0 {
			return c
		}
		if c := ltvCmp(xs[i].Val, ys[i].Val); c != 0 {
			return c
		}
	}
	if len(xs) < len(ys) {
		return -1
	}
	if len(xs) > len(ys) {
		return 1
	}
	return 0
}
func ltvStrCmp(a, b string) int {
	if a < b {
		return -1
	}
	if a > b {
		return 1
	}
	return 0
}
func ltvCmp(a, b LVal) int {
	ra, rb := ltvRank(a), ltvRank(b)
	if ra != rb {
		if ra < rb { return -1 }
		return 1
	}
	switch a.K {
	case ltvKInt:
		return a.N.Cmp(b.N)
	case ltvKBool:
		if a.B == b.B { return 0 }
		if a.B { return 1 }
		return -1
	case ltvKStr:
		return ltvStrCmp(a.S, b.S)
	case ltvKUnit:
		return 0
	case ltvKList:
		return ltvCmpSeq(a.Items, b.Items)
	case ltvKMap:
		return ltvCmpPairs(a.Entries, b.Entries)
	case ltvKDict:
		left := append([]LtvEntry{}, a.Entries...)
		right := append([]LtvEntry{}, b.Entries...)
		sort.SliceStable(left, func(i, j int) bool { return ltvCmp(left[i].Key, left[j].Key) < 0 })
		sort.SliceStable(right, func(i, j int) bool { return ltvCmp(right[i].Key, right[j].Key) < 0 })
		return ltvCmpPairs(left, right)
	case ltvKSet:
		return ltvCmpSeq(a.Items, b.Items)
	case ltvKStruct:
		if c := ltvStrCmp(a.Name, b.Name); c != 0 { return c }
		av := make([]LVal, len(a.Fields))
		bv := make([]LVal, len(b.Fields))
		for i := range a.Fields { av[i] = a.Fields[i].Val }
		for i := range b.Fields { bv[i] = b.Fields[i].Val }
		return ltvCmpSeq(av, bv)
	default:
		if c := ltvStrCmp(a.Name, b.Name); c != 0 { return c }
		ao, bo := ltvEnumOrder(a.Name, a.Tag), ltvEnumOrder(b.Name, b.Tag)
		if ao >= 0 && bo >= 0 {
			if ao < bo { return -1 }
			if ao > bo { return 1 }
		} else if c := ltvStrCmp(a.Tag, b.Tag); c != 0 {
			return c
		}
		return ltvCmpSeq(a.Payload, b.Payload)
	}
}
func ltvTrimAscii(value string) string {
	return strings.Trim(value, " \t\n\r")
}
func ltvIsWs(r rune) bool {
	return (r >= 0x0009 && r <= 0x000D) || r == 0x0020 || r == 0x0085 || r == 0x00A0 ||
		r == 0x1680 || (r >= 0x2000 && r <= 0x200A) ||
		r == 0x2028 || r == 0x2029 || r == 0x202F || r == 0x205F || r == 0x3000
}
func ltvBlankLine(line string) bool {
	for _, r := range line { if !ltvIsWs(r) { return false } }
	return true
}
func ltvWsCount(line string) int {
	count := 0
	for _, r := range line {
		if !ltvIsWs(r) { break }
		count++
	}
	return count
}
func ltvParseFixed(base LVal, bits int, signed bool) LVal {
	if base.K != ltvKStr {
		panic("parse expects Utf8")
	}
	t := ltvTrimAscii(base.S)
	if t == "" {
		return ltvNone()
	}
	neg := false
	body := t
	if body[0] == '+' || body[0] == '-' {
		neg = body[0] == '-'
		body = body[1:]
	}
	if body == "" {
		return ltvNone()
	}
	if !signed && neg {
		return ltvNone()
	}
	for _, ch := range body {
		if ch < '0' || ch > '9' {
			return ltvNone()
		}
	}
	sig := strings.TrimLeft(body, "0")
	if sig == "" {
		sig = "0"
	}
	if len(sig) > 39 {
		return ltvNone()
	}
	mag, ok := new(big.Int).SetString(sig, 10)
	if !ok {
		return ltvNone()
	}
	if signed {
		limit := new(big.Int).Lsh(big.NewInt(1), uint(bits-1))
		if neg {
			if mag.Cmp(limit) > 0 {
				return ltvNone()
			}
			return ltvSome(ltvIntN(new(big.Int).Neg(mag)))
		}
		if mag.Cmp(limit) >= 0 {
			return ltvNone()
		}
		return ltvSome(ltvIntN(mag))
	}
	max := new(big.Int).Sub(new(big.Int).Lsh(big.NewInt(1), uint(bits)), big.NewInt(1))
	if mag.Cmp(max) > 0 {
		return ltvNone()
	}
	return ltvSome(ltvIntN(mag))
}
func ltvMethod(base LVal, name string, argList LVal) LVal {
	if argList.K != ltvKList {
		panic("expected method args")
	}
	args := argList.Items
	switch name {
	case "len":
		return ltvLen(base)
	case "get":
		if base.K == ltvKStr {
			n := ltvNum(args[0])
			if n.Sign() < 0 || !n.IsInt64() { return ltvNone() }
			chars := []rune(base.S)
			idx := n.Int64()
			if idx >= int64(len(chars)) { return ltvNone() }
			return ltvSome(ltvInt64(int64(chars[idx])))
		}
		return ltvIndex(base, args[0])
	case "contains":
		switch base.K {
		case ltvKList:
			for i := range base.Items {
				if ltvEqRaw(base.Items[i], args[0]) { return ltvBool(true) }
			}
			return ltvBool(false)
		case ltvKMap, ltvKDict:
			for i := range base.Entries {
				if ltvEqRaw(base.Entries[i].Key, args[0]) { return ltvBool(true) }
			}
			return ltvBool(false)
		case ltvKSet:
			for i := range base.Items {
				if ltvEqRaw(base.Items[i], args[0]) { return ltvBool(true) }
			}
			return ltvBool(false)
		case ltvKStr:
			if args[0].K != ltvKStr { panic("contains expects str") }
			return ltvBool(strings.Contains(base.S, args[0].S))
		default:
			panic("contains unsupported on this value")
		}
	case "contains_key":
		if base.K == ltvKMap || base.K == ltvKDict {
			for i := range base.Entries {
				if ltvEqRaw(base.Entries[i].Key, args[0]) { return ltvBool(true) }
			}
			return ltvBool(false)
		}
		panic("contains_key expects Map or Dict")
	case "keys":
		if base.K == ltvKMap || base.K == ltvKDict {
			out := make([]LVal, 0, len(base.Entries))
			for _, entry := range base.Entries { out = append(out, entry.Key) }
			return ltvList(out)
		}
		panic("keys expects Map or Dict")
	case "values":
		if base.K == ltvKMap || base.K == ltvKDict {
			out := make([]LVal, 0, len(base.Entries))
			for _, entry := range base.Entries { out = append(out, entry.Val) }
			return ltvList(out)
		}
		panic("values expects Map or Dict")
	case "entries":
		if base.K == ltvKMap || base.K == ltvKDict {
			out := make([]LVal, 0, len(base.Entries))
			for _, entry := range base.Entries {
				out = append(out, ltvStruct("Pair", []LtvPair{ltvPair("first", entry.Key), ltvPair("second", entry.Val)}))
			}
			return ltvList(out)
		}
		panic("entries expects Map or Dict")
	case "insert":
		if base.K == ltvKMap && len(args) == 2 {
			next := append([]LtvEntry{}, base.Entries...)
			ltvMapInsert(&next, args[0], args[1])
			return ltvMapOf(next)
		}
		if base.K == ltvKDict && len(args) == 2 {
			next := append([]LtvEntry{}, base.Entries...)
			ltvDictInsert(&next, args[0], args[1])
			return ltvDictOf(next)
		}
		if base.K == ltvKSet && len(args) == 1 {
			next := append([]LVal{}, base.Items...)
			next = append(next, args[0])
			return ltvSetOf(next)
		}
		panic("insert unsupported on this value")
	case "remove":
		if base.K == ltvKMap || base.K == ltvKDict {
			next := []LtvEntry{}
			for _, entry := range base.Entries {
				if !ltvEqRaw(entry.Key, args[0]) { next = append(next, entry) }
			}
			if base.K == ltvKMap { return ltvMapOf(next) }
			return ltvDictOf(next)
		}
		if base.K == ltvKSet {
			next := []LVal{}
			for i := range base.Items {
				if !ltvEqRaw(base.Items[i], args[0]) { next = append(next, base.Items[i]) }
			}
			return ltvSetOf(next)
		}
		panic("remove unsupported on this value")
	case "union", "intersect", "difference":
		if base.K == ltvKSet && args[0].K == ltvKSet {
			right := args[0].Items
			next := []LVal{}
			if name == "union" {
				next = append(next, base.Items...)
				next = append(next, right...)
				return ltvSetOf(next)
			}
			for i := range base.Items {
				found := false
				for j := range right {
					if ltvEqRaw(base.Items[i], right[j]) { found = true; break }
				}
				if (name == "intersect" && found) || (name == "difference" && !found) {
					next = append(next, base.Items[i])
				}
			}
			return ltvSetOf(next)
		}
		panic("set operation expects Set")
	case "is_some":
		return ltvBool(base.K == ltvKVariant && base.Name == "Option" && base.Tag == "Some")
	case "is_none":
		return ltvBool(base.K == ltvKVariant && base.Name == "Option" && base.Tag == "None")
	case "is_ok":
		return ltvBool(base.K == ltvKVariant && base.Name == "Result" && base.Tag == "Ok")
	case "is_err":
		return ltvBool(base.K == ltvKVariant && base.Name == "Result" && base.Tag == "Err")
	case "unwrap_or":
		if base.K == ltvKVariant {
			if (base.Name == "Option" && base.Tag == "Some") || (base.Name == "Result" && base.Tag == "Ok") {
				return base.Payload[0]
			}
			return args[0]
		}
		panic("unwrap_or expects Option or Result")
	case "push":
		if base.K == ltvKList && len(args) == 1 {
			next := append([]LVal{}, base.Items...)
			next = append(next, args[0])
			return ltvList(next)
		}
	case "pop":
		if base.K == ltvKList && len(args) == 0 {
			if len(base.Items) == 0 { return ltvNone() }
			return ltvSome(base.Items[len(base.Items)-1])
		}
	case "reverse":
		if base.K == ltvKList && len(args) == 0 {
			next := append([]LVal{}, base.Items...)
			for i, j := 0, len(next)-1; i < j; i, j = i+1, j-1 { next[i], next[j] = next[j], next[i] }
			return ltvList(next)
		}
	case "concat":
		if base.K == ltvKList && len(args) == 1 && args[0].K == ltvKList {
			next := append([]LVal{}, base.Items...)
			next = append(next, args[0].Items...)
			return ltvList(next)
		}
	case "slice":
		if base.K == ltvKList && len(args) == 2 {
			bound := func(v LVal) int {
				n := ltvNum(v)
				if n.Sign() <= 0 { return 0 }
				if !n.IsInt64() || n.Int64() >= int64(len(base.Items)) { return len(base.Items) }
				return int(n.Int64())
			}
			from, to := bound(args[0]), bound(args[1])
			if from > to { return ltvList([]LVal{}) }
			next := append([]LVal{}, base.Items[from:to]...)
			return ltvList(next)
		}
	case "take":
		if base.K == ltvKList && len(args) == 1 {
			bound := func(v LVal) int {
				n := ltvNum(v)
				if n.Sign() <= 0 { return 0 }
				if !n.IsInt64() || n.Int64() >= int64(len(base.Items)) { return len(base.Items) }
				return int(n.Int64())
			}
			end := bound(args[0])
			next := append([]LVal{}, base.Items[:end]...)
			return ltvList(next)
		}
	case "drop":
		if base.K == ltvKList && len(args) == 1 {
			bound := func(v LVal) int {
				n := ltvNum(v)
				if n.Sign() <= 0 { return 0 }
				if !n.IsInt64() || n.Int64() >= int64(len(base.Items)) { return len(base.Items) }
				return int(n.Int64())
			}
			start := bound(args[0])
			next := append([]LVal{}, base.Items[start:]...)
			return ltvList(next)
		}
	case "flat_map":
		if base.K == ltvKList && len(args) == 1 {
			out := []LVal{}
			for i := range base.Items {
				produced := ltvCall(args[0], []LVal{base.Items[i]})
				if produced.K != ltvKList { panic("flat_map mapper must return list") }
				out = append(out, produced.Items...)
			}
			return ltvList(out)
		}
	case "unique":
		if base.K == ltvKList && len(args) == 0 {
			out := []LVal{}
			for i := range base.Items {
				seen := false
				for j := range out {
					if ltvEqRaw(out[j], base.Items[i]) { seen = true; break }
				}
				if !seen { out = append(out, base.Items[i]) }
			}
			return ltvList(out)
		}
	case "min":
		if base.K == ltvKList && len(args) == 0 {
			if len(base.Items) == 0 { return ltvNone() }
			best := base.Items[0]
			for i := 1; i < len(base.Items); i++ {
				if ltvCmp(base.Items[i], best) < 0 { best = base.Items[i] }
			}
			return ltvSome(best)
		}
	case "max":
		if base.K == ltvKList && len(args) == 0 {
			if len(base.Items) == 0 { return ltvNone() }
			best := base.Items[0]
			for i := 1; i < len(base.Items); i++ {
				if ltvCmp(base.Items[i], best) > 0 { best = base.Items[i] }
			}
			return ltvSome(best)
		}
	case "index_of":
		if base.K == ltvKList && len(args) == 1 {
			for i := range base.Items {
				if ltvEqRaw(base.Items[i], args[0]) { return ltvSome(ltvInt64(int64(i))) }
			}
			return ltvNone()
		}
	case "join":
		if base.K == ltvKList && len(args) == 1 && args[0].K == ltvKStr {
			parts := make([]string, 0, len(base.Items))
			for i := range base.Items {
				if base.Items[i].K != ltvKStr { panic("join expects List<Utf8>") }
				parts = append(parts, base.Items[i].S)
			}
			return ltvStr(strings.Join(parts, args[0].S))
		}
	case "map":
		if len(args) == 1 {
			if base.K == ltvKList {
				out := make([]LVal, 0, len(base.Items))
				for i := range base.Items { out = append(out, ltvCall(args[0], []LVal{base.Items[i]})) }
				return ltvList(out)
			}
			if base.K == ltvKVariant && base.Name == "Option" {
				if base.Tag == "Some" { return ltvSome(ltvCall(args[0], []LVal{base.Payload[0]})) }
				return ltvNone()
			}
			if base.K == ltvKVariant && base.Name == "Result" {
				if base.Tag == "Ok" { return ltvOk(ltvCall(args[0], []LVal{base.Payload[0]})) }
				return base
			}
		}
	case "filter":
		if base.K == ltvKList && len(args) == 1 {
			out := []LVal{}
			for i := range base.Items {
				if ltvTruth(ltvCall(args[0], []LVal{base.Items[i]})) { out = append(out, base.Items[i]) }
			}
			return ltvList(out)
		}
	case "fold":
		if base.K == ltvKList && len(args) == 2 {
			acc := args[0]
			for i := range base.Items { acc = ltvCall(args[1], []LVal{acc, base.Items[i]}) }
			return acc
		}
	case "any", "all":
		if base.K == ltvKList && len(args) == 1 {
			result := name == "all"
			for i := range base.Items {
				ok := ltvTruth(ltvCall(args[0], []LVal{base.Items[i]}))
				if name == "any" && ok { result = true; break }
				if name == "all" && !ok { result = false; break }
			}
			return ltvBool(result)
		}
	case "sort":
		if base.K == ltvKList && len(args) == 0 {
			next := append([]LVal{}, base.Items...)
			sort.SliceStable(next, func(i, j int) bool { return ltvCmp(next[i], next[j]) < 0 })
			return ltvList(next)
		}
	case "sort_by":
		if base.K == ltvKList && len(args) == 1 {
			keyed := make([]LtvEntry, 0, len(base.Items))
			for i := range base.Items {
				keyed = append(keyed, LtvEntry{Key: ltvCall(args[0], []LVal{base.Items[i]}), Val: base.Items[i]})
			}
			sort.SliceStable(keyed, func(i, j int) bool { return ltvCmp(keyed[i].Key, keyed[j].Key) < 0 })
			out := make([]LVal, 0, len(keyed))
			for _, entry := range keyed { out = append(out, entry.Val) }
			return ltvList(out)
		}
	case "enumerate":
		if base.K == ltvKList && len(args) == 0 {
			out := make([]LVal, 0, len(base.Items))
			for i := range base.Items {
				out = append(out, ltvStruct("Pair", []LtvPair{ltvPair("first", ltvInt64(int64(i))), ltvPair("second", base.Items[i])}))
			}
			return ltvList(out)
		}
	case "zip":
		if base.K == ltvKList && len(args) == 1 && args[0].K == ltvKList {
			n := len(base.Items)
			if len(args[0].Items) < n { n = len(args[0].Items) }
			out := make([]LVal, 0, n)
			for i := 0; i < n; i++ {
				out = append(out, ltvStruct("Pair", []LtvPair{ltvPair("first", base.Items[i]), ltvPair("second", args[0].Items[i])}))
			}
			return ltvList(out)
		}
	case "and_then":
		if len(args) == 1 && base.K == ltvKVariant {
			if base.Name == "Option" {
				if base.Tag == "Some" { return ltvCall(args[0], []LVal{base.Payload[0]}) }
				return ltvNone()
			}
			if base.Name == "Result" {
				if base.Tag == "Ok" { return ltvCall(args[0], []LVal{base.Payload[0]}) }
				return base
			}
		}
	case "map_err":
		if len(args) == 1 && base.K == ltvKVariant && base.Name == "Result" {
			if base.Tag == "Err" { return ltvErr(ltvCall(args[0], []LVal{base.Payload[0]})) }
			return base
		}
	}
	if base.K == ltvKStr {
		text := base.S
		switch name {
		case "trim":
			if len(args) == 0 { return ltvStr(ltvTrimAscii(text)) }
		case "trim_indent":
			if len(args) == 0 {
				lines := strings.Split(text, "\n")
				if len(lines) > 0 && lines[0] == "" { lines = lines[1:] }
				for len(lines) > 0 && ltvBlankLine(lines[len(lines)-1]) { lines = lines[:len(lines)-1] }
				cut := -1
				for _, line := range lines {
					if ltvBlankLine(line) { continue }
					n := ltvWsCount(line)
					if cut < 0 || n < cut { cut = n }
				}
				if cut < 0 { cut = 0 }
				out := make([]string, 0, len(lines))
				for _, line := range lines {
					runes := []rune(line)
					if cut < len(runes) { out = append(out, string(runes[cut:])) } else { out = append(out, "") }
				}
				return ltvStr(strings.Join(out, "\n"))
			}
		case "lower":
			if len(args) == 0 {
				return ltvStr(strings.Map(func(r rune) rune { if r >= 'A' && r <= 'Z' { return r + 32 }; return r }, text))
			}
		case "upper":
			if len(args) == 0 {
				return ltvStr(strings.Map(func(r rune) rune { if r >= 'a' && r <= 'z' { return r - 32 }; return r }, text))
			}
		case "chars":
			if len(args) == 0 {
				runes := []rune(text)
				out := make([]LVal, 0, len(runes))
				for _, ch := range runes { out = append(out, ltvStr(string(ch))) }
				return ltvList(out)
			}
		case "split":
			if len(args) == 1 && args[0].K == ltvKStr {
				parts := []string{}
				if args[0].S == "" {
					for _, ch := range text { parts = append(parts, string(ch)) }
				} else {
					parts = strings.Split(text, args[0].S)
				}
				out := make([]LVal, 0, len(parts))
				for _, part := range parts { out = append(out, ltvStr(part)) }
				return ltvList(out)
			}
		case "starts_with", "ends_with":
			if len(args) == 1 && args[0].K == ltvKStr {
				if name == "starts_with" { return ltvBool(strings.HasPrefix(text, args[0].S)) }
				return ltvBool(strings.HasSuffix(text, args[0].S))
			}
		case "replace":
			if len(args) == 2 && args[0].K == ltvKStr && args[1].K == ltvKStr {
				if args[0].S == "" { return ltvStr(text) }
				return ltvStr(strings.ReplaceAll(text, args[0].S, args[1].S))
			}
		case "slice":
			if len(args) == 2 {
				runes := []rune(text)
				start := int(ltvNum(args[0]).Int64())
				end := int(ltvNum(args[1]).Int64())
				if start < 0 { start += len(runes) }
				if end < 0 { end += len(runes) }
				if start < 0 { start = 0 }
				if start > len(runes) { start = len(runes) }
				if end < 0 { end = 0 }
				if end > len(runes) { end = len(runes) }
				if start > end { start = end }
				return ltvStr(string(runes[start:end]))
			}
		case "parse_int":
			if len(args) == 0 {
				n, err := strconv.ParseInt(ltvTrimAscii(text), 10, 64)
				if err != nil { return ltvNone() }
				return ltvSome(ltvInt64(n))
			}
		case "to_ascii", "to_utf8", "to_utf16", "to_utf32":
			if len(args) == 0 {
				if name == "to_ascii" {
					for _, ch := range text { if ch > 0x7F { return ltvNone() } }
				}
				return ltvSome(ltvStr(text))
			}
		}
	}
	if name == "abs" && len(args) == 0 && base.K == ltvKInt {
		n := ltvNum(base)
		return ltvIntN(new(big.Int).Abs(n))
	}
	if name == "ok_or" && len(args) == 1 && base.K == ltvKVariant && base.Name == "Option" {
		if base.Tag == "Some" { return ltvOk(base.Payload[0]) }
		return ltvErr(args[0])
	}
	if name == "filter" && len(args) == 1 && base.K == ltvKVariant && base.Name == "Option" {
		if base.Tag == "None" { return ltvNone() }
		if ltvTruth(ltvCall(args[0], []LVal{base.Payload[0]})) { return base }
		return ltvNone()
	}
	if name == "or_else" && len(args) == 1 && base.K == ltvKVariant {
		if base.Name == "Option" {
			if base.Tag == "Some" { return base }
			return ltvCall(args[0], []LVal{})
		}
		if base.Name == "Result" {
			if base.Tag == "Ok" { return base }
			return ltvCall(args[0], []LVal{base.Payload[0]})
		}
	}
	if name == "unwrap_or_else" && len(args) == 1 && base.K == ltvKVariant && base.Name == "Result" {
		if base.Tag == "Ok" { return base.Payload[0] }
		return ltvCall(args[0], []LVal{base.Payload[0]})
	}
	if (name == "expect_some" || name == "expect_none" || name == "expect_ok" || name == "expect_err") && len(args) == 0 && base.K == ltvKVariant {
		wantName := "Option"
		wantTag := "Some"
		if name == "expect_none" { wantTag = "None" }
		if name == "expect_ok" || name == "expect_err" { wantName = "Result"; wantTag = "Ok" }
		if name == "expect_err" { wantTag = "Err" }
		if base.Name != wantName || base.Tag != wantTag { panic("expectation failed: expected " + wantName + "." + wantTag) }
		return ltvVariant("Unit", "Unit", nil)
	}
	if base.K == ltvKSet && len(args) == 1 && args[0].K == ltvKSet {
		right := args[0].Items
		has := func(items []LVal, item LVal) bool {
			for _, o := range items { if ltvEqRaw(item, o) { return true } }
			return false
		}
		if name == "is_subset" {
			for _, item := range base.Items { if !has(right, item) { return ltvBool(false) } }
			return ltvBool(true)
		}
		if name == "is_superset" {
			for _, item := range right { if !has(base.Items, item) { return ltvBool(false) } }
			return ltvBool(true)
		}
		if name == "symmetric_difference" {
			out := []LVal{}
			for _, item := range base.Items { if !has(right, item) { out = append(out, item) } }
			for _, item := range right { if !has(base.Items, item) { out = append(out, item) } }
			return ltvSetOf(out)
		}
	}
	if base.K == ltvKStr {
		text := base.S
		if name == "byte_len" && len(args) == 0 {
			return ltvIntN(big.NewInt(int64(len(text))))
		}
		if name == "utf16_len" && len(args) == 0 {
			units := 0
			for _, r := range text { if r > 0xFFFF { units += 2 } else { units++ } }
			return ltvIntN(big.NewInt(int64(units)))
		}
		if name == "find" && len(args) == 1 && args[0].K == ltvKStr {
			idx := strings.Index(text, args[0].S)
			if idx < 0 { return ltvNone() }
			return ltvSome(ltvIntN(big.NewInt(int64(len([]rune(text[:idx]))))))
		}
		if name == "lines" && len(args) == 0 {
			if text == "" { return ltvList([]LVal{}) }
			parts := strings.Split(text, "\n")
			if strings.HasSuffix(text, "\n") { parts = parts[:len(parts)-1] }
			out := make([]LVal, 0, len(parts))
			for _, part := range parts { out = append(out, ltvStr(strings.TrimSuffix(part, "\r"))) }
			return ltvList(out)
		}
		if name == "repeat" && len(args) == 1 {
			n := ltvNum(args[0])
			if !n.IsInt64() { panic("repeat count out of range") }
			count := n.Int64()
			if count <= 0 || text == "" { return ltvStr("") }
			return ltvStr(strings.Repeat(text, int(count)))
		}
		if name == "parse_bool" && len(args) == 0 {
			t := ltvTrimAscii(text)
			if t == "true" { return ltvSome(ltvBool(true)) }
			if t == "false" { return ltvSome(ltvBool(false)) }
			return ltvNone()
		}
	}
	panic("unsupported method " + name)
}
func ltvLt(a, b LVal) LVal { return ltvBool(ltvCmp(a, b) < 0) }
func ltvLe(a, b LVal) LVal { return ltvBool(ltvCmp(a, b) <= 0) }
func ltvGt(a, b LVal) LVal { return ltvBool(ltvCmp(a, b) > 0) }
func ltvGe(a, b LVal) LVal { return ltvBool(ltvCmp(a, b) >= 0) }
func ltvAdd(a, b LVal) LVal {
	x, y := ltvNum(a), ltvNum(b)
	return ltvIntN(new(big.Int).Add(x, y))
}
func ltvSub(a, b LVal) LVal {
	x, y := ltvNum(a), ltvNum(b)
	return ltvIntN(new(big.Int).Sub(x, y))
}
func ltvMul(a, b LVal) LVal {
	x, y := ltvNum(a), ltvNum(b)
	return ltvIntN(new(big.Int).Mul(x, y))
}
func ltvDiv(a, b LVal) LVal {
	x, y := ltvNum(a), ltvNum(b)
	if y.Sign() == 0 {
		panic("division by zero")
	}
	return ltvIntN(new(big.Int).Quo(x, y))
}
func ltvRem(a, b LVal) LVal {
	x, y := ltvNum(a), ltvNum(b)
	if y.Sign() == 0 {
		panic("division by zero")
	}
	return ltvIntN(new(big.Int).Rem(x, y))
}
func ltvNeg(a LVal) LVal { return ltvIntN(new(big.Int).Neg(ltvNum(a))) }
func ltvAndFn(l bool, r func() LVal) LVal {
	if !l {
		return ltvBool(false)
	}
	return r()
}
func ltvOrFn(l bool, r func() LVal) LVal {
	if l {
		return ltvBool(true)
	}
	return r()
}
func ltvIfFn(c bool, t func() LVal, f func() LVal) LVal {
	if c {
		return t()
	}
	return f()
}

func ltvBigToU128(n *big.Int) lt.U128 {
	u := new(big.Int).Set(n)
	mask := new(big.Int).Lsh(big.NewInt(1), 128)
	u.Mod(u, mask)
	if u.Sign() < 0 {
		u.Add(u, mask)
	}
	lo := u.Uint64()
	hi := new(big.Int).Rsh(u, 64).Uint64()
	return lt.U128FromBits(hi, lo)
}
func ltvBigToI128(n *big.Int) lt.I128 {
	u := new(big.Int).Set(n)
	mask := new(big.Int).Lsh(big.NewInt(1), 128)
	u.Mod(u, mask)
	if u.Sign() < 0 {
		u.Add(u, mask)
	}
	lo := u.Uint64()
	hi := new(big.Int).Rsh(u, 64).Uint64()
	return lt.I128FromBits(hi, lo)
}
func ltvBigFromU128(v lt.U128) *big.Int {
	r := new(big.Int).SetUint64(v.Hi)
	r.Lsh(r, 64)
	r.Or(r, new(big.Int).SetUint64(v.Lo))
	return r
}
func ltvBigFromI128(v lt.I128) *big.Int {
	r := ltvBigFromU128(lt.U128{Hi: v.Hi, Lo: v.Lo})
	if v.Hi>>63 == 1 {
		r.Sub(r, new(big.Int).Lsh(big.NewInt(1), 128))
	}
	return r
}

type LtvRng struct{ A uint32 }
func ltvNewRng(seed uint32) *LtvRng { return &LtvRng{A: seed} }
func (r *LtvRng) Next() float64 {
	r.A = r.A + 0x6d2b79f5
	t := r.A
	t = (t ^ (t >> 15)) * (t | 1)
	t = t ^ (t + ((t ^ (t >> 7)) * (t | 61)))
	return float64(t^(t>>14)) / 4294967296.0
}

type LtvFieldDesc struct {
	Name string
	Desc *LtvDesc
}
type LtvVariantDesc struct {
	Name string
	Payload []*LtvDesc
}
type LtvDesc struct {
	Kind string
	Edges []*big.Int
	Special bool
	Unsigned bool
	Min *big.Int
	Max *big.Int
	Item *LtvDesc
	Ok *LtvDesc
	Err *LtvDesc
	Key *LtvDesc
	Value *LtvDesc
	Name string
	Fields []LtvFieldDesc
	Variants []LtvVariantDesc
}

func ltvPickIndex(rng *LtvRng, n int) int {
	idx := int(rng.Next() * float64(n))
	if idx >= n {
		idx = n - 1
	}
	return idx
}
func ltvPickInt(rng *LtvRng, xs []*big.Int) *big.Int {
	return new(big.Int).Set(xs[ltvPickIndex(rng, len(xs))])
}
func ltvPickStr(rng *LtvRng, xs []string) string {
	return xs[ltvPickIndex(rng, len(xs))]
}

func ltvGen(rng *LtvRng, d *LtvDesc) LVal {
	switch d.Kind {
	case "stop":
		panic("recursive descriptor cutoff sampled directly")
	case "num":
		if rng.Next() < 0.55 {
			return ltvIntN(ltvPickInt(rng, d.Edges))
		}
		v := big.NewInt(int64(rng.Next()*21.0) - 10)
		if d.Unsigned {
			if v.Sign() < 0 {
				v.Neg(v)
			}
		} else if !d.Special {
			if v.Cmp(d.Min) < 0 {
				v.Set(d.Min)
			}
			if v.Cmp(d.Max) > 0 {
				v.Set(d.Max)
			}
		}
		return ltvIntN(v)
	case "bool":
		return ltvBool(rng.Next() < 0.5)
	case "str":
		return ltvStr(ltvPickStr(rng, []string{"", "a", "ab", "abc", "hello"}))
	case "unit":
		return ltvUnit()
	case "option":
		if d.Item.Kind == "stop" {
			return ltvNone()
		}
		if rng.Next() < 0.25 {
			return ltvNone()
		}
		return ltvSome(ltvGen(rng, d.Item))
	case "result":
		if d.Ok.Kind == "stop" {
			if d.Err.Kind == "stop" {
				panic("recursive descriptor cutoff sampled directly")
			}
			return ltvErr(ltvGen(rng, d.Err))
		}
		if d.Err.Kind == "stop" {
			return ltvOk(ltvGen(rng, d.Ok))
		}
		if rng.Next() < 0.6 {
			return ltvOk(ltvGen(rng, d.Ok))
		}
		return ltvErr(ltvGen(rng, d.Err))
	case "list":
		if d.Item.Kind == "stop" {
			return ltvList(nil)
		}
		n := 0
		if rng.Next() >= 0.25 {
			n = int(rng.Next()*3.0) + 1
		}
		items := make([]LVal, 0, n)
		for i := 0; i < n; i++ {
			items = append(items, ltvGen(rng, d.Item))
		}
		return ltvList(items)
	case "map":
		if d.Key.Kind == "stop" || d.Value.Kind == "stop" {
			return ltvMapOf(nil)
		}
		n := 0
		if rng.Next() >= 0.25 {
			n = int(rng.Next()*3.0) + 1
		}
		entries := make([]LtvEntry, 0, n)
		for i := 0; i < n; i++ {
			k := ltvGen(rng, d.Key)
			v := ltvGen(rng, d.Value)
			entries = append(entries, LtvEntry{Key: k, Val: v})
		}
		return ltvMapOf(entries)
	case "dict":
		if d.Value.Kind == "stop" {
			return ltvDictOf(nil)
		}
		n := 0
		if rng.Next() >= 0.25 {
			n = int(rng.Next()*3.0) + 1
		}
		entries := make([]LtvEntry, 0, n)
		for i := 0; i < n; i++ {
			v := ltvGen(rng, d.Value)
			entries = append(entries, LtvEntry{Key: ltvStr("k" + strconv.Itoa(i)), Val: v})
		}
		return ltvDictOf(entries)
	case "set":
		if d.Item.Kind == "stop" {
			return ltvSetOf(nil)
		}
		n := 0
		if rng.Next() >= 0.25 {
			n = int(rng.Next()*3.0) + 1
		}
		items := make([]LVal, 0, n)
		for i := 0; i < n; i++ {
			items = append(items, ltvGen(rng, d.Item))
		}
		return ltvSetOf(items)
	case "struct":
		fields := make([]LtvPair, 0, len(d.Fields))
		for _, f := range d.Fields {
			fields = append(fields, ltvPair(f.Name, ltvGen(rng, f.Desc)))
		}
		return ltvStruct(d.Name, fields)
	case "enum":
		if ltvEnumShort(d.Name) == "NumError" && len(d.Variants) == 4 {
			tag := "DivisionByZero"
			if rng.Next() < 0.5 {
				tag = "Overflow"
			}
			return ltvVariant(d.Name, tag, nil)
		}
		v := d.Variants[ltvPickIndex(rng, len(d.Variants))]
		payload := make([]LVal, 0, len(v.Payload))
		for _, pd := range v.Payload {
			payload = append(payload, ltvGen(rng, pd))
		}
		return ltvVariant(d.Name, v.Name, payload)
	}
	return ltvUnit()
}

func ltvShrinkDesc(v LVal, d *LtvDesc) []LVal {
	out := []LVal{}
	switch d.Kind {
	case "stop":
		return out
	case "num":
		n := ltvNum(v)
		one := big.NewInt(1)
		add := func(x *big.Int) {
			if x.Cmp(n) == 0 {
				return
			}
			if d.Unsigned && x.Sign() < 0 {
				return
			}
			if !d.Special && (x.Cmp(d.Min) < 0 || x.Cmp(d.Max) > 0) {
				return
			}
			for _, o := range out {
				if o.K == ltvKInt && o.N.Cmp(x) == 0 {
					return
				}
			}
			out = append(out, ltvIntN(x))
		}
		add(big.NewInt(0))
		if d.Unsigned {
			if n.Cmp(one) > 0 {
				add(new(big.Int).Quo(n, big.NewInt(2)))
				add(new(big.Int).Sub(n, one))
			}
		} else {
			negOne := big.NewInt(-1)
			if n.Cmp(one) != 0 && n.Cmp(negOne) != 0 {
				add(new(big.Int).Quo(n, big.NewInt(2)))
			}
			if n.Cmp(one) > 0 || n.Cmp(negOne) < 0 {
				if n.Sign() > 0 {
					add(new(big.Int).Sub(n, one))
				} else {
					add(new(big.Int).Add(n, one))
				}
			}
		}
	case "bool":
		if v.K == ltvKBool && v.B {
			out = append(out, ltvBool(false))
		}
	case "str":
		if v.K == ltvKStr && v.S != "" {
			chars := []rune(v.S)
			out = append(out, ltvStr(""))
			if len(chars) > 1 {
				out = append(out, ltvStr(string(chars[:len(chars)-1])))
			}
		}
	case "option":
		if v.K == ltvKVariant && v.Tag == "Some" {
			out = append(out, ltvNone())
			for _, cand := range ltvShrinkDesc(v.Payload[0], d.Item) {
				out = append(out, ltvSome(cand))
			}
		}
	case "result":
		if v.K == ltvKVariant {
			pd := d.Ok
			if v.Tag != "Ok" {
				pd = d.Err
			}
			for _, cand := range ltvShrinkDesc(v.Payload[0], pd) {
				out = append(out, ltvVariant("Result", v.Tag, []LVal{cand}))
			}
		}
	case "enum":
		if v.K == ltvKVariant {
			var pdescs []*LtvDesc
			found := false
			for _, vd := range d.Variants {
				if vd.Name == v.Tag {
					pdescs = vd.Payload
					found = true
					break
				}
			}
			if found {
				for i := range v.Payload {
					for _, cand := range ltvShrinkDesc(v.Payload[i], pdescs[i]) {
						next := append([]LVal{}, v.Payload...)
						next[i] = cand
						out = append(out, ltvVariant(v.Name, v.Tag, next))
					}
				}
			}
		}
	case "list":
		if v.K == ltvKList && len(v.Items) > 0 {
			out = append(out, ltvList(nil))
			out = append(out, ltvList(append([]LVal{}, v.Items[:len(v.Items)-1]...)))
			for i := range v.Items {
				for _, cand := range ltvShrinkDesc(v.Items[i], d.Item) {
					next := append([]LVal{}, v.Items...)
					next[i] = cand
					out = append(out, ltvList(next))
				}
			}
		}
	case "map":
		if v.K == ltvKMap && len(v.Entries) > 0 {
			out = append(out, ltvMapOf(nil))
			for i := range v.Entries {
				removed := append([]LtvEntry{}, v.Entries[:i]...)
				removed = append(removed, v.Entries[i+1:]...)
				out = append(out, ltvMapOf(removed))
				for _, cand := range ltvShrinkDesc(v.Entries[i].Key, d.Key) {
					next := make([]LtvEntry, 0, len(v.Entries))
					for j, entry := range v.Entries {
						if j == i {
							next = append(next, LtvEntry{Key: cand, Val: entry.Val})
						} else {
							next = append(next, entry)
						}
					}
					out = append(out, ltvMapOf(next))
				}
				for _, cand := range ltvShrinkDesc(v.Entries[i].Val, d.Value) {
					next := append([]LtvEntry{}, v.Entries...)
					next[i] = LtvEntry{Key: next[i].Key, Val: cand}
					out = append(out, ltvMapOf(next))
				}
			}
		}
	case "dict":
		if v.K == ltvKDict && len(v.Entries) > 0 {
			out = append(out, ltvDictOf(nil))
			for i := range v.Entries {
				removed := append([]LtvEntry{}, v.Entries[:i]...)
				removed = append(removed, v.Entries[i+1:]...)
				out = append(out, ltvDictOf(removed))
				for _, cand := range ltvShrinkDesc(v.Entries[i].Key, &LtvDesc{Kind: "str"}) {
					next := append([]LtvEntry{}, v.Entries...)
					next[i] = LtvEntry{Key: cand, Val: next[i].Val}
					out = append(out, LVal{K: ltvKDict, Entries: next})
				}
				for _, cand := range ltvShrinkDesc(v.Entries[i].Val, d.Value) {
					next := append([]LtvEntry{}, v.Entries...)
					next[i] = LtvEntry{Key: next[i].Key, Val: cand}
					out = append(out, LVal{K: ltvKDict, Entries: next})
				}
			}
		}
	case "set":
		if v.K == ltvKSet && len(v.Items) > 0 {
			out = append(out, ltvSetOf(nil))
			for i := range v.Items {
				removed := append([]LVal{}, v.Items[:i]...)
				removed = append(removed, v.Items[i+1:]...)
				out = append(out, ltvSetOf(removed))
				for _, cand := range ltvShrinkDesc(v.Items[i], d.Item) {
					next := make([]LVal, 0, len(v.Items))
					for j, item := range v.Items {
						if j == i { next = append(next, cand) } else { next = append(next, item) }
					}
					out = append(out, ltvSetOf(next))
				}
			}
		}
	case "struct":
		if v.K == ltvKStruct {
			for i := range v.Fields {
				for _, cand := range ltvShrinkDesc(v.Fields[i].Val, d.Fields[i].Desc) {
					next := append([]LtvPair{}, v.Fields...)
					next[i] = ltvPair(v.Fields[i].Name, cand)
					out = append(out, ltvStruct(v.Name, next))
				}
			}
		}
	}
	return out
}

func ltvShrinkValue(v LVal, d *LtvDesc) []LVal { return ltvShrinkDesc(v, d) }

func ltvJsonVal(v LVal, d *LtvDesc) string {
	if d.Kind == "stop" {
		panic("recursive descriptor cutoff in JSON")
	}
	switch d.Kind {
	case "num":
		return strconv.Quote(ltvNum(v).String())
	case "bool":
		if ltvTruth(v) { return "true" }
		return "false"
	case "str":
		return strconv.Quote(ltvStrVal(v))
	case "unit":
		return "null"
	case "list":
		parts := make([]string, 0, len(v.Items))
		for _, item := range v.Items {
			parts = append(parts, ltvJsonVal(item, d.Item))
		}
		return "[" + strings.Join(parts, ",") + "]"
	case "option":
		if v.Tag == "None" {
			return "null"
		}
		return ltvJsonVal(v.Payload[0], d.Item)
	case "result":
		if v.Tag == "Ok" {
			return ltvJsonVal(v.Payload[0], d.Ok)
		}
		return "{\"Err\":" + ltvJsonVal(v.Payload[0], d.Err) + "}"
	case "map", "dict":
		keyDesc := d.Key
		valueDesc := d.Value
		if d.Kind == "dict" {
			keyDesc = &LtvDesc{Kind: "str"}
		}
		parts := make([]string, 0, len(v.Entries))
		for _, entry := range v.Entries {
			parts = append(parts, "["+ltvJsonVal(entry.Key, keyDesc)+","+ltvJsonVal(entry.Val, valueDesc)+"]")
		}
		return "[" + strings.Join(parts, ",") + "]"
	case "set":
		parts := make([]string, 0, len(v.Items))
		for _, item := range v.Items {
			parts = append(parts, ltvJsonVal(item, d.Item))
		}
		return "[" + strings.Join(parts, ",") + "]"
	case "struct":
		names := make([]string, 0, len(d.Fields))
		values := make([]string, 0, len(d.Fields))
		for i := range d.Fields {
			if i >= len(v.Fields) {
				break
			}
			names = append(names, d.Fields[i].Name)
			values = append(values, ltvJsonVal(v.Fields[i].Val, d.Fields[i].Desc))
		}
		for i := 1; i < len(names); i++ {
			for j := i; j > 0 && names[j] < names[j-1]; j-- {
				names[j], names[j-1] = names[j-1], names[j]
				values[j], values[j-1] = values[j-1], values[j]
			}
		}
		parts := make([]string, 0, len(names))
		for i := range names {
			parts = append(parts, strconv.Quote(names[i])+":"+values[i])
		}
		return "{" + strings.Join(parts, ",") + "}"
	default:
		if len(v.Payload) == 0 {
			return strconv.Quote(ltvEnumShort(d.Name) + "." + v.Tag)
		}
		var pdescs []*LtvDesc
		for _, vd := range d.Variants {
			if vd.Name == v.Tag {
				pdescs = vd.Payload
				break
			}
		}
		parts := make([]string, 0, len(v.Payload))
		for i := range v.Payload {
			parts = append(parts, ltvJsonVal(v.Payload[i], pdescs[i]))
		}
		return "{" + strconv.Quote(v.Tag) + ":[" + strings.Join(parts, ",") + "]}"
	}
}

type LtvNamedDesc struct {
	Name string
	Val LVal
	Desc *LtvDesc
}

func ltvNamed(name string, val LVal, desc *LtvDesc) LtvNamedDesc {
	return LtvNamedDesc{Name: name, Val: val, Desc: desc}
}
func ltvJsonObjN(pairs []LtvNamedDesc) string {
	out := "{"
	for i, p := range pairs {
		if i > 0 {
			out += ","
		}
		out += strconv.Quote(p.Name) + ":" + ltvJsonVal(p.Val, p.Desc)
	}
	return out + "}"
}
func ltvJsonArr(vals []LVal, descs []*LtvDesc) string {
	out := "["
	for i, v := range vals {
		if i > 0 {
			out += ","
		}
		out += ltvJsonVal(v, descs[i])
	}
	return out + "]"
}

func ltvEmitResult(id, status string, seed, attempts, accepted, minAccepted int64, shrunk string, hasShrunk bool, witness string, hasWitness bool, reason string, hasReason bool) {
	parts := []string{
		`"obligation_id":` + strconv.Quote(id),
		`"target":` + strconv.Quote("go"),
		`"status":` + strconv.Quote(status),
		`"seed":` + strconv.FormatInt(seed, 10),
		`"attempts":` + strconv.FormatInt(attempts, 10),
		`"accepted":` + strconv.FormatInt(accepted, 10),
		`"min_accepted":` + strconv.FormatInt(minAccepted, 10),
	}
	if hasShrunk {
		parts = append(parts, `"shrunk_input":`+shrunk)
	}
	if hasWitness {
		parts = append(parts, `"witness_input":`+witness)
	}
	if hasReason {
		parts = append(parts, `"reason":`+strconv.Quote(reason))
	}
	fmt.Println("LT_VERIFY_RESULT {" + strings.Join(parts, ",") + "}")
}

var ltvFailedCount int64
var _ = lt.Utf8("")
"#;

fn go_big_lit(v: i128) -> String {
    format!("ltvBig(\"{}\")", v)
}

fn go_desc_lit(n: &DescNode) -> String {
    match &n.desc {
        Desc::Num { edges, special, unsigned, min, max } => format!(
            "&LtvDesc{{Kind: \"num\", Edges: []*big.Int{{{}}}, Special: {}, Unsigned: {}, Min: {}, Max: {}}}",
            edges.iter().map(|e| go_big_lit(*e)).collect::<Vec<_>>().join(", "),
            if *special { "true" } else { "false" },
            if *unsigned { "true" } else { "false" },
            go_big_lit(*min),
            go_big_lit(*max)
        ),
        Desc::Bool => "&LtvDesc{Kind: \"bool\"}".to_string(),
        Desc::Str => "&LtvDesc{Kind: \"str\"}".to_string(),
        Desc::Unit => "&LtvDesc{Kind: \"unit\"}".to_string(),
        Desc::Option(inner) => format!("&LtvDesc{{Kind: \"option\", Item: {}}}", go_desc_lit(inner)),
        Desc::Result(ok, err) => format!(
            "&LtvDesc{{Kind: \"result\", Ok: {}, Err: {}}}",
            go_desc_lit(ok),
            go_desc_lit(err)
        ),
        Desc::List(inner) => format!("&LtvDesc{{Kind: \"list\", Item: {}}}", go_desc_lit(inner)),
        Desc::Map(key, value) => format!(
            "&LtvDesc{{Kind: \"map\", Key: {}, Value: {}}}",
            go_desc_lit(key),
            go_desc_lit(value)
        ),
        Desc::Dict(value) => format!(
            "&LtvDesc{{Kind: \"dict\", Value: {}}}",
            go_desc_lit(value)
        ),
        Desc::Set(inner) => format!("&LtvDesc{{Kind: \"set\", Item: {}}}", go_desc_lit(inner)),
        Desc::Struct { name, fields, .. } => {
            let fields = fields
                .iter()
                .map(|(fname, fdesc)| format!("{{Name: {}, Desc: {}}}", double_quote(fname), go_desc_lit(fdesc)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("&LtvDesc{{Kind: \"struct\", Name: {}, Fields: []LtvFieldDesc{{{}}}}}", double_quote(name), fields)
        }
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
            let variants = variants
                .iter()
                .map(|(vname, payload)| {
                    let payload = payload.iter().map(go_desc_lit).collect::<Vec<_>>().join(", ");
                    format!("{{Name: {}, Payload: []*LtvDesc{{{}}}}}", double_quote(vname), payload)
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("&LtvDesc{{Kind: \"enum\", Name: {}, Variants: []LtvVariantDesc{{{}}}}}", double_quote(qualified_name), variants)
        }

        Desc::Stop => "&LtvDesc{Kind: \"stop\"}".to_string(),
    }
}

fn package_last(module_name: &str) -> &str {
    module_name.rsplit('/').next().unwrap_or(module_name)
}

fn go_ty(node: &DescNode) -> String {
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) => match ft.name() {
                "U8" => "uint8".to_string(),
                "U16" => "uint16".to_string(),
                "U32" => "uint32".to_string(),
                "U64" => "uint64".to_string(),
                "U128" => "lt.U128".to_string(),
                "I8" => "int8".to_string(),
                "I16" => "int16".to_string(),
                "I32" => "int32".to_string(),
                "I64" => "int64".to_string(),
                "I128" => "lt.I128".to_string(),
                _ => "int64".to_string(),
            },
            _ => "int64".to_string(),
        },
        Desc::Bool => "bool".to_string(),
        Desc::Str => match &node.ty {
            lt_hir::Ty::Text(lt_hir::TextType::Utf8) => "lt.Utf8".to_string(),
            lt_hir::Ty::Text(lt_hir::TextType::Ascii) => "lt.Ascii".to_string(),
            _ => "string".to_string(),
        },
        Desc::Unit => "struct{}".to_string(),
        Desc::List(inner) => format!("[]{}", go_ty(inner)),
        Desc::Map(key, value) => {
            let key_ty = go_ty(key);
            let value_ty = go_ty(value);
            if target_native_key("go", &key.ty) {
                format!("map[{key_ty}]{value_ty}")
            } else {
                format!("lt.Map[{key_ty}, {value_ty}]")
            }
        }
        Desc::Dict(value) => format!("lt.Dict[{}]", go_ty(value)),
        Desc::Set(inner) => {
            let inner_ty = go_ty(inner);
            if target_native_key("go", &inner.ty) {
                format!("map[{inner_ty}]struct{{}}")
            } else {
                format!("lt.Set[{inner_ty}]")
            }
        }
        Desc::Option(_) | Desc::Result(_, _) => "lt.Variant".to_string(),
        Desc::Struct { .. } => node.target_ty.clone(),
        Desc::Enum { .. } => "lt.Variant".to_string(),
        Desc::Stop => node.target_ty.clone(),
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

fn go_to_body(nodes: &[DescNode], id: usize, _alias: &str, prefix: &str) -> String {
    let node = &nodes[id];
    let v = "v";
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) if ft.bits() <= 64 => {
                let signed = ft.signed();
                let target = go_ty(node);
                if signed {
                    format!("return {}(ltvNum({}).Int64())", target, v)
                } else {
                    format!("return {}(ltvNum({}).Uint64())", target, v)
                }
            }
            lt_hir::Ty::Fixed(ft) if ft.name() == "U128" => {
                format!("return ltvBigToU128(ltvNum({}))", v)
            }
            lt_hir::Ty::Fixed(_) => format!("return ltvBigToI128(ltvNum({}))", v),
            _ => format!("return ltvNum({}).Int64()", v),
        },
        Desc::Bool => format!("return ltvTruth({})", v),
        Desc::Str => {
            let ty = go_ty(node);
            if ty == "lt.Utf8" || ty == "lt.Ascii" {
                format!("return {}(ltvStrVal({}))", ty, v)
            } else {
                format!("return ltvStrVal({})", v)
            }
        }
        Desc::Unit => "return struct{}{}".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            let child_ty = go_ty(inner);
            format!(
                "if {v}.K != ltvKList {{ panic(\"expected list\") }}\n\tout := make([]{child_ty}, 0, len({v}.Items))\n\tfor _, item := range {v}.Items {{\n\t\tout = append(out, {prefix}{cid}(item))\n\t}}\n\treturn out"
            )
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            let key_ty = go_ty(key);
            let value_ty = go_ty(value);
            if target_native_key("go", &key.ty) {
                format!(
                    "if {v}.K != ltvKMap {{ panic(\"expected map\") }}\n\tout := make(map[{key_ty}]{value_ty}, len({v}.Entries))\n\tfor _, entry := range {v}.Entries {{\n\t\tout[{prefix}{kid}(entry.Key)] = {prefix}{vid}(entry.Val)\n\t}}\n\treturn out"
                )
            } else {
                format!(
                    "if {v}.K != ltvKMap {{ panic(\"expected map\") }}\n\tout := lt.NewMap[{key_ty}, {value_ty}]()\n\tfor _, entry := range {v}.Entries {{\n\t\tout = out.Insert({prefix}{kid}(entry.Key), {prefix}{vid}(entry.Val))\n\t}}\n\treturn out"
                )
            }
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            let value_ty = go_ty(value);
            format!(
                "if {v}.K != ltvKDict {{ panic(\"expected dict\") }}\n\tentries := make([]lt.DictEntry[{value_ty}], 0, len({v}.Entries))\n\tfor _, entry := range {v}.Entries {{\n\t\tentries = append(entries, lt.DictEntry[{value_ty}]{{Key: lt.Utf8(ltvStrVal(entry.Key)), Value: {prefix}{vid}(entry.Val)}})\n\t}}\n\treturn lt.NewDict(entries)"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            let inner_ty = go_ty(inner);
            if target_native_key("go", &inner.ty) {
                format!(
                    "if {v}.K != ltvKSet {{ panic(\"expected set\") }}\n\tout := make(map[{inner_ty}]struct{{}}, len({v}.Items))\n\tfor _, item := range {v}.Items {{\n\t\tout[{prefix}{iid}(item)] = struct{{}}{{}}\n\t}}\n\treturn out"
                )
            } else {
                format!(
                    "if {v}.K != ltvKSet {{ panic(\"expected set\") }}\n\tout := lt.NewSet[{inner_ty}]()\n\tfor _, item := range {v}.Items {{\n\t\tout = out.Insert({prefix}{iid}(item))\n\t}}\n\treturn out"
                )
            }
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "if {v}.K != ltvKVariant {{ panic(\"expected option\") }}\n\tif {v}.Tag == \"Some\" {{\n\t\treturn lt.Some({prefix}{cid}({v}.Payload[0]))\n\t}}\n\treturn lt.None()"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!(
                "if {v}.K != ltvKVariant {{ panic(\"expected result\") }}\n\tif {v}.Tag == \"Ok\" {{\n\t\treturn lt.Ok({prefix}{oid}({v}.Payload[0]))\n\t}}\n\treturn lt.Err({prefix}{eid}({v}.Payload[0]))"
            )
        }
        Desc::Struct { fields, .. } => {
            let target = node.target_ty.clone();
            let parts: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, (fname, fdesc))| {
                    let cid = child_id(nodes, fdesc);
                    format!(
                        "{}: {prefix}{cid}({v}.Fields[{i}].Val)",
                        lt_emit_go::go::field_name(fname)
                    )
                })
                .collect();
            format!(
                "if {v}.K != ltvKStruct {{ panic(\"expected struct\") }}\n\treturn {target}{{ {} }}",
                parts.join(", ")
            )
        }
        Desc::Enum {
            name,
            module_name,
            variants,
            ..
        } => {
            let (type_name, package_name) = if name == "NumError" || name == "Rounding" {
                (name.clone(), "value".to_string())
            } else {
                (name.clone(), package_last(module_name).to_string())
            };
            let mut arms = String::new();
            for (idx, (vname, payload)) in variants.iter().enumerate() {
                let values = if payload.is_empty() {
                    "nil".to_string()
                } else {
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            format!("{prefix}{cid}({v}.Payload[{i}])")
                        })
                        .collect();
                    format!("[]any{{{}}}", args.join(", "))
                };
                arms.push_str(&format!(
                    "\tif {v}.Tag == {} {{\n\t\treturn lt.Variant{{Tag: {}, Order: {}, Type: {}, Package: {}, Values: {}}}\n\t}}\n",
                    double_quote(vname),
                    double_quote(vname),
                    idx,
                    double_quote(&type_name),
                    double_quote(&package_name),
                    values
                ));
            }
            format!(
                "if {v}.K != ltvKVariant {{ panic(\"expected variant\") }}\n{arms}\tpanic(\"unknown variant \" + {v}.Tag)"
            )
        }
        Desc::Stop => "panic(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn go_from_body(nodes: &[DescNode], id: usize, _alias: &str, prefix: &str) -> String {
    let node = &nodes[id];
    let x = "x";
    match &node.desc {
        Desc::Num { .. } => match &node.ty {
            lt_hir::Ty::Fixed(ft) if ft.bits() <= 64 && ft.signed() => {
                format!("return ltvInt64(int64({}))", x)
            }
            lt_hir::Ty::Fixed(ft) if ft.bits() <= 64 => {
                format!("return ltvIntN(new(big.Int).SetUint64(uint64({})))", x)
            }
            lt_hir::Ty::Fixed(ft) if ft.name() == "U128" => {
                format!("return ltvIntN(ltvBigFromU128({}))", x)
            }
            lt_hir::Ty::Fixed(_) => format!("return ltvIntN(ltvBigFromI128({}))", x),
            _ => format!("return ltvInt64(int64({}))", x),
        },
        Desc::Bool => format!("return ltvBool({})", x),
        Desc::Str => match &node.ty {
            lt_hir::Ty::Text(lt_hir::TextType::Utf8)
            | lt_hir::Ty::Text(lt_hir::TextType::Ascii) => {
                format!("return ltvStr(string({}))", x)
            }
            _ => format!("return ltvStr({})", x),
        },
        Desc::Unit => "return ltvUnit()".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "out := make([]LVal, 0, len({x}))\n\tfor _, item := range {x} {{\n\t\tout = append(out, {prefix}{cid}(item))\n\t}}\n\treturn ltvList(out)"
            )
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            if target_native_key("go", &key.ty) {
                format!(
                    "entries := make([]LtvEntry, 0, len({x}))\n\tfor k, val := range {x} {{\n\t\tentries = append(entries, LtvEntry{{Key: {prefix}{kid}(k), Val: {prefix}{vid}(val)}})\n\t}}\n\treturn ltvMapOf(entries)"
                )
            } else {
                format!(
                    "entries := make([]LtvEntry, 0, len({x}.Entries))\n\tfor _, entry := range {x}.Entries {{\n\t\tentries = append(entries, LtvEntry{{Key: {prefix}{kid}(entry.Key), Val: {prefix}{vid}(entry.Value)}})\n\t}}\n\treturn ltvMapOf(entries)"
                )
            }
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!(
                "entries := make([]LtvEntry, 0, len({x}.Entries))\n\tfor _, entry := range {x}.Entries {{\n\t\tentries = append(entries, LtvEntry{{Key: ltvStr(string(entry.Key)), Val: {prefix}{vid}(entry.Value)}})\n\t}}\n\treturn ltvDictOf(entries)"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            if target_native_key("go", &inner.ty) {
                format!(
                    "items := make([]LVal, 0, len({x}))\n\tfor item := range {x} {{\n\t\titems = append(items, {prefix}{iid}(item))\n\t}}\n\treturn ltvSetOf(items)"
                )
            } else {
                format!(
                    "items := make([]LVal, 0, len({x}.Items))\n\tfor _, item := range {x}.Items {{\n\t\titems = append(items, {prefix}{iid}(item))\n\t}}\n\treturn ltvSetOf(items)"
                )
            }
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            let cty = go_ty(inner);
            format!(
                "if {x}.Tag == \"some\" {{\n\t\treturn ltvSome({prefix}{cid}({x}.Values[0].({cty})))\n\t}}\n\treturn ltvNone()"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            let oty = go_ty(ok);
            let ety = go_ty(err);
            format!(
                "if {x}.Tag == \"ok\" {{\n\t\treturn ltvOk({prefix}{oid}({x}.Values[0].({oty})))\n\t}}\n\treturn ltvErr({prefix}{eid}({x}.Values[0].({ety})))"
            )
        }
        Desc::Struct { name, fields, .. } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(fname, fdesc)| {
                    let cid = child_id(nodes, fdesc);
                    format!(
                        "ltvPair({}, {prefix}{cid}({x}.{}))",
                        double_quote(fname),
                        lt_emit_go::go::field_name(fname)
                    )
                })
                .collect();
            format!(
                "return ltvStruct({}, []LtvPair{{{}}})",
                double_quote(name),
                parts.join(", ")
            )
        }
        Desc::Enum {
            qualified_name,
            variants,
            ..
        } => {
            let mut arms = String::new();
            for (vname, payload) in variants {
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "\tif {x}.Tag == {} {{\n\t\treturn ltvVariant({}, {}, nil)\n\t}}\n",
                        double_quote(vname),
                        double_quote(qualified_name),
                        double_quote(vname)
                    ));
                } else {
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            let cty = go_ty(p);
                            format!("{prefix}{cid}({x}.Values[{i}].({cty}))")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "\tif {x}.Tag == {} {{\n\t\treturn ltvVariant({}, {}, []LVal{{{}}})\n\t}}\n",
                        double_quote(vname),
                        double_quote(qualified_name),
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!("{arms}\tpanic(\"unknown variant \" + {x}.Tag)")
        }
        Desc::Stop => "panic(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn render_proc(
    syntax: &GoSyntax,
    spec: &HarnessSpec,
    proc: &ProcSpec,
    pkg: &Package,
    idx: usize,
    alias: &str,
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
    for nid in 0..nodes.len() {
        out.push_str(&format!(
            "func ltvTo_{idx}_{nid}(v LVal) {} {{\n\t{}\n}}\n",
            go_ty(&nodes[nid]),
            go_to_body(&nodes, nid, alias, &format!("ltvTo_{idx}_"))
        ));
        out.push_str(&format!(
            "func ltvFrom_{idx}_{nid}(x {}) LVal {{\n\t{}\n}}\n",
            go_ty(&nodes[nid]),
            go_from_body(&nodes, nid, alias, &format!("ltvFrom_{idx}_"))
        ));
    }

    out.push_str(&format!(
        "func ltvRun_{}(args []LVal) (int64, int64, bool) {{\n",
        idx
    ));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("\ta{} := args[{}]\n", i, i));
        out.push_str(&format!("\t_ = a{}\n", i));
    }
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "\tif !{} {{\n\t\treturn 0, 0, false\n\t}}\n",
                syntax.clause_eval(&code)
            ));
        }
    }
    out.push_str("\treqMask := int64(0)\n");
    for (k, c) in proc.requires.iter().enumerate() {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "\tif {} {{\n\t\treqMask |= {}\n\t}}\n",
            syntax.clause_eval(&code),
            1usize << k
        ));
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "\tif !{} {{\n\t\treturn 0, reqMask, false\n\t}}\n",
            syntax.clause_eval(&code)
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        let nid = child_id(&nodes, &p.node);
        arg_exprs.push(format!("ltvTo_{idx}_{nid}(a{})", i));
    }
    let call = format!("{}.{}({})", alias, proc.target_symbol, arg_exprs.join(", "));
    let is_unit = matches!(proc.ret_node.desc, Desc::Unit);
    if is_unit {
        out.push_str(&format!("\t{}\n\toutv := ltvUnit()\n\t_ = outv\n", call));
    } else {
        let rid = child_id(&nodes, &proc.ret_node);
        out.push_str(&format!("\tres := {}\n", call));
        out.push_str(&format!("\toutv := ltvFrom_{idx}_{rid}(res)\n\t_ = outv\n"));
    }
    if proc.ensures.is_empty() {
        out.push_str("\treturn 0, reqMask, true\n}\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        out.push_str("\tfail := int64(0)\n");
        for (k, c) in checks.iter().enumerate() {
            out.push_str(&format!(
                "\tif !{} {{\n\t\tfail |= {}\n\t}}\n",
                syntax.clause_eval(c),
                1usize << k
            ));
        }
        out.push_str("\treturn fail, reqMask, true\n}\n");
    }

    let descs_lit = proc
        .params
        .iter()
        .map(|p| go_desc_lit(&p.node))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!(
        "func ltvShrink_{}(args []LVal, targetMask int64) []LVal {{\n",
        idx
    ));
    out.push_str("\tbest := append([]LVal{}, args...)\n");
    out.push_str(&format!("\tdescs := []*LtvDesc{{{}}}\n", descs_lit));
    out.push_str("\tfor iter := 0; iter < 50; iter++ {\n");
    out.push_str("\t\timproved := false\n");
    out.push_str("\t\tfor i := 0; i < len(args); i++ {\n");
    out.push_str("\t\t\tfor _, cand := range ltvShrinkValue(best[i], descs[i]) {\n");
    out.push_str("\t\t\t\ttrial := append([]LVal{}, best...)\n");
    out.push_str("\t\t\t\ttrial[i] = cand\n");
    out.push_str(&format!("\t\t\t\tfail, _, req := ltvRun_{}(trial)\n", idx));
    out.push_str("\t\t\t\tif req && (fail&targetMask) != 0 {\n\t\t\t\t\tbest = trial\n\t\t\t\t\timproved = true\n\t\t\t\t\tbreak\n\t\t\t\t}\n");
    out.push_str("\t\t\t}\n");
    out.push_str("\t\t\tif improved {\n\t\t\t\tbreak\n\t\t\t}\n");
    out.push_str("\t\t}\n");
    out.push_str("\t\tif !improved {\n\t\t\tbreak\n\t\t}\n");
    out.push_str("\t}\n\treturn best\n}\n");

    out.push_str(&format!("func ltvObligation_{}() {{\n", idx));
    out.push_str(&format!("\trng := ltvNewRng({})\n", proc.seed));
    out.push_str(&format!("\tdescs := []*LtvDesc{{{}}}\n", descs_lit));
    out.push_str("\taccepted := int64(0)\n\tattemptsDone := int64(0)\n\tvar first []LVal\n");
    for k in 0..proc.requires.len() {
        out.push_str(&format!("\treqSatisfied_{k} := int64(0)\n"));
    }
    for k in 0..proc.ensures.len() {
        out.push_str(&format!(
            "\tfailed_{k} := false\n\thasShrunk_{k} := false\n\tvar shrunk_{k} []LVal\n\t_ = shrunk_{k}\n"
        ));
    }
    out.push_str(&format!(
        "\tfor attempt := int64(0); attempt < {}; attempt++ {{\n",
        spec.attempts
    ));
    out.push_str("\t\tattemptsDone += 1\n");
    out.push_str("\t\targs := make([]LVal, 0, len(descs))\n\t\tfor _, d := range descs {\n\t\t\targs = append(args, ltvGen(rng, d))\n\t\t}\n");
    out.push_str(&format!(
        "\t\tfail, reqMask, req := ltvRun_{}(args)\n\t\t_ = fail\n\t\t_ = reqMask\n",
        idx
    ));
    for k in 0..proc.requires.len() {
        out.push_str(&format!(
            "\t\tif (reqMask & {}) != 0 {{\n\t\t\treqSatisfied_{k} += 1\n\t\t}}\n",
            1usize << k
        ));
    }
    out.push_str("\t\tif !req {\n\t\t\tcontinue\n\t\t}\n");
    out.push_str("\t\taccepted += 1\n");
    out.push_str("\t\tif first == nil {\n\t\t\tfirst = append([]LVal{}, args...)\n\t\t}\n");
    for k in 0..proc.ensures.len() {
        let mask = 1usize << k;
        out.push_str(&format!(
            "\t\tif !failed_{k} && (fail&{mask}) != 0 {{\n\t\t\tfailed_{k} = true\n\t\t\tshrunk_{k} = ltvShrink_{idx}(args, {mask})\n\t\t\thasShrunk_{k} = true\n\t\t}}\n"
        ));
    }
    if !proc.ensures.is_empty() {
        let all: Vec<String> = (0..proc.ensures.len())
            .map(|k| format!("failed_{k}"))
            .collect();
        out.push_str(&format!(
            "\t\tif {} {{\n\t\t\tbreak\n\t\t}}\n",
            all.join(" && ")
        ));
    }
    out.push_str("\t}\n");
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            format!(
                "ltvNamed({}, first[{}], {})",
                double_quote(&p.name),
                i,
                go_desc_lit(&p.node)
            )
        })
        .collect();
    if proc.api {
        out.push_str("\twitnessJson := \"\"\n\thasWitness := false\n\tif first != nil {\n");
        out.push_str(&format!(
            "\t\twitnessJson = ltvJsonObjN([]LtvNamedDesc{{{}}})\n\t\thasWitness = true\n\t}}\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("\twitnessJson := \"\"\n\thasWitness := false\n");
    }
    for (k, c) in proc.requires.iter().enumerate() {
        out.push_str(&format!(
            "\treqStatus_{k} := \"tested\"\n\treqReason_{k} := \"\"\n\treqHasReason_{k} := false\n"
        ));
        out.push_str(&format!(
            "\tif reqSatisfied_{k} == 0 {{\n\t\treqStatus_{k} = \"failed\"\n\t\treqReason_{k} = \"no_accepted_samples\"\n\t\treqHasReason_{k} = true\n\t}} else if reqSatisfied_{k} < {} {{\n\t\treqStatus_{k} = \"unknown\"\n\t\treqReason_{k} = \"under-sampled\"\n\t\treqHasReason_{k} = true\n\t}}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "\tif reqStatus_{k} == \"tested\" {{\n\t\treqStatus_{k} = \"assumed\"\n\t}}\n"
            ));
        }
        out.push_str(&format!(
            "\tltvEmitResult({}, reqStatus_{k}, {}, attemptsDone, accepted, {}, \"\", false, witnessJson, hasWitness, reqReason_{k}, reqHasReason_{k})\n\tif reqStatus_{k} == \"failed\" {{\n\t\tltvFailedCount += 1\n\t}}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for (k, c) in proc.ensures.iter().enumerate() {
        out.push_str(&format!(
            "\tstatus_{k} := \"tested\"\n\treason_{k} := \"\"\n\thasReason_{k} := false\n"
        ));
        out.push_str(&format!(
            "\tif failed_{k} && hasShrunk_{k} {{\n\t\tstatus_{k} = \"failed\"\n\t}} else if accepted == 0 {{\n\t\tstatus_{k} = \"failed\"\n\t\treason_{k} = \"no_accepted_samples\"\n\t\thasReason_{k} = true\n\t}} else if accepted < {} {{\n\t\tstatus_{k} = \"unknown\"\n\t\treason_{k} = \"under-sampled\"\n\t\thasReason_{k} = true\n\t}}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "\tif status_{k} == \"tested\" {{\n\t\tstatus_{k} = \"assumed\"\n\t}}\n"
            ));
        }
        let shrunk_pairs: Vec<String> = proc
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    "ltvNamed({}, shrunk_{}[{}], {})",
                    double_quote(&p.name),
                    k,
                    i,
                    go_desc_lit(&p.node)
                )
            })
            .collect();
        out.push_str(&format!(
            "\tshrunkJson_{k} := \"\"\n\tif hasShrunk_{k} {{\n\t\tshrunkJson_{k} = ltvJsonObjN([]LtvNamedDesc{{{}}})\n\t}}\n",
            shrunk_pairs.join(", ")
        ));
        out.push_str(&format!(
            "\tltvEmitResult({}, status_{k}, {}, attemptsDone, accepted, {}, shrunkJson_{k}, hasShrunk_{k}, witnessJson, hasWitness, reason_{k}, hasReason_{k})\n\tif status_{k} == \"failed\" {{\n\t\tltvFailedCount += 1\n\t}}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

fn sanitize_test_name(file: &str) -> String {
    let mut out = String::from("TestVerify_");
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
    let syntax = GoSyntax;
    let header = format!(
        "// Generated by lt-verify (Tier 1 native property tests).\n// target: go\n// deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n// seeds: {} attempts\n// source: {}\n",
        spec.attempts, spec.file
    );
    let mut procs = String::new();
    for (idx, proc) in spec.procs.iter().enumerate() {
        let alias = format!("m{}", proc.module_id);
        procs.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &alias)?);
    }
    let mut imports = String::new();
    for (id, path) in &spec.module_imports {
        if procs.contains(&format!("m{}.", id)) {
            imports.push_str(&format!("\tm{} {}\n", id, double_quote(path)));
        }
    }
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("package verifytests\n\n");
    body.push_str("import (\n");
    body.push_str(
        "\t\"fmt\"\n\t\"math/big\"\n\t\"os\"\n\t\"sort\"\n\t\"strconv\"\n\t\"strings\"\n\t\"testing\"\n",
    );
    body.push_str("\tlt \"linguatungga/lt\"\n");
    body.push_str(&imports);
    body.push_str(")\n\n");
    body.push_str(LIB);
    body.push_str("type LtvEnumOrder struct {\n\tName string\n\tVariants []string\n}\n");
    let table = enum_order_table(spec, pkg);
    body.push_str("var ltvEnumOrders = []LtvEnumOrder{\n");
    for (name, tags) in &table {
        body.push_str(&format!(
            "\t{{Name: {}, Variants: []string{{{}}}}},\n",
            double_quote(name),
            tags.iter()
                .map(|t| double_quote(t))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    body.push_str("}\nfunc ltvEnumOrder(name, tag string) int {\n\tfor _, entry := range ltvEnumOrders {\n\t\tif entry.Name == name {\n\t\t\tfor i, variant := range entry.Variants {\n\t\t\t\tif variant == tag { return i }\n\t\t\t}\n\t\t}\n\t}\n\treturn -1\n}\n");
    body.push_str(&procs);
    body.push_str("func ltvDumpCandidates(n int) bool {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("\trng := ltvNewRng({})\n", first.seed));
        let descs = first
            .params
            .iter()
            .map(|p| go_desc_lit(&p.node))
            .collect::<Vec<_>>()
            .join(", ");
        body.push_str(&format!("\tdescs := []*LtvDesc{{{}}}\n", descs));
        body.push_str("\tfor k := 0; k < n; k++ {\n");
        body.push_str("\t\targs := make([]LVal, 0, len(descs))\n\t\tfor _, d := range descs {\n\t\t\targs = append(args, ltvGen(rng, d))\n\t\t}\n");
        body.push_str(
            "\t\tfmt.Println(\"LT_VERIFY_CANDIDATE \" + ltvJsonArr(args, descs))\n\t}\n\treturn true\n",
        );
    } else {
        body.push_str("\treturn false\n");
    }
    body.push_str("}\nfunc ltvRunAll() int64 {\n");
    body.push_str("\tif dump := os.Getenv(\"LT_VERIFY_DUMP_CANDIDATES\"); dump != \"\" {\n\t\tif n, err := strconv.Atoi(dump); err == nil && ltvDumpCandidates(n) {\n\t\t\treturn 0\n\t\t}\n\t}\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("\tltvObligation_{}()\n", idx));
    }
    body.push_str("\treturn ltvFailedCount\n}\n");
    let test_name = sanitize_test_name(&spec.file);
    body.push_str(&format!(
        "func {}_test(t *testing.T) {{\n\tif ltvRunAll() != 0 {{\n\t\tt.Fatalf(\"failed obligations for target go\")\n\t}}\n}}\n",
        test_name
    ));
    let body = body.replace(
        &format!("func {}_test(", test_name),
        &format!("func {}(", test_name),
    );
    Ok(body)
}
