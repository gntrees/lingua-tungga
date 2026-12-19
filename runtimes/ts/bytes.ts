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


export function bytesGetEndianSmall(
  value: Uint8Array,
  offset: bigint,
  bits: number,
  signed: boolean,
  little: boolean,
): Opt<number> {
  const width = bits / 8;
  if (offset < 0n || offset + BigInt(width) > BigInt(value.length)) return None<number>();
  const start = Number(offset);
  let acc = 0n;
  if (little) {
    for (let index = 0; index < width; index += 1) {
      acc |= BigInt(value[start + index]) << BigInt(8 * index);
    }
  } else {
    for (let index = 0; index < width; index += 1) {
      acc = (acc << 8n) | BigInt(value[start + index]);
    }
  }
  if (signed && acc >= 1n << BigInt(bits - 1)) acc -= 1n << BigInt(bits);
  return Some(Number(acc));
}

export function bytesGetEndianBig(
  value: Uint8Array,
  offset: bigint,
  bits: number,
  signed: boolean,
  little: boolean,
): Opt<bigint> {
  const width = bits / 8;
  if (offset < 0n || offset + BigInt(width) > BigInt(value.length)) return None<bigint>();
  const start = Number(offset);
  let acc = 0n;
  if (little) {
    for (let index = 0; index < width; index += 1) {
      acc |= BigInt(value[start + index]) << BigInt(8 * index);
    }
  } else {
    for (let index = 0; index < width; index += 1) {
      acc = (acc << 8n) | BigInt(value[start + index]);
    }
  }
  if (signed && acc >= 1n << BigInt(bits - 1)) acc -= 1n << BigInt(bits);
  return Some(acc);
}

export function bytesPutEndian(
  value: Uint8Array,
  offset: bigint,
  item: number | bigint,
  bits: number,
  signed: boolean,
  little: boolean,
): Opt<Uint8Array> {
  void signed;
  const width = bits / 8;
  if (offset < 0n || offset + BigInt(width) > BigInt(value.length)) return None<Uint8Array>();
  const start = Number(offset);
  const out = value.slice();
  let raw = BigInt(item) & ((1n << BigInt(bits)) - 1n);
  for (let index = 0; index < width; index += 1) {
    const byte = Number(raw & 0xffn);
    raw >>= 8n;
    const pos = little ? start + index : start + width - 1 - index;
    out[pos] = byte;
  }
  return Some(out);
}
