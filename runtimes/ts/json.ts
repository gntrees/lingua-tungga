// Lingua Tungga runtime (json domain).
import { Res } from "./core";
import { Err, Ok } from "./result";
import { list } from "./list";
import { dictOf } from "./dict";
import { decimalJsonString, decimalParseRaw, type Decimal } from "./decimal";

// --- JSON -------------------------------------------------------------------
// The reader builds the caller's `Value` directly through the constructor set,
// so the runtime never needs to know that type. JSON numbers classify by
// lexeme: plain integers that fit i64 become `Int`; other integers and
// fractional/exponent tokens become exact `Decimal` values.
export type ValueFactory<T> = {
  Null: T;
  Bool: (value: boolean) => T;
  Int: (value: bigint) => T;
  Decimal: (value: Decimal) => T;
  Str: (value: string) => T;
  Array: (items: readonly T[]) => T;
  Object: (entries: Map<string, T>) => T;
};

class JsonReader<T> {
  private position = 0;

  constructor(
    private readonly text: string,
    private readonly make: ValueFactory<T>,
  ) {}

  parse(): T {
    const value = this.value();
    this.space();
    if (this.position !== this.text.length) this.fail("trailing characters");
    return value;
  }

  private fail(message: string): never {
    throw new Error(`${message} at offset ${this.position}`);
  }

  private space(): void {
    while (this.position < this.text.length) {
      const ch = this.text[this.position];
      if (ch !== " " && ch !== "\t" && ch !== "\n" && ch !== "\r") return;
      this.position += 1;
    }
  }

  private take(): string {
    const ch = this.text[this.position];
    if (ch === undefined) this.fail("unexpected end of input");
    this.position += 1;
    return ch;
  }

  private expect(ch: string): void {
    if (this.take() !== ch) this.fail(`expected \`${ch}\``);
  }

  private value(depth = 0): T {
    if (depth > 128) this.fail("nesting is too deep");
    this.space();
    const ch = this.text[this.position];
    if (ch === undefined) this.fail("unexpected end of input");
    if (ch === "{") return this.object(depth);
    if (ch === "[") return this.array(depth);
    if (ch === '"') return this.make.Str(this.string());
    if (ch === "-" || (ch >= "0" && ch <= "9")) return this.number();
    if (this.text.startsWith("true", this.position)) {
      this.position += 4;
      return this.make.Bool(true);
    }
    if (this.text.startsWith("false", this.position)) {
      this.position += 5;
      return this.make.Bool(false);
    }
    if (this.text.startsWith("null", this.position)) {
      this.position += 4;
      return this.make.Null;
    }
    this.fail("expected a value");
  }

  private object(depth: number): T {
    this.expect("{");
    const entries: (readonly [string, T])[] = [];
    this.space();
    if (this.text[this.position] === "}") {
      this.position += 1;
      return this.make.Object(dictOf(entries));
    }
    for (;;) {
      this.space();
      if (this.text[this.position] !== '"') this.fail("expected a key");
      const key = this.string();
      this.space();
      this.expect(":");
      entries.push([key, this.value(depth + 1)] as const);
      this.space();
      const ch = this.take();
      if (ch === "}") return this.make.Object(dictOf(entries));
      if (ch !== ",") this.fail("expected `,` or `}`");
    }
  }

  private array(depth: number): T {
    this.expect("[");
    const items: T[] = [];
    this.space();
    if (this.text[this.position] === "]") {
      this.position += 1;
      return this.make.Array(list(items));
    }
    for (;;) {
      items.push(this.value(depth + 1));
      this.space();
      const ch = this.take();
      if (ch === "]") return this.make.Array(list(items));
      if (ch !== ",") this.fail("expected `,` or `]`");
    }
  }

  private number(): T {
    const start = this.position;
    if (this.text[this.position] === "-") this.position += 1;
    const digitsStart = this.position;
    while (this.position < this.text.length && this.text[this.position] >= "0" && this.text[this.position] <= "9") {
      this.position += 1;
    }
    if (this.position === digitsStart) {
      this.position = start;
      this.fail("invalid number");
    }
    let isInteger = true;
    if (this.text[this.position] === ".") {
      isInteger = false;
      this.position += 1;
      const fractionStart = this.position;
      while (this.position < this.text.length && this.text[this.position] >= "0" && this.text[this.position] <= "9") {
        this.position += 1;
      }
      if (this.position === fractionStart) {
        this.position = start;
        this.fail("invalid number");
      }
    }
    if (this.text[this.position] === "e" || this.text[this.position] === "E") {
      isInteger = false;
      this.position += 1;
      if (this.text[this.position] === "+" || this.text[this.position] === "-") this.position += 1;
      const exponentStart = this.position;
      while (this.position < this.text.length && this.text[this.position] >= "0" && this.text[this.position] <= "9") {
        this.position += 1;
      }
      if (this.position === exponentStart) {
        this.position = start;
        this.fail("invalid number");
      }
    }
    const raw = this.text.slice(start, this.position);
    if (!/^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$/.test(raw)) {
      this.position = start;
      this.fail("invalid number");
    }
    if (isInteger) {
      const value = BigInt(raw);
      if (value >= -(1n << 63n) && value <= (1n << 63n) - 1n) {
        return this.make.Int(value);
      }
    }
    const decimal = decimalParseRaw(raw);
    if (decimal === null) {
      this.position = start;
      this.fail("number is out of range");
    }
    return this.make.Decimal(decimal);
  }

  private string(): string {
    this.expect('"');
    let out = "";
    for (;;) {
      const ch = this.take();
      if (ch === '"') return out;
      if (ch !== "\\") {
        if (ch < " ") this.fail("control character in a string");
        out += ch;
        continue;
      }
      const escape = this.take();
      switch (escape) {
        case '"': out += '"'; break;
        case "\\": out += "\\"; break;
        case "/": out += "/"; break;
        case "b": out += "\b"; break;
        case "f": out += "\f"; break;
        case "n": out += "\n"; break;
        case "r": out += "\r"; break;
        case "t": out += "\t"; break;
        case "u": {
          const hex = this.text.slice(this.position, this.position + 4);
          if (!/^[0-9a-fA-F]{4}$/.test(hex)) this.fail("invalid escape");
          this.position += 4;
          let code = parseInt(hex, 16);
          if (code >= 0xd800 && code <= 0xdbff) {
            if (this.text.slice(this.position, this.position + 2) !== "\\u") {
              this.fail("unpaired surrogate");
            }
            this.position += 2;
            const lowHex = this.text.slice(this.position, this.position + 4);
            if (!/^[0-9a-fA-F]{4}$/.test(lowHex)) this.fail("unpaired surrogate");
            this.position += 4;
            const low = parseInt(lowHex, 16);
            if (low < 0xdc00 || low > 0xdfff) this.fail("unpaired surrogate");
            code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
          } else if (code >= 0xdc00 && code <= 0xdfff) {
            this.fail("unpaired surrogate");
          }
          if (code === 0) this.fail("NUL is not allowed in a Str");
          out += String.fromCodePoint(code);
          break;
        }
        default:
          this.fail("invalid escape");
      }
    }
  }
}

export function jsonParse<T>(text: string, make: ValueFactory<T>): Res<T, string> {
  try {
    return Ok<T, string>(new JsonReader<T>(text, make).parse());
  } catch (error) {
    return Err<T, string>(error instanceof Error ? error.message : String(error));
  }
}

function jsonQuote(text: string): string {
  return JSON.stringify(text);
}

export function jsonStringify(value: unknown): string {
  const tagged = value as any;
  switch (tagged.tag) {
    case "Null":
      return "null";
    case "Bool":
      return tagged.values[0] ? "true" : "false";
    case "Int":
      return (tagged.values[0] as bigint).toString();
    case "Decimal":
      return decimalJsonString(tagged.values[0] as Decimal);
    case "Str":
      return jsonQuote(tagged.values[0] as string);
    case "Array": {
      const items = tagged.values[0] as readonly unknown[];
      return `[${items.map(jsonStringify).join(",")}]`;
    }
    case "Object": {
      const entries = tagged.values[0] as Map<string, unknown>;
      return `{${[...entries.entries()]
        .map(([key, item]) => `${jsonQuote(key)}:${jsonStringify(item)}`)
        .join(",")}}`;
    }
    default:
      throw new Error(`json.stringify needs a Value, found ${String(tagged.tag)}`);
  }
}


function jsonPrettyAt(value: unknown, unit: string, depth: number): string {
  const tagged = value as any;
  const inner = unit.repeat(depth + 1);
  const outer = unit.repeat(depth);
  if (tagged.tag === "Array") {
    const items = tagged.values[0] as readonly unknown[];
    if (items.length === 0) return "[]";
    const parts = items.map((item) => inner + jsonPrettyAt(item, unit, depth + 1));
    return `[\n${parts.join(",\n")}\n${outer}]`;
  }
  if (tagged.tag === "Object") {
    const entries = [...(tagged.values[0] as Map<string, unknown>).entries()];
    if (entries.length === 0) return "{}";
    const parts = entries.map(
      ([key, item]) => `${inner}${jsonQuote(key)}: ${jsonPrettyAt(item, unit, depth + 1)}`,
    );
    return `{\n${parts.join(",\n")}\n${outer}}`;
  }
  return jsonStringify(value);
}

/// Indented JSON; `indent` is the number of spaces per level (0 is compact).
export function jsonPretty(value: unknown, indent: bigint): string {
  const width = Number(indent);
  return jsonPrettyAt(value, " ".repeat(width > 0 ? width : 0), 0);
}
