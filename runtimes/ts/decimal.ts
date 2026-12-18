// Lingua Tungga runtime (decimal domain).
import { Opt, Res } from "./core";
import { Err, Ok } from "./result";
import { None, Some } from "./option";
import { NumError, Rounding } from "./num";

const MAX_SCALE = 28;
const MIN_I128 = -(1n << 127n);
const MAX_I128 = (1n << 127n) - 1n;
const MIN_I64 = -(1n << 63n);
const MAX_I64 = (1n << 63n) - 1n;

function pow10(exponent: number): bigint {
  return 10n ** BigInt(exponent);
}

function absBigInt(value: bigint): bigint {
  return value < 0n ? -value : value;
}

function fitsI128(value: bigint): boolean {
  return value >= MIN_I128 && value <= MAX_I128;
}

function validScale(scale: number): boolean {
  return Number.isInteger(scale) && scale >= 0 && scale <= MAX_SCALE;
}

function scaleNumber(scale: bigint | number): number | null {
  if (typeof scale === "bigint") {
    if (scale < 0n || scale > BigInt(MAX_SCALE)) return null;
    return Number(scale);
  }
  return validScale(scale) ? scale : null;
}

function gcd(a: bigint, b: bigint): bigint {
  let left = absBigInt(a);
  let right = absBigInt(b);
  while (right !== 0n) {
    const remainder = left % right;
    left = right;
    right = remainder;
  }
  return left;
}

function decimalOk(value: Decimal): Res<Decimal, NumError> {
  return Ok<Decimal, NumError>(value);
}

function decimalErr(error: NumError): Res<Decimal, NumError> {
  return Err<Decimal, NumError>(error);
}

export function isDecimal(value: unknown): value is Decimal {
  return value instanceof Decimal;
}

export class Decimal {
  readonly coef: bigint;
  readonly scale: number;

  constructor(coef: bigint, scale: number) {
    if (!Number.isInteger(scale) || scale < 0 || scale > MAX_SCALE) {
      throw new RangeError(`Decimal scale out of range: ${scale}`);
    }
    if (coef < MIN_I128 || coef > MAX_I128) {
      throw new RangeError("Decimal coefficient out of range");
    }
    this.coef = coef;
    this.scale = scale;
    Object.freeze(this);
  }

  __lt_to_string(): string {
    const negative = this.coef < 0n;
    const digits = (negative ? -this.coef : this.coef).toString();
    if (this.scale === 0) return negative ? `-${digits}` : digits;
    const padded =
      digits.length <= this.scale ? digits.padStart(this.scale + 1, "0") : digits;
    const split = padded.length - this.scale;
    const whole = padded.slice(0, split);
    const fraction = padded.slice(split);
    return `${negative ? "-" : ""}${whole}.${fraction}`;
  }

  toString(): string {
    return this.__lt_to_string();
  }

  __lt_eq(other: unknown): boolean {
    if (!isDecimal(other)) return false;
    return this.__lt_cmp(other) === 0;
  }

  __lt_cmp(other: unknown): number {
    if (!isDecimal(other)) return 0;
    if (this.scale === other.scale) {
      return this.coef < other.coef ? -1 : this.coef > other.coef ? 1 : 0;
    }
    let left = this.coef;
    let right = other.coef;
    if (this.scale < other.scale) {
      left *= pow10(other.scale - this.scale);
    } else {
      right *= pow10(this.scale - other.scale);
    }
    return left < right ? -1 : left > right ? 1 : 0;
  }
}

export function decimalFromInt(value: bigint): Decimal {
  return new Decimal(value, 0);
}

export function decimalToInt(d: Decimal): Opt<bigint> {
  const factor = pow10(d.scale);
  if (d.coef % factor !== 0n) return None<bigint>();
  const value = d.coef / factor;
  if (value < MIN_I64 || value > MAX_I64) return None<bigint>();
  return Some<bigint>(value);
}

export function decimalScale(d: Decimal): bigint {
  return BigInt(d.scale);
}

export function decimalAdd(a: Decimal, b: Decimal): Res<Decimal, NumError> {
  const scale = Math.max(a.scale, b.scale);
  const left = a.coef * pow10(scale - a.scale);
  const right = b.coef * pow10(scale - b.scale);
  const sum = left + right;
  if (!fitsI128(sum)) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(sum, scale));
}

export function decimalSub(a: Decimal, b: Decimal): Res<Decimal, NumError> {
  const scale = Math.max(a.scale, b.scale);
  const left = a.coef * pow10(scale - a.scale);
  const right = b.coef * pow10(scale - b.scale);
  const difference = left - right;
  if (!fitsI128(difference)) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(difference, scale));
}

export function decimalMul(a: Decimal, b: Decimal): Res<Decimal, NumError> {
  const scale = a.scale + b.scale;
  if (scale > MAX_SCALE) return decimalErr(NumError.ScaleOverflow);
  const product = a.coef * b.coef;
  if (!fitsI128(product)) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(product, scale));
}

export function decimalDiv(a: Decimal, b: Decimal): Res<Decimal, NumError> {
  if (b.coef === 0n) return decimalErr(NumError.DivisionByZero);
  const baseScale = Math.max(a.scale, b.scale);
  if (a.coef === 0n) return decimalOk(new Decimal(0n, baseScale));

  let numerator = a.coef * pow10(baseScale - a.scale);
  let denominator = b.coef * pow10(baseScale - b.scale);
  if (denominator < 0n) {
    numerator = -numerator;
    denominator = -denominator;
  }

  const divisor = gcd(numerator, denominator);
  numerator /= divisor;
  denominator /= divisor;

  let rest = denominator;
  let twos = 0;
  let fives = 0;
  while (rest % 2n === 0n) {
    rest /= 2n;
    twos += 1;
  }
  while (rest % 5n === 0n) {
    rest /= 5n;
    fives += 1;
  }
  if (rest !== 1n) return decimalErr(NumError.NonTerminating);

  const required = Math.max(twos, fives);
  const scale = Math.max(baseScale, required);
  if (scale > MAX_SCALE) return decimalErr(NumError.ScaleOverflow);

  const coefficient = (numerator * pow10(scale)) / denominator;
  if (!fitsI128(coefficient)) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(coefficient, scale));
}

export function decimalRem(a: Decimal, b: Decimal): Res<Decimal, NumError> {
  if (b.coef === 0n) return decimalErr(NumError.DivisionByZero);
  const scale = Math.max(a.scale, b.scale);
  const left = a.coef * pow10(scale - a.scale);
  const right = b.coef * pow10(scale - b.scale);
  if (!fitsI128(left) || !fitsI128(right)) return decimalErr(NumError.Overflow);
  const remainder = left % right;
  return decimalOk(new Decimal(remainder, scale));
}

export function decimalNeg(a: Decimal): Res<Decimal, NumError> {
  if (a.coef === MIN_I128) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(-a.coef, a.scale));
}

export function decimalAbs(a: Decimal): Res<Decimal, NumError> {
  if (a.coef === MIN_I128) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(absBigInt(a.coef), a.scale));
}

function roundQuotient(numerator: bigint, denominator: bigint, mode: Rounding): bigint {
  let num = numerator;
  let den = denominator;
  if (den < 0n) {
    num = -num;
    den = -den;
  }
  const quotient = num / den;
  const remainder = num % den;
  if (remainder === 0n) return quotient;
  const negative = num < 0n;
  const twice = absBigInt(remainder) * 2n;
  const away = negative ? -1n : 1n;

  switch (mode.tag) {
    case "Trunc":
      return quotient;
    case "Floor":
      return negative ? quotient - 1n : quotient;
    case "Ceil":
      return negative ? quotient : quotient + 1n;
    case "HalfUp":
      return twice >= den ? quotient + away : quotient;
    case "HalfEven":
      if (twice > den) return quotient + away;
      if (twice < den) return quotient;
      return quotient % 2n === 0n ? quotient : quotient + away;
    default:
      return quotient;
  }
}

function roundScaled(
  numerator: bigint,
  denominator: bigint,
  scale: number,
  mode: Rounding,
): bigint {
  return roundQuotient(numerator * pow10(scale), denominator, mode);
}

function roundedDecimal(coefficient: bigint, scale: number): Res<Decimal, NumError> {
  if (!fitsI128(coefficient)) return decimalErr(NumError.Overflow);
  return decimalOk(new Decimal(coefficient, scale));
}

export function decimalRound(
  d: Decimal,
  scale: bigint | number,
  mode: Rounding,
): Res<Decimal, NumError> {
  const target = scaleNumber(scale);
  if (target === null) return decimalErr(NumError.InvalidScale);
  const coefficient = roundScaled(d.coef, pow10(d.scale), target, mode);
  return roundedDecimal(coefficient, target);
}

export function decimalAddRound(
  a: Decimal,
  b: Decimal,
  scale: bigint | number,
  mode: Rounding,
): Res<Decimal, NumError> {
  const target = scaleNumber(scale);
  if (target === null) return decimalErr(NumError.InvalidScale);
  const baseScale = Math.max(a.scale, b.scale);
  const left = a.coef * pow10(baseScale - a.scale);
  const right = b.coef * pow10(baseScale - b.scale);
  const coefficient = roundScaled(left + right, pow10(baseScale), target, mode);
  return roundedDecimal(coefficient, target);
}

export function decimalSubRound(
  a: Decimal,
  b: Decimal,
  scale: bigint | number,
  mode: Rounding,
): Res<Decimal, NumError> {
  const target = scaleNumber(scale);
  if (target === null) return decimalErr(NumError.InvalidScale);
  const baseScale = Math.max(a.scale, b.scale);
  const left = a.coef * pow10(baseScale - a.scale);
  const right = b.coef * pow10(baseScale - b.scale);
  const coefficient = roundScaled(left - right, pow10(baseScale), target, mode);
  return roundedDecimal(coefficient, target);
}

export function decimalMulRound(
  a: Decimal,
  b: Decimal,
  scale: bigint | number,
  mode: Rounding,
): Res<Decimal, NumError> {
  const target = scaleNumber(scale);
  if (target === null) return decimalErr(NumError.InvalidScale);
  const coefficient = roundScaled(
    a.coef * b.coef,
    pow10(a.scale + b.scale),
    target,
    mode,
  );
  return roundedDecimal(coefficient, target);
}

export function decimalDivRound(
  a: Decimal,
  b: Decimal,
  scale: bigint | number,
  mode: Rounding,
): Res<Decimal, NumError> {
  const target = scaleNumber(scale);
  if (target === null) return decimalErr(NumError.InvalidScale);
  if (b.coef === 0n) return decimalErr(NumError.DivisionByZero);
  const coefficient = roundScaled(
    a.coef * pow10(b.scale),
    b.coef * pow10(a.scale),
    target,
    mode,
  );
  return roundedDecimal(coefficient, target);
}

export function decimalParse(text: string): Opt<Decimal> {
  const match = /^([+-]?)(\d+)(?:\.(\d+))?(?:[eE]([+-]?)(\d+))?$/.exec(text);
  if (match === null) return None<Decimal>();

  const sign = match[1] === "-" ? -1n : 1n;
  const integerPart = match[2];
  const fractionPart = match[3] ?? "";
  const exponentSign = match[4] === "-" ? -1n : 1n;
  const exponentDigits = match[5];
  const exponent = exponentDigits === undefined ? 0n : exponentSign * BigInt(exponentDigits);
  let scaleValue = BigInt(fractionPart.length) - exponent;
  let digits = (integerPart + fractionPart).replace(/^0+/, "");

  if (digits === "") {
    if (scaleValue > BigInt(MAX_SCALE)) return Some<Decimal>(new Decimal(0n, MAX_SCALE));
    if (scaleValue < 0n) return Some<Decimal>(new Decimal(0n, 0));
    return Some<Decimal>(new Decimal(0n, Number(scaleValue)));
  }

  if (scaleValue > BigInt(MAX_SCALE)) {
    const excess = scaleValue - BigInt(MAX_SCALE);
    let trailing = 0;
    for (let index = digits.length - 1; index >= 0 && digits[index] === "0"; index -= 1) {
      trailing += 1;
    }
    if (BigInt(trailing) < excess) return None<Decimal>();
    digits = digits.slice(0, digits.length - Number(excess));
    scaleValue = BigInt(MAX_SCALE);
  }

  let scale: number;
  let coefficient: bigint;
  if (scaleValue < 0n) {
    const shift = -scaleValue;
    if (shift > 39n) return None<Decimal>();
    if (BigInt(digits.length) + shift > 39n) return None<Decimal>();
    coefficient = BigInt(`${digits}${"0".repeat(Number(shift))}`);
    scale = 0;
  } else {
    coefficient = BigInt(digits);
    scale = Number(scaleValue);
  }

  if (sign < 0n) coefficient = -coefficient;
  if (!fitsI128(coefficient)) return None<Decimal>();
  return Some<Decimal>(new Decimal(coefficient, scale));
}

export function decimalParseRaw(text: string): Decimal | null {
  const parsed = decimalParse(text);
  return parsed.tag === "some" ? parsed.values[0] : null;
}

export function decimalJsonString(d: Decimal): string {
  if (d.scale > 0) return d.__lt_to_string();
  return `${d.coef.toString()}e0`;
}


export function validateDecimal(value: unknown): void {
  if (!(value instanceof Decimal)) throw new RangeError("invalid Decimal");
  if (!validScale(value.scale) || !fitsI128(value.coef)) {
    throw new RangeError("invalid Decimal");
  }
}
