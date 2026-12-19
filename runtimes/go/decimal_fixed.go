// Package lt is the Lingua Tungga runtime (fixed-scale Decimal domain).
package lt

import (
	"math/big"
	"strings"
)

var (
	fxI64Min  = big.NewInt(-1 << 63)
	fxI64Max  = big.NewInt((1 << 63) - 1)
	fxI128Min = new(big.Int).Neg(new(big.Int).Lsh(big.NewInt(1), 127))
	fxI128Max = new(big.Int).Sub(new(big.Int).Lsh(big.NewInt(1), 127), big.NewInt(1))
	fxTwo128  = new(big.Int).Lsh(big.NewInt(1), 128)
	fxOne     = big.NewInt(1)
	fxZero    = big.NewInt(0)
)

func fxPow10(exponent int) *big.Int {
	return new(big.Int).Exp(big.NewInt(10), big.NewInt(int64(exponent)), nil)
}

func fxI128ToBig(value I128, signed bool) *big.Int {
	hi := value.Hi
	lo := value.Lo
	magnitude := new(big.Int).SetUint64(hi)
	magnitude.Lsh(magnitude, 64)
	magnitude.Or(magnitude, new(big.Int).SetUint64(lo))
	if signed && value.Hi>>63 != 0 {
		magnitude.Sub(magnitude, fxTwo128)
	}
	return magnitude
}

func fxBigToI128(value *big.Int) I128 {
	unsigned := new(big.Int).Set(value)
	if unsigned.Sign() < 0 {
		unsigned.Add(unsigned, fxTwo128)
	}
	lo := new(big.Int).And(unsigned, new(big.Int).SetUint64(^uint64(0)))
	hi := new(big.Int).Rsh(unsigned, 64)
	return I128{Hi: hi.Uint64(), Lo: lo.Uint64()}
}

func fxFits(value *big.Int, bits int) bool {
	if bits == 64 {
		return value.Cmp(fxI64Min) >= 0 && value.Cmp(fxI64Max) <= 0
	}
	return value.Cmp(fxI128Min) >= 0 && value.Cmp(fxI128Max) <= 0
}

func fxOk(value *big.Int, bits int) Variant {
	if !fxFits(value, bits) {
		return Err(NumErrorOverflow)
	}
	return Ok(fxBigToI128(value))
}

func fxErr(errorValue Variant) Variant { return Err(errorValue) }

func DecimalFixedFromInt(value I128, sourceSigned bool, scale int, bits int) Variant {
	coefficient := fxI128ToBig(value, sourceSigned)
	coefficient.Mul(coefficient, fxPow10(scale))
	return fxOk(coefficient, bits)
}

func DecimalFixedAdd(a, b I128, bits int) Variant {
	return fxOk(new(big.Int).Add(fxI128ToBig(a, true), fxI128ToBig(b, true)), bits)
}

func DecimalFixedSub(a, b I128, bits int) Variant {
	return fxOk(new(big.Int).Sub(fxI128ToBig(a, true), fxI128ToBig(b, true)), bits)
}

func DecimalFixedMul(a, b I128, bits int) Variant {
	return fxOk(new(big.Int).Mul(fxI128ToBig(a, true), fxI128ToBig(b, true)), bits)
}

func DecimalFixedRem(a, b I128, bits int) Variant {
	right := fxI128ToBig(b, true)
	if right.Sign() == 0 {
		return fxErr(NumErrorDivisionByZero)
	}
	left := fxI128ToBig(a, true)
	remainder := new(big.Int).Rem(left, right)
	return fxOk(remainder, bits)
}

func DecimalFixedNeg(a I128, bits int) Variant {
	value := fxI128ToBig(a, true)
	if value.Cmp(fxI128Min) == 0 || (bits == 64 && value.Cmp(fxI64Min) == 0) {
		return fxErr(NumErrorOverflow)
	}
	return fxOk(new(big.Int).Neg(value), bits)
}

func DecimalFixedAbs(a I128, bits int) Variant {
	value := fxI128ToBig(a, true)
	if value.Cmp(fxI128Min) == 0 || (bits == 64 && value.Cmp(fxI64Min) == 0) {
		return fxErr(NumErrorOverflow)
	}
	return fxOk(new(big.Int).Abs(value), bits)
}

func DecimalFixedDiv(a, b I128, scale int, bits int) Variant {
	left := fxI128ToBig(a, true)
	right := fxI128ToBig(b, true)
	if right.Sign() == 0 {
		return fxErr(NumErrorDivisionByZero)
	}
	if left.Sign() == 0 {
		return Ok(fxBigToI128(fxZero))
	}
	numerator := new(big.Int).Mul(left, fxPow10(scale))
	denominator := new(big.Int).Set(right)
	if denominator.Sign() < 0 {
		numerator.Neg(numerator)
		denominator.Neg(denominator)
	}
	common := new(big.Int).GCD(nil, nil, new(big.Int).Abs(numerator), denominator)
	numerator.Quo(numerator, common)
	denominator.Quo(denominator, common)
	rest := new(big.Int).Set(denominator)
	twos := 0
	for rest.Bit(0) == 0 {
		rest.Rsh(rest, 1)
		twos++
	}
	fives := 0
	remainder := new(big.Int)
	for {
		remainder.Mod(rest, big.NewInt(5))
		if remainder.Sign() != 0 {
			break
		}
		rest.Quo(rest, big.NewInt(5))
		fives++
	}
	if rest.Cmp(fxOne) != 0 {
		return fxErr(NumErrorNonTerminating)
	}
	required := twos
	if fives > required {
		required = fives
	}
	if required > scale {
		return fxErr(NumErrorScaleOverflow)
	}
	quotient := new(big.Int)
	rem := new(big.Int)
	quotient.QuoRem(numerator, denominator, rem)
	if rem.Sign() != 0 {
		return fxErr(NumErrorScaleOverflow)
	}
	return fxOk(quotient, bits)
}

func fxRoundRational(numerator *big.Int, denominator *big.Int, mode Variant) *big.Int {
	num := new(big.Int).Set(numerator)
	den := new(big.Int).Set(denominator)
	if den.Sign() < 0 {
		num.Neg(num)
		den.Neg(den)
	}
	if num.Sign() == 0 {
		return new(big.Int)
	}
	negative := num.Sign() < 0
	magnitude := new(big.Int).Abs(num)
	quotient := new(big.Int)
	remainder := new(big.Int)
	quotient.QuoRem(magnitude, den, remainder)
	if remainder.Sign() == 0 {
		if negative {
			quotient.Neg(quotient)
		}
		return quotient
	}
	var rounded *big.Int
	switch mode.Tag {
	case "Trunc":
		rounded = new(big.Int).Set(quotient)
	case "Floor":
		if negative {
			rounded = new(big.Int).Add(quotient, fxOne)
		} else {
			rounded = new(big.Int).Set(quotient)
		}
	case "Ceil":
		if negative {
			rounded = new(big.Int).Set(quotient)
		} else {
			rounded = new(big.Int).Add(quotient, fxOne)
		}
	case "HalfEven":
		twice := new(big.Int).Lsh(remainder, 1)
		cmp := twice.Cmp(den)
		if cmp < 0 {
			rounded = new(big.Int).Set(quotient)
		} else if cmp > 0 {
			rounded = new(big.Int).Add(quotient, fxOne)
		} else if quotient.Bit(0) == 1 {
			rounded = new(big.Int).Add(quotient, fxOne)
		} else {
			rounded = new(big.Int).Set(quotient)
		}
	case "HalfUp":
		twice := new(big.Int).Lsh(remainder, 1)
		if twice.Cmp(den) >= 0 {
			rounded = new(big.Int).Add(quotient, fxOne)
		} else {
			rounded = new(big.Int).Set(quotient)
		}
	default:
		rounded = new(big.Int).Set(quotient)
	}
	if negative && rounded.Sign() != 0 {
		rounded.Neg(rounded)
	}
	return rounded
}

func fxRounded(numerator *big.Int, denominator *big.Int, toScale int, bits int, mode Variant) Variant {
	scaled := new(big.Int).Mul(numerator, fxPow10(toScale))
	return fxOk(fxRoundRational(scaled, denominator, mode), bits)
}

func DecimalFixedRound(value I128, fromScale, toScale, bits int, mode Variant) Variant {
	coefficient := fxI128ToBig(value, true)
	if toScale >= fromScale {
		coefficient.Mul(coefficient, fxPow10(toScale-fromScale))
		return fxOk(coefficient, bits)
	}
	return fxOk(fxRoundRational(coefficient, fxPow10(fromScale-toScale), mode), bits)
}

func DecimalFixedAddRound(a, b I128, s1, s2, toScale, bits int, mode Variant) Variant {
	common := s1
	if s2 > common {
		common = s2
	}
	left := new(big.Int).Mul(fxI128ToBig(a, true), fxPow10(common-s1))
	right := new(big.Int).Mul(fxI128ToBig(b, true), fxPow10(common-s2))
	return fxRounded(new(big.Int).Add(left, right), fxPow10(common), toScale, bits, mode)
}

func DecimalFixedSubRound(a, b I128, s1, s2, toScale, bits int, mode Variant) Variant {
	common := s1
	if s2 > common {
		common = s2
	}
	left := new(big.Int).Mul(fxI128ToBig(a, true), fxPow10(common-s1))
	right := new(big.Int).Mul(fxI128ToBig(b, true), fxPow10(common-s2))
	return fxRounded(new(big.Int).Sub(left, right), fxPow10(common), toScale, bits, mode)
}

func DecimalFixedMulRound(a, b I128, s1, s2, toScale, bits int, mode Variant) Variant {
	numerator := new(big.Int).Mul(fxI128ToBig(a, true), fxI128ToBig(b, true))
	return fxRounded(numerator, fxPow10(s1+s2), toScale, bits, mode)
}

func DecimalFixedDivRound(a, b I128, s1, s2, toScale, bits int, mode Variant) Variant {
	right := fxI128ToBig(b, true)
	if right.Sign() == 0 {
		return fxErr(NumErrorDivisionByZero)
	}
	numerator := new(big.Int).Mul(fxI128ToBig(a, true), fxPow10(s2))
	denominator := new(big.Int).Mul(right, fxPow10(s1))
	return fxRounded(numerator, denominator, toScale, bits, mode)
}

func fxParseExponent(digits string, negative bool) int64 {
	trimmed := strings.TrimLeft(digits, "0")
	if trimmed == "" {
		return 0
	}
	const limit int64 = 1000000000000
	var value int64
	if len(trimmed) > 12 {
		value = limit
	} else {
		for index := 0; index < len(trimmed); index++ {
			value = value*10 + int64(trimmed[index]-'0')
		}
	}
	if negative {
		return -value
	}
	return value
}

func DecimalFixedParse(text string, scale int, bits int) Variant {
	if text == "" {
		return None()
	}
	index := 0
	negative := false
	if text[index] == '+' || text[index] == '-' {
		negative = text[index] == '-'
		index++
	}
	intStart := index
	for index < len(text) && text[index] >= '0' && text[index] <= '9' {
		index++
	}
	if index == intStart {
		return None()
	}
	intText := text[intStart:index]
	fracText := ""
	if index < len(text) && text[index] == '.' {
		index++
		fracStart := index
		for index < len(text) && text[index] >= '0' && text[index] <= '9' {
			index++
		}
		if index == fracStart {
			return None()
		}
		fracText = text[fracStart:index]
	}
	var exponent int64
	if index < len(text) && (text[index] == 'e' || text[index] == 'E') {
		index++
		expNegative := false
		if index < len(text) && (text[index] == '+' || text[index] == '-') {
			expNegative = text[index] == '-'
			index++
		}
		expStart := index
		for index < len(text) && text[index] >= '0' && text[index] <= '9' {
			index++
		}
		if index == expStart {
			return None()
		}
		exponent = fxParseExponent(text[expStart:index], expNegative)
	}
	if index != len(text) {
		return None()
	}
	digits := strings.TrimLeft(intText+fracText, "0")
	if digits == "" {
		return Some(I128{})
	}
	shift := int(exponent) - len(fracText) + scale
	var coefficient *big.Int
	if shift >= 0 {
		if shift > 40 || len(digits)+shift > 40 {
			return None()
		}
		value, ok := new(big.Int).SetString(digits, 10)
		if !ok {
			return None()
		}
		coefficient = value.Mul(value, fxPow10(shift))
	} else {
		drop := -shift
		if drop > len(digits) {
			return None()
		}
		kept := digits[:len(digits)-drop]
		dropped := digits[len(digits)-drop:]
		if strings.Trim(dropped, "0") != "" {
			return None()
		}
		if kept == "" {
			coefficient = new(big.Int)
		} else {
			value, ok := new(big.Int).SetString(kept, 10)
			if !ok {
				return None()
			}
			coefficient = value
		}
	}
	if negative {
		coefficient.Neg(coefficient)
	}
	if !fxFits(coefficient, bits) {
		return None()
	}
	return Some(fxBigToI128(coefficient))
}

func fxFormatCoefficient(coefficient *big.Int, scale int) string {
	negative := coefficient.Sign() < 0
	digits := new(big.Int).Abs(coefficient).String()
	if scale == 0 {
		if negative {
			return "-" + digits
		}
		return digits
	}
	if len(digits) <= scale {
		digits = strings.Repeat("0", scale-len(digits)+1) + digits
	}
	split := len(digits) - scale
	out := digits[:split] + "." + digits[split:]
	if negative {
		out = "-" + out
	}
	return out
}

func DecimalFixedDisplayI64(value int64, scale int) string {
	return fxFormatCoefficient(big.NewInt(value), scale)
}

func DecimalFixedDisplayI128(value I128, scale int) string {
	return fxFormatCoefficient(fxI128ToBig(value, true), scale)
}

func DecimalFixedCmpI64(a, b int64) int {
	switch {
	case a < b:
		return -1
	case a > b:
		return 1
	default:
		return 0
	}
}

func DecimalFixedCmpI128(a, b I128) int {
	return fxI128ToBig(a, true).Cmp(fxI128ToBig(b, true))
}

func DecimalFixedWrap[T any](value Variant, convert func(I128) T) Variant {
	switch value.Tag {
	case "ok", "some":
		payload := value.Values[0].(I128)
		value.Values = []any{convert(payload)}
	}
	return value
}

func ValidateDecimalFixed(value I128, bits int) {
	if !fxFits(fxI128ToBig(value, true), bits) {
		panic("invalid Decimal")
	}
}

type Decimal0I64 int64

func (v Decimal0I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 0) }
func (v Decimal0I64) String() string      { return v.LtDisplay() }
func (v Decimal0I64) LtEq(other any) bool { o, ok := other.(Decimal0I64); return ok && v == o }
func (v Decimal0I64) LtCmp(other any) int {
	o, ok := other.(Decimal0I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal0I64(v Decimal0I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal0I128 I128

func (v Decimal0I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 0) }
func (v Decimal0I128) String() string      { return v.LtDisplay() }
func (v Decimal0I128) LtEq(other any) bool { o, ok := other.(Decimal0I128); return ok && v == o }
func (v Decimal0I128) LtCmp(other any) int {
	o, ok := other.(Decimal0I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal0I128(v Decimal0I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal1I64 int64

func (v Decimal1I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 1) }
func (v Decimal1I64) String() string      { return v.LtDisplay() }
func (v Decimal1I64) LtEq(other any) bool { o, ok := other.(Decimal1I64); return ok && v == o }
func (v Decimal1I64) LtCmp(other any) int {
	o, ok := other.(Decimal1I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal1I64(v Decimal1I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal1I128 I128

func (v Decimal1I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 1) }
func (v Decimal1I128) String() string      { return v.LtDisplay() }
func (v Decimal1I128) LtEq(other any) bool { o, ok := other.(Decimal1I128); return ok && v == o }
func (v Decimal1I128) LtCmp(other any) int {
	o, ok := other.(Decimal1I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal1I128(v Decimal1I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal2I64 int64

func (v Decimal2I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 2) }
func (v Decimal2I64) String() string      { return v.LtDisplay() }
func (v Decimal2I64) LtEq(other any) bool { o, ok := other.(Decimal2I64); return ok && v == o }
func (v Decimal2I64) LtCmp(other any) int {
	o, ok := other.(Decimal2I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal2I64(v Decimal2I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal2I128 I128

func (v Decimal2I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 2) }
func (v Decimal2I128) String() string      { return v.LtDisplay() }
func (v Decimal2I128) LtEq(other any) bool { o, ok := other.(Decimal2I128); return ok && v == o }
func (v Decimal2I128) LtCmp(other any) int {
	o, ok := other.(Decimal2I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal2I128(v Decimal2I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal3I64 int64

func (v Decimal3I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 3) }
func (v Decimal3I64) String() string      { return v.LtDisplay() }
func (v Decimal3I64) LtEq(other any) bool { o, ok := other.(Decimal3I64); return ok && v == o }
func (v Decimal3I64) LtCmp(other any) int {
	o, ok := other.(Decimal3I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal3I64(v Decimal3I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal3I128 I128

func (v Decimal3I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 3) }
func (v Decimal3I128) String() string      { return v.LtDisplay() }
func (v Decimal3I128) LtEq(other any) bool { o, ok := other.(Decimal3I128); return ok && v == o }
func (v Decimal3I128) LtCmp(other any) int {
	o, ok := other.(Decimal3I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal3I128(v Decimal3I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal4I64 int64

func (v Decimal4I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 4) }
func (v Decimal4I64) String() string      { return v.LtDisplay() }
func (v Decimal4I64) LtEq(other any) bool { o, ok := other.(Decimal4I64); return ok && v == o }
func (v Decimal4I64) LtCmp(other any) int {
	o, ok := other.(Decimal4I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal4I64(v Decimal4I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal4I128 I128

func (v Decimal4I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 4) }
func (v Decimal4I128) String() string      { return v.LtDisplay() }
func (v Decimal4I128) LtEq(other any) bool { o, ok := other.(Decimal4I128); return ok && v == o }
func (v Decimal4I128) LtCmp(other any) int {
	o, ok := other.(Decimal4I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal4I128(v Decimal4I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal5I64 int64

func (v Decimal5I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 5) }
func (v Decimal5I64) String() string      { return v.LtDisplay() }
func (v Decimal5I64) LtEq(other any) bool { o, ok := other.(Decimal5I64); return ok && v == o }
func (v Decimal5I64) LtCmp(other any) int {
	o, ok := other.(Decimal5I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal5I64(v Decimal5I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal5I128 I128

func (v Decimal5I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 5) }
func (v Decimal5I128) String() string      { return v.LtDisplay() }
func (v Decimal5I128) LtEq(other any) bool { o, ok := other.(Decimal5I128); return ok && v == o }
func (v Decimal5I128) LtCmp(other any) int {
	o, ok := other.(Decimal5I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal5I128(v Decimal5I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal6I64 int64

func (v Decimal6I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 6) }
func (v Decimal6I64) String() string      { return v.LtDisplay() }
func (v Decimal6I64) LtEq(other any) bool { o, ok := other.(Decimal6I64); return ok && v == o }
func (v Decimal6I64) LtCmp(other any) int {
	o, ok := other.(Decimal6I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal6I64(v Decimal6I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal6I128 I128

func (v Decimal6I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 6) }
func (v Decimal6I128) String() string      { return v.LtDisplay() }
func (v Decimal6I128) LtEq(other any) bool { o, ok := other.(Decimal6I128); return ok && v == o }
func (v Decimal6I128) LtCmp(other any) int {
	o, ok := other.(Decimal6I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal6I128(v Decimal6I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal7I64 int64

func (v Decimal7I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 7) }
func (v Decimal7I64) String() string      { return v.LtDisplay() }
func (v Decimal7I64) LtEq(other any) bool { o, ok := other.(Decimal7I64); return ok && v == o }
func (v Decimal7I64) LtCmp(other any) int {
	o, ok := other.(Decimal7I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal7I64(v Decimal7I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal7I128 I128

func (v Decimal7I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 7) }
func (v Decimal7I128) String() string      { return v.LtDisplay() }
func (v Decimal7I128) LtEq(other any) bool { o, ok := other.(Decimal7I128); return ok && v == o }
func (v Decimal7I128) LtCmp(other any) int {
	o, ok := other.(Decimal7I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal7I128(v Decimal7I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal8I64 int64

func (v Decimal8I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 8) }
func (v Decimal8I64) String() string      { return v.LtDisplay() }
func (v Decimal8I64) LtEq(other any) bool { o, ok := other.(Decimal8I64); return ok && v == o }
func (v Decimal8I64) LtCmp(other any) int {
	o, ok := other.(Decimal8I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal8I64(v Decimal8I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal8I128 I128

func (v Decimal8I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 8) }
func (v Decimal8I128) String() string      { return v.LtDisplay() }
func (v Decimal8I128) LtEq(other any) bool { o, ok := other.(Decimal8I128); return ok && v == o }
func (v Decimal8I128) LtCmp(other any) int {
	o, ok := other.(Decimal8I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal8I128(v Decimal8I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal9I64 int64

func (v Decimal9I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 9) }
func (v Decimal9I64) String() string      { return v.LtDisplay() }
func (v Decimal9I64) LtEq(other any) bool { o, ok := other.(Decimal9I64); return ok && v == o }
func (v Decimal9I64) LtCmp(other any) int {
	o, ok := other.(Decimal9I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal9I64(v Decimal9I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal9I128 I128

func (v Decimal9I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 9) }
func (v Decimal9I128) String() string      { return v.LtDisplay() }
func (v Decimal9I128) LtEq(other any) bool { o, ok := other.(Decimal9I128); return ok && v == o }
func (v Decimal9I128) LtCmp(other any) int {
	o, ok := other.(Decimal9I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal9I128(v Decimal9I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal10I64 int64

func (v Decimal10I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 10) }
func (v Decimal10I64) String() string      { return v.LtDisplay() }
func (v Decimal10I64) LtEq(other any) bool { o, ok := other.(Decimal10I64); return ok && v == o }
func (v Decimal10I64) LtCmp(other any) int {
	o, ok := other.(Decimal10I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal10I64(v Decimal10I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal10I128 I128

func (v Decimal10I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 10) }
func (v Decimal10I128) String() string      { return v.LtDisplay() }
func (v Decimal10I128) LtEq(other any) bool { o, ok := other.(Decimal10I128); return ok && v == o }
func (v Decimal10I128) LtCmp(other any) int {
	o, ok := other.(Decimal10I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal10I128(v Decimal10I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal11I64 int64

func (v Decimal11I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 11) }
func (v Decimal11I64) String() string      { return v.LtDisplay() }
func (v Decimal11I64) LtEq(other any) bool { o, ok := other.(Decimal11I64); return ok && v == o }
func (v Decimal11I64) LtCmp(other any) int {
	o, ok := other.(Decimal11I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal11I64(v Decimal11I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal11I128 I128

func (v Decimal11I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 11) }
func (v Decimal11I128) String() string      { return v.LtDisplay() }
func (v Decimal11I128) LtEq(other any) bool { o, ok := other.(Decimal11I128); return ok && v == o }
func (v Decimal11I128) LtCmp(other any) int {
	o, ok := other.(Decimal11I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal11I128(v Decimal11I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal12I64 int64

func (v Decimal12I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 12) }
func (v Decimal12I64) String() string      { return v.LtDisplay() }
func (v Decimal12I64) LtEq(other any) bool { o, ok := other.(Decimal12I64); return ok && v == o }
func (v Decimal12I64) LtCmp(other any) int {
	o, ok := other.(Decimal12I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal12I64(v Decimal12I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal12I128 I128

func (v Decimal12I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 12) }
func (v Decimal12I128) String() string      { return v.LtDisplay() }
func (v Decimal12I128) LtEq(other any) bool { o, ok := other.(Decimal12I128); return ok && v == o }
func (v Decimal12I128) LtCmp(other any) int {
	o, ok := other.(Decimal12I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal12I128(v Decimal12I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal13I64 int64

func (v Decimal13I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 13) }
func (v Decimal13I64) String() string      { return v.LtDisplay() }
func (v Decimal13I64) LtEq(other any) bool { o, ok := other.(Decimal13I64); return ok && v == o }
func (v Decimal13I64) LtCmp(other any) int {
	o, ok := other.(Decimal13I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal13I64(v Decimal13I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal13I128 I128

func (v Decimal13I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 13) }
func (v Decimal13I128) String() string      { return v.LtDisplay() }
func (v Decimal13I128) LtEq(other any) bool { o, ok := other.(Decimal13I128); return ok && v == o }
func (v Decimal13I128) LtCmp(other any) int {
	o, ok := other.(Decimal13I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal13I128(v Decimal13I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal14I64 int64

func (v Decimal14I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 14) }
func (v Decimal14I64) String() string      { return v.LtDisplay() }
func (v Decimal14I64) LtEq(other any) bool { o, ok := other.(Decimal14I64); return ok && v == o }
func (v Decimal14I64) LtCmp(other any) int {
	o, ok := other.(Decimal14I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal14I64(v Decimal14I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal14I128 I128

func (v Decimal14I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 14) }
func (v Decimal14I128) String() string      { return v.LtDisplay() }
func (v Decimal14I128) LtEq(other any) bool { o, ok := other.(Decimal14I128); return ok && v == o }
func (v Decimal14I128) LtCmp(other any) int {
	o, ok := other.(Decimal14I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal14I128(v Decimal14I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal15I64 int64

func (v Decimal15I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 15) }
func (v Decimal15I64) String() string      { return v.LtDisplay() }
func (v Decimal15I64) LtEq(other any) bool { o, ok := other.(Decimal15I64); return ok && v == o }
func (v Decimal15I64) LtCmp(other any) int {
	o, ok := other.(Decimal15I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal15I64(v Decimal15I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal15I128 I128

func (v Decimal15I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 15) }
func (v Decimal15I128) String() string      { return v.LtDisplay() }
func (v Decimal15I128) LtEq(other any) bool { o, ok := other.(Decimal15I128); return ok && v == o }
func (v Decimal15I128) LtCmp(other any) int {
	o, ok := other.(Decimal15I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal15I128(v Decimal15I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal16I64 int64

func (v Decimal16I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 16) }
func (v Decimal16I64) String() string      { return v.LtDisplay() }
func (v Decimal16I64) LtEq(other any) bool { o, ok := other.(Decimal16I64); return ok && v == o }
func (v Decimal16I64) LtCmp(other any) int {
	o, ok := other.(Decimal16I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal16I64(v Decimal16I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal16I128 I128

func (v Decimal16I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 16) }
func (v Decimal16I128) String() string      { return v.LtDisplay() }
func (v Decimal16I128) LtEq(other any) bool { o, ok := other.(Decimal16I128); return ok && v == o }
func (v Decimal16I128) LtCmp(other any) int {
	o, ok := other.(Decimal16I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal16I128(v Decimal16I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal17I64 int64

func (v Decimal17I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 17) }
func (v Decimal17I64) String() string      { return v.LtDisplay() }
func (v Decimal17I64) LtEq(other any) bool { o, ok := other.(Decimal17I64); return ok && v == o }
func (v Decimal17I64) LtCmp(other any) int {
	o, ok := other.(Decimal17I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal17I64(v Decimal17I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal17I128 I128

func (v Decimal17I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 17) }
func (v Decimal17I128) String() string      { return v.LtDisplay() }
func (v Decimal17I128) LtEq(other any) bool { o, ok := other.(Decimal17I128); return ok && v == o }
func (v Decimal17I128) LtCmp(other any) int {
	o, ok := other.(Decimal17I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal17I128(v Decimal17I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal18I64 int64

func (v Decimal18I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 18) }
func (v Decimal18I64) String() string      { return v.LtDisplay() }
func (v Decimal18I64) LtEq(other any) bool { o, ok := other.(Decimal18I64); return ok && v == o }
func (v Decimal18I64) LtCmp(other any) int {
	o, ok := other.(Decimal18I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal18I64(v Decimal18I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal18I128 I128

func (v Decimal18I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 18) }
func (v Decimal18I128) String() string      { return v.LtDisplay() }
func (v Decimal18I128) LtEq(other any) bool { o, ok := other.(Decimal18I128); return ok && v == o }
func (v Decimal18I128) LtCmp(other any) int {
	o, ok := other.(Decimal18I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal18I128(v Decimal18I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal19I64 int64

func (v Decimal19I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 19) }
func (v Decimal19I64) String() string      { return v.LtDisplay() }
func (v Decimal19I64) LtEq(other any) bool { o, ok := other.(Decimal19I64); return ok && v == o }
func (v Decimal19I64) LtCmp(other any) int {
	o, ok := other.(Decimal19I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal19I64(v Decimal19I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal19I128 I128

func (v Decimal19I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 19) }
func (v Decimal19I128) String() string      { return v.LtDisplay() }
func (v Decimal19I128) LtEq(other any) bool { o, ok := other.(Decimal19I128); return ok && v == o }
func (v Decimal19I128) LtCmp(other any) int {
	o, ok := other.(Decimal19I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal19I128(v Decimal19I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal20I64 int64

func (v Decimal20I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 20) }
func (v Decimal20I64) String() string      { return v.LtDisplay() }
func (v Decimal20I64) LtEq(other any) bool { o, ok := other.(Decimal20I64); return ok && v == o }
func (v Decimal20I64) LtCmp(other any) int {
	o, ok := other.(Decimal20I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal20I64(v Decimal20I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal20I128 I128

func (v Decimal20I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 20) }
func (v Decimal20I128) String() string      { return v.LtDisplay() }
func (v Decimal20I128) LtEq(other any) bool { o, ok := other.(Decimal20I128); return ok && v == o }
func (v Decimal20I128) LtCmp(other any) int {
	o, ok := other.(Decimal20I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal20I128(v Decimal20I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal21I64 int64

func (v Decimal21I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 21) }
func (v Decimal21I64) String() string      { return v.LtDisplay() }
func (v Decimal21I64) LtEq(other any) bool { o, ok := other.(Decimal21I64); return ok && v == o }
func (v Decimal21I64) LtCmp(other any) int {
	o, ok := other.(Decimal21I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal21I64(v Decimal21I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal21I128 I128

func (v Decimal21I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 21) }
func (v Decimal21I128) String() string      { return v.LtDisplay() }
func (v Decimal21I128) LtEq(other any) bool { o, ok := other.(Decimal21I128); return ok && v == o }
func (v Decimal21I128) LtCmp(other any) int {
	o, ok := other.(Decimal21I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal21I128(v Decimal21I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal22I64 int64

func (v Decimal22I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 22) }
func (v Decimal22I64) String() string      { return v.LtDisplay() }
func (v Decimal22I64) LtEq(other any) bool { o, ok := other.(Decimal22I64); return ok && v == o }
func (v Decimal22I64) LtCmp(other any) int {
	o, ok := other.(Decimal22I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal22I64(v Decimal22I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal22I128 I128

func (v Decimal22I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 22) }
func (v Decimal22I128) String() string      { return v.LtDisplay() }
func (v Decimal22I128) LtEq(other any) bool { o, ok := other.(Decimal22I128); return ok && v == o }
func (v Decimal22I128) LtCmp(other any) int {
	o, ok := other.(Decimal22I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal22I128(v Decimal22I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal23I64 int64

func (v Decimal23I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 23) }
func (v Decimal23I64) String() string      { return v.LtDisplay() }
func (v Decimal23I64) LtEq(other any) bool { o, ok := other.(Decimal23I64); return ok && v == o }
func (v Decimal23I64) LtCmp(other any) int {
	o, ok := other.(Decimal23I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal23I64(v Decimal23I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal23I128 I128

func (v Decimal23I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 23) }
func (v Decimal23I128) String() string      { return v.LtDisplay() }
func (v Decimal23I128) LtEq(other any) bool { o, ok := other.(Decimal23I128); return ok && v == o }
func (v Decimal23I128) LtCmp(other any) int {
	o, ok := other.(Decimal23I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal23I128(v Decimal23I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal24I64 int64

func (v Decimal24I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 24) }
func (v Decimal24I64) String() string      { return v.LtDisplay() }
func (v Decimal24I64) LtEq(other any) bool { o, ok := other.(Decimal24I64); return ok && v == o }
func (v Decimal24I64) LtCmp(other any) int {
	o, ok := other.(Decimal24I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal24I64(v Decimal24I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal24I128 I128

func (v Decimal24I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 24) }
func (v Decimal24I128) String() string      { return v.LtDisplay() }
func (v Decimal24I128) LtEq(other any) bool { o, ok := other.(Decimal24I128); return ok && v == o }
func (v Decimal24I128) LtCmp(other any) int {
	o, ok := other.(Decimal24I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal24I128(v Decimal24I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal25I64 int64

func (v Decimal25I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 25) }
func (v Decimal25I64) String() string      { return v.LtDisplay() }
func (v Decimal25I64) LtEq(other any) bool { o, ok := other.(Decimal25I64); return ok && v == o }
func (v Decimal25I64) LtCmp(other any) int {
	o, ok := other.(Decimal25I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal25I64(v Decimal25I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal25I128 I128

func (v Decimal25I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 25) }
func (v Decimal25I128) String() string      { return v.LtDisplay() }
func (v Decimal25I128) LtEq(other any) bool { o, ok := other.(Decimal25I128); return ok && v == o }
func (v Decimal25I128) LtCmp(other any) int {
	o, ok := other.(Decimal25I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal25I128(v Decimal25I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal26I64 int64

func (v Decimal26I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 26) }
func (v Decimal26I64) String() string      { return v.LtDisplay() }
func (v Decimal26I64) LtEq(other any) bool { o, ok := other.(Decimal26I64); return ok && v == o }
func (v Decimal26I64) LtCmp(other any) int {
	o, ok := other.(Decimal26I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal26I64(v Decimal26I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal26I128 I128

func (v Decimal26I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 26) }
func (v Decimal26I128) String() string      { return v.LtDisplay() }
func (v Decimal26I128) LtEq(other any) bool { o, ok := other.(Decimal26I128); return ok && v == o }
func (v Decimal26I128) LtCmp(other any) int {
	o, ok := other.(Decimal26I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal26I128(v Decimal26I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal27I64 int64

func (v Decimal27I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 27) }
func (v Decimal27I64) String() string      { return v.LtDisplay() }
func (v Decimal27I64) LtEq(other any) bool { o, ok := other.(Decimal27I64); return ok && v == o }
func (v Decimal27I64) LtCmp(other any) int {
	o, ok := other.(Decimal27I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal27I64(v Decimal27I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal27I128 I128

func (v Decimal27I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 27) }
func (v Decimal27I128) String() string      { return v.LtDisplay() }
func (v Decimal27I128) LtEq(other any) bool { o, ok := other.(Decimal27I128); return ok && v == o }
func (v Decimal27I128) LtCmp(other any) int {
	o, ok := other.(Decimal27I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal27I128(v Decimal27I128) { ValidateDecimalFixed(I128(v), 128) }

type Decimal28I64 int64

func (v Decimal28I64) LtDisplay() string   { return DecimalFixedDisplayI64(int64(v), 28) }
func (v Decimal28I64) String() string      { return v.LtDisplay() }
func (v Decimal28I64) LtEq(other any) bool { o, ok := other.(Decimal28I64); return ok && v == o }
func (v Decimal28I64) LtCmp(other any) int {
	o, ok := other.(Decimal28I64)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI64(int64(v), int64(o))
}
func ValidateDecimal28I64(v Decimal28I64) { ValidateDecimalFixed(I128FromInt64(int64(v)), 64) }

type Decimal28I128 I128

func (v Decimal28I128) LtDisplay() string   { return DecimalFixedDisplayI128(I128(v), 28) }
func (v Decimal28I128) String() string      { return v.LtDisplay() }
func (v Decimal28I128) LtEq(other any) bool { o, ok := other.(Decimal28I128); return ok && v == o }
func (v Decimal28I128) LtCmp(other any) int {
	o, ok := other.(Decimal28I128)
	if !ok {
		return 0
	}
	return DecimalFixedCmpI128(I128(v), I128(o))
}
func ValidateDecimal28I128(v Decimal28I128) { ValidateDecimalFixed(I128(v), 128) }
