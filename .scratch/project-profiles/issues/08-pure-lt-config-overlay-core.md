# 08: Pure-LT config overlay core

**What to build:** `lt.config.lt` is evaluated as a pure, `std`-only, typed LT overlay merged as the final config layer, with explicit `ConfigContext` inputs and no ambient IO.

**Blocked by:** 01 (Profile manifest model, discovery, validation, and effective merge).

**Status:** ready-for-agent

- [ ] `lt.config.lt` exports `config :: ConfigContext -> ConfigOverlay` and is evaluated after static TOML/profile layers as the final overlay.
- [ ] `ConfigContext` carries command, active profile list, current profile name, project root path, and map of repeatable `--config-var key=value` inputs.
- [ ] Config `.lt` may import only `std`; IO, filesystem, network, and environment access are rejected with clear diagnostics.
- [ ] Returned overlay merges with the same map/remove rules as TOML layers, cannot change identity sections, and cannot define profiles dynamically.
- [ ] Type errors and invalid overlay fields produce normal LT diagnostics with file/line context.
- [ ] Evaluation is deterministic across runs for identical context.
- [ ] Behaviour is covered at the CLI end-to-end seam with real `.lt` config fixtures.
