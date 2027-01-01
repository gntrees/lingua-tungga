// Lingua Tungga runtime (result domain).
import { disp, order } from "./core";
import type { Res, VariantMeta } from "./core";

// --- Result ----------------------------------------------------------------
const resDisplay = (value: any): string =>
  value.tag === "ok" ? `Ok(${disp(value.values[0])})` : `Err(${disp(value.values[0])})`;

const resMeta: VariantMeta = { order: 0, brand: "result::Result", display: resDisplay };
const errMeta: VariantMeta = { order: 1, brand: "result::Result", display: resDisplay };

export function Ok<T, E>(value: T): Res<T, E> {
  return {
    tag: "ok",
    values: [value],
    __lt_meta: resMeta,
    toString(): string {
      return disp(this);
    },
  };
}

export function Err<T, E>(value: E): Res<T, E> {
  return {
    tag: "err",
    values: [value],
    __lt_meta: errMeta,
    toString(): string {
      return disp(this);
    },
  };
}

export const resIsOk = <T, E>(value: Res<T, E>): boolean => value.tag === "ok";
export const resIsErr = <T, E>(value: Res<T, E>): boolean => value.tag === "err";

export function resUnwrap<T, E>(value: Res<T, E>): T {
  if (value.tag === "err") throw new Error(`unwrap on Err(${disp(value.values[0])})`);
  return value.values[0];
}

export function resUnwrapOr<T, E>(value: Res<T, E>, fallback: T): T {
  return value.tag === "ok" ? value.values[0] : fallback;
}

export function resMap<T, U, E>(value: Res<T, E>, f: (value: T) => U): Res<U, E> {
  return value.tag === "ok" ? Ok<U, E>(f(value.values[0])) : Err<U, E>(value.values[0]);
}

export function resMapErr<T, E, F>(value: Res<T, E>, f: (value: E) => F): Res<T, F> {
  return value.tag === "ok" ? Ok<T, F>(value.values[0]) : Err<T, F>(f(value.values[0]));
}

export function resAndThen<T, U, E>(value: Res<T, E>, f: (value: T) => Res<U, E>): Res<U, E> {
  return value.tag === "ok" ? f(value.values[0]) : Err<U, E>(value.values[0]);
}

export function resCopy<T, E>(
  value: Res<T, E>,
  copyOk: (value: T) => T,
  copyErr: (value: E) => E,
): Res<T, E> {
  return value.tag === "ok"
    ? Ok<T, E>(copyOk(value.values[0]))
    : Err<T, E>(copyErr(value.values[0]));
}


export function resOrElse<T, E, F>(value: Res<T, E>, f: (value: E) => Res<T, F>): Res<T, F> {
  return value.tag === "ok" ? Ok<T, F>(value.values[0]) : f(value.values[0]);
}

export function resUnwrapOrElse<T, E>(value: Res<T, E>, f: (value: E) => T): T {
  return value.tag === "ok" ? value.values[0] : f(value.values[0]);
}
