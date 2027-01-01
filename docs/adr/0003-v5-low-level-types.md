# v5 low-level types replace `Int`, `Str`, and dynamic `Decimal`

The language has fixed-width integers (`I8`–`I128`, `U8`–`U128`) with checked arithmetic returning `Result<T, NumError>`, explicit text types (`Ascii`, `Utf8`, `Utf16`, `Utf32`, `Bytes`), fixed-scale `Decimal<S, W>`, and `JsonNumber`. `Int`, `Str`, and dynamic `Decimal` are removed with no compatibility aliases, and there is no binary floating-point primitive.

_Considered options_: keeping wrapping `Int` and code-point `Str` (rejected because the host mappings hid overflow, encoding, and precision differences); adding `Float` (rejected to keep numeric semantics exact and portable).
