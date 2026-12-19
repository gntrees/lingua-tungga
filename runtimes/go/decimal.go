// Package lt is the Lingua Tungga runtime (decimal domain).
package lt

import (
	"math/big"
	"strings"
)

// --- Decimal ----------------------------------------------------------------

// DecimalMaxScale is the largest allowed base-10 scale.
const DecimalMaxScale = 28

const decimalMinHi int64 = -1 << 63

var (
	decimalOne     = big.NewInt(1)
	decimalFive    = big.NewInt(5)
	decimalMinI128 = new(big.Int).Neg(new(big.Int).Lsh(big.NewInt(1), 127))
	decimalMaxI128 = new(big.Int).Sub(new(big.Int).Lsh(big.NewInt(1), 127), decimalOne)
	decimalTwo128  = new(big.Int).Lsh(big.NewInt(1), 128)
	decimalMask64  = new(big.Int).Sub(new(big.Int).Lsh(big.NewInt(1), 64), decimalOne)
)

var decimalPow10Cache = func() []*big.Int {
	values := make([]*big.Int, DecimalMaxScale*2+1)
	values[0] = big.NewInt(1)
	for index := 1; index < len(values); index++ {
		values[index] = new(big.Int).Mul(values[index-1], big.NewInt(10))
	}
	return values
}()

func decimalPow10(exponent int) *big.Int {
	if exponent < 0 {
		return new(big.Int)
	}
	if exponent < len(decimalPow10Cache) {
		return new(big.Int).Set(decimalPow10Cache[exponent])
	}
	return new(big.Int).Exp(big.NewInt(10), big.NewInt(int64(exponent)), nil)
}

// Decimal is an exact base-10 value: coefficient * 10^-scale, with a signed
// 128-bit two's-complement coefficient stored in Lo/Hi and scale in 0..=28.
type Decimal struct {
	Lo    uint64
	Hi    int64
	Scale uint8
}

func decimalBig(value Decimal) *big.Int {
	coefficient := big.NewInt(value.Hi)
	coefficient.Lsh(coefficient, 64)
	coefficient.Add(coefficient, new(big.Int).SetUint64(value.Lo))
	return coefficient
}

func decimalFitsI128(value *big.Int) bool {
	return value.Cmp(decimalMinI128) >= 0 && value.Cmp(decimalMaxI128) <= 0
}

func decimalFromBig(coefficient *big.Int, scale uint8) (Decimal, bool) {
	if !decimalFitsI128(coefficient) || scale > DecimalMaxScale {
		return Decimal{}, false
	}
	unsigned := new(big.Int).Set(coefficient)
	if unsigned.Sign() < 0 {
		unsigned.Add(unsigned, decimalTwo128)
	}
	low := new(big.Int).And(unsigned, decimalMask64)
	high := new(big.Int).Rsh(unsigned, 64)
	return Decimal{
		Lo:    low.Uint64(),
		Hi:    int64(high.Uint64()),
		Scale: scale,
	}, true
}

func decimalIsZero(value Decimal) bool {
	return value.Lo == 0 && value.Hi == 0
}

func decimalIsMin(value Decimal) bool {
	return value.Lo == 0 && value.Hi == decimalMinHi
}

func IsValidDecimal(value Decimal) bool {
	return value.Scale <= DecimalMaxScale
}

// ValidateDecimal rejects host Decimal values with a scale outside 0..=28.
// Every signed 128-bit coefficient is valid, including i128::MIN.
func ValidateDecimal(value Decimal) {
	if !IsValidDecimal(value) {
		panic("invalid Decimal: scale must be in 0..=28")
	}
}

func (value Decimal) LtDisplay() string {
	coefficient := decimalBig(value)
	negative := coefficient.Sign() < 0
	magnitude := new(big.Int).Abs(coefficient)
	digits := magnitude.String()
	scale := int(value.Scale)
	var out string
	if negative {
		out = "-"
	}
	if scale == 0 {
		return out + digits
	}
	if len(digits) <= scale {
		digits = strings.Repeat("0", scale-len(digits)+1) + digits
	}
	split := len(digits) - scale
	return out + digits[:split] + "." + digits[split:]
}

func (value Decimal) LtEq(other any) bool {
	peer, ok := other.(Decimal)
	if !ok {
		return false
	}
	return value.LtCmp(peer) == 0
}

func (value Decimal) LtCmp(other any) int {
	peer, ok := other.(Decimal)
	if !ok {
		return 0
	}
	left := decimalBig(value)
	right := decimalBig(peer)
	if value.Scale < peer.Scale {
		left.Mul(left, decimalPow10(int(peer.Scale-value.Scale)))
	} else if value.Scale > peer.Scale {
		right.Mul(right, decimalPow10(int(value.Scale-peer.Scale)))
	}
	return left.Cmp(right)
}

func decimalOk(value Decimal) Variant {
	return Ok(value)
}

func decimalErr(errorValue Variant) Variant {
	return Err(errorValue)
}

// --- Conversion and accessors ----------------------------------------------

func DecimalFromInt(value int64) Decimal {
	if value >= 0 {
		return Decimal{Lo: uint64(value), Hi: 0, Scale: 0}
	}
	return Decimal{Lo: uint64(value), Hi: -1, Scale: 0}
}

func DecimalToInt(value Decimal) Variant {
	coefficient := decimalBig(value)
	if value.Scale != 0 {
		divisor := decimalPow10(int(value.Scale))
		quotient := new(big.Int)
		remainder := new(big.Int)
		quotient.QuoRem(coefficient, divisor, remainder)
		if remainder.Sign() != 0 {
			return None()
		}
		coefficient = quotient
	}
	if !coefficient.IsInt64() {
		return None()
	}
	return Some(coefficient.Int64())
}

func DecimalScale(value Decimal) int64 {
	return int64(value.Scale)
}

// --- Exact checked arithmetic -----------------------------------------------

func decimalAligned(value Decimal, scale int) *big.Int {
	if int(value.Scale) == scale {
		return decimalBig(value)
	}
	coefficient := decimalBig(value)
	coefficient.Mul(coefficient, decimalPow10(scale-int(value.Scale)))
	return coefficient
}

func DecimalAdd(left Decimal, right Decimal) Variant {
	scale := int(left.Scale)
	if int(right.Scale) > scale {
		scale = int(right.Scale)
	}
	sum := decimalAligned(left, scale)
	sum.Add(sum, decimalAligned(right, scale))
	result, ok := decimalFromBig(sum, uint8(scale))
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalSub(left Decimal, right Decimal) Variant {
	scale := int(left.Scale)
	if int(right.Scale) > scale {
		scale = int(right.Scale)
	}
	difference := decimalAligned(left, scale)
	difference.Sub(difference, decimalAligned(right, scale))
	result, ok := decimalFromBig(difference, uint8(scale))
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalMul(left Decimal, right Decimal) Variant {
	scale := int(left.Scale) + int(right.Scale)
	if scale > DecimalMaxScale {
		return decimalErr(NumErrorScaleOverflow)
	}
	product := new(big.Int).Mul(decimalBig(left), decimalBig(right))
	result, ok := decimalFromBig(product, uint8(scale))
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalDiv(left Decimal, right Decimal) Variant {
	if decimalIsZero(right) {
		return decimalErr(NumErrorDivisionByZero)
	}
	baseScale := int(left.Scale)
	if int(right.Scale) > baseScale {
		baseScale = int(right.Scale)
	}
	if decimalIsZero(left) {
		result, _ := decimalFromBig(new(big.Int), uint8(baseScale))
		return decimalOk(result)
	}
	var numerator, denominator *big.Int
	if right.Scale >= left.Scale {
		numerator = decimalBig(left)
		numerator.Mul(numerator, decimalPow10(int(right.Scale-left.Scale)))
		denominator = decimalBig(right)
	} else {
		numerator = decimalBig(left)
		denominator = decimalBig(right)
		denominator.Mul(denominator, decimalPow10(int(left.Scale-right.Scale)))
	}
	if denominator.Sign() < 0 {
		numerator.Neg(numerator)
		denominator.Neg(denominator)
	}
	divisor := new(big.Int).GCD(nil, nil, new(big.Int).Abs(numerator), denominator)
	numerator.Quo(numerator, divisor)
	denominator.Quo(denominator, divisor)

	rest := new(big.Int).Set(denominator)
	twos := 0
	for rest.Bit(0) == 0 {
		rest.Rsh(rest, 1)
		twos++
	}
	fives := 0
	remainder := new(big.Int)
	for {
		remainder.Mod(rest, decimalFive)
		if remainder.Sign() != 0 {
			break
		}
		rest.Quo(rest, decimalFive)
		fives++
	}
	if rest.Cmp(decimalOne) != 0 {
		return decimalErr(NumErrorNonTerminating)
	}
	required := twos
	if fives > required {
		required = fives
	}
	scale := baseScale
	if required > scale {
		scale = required
	}
	if scale > DecimalMaxScale {
		return decimalErr(NumErrorScaleOverflow)
	}
	coefficient := new(big.Int).Mul(numerator, decimalPow10(scale))
	coefficient.Quo(coefficient, denominator)
	result, ok := decimalFromBig(coefficient, uint8(scale))
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalRem(left Decimal, right Decimal) Variant {
	if decimalIsZero(right) {
		return decimalErr(NumErrorDivisionByZero)
	}
	scale := int(left.Scale)
	if int(right.Scale) > scale {
		scale = int(right.Scale)
	}
	leftAligned := decimalAligned(left, scale)
	rightAligned := decimalAligned(right, scale)
	if !decimalFitsI128(leftAligned) || !decimalFitsI128(rightAligned) {
		return decimalErr(NumErrorOverflow)
	}
	remainder := new(big.Int).Rem(leftAligned, rightAligned)
	result, ok := decimalFromBig(remainder, uint8(scale))
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalNeg(value Decimal) Variant {
	if decimalIsMin(value) {
		return decimalErr(NumErrorOverflow)
	}
	coefficient := new(big.Int).Neg(decimalBig(value))
	result, ok := decimalFromBig(coefficient, value.Scale)
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalAbs(value Decimal) Variant {
	if decimalIsMin(value) {
		return decimalErr(NumErrorOverflow)
	}
	coefficient := new(big.Int).Abs(decimalBig(value))
	result, ok := decimalFromBig(coefficient, value.Scale)
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

// --- Explicit rounding ------------------------------------------------------

func decimalRoundingTag(mode Variant) (string, bool) {
	switch mode.Tag {
	case "HalfEven", "HalfUp", "Trunc", "Floor", "Ceil":
		return mode.Tag, true
	default:
		return "", false
	}
}

func validDecimalRoundArgs(scale int64, mode Variant) (string, bool) {
	if scale < 0 || scale > DecimalMaxScale {
		return "", false
	}
	return decimalRoundingTag(mode)
}

// decimalRoundRational rounds (numerator / denominator) * 10^scale to an
// integer using the requested mode. denominator is normalized positive.
func decimalRoundRational(numerator *big.Int, denominator *big.Int, scale int, tag string) *big.Int {
	num := new(big.Int).Set(numerator)
	den := new(big.Int).Set(denominator)
	if den.Sign() < 0 {
		num.Neg(num)
		den.Neg(den)
	}
	num.Mul(num, decimalPow10(scale))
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
	switch tag {
	case "Trunc":
		rounded = new(big.Int).Set(quotient)
	case "Floor":
		if negative {
			rounded = new(big.Int).Add(quotient, decimalOne)
		} else {
			rounded = new(big.Int).Set(quotient)
		}
	case "Ceil":
		if negative {
			rounded = new(big.Int).Set(quotient)
		} else {
			rounded = new(big.Int).Add(quotient, decimalOne)
		}
	case "HalfEven":
		twice := new(big.Int).Lsh(remainder, 1)
		comparison := twice.Cmp(den)
		if comparison < 0 {
			rounded = new(big.Int).Set(quotient)
		} else if comparison > 0 {
			rounded = new(big.Int).Add(quotient, decimalOne)
		} else if quotient.Bit(0) == 1 {
			rounded = new(big.Int).Add(quotient, decimalOne)
		} else {
			rounded = new(big.Int).Set(quotient)
		}
	case "HalfUp":
		twice := new(big.Int).Lsh(remainder, 1)
		if twice.Cmp(den) >= 0 {
			rounded = new(big.Int).Add(quotient, decimalOne)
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

func decimalRoundedResult(coefficient *big.Int, scale int64) Variant {
	result, ok := decimalFromBig(coefficient, uint8(scale))
	if !ok {
		return decimalErr(NumErrorOverflow)
	}
	return decimalOk(result)
}

func DecimalRound(value Decimal, scale int64, mode Variant) Variant {
	tag, ok := validDecimalRoundArgs(scale, mode)
	if !ok {
		return decimalErr(NumErrorScaleOverflow)
	}
	coefficient := decimalBig(value)
	if int64(value.Scale) == scale {
		return decimalOk(value)
	}
	var rounded *big.Int
	if int64(value.Scale) < scale {
		rounded = new(big.Int).Mul(coefficient, decimalPow10(int(scale-int64(value.Scale))))
	} else {
		denominator := decimalPow10(int(int64(value.Scale) - scale))
		rounded = decimalRoundRational(coefficient, denominator, 0, tag)
	}
	return decimalRoundedResult(rounded, scale)
}

func DecimalAddRound(left Decimal, right Decimal, scale int64, mode Variant) Variant {
	tag, ok := validDecimalRoundArgs(scale, mode)
	if !ok {
		return decimalErr(NumErrorScaleOverflow)
	}
	common := int(left.Scale)
	if int(right.Scale) > common {
		common = int(right.Scale)
	}
	numerator := decimalAligned(left, common)
	numerator.Add(numerator, decimalAligned(right, common))
	denominator := decimalPow10(common)
	rounded := decimalRoundRational(numerator, denominator, int(scale), tag)
	return decimalRoundedResult(rounded, scale)
}

func DecimalSubRound(left Decimal, right Decimal, scale int64, mode Variant) Variant {
	tag, ok := validDecimalRoundArgs(scale, mode)
	if !ok {
		return decimalErr(NumErrorScaleOverflow)
	}
	common := int(left.Scale)
	if int(right.Scale) > common {
		common = int(right.Scale)
	}
	numerator := decimalAligned(left, common)
	numerator.Sub(numerator, decimalAligned(right, common))
	denominator := decimalPow10(common)
	rounded := decimalRoundRational(numerator, denominator, int(scale), tag)
	return decimalRoundedResult(rounded, scale)
}

func DecimalMulRound(left Decimal, right Decimal, scale int64, mode Variant) Variant {
	tag, ok := validDecimalRoundArgs(scale, mode)
	if !ok {
		return decimalErr(NumErrorScaleOverflow)
	}
	numerator := new(big.Int).Mul(decimalBig(left), decimalBig(right))
	denominator := decimalPow10(int(left.Scale) + int(right.Scale))
	rounded := decimalRoundRational(numerator, denominator, int(scale), tag)
	return decimalRoundedResult(rounded, scale)
}

func DecimalDivRound(left Decimal, right Decimal, scale int64, mode Variant) Variant {
	tag, ok := validDecimalRoundArgs(scale, mode)
	if !ok {
		return decimalErr(NumErrorScaleOverflow)
	}
	if decimalIsZero(right) {
		return decimalErr(NumErrorDivisionByZero)
	}
	numerator := decimalBig(left)
	numerator.Mul(numerator, decimalPow10(int(right.Scale)))
	denominator := decimalBig(right)
	denominator.Mul(denominator, decimalPow10(int(left.Scale)))
	rounded := decimalRoundRational(numerator, denominator, int(scale), tag)
	return decimalRoundedResult(rounded, scale)
}

// --- Parsing and JSON formatting -------------------------------------------

func parseDecimalExponent(digits string, negative bool) int64 {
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

func isDecimalDigit(ch byte) bool {
	return ch >= '0' && ch <= '9'
}

func DecimalParseRaw(text string) (Decimal, bool) {
	if text == "" {
		return Decimal{}, false
	}
	index := 0
	negative := false
	if text[index] == '+' || text[index] == '-' {
		negative = text[index] == '-'
		index++
	}
	intStart := index
	for index < len(text) && isDecimalDigit(text[index]) {
		index++
	}
	if index == intStart {
		return Decimal{}, false
	}
	intPart := text[intStart:index]
	fracPart := ""
	if index < len(text) && text[index] == '.' {
		index++
		fracStart := index
		for index < len(text) && isDecimalDigit(text[index]) {
			index++
		}
		if index == fracStart {
			return Decimal{}, false
		}
		fracPart = text[fracStart:index]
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
		for index < len(text) && isDecimalDigit(text[index]) {
			index++
		}
		if index == expStart {
			return Decimal{}, false
		}
		exponent = parseDecimalExponent(text[expStart:index], expNegative)
	}
	if index != len(text) {
		return Decimal{}, false
	}

	scale := int64(len(fracPart)) - exponent
	digits := strings.TrimLeft(intPart+fracPart, "0")
	if digits == "" {
		if scale < 0 {
			return Decimal{Lo: 0, Hi: 0, Scale: 0}, true
		}
		if scale > DecimalMaxScale {
			return Decimal{Lo: 0, Hi: 0, Scale: DecimalMaxScale}, true
		}
		return Decimal{Lo: 0, Hi: 0, Scale: uint8(scale)}, true
	}
	if scale > DecimalMaxScale {
		excess := scale - DecimalMaxScale
		trailing := 0
		for trailing < len(digits) && digits[len(digits)-1-trailing] == '0' {
			trailing++
		}
		if int64(trailing) < excess {
			return Decimal{}, false
		}
		digits = digits[:len(digits)-int(excess)]
		scale = DecimalMaxScale
	}
	if scale < 0 {
		shift := -scale
		if shift > 39 || int64(len(digits))+shift > 39 {
			return Decimal{}, false
		}
		digits += strings.Repeat("0", int(shift))
		coefficient, ok := new(big.Int).SetString(digits, 10)
		if !ok {
			return Decimal{}, false
		}
		if negative {
			coefficient.Neg(coefficient)
		}
		return decimalFromBig(coefficient, 0)
	}
	if len(digits) > 39 {
		return Decimal{}, false
	}
	coefficient, ok := new(big.Int).SetString(digits, 10)
	if !ok {
		return Decimal{}, false
	}
	if negative {
		coefficient.Neg(coefficient)
	}
	return decimalFromBig(coefficient, uint8(scale))
}

func DecimalParse(text string) Variant {
	value, ok := DecimalParseRaw(text)
	if !ok {
		return None()
	}
	return Some(value)
}

func DecimalJSONString(value Decimal) string {
	if value.Scale > 0 {
		return value.LtDisplay()
	}
	return value.LtDisplay() + "e0"
}
