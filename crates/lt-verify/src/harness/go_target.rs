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
}

const LIB: &str = r#"
type LVal struct {
	K int
	N *big.Int
	B bool
	S string
}

const (
	ltvKInt = 0
	ltvKBool = 1
	ltvKStr = 2
	ltvKUnit = 3
)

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
	panic("len unsupported on this value")
}
func ltvEq(a, b LVal) LVal {
	if a.K != b.K {
		return ltvBool(false)
	}
	switch a.K {
	case ltvKInt:
		return ltvBool(a.N.Cmp(b.N) == 0)
	case ltvKBool:
		return ltvBool(a.B == b.B)
	case ltvKStr:
		return ltvBool(a.S == b.S)
	}
	return ltvBool(true)
}
func ltvNe(a, b LVal) LVal { return ltvNot(ltvEq(a, b)) }
func ltvCmp(a, b LVal) int64 {
	if a.K == ltvKInt && b.K == ltvKInt {
		return int64(a.N.Cmp(b.N))
	}
	if a.K == ltvKStr && b.K == ltvKStr {
		if a.S < b.S { return -1 } else if a.S > b.S { return 1 }
		return 0
	}
	if a.K == ltvKBool && b.K == ltvKBool {
		if a.B == b.B { return 0 } else if a.B { return 1 }
		return -1
	}
	return 0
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
func ltvNot(a LVal) LVal { return ltvBool(!ltvTruth(a)) }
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

type LtvRng struct{ A uint32 }
func ltvNewRng(seed uint32) *LtvRng { return &LtvRng{A: seed} }
func (r *LtvRng) Next() float64 {
	r.A = r.A + 0x6d2b79f5
	t := r.A
	t = (t ^ (t >> 15)) * (t | 1)
	t = t ^ (t + ((t ^ (t >> 7)) * (t | 61)))
	return float64(t^(t>>14)) / 4294967296.0
}

type LtvDesc struct {
	Kind     string
	Edges    []*big.Int
	Special  bool
	Unsigned bool
	Min      *big.Int
	Max      *big.Int
}

func ltvPickInt(rng *LtvRng, xs []*big.Int) *big.Int {
	idx := int(rng.Next() * float64(len(xs)))
	if idx >= len(xs) {
		idx = len(xs) - 1
	}
	return new(big.Int).Set(xs[idx])
}
func ltvPickStr(rng *LtvRng, xs []string) string {
	idx := int(rng.Next() * float64(len(xs)))
	if idx >= len(xs) {
		idx = len(xs) - 1
	}
	return xs[idx]
}

func ltvGen(rng *LtvRng, d LtvDesc) LVal {
	switch d.Kind {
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
	}
	return ltvUnit()
}

func ltvShrinkValue(v LVal, d LtvDesc) []LVal {
	out := []LVal{}
	switch d.Kind {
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
	}
	return out
}

func ltvJsonVal(v LVal) string {
	switch v.K {
	case ltvKInt:
		return strconv.Quote(v.N.String())
	case ltvKBool:
		if v.B {
			return "true"
		}
		return "false"
	case ltvKStr:
		return strconv.Quote(v.S)
	}
	return "null"
}

type LtvPair struct {
	Name string
	Val  LVal
}

func ltvPair(name string, v LVal) LtvPair { return LtvPair{Name: name, Val: v} }

func ltvJsonObj(pairs []LtvPair) string {
	out := "{"
	for i, p := range pairs {
		if i > 0 {
			out += ","
		}
		out += strconv.Quote(p.Name) + ":" + ltvJsonVal(p.Val)
	}
	return out + "}"
}

func ltvJsonArr(vals []LVal) string {
	out := "["
	for i, v := range vals {
		if i > 0 {
			out += ","
		}
		out += ltvJsonVal(v)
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

fn desc_lit(d: &Desc) -> String {
    match d {
        Desc::Num {
            edges,
            special,
            unsigned,
            min,
            max,
        } => format!(
            "LtvDesc{{Kind: \"num\", Edges: []*big.Int{{{}}}, Special: {}, Unsigned: {}, Min: {}, Max: {}}}",
            edges
                .iter()
                .map(|e| go_big_lit(*e))
                .collect::<Vec<_>>()
                .join(", "),
            if *special { "true" } else { "false" },
            if *unsigned { "true" } else { "false" },
            go_big_lit(*min),
            go_big_lit(*max)
        ),
        Desc::Bool => "LtvDesc{Kind: \"bool\"}".to_string(),
        Desc::Str => "LtvDesc{Kind: \"str\"}".to_string(),
        Desc::Unit => "LtvDesc{Kind: \"unit\"}".to_string(),
    }
}

fn to_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(ft)) => {
            let cast = match ft {
                IntType::U8 => "uint8",
                IntType::U16 => "uint16",
                IntType::U32 => "uint32",
                IntType::U64 => "uint64",
                IntType::I8 => "int8",
                IntType::I16 => "int16",
                IntType::I32 => "int32",
                IntType::I64 => "int64",
                _ => "int64",
            };
            if ft.is_signed() {
                format!("{}(ltvNum({}).Int64())", cast, expr)
            } else {
                format!("{}(ltvNum({}).Uint64())", cast, expr)
            }
        }
        Some(ScalarKind::Int) => format!("ltvNum({}).Int64()", expr),
        Some(ScalarKind::Bool) => format!("ltvTruth({})", expr),
        Some(ScalarKind::Str) => {
            if ty == "Utf8" {
                format!("lt.Utf8(ltvStrVal({}))", expr)
            } else if ty == "Ascii" {
                format!("lt.Ascii(ltvStrVal({}))", expr)
            } else {
                format!("ltvStrVal({})", expr)
            }
        }
        _ => "struct{}{}".to_string(),
    }
}

fn from_target(ty: &str, expr: &str) -> String {
    match scalar_kind(ty) {
        Some(ScalarKind::Fixed(ft)) if !ft.is_signed() => {
            format!("ltvIntN(new(big.Int).SetUint64(uint64({})))", expr)
        }
        Some(ScalarKind::Fixed(_)) | Some(ScalarKind::Int) => {
            format!("ltvInt64(int64({}))", expr)
        }
        Some(ScalarKind::Bool) => format!("ltvBool({})", expr),
        Some(ScalarKind::Str) => {
            if ty == "Utf8" || ty == "Ascii" {
                format!("ltvStr(string({}))", expr)
            } else {
                format!("ltvStr({})", expr)
            }
        }
        _ => "ltvUnit()".to_string(),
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

    out.push_str(&format!(
        "func ltvRun_{}(args []LVal) (bool, bool) {{\n",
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
                "\tif !ltvTruth({}) {{\n\t\treturn true, false\n\t}}\n",
                code
            ));
        }
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "\tif !ltvTruth({}) {{\n\t\treturn true, false\n\t}}\n",
            code
        ));
    }
    let mut arg_exprs = Vec::new();
    for (i, p) in proc.params.iter().enumerate() {
        arg_exprs.push(to_target(&p.base_type, &format!("a{}", i)));
    }
    let call = format!("{}.{}({})", alias, proc.target_symbol, arg_exprs.join(", "));
    let is_unit = proc.ret_type.as_deref() == Some("Unit");
    if is_unit {
        out.push_str(&format!("\t{}\n\toutv := ltvUnit()\n\t_ = outv\n", call));
    } else {
        out.push_str(&format!("\tres := {}\n", call));
        out.push_str(&format!(
            "\toutv := {}\n\t_ = outv\n",
            from_target(proc.ret_type.as_deref().unwrap_or("Unit"), "res")
        ));
    }
    if proc.ensures.is_empty() {
        out.push_str("\treturn true, true\n}\n");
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
        out.push_str(&format!("\treturn {}, true\n}}\n", expr));
    }

    out.push_str(&format!("func ltvShrink_{}(args []LVal) []LVal {{\n", idx));
    out.push_str("\tbest := append([]LVal{}, args...)\n");
    out.push_str("\tdescs := []LtvDesc{");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.push_str("}\n");
    out.push_str("\tfor iter := 0; iter < 50; iter++ {\n");
    out.push_str("\t\timproved := false\n");
    out.push_str("\t\tfor i := 0; i < len(args); i++ {\n");
    out.push_str("\t\t\tfor _, cand := range ltvShrinkValue(best[i], descs[i]) {\n");
    out.push_str("\t\t\t\ttrial := append([]LVal{}, best...)\n");
    out.push_str("\t\t\t\ttrial[i] = cand\n");
    out.push_str(&format!("\t\t\t\tok, req := ltvRun_{}(trial)\n", idx));
    out.push_str("\t\t\t\tif req && !ok {\n\t\t\t\t\tbest = trial\n\t\t\t\t\timproved = true\n\t\t\t\t\tbreak\n\t\t\t\t}\n");
    out.push_str("\t\t\t}\n");
    out.push_str("\t\t\tif improved {\n\t\t\t\tbreak\n\t\t\t}\n");
    out.push_str("\t\t}\n");
    out.push_str("\t\tif !improved {\n\t\t\tbreak\n\t\t}\n");
    out.push_str("\t}\n\treturn best\n}\n");

    out.push_str(&format!("func ltvObligation_{}() {{\n", idx));
    out.push_str(&format!("\trng := ltvNewRng({})\n", proc.seed));
    out.push_str("\tdescs := []LtvDesc{");
    out.push_str(
        &proc
            .params
            .iter()
            .map(|p| desc_lit(&p.desc))
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.push_str("}\n");
    out.push_str("\taccepted := int64(0)\n\tattemptsDone := int64(0)\n\tfailed := false\n\tvar shrunk []LVal\n\tvar first []LVal\n");
    out.push_str(&format!(
        "\tfor attempt := int64(0); attempt < {}; attempt++ {{\n",
        spec.attempts
    ));
    out.push_str("\t\tattemptsDone += 1\n");
    out.push_str("\t\targs := make([]LVal, 0, len(descs))\n\t\tfor _, d := range descs {\n\t\t\targs = append(args, ltvGen(rng, d))\n\t\t}\n");
    out.push_str(&format!("\t\tok, req := ltvRun_{}(args)\n", idx));
    out.push_str("\t\tif !req {\n\t\t\tcontinue\n\t\t}\n");
    out.push_str("\t\taccepted += 1\n");
    out.push_str("\t\tif first == nil {\n\t\t\tfirst = append([]LVal{}, args...)\n\t\t}\n");
    out.push_str(&format!("\t\tif !ok {{\n\t\t\tfailed = true\n\t\t\tshrunk = ltvShrink_{}(args)\n\t\t\tbreak\n\t\t}}\n", idx));
    out.push_str("\t}\n");
    out.push_str("\tstatus := \"tested\"\n\treason := \"\"\n\thasReason := false\n");
    out.push_str(&format!(
        "\tif failed && shrunk != nil {{\n\t\tstatus = \"failed\"\n\t}} else if accepted == 0 {{\n\t\tstatus = \"failed\"\n\t\treason = \"no_accepted_samples\"\n\t\thasReason = true\n\t}} else if accepted < {} {{\n\t\tstatus = \"unknown\"\n\t\treason = \"under-sampled\"\n\t\thasReason = true\n\t}}\n",
        spec.min_accepted
    ));
    out.push_str("\treqStatus := \"tested\"\n\treqReason := \"\"\n\treqHasReason := false\n");
    out.push_str(&format!(
        "\tif accepted == 0 {{\n\t\treqStatus = \"failed\"\n\t\treqReason = \"no_accepted_samples\"\n\t\treqHasReason = true\n\t}} else if accepted < {} {{\n\t\treqStatus = \"unknown\"\n\t\treqReason = \"under-sampled\"\n\t\treqHasReason = true\n\t}}\n",
        spec.min_accepted
    ));
    if proc.assumption_count > 0 {
        out.push_str("\tif status == \"tested\" {\n\t\tstatus = \"assumed\"\n\t}\n");
        out.push_str("\tif reqStatus == \"tested\" {\n\t\treqStatus = \"assumed\"\n\t}\n");
    }
    let param_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("ltvPair({}, shrunk[{}])", double_quote(&p.name), i))
        .collect();
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("ltvPair({}, first[{}])", double_quote(&p.name), i))
        .collect();
    out.push_str("\tshrunkJson := \"\"\n\tif shrunk != nil {\n");
    out.push_str(&format!(
        "\t\tshrunkJson = ltvJsonObj([]LtvPair{{{}}})\n\t}}\n",
        param_pairs.join(", ")
    ));
    if proc.api {
        out.push_str("\twitnessJson := \"\"\n\thasWitness := false\n\tif first != nil {\n");
        out.push_str(&format!(
            "\t\twitnessJson = ltvJsonObj([]LtvPair{{{}}})\n\t\thasWitness = true\n\t}}\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("\twitnessJson := \"\"\n\thasWitness := false\n");
    }
    for c in &proc.requires {
        out.push_str(&format!(
            "\tltvEmitResult({}, reqStatus, {}, attemptsDone, accepted, {}, \"\", false, witnessJson, hasWitness, reqReason, reqHasReason)\n\tif reqStatus == \"failed\" {{\n\t\tltvFailedCount += 1\n\t}}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for c in &proc.ensures {
        out.push_str(&format!(
            "\tltvEmitResult({}, status, {}, attemptsDone, accepted, {}, shrunkJson, shrunk != nil, witnessJson, hasWitness, reason, hasReason)\n\tif status == \"failed\" {{\n\t\tltvFailedCount += 1\n\t}}\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("\t_, _, _, _, _, _, _, _, _, _, _, _ = accepted, attemptsDone, failed, shrunk, first, status, reason, hasReason, reqStatus, reqReason, reqHasReason, shrunkJson\n");
    out.push_str("\t_, _ = witnessJson, hasWitness\n");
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
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut imports = String::new();
    let mut next_alias = 0usize;
    for proc in &spec.procs {
        if !aliases.contains_key(&proc.target_import) {
            let alias = format!("pkg{}", next_alias);
            next_alias += 1;
            aliases.insert(proc.target_import.clone(), alias.clone());
            imports.push_str(&format!(
                "\t{} {}\n",
                alias,
                double_quote(&proc.target_import)
            ));
        }
    }
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("package verifytests\n\n");
    body.push_str("import (\n");
    body.push_str(
        "\t\"fmt\"\n\t\"math/big\"\n\t\"os\"\n\t\"strconv\"\n\t\"strings\"\n\t\"testing\"\n",
    );
    body.push_str("\tlt \"linguatungga/lt\"\n");
    body.push_str(&imports);
    body.push_str(")\n\n");
    body.push_str(LIB);
    for (idx, proc) in spec.procs.iter().enumerate() {
        let alias = aliases
            .get(&proc.target_import)
            .cloned()
            .unwrap_or_else(|| "pkg0".to_string());
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &alias)?);
    }
    body.push_str("func ltvDumpCandidates(n int) bool {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("\trng := ltvNewRng({})\n", first.seed));
        body.push_str("\tdescs := []LtvDesc{");
        body.push_str(
            &first
                .params
                .iter()
                .map(|p| desc_lit(&p.desc))
                .collect::<Vec<_>>()
                .join(", "),
        );
        body.push_str("}\n\tfor k := 0; k < n; k++ {\n");
        body.push_str("\t\targs := []LVal{}\n\t\tfor _, d := range descs {\n\t\t\targs = append(args, ltvGen(rng, d))\n\t\t}\n");
        body.push_str(
            "\t\tfmt.Println(\"LT_VERIFY_CANDIDATE \" + ltvJsonArr(args))\n\t}\n\treturn true\n",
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
    // Ensure the function name starts with Test and has a valid suffix.
    let body = body.replace(
        &format!("func {}_test(", test_name),
        &format!("func {}(", test_name),
    );
    Ok(body)
}
