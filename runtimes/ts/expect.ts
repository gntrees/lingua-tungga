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


export function expectSome(value: any): void {
  if (!value || value.tag !== "some") {
    throw new Error(`assertion failed: expected Some(_), got ${disp(value)}`);
  }
}

export function expectNone(value: any): void {
  if (!value || value.tag !== "none") {
    throw new Error(`assertion failed: expected None, got ${disp(value)}`);
  }
}

export function expectOk(value: any): void {
  if (!value || value.tag !== "ok") {
    throw new Error(`assertion failed: expected Ok(_), got ${disp(value)}`);
  }
}

export function expectErr(value: any): void {
  if (!value || value.tag !== "err") {
    throw new Error(`assertion failed: expected Err(_), got ${disp(value)}`);
  }
}
