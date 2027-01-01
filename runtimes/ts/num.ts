// Lingua Tungga runtime (num domain).
import type { Opt, Res, VariantMeta } from "./core";
import { None, Some } from "./option";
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

const divisionByZeroMeta: VariantMeta = { order: 0, brand: "num::NumError", display: numErrorDisplay };
const overflowMeta: VariantMeta = { order: 1, brand: "num::NumError", display: numErrorDisplay };
const scaleOverflowMeta: VariantMeta = { order: 2, brand: "num::NumError", display: numErrorDisplay };
const nonTerminatingMeta: VariantMeta = { order: 3, brand: "num::NumError", display: numErrorDisplay };

const halfEvenMeta: VariantMeta = { order: 0, brand: "num::Rounding", display: roundingDisplay };
const halfUpMeta: VariantMeta = { order: 1, brand: "num::Rounding", display: roundingDisplay };
const truncMeta: VariantMeta = { order: 2, brand: "num::Rounding", display: roundingDisplay };
const floorMeta: VariantMeta = { order: 3, brand: "num::Rounding", display: roundingDisplay };
const ceilMeta: VariantMeta = { order: 4, brand: "num::Rounding", display: roundingDisplay };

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
  | NullaryVariant<"NonTerminating">;

export const NumError = {
  DivisionByZero: nullaryVariant("DivisionByZero", divisionByZeroMeta),
  Overflow: nullaryVariant("Overflow", overflowMeta),
  ScaleOverflow: nullaryVariant("ScaleOverflow", scaleOverflowMeta),
  NonTerminating: nullaryVariant("NonTerminating", nonTerminatingMeta),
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


// --- Fixed-width integer helpers -------------------------------------------

type FixedResult<T> = Res<T, NumError>;

const fixedBounds = (bits: number, signed: boolean): [bigint, bigint] => {
  const width = BigInt(bits);
  if (signed) return [-(1n << (width - 1n)), (1n << (width - 1n)) - 1n];
  return [0n, (1n << width) - 1n];
};

const fixedNormalize = (value: bigint, bits: number, signed: boolean): bigint => {
  const width = BigInt(bits);
  const mod = 1n << width;
  let out = ((value % mod) + mod) % mod;
  if (signed && out >= 1n << (width - 1n)) out -= mod;
  return out;
};

const fixedChecked = (value: bigint, bits: number, signed: boolean): Res<bigint, NumError> => {
  const [low, high] = fixedBounds(bits, signed);
  if (value >= low && value <= high) return Ok<bigint, NumError>(value);
  return Err<bigint, NumError>(NumError.Overflow);
};

const fixedSmall = (value: Res<bigint, NumError>): Res<number, NumError> =>
  value.tag === "ok"
    ? Ok<number, NumError>(Number(value.values[0]))
    : Err<number, NumError>(value.values[0]);

const fixedAddRaw = (a: bigint, b: bigint, bits: number, signed: boolean) =>
  fixedChecked(a + b, bits, signed);
const fixedSubRaw = (a: bigint, b: bigint, bits: number, signed: boolean) =>
  fixedChecked(a - b, bits, signed);
const fixedMulRaw = (a: bigint, b: bigint, bits: number, signed: boolean) =>
  fixedChecked(a * b, bits, signed);
const fixedDivRaw = (a: bigint, b: bigint, bits: number, signed: boolean): Res<bigint, NumError> => {
  if (b === 0n) return Err<bigint, NumError>(NumError.DivisionByZero);
  if (signed) {
    const [low] = fixedBounds(bits, true);
    if (a === low && b === -1n) return Err<bigint, NumError>(NumError.Overflow);
  }
  return Ok<bigint, NumError>(a / b);
};
const fixedRemRaw = (a: bigint, b: bigint, bits: number, signed: boolean): Res<bigint, NumError> => {
  if (b === 0n) return Err<bigint, NumError>(NumError.DivisionByZero);
  if (signed) {
    const [low] = fixedBounds(bits, true);
    if (a === low && b === -1n) return Ok<bigint, NumError>(0n);
  }
  return Ok<bigint, NumError>(a % b);
};
const fixedAbsRaw = (a: bigint, bits: number, signed: boolean): Res<bigint, NumError> => {
  if (!signed) return Ok<bigint, NumError>(a);
  return fixedChecked(a < 0n ? -a : a, bits, signed);
};

const fixedNegRaw = (a: bigint, bits: number, signed: boolean): Res<bigint, NumError> => {
  if (!signed) return a === 0n ? Ok<bigint, NumError>(0n) : Err<bigint, NumError>(NumError.Overflow);
  return fixedChecked(-a, bits, signed);
};

export const fixedAddSmall = (bits: number, signed: boolean, a: number, b: number): FixedResult<number> => fixedSmall(fixedAddRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedSubSmall = (bits: number, signed: boolean, a: number, b: number): FixedResult<number> => fixedSmall(fixedSubRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedMulSmall = (bits: number, signed: boolean, a: number, b: number): FixedResult<number> => fixedSmall(fixedMulRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedDivSmall = (bits: number, signed: boolean, a: number, b: number): FixedResult<number> => fixedSmall(fixedDivRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedRemSmall = (bits: number, signed: boolean, a: number, b: number): FixedResult<number> => fixedSmall(fixedRemRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedNegSmall = (bits: number, signed: boolean, a: number): FixedResult<number> => fixedSmall(fixedNegRaw(BigInt(a), bits, signed));
export const fixedAbsSmall = (bits: number, signed: boolean, a: number): FixedResult<number> => fixedSmall(fixedAbsRaw(BigInt(a), bits, signed));

export const fixedAddBig = (bits: number, signed: boolean, a: bigint, b: bigint): FixedResult<bigint> => fixedAddRaw(a, b, bits, signed);
export const fixedSubBig = (bits: number, signed: boolean, a: bigint, b: bigint): FixedResult<bigint> => fixedSubRaw(a, b, bits, signed);
export const fixedMulBig = (bits: number, signed: boolean, a: bigint, b: bigint): FixedResult<bigint> => fixedMulRaw(a, b, bits, signed);
export const fixedDivBig = (bits: number, signed: boolean, a: bigint, b: bigint): FixedResult<bigint> => fixedDivRaw(a, b, bits, signed);
export const fixedRemBig = (bits: number, signed: boolean, a: bigint, b: bigint): FixedResult<bigint> => fixedRemRaw(a, b, bits, signed);
export const fixedNegBig = (bits: number, signed: boolean, a: bigint): FixedResult<bigint> => fixedNegRaw(a, bits, signed);
export const fixedAbsBig = (bits: number, signed: boolean, a: bigint): FixedResult<bigint> => fixedAbsRaw(a, bits, signed);

const bitAndRaw = (a: bigint, b: bigint, bits: number, signed: boolean) => fixedNormalize(a & b, bits, signed);
const bitOrRaw = (a: bigint, b: bigint, bits: number, signed: boolean) => fixedNormalize(a | b, bits, signed);
const bitXorRaw = (a: bigint, b: bigint, bits: number, signed: boolean) => fixedNormalize(a ^ b, bits, signed);
const bitNotRaw = (a: bigint, bits: number, signed: boolean) => fixedNormalize(~a, bits, signed);
const shlRaw = (a: bigint, count: bigint, bits: number, signed: boolean) => {
  const shift = BigInt(Number(count % BigInt(bits)));
  return fixedNormalize(a << shift, bits, signed);
};
const shrRaw = (a: bigint, count: bigint, bits: number, signed: boolean) => {
  const shift = BigInt(Number(count % BigInt(bits)));
  if (signed) return fixedNormalize(a >> shift, bits, signed);
  const mod = 1n << BigInt(bits);
  return fixedNormalize((((a % mod) + mod) % mod) >> shift, bits, false);
};

export const fixedBitAndSmall = (bits: number, signed: boolean, a: number, b: number): number => Number(bitAndRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedBitOrSmall = (bits: number, signed: boolean, a: number, b: number): number => Number(bitOrRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedBitXorSmall = (bits: number, signed: boolean, a: number, b: number): number => Number(bitXorRaw(BigInt(a), BigInt(b), bits, signed));
export const fixedBitNotSmall = (bits: number, signed: boolean, a: number): number => Number(bitNotRaw(BigInt(a), bits, signed));
export const fixedShlSmall = (bits: number, signed: boolean, a: number, count: bigint): number => Number(shlRaw(BigInt(a), count, bits, signed));
export const fixedShrSmall = (bits: number, signed: boolean, a: number, count: bigint): number => Number(shrRaw(BigInt(a), count, bits, signed));

export const fixedBitAndBig = (bits: number, signed: boolean, a: bigint, b: bigint): bigint => bitAndRaw(a, b, bits, signed);
export const fixedBitOrBig = (bits: number, signed: boolean, a: bigint, b: bigint): bigint => bitOrRaw(a, b, bits, signed);
export const fixedBitXorBig = (bits: number, signed: boolean, a: bigint, b: bigint): bigint => bitXorRaw(a, b, bits, signed);
export const fixedBitNotBig = (bits: number, signed: boolean, a: bigint): bigint => bitNotRaw(a, bits, signed);
export const fixedShlBig = (bits: number, signed: boolean, a: bigint, count: bigint): bigint => shlRaw(a, count, bits, signed);
export const fixedShrBig = (bits: number, signed: boolean, a: bigint, count: bigint): bigint => shrRaw(a, count, bits, signed);

export const fixedToSmallSmall = (value: number, _fb: number, _fs: boolean, tb: number, ts: boolean): number =>
  Number(fixedNormalize(BigInt(value), tb, ts));
export const fixedToSmallBig = (value: number, _fb: number, _fs: boolean, tb: number, ts: boolean): bigint =>
  fixedNormalize(BigInt(value), tb, ts);
export const fixedToBigSmall = (value: bigint, _fb: number, _fs: boolean, tb: number, ts: boolean): number =>
  Number(fixedNormalize(value, tb, ts));
export const fixedToBigBig = (value: bigint, _fb: number, _fs: boolean, tb: number, ts: boolean): bigint =>
  fixedNormalize(value, tb, ts);

const tryTo = (value: bigint, bits: number, signed: boolean): bigint | null => {
  const [low, high] = fixedBounds(bits, signed);
  return value >= low && value <= high ? value : null;
};

export const fixedTryToSmallSmall = (value: number, _fb: number, _fs: boolean, tb: number, ts: boolean): Opt<number> => {
  const checked = tryTo(BigInt(value), tb, ts);
  return checked === null ? None<number>() : Some(Number(checked));
};
export const fixedTryToSmallBig = (value: number, _fb: number, _fs: boolean, tb: number, ts: boolean): Opt<bigint> => {
  const checked = tryTo(BigInt(value), tb, ts);
  return checked === null ? None<bigint>() : Some(checked);
};
export const fixedTryToBigSmall = (value: bigint, _fb: number, _fs: boolean, tb: number, ts: boolean): Opt<number> => {
  const checked = tryTo(value, tb, ts);
  return checked === null ? None<number>() : Some(Number(checked));
};
export const fixedTryToBigBig = (value: bigint, _fb: number, _fs: boolean, tb: number, ts: boolean): Opt<bigint> => {
  const checked = tryTo(value, tb, ts);
  return checked === null ? None<bigint>() : Some(checked);
};
