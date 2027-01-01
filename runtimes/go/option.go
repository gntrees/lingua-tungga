// Package lt is the Lingua Tungga runtime (option).
package lt

import (
	"reflect"
)

// --- Option ----------------------------------------------------------------

func Some[T any](value T) Variant {
	return Variant{Tag: "some", Order: 1, Values: []any{value}}
}

// ArrayGet indexes any fixed-size Go array. Reflection is required because the
// length is part of the type, so a single generic parameter cannot cover it.
func ArrayGet(items any, index uint64) Variant {
	array := reflect.ValueOf(items)
	if !array.IsValid() || array.Kind() != reflect.Array || index >= uint64(array.Len()) {
		return None()
	}
	return Some(array.Index(int(index)).Interface())
}

func None() Variant {
	return Variant{Tag: "none", Order: 0}
}

func OptIsSome(value Variant) bool { return value.Tag == "some" }
func OptIsNone(value Variant) bool { return value.Tag == "none" }

func OptUnwrap[T any](value Variant) T {
	if value.Tag == "none" {
		panic("unwrap on None")
	}
	return value.Values[0].(T)
}

func OptUnwrapOr[T any](value Variant, fallback T) T {
	if value.Tag == "some" {
		return value.Values[0].(T)
	}
	return fallback
}

func OptMap[T any, U any](value Variant, f func(T) U) Variant {
	if value.Tag == "some" {
		return Some(f(value.Values[0].(T)))
	}
	return None()
}

func OptAndThen[T any, U any](value Variant, f func(T) Variant) Variant {
	if value.Tag == "some" {
		return f(value.Values[0].(T))
	}
	return None()
}


func OptOkOr[T any, E any](value Variant, err E) Variant {
	if value.Tag == "some" {
		return Ok(value.Values[0].(T))
	}
	return Err(err)
}

func OptFilter[T any](value Variant, f func(T) bool) Variant {
	if value.Tag == "some" && f(value.Values[0].(T)) {
		return value
	}
	return None()
}

func OptOrElse[T any](value Variant, f func() Variant) Variant {
	if value.Tag == "some" {
		return value
	}
	return f()
}
