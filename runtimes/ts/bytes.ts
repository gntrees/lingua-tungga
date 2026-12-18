// Lingua Tungga runtime (bytes domain).
import { Opt } from "./core";
import { None, Some } from "./option";

export function bytesEmpty(): Uint8Array {
  return new Uint8Array();
}

export function bytesCopy(value: Uint8Array): Uint8Array {
  return new Uint8Array(value);
}

export function bytesFromStr(value: string): Uint8Array {
  return new TextEncoder().encode(value);
}

export function bytesToStr(value: Uint8Array): Opt<string> {
  if (value.includes(0)) return None<string>();
  try {
    const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
    return Some(decoder.decode(value));
  } catch {
    return None<string>();
  }
}

export function bytesLen(value: Uint8Array): bigint {
  return BigInt(value.length);
}

export function bytesGet(value: Uint8Array, index: bigint): Opt<bigint> {
  if (index < 0n || index >= BigInt(value.length)) return None<bigint>();
  return Some(BigInt(value[Number(index)]));
}

export function bytesSlice(value: Uint8Array, start: bigint, end: bigint): Uint8Array {
  const length = BigInt(value.length);
  let from = start < 0n ? start + length : start;
  let to = end < 0n ? end + length : end;
  if (from < 0n) from = 0n;
  if (from > length) from = length;
  if (to > length) to = length;
  if (to < 0n) to = 0n;
  if (from > to) from = to;
  return value.slice(Number(from), Number(to));
}

export function bytesConcat(a: Uint8Array, b: Uint8Array): Uint8Array {
  const out = new Uint8Array(a.length + b.length);
  out.set(a, 0);
  out.set(b, a.length);
  return out;
}
