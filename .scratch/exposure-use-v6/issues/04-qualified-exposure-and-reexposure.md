# 04: Qualified Exposure, Audience, and no-widening re-exposure

**What to build:** Authors can restrict an **Exposure** to listed **Audience** **Package**s with `expose { ... } to billing, wallet/audit`. The LT checker enforces private/public/qualified visibility, validates audience syntax and duplicates, and permits **Re-exposure** only when the destination is within the declaration's **Effective audience**. Host symbols remain emitted host-visible for allowed consumers; qualified **Exposure** is not a host security boundary.

**Blocked by:** 03 — Public Exposure block as the single visibility source

**Status:** ready-for-agent

- [ ] `expose { ... } to billing` allows only that same-dependency **Package** to import the listed items; other packages get a private/not-exposed diagnostic.
- [ ] `expose { ... } to wallet/audit` addresses a cross-dependency **Package** identity; same-dependency names remain unqualified.
- [ ] One clause accepts multiple comma-separated audiences; duplicate audiences, empty `to` lists, and exposing to the containing **Package** itself are compile errors.
- [ ] Audience references are symbolic: declaring an exposure does not require importing or loading the target **Package**.
- [ ] **Re-exposure** is allowed only when every destination is within the original declaration's **Effective audience**; public exposure has every **Package** as effective audience; provenance follows the **Originating package**.
- [ ] Qualified-exposed items are emitted host-visible so an allowed consumer can build/call them, while the LT checker remains the enforcement point.
- [ ] `to` is contextual only in exposure clauses and remains usable as an identifier elsewhere.
- [ ] `lt fmt` orders public exposure first, then qualified clauses sorted by audience, with sorted items and idempotent output.
- [ ] CLI end-to-end tests cover public/qualified matrix, cross-dependency workspaces/fixtures, re-exposure allow/deny chains, edge diagnostics, and host build behavior.
