// Lingua Tungga runtime (text/utf8 domain).
//
// TypeScript/JavaScript strings are UTF-16 natively, so Ascii, Utf8, Utf16
// and Utf32 all use `string` at runtime. Explicit conversions and boundary
// validation enforce each encoding's invariant (notably rejecting lone
// surrogates for Utf8/Utf32 and non-ASCII for Ascii) while preserving U+0000.
import type { Opt } from "./core";
import { None, Some } from "./option";
import { list } from "./list";

export type TextKind = "ascii" | "utf8" | "utf16" | "utf32";
export type Endian = "" | "le" | "be";

function hasLoneSurrogate(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const unit = value.charCodeAt(index);
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const next = index + 1 < value.length ? value.charCodeAt(index + 1) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        index += 1;
        continue;
      }
      return true;
    }
    if (unit >= 0xdc00 && unit <= 0xdfff) return true;
  }
  return false;
}

function scalarList(value: string): string[] {
  return [...value];
}

function codePoints(value: string): number[] | null {
  if (hasLoneSurrogate(value)) return null;
  return [...value].map((ch) => ch.codePointAt(0) ?? 0);
}

function unitList(value: string): number[] {
  const out: number[] = [];
  for (let index = 0; index < value.length; index += 1) {
    out.push(value.charCodeAt(index));
  }
  return out;
}

function clampIndex(index: bigint, length: bigint): bigint {
  if (index < 0n) return 0n;
  if (index > length) return length;
  return index;
}

export function textLen(kind: TextKind, value: string): bigint {
  if (kind === "utf16") return BigInt(value.length);
  if (kind === "ascii") return BigInt(value.length);
  return BigInt(scalarList(value).length);
}

export function textSlice(
  kind: TextKind,
  value: string,
  start: bigint,
  end: bigint,
): string {
  if (kind === "utf16" || kind === "ascii") {
    const length = BigInt(value.length);
    let from = start < 0n ? start + length : start;
    let to = end < 0n ? end + length : end;
    from = from < 0n ? 0n : from > length ? length : from;
    to = to < 0n ? 0n : to > length ? length : to;
    if (from > to) from = to;
    return value.slice(Number(from), Number(to));
  }
  const chars = scalarList(value);
  const length = BigInt(chars.length);
  let from = start < 0n ? start + length : start;
  let to = end < 0n ? end + length : end;
  from = from < 0n ? 0n : from > length ? length : from;
  to = to < 0n ? 0n : to > length ? length : to;
  if (from > to) from = to;
  return chars.slice(Number(from), Number(to)).join("");
}

export function textGet(kind: TextKind, value: string, index: bigint): Opt<number> {
  if (index < 0n) return None<number>();
  if (kind === "utf16" || kind === "ascii") {
    const position = Number(index);
    if (position >= value.length) return None<number>();
    return Some(value.charCodeAt(position));
  }
  const chars = scalarList(value);
  const position = Number(index);
  if (position >= chars.length) return None<number>();
  return Some(chars[position].codePointAt(0) ?? 0);
}

export function textIndex(
  kind: TextKind,
  value: string,
  index: bigint,
): Opt<string> {
  if (index < 0n) return None<string>();
  if (kind === "utf16" || kind === "ascii") {
    const position = Number(index);
    if (position >= value.length) return None<string>();
    return Some(value.slice(position, position + 1));
  }
  const chars = scalarList(value);
  const position = Number(index);
  if (position >= chars.length) return None<string>();
  return Some(chars[position]);
}

export function textChars(kind: TextKind, value: string): readonly string[] {
  if (kind === "utf16" || kind === "ascii") {
    return list(unitList(value).map((unit) => String.fromCharCode(unit)));
  }
  return list(scalarList(value));
}

export function textConvert(
  from: TextKind,
  to: TextKind,
  value: string,
): Opt<string> {
  let points: number[];
  if (from === "utf16") {
    if (to === "utf16") return Some(value);
    const decoded = codePoints(value);
    if (decoded === null) return None<string>();
    points = decoded;
  } else if (from === "ascii") {
    points = codePoints(value) ?? [];
    if (points.some((cp) => cp > 0x7f)) return None<string>();
  } else {
    const decoded = codePoints(value);
    if (decoded === null) return None<string>();
    points = decoded;
  }
  if (to === "ascii" && points.some((cp) => cp > 0x7f)) return None<string>();
  if (to === "utf16") {
    // `value` already has the UTF-16 code-unit sequence for valid scalars.
    return Some(points.map((cp) => String.fromCodePoint(cp)).join(""));
  }
  return Some(points.map((cp) => String.fromCodePoint(cp)).join(""));
}

export function textToBytes(
  from: TextKind,
  endian: Endian,
  value: string,
): Uint8Array {
  if (from === "ascii") {
    const points = codePoints(value) ?? [];
    const out = new Uint8Array(points.length);
    for (let index = 0; index < points.length; index += 1) {
      out[index] = points[index] & 0x7f;
    }
    return out;
  }
  if (from === "utf8") {
    return new TextEncoder().encode(value);
  }
  const little = endian !== "be";
  if (from === "utf16") {
    const units = unitList(value);
    const out = new Uint8Array(units.length * 2);
    for (let index = 0; index < units.length; index += 1) {
      const unit = units[index];
      out[index * 2 + (little ? 0 : 1)] = unit & 0xff;
      out[index * 2 + (little ? 1 : 0)] = (unit >> 8) & 0xff;
    }
    return out;
  }
  const points = codePoints(value) ?? [];
  const out = new Uint8Array(points.length * 4);
  for (let index = 0; index < points.length; index += 1) {
    const cp = points[index];
    for (let byte = 0; byte < 4; byte += 1) {
      out[index * 4 + (little ? byte : 3 - byte)] = (cp >> (8 * byte)) & 0xff;
    }
  }
  return out;
}

export function textToBytesOption(
  from: TextKind,
  endian: Endian,
  value: string,
): Opt<Uint8Array> {
  if (from === "utf8" && hasLoneSurrogate(value)) return None<Uint8Array>();
  if (from === "utf32" && hasLoneSurrogate(value)) return None<Uint8Array>();
  return Some(textToBytes(from, endian, value));
}

export function bytesToText(
  to: TextKind,
  endian: Endian,
  value: Uint8Array,
): Opt<string> {
  if (to === "ascii") {
    for (let index = 0; index < value.length; index += 1) {
      if (value[index] > 0x7f) return None<string>();
    }
    let out = "";
    for (let index = 0; index < value.length; index += 1) {
      out += String.fromCharCode(value[index]);
    }
    return Some(out);
  }
  if (to === "utf8") {
    try {
      const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
      return Some(decoder.decode(value));
    } catch {
      return None<string>();
    }
  }
  const little = endian !== "be";
  if (to === "utf16") {
    if (value.length % 2 !== 0) return None<string>();
    let out = "";
    for (let index = 0; index < value.length; index += 2) {
      const unit = little
        ? value[index] | (value[index + 1] << 8)
        : (value[index] << 8) | value[index + 1];
      out += String.fromCharCode(unit);
    }
    return Some(out);
  }
  if (value.length % 4 !== 0) return None<string>();
  let out = "";
  for (let index = 0; index < value.length; index += 4) {
    const b0 = value[index];
    const b1 = value[index + 1];
    const b2 = value[index + 2];
    const b3 = value[index + 3];
    const cp = little
      ? (b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)) >>> 0
      : ((b0 << 24) | (b1 << 16) | (b2 << 8) | b3) >>> 0;
    if (cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) return None<string>();
    out += String.fromCodePoint(cp);
  }
  return Some(out);
}

export function textValidate(kind: TextKind, value: string): void {
  if (typeof value !== "string") throw new Error(`expected ${kind} string`);
  if (kind === "utf16") return;
  if (kind === "ascii") {
    for (let index = 0; index < value.length; index += 1) {
      if (value.charCodeAt(index) > 0x7f) {
        throw new Error("Ascii contains a non-ASCII code unit");
      }
    }
    return;
  }
  if (hasLoneSurrogate(value)) {
    throw new Error(`${kind} contains a lone surrogate`);
  }
}

// --- Full text operations on Utf8 -----------------------------------------

export function utf8Len(value: string): bigint {
  return BigInt(scalarList(value).length);
}

export function utf8Slice(value: string, start: bigint, end: bigint): string {
  return textSlice("utf8", value, start, end);
}

export function utf8Chars(value: string): readonly string[] {
  return list(scalarList(value));
}

const ASCII_WS = " \t\n\r";

function trimAscii(value: string): string {
  let start = 0;
  let end = value.length;
  while (start < end && ASCII_WS.includes(value[start])) start += 1;
  while (end > start && ASCII_WS.includes(value[end - 1])) end -= 1;
  return value.slice(start, end);
}

function isUnicodeWhitespaceChar(ch: string): boolean {
  const cp = ch.codePointAt(0) ?? 0;
  return (
    (cp >= 0x0009 && cp <= 0x000d) ||
    cp === 0x0020 ||
    cp === 0x0085 ||
    cp === 0x00a0 ||
    cp === 0x1680 ||
    (cp >= 0x2000 && cp <= 0x200a) ||
    cp === 0x2028 ||
    cp === 0x2029 ||
    cp === 0x202f ||
    cp === 0x205f ||
    cp === 0x3000
  );
}

function isBlankLine(line: string): boolean {
  for (const ch of line) {
    if (!isUnicodeWhitespaceChar(ch)) return false;
  }
  return true;
}

function leadingWhitespaceCount(line: string): number {
  let count = 0;
  for (const ch of line) {
    if (!isUnicodeWhitespaceChar(ch)) break;
    count += 1;
  }
  return count;
}

export function utf8Trim(value: string): string {
  return trimAscii(value);
}

export function utf8TrimIndent(value: string): string {
  const lines = value.split("\n");
  if (lines.length > 0 && lines[0] === "") lines.shift();
  while (lines.length > 0 && isBlankLine(lines[lines.length - 1])) lines.pop();
  const nonBlank = lines.filter((line) => !isBlankLine(line));
  const common =
    nonBlank.length === 0
      ? 0
      : Math.min(...nonBlank.map((line) => leadingWhitespaceCount(line)));
  return lines
    .map((line) => Array.from(line).slice(common).join(""))
    .join("\n");
}

export const utf8Lower = (value: string): string =>
  value.replace(/[A-Z]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) + 32));
export const utf8Upper = (value: string): string =>
  value.replace(/[a-z]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) - 32));

export const utf8Split = (value: string, separator: string): readonly string[] =>
  list(separator === "" ? [...value] : value.split(separator));

export const utf8StartsWith = (value: string, prefix: string): boolean =>
  value.startsWith(prefix);

export const utf8EndsWith = (value: string, suffix: string): boolean =>
  value.endsWith(suffix);

export const utf8Contains = (value: string, needle: string): boolean =>
  value.includes(needle);

export const utf8Replace = (value: string, from: string, to: string): string =>
  from === "" ? value : value.split(from).join(to);

export function utf8ParseInt(value: string): Opt<bigint> {
  const trimmed = trimAscii(value);
  if (!/^[+-]?[0-9]+$/.test(trimmed)) return None<bigint>();
  const parsed = BigInt(trimmed);
  if (parsed < -(1n << 63n) || parsed > (1n << 63n) - 1n) return None<bigint>();
  return Some(parsed);
}

// --- legacy `Str` compatibility --------------------------------------------
// Legacy `Str` is code-point indexed in TypeScript, like `Utf8`; these helpers
// keep its emitted calls working with the same semantics as the Utf8 helpers.
export function strLen(value: string): bigint {
  return utf8Len(value);
}

export function strSlice(value: string, start: bigint, end: bigint): string {
  return utf8Slice(value, start, end);
}

export const strChars = (value: string): readonly string[] => utf8Chars(value);

export function utf8ByteLen(value: string): bigint {
  return BigInt(new TextEncoder().encode(value).length);
}
export function utf8Utf16Len(value: string): bigint {
  return BigInt(value.length);
}
export function utf8Find(value: string, needle: string): Opt<bigint> {
  if (needle.length === 0) return Some(0n);
  const hay = [...value];
  const target = [...needle];
  for (let index = 0; index + target.length <= hay.length; index += 1) {
    let match = true;
    for (let offset = 0; offset < target.length; offset += 1) {
      if (hay[index + offset] !== target[offset]) {
        match = false;
        break;
      }
    }
    if (match) return Some(BigInt(index));
  }
  return None<bigint>();
}
export function utf8Lines(value: string): readonly string[] {
  if (value.length === 0) return list([]);
  const parts = value.split("\n");
  if (value.endsWith("\n")) parts.pop();
  return list(parts.map((line) => (line.endsWith("\r") ? line.slice(0, -1) : line)));
}
export function utf8Repeat(value: string, count: bigint): string {
  const length = utf8ByteLen(value);
  if (length === 0n || count === 0n) return "";
  const maxRepeatBytes = (1n << 53n) - 1n;
  if (count > maxRepeatBytes / length) {
    throw new RangeError("utf8.repeat length overflow");
  }
  return value.repeat(Number(count));
}

export const strTrimIndent = (value: string): string => utf8TrimIndent(value);

export const strParseInt = (value: string): Opt<bigint> => utf8ParseInt(value);

export const strSplit = (value: string, separator: string): readonly string[] =>
  utf8Split(value, separator);

export const strReplace = (value: string, from: string, to: string): string =>
  utf8Replace(value, from, to);

export function strChar(value: string, index: bigint): Opt<string> {
  return textIndex("utf8", value, index);
}

// --- boundary parameter conversion -----------------------------------------
export function boundaryText(
  kind: TextKind,
  value: unknown,
  mode: "convert" | "trap",
): string {
  if (typeof value !== "string") throw new Error(`expected ${kind} string`);
  if (mode === "trap") {
    textValidate(kind, value);
    return value;
  }
  if (kind === "utf16") return value;
  if (kind === "ascii") {
    let out = "";
    for (const ch of value) {
      const cp = ch.codePointAt(0) as number;
      out += cp <= 0x7f ? ch : "?";
    }
    return out;
  }
  let out = "";
  for (let index = 0; index < value.length; index += 1) {
    const unit = value.charCodeAt(index);
    if (unit >= 0xd800 && unit <= 0xdbff) {
      if (index + 1 < value.length) {
        const next = value.charCodeAt(index + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
          out += value[index] + value[index + 1];
          index += 1;
          continue;
        }
      }
      out += "\uFFFD";
    } else if (unit >= 0xdc00 && unit <= 0xdfff) {
      out += "\uFFFD";
    } else {
      out += value[index];
    }
  }
  return out;
}


export function utf8ParseBool(value: string): Opt<boolean> {
  const trimmed = trimAscii(value);
  if (trimmed === "true") return Some(true);
  if (trimmed === "false") return Some(false);
  return None<boolean>();
}

export function utf8ParseFixed(value: string, bits: number, signed: boolean): Opt<any> {
  const trimmed = trimAscii(value);
  if (trimmed.length === 0) return None<any>();
  let negative = false;
  let body = trimmed;
  if (body[0] === "+" || body[0] === "-") {
    negative = body[0] === "-";
    body = body.slice(1);
  }
  if (body.length === 0 || !/^[0-9]+$/.test(body)) return None<any>();
  if (!signed && negative) return None<any>();
  const digits = body.replace(/^0+/, "") || "0";
  const magnitude = BigInt(digits);
  const parsed = negative ? -magnitude : magnitude;
  const min = signed ? -(1n << BigInt(bits - 1)) : 0n;
  const max = signed ? (1n << BigInt(bits - 1)) - 1n : (1n << BigInt(bits)) - 1n;
  if (parsed < min || parsed > max) return None<any>();
  return Some(bits <= 32 ? Number(parsed) : parsed);
}
