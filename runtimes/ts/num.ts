// Lingua Tungga runtime (num domain).
import { Res, VariantMeta } from "./core";
import { Err, Ok } from "./result";

type NullaryVariant<Tag extends string> = {
  readonly tag: Tag;
  readonly values: readonly [];
  readonly __lt_meta: VariantMeta;
  toString(): string;
};

const EMPTY_VALUES: readonly [] = Object.freeze([] as []) as readonly [];

const numErrorDisplay = (value: any): string => `NumError.${value.tag}`;
const roundingDisplay = (value: any): string => `Rounding.${value.tag}`;

const divisionByZeroMeta: VariantMeta = { order: 0, display: numErrorDisplay };
const overflowMeta: VariantMeta = { order: 1, display: numErrorDisplay };
const scaleOverflowMeta: VariantMeta = { order: 2, display: numErrorDisplay };
const nonTerminatingMeta: VariantMeta = { order: 3, display: numErrorDisplay };
const invalidScaleMeta: VariantMeta = { order: 4, display: numErrorDisplay };

const halfEvenMeta: VariantMeta = { order: 0, display: roundingDisplay };
const halfUpMeta: VariantMeta = { order: 1, display: roundingDisplay };
const truncMeta: VariantMeta = { order: 2, display: roundingDisplay };
const floorMeta: VariantMeta = { order: 3, display: roundingDisplay };
const ceilMeta: VariantMeta = { order: 4, display: roundingDisplay };

function nullaryVariant<Tag extends string>(tag: Tag, meta: VariantMeta): NullaryVariant<Tag> {
  const value = {
    tag,
    values: EMPTY_VALUES,
    __lt_meta: meta,
    toString(): string {
      return meta.display(this);
    },
  };
  return Object.freeze(value) as NullaryVariant<Tag>;
}

export type NumError =
  | NullaryVariant<"DivisionByZero">
  | NullaryVariant<"Overflow">
  | NullaryVariant<"ScaleOverflow">
  | NullaryVariant<"NonTerminating">
  | NullaryVariant<"InvalidScale">;

export const NumError = {
  DivisionByZero: nullaryVariant("DivisionByZero", divisionByZeroMeta),
  Overflow: nullaryVariant("Overflow", overflowMeta),
  ScaleOverflow: nullaryVariant("ScaleOverflow", scaleOverflowMeta),
  NonTerminating: nullaryVariant("NonTerminating", nonTerminatingMeta),
  InvalidScale: nullaryVariant("InvalidScale", invalidScaleMeta),
} as const;

export type Rounding =
  | NullaryVariant<"HalfEven">
  | NullaryVariant<"HalfUp">
  | NullaryVariant<"Trunc">
  | NullaryVariant<"Floor">
  | NullaryVariant<"Ceil">;

export const Rounding = {
  HalfEven: nullaryVariant("HalfEven", halfEvenMeta),
  HalfUp: nullaryVariant("HalfUp", halfUpMeta),
  Trunc: nullaryVariant("Trunc", truncMeta),
  Floor: nullaryVariant("Floor", floorMeta),
  Ceil: nullaryVariant("Ceil", ceilMeta),
} as const;

// --- Checked Int arithmetic -------------------------------------------------


const MIN_I64 = -(1n << 63n);
const MAX_I64 = (1n << 63n) - 1n;

const intResult = (value: bigint): Res<bigint, NumError> =>
  value >= MIN_I64 && value <= MAX_I64
    ? Ok<bigint, NumError>(value)
    : Err<bigint, NumError>(NumError.Overflow);

const truncDiv = (a: bigint, b: bigint): bigint => a / b;

export const intAdd = (a: bigint, b: bigint): Res<bigint, NumError> => intResult(a + b);
export const intSub = (a: bigint, b: bigint): Res<bigint, NumError> => intResult(a - b);
export const intMul = (a: bigint, b: bigint): Res<bigint, NumError> => intResult(a * b);

export const intDiv = (a: bigint, b: bigint): Res<bigint, NumError> => {
  if (b === 0n) return Err<bigint, NumError>(NumError.DivisionByZero);
  if (a === MIN_I64 && b === -1n) return Err<bigint, NumError>(NumError.Overflow);
  return Ok<bigint, NumError>(truncDiv(a, b));
};

export const intRem = (a: bigint, b: bigint): Res<bigint, NumError> => {
  if (b === 0n) return Err<bigint, NumError>(NumError.DivisionByZero);
  if (a === MIN_I64 && b === -1n) return Ok<bigint, NumError>(0n);
  return Ok<bigint, NumError>(a - truncDiv(a, b) * b);
};

export const intNeg = (a: bigint): Res<bigint, NumError> => {
  if (a === MIN_I64) return Err<bigint, NumError>(NumError.Overflow);
  return Ok<bigint, NumError>(-a);
};
