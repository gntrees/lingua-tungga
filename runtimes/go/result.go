// Package lt is the Lingua Tungga runtime (result).
package lt

// --- Result ----------------------------------------------------------------

func Ok[T any](value T) Variant {
	return Variant{Tag: "ok", Order: 0, Values: []any{value}}
}

func Err[E any](value E) Variant {
	return Variant{Tag: "err", Order: 1, Values: []any{value}}
}

func ResIsOk(value Variant) bool  { return value.Tag == "ok" }
func ResIsErr(value Variant) bool { return value.Tag == "err" }

func ResUnwrap[T any, E any](value Variant) T {
	if value.Tag == "err" {
		panic("unwrap on Err")
	}
	return value.Values[0].(T)
}

func ResUnwrapOr[T any, E any](value Variant, fallback T) T {
	if value.Tag == "ok" {
		return value.Values[0].(T)
	}
	return fallback
}

func ResMap[T any, U any, E any](value Variant, f func(T) U) Variant {
	if value.Tag == "ok" {
		return Ok(f(value.Values[0].(T)))
	}
	return Err(value.Values[0].(E))
}

func ResMapErr[T any, E any, F any](value Variant, f func(E) F) Variant {
	if value.Tag == "ok" {
		return Ok(value.Values[0].(T))
	}
	return Err(f(value.Values[0].(E)))
}

func ResAndThen[T any, U any, E any](value Variant, f func(T) Variant) Variant {
	if value.Tag == "ok" {
		return f(value.Values[0].(T))
	}
	return Err(value.Values[0].(E))
}

// compareItems orders collections lexicographically, so they do not fall back
// to display-string comparison inside Cmp.


func ResOrElse[T any, E any, F any](value Variant, f func(E) Variant) Variant {
	if value.Tag == "ok" {
		return Ok(value.Values[0].(T))
	}
	return f(value.Values[0].(E))
}

func ResUnwrapOrElse[T any, E any](value Variant, f func(E) T) T {
	if value.Tag == "ok" {
		return value.Values[0].(T)
	}
	return f(value.Values[0].(E))
}
