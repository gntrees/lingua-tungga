// Lingua Tungga runtime (expect domain).
import { disp, eq } from "./core";

// --- Test assertions -------------------------------------------------------
export function expectEqual(actual: unknown, expected: unknown): void {
  if (!eq(actual, expected)) {
    throw new Error(`assertion failed: expected ${disp(expected)}, got ${disp(actual)}`);
  }
}

export function expectNotEqual(actual: unknown, expected: unknown): void {
  if (eq(actual, expected)) {
    throw new Error(`assertion failed: expected ${disp(actual)} to differ from ${disp(expected)}`);
  }
}

export function expectTrue(value: boolean): void {
  if (!value) throw new Error("assertion failed: expected true");
}

export function expectFalse(value: boolean): void {
  if (value) throw new Error("assertion failed: expected false");
}

export function expectContains(ok: boolean, needle: unknown): void {
  if (!ok) {
    throw new Error(`assertion failed: expected container to contain ${disp(needle)}`);
  }
}
