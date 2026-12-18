// Lingua Tungga runtime (str domain).
import { Opt } from "./core";
import { None, Some } from "./option";
import { list } from "./list";

export const strLen = (value: string): bigint => BigInt([...value].length);

export function strSlice(value: string, start: bigint, end: bigint): string {
  return [...value].slice(Number(start), Number(end)).join("");
}

export const strChars = (value: string): readonly string[] => list([...value]);

export function strTrimIndent(value: string): string {
  const lines = value.replace(/^\n/, "").replace(/\n[ \t]*$/, "").split("\n");
  const indents = lines
    .filter((line) => line.trim().length > 0)
    .map((line) => line.match(/^[ \t]*/)?.[0].length ?? 0);
  const common = indents.length === 0 ? 0 : Math.min(...indents);
  return lines.map((line) => line.slice(common)).join("\n");
}

export function strParseInt(value: string): Opt<bigint> {
  const trimmed = value.trim();
  if (!/^[+-]?\d+$/.test(trimmed)) return None<bigint>();
  const parsed = BigInt(trimmed);
  // Go's ParseInt and Python's range check both reject values outside i64.
  if (parsed < -(1n << 63n) || parsed > (1n << 63n) - 1n) return None<bigint>();
  return Some(parsed);
}

export const strSplit = (value: string, separator: string): readonly string[] =>
  list(separator === "" ? [...value] : value.split(separator));

export const strReplace = (value: string, from: string, to: string): string =>
  from === "" ? value : value.split(from).join(to);


/// One code point per index; out of range is `None`. O(n) because JavaScript
/// strings are UTF-16.
export function strChar(value: string, index: bigint): Opt<string> {
  const chars = [...value];
  const position = Number(index);
  if (position < 0 || position >= chars.length) return None<string>();
  return Some(chars[position]);
}
