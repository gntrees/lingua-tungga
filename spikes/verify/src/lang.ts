// Verification spike: lexer, AST, and parser for the LT verification core.
// This is a standalone prototype under spikes/verify; it does not modify the
// lt compiler. It accepts LT-shaped syntax plus the ghost verification forms
// (requires/ensures/decreases/assume, invariant, spec, refine, verify.model).

export type TypeExpr = {
  name: string;
  args: TypeExpr[];
};

export type Expr =
  | { k: "num"; v: number }
  | { k: "bool"; v: boolean }
  | { k: "str"; v: string }
  | { k: "path"; parts: string[] }
  | { k: "un"; op: string; e: Expr }
  | { k: "bin"; op: string; l: Expr; r: Expr }
  | { k: "call"; callee: Expr; args: CallArg[] }
  | { k: "list"; items: Expr[] }
  | { k: "record"; fields: [string, Expr][] }
  | { k: "lambda"; params: string[]; body: Stmt[] | Expr }
  | { k: "if"; cond: Expr; then: Stmt[]; els: Stmt[] | null };

export type CallArg = { name: string | null; e: Expr };

export type Stmt =
  | { k: "let"; name: string; ty: TypeExpr | null; mutable: boolean; e: Expr }
  | { k: "assign"; name: string; e: Expr }
  | { k: "return"; e: Expr | null }
  | { k: "if"; cond: Expr; then: Stmt[]; els: Stmt[] | null }
  | {
      k: "while";
      cond: Expr;
      invariant: Expr | null;
      decreases: Expr | null;
      body: Stmt[];
      line: number;
    }
  | { k: "expr"; e: Expr }
  | { k: "assume"; e: Expr };

export type Clause = { kind: "requires" | "ensures" | "assume"; e: Expr };
export type Decreases = { e: Expr };

export type FnDecl = {
  name: string;
  api: boolean;
  exported: boolean;
  ghost: boolean;
  params: { name: string; ty: TypeExpr }[];
  ret: TypeExpr | null;
  clauses: Clause[];
  decreases: Decreases | null;
  body: Stmt[];
  line: number;
};

export type StructDecl = {
  name: string;
  api: boolean;
  fields: { name: string; ty: TypeExpr }[];
  invariant: Expr | null;
  line: number;
};

export type EnumDecl = {
  name: string;
  api: boolean;
  variants: { name: string; payload: TypeExpr[] }[];
  invariant: Expr | null;
  line: number;
};

export type RefineDecl = {
  name: string;
  base: TypeExpr;
  predicate: Expr;
  line: number;
};

export type ModelDecl = {
  name: string;
  state: TypeExpr;
  action: TypeExpr;
  init: Expr;
  actions: Expr;
  step: Expr;
  check: Expr;
  maxStates: number | null;
  maxDepth: number | null;
  line: number;
};

export type Package = {
  name: string;
  functions: FnDecl[];
  structs: StructDecl[];
  enums: EnumDecl[];
  refines: RefineDecl[];
  models: ModelDecl[];
};

type Token = { t: "id" | "num" | "str" | "p" | "nl" | "eof"; v: string; line: number };

const PUNCT2 = ["::", ":=", "->", "=>", "==", "!=", "<=", ">=", "&&", "||"];

function lex(src: string): Token[] {
  const out: Token[] = [];
  let i = 0;
  let line = 1;
  while (i < src.length) {
    const c = src[i];
    if (c === " " || c === "\t" || c === "\r") {
      i++;
      continue;
    }
    if (c === "\n") {
      out.push({ t: "nl", v: "\n", line });
      line++;
      i++;
      continue;
    }
    if (c === "/" && src[i + 1] === "/") {
      while (i < src.length && src[i] !== "\n") i++;
      continue;
    }
    if (c === '"') {
      let j = i + 1;
      let s = "";
      while (j < src.length && src[j] !== '"') {
        if (src[j] === "\\" && j + 1 < src.length) {
          j++;
          s += src[j];
        } else {
          s += src[j];
        }
        j++;
      }
      if (j >= src.length) throw new Error(`line ${line}: unterminated string`);
      out.push({ t: "str", v: s, line });
      i = j + 1;
      continue;
    }
    if (/[0-9]/.test(c)) {
      let j = i;
      while (j < src.length && /[0-9]/.test(src[j])) j++;
      out.push({ t: "num", v: src.slice(i, j), line });
      i = j;
      continue;
    }
    if (/[A-Za-z_]/.test(c)) {
      let j = i;
      while (j < src.length && /[A-Za-z0-9_]/.test(src[j])) j++;
      out.push({ t: "id", v: src.slice(i, j), line });
      i = j;
      continue;
    }
    const two = src.slice(i, i + 2);
    if (PUNCT2.includes(two)) {
      out.push({ t: "p", v: two, line });
      i += 2;
      continue;
    }
    if ("(){}[],.:=+-*/%<>!".includes(c)) {
      out.push({ t: "p", v: c, line });
      i++;
      continue;
    }
    throw new Error(`line ${line}: unexpected character ${JSON.stringify(c)}`);
  }
  out.push({ t: "eof", v: "", line });
  return out;
}

class Parser {
  ts: Token[];
  i = 0;

  constructor(src: string) {
    this.ts = lex(src);
  }

  peek(off = 0): Token {
    return this.ts[Math.min(this.i + off, this.ts.length - 1)];
  }

  next(): Token {
    return this.ts[this.i++];
  }

  isP(v: string, off = 0): boolean {
    const t = this.peek(off);
    return t.t === "p" && t.v === v;
  }

  isId(v?: string, off = 0): boolean {
    const t = this.peek(off);
    return t.t === "id" && (v === undefined || t.v === v);
  }

  eatP(v: string): void {
    if (!this.isP(v)) this.err(`expected '${v}'`);
    this.i++;
  }

  eatId(v: string): void {
    if (!this.isId(v)) this.err(`expected '${v}'`);
    this.i++;
  }

  err(msg: string): never {
    const t = this.peek();
    throw new Error(`line ${t.line}: ${msg}, got '${t.v || t.t}'`);
  }

  skipNl(): void {
    while (this.peek().t === "nl") this.i++;
  }

  parseProgram(): Package {
    this.skipNl();
    const nameTok = this.next();
    if (nameTok.t !== "id") this.err("expected package name");
    this.eatP("::");
    this.eatId("package");
    this.eatP("{");
    const pkg: Package = {
      name: nameTok.v,
      functions: [],
      structs: [],
      enums: [],
      refines: [],
      models: [],
    };
    for (;;) {
      this.skipNl();
      if (this.isP("}")) {
        this.i++;
        break;
      }
      if (this.peek().t === "eof") this.err("unterminated package");
      this.parseItem(pkg);
    }
    this.skipNl();
    if (this.peek().t !== "eof") this.err("trailing tokens after package");
    return pkg;
  }

  parseItem(pkg: Package): void {
    let api = false;
    let exported = false;
    for (;;) {
      if (this.isId("export")) {
        exported = true;
        this.i++;
      } else if (this.isId("api")) {
        api = true;
        this.i++;
      } else {
        break;
      }
    }
    const nameTok = this.next();
    if (nameTok.t !== "id") this.err("expected declaration name");
    const name = nameTok.v;
    this.eatP("::");
    if (this.isId("struct")) {
      this.i++;
      pkg.structs.push(this.parseStruct(name, api, nameTok.line));
      return;
    }
    if (this.isId("enum")) {
      this.i++;
      pkg.enums.push(this.parseEnum(name, api, nameTok.line));
      return;
    }
    if (this.isId("refine")) {
      this.i++;
      const base = this.parseType();
      this.eatId("where");
      const predicate = this.parseExpr();
      pkg.refines.push({ name, base, predicate, line: nameTok.line });
      return;
    }
    if (this.isId("verify") && this.isP(".", 1) && this.isId("model", 2)) {
      this.i += 3;
      pkg.models.push(this.parseModel(name, nameTok.line));
      return;
    }
    let ghost = false;
    if (this.isId("spec")) {
      this.i++;
      ghost = true;
    }
    if (!this.isP("(")) this.err("expected procedure or declaration form");
    pkg.functions.push(this.parseFn(name, api, exported, ghost, nameTok.line));
  }

  parseFn(
    name: string,
    api: boolean,
    exported: boolean,
    ghost: boolean,
    line: number,
  ): FnDecl {
    this.eatP("(");
    const params: { name: string; ty: TypeExpr }[] = [];
    this.skipNl();
    while (!this.isP(")")) {
      const n = this.next();
      if (n.t !== "id") this.err("expected parameter name");
      this.eatP(":");
      const ty = this.parseType();
      params.push({ name: n.v, ty });
      this.skipNl();
      if (this.isP(",")) {
        this.i++;
        this.skipNl();
      } else {
        break;
      }
    }
    this.eatP(")");
    let ret: TypeExpr | null = null;
    if (this.isP("->")) {
      this.i++;
      ret = this.parseType();
    }
    const clauses: Clause[] = [];
    let decreases: Decreases | null = null;
    for (;;) {
      this.skipNl();
      if (
        this.isId("requires") ||
        this.isId("ensures") ||
        this.isId("assume") ||
        this.isId("decreases")
      ) {
        const kw = this.next().v;
        const e = this.parseExpr();
        if (kw === "decreases") decreases = { e };
        else clauses.push({ kind: kw as "requires" | "ensures" | "assume", e });
      } else {
        break;
      }
    }
    this.skipNl();
    const body = this.parseBlock();
    return {
      name,
      api,
      exported,
      ghost,
      params,
      ret,
      clauses,
      decreases,
      body,
      line,
    };
  }

  parseStruct(name: string, api: boolean, line: number): StructDecl {
    this.eatP("{");
    const fields: { name: string; ty: TypeExpr }[] = [];
    for (;;) {
      this.skipNl();
      if (this.isP("}")) {
        this.i++;
        break;
      }
      const n = this.next();
      if (n.t !== "id") this.err("expected field name");
      this.eatP(":");
      const ty = this.parseType();
      fields.push({ name: n.v, ty });
    }
    let invariant: Expr | null = null;
    const save = this.i;
    this.skipNl();
    if (this.isId("invariant")) {
      this.i++;
      invariant = this.parseExpr();
    } else {
      this.i = save;
    }
    return { name, api, fields, invariant, line };
  }

  parseEnum(name: string, api: boolean, line: number): EnumDecl {
    this.eatP("{");
    const variants: { name: string; payload: TypeExpr[] }[] = [];
    for (;;) {
      this.skipNl();
      if (this.isP("}")) {
        this.i++;
        break;
      }
      const n = this.next();
      if (n.t !== "id") this.err("expected variant name");
      const payload: TypeExpr[] = [];
      if (this.isP("(")) {
        this.i++;
        this.skipNl();
        while (!this.isP(")")) {
          payload.push(this.parseType());
          this.skipNl();
          if (this.isP(",")) {
            this.i++;
            this.skipNl();
          } else {
            break;
          }
        }
        this.eatP(")");
      }
      variants.push({ name: n.v, payload });
      this.skipNl();
      if (this.isP(",")) this.i++;
    }
    let invariant: Expr | null = null;
    const save = this.i;
    this.skipNl();
    if (this.isId("invariant")) {
      this.i++;
      invariant = this.parseExpr();
    } else {
      this.i = save;
    }
    return { name, api, variants, invariant, line };
  }

  parseModel(name: string, line: number): ModelDecl {
    this.eatP("{");
    let state: TypeExpr | null = null;
    let action: TypeExpr | null = null;
    let init: Expr | null = null;
    let actions: Expr | null = null;
    let step: Expr | null = null;
    let check: Expr | null = null;
    let maxStates: number | null = null;
    let maxDepth: number | null = null;
    for (;;) {
      this.skipNl();
      if (this.isP("}")) {
        this.i++;
        break;
      }
      const key = this.next();
      if (key.t !== "id") this.err("expected model field");
      this.eatP(":");
      if (key.v === "state") state = this.parseType();
      else if (key.v === "action") action = this.parseType();
      else if (key.v === "init") init = this.parseExpr();
      else if (key.v === "actions") actions = this.parseExpr();
      else if (key.v === "step") step = this.parseExpr();
      else if (key.v === "check") check = this.parseExpr();
      else if (key.v === "limits") {
        const rec = this.parseExpr();
        if (rec.k !== "record") this.err("limits must be a record");
        for (const [k, e] of rec.fields) {
          if (e.k !== "num") this.err("limit value must be a number");
          if (k === "max_states") maxStates = e.v;
          else if (k === "max_depth") maxDepth = e.v;
        }
      } else {
        this.err(`unknown model field '${key.v}'`);
      }
    }
    if (!state || !action || !init || !actions || !step || !check) {
      this.err("model requires state, action, init, actions, step, check");
    }
    return {
      name,
      state,
      action,
      init,
      actions,
      step,
      check,
      maxStates,
      maxDepth,
      line,
    };
  }

  parseType(): TypeExpr {
    const n = this.next();
    if (n.t !== "id") this.err("expected type");
    let name = n.v;
    if (this.isP(".")) {
      this.i++;
      const sub = this.next();
      if (sub.t !== "id") this.err("expected type path segment");
      name += "." + sub.v;
    }
    const args: TypeExpr[] = [];
    if (this.isP("<")) {
      this.i++;
      this.skipNl();
      while (!this.isP(">")) {
        args.push(this.parseType());
        this.skipNl();
        if (this.isP(",")) {
          this.i++;
          this.skipNl();
        } else {
          break;
        }
      }
      this.eatP(">");
    }
    if (this.isP("?")) {
      this.i++;
      return { name: "Option", args: [{ name, args }] };
    }
    return { name, args };
  }

  parseBlock(): Stmt[] {
    this.eatP("{");
    const out: Stmt[] = [];
    for (;;) {
      this.skipNl();
      if (this.isP("}")) {
        this.i++;
        break;
      }
      if (this.peek().t === "eof") this.err("unterminated block");
      out.push(this.parseStmt());
      this.skipNl();
    }
    return out;
  }

  parseStmt(): Stmt {
    const t = this.peek();
    if (this.isId("if")) {
      this.i++;
      const cond = this.parseExpr();
      this.skipNl();
      const thenB = this.parseBlock();
      let els: Stmt[] | null = null;
      const save = this.i;
      this.skipNl();
      if (this.isId("else")) {
        this.i++;
        if (this.isId("if")) {
          els = [this.parseStmt()];
        } else {
          this.skipNl();
          els = this.parseBlock();
        }
      } else {
        this.i = save;
      }
      return { k: "if", cond, then: thenB, els };
    }
    if (this.isId("while")) {
      const whileLine = t.line;
      this.i++;
      const cond = this.parseExpr();
      let invariant: Expr | null = null;
      let decreases: Expr | null = null;
      for (;;) {
        if (this.isId("invariant")) {
          this.i++;
          invariant = this.parseExpr();
        } else if (this.isId("decreases")) {
          this.i++;
          decreases = this.parseExpr();
        } else {
          break;
        }
      }
      this.skipNl();
      const body = this.parseBlock();
      return { k: "while", cond, invariant, decreases, body, line: whileLine };
    }
    if (this.isId("return")) {
      this.i++;
      if (this.peek().t === "nl" || this.isP("}")) return { k: "return", e: null };
      return { k: "return", e: this.parseExpr() };
    }
    if (this.isId("assume") && this.peek(1).t !== "nl" && !this.isP("(", 1)) {
      this.i++;
      return { k: "assume", e: this.parseExpr() };
    }
    // Local binding: IDENT [":" Type] ("::" | ":=") expr
    if (t.t === "id") {
      const save = this.i;
      this.i++;
      let ty: TypeExpr | null = null;
      if (this.isP(":")) {
        this.i++;
        ty = this.parseType();
      }
      if (this.isP("::") || this.isP(":=")) {
        const mutable = this.next().v === ":=";
        const e = this.parseExpr();
        return { k: "let", name: t.v, ty, mutable, e };
      }
      if (this.isP("=")) {
        this.i++;
        const e = this.parseExpr();
        return { k: "assign", name: t.v, e };
      }
      this.i = save;
    }
    return { k: "expr", e: this.parseExpr() };
  }

  parseExpr(minPrec = 0): Expr {
    let left = this.parseUnary();
    for (;;) {
      const op = this.peekOp();
      if (!op) break;
      const prec = PREC[op];
      if (prec < minPrec) break;
      this.i++;
      const right = this.parseExpr(prec + 1);
      left = { k: "bin", op, l: left, r: right };
    }
    return left;
  }

  peekOp(): string | null {
    const t = this.peek();
    if (t.t === "p" && BINOPS.includes(t.v)) return t.v;
    return null;
  }

  parseUnary(): Expr {
    if (this.isP("!") || this.isP("-")) {
      const op = this.next().v;
      return { k: "un", op, e: this.parseUnary() };
    }
    return this.parsePostfix();
  }

  parsePostfix(): Expr {
    let e = this.parsePrimary();
    for (;;) {
      if (this.isP("(")) {
        e = { k: "call", callee: e, args: this.parseArgs() };
      } else {
        break;
      }
    }
    return e;
  }

  parseArgs(): CallArg[] {
    this.eatP("(");
    const args: CallArg[] = [];
    this.skipNl();
    while (!this.isP(")")) {
      let name: string | null = null;
      if (this.peek().t === "id" && this.isP(":", 1)) {
        name = this.next().v;
        this.i++;
      }
      const e = this.parseExpr();
      args.push({ name, e });
      this.skipNl();
      if (this.isP(",")) {
        this.i++;
        this.skipNl();
      } else {
        break;
      }
    }
    this.eatP(")");
    return args;
  }

  parseLambdaOrParen(): Expr {
    const save = this.i;
    this.eatP("(");
    // Try lambda: identifiers separated by commas, then ")" "=>"
    const params: string[] = [];
    let ok = true;
    this.skipNl();
    if (!this.isP(")")) {
      for (;;) {
        if (this.peek().t !== "id") {
          ok = false;
          break;
        }
        params.push(this.next().v);
        this.skipNl();
        if (this.isP(",")) {
          this.i++;
          this.skipNl();
          continue;
        }
        break;
      }
    }
    if (ok && this.isP(")") && this.isP("=>", 1)) {
      this.i++;
      this.i++;
      this.skipNl();
      if (this.isP("{")) {
        const body = this.parseBlock();
        return { k: "lambda", params, body };
      }
      const body = this.parseExpr();
      return { k: "lambda", params, body };
    }
    this.i = save;
    this.eatP("(");
    this.skipNl();
    const e = this.parseExpr();
    this.skipNl();
    this.eatP(")");
    return e;
  }

  parsePrimary(): Expr {
    const t = this.peek();
    if (t.t === "num") {
      this.i++;
      return { k: "num", v: Number(t.v) };
    }
    if (t.t === "str") {
      this.i++;
      return { k: "str", v: t.v };
    }
    if (this.isP("(")) return this.parseLambdaOrParen();
    if (this.isP("[")) {
      this.i++;
      const items: Expr[] = [];
      this.skipNl();
      while (!this.isP("]")) {
        items.push(this.parseExpr());
        this.skipNl();
        if (this.isP(",")) {
          this.i++;
          this.skipNl();
        } else {
          break;
        }
      }
      this.eatP("]");
      return { k: "list", items };
    }
    if (this.isP("{")) {
      this.i++;
      const fields: [string, Expr][] = [];
      this.skipNl();
      while (!this.isP("}")) {
        const k = this.next();
        if (k.t !== "id") this.err("expected record field");
        this.eatP(":");
        fields.push([k.v, this.parseExpr()]);
        this.skipNl();
        if (this.isP(",")) {
          this.i++;
          this.skipNl();
        }
      }
      this.eatP("}");
      return { k: "record", fields };
    }
    if (this.isId("if")) {
      this.i++;
      const cond = this.parseExpr();
      this.skipNl();
      const thenB = this.parseBlock();
      let els: Stmt[] | null = null;
      const save = this.i;
      this.skipNl();
      if (this.isId("else")) {
        this.i++;
        this.skipNl();
        els = this.parseBlock();
      } else {
        this.i = save;
      }
      return { k: "if", cond, then: thenB, els };
    }
    if (t.t === "id") {
      if (t.v === "true" || t.v === "false") {
        this.i++;
        return { k: "bool", v: t.v === "true" };
      }
      this.i++;
      const parts = [t.v];
      while (this.isP(".") && this.peek(1).t === "id") {
        this.i++;
        parts.push(this.next().v);
      }
      return { k: "path", parts };
    }
    this.err("expected expression");
  }
}

const BINOPS = ["||", "&&", "==", "!=", "<", "<=", ">", ">=", "+", "-", "*", "/", "%"];
const PREC: Record<string, number> = {
  "||": 1,
  "&&": 2,
  "==": 3,
  "!=": 3,
  "<": 4,
  "<=": 4,
  ">": 4,
  ">=": 4,
  "+": 5,
  "-": 5,
  "*": 6,
  "/": 6,
  "%": 6,
};

export function parseProgram(src: string): Package {
  return new Parser(src).parseProgram();
}
