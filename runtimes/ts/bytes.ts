// Lingua Tungga runtime (bytes domain).
import type { Opt } from "./core";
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

export function bytesGet(value: Uint8Array, index: bigint): Opt<number> {
  if (index < 0n || index >= BigInt(value.length)) return None<number>();
  return Some(value[Number(index)]);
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


const HEX_DIGITS = "0123456789abcdef";

export function hexEncode(value: Uint8Array): string {
  let out = "";
  for (const byte of value) {
    out += HEX_DIGITS[byte >> 4] + HEX_DIGITS[byte & 0x0f];
  }
  return out;
}

function hexNibble(code: number): number {
  if (code >= 48 && code <= 57) return code - 48;
  if (code >= 97 && code <= 102) return code - 87;
  if (code >= 65 && code <= 70) return code - 55;
  return -1;
}

export function hexDecode(value: string): Opt<Uint8Array> {
  if (value.length % 2 !== 0) return None<Uint8Array>();
  const out = new Uint8Array(value.length / 2);
  for (let index = 0; index < out.length; index += 1) {
    const hi = hexNibble(value.charCodeAt(index * 2));
    const lo = hexNibble(value.charCodeAt(index * 2 + 1));
    if (hi < 0 || lo < 0) return None<Uint8Array>();
    out[index] = (hi << 4) | lo;
  }
  return Some(out);
}

const B64_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

export function base64Encode(value: Uint8Array): string {
  let out = "";
  for (let index = 0; index < value.length; index += 3) {
    const b0 = value[index];
    const has1 = index + 1 < value.length;
    const has2 = index + 2 < value.length;
    const b1 = has1 ? value[index + 1] : 0;
    const b2 = has2 ? value[index + 2] : 0;
    out += B64_ALPHABET[b0 >> 2];
    out += B64_ALPHABET[((b0 & 3) << 4) | (b1 >> 4)];
    out += has1 ? B64_ALPHABET[((b1 & 15) << 2) | (b2 >> 6)] : "=";
    out += has2 ? B64_ALPHABET[b2 & 63] : "=";
  }
  return out;
}

function b64Value(code: number): number {
  if (code >= 65 && code <= 90) return code - 65;
  if (code >= 97 && code <= 122) return code - 71;
  if (code >= 48 && code <= 57) return code + 4;
  if (code === 43) return 62;
  if (code === 47) return 63;
  return -1;
}

export function base64Decode(value: string): Opt<Uint8Array> {
  if (value.length % 4 !== 0) return None<Uint8Array>();
  const out: number[] = [];
  for (let index = 0; index < value.length; index += 4) {
    const last = index + 4 === value.length;
    const c0 = b64Value(value.charCodeAt(index));
    const c1 = b64Value(value.charCodeAt(index + 1));
    const ch2 = value[index + 2];
    const ch3 = value[index + 3];
    const pad2 = ch2 === "=";
    const pad3 = ch3 === "=";
    if (c0 < 0 || c1 < 0) return None<Uint8Array>();
    if (pad2 && !pad3) return None<Uint8Array>();
    if ((pad2 || pad3) && !last) return None<Uint8Array>();
    if (pad2) {
      if ((c1 & 0x0f) !== 0) return None<Uint8Array>();
      out.push((c0 << 2) | (c1 >> 4));
      continue;
    }
    const c2 = b64Value(value.charCodeAt(index + 2));
    if (c2 < 0) return None<Uint8Array>();
    if (pad3) {
      if ((c2 & 0x03) !== 0) return None<Uint8Array>();
      out.push((c0 << 2) | (c1 >> 4));
      out.push(((c1 & 0x0f) << 4) | (c2 >> 2));
      continue;
    }
    const c3 = b64Value(value.charCodeAt(index + 3));
    if (c3 < 0) return None<Uint8Array>();
    out.push((c0 << 2) | (c1 >> 4));
    out.push(((c1 & 0x0f) << 4) | (c2 >> 2));
    out.push(((c2 & 0x03) << 6) | c3);
  }
  return Some(new Uint8Array(out));
}
