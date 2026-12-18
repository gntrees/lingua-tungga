// Lingua Tungga runtime (num domain).
import { VariantMeta } from "./core";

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
