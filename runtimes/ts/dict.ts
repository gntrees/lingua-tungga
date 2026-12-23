// Lingua Tungga runtime (dict domain).
// `Dict<V>` is a native `Map<string, V>` in insertion order. A WeakSet brand
// lets `disp` distinguish it from a sorted `Map` after type erasure.
import { brandDict, disp, eq, strCmp } from "./core";
import type { Opt } from "./core";
import { None, Some } from "./option";
import { list } from "./list";

export function dictOf<V>(
  entries: Iterable<readonly [string, V]>,
): Map<string, V> {
  const out = new Map<string, V>();
  for (const [key, value] of entries) out.set(key, value);
  return brandDict(out);
}

export function dictEmpty<V>(): Map<string, V> {
  return dictOf<V>([]);
}

export function dictLen<V>(value: Map<string, V>): bigint {
  return BigInt(value.size);
}

export function dictGet<V>(value: Map<string, V>, key: string): Opt<V> {
  return value.has(key) ? Some(value.get(key) as V) : None<V>();
}

export function dictInsert<V>(
  value: Map<string, V>,
  key: string,
  item: V,
): Map<string, V> {
  const out = dictOf(value);
  out.set(key, item);
  return out;
}

export function dictInsertMut<V>(
  value: Map<string, V>,
  key: string,
  item: V,
): Map<string, V> {
  value.set(key, item);
  return value;
}

export function dictRemoveMut<V>(
  value: Map<string, V>,
  key: string,
): Map<string, V> {
  value.delete(key);
  return value;
}

export function dictRemove<V>(value: Map<string, V>, key: string): Map<string, V> {
  const out = dictOf<V>([]);
  for (const [entryKey, entryValue] of value) {
    if (entryKey !== key) out.set(entryKey, entryValue);
  }
  return out;
}

export function dictKeys<V>(value: Map<string, V>): readonly string[] {
  return list([...value.keys()]);
}

export function dictValues<V>(value: Map<string, V>): readonly V[] {
  return list([...value.values()]);
}

export function dictEntries<V, P>(
  value: Map<string, V>,
  make: (key: string, item: V) => P,
): readonly P[] {
  return list([...value.entries()].map(([key, item]) => make(key, item)));
}

export function dictContainsKey<V>(value: Map<string, V>, key: string): boolean {
  return value.has(key);
}

export function dictCopy<V>(
  value: Map<string, V>,
  copy: (item: V) => V,
): Map<string, V> {
  return dictOf([...value.entries()].map(([key, item]) => [key, copy(item)] as const));
}

// Kept for callers that need canonical sorted entries in equality/ordering.
export function dictSortedEntries<V>(
  value: Map<string, V>,
): [string, V][] {
  return [...value.entries()].sort((left, right) => strCmp(left[0], right[0]));
}

export function dictEntryValueEqual<V>(
  left: Map<string, V>,
  right: Map<string, V>,
): boolean {
  if (left.size !== right.size) return false;
  for (const [key, item] of left) {
    if (!right.has(key) || !eq(item, right.get(key) as V)) return false;
  }
  return true;
}
