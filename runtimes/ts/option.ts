// Lingua Tungga runtime (option domain).
import { disp, order } from "./core";
import type { Opt, Res, VariantMeta } from "./core";
import { Err, Ok } from "./result";

// --- Option ----------------------------------------------------------------
const noneDisplay = (value: any): string =>
  value.tag === "none" ? "None" : `Some(${disp(value.values[0])})`;
const noneMeta: VariantMeta = { order: 0, brand: "option::Option", display: noneDisplay };
const someMeta: VariantMeta = { order: 1, brand: "option::Option", display: noneDisplay };

const noneValue: Opt<never> = {
  tag: "none",
  values: [],
  __lt_meta: noneMeta,
  toString(): string {
    return disp(this);
  },
};

export function Some<T>(value: T): Opt<T> {
  return {
    tag: "some",
    values: [value],
    __lt_meta: someMeta,
    toString(): string {
      return disp(this);
    },
  };
}

export function None<T>(): Opt<T> {
  return noneValue as Opt<T>;
}

export function arrayGet<T>(items: readonly T[], index: bigint): Opt<T> {
  const position = Number(index);
  if (position < 0 || position >= items.length) return None<T>();
  return Some(items[position]);
}

export const optIsSome = <T>(value: Opt<T>): boolean => value.tag === "some";
export const optIsNone = <T>(value: Opt<T>): boolean => value.tag === "none";

export function optUnwrap<T>(value: Opt<T>): T {
  if (value.tag === "none") throw new Error("unwrap on None");
  return value.values[0];
}

export function optUnwrapOr<T>(value: Opt<T>, fallback: T): T {
  return value.tag === "some" ? value.values[0] : fallback;
}

export function optMap<T, U>(value: Opt<T>, f: (value: T) => U): Opt<U> {
  return value.tag === "some" ? Some(f(value.values[0])) : None<U>();
}

export function optAndThen<T, U>(value: Opt<T>, f: (value: T) => Opt<U>): Opt<U> {
  return value.tag === "some" ? f(value.values[0]) : None<U>();
}

export function optCopy<T>(value: Opt<T>, copy: (value: T) => T): Opt<T> {
  return value.tag === "some" ? Some(copy(value.values[0])) : None<T>();
}

export function optOkOr<T, E>(value: Opt<T>, err: E): Res<T, E> {
  return value.tag === "some" ? Ok<T, E>(value.values[0]) : Err<T, E>(err);
}

export function optFilter<T>(value: Opt<T>, f: (value: T) => boolean): Opt<T> {
  return value.tag === "some" && f(value.values[0]) ? value : None<T>();
}

export function optOrElse<T>(value: Opt<T>, f: () => Opt<T>): Opt<T> {
  return value.tag === "some" ? value : f();
}
