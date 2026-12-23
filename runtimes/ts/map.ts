// Lingua Tungga runtime (map domain).
import { brandMap, cmp, compareEntries, disp, eq } from "./core";
import type { Opt } from "./core";
import { None, Some } from "./option";
import { list } from "./list";

/// Minimal ordered-entry fallback for composite/object keys, where native JS
/// `Map` compares keys by object identity instead of LT structural `Eq`/`Ord`.
export class LMap<K, V> {
  readonly entries: readonly (readonly [K, V])[];

  constructor(entries: readonly (readonly [K, V])[]) {
    const sorted = [...entries].sort((left, right) => cmp(left[0], right[0]));
    const unique: (readonly [K, V])[] = [];
    for (const entry of sorted) {
      const last = unique[unique.length - 1];
      if (last !== undefined && eq(last[0], entry[0])) unique[unique.length - 1] = entry;
      else unique.push(entry);
    }
    this.entries = unique;
  }

  static empty<K, V>(): LMap<K, V> {
    return new LMap<K, V>([]);
  }

  len(): bigint {
    return BigInt(this.entries.length);
  }

  private slot(key: K): number {
    let low = 0;
    let high = this.entries.length - 1;
    while (low <= high) {
      const middle = (low + high) >> 1;
      const step = cmp(this.entries[middle][0], key);
      if (step === 0) return middle;
      if (step < 0) low = middle + 1;
      else high = middle - 1;
    }
    return -1;
  }

  get(key: K): Opt<V> {
    const slot = this.slot(key);
    if (slot >= 0 && eq(this.entries[slot][0], key)) return Some(this.entries[slot][1]);
    const entry = this.entries.find((candidate) => eq(candidate[0], key));
    return entry === undefined ? None<V>() : Some(entry[1]);
  }

  insert(key: K, value: V): LMap<K, V> {
    return new LMap([...this.entries, [key, value] as const]);
  }

  remove(key: K): LMap<K, V> {
    return new LMap(this.entries.filter((entry) => !eq(entry[0], key)));
  }

  entries_pairs<P>(make: (key: K, value: V) => P): readonly P[] {
    return list(this.entries.map(([key, value]) => make(key, value)));
  }

  keys(): readonly K[] {
    return list(this.entries.map((entry) => entry[0]));
  }

  values(): readonly V[] {
    return list(this.entries.map((entry) => entry[1]));
  }

  contains_key(key: K): boolean {
    const slot = this.slot(key);
    if (slot >= 0 && eq(this.entries[slot][0], key)) return true;
    return this.entries.some((entry) => eq(entry[0], key));
  }

  __lt_eq(other: unknown): boolean {
    return other instanceof LMap && eq(this.entries, other.entries);
  }

  __lt_cmp(other: unknown): number {
    return other instanceof LMap ? compareEntries(this.entries, other.entries) : 0;
  }

  toString(): string {
    return this.__lt_to_string();
  }

  __lt_to_string(): string {
    return `Map(${this.entries
      .map((entry) => `${disp(entry[0])}: ${disp(entry[1])}`)
      .join(", ")})`;
  }
}

function sortedEntries<K, V>(value: Map<K, V>): [K, V][] {
  return [...value.entries()].sort((left, right) => cmp(left[0], right[0]));
}

export function mapEmpty<K, V>(): Map<K, V> {
  return brandMap(new Map<K, V>());
}

export function nativeMapFrom<K, V, E>(
  entries: readonly E[],
  key: (entry: E) => K,
  value: (entry: E) => V,
): Map<K, V> {
  const out = new Map<K, V>();
  for (const entry of entries) out.set(key(entry), value(entry));
  return brandMap(out);
}

export function mapFrom<K, V, E>(
  entries: readonly E[],
  key: (entry: E) => K,
  value: (entry: E) => V,
): LMap<K, V> {
  return new LMap<K, V>(entries.map((entry) => [key(entry), value(entry)] as const));
}

export function mapLen<K, V>(value: Map<K, V> | LMap<K, V>): bigint {
  return value instanceof Map ? BigInt(value.size) : value.len();
}

export function mapGet<K, V>(value: Map<K, V> | LMap<K, V>, key: K): Opt<V> {
  if (value instanceof Map) {
    return value.has(key) ? Some(value.get(key) as V) : None<V>();
  }
  return value.get(key);
}

export function mapInsert<K, V>(
  value: Map<K, V>,
  key: K,
  item: V,
): Map<K, V>;
export function mapInsert<K, V>(
  value: LMap<K, V>,
  key: K,
  item: V,
): LMap<K, V>;
export function mapInsert<K, V>(
  value: Map<K, V> | LMap<K, V>,
  key: K,
  item: V,
): Map<K, V> | LMap<K, V> {
  if (value instanceof Map) {
    const out = new Map<K, V>(value);
    out.set(key, item);
    return brandMap(out);
  }
  return value.insert(key, item);
}

export function mapInsertMut<K, V>(value: Map<K, V>, key: K, item: V): Map<K, V>;
export function mapInsertMut<K, V>(value: LMap<K, V>, key: K, item: V): LMap<K, V>;
export function mapInsertMut<K, V>(
  value: Map<K, V> | LMap<K, V>,
  key: K,
  item: V,
): Map<K, V> | LMap<K, V> {
  if (value instanceof Map) {
    value.set(key, item);
    return value;
  }
  return value.insert(key, item);
}

export function mapRemoveMut<K, V>(value: Map<K, V>, key: K): Map<K, V>;
export function mapRemoveMut<K, V>(value: LMap<K, V>, key: K): LMap<K, V>;
export function mapRemoveMut<K, V>(
  value: Map<K, V> | LMap<K, V>,
  key: K,
): Map<K, V> | LMap<K, V> {
  if (value instanceof Map) {
    value.delete(key);
    return value;
  }
  return value.remove(key);
}

export function mapRemove<K, V>(value: Map<K, V>, key: K): Map<K, V>;
export function mapRemove<K, V>(value: LMap<K, V>, key: K): LMap<K, V>;
export function mapRemove<K, V>(
  value: Map<K, V> | LMap<K, V>,
  key: K,
): Map<K, V> | LMap<K, V> {
  if (value instanceof Map) {
    const out = new Map<K, V>();
    for (const [entryKey, entryValue] of value) {
      if (!eq(entryKey, key)) out.set(entryKey, entryValue);
    }
    return brandMap(out);
  }
  return value.remove(key);
}

export function mapKeys<K, V>(value: Map<K, V> | LMap<K, V>): readonly K[] {
  if (value instanceof Map) return list(sortedEntries(value).map(([key]) => key));
  return list(value.entries.map(([key]) => key));
}

export function mapValues<K, V>(value: Map<K, V> | LMap<K, V>): readonly V[] {
  if (value instanceof Map) return list(sortedEntries(value).map(([, item]) => item));
  return list(value.entries.map(([, item]) => item));
}

export function mapEntries<K, V, P>(
  value: Map<K, V>,
  make: (key: K, item: V) => P,
): readonly P[];
export function mapEntries<K, V, P>(
  value: LMap<K, V>,
  make: (key: K, item: V) => P,
): readonly P[];
export function mapEntries<K, V, P>(
  value: Map<K, V> | LMap<K, V>,
  make: (key: K, item: V) => P,
): readonly P[] {
  if (value instanceof Map) {
    return list(sortedEntries(value).map(([key, item]) => make(key, item)));
  }
  return value.entries_pairs(make);
}

export function mapContainsKey<K, V>(
  value: Map<K, V> | LMap<K, V>,
  key: K,
): boolean {
  return value instanceof Map ? value.has(key) : value.contains_key(key);
}

export function mapCopy<K, V>(
  value: Map<K, V>,
  copy: (key: K, item: V) => readonly [K, V],
): Map<K, V>;
export function mapCopy<K, V>(
  value: LMap<K, V>,
  copy: (key: K, item: V) => readonly [K, V],
): LMap<K, V>;
export function mapCopy<K, V>(
  value: Map<K, V> | LMap<K, V>,
  copy: (key: K, item: V) => readonly [K, V],
): Map<K, V> | LMap<K, V> {
  if (value instanceof Map) {
    const out = new Map<K, V>();
    for (const [key, item] of value) {
      const [nextKey, nextValue] = copy(key, item);
      out.set(nextKey, nextValue);
    }
    const sorted = new Map<K, V>();
    for (const [key, item] of sortedEntries(out)) sorted.set(key, item);
    return brandMap(sorted);
  }
  return new LMap(value.entries.map(([key, item]) => copy(key, item)));
}
