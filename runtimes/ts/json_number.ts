// Lingua Tungga runtime (JsonNumber domain).
import type { Opt } from "./core";
import { None, Some } from "./option";

export type JsonNumber = string & { readonly __lt_json_number: unique symbol };

const JSON_NUMBER_RE = /^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?$/;

export function jsonNumberValid(text: string): boolean {
  return typeof text === "string" && JSON_NUMBER_RE.test(text);
}

export function jsonNumberParse(text: string): Opt<JsonNumber> {
  if (!jsonNumberValid(text)) return None<JsonNumber>();
  return Some<JsonNumber>(text as JsonNumber);
}

export function jsonNumberDisplay(value: JsonNumber): string {
  return String(value);
}

export function jsonNumberEq(a: JsonNumber, b: JsonNumber): boolean {
  return a === b;
}

export function jsonNumberCmp(a: JsonNumber, b: JsonNumber): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

export function validateJsonNumber(value: unknown): void {
  if (typeof value !== "string" || !JSON_NUMBER_RE.test(value)) {
    throw new RangeError("invalid JsonNumber");
  }
}
