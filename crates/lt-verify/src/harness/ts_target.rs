use super::*;

struct TsSyntax;

impl Syntax for TsSyntax {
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
    fn struct_lit(&self, name: &str, fields: &[(String, String)]) -> String {
        let fields = fields
            .iter()
            .map(|(fname, val)| format!("[{}, {}]", double_quote(fname), val))
            .collect::<Vec<_>>()
            .join(", ");
        format!("ltvStruct({}, [{}])", self.quote(name), fields)
    }
    fn let_expr(&self, name: &str, value: &str, body: &str) -> String {
        format!("(() => {{ const {name}: LVal = {value}; return {body}; }})()")
    }
    fn clause_eval(&self, code: &str) -> String {
        format!("ltvClause(() => ({code}))")
    }
    fn lambda_expr(&self, _id: usize, body: &str, captures: &[String]) -> String {
        format!(
            "ltvClosure((args: LVal[], env: LVal[]): LVal => ({}), [{}])",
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
type LVal =
  | { k: "int"; n: bigint }
  | { k: "bool"; b: boolean }
  | { k: "str"; s: string }
  | { k: "unit" }
  | { k: "list"; items: LVal[] }
  | { k: "map"; entries: [LVal, LVal][] }
  | { k: "dict"; entries: [LVal, LVal][] }
  | { k: "set"; items: LVal[] }
  | { k: "struct"; name: string; fields: [string, LVal][] }
  | { k: "variant"; name: string; tag: string; payload: LVal[] }
  | { k: "closure"; fn: (args: LVal[], env: LVal[]) => LVal; env: LVal[] };

const ltvIntS = (s: string): LVal => ({ k: "int", n: BigInt(s) });
const ltvBool = (b: boolean): LVal => ({ k: "bool", b });
const ltvStr = (s: string): LVal => ({ k: "str", s });
const ltvUnit = (): LVal => ({ k: "unit" });
const ltvList = (items: LVal[]): LVal => ({ k: "list", items });
const ltvStruct = (name: string, fields: [string, LVal][]): LVal => ({ k: "struct", name, fields });
const ltvVariant = (name: string, tag: string, payload: LVal[]): LVal => ({ k: "variant", name, tag, payload });
const ltvClosure = (fn: (args: LVal[], env: LVal[]) => LVal, env: LVal[]): LVal => ({ k: "closure", fn, env });
const ltvArg = (args: LVal[], index: number): LVal => args[index];
const ltvEnv = (env: LVal[], index: number): LVal => env[index];
const ltvEnumShort = (name: string): string => {
  const i = name.lastIndexOf("::");
  return i >= 0 ? name.slice(i + 2) : name;
};
const ltvCall = (f: LVal, args: LVal[]): LVal => {
  if (f.k !== "closure") throw new Error("expected closure");
  return f.fn(args, f.env);
};
const ltvSome = (v: LVal): LVal => ltvVariant("Option", "Some", [v]);
const ltvNone = (): LVal => ltvVariant("Option", "None", []);
const ltvOk = (v: LVal): LVal => ltvVariant("Result", "Ok", [v]);
const ltvErr = (v: LVal): LVal => ltvVariant("Result", "Err", [v]);
const ltvMapOf = (entries: [LVal, LVal][]): LVal => {
  const out: [LVal, LVal][] = [];
  for (const [key, value] of entries) ltvMapInsert(out, key, value);
  return { k: "map", entries: out };
};
const ltvDictOf = (entries: [LVal, LVal][]): LVal => {
  const out: [LVal, LVal][] = [];
  for (const [key, value] of entries) ltvDictInsert(out, key, value);
  return { k: "dict", entries: out };
};
const ltvSetOf = (items: LVal[]): LVal => {
  const out: LVal[] = [];
  for (const item of items) {
    if (!out.some((existing) => ltvEqRaw(existing, item))) out.push(item);
  }
  out.sort(ltvCmp);
  return { k: "set", items: out };
};
const ltvMapInsert = (entries: [LVal, LVal][], key: LVal, value: LVal): void => {
  const at = entries.findIndex(([existing]) => ltvEqRaw(existing, key));
  if (at >= 0) { entries[at] = [key, value]; return; }
  let index = 0;
  while (index < entries.length && ltvCmp(entries[index][0], key) < 0) index++;
  entries.splice(index, 0, [key, value]);
};
const ltvDictInsert = (entries: [LVal, LVal][], key: LVal, value: LVal): void => {
  const at = entries.findIndex(([existing]) => ltvEqRaw(existing, key));
  if (at >= 0) entries[at] = [key, value];
  else entries.push([key, value]);
};
const ltvMap = (items: LVal): LVal => {
  if (items.k !== "list") throw new Error("expected list for map literal");
  const entries: [LVal, LVal][] = items.items.map((pair) => {
    if (pair.k !== "list" || pair.items.length !== 2) throw new Error("expected map entry pair");
    return [pair.items[0], pair.items[1]] as [LVal, LVal];
  });
  return ltvMapOf(entries);
};
const ltvDict = (items: LVal): LVal => {
  if (items.k !== "list") throw new Error("expected list for dict literal");
  const entries: [LVal, LVal][] = items.items.map((pair) => {
    if (pair.k !== "list" || pair.items.length !== 2) throw new Error("expected dict entry pair");
    return [pair.items[0], pair.items[1]] as [LVal, LVal];
  });
  return ltvDictOf(entries);
};
const ltvSet = (items: LVal): LVal => {
  if (items.k !== "list") throw new Error("expected list for set literal");
  return ltvSetOf(items.items);
};
const ltvMapFrom = (items: LVal): LVal => {
  if (items.k !== "list") throw new Error("map.from expects a list of entries");
  const entries: [LVal, LVal][] = [];
  for (const item of items.items) {
    if (item.k === "struct") {
      const key = item.fields.find(([n]) => n === "key") ?? item.fields.find(([n]) => n === "first");
      const value = item.fields.find(([n]) => n === "value") ?? item.fields.find(([n]) => n === "second");
      if (key === undefined || value === undefined) throw new Error("map.from entry is missing key/value");
      entries.push([key[1], value[1]]);
    } else if (item.k === "list" && item.items.length === 2) {
      entries.push([item.items[0], item.items[1]]);
    } else {
      throw new Error("map.from expects Entry(key, value) values");
    }
  }
  return ltvMapOf(entries);
};
const ltvPatNullary = (v: LVal, name: string): boolean =>
  !(v.k === "variant" && ltvEnumOrder(v.name, name) >= 0) || v.tag === name;
const ltvPatVariant = (v: LVal, tag: string, argc: number): boolean =>
  v.k === "variant" && v.tag === tag && v.payload.length === argc;
const ltvPatNone = (v: LVal): boolean =>
  v.k === "variant" && v.name === "Option" && v.tag === "None";
const ltvPatStruct = (v: LVal): boolean => v.k === "struct";
const ltvHasField = (v: LVal, name: string): boolean =>
  v.k === "struct" && v.fields.some(([fname]) => fname === name);
const ltvPatField = (v: LVal, name: string): LVal => ltvField(v, name);
const ltvPatPayload = (v: LVal, index: number): LVal => {
  if (v.k !== "variant" || index < 0 || index >= v.payload.length) {
    throw new Error("expected variant payload");
  }
  return v.payload[index];
};
const ltvMatchFail = (): LVal => { throw new Error("non-exhaustive match in contract"); };
class LtvPropagate {
  value: LVal;
  constructor(value: LVal) { this.value = value; }
}
const ltvTry = (v: LVal): LVal => {
  if (v.k === "variant") {
    if ((v.name === "Option" && v.tag === "Some") || (v.name === "Result" && v.tag === "Ok")) {
      return v.payload[0];
    }
    if ((v.name === "Option" && v.tag === "None") || (v.name === "Result" && v.tag === "Err")) {
      throw new LtvPropagate(v);
    }
  }
  throw new Error("`?` expects Option or Result");
};
const ltvClause = (fn: () => LVal): boolean => {
  try {
    return ltvTruth(fn());
  } catch (e) {
    if (e instanceof LtvPropagate) return false;
    throw e;
  }
};

const ltvNum = (v: LVal): bigint => {
  if (v.k !== "int") throw new Error("expected int LVal");
  return v.n;
};
const ltvTruth = (v: LVal): boolean => {
  if (v.k !== "bool") throw new Error("expected bool LVal");
  return v.b;
};
const ltvStrVal = (v: LVal): string => {
  if (v.k !== "str") throw new Error("expected str LVal");
  return v.s;
};
const ltvLen = (v: LVal): LVal => {
  if (v.k === "str") return ltvIntS(String([...v.s].length));
  if (v.k === "list") return ltvIntS(String(v.items.length));
  if (v.k === "map" || v.k === "dict") return ltvIntS(String(v.entries.length));
  if (v.k === "set") return ltvIntS(String(v.items.length));
  throw new Error("len unsupported on this value");
};
const ltvField = (v: LVal, name: string): LVal => {
  if (v.k === "struct") {
    for (const [fname, fval] of v.fields) if (fname === name) return fval;
  }
  throw new Error("field unsupported on this value: " + name);
};
const ltvIndex = (v: LVal, idx: LVal): LVal => {
  if (v.k === "list") {
    const n = ltvNum(idx);
    if (n < 0n || n >= BigInt(v.items.length)) return ltvNone();
    return ltvSome(v.items[Number(n)]);
  }
  if (v.k === "str") {
    const n = ltvNum(idx);
    const chars = [...v.s];
    if (n < 0n || n >= BigInt(chars.length)) return ltvNone();
    return ltvSome(ltvStr(chars[Number(n)]));
  }
  if (v.k === "map" || v.k === "dict") {
    const entry = v.entries.find(([key]) => ltvEqRaw(key, idx));
    return entry === undefined ? ltvNone() : ltvSome(entry[1]);
  }
  throw new Error("index unsupported on this value");
};
const ltvEqRaw = (a: LVal, b: LVal): boolean => {
  if (a.k !== b.k) return false;
  if (a.k === "int") return a.n === (b as any).n;
  if (a.k === "bool") return a.b === (b as any).b;
  if (a.k === "str") return a.s === (b as any).s;
  if (a.k === "unit") return true;
  if (a.k === "list") {
    const y = b as any;
    if (a.items.length !== y.items.length) return false;
    return a.items.every((item, i) => ltvEqRaw(item, y.items[i]));
  }
  if (a.k === "map") {
    const y = b as any;
    if (a.entries.length !== y.entries.length) return false;
    return a.entries.every((entry, i) => ltvEqRaw(entry[0], y.entries[i][0]) && ltvEqRaw(entry[1], y.entries[i][1]));
  }
  if (a.k === "dict") {
    const y = b as any;
    if (a.entries.length !== y.entries.length) return false;
    return a.entries.every(([key, value]) =>
      y.entries.some(([otherKey, otherValue]: [LVal, LVal]) => ltvEqRaw(key, otherKey) && ltvEqRaw(value, otherValue)),
    );
  }
  if (a.k === "set") {
    const y = b as any;
    if (a.items.length !== y.items.length) return false;
    return a.items.every((item) => y.items.some((other: LVal) => ltvEqRaw(item, other)));
  }
  if (a.k === "struct") {
    const y = b as any;
    if (a.name !== y.name || a.fields.length !== y.fields.length) return false;
    return a.fields.every(([n, v], i) => y.fields[i][0] === n && ltvEqRaw(v, y.fields[i][1]));
  }
  const y = b as any;
  return a.name === y.name && a.tag === y.tag && a.payload.length === y.payload.length
    && a.payload.every((item, i) => ltvEqRaw(item, y.payload[i]));
};
const ltvEq = (a: LVal, b: LVal): LVal => ltvBool(ltvEqRaw(a, b));
const ltvNe = (a: LVal, b: LVal): LVal => ltvNot(ltvEq(a, b));
const ltvStrCmp = (a: string, b: string): number => {
  const xs = [...a], ys = [...b];
  const n = Math.min(xs.length, ys.length);
  for (let i = 0; i < n; i++) {
    const x = xs[i].codePointAt(0) as number;
    const y = ys[i].codePointAt(0) as number;
    if (x !== y) return x < y ? -1 : 1;
  }
  return xs.length < ys.length ? -1 : xs.length > ys.length ? 1 : 0;
};
const ltvRank = (v: LVal): number => {
  switch (v.k) {
    case "int": return 0;
    case "bool": return 1;
    case "str": return 2;
    case "unit": return 3;
    case "list": return 4;
    case "map": return 5;
    case "dict": return 6;
    case "set": return 7;
    case "struct": return 8;
    case "variant": return 9;
  }
};
const ltvCmpSeq = (xs: LVal[], ys: LVal[]): number => {
  const n = Math.min(xs.length, ys.length);
  for (let i = 0; i < n; i++) {
    const c = ltvCmp(xs[i], ys[i]);
    if (c !== 0) return c;
  }
  return xs.length < ys.length ? -1 : xs.length > ys.length ? 1 : 0;
};
const ltvCmpPairs = (xs: [LVal, LVal][], ys: [LVal, LVal][]): number => {
  const n = Math.min(xs.length, ys.length);
  for (let i = 0; i < n; i++) {
    const k = ltvCmp(xs[i][0], ys[i][0]);
    if (k !== 0) return k;
    const v = ltvCmp(xs[i][1], ys[i][1]);
    if (v !== 0) return v;
  }
  return xs.length < ys.length ? -1 : xs.length > ys.length ? 1 : 0;
};
const ltvCmp = (a: LVal, b: LVal): number => {
  const ra = ltvRank(a), rb = ltvRank(b);
  if (ra !== rb) return ra < rb ? -1 : 1;
  switch (a.k) {
    case "int":
      return a.n < (b as any).n ? -1 : a.n > (b as any).n ? 1 : 0;
    case "bool": {
      const bb = (b as any).b;
      return a.b === bb ? 0 : a.b ? 1 : -1;
    }
    case "str":
      return ltvStrCmp(a.s, (b as any).s);
    case "unit":
      return 0;
    case "list":
      return ltvCmpSeq(a.items, (b as any).items);
    case "map":
      return ltvCmpPairs(a.entries, (b as any).entries);
    case "dict": {
      const sortEntries = (entries: [LVal, LVal][]): [LVal, LVal][] =>
        [...entries].sort((x, y) => ltvCmp(x[0], y[0]));
      return ltvCmpPairs(sortEntries(a.entries), sortEntries((b as any).entries));
    }
    case "set":
      return ltvCmpSeq(a.items, (b as any).items);
    case "struct": {
      const y = b as any;
      const nc = ltvStrCmp(a.name, y.name);
      if (nc !== 0) return nc;
      const n = Math.min(a.fields.length, y.fields.length);
      for (let i = 0; i < n; i++) {
        const c = ltvCmp(a.fields[i][1], y.fields[i][1]);
        if (c !== 0) return c;
      }
      return a.fields.length < y.fields.length ? -1 : a.fields.length > y.fields.length ? 1 : 0;
    }
    case "variant": {
      const y = b as any;
      const nc = ltvStrCmp(a.name, y.name);
      if (nc !== 0) return nc;
      const ao = ltvEnumOrder(a.name, a.tag);
      const bo = ltvEnumOrder(y.name, y.tag);
      const oc = ao >= 0 && bo >= 0 ? (ao < bo ? -1 : ao > bo ? 1 : 0) : ltvStrCmp(a.tag, y.tag);
      if (oc !== 0) return oc;
      return ltvCmpSeq(a.payload, y.payload);
    }
  }
  return 0;
};
const ltvLt = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) < 0);
const ltvLe = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) <= 0);
const ltvGt = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) > 0);
const ltvGe = (a: LVal, b: LVal): LVal => ltvBool(ltvCmp(a, b) >= 0);
const ltvAdd = (a: LVal, b: LVal): LVal => ({ k: "int", n: ltvNum(a) + ltvNum(b) });
const ltvSub = (a: LVal, b: LVal): LVal => ({ k: "int", n: ltvNum(a) - ltvNum(b) });
const ltvMul = (a: LVal, b: LVal): LVal => ({ k: "int", n: ltvNum(a) * ltvNum(b) });
const ltvDiv = (a: LVal, b: LVal): LVal => {
  const x = ltvNum(a), y = ltvNum(b);
  if (y === 0n) throw new Error("division by zero");
  return { k: "int", n: x / y };
};
const ltvRem = (a: LVal, b: LVal): LVal => {
  const x = ltvNum(a), y = ltvNum(b);
  if (y === 0n) throw new Error("division by zero");
  return { k: "int", n: x % y };
};
const ltvNeg = (a: LVal): LVal => ({ k: "int", n: -ltvNum(a) });
const ltvNot = (a: LVal): LVal => ltvBool(!ltvTruth(a));
const ltvAsciiWs = " \t\n\r";
const ltvTrimAscii = (value: string): string => {
  let start = 0;
  let end = value.length;
  while (start < end && ltvAsciiWs.includes(value[start])) start += 1;
  while (end > start && ltvAsciiWs.includes(value[end - 1])) end -= 1;
  return value.slice(start, end);
};
const ltvIsWs = (ch: string): boolean => {
  const cp = ch.codePointAt(0) ?? 0;
  return (
    (cp >= 0x0009 && cp <= 0x000d) || cp === 0x0020 || cp === 0x0085 ||
    cp === 0x00a0 || cp === 0x1680 || (cp >= 0x2000 && cp <= 0x200a) ||
    cp === 0x2028 || cp === 0x2029 || cp === 0x202f || cp === 0x205f || cp === 0x3000
  );
};
const ltvBlankLine = (line: string): boolean => [...line].every(ltvIsWs);
const ltvWsCount = (line: string): number => {
  let count = 0;
  for (const ch of line) {
    if (!ltvIsWs(ch)) break;
    count += 1;
  }
  return count;
};
const ltvParseFixed = (base: LVal, bits: number, signed: boolean): LVal => {
  if (base.k !== "str" || base.s === undefined) throw new Error("parse expects Utf8");
  const t = ltvTrimAscii(base.s);
  if (t.length === 0) return ltvNone();
  let neg = false;
  let body = t;
  if (body[0] === "+" || body[0] === "-") {
    neg = body[0] === "-";
    body = body.slice(1);
  }
  if (body.length === 0 || !/^[0-9]+$/.test(body)) return ltvNone();
  if (!signed && neg) return ltvNone();
  const sig = body.replace(/^0+/, "") || "0";
  if (sig.length > 39) return ltvNone();
  const mag = BigInt(sig);
  if (signed) {
    const limit = 1n << BigInt(bits - 1);
    if (neg) {
      if (mag > limit) return ltvNone();
      return ltvSome({ k: "int", n: -mag });
    }
    if (mag >= limit) return ltvNone();
    return ltvSome({ k: "int", n: mag });
  }
  const max = (1n << BigInt(bits)) - 1n;
  if (mag > max) return ltvNone();
  return ltvSome({ k: "int", n: mag });
};
const ltvMethod = (base: LVal, name: string, argList: LVal): LVal => {
  if (argList.k !== "list") throw new Error("expected method args");
  const args = argList.items;
  if (name === "len" && args.length === 0) return ltvLen(base);
  if (name === "get" && args.length === 1) {
    if (base.k === "str") {
      const n = ltvNum(args[0]);
      const chars = [...base.s];
      if (n < 0n || n >= BigInt(chars.length)) return ltvNone();
      const cp = chars[Number(n)].codePointAt(0) as number;
      return ltvSome(ltvIntS(String(cp)));
    }
    return ltvIndex(base, args[0]);
  }
  if (name === "contains" && args.length === 1) {
    if (base.k === "list") return ltvBool(base.items.some((item) => ltvEqRaw(item, args[0])));
    if (base.k === "map" || base.k === "dict") return ltvBool(base.entries.some(([k]) => ltvEqRaw(k, args[0])));
    if (base.k === "set") return ltvBool(base.items.some((item) => ltvEqRaw(item, args[0])));
    if (base.k === "str" && args[0].k === "str") return ltvBool(base.s.includes(args[0].s));
    throw new Error("contains unsupported on this value");
  }
  if (name === "contains_key" && args.length === 1) {
    if (base.k === "map" || base.k === "dict") return ltvBool(base.entries.some(([k]) => ltvEqRaw(k, args[0])));
    throw new Error("contains_key expects Map or Dict");
  }
  if (name === "keys" && args.length === 0) {
    if (base.k === "map" || base.k === "dict") return ltvList(base.entries.map(([k]) => k));
    throw new Error("keys expects Map or Dict");
  }
  if (name === "values" && args.length === 0) {
    if (base.k === "map" || base.k === "dict") return ltvList(base.entries.map(([, v]) => v));
    throw new Error("values expects Map or Dict");
  }
  if (name === "entries" && args.length === 0) {
    if (base.k === "map" || base.k === "dict") {
      return ltvList(base.entries.map(([k, v]) => ltvStruct("Pair", [["first", k], ["second", v]])));
    }
    throw new Error("entries expects Map or Dict");
  }
  if (name === "insert") {
    if (base.k === "map" && args.length === 2) return ltvMapOf([...base.entries.map((e) => [e[0], e[1]] as [LVal, LVal]), [args[0], args[1]]]);
    if (base.k === "dict" && args.length === 2) return ltvDictOf([...base.entries.map((e) => [e[0], e[1]] as [LVal, LVal]), [args[0], args[1]]]);
    if (base.k === "set" && args.length === 1) return ltvSetOf([...base.items, args[0]]);
    throw new Error("insert unsupported on this value");
  }
  if (name === "remove" && args.length === 1) {
    if (base.k === "map") return ltvMapOf(base.entries.filter(([k]) => !ltvEqRaw(k, args[0])).map((e) => [e[0], e[1]] as [LVal, LVal]));
    if (base.k === "dict") return ltvDictOf(base.entries.filter(([k]) => !ltvEqRaw(k, args[0])).map((e) => [e[0], e[1]] as [LVal, LVal]));
    if (base.k === "set") return ltvSetOf(base.items.filter((item) => !ltvEqRaw(item, args[0])));
    throw new Error("remove unsupported on this value");
  }
  if ((name === "union" || name === "intersect" || name === "difference") && args.length === 1) {
    if (base.k === "set" && args[0].k === "set") {
      const right = args[0].items;
      if (name === "union") return ltvSetOf([...base.items, ...right]);
      if (name === "intersect") return ltvSetOf(base.items.filter((item) => right.some((o) => ltvEqRaw(item, o))));
      return ltvSetOf(base.items.filter((item) => !right.some((o) => ltvEqRaw(item, o))));
    }
    throw new Error("set operation expects Set");
  }
  if (name === "is_some" && args.length === 0 && base.k === "variant") return ltvBool(base.name === "Option" && base.tag === "Some");
  if (name === "is_none" && args.length === 0 && base.k === "variant") return ltvBool(base.name === "Option" && base.tag === "None");
  if (name === "is_ok" && args.length === 0 && base.k === "variant") return ltvBool(base.name === "Result" && base.tag === "Ok");
  if (name === "is_err" && args.length === 0 && base.k === "variant") return ltvBool(base.name === "Result" && base.tag === "Err");
  if (name === "unwrap_or" && args.length === 1 && base.k === "variant") {
    if (base.name === "Option") return base.tag === "Some" ? base.payload[0] : args[0];
    if (base.name === "Result") return base.tag === "Ok" ? base.payload[0] : args[0];
  }
  if (name === "push" && args.length === 1 && base.k === "list") return ltvList([...base.items, args[0]]);
  if (name === "pop" && args.length === 0 && base.k === "list") return base.items.length === 0 ? ltvNone() : ltvSome(base.items[base.items.length - 1]);
  if (name === "reverse" && args.length === 0 && base.k === "list") return ltvList([...base.items].reverse());
  if (name === "concat" && args.length === 1 && base.k === "list" && args[0].k === "list") return ltvList([...base.items, ...args[0].items]);
  if (name === "slice" && args.length === 2 && base.k === "list") {
    const length = base.items.length;
    const bound = (value: LVal): number => {
      const n = ltvNum(value);
      if (n <= 0n) return 0;
      if (n >= BigInt(length)) return length;
      return Number(n);
    };
    const from = bound(args[0]);
    const to = bound(args[1]);
    return ltvList(from > to ? [] : base.items.slice(from, to));
  }
  if (name === "take" && args.length === 1 && base.k === "list") {
    const length = base.items.length;
    const n = ltvNum(args[0]);
    const end = n <= 0n ? 0 : n >= BigInt(length) ? length : Number(n);
    return ltvList(base.items.slice(0, end));
  }
  if (name === "drop" && args.length === 1 && base.k === "list") {
    const length = base.items.length;
    const n = ltvNum(args[0]);
    const start = n <= 0n ? 0 : n >= BigInt(length) ? length : Number(n);
    return ltvList(base.items.slice(start));
  }
  if (name === "flat_map" && args.length === 1 && base.k === "list") {
    const out: LVal[] = [];
    for (const item of base.items) {
      const produced = ltvCall(args[0], [item]);
      if (produced.k !== "list") throw new Error("flat_map mapper must return list");
      out.push(...produced.items);
    }
    return ltvList(out);
  }
  if (name === "unique" && args.length === 0 && base.k === "list") {
    const out: LVal[] = [];
    for (const item of base.items) {
      if (!out.some((seen) => ltvEqRaw(seen, item))) out.push(item);
    }
    return ltvList(out);
  }
  if (name === "min" && args.length === 0 && base.k === "list") {
    if (base.items.length === 0) return ltvNone();
    let best = base.items[0];
    for (const item of base.items.slice(1)) if (ltvCmp(item, best) < 0) best = item;
    return ltvSome(best);
  }
  if (name === "max" && args.length === 0 && base.k === "list") {
    if (base.items.length === 0) return ltvNone();
    let best = base.items[0];
    for (const item of base.items.slice(1)) if (ltvCmp(item, best) > 0) best = item;
    return ltvSome(best);
  }
  if (name === "index_of" && args.length === 1 && base.k === "list") {
    const idx = base.items.findIndex((item) => ltvEqRaw(item, args[0]));
    return idx < 0 ? ltvNone() : ltvSome(ltvIntS(String(idx)));
  }
  if (name === "join" && args.length === 1 && base.k === "list" && args[0].k === "str") {
    const parts = base.items.map((item) => ltvStrVal(item));
    return ltvStr(parts.join(args[0].s));
  }
  if (name === "map" && args.length === 1) {
    const f = args[0];
    if (base.k === "list") return ltvList(base.items.map((item) => ltvCall(f, [item])));
    if (base.k === "variant" && base.name === "Option") return base.tag === "Some" ? ltvSome(ltvCall(f, [base.payload[0]])) : ltvNone();
    if (base.k === "variant" && base.name === "Result") return base.tag === "Ok" ? ltvOk(ltvCall(f, [base.payload[0]])) : base;
  }
  if (name === "filter" && args.length === 1 && base.k === "list") {
    return ltvList(base.items.filter((item) => ltvTruth(ltvCall(args[0], [item]))));
  }
  if (name === "fold" && args.length === 2 && base.k === "list") {
    let acc = args[0];
    for (const item of base.items) acc = ltvCall(args[1], [acc, item]);
    return acc;
  }
  if ((name === "any" || name === "all") && args.length === 1 && base.k === "list") {
    let result = name === "all";
    for (const item of base.items) {
      const ok = ltvTruth(ltvCall(args[0], [item]));
      if (name === "any" && ok) { result = true; break; }
      if (name === "all" && !ok) { result = false; break; }
    }
    return ltvBool(result);
  }
  if (name === "sort" && args.length === 0 && base.k === "list") {
    return ltvList([...base.items].sort(ltvCmp));
  }
  if (name === "sort_by" && args.length === 1 && base.k === "list") {
    const keyed = base.items.map((item) => [ltvCall(args[0], [item]), item] as [LVal, LVal]);
    keyed.sort((a, b) => ltvCmp(a[0], b[0]));
    return ltvList(keyed.map((x) => x[1]));
  }
  if (name === "enumerate" && args.length === 0 && base.k === "list") {
    return ltvList(base.items.map((item, i) => ltvStruct("Pair", [["first", ltvIntS(String(i))], ["second", item]])));
  }
  if (name === "zip" && args.length === 1 && base.k === "list" && args[0].k === "list") {
    const n = Math.min(base.items.length, args[0].items.length);
    const out: LVal[] = [];
    for (let i = 0; i < n; i++) out.push(ltvStruct("Pair", [["first", base.items[i]], ["second", args[0].items[i]]]));
    return ltvList(out);
  }
  if (name === "and_then" && args.length === 1 && base.k === "variant") {
    const f = args[0];
    if (base.name === "Option") return base.tag === "Some" ? ltvCall(f, [base.payload[0]]) : ltvNone();
    if (base.name === "Result") return base.tag === "Ok" ? ltvCall(f, [base.payload[0]]) : base;
  }
  if (name === "map_err" && args.length === 1 && base.k === "variant" && base.name === "Result") {
    return base.tag === "Err" ? ltvErr(ltvCall(args[0], [base.payload[0]])) : base;
  }
  if (base.k === "str" && base.s !== undefined) {
    const chars = [...base.s];
    if (name === "trim" && args.length === 0) return ltvStr(ltvTrimAscii(base.s));
    if (name === "trim_indent" && args.length === 0) {
      const lines = base.s.split("\n");
      if (lines.length > 0 && lines[0] === "") lines.shift();
      while (lines.length > 0 && ltvBlankLine(lines[lines.length - 1])) lines.pop();
      const nonBlank = lines.filter((l) => !ltvBlankLine(l));
      const cut = nonBlank.length === 0 ? 0 : Math.min(...nonBlank.map(ltvWsCount));
      return ltvStr(lines.map((l) => Array.from(l).slice(cut).join("")).join("\n"));
    }
    if (name === "lower" && args.length === 0) return ltvStr(base.s.replace(/[A-Z]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) + 32)));
    if (name === "upper" && args.length === 0) return ltvStr(base.s.replace(/[a-z]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) - 32)));
    if (name === "chars" && args.length === 0) return ltvList(chars.map((ch) => ltvStr(ch)));
    if (name === "split" && args.length === 1 && args[0].k === "str") {
      return ltvList(args[0].s.length === 0 ? chars.map((ch) => ltvStr(ch)) : base.s.split(args[0].s).map((part) => ltvStr(part)));
    }
    if ((name === "starts_with" || name === "ends_with") && args.length === 1 && args[0].k === "str") {
      return ltvBool(name === "starts_with" ? base.s.startsWith(args[0].s) : base.s.endsWith(args[0].s));
    }
    if (name === "replace" && args.length === 2 && args[0].k === "str" && args[1].k === "str") {
      return ltvStr(args[0].s.length === 0 ? base.s : base.s.split(args[0].s).join(args[1].s));
    }
    if (name === "slice" && args.length === 2) {
      let from = Number(ltvNum(args[0]));
      let to = Number(ltvNum(args[1]));
      if (from < 0) from += chars.length;
      if (to < 0) to += chars.length;
      from = Math.max(0, Math.min(chars.length, from));
      to = Math.max(0, Math.min(chars.length, to));
      if (from > to) from = to;
      return ltvStr(chars.slice(from, to).join(""));
    }
    if (name === "parse_int" && args.length === 0) {
      const trimmed = ltvTrimAscii(base.s);
      if (!/^[+-]?[0-9]+$/.test(trimmed)) return ltvNone();
      const n = BigInt(trimmed);
      if (n < -9223372036854775808n || n > 9223372036854775807n) return ltvNone();
      return ltvSome({ k: "int", n });
    }
    if ((name === "to_ascii" || name === "to_utf8" || name === "to_utf16" || name === "to_utf32") && args.length === 0) {
      if (name === "to_ascii" && chars.some((ch) => (ch.codePointAt(0) as number) > 0x7f)) return ltvNone();
      return ltvSome(ltvStr(base.s));
    }
  }
  if (name === "abs" && args.length === 0 && base.k === "int") return { k: "int", n: base.n < 0n ? -base.n : base.n };
  if (name === "ok_or" && args.length === 1 && base.k === "variant" && base.name === "Option") {
    return base.tag === "Some" ? ltvOk(base.payload[0]) : ltvErr(args[0]);
  }
  if (name === "filter" && args.length === 1 && base.k === "variant" && base.name === "Option") {
    if (base.tag === "None") return ltvNone();
    return ltvTruth(ltvCall(args[0], [base.payload[0]])) ? base : ltvNone();
  }
  if (name === "or_else" && args.length === 1 && base.k === "variant") {
    if (base.name === "Option") return base.tag === "Some" ? base : ltvCall(args[0], []);
    if (base.name === "Result") return base.tag === "Ok" ? base : ltvCall(args[0], [base.payload[0]]);
  }
  if (name === "unwrap_or_else" && args.length === 1 && base.k === "variant" && base.name === "Result") {
    return base.tag === "Ok" ? base.payload[0] : ltvCall(args[0], [base.payload[0]]);
  }
  if ((name === "expect_some" || name === "expect_none" || name === "expect_ok" || name === "expect_err") && args.length === 0 && base.k === "variant") {
    const wantName = name === "expect_some" || name === "expect_none" ? "Option" : "Result";
    const wantTag = name === "expect_some" || name === "expect_ok" ? (wantName === "Option" ? "Some" : "Ok") : (wantName === "Option" ? "None" : "Err");
    if (base.name !== wantName || base.tag !== wantTag) throw new Error("expectation failed: expected " + wantName + "." + wantTag);
    return ltvUnit();
  }
  if (base.k === "set" && args.length === 1 && args[0].k === "set") {
    const right = args[0].items;
    if (name === "is_subset") return ltvBool(base.items.every((item) => right.some((o) => ltvEqRaw(item, o))));
    if (name === "is_superset") return ltvBool(right.every((item) => base.items.some((o) => ltvEqRaw(item, o))));
    if (name === "symmetric_difference") return ltvSetOf([
      ...base.items.filter((item) => !right.some((o) => ltvEqRaw(item, o))),
      ...right.filter((item) => !base.items.some((o) => ltvEqRaw(item, o))),
    ]);
  }
  if (base.k === "str" && base.s !== undefined) {
    if (name === "byte_len" && args.length === 0) return ltvIntS(String(new TextEncoder().encode(base.s).length));
    if (name === "utf16_len" && args.length === 0) return ltvIntS(String(base.s.length));
    if (name === "find" && args.length === 1 && args[0].k === "str") {
      if (args[0].s.length === 0) return ltvSome(ltvIntS("0"));
      const hay = [...base.s], target = [...args[0].s];
      for (let i = 0; i + target.length <= hay.length; i++) {
        let ok = true;
        for (let j = 0; j < target.length; j++) if (hay[i + j] !== target[j]) { ok = false; break; }
        if (ok) return ltvSome(ltvIntS(String(i)));
      }
      return ltvNone();
    }
    if (name === "lines" && args.length === 0) {
      if (base.s.length === 0) return ltvList([]);
      const parts = base.s.split("\n");
      if (base.s.endsWith("\n")) parts.pop();
      return ltvList(parts.map((line) => ltvStr(line.endsWith("\r") ? line.slice(0, -1) : line)));
    }
    if (name === "repeat" && args.length === 1) {
      const count = ltvNum(args[0]);
      if (count <= 0n || base.s.length === 0) return ltvStr("");
      return ltvStr(base.s.repeat(Number(count)));
    }
    if (name === "parse_bool" && args.length === 0) {
      const t = ltvTrimAscii(base.s);
      if (t === "true") return ltvSome(ltvBool(true));
      if (t === "false") return ltvSome(ltvBool(false));
      return ltvNone();
    }
  }
  throw new Error("unsupported method " + name);
};

class LtvRng {
  a: number;
  constructor(seed: number) { this.a = seed >>> 0; }
  next(): number {
    this.a = (this.a + 0x6d2b79f5) >>> 0;
    let t = this.a;
    t = Math.imul(t ^ (t >>> 15), t | 1) >>> 0;
    t = (t ^ (t + Math.imul(t ^ (t >>> 7), t | 61))) >>> 0;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296.0;
  }
}
const ltvPick = <T,>(rng: LtvRng, xs: readonly T[]): T => {
  const idx = Math.min(Math.floor(rng.next() * xs.length), xs.length - 1);
  return xs[idx];
};

type LtvDesc =
  | { kind: "num"; edges: bigint[]; special: boolean; unsigned: boolean; min: bigint; max: bigint }
  | { kind: "bool" }
  | { kind: "str" }
  | { kind: "unit" }
  | { kind: "option"; item: LtvDesc }
  | { kind: "result"; ok: LtvDesc; err: LtvDesc }
  | { kind: "list"; item: LtvDesc }
  | { kind: "map"; key: LtvDesc; value: LtvDesc }
  | { kind: "dict"; value: LtvDesc }
  | { kind: "set"; item: LtvDesc }
  | { kind: "struct"; name: string; fields: [string, LtvDesc][] }
  | { kind: "enum"; name: string; variants: [string, LtvDesc[]][] }
  | { kind: "stop" };

const ltvGen = (rng: LtvRng, d: LtvDesc): LVal => {
  if (d.kind === "stop") throw new Error("recursive descriptor cutoff sampled directly");
  if (d.kind === "num") {
    if (rng.next() < 0.55) return ltvIntS(ltvPick(rng, d.edges).toString());
    let v = BigInt(Math.floor(rng.next() * 21) - 10);
    if (d.unsigned) {
      if (v < 0n) v = -v;
    } else if (!d.special) {
      if (v < d.min) v = d.min;
      if (v > d.max) v = d.max;
    }
    return { k: "int", n: v };
  }
  if (d.kind === "bool") return ltvBool(rng.next() < 0.5);
  if (d.kind === "str") return ltvStr(ltvPick(rng, ["", "a", "ab", "abc", "hello"]));
  if (d.kind === "unit") return ltvUnit();
  if (d.kind === "option") {
    if (d.item.kind === "stop") return ltvNone();
    if (rng.next() < 0.25) return ltvNone();
    return ltvSome(ltvGen(rng, d.item));
  }
  if (d.kind === "result") {
    if (d.ok.kind === "stop") {
      if (d.err.kind === "stop") throw new Error("recursive descriptor cutoff sampled directly");
      return ltvErr(ltvGen(rng, d.err));
    }
    if (d.err.kind === "stop") return ltvOk(ltvGen(rng, d.ok));
    const isOk = rng.next() < 0.6;
    return isOk ? ltvOk(ltvGen(rng, d.ok)) : ltvErr(ltvGen(rng, d.err));
  }
  if (d.kind === "list") {
    if (d.item.kind === "stop") return ltvList([]);
    let n = 0;
    if (rng.next() >= 0.25) n = Math.floor(rng.next() * 3) + 1;
    const items: LVal[] = [];
    for (let i = 0; i < n; i++) items.push(ltvGen(rng, d.item));
    return ltvList(items);
  }
  if (d.kind === "map") {
    if (d.key.kind === "stop" || d.value.kind === "stop") return ltvMapOf([]);
    let n = 0;
    if (rng.next() >= 0.25) n = Math.floor(rng.next() * 3) + 1;
    const entries: [LVal, LVal][] = [];
    for (let i = 0; i < n; i++) {
      const key = ltvGen(rng, d.key);
      const value = ltvGen(rng, d.value);
      entries.push([key, value]);
    }
    return ltvMapOf(entries);
  }
  if (d.kind === "dict") {
    if (d.value.kind === "stop") return ltvDictOf([]);
    let n = 0;
    if (rng.next() >= 0.25) n = Math.floor(rng.next() * 3) + 1;
    const entries: [LVal, LVal][] = [];
    for (let i = 0; i < n; i++) {
      const key = ltvStr("k" + i);
      const value = ltvGen(rng, d.value);
      entries.push([key, value]);
    }
    return ltvDictOf(entries);
  }
  if (d.kind === "set") {
    if (d.item.kind === "stop") return ltvSetOf([]);
    let n = 0;
    if (rng.next() >= 0.25) n = Math.floor(rng.next() * 3) + 1;
    const items: LVal[] = [];
    for (let i = 0; i < n; i++) items.push(ltvGen(rng, d.item));
    return ltvSetOf(items);
  }
  if (d.kind === "struct") {
    const fields: [string, LVal][] = d.fields.map(([name, fd]) => [name, ltvGen(rng, fd)]);
    return ltvStruct(d.name, fields);
  }
  if (ltvEnumShort(d.name) === "NumError" && d.variants.length === 4) {
    const tag = rng.next() < 0.5 ? "Overflow" : "DivisionByZero";
    return ltvVariant(d.name, tag, []);
  }
  const [tag, pdescs] = ltvPick(rng, d.variants);
  return ltvVariant(d.name, tag, pdescs.map((pd) => ltvGen(rng, pd)));
};

const ltvShrinkDesc = (v: LVal, d: LtvDesc): LVal[] => {
  if (d.kind === "stop") return [];
  if (d.kind === "num") {
    const n = ltvNum(v);
    const out: LVal[] = [];
    const add = (x: bigint) => {
      if (x === n) return;
      if (d.unsigned && x < 0n) return;
      if (!d.special) {
        if (x < d.min || x > d.max) return;
      }
      if (out.some((o) => o.k === "int" && o.n === x)) return;
      out.push({ k: "int", n: x });
    };
    add(0n);
    if (d.unsigned) {
      if (n > 1n) {
        add(n / 2n);
        add(n - 1n);
      }
    } else {
      if (n !== 1n && n !== -1n) add(n / 2n);
      if (n > 1n || n < -1n) add(n > 0n ? n - 1n : n + 1n);
    }
    return out;
  }
  if (d.kind === "bool") return v.k === "bool" && v.b ? [ltvBool(false)] : [];
  if (d.kind === "str") {
    if (v.k !== "str" || v.s === "") return [];
    const chars = [...v.s];
    const out = [ltvStr("")];
    if (chars.length > 1) out.push(ltvStr(chars.slice(0, chars.length - 1).join("")));
    return out;
  }
  if (d.kind === "option") {
    if (v.k !== "variant" || v.tag !== "Some") return [];
    const out = [ltvNone()];
    for (const cand of ltvShrinkDesc(v.payload[0], d.item)) out.push(ltvSome(cand));
    return out;
  }
  if (d.kind === "result") {
    if (v.k !== "variant") return [];
    const isOk = v.tag === "Ok";
    const pd = isOk ? d.ok : d.err;
    const out: LVal[] = [];
    for (const cand of ltvShrinkDesc(v.payload[0], pd)) {
      out.push(ltvVariant("Result", v.tag, [cand]));
    }
    return out;
  }
  if (d.kind === "enum") {
    if (v.k !== "variant") return [];
    let pdescs: LtvDesc[] | null = null;
    for (const [tag, descs] of d.variants) if (tag === v.tag) pdescs = descs;
    if (pdescs === null) return [];
    const out: LVal[] = [];
    for (let i = 0; i < v.payload.length; i++) {
      for (const cand of ltvShrinkDesc(v.payload[i], pdescs[i])) {
        const next = v.payload.slice();
        next[i] = cand;
        out.push(ltvVariant(v.name, v.tag, next));
      }
    }
    return out;
  }
  if (d.kind === "list") {
    if (v.k !== "list" || v.items.length === 0) return [];
    const out: LVal[] = [];
    out.push(ltvList([]));
    out.push(ltvList(v.items.slice(0, v.items.length - 1)));
    for (let i = 0; i < v.items.length; i++) {
      for (const cand of ltvShrinkDesc(v.items[i], d.item)) {
        const next = v.items.slice();
        next[i] = cand;
        out.push(ltvList(next));
      }
    }
    return out;
  }
  if (d.kind === "map") {
    if (v.k !== "map" || v.entries.length === 0) return [];
    const out: LVal[] = [ltvMapOf([])];
    const entries = v.entries;
    for (let i = 0; i < entries.length; i++) {
      const removed = entries.map((e) => [e[0], e[1]] as [LVal, LVal]);
      removed.splice(i, 1);
      out.push(ltvMapOf(removed));
      for (const cand of ltvShrinkDesc(entries[i][0], d.key)) {
        const next: [LVal, LVal][] = [];
        for (let j = 0; j < entries.length; j++) {
          next.push(j === i ? [cand, entries[j][1]] : [entries[j][0], entries[j][1]]);
        }
        out.push(ltvMapOf(next));
      }
      for (const cand of ltvShrinkDesc(entries[i][1], d.value)) {
        const next = entries.map((e) => [e[0], e[1]] as [LVal, LVal]);
        next[i] = [next[i][0], cand];
        out.push(ltvMapOf(next));
      }
    }
    return out;
  }
  if (d.kind === "dict") {
    if (v.k !== "dict" || v.entries.length === 0) return [];
    const out: LVal[] = [{ k: "dict", entries: [] }];
    const entries = v.entries;
    for (let i = 0; i < entries.length; i++) {
      const removed = entries.map((e) => [e[0], e[1]] as [LVal, LVal]);
      removed.splice(i, 1);
      out.push({ k: "dict", entries: removed });
      for (const cand of ltvShrinkDesc(entries[i][0], { kind: "str" })) {
        const next = entries.map((e) => [e[0], e[1]] as [LVal, LVal]);
        next[i] = [cand, next[i][1]];
        out.push({ k: "dict", entries: next });
      }
      for (const cand of ltvShrinkDesc(entries[i][1], d.value)) {
        const next = entries.map((e) => [e[0], e[1]] as [LVal, LVal]);
        next[i] = [next[i][0], cand];
        out.push({ k: "dict", entries: next });
      }
    }
    return out;
  }
  if (d.kind === "set") {
    if (v.k !== "set" || v.items.length === 0) return [];
    const out: LVal[] = [ltvSetOf([])];
    const items = v.items;
    for (let i = 0; i < items.length; i++) {
      const removed = items.slice();
      removed.splice(i, 1);
      out.push(ltvSetOf(removed));
      for (const cand of ltvShrinkDesc(items[i], d.item)) {
        const next: LVal[] = [];
        for (let j = 0; j < items.length; j++) next.push(j === i ? cand : items[j]);
        out.push(ltvSetOf(next));
      }
    }
    return out;
  }
  if (d.kind === "struct") {
    if (v.k !== "struct") return [];
    const out: LVal[] = [];
    for (let i = 0; i < v.fields.length; i++) {
      for (const cand of ltvShrinkDesc(v.fields[i][1], d.fields[i][1])) {
        const next: [string, LVal][] = v.fields.map((x) => [x[0], x[1]]);
        next[i] = [v.fields[i][0], cand];
        out.push(ltvStruct(v.name, next));
      }
    }
    return out;
  }
  return [];
};
const ltvShrinkValue = (v: LVal, d: LtvDesc): LVal[] => ltvShrinkDesc(v, d);

const ltvJsonVal = (v: LVal, d: LtvDesc): string => {
  if (d.kind === "stop") throw new Error("recursive descriptor cutoff in JSON");
  if (d.kind === "num") return JSON.stringify(ltvNum(v).toString());
  if (d.kind === "bool") return ltvTruth(v) ? "true" : "false";
  if (d.kind === "str") return JSON.stringify(ltvStrVal(v));
  if (d.kind === "unit") return "null";
  if (d.kind === "list") {
    if (v.k !== "list") throw new Error("expected list LVal");
    return "[" + v.items.map((item) => ltvJsonVal(item, d.item)).join(",") + "]";
  }
  if (d.kind === "option") {
    if (v.k !== "variant") throw new Error("expected option LVal");
    if (v.tag === "None") return "null";
    return ltvJsonVal(v.payload[0], d.item);
  }
  if (d.kind === "result") {
    if (v.k !== "variant") throw new Error("expected result LVal");
    if (v.tag === "Ok") return ltvJsonVal(v.payload[0], d.ok);
    return "{\"Err\":" + ltvJsonVal(v.payload[0], d.err) + "}";
  }
  if (d.kind === "map" || d.kind === "dict") {
    if (v.k !== "map" && v.k !== "dict") throw new Error("expected map LVal");
    const keyDesc = d.kind === "map" ? d.key : { kind: "str" } as LtvDesc;
    return "[" + v.entries.map(([k, val]) => "[" + ltvJsonVal(k, keyDesc) + "," + ltvJsonVal(val, d.value) + "]").join(",") + "]";
  }
  if (d.kind === "set") {
    if (v.k !== "set") throw new Error("expected set LVal");
    return "[" + v.items.map((item) => ltvJsonVal(item, d.item)).join(",") + "]";
  }
  if (d.kind === "struct") {
    if (v.k !== "struct") throw new Error("expected struct LVal");
    const pairs: [string, string][] = [];
    for (let i = 0; i < Math.min(d.fields.length, v.fields.length); i++) {
      const fname = d.fields[i][0];
      const fval = v.fields[i][1];
      pairs.push([fname, ltvJsonVal(fval, d.fields[i][1])]);
    }
    pairs.sort((a, b) => ltvStrCmp(a[0], b[0]));
    return "{" + pairs.map(([name, val]) => JSON.stringify(name) + ":" + val).join(",") + "}";
  }
  if (v.k !== "variant") throw new Error("expected variant LVal");
  if (v.payload.length === 0) return JSON.stringify(ltvEnumShort(d.name) + "." + v.tag);
  let pdescs: LtvDesc[] | null = null;
  for (const [tag, descs] of d.variants) if (tag === v.tag) pdescs = descs;
  if (pdescs === null) throw new Error("unknown variant " + v.tag);
  return "{" + JSON.stringify(v.tag) + ":[" + v.payload.map((item, i) => ltvJsonVal(item, pdescs![i])).join(",") + "]}";
};
const ltvJsonObj = (pairs: [string, LVal, LtvDesc][]): string =>
  "{" + pairs.map(([k, v, d]) => JSON.stringify(k) + ":" + ltvJsonVal(v, d)).join(",") + "}";
const ltvJsonArr = (vals: LVal[], descs: LtvDesc[]): string =>
  "[" + vals.map((v, i) => ltvJsonVal(v, descs[i])).join(",") + "]";

const ltvEmitResult = (
  id: string, target: string, status: string, seed: number, attempts: number,
  accepted: number, minAccepted: number, shrunk: string | null, witness: string | null,
  reason: string | null
): void => {
  const parts = [
    '"obligation_id":' + JSON.stringify(id),
    '"target":' + JSON.stringify(target),
    '"status":' + JSON.stringify(status),
    '"seed":' + String(seed),
    '"attempts":' + String(attempts),
    '"accepted":' + String(accepted),
    '"min_accepted":' + String(minAccepted),
  ];
  if (shrunk !== null) parts.push('"shrunk_input":' + shrunk);
  if (witness !== null) parts.push('"witness_input":' + witness);
  if (reason !== null) parts.push('"reason":' + JSON.stringify(reason));
  console.log("LT_VERIFY_RESULT {" + parts.join(",") + "}");
};
let ltvFailedCount = 0;
"#;

fn strip_generic_suffix(ty: &str) -> &str {
    match ty.find('<') {
        Some(pos) => &ty[..pos],
        None => ty,
    }
}

fn desc_lit(n: &DescNode) -> String {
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
                .map(|e| format!("{}n", e))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{{ kind: \"num\", edges: [{}], special: {}, unsigned: {}, min: {}n, max: {}n }}",
                edges,
                if *special { "true" } else { "false" },
                if *unsigned { "true" } else { "false" },
                min,
                max
            )
        }
        Desc::Bool => "{ kind: \"bool\" }".to_string(),
        Desc::Str => "{ kind: \"str\" }".to_string(),
        Desc::Unit => "{ kind: \"unit\" }".to_string(),
        Desc::Option(inner) => format!("{{ kind: \"option\", item: {} }}", desc_lit(inner)),
        Desc::Result(ok, err) => format!(
            "{{ kind: \"result\", ok: {}, err: {} }}",
            desc_lit(ok),
            desc_lit(err)
        ),
        Desc::List(inner) => format!("{{ kind: \"list\", item: {} }}", desc_lit(inner)),
        Desc::Map(key, value) => format!(
            "{{ kind: \"map\", key: {}, value: {} }}",
            desc_lit(key),
            desc_lit(value)
        ),
        Desc::Dict(value) => format!("{{ kind: \"dict\", value: {} }}", desc_lit(value)),
        Desc::Set(inner) => format!("{{ kind: \"set\", item: {} }}", desc_lit(inner)),
        Desc::Struct { name, fields, .. } => {
            let fields = fields
                .iter()
                .map(|(fname, fdesc)| format!("[{} , {}]", double_quote(fname), desc_lit(fdesc)))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{{ kind: \"struct\", name: {}, fields: [{}] }}",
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
                    let payload = payload.iter().map(desc_lit).collect::<Vec<_>>().join(", ");
                    format!("[{} , [{}]]", double_quote(vname), payload)
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{{ kind: \"enum\", name: {}, variants: [{}] }}",
                double_quote(qualified_name),
                variants
            )
        }

        Desc::Stop => "{ kind: \"stop\" }".to_string(),
    }
}

fn node_is_32bit(node: &DescNode) -> bool {
    matches!(node.ty, lt_hir::Ty::Fixed(ft) if ft.bits() <= 32)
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

fn ts_to_body(nodes: &[DescNode], id: usize, _alias: &str, prefix: &str) -> String {
    let node = &nodes[id];
    let v = "v";
    match &node.desc {
        Desc::Num { .. } => {
            if node_is_32bit(node) {
                format!("return Number(ltvNum({v}));")
            } else {
                format!("return ltvNum({v});")
            }
        }
        Desc::Bool => format!("return ltvTruth({v});"),
        Desc::Str => format!("return ltvStrVal({v});"),
        Desc::Unit => "return undefined;".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "if ({v}.k !== \"list\") throw new Error(\"expected list\");\n  return {v}.items.map((item) => {prefix}{cid}(item));"
            )
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            if target_native_key("ts", &key.ty) {
                format!(
                    "if ({v}.k !== \"map\") throw new Error(\"expected map\");\n  const out = new Map<any, any>();\n  for (const [k, val] of {v}.entries) out.set({prefix}{kid}(k), {prefix}{vid}(val));\n  return out;"
                )
            } else {
                format!(
                    "if ({v}.k !== \"map\") throw new Error(\"expected map\");\n  return new ltvrt.LMap({v}.entries.map(([k, val]) => [{prefix}{kid}(k), {prefix}{vid}(val)]));"
                )
            }
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!(
                "if ({v}.k !== \"dict\") throw new Error(\"expected dict\");\n  return ltvrt.dictOf({v}.entries.map(([k, val]) => [ltvStrVal(k), {prefix}{vid}(val)]));"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            if target_native_key("ts", &inner.ty) {
                format!(
                    "if ({v}.k !== \"set\") throw new Error(\"expected set\");\n  return ltvrt.setOf({v}.items.map((item) => {prefix}{iid}(item)));"
                )
            } else {
                format!(
                    "if ({v}.k !== \"set\") throw new Error(\"expected set\");\n  return new ltvrt.LSet({v}.items.map((item) => {prefix}{iid}(item)));"
                )
            }
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "if ({v}.k !== \"variant\") throw new Error(\"expected option\");\n  if ({v}.tag === \"Some\") return ltvrt.Some({prefix}{cid}({v}.payload[0]));\n  return ltvrt.None();"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!(
                "if ({v}.k !== \"variant\") throw new Error(\"expected result\");\n  if ({v}.tag === \"Ok\") return ltvrt.Ok({prefix}{oid}({v}.payload[0]));\n  return ltvrt.Err({prefix}{eid}({v}.payload[0]));"
            )
        }
        Desc::Struct { fields, .. } => {
            let target = strip_generic_suffix(&node.target_ty);
            let parts: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, (fname, fdesc))| {
                    let cid = child_id(nodes, fdesc);
                    format!(
                        "{}: {prefix}{cid}({v}.fields[{i}][1])",
                        lt_emit_ts::ts::camel(fname)
                    )
                })
                .collect();
            format!(
                "if ({v}.k !== \"struct\") throw new Error(\"expected struct\");\n  return new {target}({{ {} }});",
                parts.join(", ")
            )
        }
        Desc::Enum { name, variants, .. } => {
            let builtin_enum = name == "NumError" || name == "Rounding";
            let target = if builtin_enum {
                format!("ltvrt.{}", name)
            } else {
                strip_generic_suffix(&node.target_ty).to_string()
            };
            let mut arms = String::new();
            for (vname, payload) in variants {
                if payload.is_empty() {
                    arms.push_str(&format!(
                        "  if ({v}.tag === {}) return {target}.{vname};\n",
                        double_quote(vname)
                    ));
                } else {
                    let args: Vec<String> = payload
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let cid = child_id(nodes, p);
                            format!("{prefix}{cid}({v}.payload[{i}])")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "  if ({v}.tag === {}) return {target}.{vname}({});\n",
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!(
                "if ({v}.k !== \"variant\") throw new Error(\"expected variant\");\n{arms}  throw new Error(\"unknown variant \" + {v}.tag);"
            )
        }
        Desc::Stop => "throw new Error(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn ts_from_body(nodes: &[DescNode], id: usize, prefix: &str) -> String {
    let node = &nodes[id];
    let x = "x";
    match &node.desc {
        Desc::Num { .. } => {
            if node_is_32bit(node) {
                format!("return ltvIntS(String(Math.trunc({x})));")
            } else {
                format!("return ltvIntS(({x}).toString());")
            }
        }
        Desc::Bool => format!("return ltvBool({x});"),
        Desc::Str => format!("return ltvStr({x});"),
        Desc::Unit => "return ltvUnit();".to_string(),
        Desc::List(inner) => {
            let cid = child_id(nodes, inner);
            format!("return ltvList({x}.map((item) => {prefix}{cid}(item)));")
        }
        Desc::Map(key, value) => {
            let kid = child_id(nodes, key);
            let vid = child_id(nodes, value);
            if target_native_key("ts", &key.ty) {
                format!(
                    "const entries: [LVal, LVal][] = [...{x}.entries()].map(([k, val]) => [{prefix}{kid}(k), {prefix}{vid}(val)]);\n  return ltvMapOf(entries);"
                )
            } else {
                format!(
                    "const entries: [LVal, LVal][] = {x}.entries.map(([k, val]: [any, any]) => [{prefix}{kid}(k), {prefix}{vid}(val)]);\n  return ltvMapOf(entries);"
                )
            }
        }
        Desc::Dict(value) => {
            let vid = child_id(nodes, value);
            format!(
                "const entries: [LVal, LVal][] = [...{x}.entries()].map(([k, val]: [string, any]) => [ltvStr(k), {prefix}{vid}(val)]);\n  return ltvDictOf(entries);"
            )
        }
        Desc::Set(inner) => {
            let iid = child_id(nodes, inner);
            if target_native_key("ts", &inner.ty) {
                format!("return ltvSetOf([...{x}.values()].map((item) => {prefix}{iid}(item)));")
            } else {
                format!("return ltvSetOf({x}.items.map((item: any) => {prefix}{iid}(item)));")
            }
        }
        Desc::Option(inner) => {
            let cid = child_id(nodes, inner);
            format!(
                "if ({x}.tag === \"some\") return ltvSome({prefix}{cid}({x}.values[0]));\n  return ltvNone();"
            )
        }
        Desc::Result(ok, err) => {
            let oid = child_id(nodes, ok);
            let eid = child_id(nodes, err);
            format!(
                "if ({x}.tag === \"ok\") return ltvOk({prefix}{oid}({x}.values[0]));\n  return ltvErr({prefix}{eid}({x}.values[0]));"
            )
        }
        Desc::Struct { name, fields, .. } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(fname, fdesc)| {
                    let cid = child_id(nodes, fdesc);
                    format!(
                        "[{}, {prefix}{cid}({x}.{})]",
                        double_quote(fname),
                        lt_emit_ts::ts::camel(fname)
                    )
                })
                .collect();
            format!(
                "return ltvStruct({}, [{}]);",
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
                        "  if ({x}.tag === {}) return ltvVariant({}, {}, []);\n",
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
                            format!("{prefix}{cid}({x}.values[{i}])")
                        })
                        .collect();
                    arms.push_str(&format!(
                        "  if ({x}.tag === {}) return ltvVariant({}, {}, [{}]);\n",
                        double_quote(vname),
                        double_quote(qualified_name),
                        double_quote(vname),
                        args.join(", ")
                    ));
                }
            }
            format!("{arms}  throw new Error(\"unknown variant \" + {x}.tag);")
        }
        Desc::Stop => "throw new Error(\"recursive descriptor cutoff\")".to_string(),
    }
}

fn render_proc(
    syntax: &TsSyntax,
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
        let ty = &nodes[nid].ty;
        let to_type = match ty {
            lt_hir::Ty::Fixed(ft) if ft.bits() <= 32 => "number".to_string(),
            lt_hir::Ty::Fixed(_) | lt_hir::Ty::Int => "bigint".to_string(),
            lt_hir::Ty::Bool => "boolean".to_string(),
            lt_hir::Ty::Str | lt_hir::Ty::Text(_) => "string".to_string(),
            lt_hir::Ty::Unit => "void".to_string(),
            lt_hir::Ty::List(_)
            | lt_hir::Ty::Option(_)
            | lt_hir::Ty::Result(_, _)
            | lt_hir::Ty::Named(..) => "any".to_string(),
            _ => "any".to_string(),
        };
        out.push_str(&format!(
            "function ltvTo_{idx}_{nid}(v: LVal): {to_type} {{\n  {}\n}}\n",
            ts_to_body(&nodes, nid, alias, &format!("ltvTo_{idx}_"))
        ));
        out.push_str(&format!(
            "function ltvFrom_{idx}_{nid}(x: any): LVal {{\n  {}\n}}\n",
            ts_from_body(&nodes, nid, &format!("ltvFrom_{idx}_"))
        ));
    }

    out.push_str(&format!(
        "function ltvRun_{}(args: LVal[]): {{ fail: number; req: boolean; reqMask: number }} {{\n",
        idx
    ));
    for (i, _) in proc.params.iter().enumerate() {
        out.push_str(&format!("  const a{} = args[{}];\n", i, i));
    }
    for (i, p) in proc.params.iter().enumerate() {
        if let Some(pred) = &p.refine_pred {
            let mut pb = BTreeMap::new();
            pb.insert("self".to_string(), format!("a{}", i));
            let code = render_expr(syntax, pred, &pb, pkg)?;
            out.push_str(&format!(
                "  if (!{}) return {{ fail: 0, req: false, reqMask: 0 }};\n",
                syntax.clause_eval(&code)
            ));
        }
    }
    out.push_str("  let reqMask = 0;\n");
    for (k, c) in proc.requires.iter().enumerate() {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "  if ({}) reqMask |= {};\n",
            syntax.clause_eval(&code),
            1usize << k
        ));
    }
    for c in &proc.guard_clauses {
        let code = render_expr(syntax, &c.expr, &bindings, pkg)?;
        out.push_str(&format!(
            "  if (!{}) return {{ fail: 0, req: false, reqMask }};\n",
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
        out.push_str(&format!("  {};\n  const outv: LVal = ltvUnit();\n", call));
    } else {
        let rid = child_id(&nodes, &proc.ret_node);
        out.push_str(&format!("  const res = {};\n", call));
        out.push_str(&format!("  const outv: LVal = ltvFrom_{idx}_{rid}(res);\n"));
    }
    if proc.ensures.is_empty() {
        out.push_str("  return { fail: 0, req: true, reqMask };\n}\n");
    } else {
        let checks: Vec<String> = proc
            .ensures
            .iter()
            .map(|c| render_expr(syntax, &c.expr, &ensure_bindings, pkg))
            .collect::<Result<_, _>>()?;
        out.push_str("  let fail = 0;\n");
        for (k, c) in checks.iter().enumerate() {
            out.push_str(&format!(
                "  if (!{}) fail |= {};\n",
                syntax.clause_eval(c),
                1usize << k
            ));
        }
        out.push_str("  return { fail, req: true, reqMask };\n}\n");
    }

    let descs_lit = proc
        .params
        .iter()
        .map(|p| desc_lit(&p.node))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!(
        "function ltvShrink_{}(args: LVal[], targetMask: number): LVal[] {{\n",
        idx
    ));
    out.push_str("  let best = args.slice();\n");
    out.push_str("  for (let iter = 0; iter < 50; iter++) {\n");
    out.push_str("    let improved = false;\n");
    out.push_str("    for (let i = 0; i < args.length; i++) {\n");
    out.push_str(&format!(
        "      const descs: LtvDesc[] = [{}];\n",
        descs_lit
    ));
    out.push_str("      const cands = ltvShrinkValue(best[i], descs[i]);\n");
    out.push_str("      for (const cand of cands) {\n");
    out.push_str("        const trial = best.slice();\n");
    out.push_str("        trial[i] = cand;\n");
    let call_args: Vec<String> = (0..proc.params.len())
        .map(|i| format!("trial[{}]", i))
        .collect();
    out.push_str(&format!(
        "        const r = ltvRun_{}([{}]);\n",
        idx,
        call_args.join(", ")
    ));
    out.push_str("        if (r.req && (r.fail & targetMask) !== 0) { best = trial; improved = true; break; }\n");
    out.push_str("      }\n");
    out.push_str("      if (improved) break;\n");
    out.push_str("    }\n");
    out.push_str("    if (!improved) break;\n");
    out.push_str("  }\n");
    out.push_str("  return best;\n}\n");

    out.push_str(&format!("function ltvObligation_{}(): void {{\n", idx));
    out.push_str(&format!("  const rng = new LtvRng({});\n", proc.seed));
    out.push_str(&format!("  const descs: LtvDesc[] = [{}];\n", descs_lit));
    out.push_str("  let accepted = 0;\n  let attemptsDone = 0;\n");
    out.push_str("  let first: LVal[] | null = null;\n");
    for k in 0..proc.requires.len() {
        out.push_str(&format!("  let reqSatisfied_{k} = 0;\n"));
    }
    for k in 0..proc.ensures.len() {
        out.push_str(&format!(
            "  let failed_{k} = false;\n  let shrunk_{k}: LVal[] | null = null;\n"
        ));
    }
    out.push_str(&format!(
        "  for (let attempt = 0; attempt < {}; attempt++) {{\n",
        spec.attempts
    ));
    out.push_str("    attemptsDone += 1;\n");
    out.push_str("    const args: LVal[] = descs.map((d) => ltvGen(rng, d));\n");
    let arr_args: Vec<String> = (0..proc.params.len())
        .map(|i| format!("args[{}]", i))
        .collect();
    out.push_str(&format!(
        "    const r = ltvRun_{}([{}]);\n",
        idx,
        arr_args.join(", ")
    ));
    for k in 0..proc.requires.len() {
        out.push_str(&format!(
            "    if ((r.reqMask & {}) !== 0) reqSatisfied_{k} += 1;\n",
            1usize << k
        ));
    }
    out.push_str("    if (!r.req) continue;\n");
    out.push_str("    accepted += 1;\n");
    out.push_str("    if (first === null) first = args.slice();\n");
    for k in 0..proc.ensures.len() {
        let mask = 1usize << k;
        out.push_str(&format!(
            "    if (!failed_{k} && (r.fail & {mask}) !== 0) {{ failed_{k} = true; shrunk_{k} = ltvShrink_{idx}(args, {mask}); }}\n"
        ));
    }
    if !proc.ensures.is_empty() {
        let all: Vec<String> = (0..proc.ensures.len())
            .map(|k| format!("failed_{k}"))
            .collect();
        out.push_str(&format!("    if ({}) break;\n", all.join(" && ")));
    }
    out.push_str("  }\n");
    let first_pairs: Vec<String> = proc
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            format!(
                "[{} , first[{}], {}]",
                double_quote(&p.name),
                i,
                desc_lit(&p.node)
            )
        })
        .collect();
    if proc.api {
        out.push_str(&format!(
            "  const witnessJson = first !== null ? ltvJsonObj([{}]) : null;\n",
            first_pairs.join(", ")
        ));
    } else {
        out.push_str("  const witnessJson: string | null = null;\n");
    }
    for (k, c) in proc.requires.iter().enumerate() {
        out.push_str(&format!(
            "  let reqStatus_{k} = \"tested\";\n  let reqReason_{k}: string | null = null;\n"
        ));
        out.push_str(&format!(
            "  if (reqSatisfied_{k} === 0) {{ reqStatus_{k} = \"failed\"; reqReason_{k} = \"no_accepted_samples\"; }} else if (reqSatisfied_{k} < {}) {{ reqStatus_{k} = \"unknown\"; reqReason_{k} = \"under-sampled\"; }}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "  if (reqStatus_{k} === \"tested\") reqStatus_{k} = \"assumed\";\n"
            ));
        }
        out.push_str(&format!(
            "  ltvEmitResult({}, \"ts\", reqStatus_{k}, {}, attemptsDone, accepted, {}, null, witnessJson, reqReason_{k});\n  if (reqStatus_{k} === \"failed\") ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    for (k, c) in proc.ensures.iter().enumerate() {
        let status_var = format!("status_{k}");
        let reason_var = format!("reason_{k}");
        out.push_str(&format!(
            "  let {status_var} = \"tested\";\n  let {reason_var}: string | null = null;\n"
        ));
        out.push_str(&format!(
            "  if (failed_{k} && shrunk_{k} !== null) {{ {status_var} = \"failed\"; }} else if (accepted === 0) {{ {status_var} = \"failed\"; {reason_var} = \"no_accepted_samples\"; }} else if (accepted < {}) {{ {status_var} = \"unknown\"; {reason_var} = \"under-sampled\"; }}\n",
            spec.min_accepted
        ));
        if proc.assumption_count > 0 {
            out.push_str(&format!(
                "  if ({status_var} === \"tested\") {status_var} = \"assumed\";\n"
            ));
        }
        let shrunk_pairs: Vec<String> = proc
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    "[{} , shrunk_{}[{}], {}]",
                    double_quote(&p.name),
                    k,
                    i,
                    desc_lit(&p.node)
                )
            })
            .collect();
        out.push_str(&format!(
            "  const shrunkJson_{k} = shrunk_{k} !== null ? ltvJsonObj([{}]) : null;\n",
            shrunk_pairs.join(", ")
        ));
        out.push_str(&format!(
            "  ltvEmitResult({}, \"ts\", {status_var}, {}, attemptsDone, accepted, {}, shrunkJson_{k}, witnessJson, {reason_var});\n  if ({status_var} === \"failed\") ltvFailedCount += 1;\n",
            double_quote(&c.id),
            proc.seed,
            spec.min_accepted
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

pub fn render(spec: &HarnessSpec, pkg: &Package) -> Result<String, String> {
    let syntax = TsSyntax;
    let header = format!(
        "// Generated by lt-verify (Tier 1 native property tests).\n// target: ts\n// deterministic-seed: SHA-256(file|procedure|idx) low 32 bits LE -> mulberry32\n// seeds: {} attempts\n// source: {}\n",
        spec.attempts, spec.file
    );
    let mut imports = String::new();
    for (id, path) in &spec.module_imports {
        imports.push_str(&format!(
            "import * as m{} from {};\n",
            id,
            double_quote(path)
        ));
    }
    let mut body = String::new();
    body.push_str(&header);
    body.push_str("import { test } from \"node:test\";\n");
    body.push_str("import assert from \"node:assert/strict\";\n");
    body.push_str("import * as ltvrt from \"./_lingua_rt/index.ts\";\n");
    body.push_str(&imports);
    body.push_str(LIB);
    body.push_str(&format!(
        "const ltvEnumOrders: [string, string[]][] = [{}];\n",
        enum_order_table(spec, pkg)
            .iter()
            .map(|(name, tags)| format!(
                "[{}, [{}]]",
                double_quote(name),
                tags.iter()
                    .map(|t| double_quote(t))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    body.push_str("function ltvEnumOrder(name: string, tag: string): number {\n  for (const [n, tags] of ltvEnumOrders) {\n    if (n === name) { const idx = tags.indexOf(tag); if (idx >= 0) return idx; }\n  }\n  return -1;\n}\n");
    for (idx, proc) in spec.procs.iter().enumerate() {
        let alias = format!("m{}", proc.module_id);
        body.push_str(&render_proc(&syntax, spec, proc, pkg, idx, &alias)?);
    }
    body.push_str("function ltvDumpCandidates(n: number): boolean {\n");
    if let Some(first) = spec.procs.first() {
        body.push_str(&format!("  const rng = new LtvRng({});\n", first.seed));
        let descs = first
            .params
            .iter()
            .map(|p| desc_lit(&p.node))
            .collect::<Vec<_>>()
            .join(", ");
        body.push_str(&format!(
            "  const descs: LtvDesc[] = [{}];\n  for (let k = 0; k < n; k++) {{\n",
            descs
        ));
        body.push_str("    const args = descs.map((d) => ltvGen(rng, d));\n");
        body.push_str("    console.log(\"LT_VERIFY_CANDIDATE \" + ltvJsonArr(args, descs));\n");
        body.push_str("  }\n  return true;\n");
    } else {
        body.push_str("  return false;\n");
    }
    body.push_str("}\nfunction ltvRunAll(): number {\n");
    body.push_str("  const dump = process.env.LT_VERIFY_DUMP_CANDIDATES;\n");
    body.push_str("  if (dump !== undefined && dump !== \"\") {\n");
    body.push_str("    if (ltvDumpCandidates(parseInt(dump, 10))) return 0;\n  }\n");
    for idx in 0..spec.procs.len() {
        body.push_str(&format!("  ltvObligation_{}();\n", idx));
    }
    body.push_str("  return ltvFailedCount;\n}\n");
    body.push_str(&format!(
        "test({}, () => {{\n  const failed = ltvRunAll();\n  assert.equal(failed, 0, \"failed obligations for target ts\");\n}});\n",
        double_quote(&format!("contracts: {}", spec.file))
    ));
    Ok(body)
}
