// Package lt is the Lingua Tungga runtime (numeric error/rounding enums).
package lt

// --- NumError and Rounding --------------------------------------------------

// NumError variants. They are ordinary Variant values so Result and pattern
// matching use the same representation as every other enum.
var (
	NumErrorDivisionByZero = Variant{Tag: "DivisionByZero", Order: 0, Type: "NumError", Package: "value"}
	NumErrorOverflow       = Variant{Tag: "Overflow", Order: 1, Type: "NumError", Package: "value"}
	NumErrorScaleOverflow  = Variant{Tag: "ScaleOverflow", Order: 2, Type: "NumError", Package: "value"}
	NumErrorNonTerminating = Variant{Tag: "NonTerminating", Order: 3, Type: "NumError", Package: "value"}
	NumErrorInvalidScale   = Variant{Tag: "InvalidScale", Order: 4, Type: "NumError", Package: "value"}
)

// Rounding variants. Unknown tags are rejected by the decimal rounding helpers.
var (
	RoundingHalfEven = Variant{Tag: "HalfEven", Order: 0, Type: "Rounding", Package: "value"}
	RoundingHalfUp   = Variant{Tag: "HalfUp", Order: 1, Type: "Rounding", Package: "value"}
	RoundingTrunc    = Variant{Tag: "Trunc", Order: 2, Type: "Rounding", Package: "value"}
	RoundingFloor    = Variant{Tag: "Floor", Order: 3, Type: "Rounding", Package: "value"}
	RoundingCeil     = Variant{Tag: "Ceil", Order: 4, Type: "Rounding", Package: "value"}
)

// NumErrorFromTag returns the canonical NumError variant for tag.
func NumErrorFromTag(tag string) (Variant, bool) {
	switch tag {
	case "DivisionByZero":
		return NumErrorDivisionByZero, true
	case "Overflow":
		return NumErrorOverflow, true
	case "ScaleOverflow":
		return NumErrorScaleOverflow, true
	case "NonTerminating":
		return NumErrorNonTerminating, true
	case "InvalidScale":
		return NumErrorInvalidScale, true
	default:
		return Variant{}, false
	}
}

// RoundingFromTag returns the canonical Rounding variant for tag.
func RoundingFromTag(tag string) (Variant, bool) {
	switch tag {
	case "HalfEven":
		return RoundingHalfEven, true
	case "HalfUp":
		return RoundingHalfUp, true
	case "Trunc":
		return RoundingTrunc, true
	case "Floor":
		return RoundingFloor, true
	case "Ceil":
		return RoundingCeil, true
	default:
		return Variant{}, false
	}
}

func IsNumError(value Variant) bool {
	if value.Type != "NumError" || value.Package != "value" || len(value.Values) != 0 {
		return false
	}
	_, ok := NumErrorFromTag(value.Tag)
	return ok
}

func IsRounding(value Variant) bool {
	if value.Type != "Rounding" || value.Package != "value" || len(value.Values) != 0 {
		return false
	}
	_, ok := RoundingFromTag(value.Tag)
	return ok
}

// --- Checked Int arithmetic -------------------------------------------------

const (
	minInt64 = -1 << 63
	maxInt64 = 1<<63 - 1
)

func intOverflow(value int64, overflow bool) Variant {
	if overflow {
		return Err(NumErrorOverflow)
	}
	return Ok(value)
}

func IntAdd(a, b int64) Variant {
	sum := a + b
	overflow := (b > 0 && a > maxInt64-b) || (b < 0 && a < minInt64-b)
	return intOverflow(sum, overflow)
}

func IntSub(a, b int64) Variant {
	difference := a - b
	overflow := (b < 0 && a > maxInt64+b) || (b > 0 && a < minInt64+b)
	return intOverflow(difference, overflow)
}

func IntMul(a, b int64) Variant {
	if a == 0 || b == 0 {
		return Ok(int64(0))
	}
	if (a == -1 && b == minInt64) || (b == -1 && a == minInt64) {
		return Err(NumErrorOverflow)
	}
	product := a * b
	if product/b != a {
		return Err(NumErrorOverflow)
	}
	return Ok(product)
}

func IntDiv(a, b int64) Variant {
	if b == 0 {
		return Err(NumErrorDivisionByZero)
	}
	if a == minInt64 && b == -1 {
		return Err(NumErrorOverflow)
	}
	return Ok(a / b)
}

func IntRem(a, b int64) Variant {
	if b == 0 {
		return Err(NumErrorDivisionByZero)
	}
	if a == minInt64 && b == -1 {
		return Ok(int64(0))
	}
	return Ok(a % b)
}

func IntNeg(a int64) Variant {
	if a == minInt64 {
		return Err(NumErrorOverflow)
	}
	return Ok(-a)
}
