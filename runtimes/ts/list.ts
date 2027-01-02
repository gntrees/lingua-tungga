// Lingua Tungga runtime (list domain).
import { brandList, cmp, compareItems, disp, eq } from "./core";
import type { Opt } from "./core";
import { None, Some } from "./option";

// --- Immutable collections -------------------------------------------------
// `List<T>` is a native readonly array. Helpers never mutate their argument
// and brand every produced array so `disp` renders `List(...)` while a fixed
// `T[N]` array renders `Array(...)`.
export function list<T>(items: readonly T[]): readonly T[] {
  return brandList([...items]);
}

export function listLen<T>(items: readonly T[]): bigint {
  return BigInt(items.length);
}

export function listGet<T>(items: readonly T[], index: bigint): Opt<T> {
  const position = Number(index);
  if (position < 0 || position >= items.length) return None<T>();
  return Some(items[position]);
}

export function listPush<T>(items: readonly T[], value: T): readonly T[] {
  return list([...items, value]);
}

/** In-place push; emitted only when ownership analysis proves the list is unique. */
export function listPushMut<T>(items: readonly T[], value: T): readonly T[] {
  (items as T[]).push(value);
  return items;
}

export function listPop<T>(items: readonly T[]): Opt<T> {
  return items.length === 0 ? None<T>() : Some(items[items.length - 1]);
}

export function listMap<T, U>(items: readonly T[], f: (value: T) => U): readonly U[] {
  return list(items.map(f));
}

export function listFilter<T>(items: readonly T[], f: (value: T) => boolean): readonly T[] {
  return list(items.filter(f));
}

export function listFold<T, A>(
  items: readonly T[],
  init: A,
  f: (accumulator: A, value: T) => A,
): A {
  let result = init;
  for (const item of items) result = f(result, item);
  return result;
}

export function listAny<T>(items: readonly T[], f: (value: T) => boolean): boolean {
  return items.some(f);
}

export function listAll<T>(items: readonly T[], f: (value: T) => boolean): boolean {
  return items.every(f);
}

export function listSort<T>(items: readonly T[]): readonly T[] {
  return list([...items].sort(cmp));
}

export function listEnumerate<T, P>(
  items: readonly T[],
  make: (index: bigint, value: T) => P,
): readonly P[] {
  return list(items.map((item, index) => make(BigInt(index), item)));
}

export function listZip<T, U, P>(
  items: readonly T[],
  other: readonly U[],
  make: (left: T, right: U) => P,
): readonly P[] {
  const limit = Math.min(items.length, other.length);
  const out: P[] = [];
  for (let index = 0; index < limit; index += 1) {
    out.push(make(items[index], other[index]));
  }
  return list(out);
}

export function listSortBy<T>(
  items: readonly T[],
  key: (value: T) => unknown,
): readonly T[] {
  return list([...items].sort((left, right) => cmp(key(left), key(right))));
}

export function listReverse<T>(items: readonly T[]): readonly T[] {
  return list([...items].reverse());
}

export function listConcat<T>(left: readonly T[], right: readonly T[]): readonly T[] {
  return list([...left, ...right]);
}

export function listContains<T>(items: readonly T[], value: T): boolean {
  return items.some((item) => eq(item, value));
}

export function listIndexOf<T>(items: readonly T[], value: T): Opt<bigint> {
  const index = items.findIndex((item) => eq(item, value));
  return index < 0 ? None<bigint>() : Some(BigInt(index));
}

export function listJoin(items: readonly string[], separator: string): string {
  return items.map((item) => disp(item)).join(separator);
}

function listClampIndex(index: bigint, length: number): number {
  if (index <= 0n) return 0;
  const limit = BigInt(length);
  if (index >= limit) return length;
  return Number(index);
}

export function listSlice<T>(
  items: readonly T[],
  start: bigint,
  end: bigint,
): readonly T[] {
  const from = listClampIndex(start, items.length);
  const to = listClampIndex(end, items.length);
  if (from > to) return list([]);
  return list(items.slice(from, to));
}

export function listTake<T>(items: readonly T[], count: bigint): readonly T[] {
  const end = listClampIndex(count, items.length);
  return list(items.slice(0, end));
}

export function listDrop<T>(items: readonly T[], count: bigint): readonly T[] {
  const start = listClampIndex(count, items.length);
  return list(items.slice(start));
}

export function listCopy<T>(
  items: readonly T[],
  copy: (value: T) => T,
): readonly T[] {
  return list(items.map(copy));
}

export function arrayCopy<T>(
  items: readonly T[],
  copy: (value: T) => T,
): readonly T[] {
  return items.map(copy);
}
