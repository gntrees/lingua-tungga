// Lingua Tungga runtime (ord domain).
import { cmp } from "./core";

/// Turn a `cmp` result into the prelude's `Ordering` variants.
export function ordering<T>(
  result: number,
  variants: { Less: T; Equal: T; Greater: T },
): T {
  if (result < 0) return variants.Less;
  if (result > 0) return variants.Greater;
  return variants.Equal;
}
