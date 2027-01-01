// Lingua Tungga runtime (set domain).
import { brandSet, cmp, compareItems, disp, eq } from "./core";
import { list } from "./list";

/// Minimal ordered-entry fallback for composite/object elements, where native
/// JS `Set` compares elements by object identity instead of LT `Eq`/`Ord`.
export class LSet<T> {
  readonly items: readonly T[];

  constructor(items: readonly T[]) {
    const unique: T[] = [];
    for (const item of items) {
      if (!unique.some((existing) => eq(existing, item))) unique.push(item);
    }
    this.items = unique.sort(cmp);
  }

  static empty<T>(): LSet<T> {
    return new LSet<T>([]);
  }

  static create<T>(items: readonly T[]): LSet<T> {
    return new LSet<T>(items);
  }

  len(): bigint {
    return BigInt(this.items.length);
  }

  insert(value: T): LSet<T> {
    return new LSet([...this.items, value]);
  }

  remove(value: T): LSet<T> {
    return new LSet(this.items.filter((item) => !eq(item, value)));
  }

  contains(value: T): boolean {
    return this.items.some((item) => eq(item, value));
  }

  union(other: LSet<T>): LSet<T> {
    return new LSet([...this.items, ...other.items]);
  }

  intersect(other: LSet<T>): LSet<T> {
    return new LSet(this.items.filter((item) => other.contains(item)));
  }

  difference(other: LSet<T>): LSet<T> {
    return new LSet(this.items.filter((item) => !other.contains(item)));
  }

  __lt_eq(other: unknown): boolean {
    return other instanceof LSet && eq(this.items, other.items);
  }

  __lt_cmp(other: unknown): number {
    return other instanceof LSet ? compareItems(this.items, other.items) : 0;
  }

  toString(): string {
    return this.__lt_to_string();
  }

  __lt_to_string(): string {
    return `Set(${this.items.map(disp).join(", ")})`;
  }
}

function sortedValues<T>(value: Set<T>): T[] {
  return [...value.values()].sort(cmp);
}

function sortedSet<T>(values: Iterable<T>): Set<T> {
  const unique = new Set<T>();
  for (const value of values) unique.add(value);
  const out = new Set<T>();
  for (const value of sortedValues(unique)) out.add(value);
  return brandSet(out);
}

export function setEmpty<T>(): Set<T> {
  return brandSet(new Set<T>());
}

export function setOf<T>(values: Iterable<T>): Set<T> {
  return sortedSet(values);
}

export function setLen<T>(value: Set<T> | LSet<T>): bigint {
  return value instanceof Set ? BigInt(value.size) : value.len();
}

export function setInsert<T>(value: Set<T>, item: T): Set<T>;
export function setInsert<T>(value: LSet<T>, item: T): LSet<T>;
export function setInsert<T>(
  value: Set<T> | LSet<T>,
  item: T,
): Set<T> | LSet<T> {
  if (value instanceof Set) {
    return sortedSet([...value.values(), item]);
  }
  return value.insert(item);
}

export function setRemove<T>(value: Set<T>, item: T): Set<T>;
export function setRemove<T>(value: LSet<T>, item: T): LSet<T>;
export function setRemove<T>(
  value: Set<T> | LSet<T>,
  item: T,
): Set<T> | LSet<T> {
  if (value instanceof Set) {
    return sortedSet([...value.values()].filter((entry) => !eq(entry, item)));
  }
  return value.remove(item);
}

export function setContains<T>(value: Set<T> | LSet<T>, item: T): boolean {
  return value instanceof Set ? value.has(item) : value.contains(item);
}

export function setUnion<T>(left: Set<T>, right: Set<T> | LSet<T>): Set<T>;
export function setUnion<T>(left: LSet<T>, right: Set<T> | LSet<T>): LSet<T>;
export function setUnion<T>(
  left: Set<T> | LSet<T>,
  right: Set<T> | LSet<T>,
): Set<T> | LSet<T> {
  if (left instanceof Set) {
    return sortedSet([
      ...left.values(),
      ...(right instanceof Set ? right.values() : right.items),
    ]);
  }
  if (right instanceof Set) return new LSet([...left.items, ...right.values()]);
  return left.union(right);
}

export function setIntersect<T>(left: Set<T>, right: Set<T> | LSet<T>): Set<T>;
export function setIntersect<T>(left: LSet<T>, right: Set<T> | LSet<T>): LSet<T>;
export function setIntersect<T>(
  left: Set<T> | LSet<T>,
  right: Set<T> | LSet<T>,
): Set<T> | LSet<T> {
  if (left instanceof Set) {
    return sortedSet(
      [...left.values()].filter((item) =>
        right instanceof Set ? right.has(item) : right.contains(item),
      ),
    );
  }
  if (right instanceof Set) {
    return new LSet(left.items.filter((item) => right.has(item)));
  }
  return left.intersect(right);
}

export function setDifference<T>(left: Set<T>, right: Set<T> | LSet<T>): Set<T>;
export function setDifference<T>(left: LSet<T>, right: Set<T> | LSet<T>): LSet<T>;
export function setDifference<T>(
  left: Set<T> | LSet<T>,
  right: Set<T> | LSet<T>,
): Set<T> | LSet<T> {
  if (left instanceof Set) {
    const excluded = new Set<T>(right instanceof Set ? right.values() : right.items);
    return sortedSet([...left.values()].filter((item) => !excluded.has(item)));
  }
  if (right instanceof Set) {
    return new LSet(left.items.filter((item) => !right.has(item)));
  }
  return left.difference(right);
}

export function setIsSubset<T>(left: Set<T> | LSet<T>, right: Set<T> | LSet<T>): boolean {
  return setItems(left).every((item) => setContains(right, item));
}

export function setIsSuperset<T>(left: Set<T> | LSet<T>, right: Set<T> | LSet<T>): boolean {
  return setIsSubset(right, left);
}

export function setSymmetricDifference<T>(left: Set<T>, right: Set<T> | LSet<T>): Set<T>;
export function setSymmetricDifference<T>(left: LSet<T>, right: Set<T> | LSet<T>): LSet<T>;
export function setSymmetricDifference<T>(
  left: Set<T> | LSet<T>,
  right: Set<T> | LSet<T>,
): Set<T> | LSet<T> {
  if (left instanceof Set) {
    const rightHas = (item: T) => (right instanceof Set ? right.has(item) : right.contains(item));
    const out = new Set<T>();
    for (const item of left.values()) if (!rightHas(item)) out.add(item);
    const rightItems = right instanceof Set ? [...right.values()] : right.items;
    for (const item of rightItems) if (!left.has(item)) out.add(item);
    return sortedSet(out);
  }
  const rightItems = right instanceof Set ? [...right.values()] : right.items;
  const leftOnly = left.items.filter((item) => !setContains(right, item));
  const rightOnly = rightItems.filter((item) => !left.contains(item));
  return new LSet([...leftOnly, ...rightOnly]);
}

export function setItems<T>(value: Set<T> | LSet<T>): readonly T[] {
  if (value instanceof Set) return list(sortedValues(value));
  return list(value.items);
}

export function setCopy<T>(value: Set<T>, copy: (item: T) => T): Set<T>;
export function setCopy<T>(value: LSet<T>, copy: (item: T) => T): LSet<T>;
export function setCopy<T>(
  value: Set<T> | LSet<T>,
  copy: (item: T) => T,
): Set<T> | LSet<T> {
  if (value instanceof Set) {
    return sortedSet([...value.values()].map(copy));
  }
  return new LSet(value.items.map(copy));
}
