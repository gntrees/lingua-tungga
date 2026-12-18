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
