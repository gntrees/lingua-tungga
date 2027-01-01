// Package lt is the Lingua Tungga runtime (fixed-width integers).
package lt

import (
	"math/big"
	"math/bits"
)

// --- Fixed-width native helpers (<= 64 bits) -------------------------------

type SignedFixed interface {
	~int8 | ~int16 | ~int32 | ~int64
}

type UnsignedFixed interface {
	~uint8 | ~uint16 | ~uint32 | ~uint64
}

func fixedSignedBounds(bits uint) (int64, int64) {
	if bits == 64 {
		return -1 << 63, 1<<63 - 1
	}
	half := int64(1) << (bits - 1)
	return -half, half - 1
}

func fixedUnsignedMax(bits uint) uint64 {
	if bits == 64 {
		return ^uint64(0)
	}
	return (uint64(1) << bits) - 1
}

func FixedAddSigned[T SignedFixed](a, b T, bits uint) Variant {
	x, y := int64(a), int64(b)
	lo, hi := fixedSignedBounds(bits)
	if (y > 0 && x > hi-y) || (y < 0 && x < lo-y) {
		return Err(NumErrorOverflow)
	}
	return Ok(T(x + y))
}

func FixedSubSigned[T SignedFixed](a, b T, bits uint) Variant {
	x, y := int64(a), int64(b)
	lo, hi := fixedSignedBounds(bits)
	if (y > 0 && x < lo+y) || (y < 0 && x > hi+y) {
		return Err(NumErrorOverflow)
	}
	return Ok(T(x - y))
}

func FixedMulSigned[T SignedFixed](a, b T, bits uint) Variant {
	x, y := int64(a), int64(b)
	product := new(big.Int).Mul(big.NewInt(x), big.NewInt(y))
	lo, hi := fixedSignedBounds(bits)
	if product.Cmp(big.NewInt(lo)) < 0 || product.Cmp(big.NewInt(hi)) > 0 {
		return Err(NumErrorOverflow)
	}
	return Ok(T(product.Int64()))
}

func FixedDivSigned[T SignedFixed](a, b T, bits uint) Variant {
	x, y := int64(a), int64(b)
	if y == 0 {
		return Err(NumErrorDivisionByZero)
	}
	lo, _ := fixedSignedBounds(bits)
	if x == lo && y == -1 {
		return Err(NumErrorOverflow)
	}
	return Ok(T(x / y))
}

func FixedRemSigned[T SignedFixed](a, b T, bits uint) Variant {
	x, y := int64(a), int64(b)
	if y == 0 {
		return Err(NumErrorDivisionByZero)
	}
	lo, _ := fixedSignedBounds(bits)
	if x == lo && y == -1 {
		return Ok(T(0))
	}
	return Ok(T(x % y))
}

func FixedNegSigned[T SignedFixed](a T, bits uint) Variant {
	x := int64(a)
	lo, _ := fixedSignedBounds(bits)
	if x == lo {
		return Err(NumErrorOverflow)
	}
	return Ok(T(-x))
}

func FixedAbsSigned[T SignedFixed](a T, bits uint) Variant {
	x := int64(a)
	if x < 0 {
		lo, _ := fixedSignedBounds(bits)
		if x == lo { return Err(NumErrorOverflow) }
		return Ok(T(-x))
	}
	return Ok(a)
}

func FixedAbsUnsigned[T UnsignedFixed](a T, bits uint) Variant {
	_ = bits
	return Ok(a)
}

func FixedAddUnsigned[T UnsignedFixed](a, b T, bits uint) Variant {
	x, y := uint64(a), uint64(b)
	if x > fixedUnsignedMax(bits)-y {
		return Err(NumErrorOverflow)
	}
	return Ok(T(x + y))
}

func FixedSubUnsigned[T UnsignedFixed](a, b T, bits uint) Variant {
	x, y := uint64(a), uint64(b)
	if x < y {
		return Err(NumErrorOverflow)
	}
	return Ok(T(x - y))
}

func FixedMulUnsigned[T UnsignedFixed](a, b T, bits uint) Variant {
	x, y := uint64(a), uint64(b)
	if x == 0 || y == 0 {
		return Ok(T(0))
	}
	if x > fixedUnsignedMax(bits)/y {
		return Err(NumErrorOverflow)
	}
	return Ok(T(x * y))
}

func FixedDivUnsigned[T UnsignedFixed](a, b T, bits uint) Variant {
	_ = bits
	x, y := uint64(a), uint64(b)
	if y == 0 {
		return Err(NumErrorDivisionByZero)
	}
	return Ok(T(x / y))
}

func FixedRemUnsigned[T UnsignedFixed](a, b T, bits uint) Variant {
	_ = bits
	x, y := uint64(a), uint64(b)
	if y == 0 {
		return Err(NumErrorDivisionByZero)
	}
	return Ok(T(x % y))
}

func FixedNegUnsigned[T UnsignedFixed](a T, bits uint) Variant {
	_ = bits
	if uint64(a) == 0 {
		return Ok(T(0))
	}
	return Err(NumErrorOverflow)
}

// --- Fixed conversion helpers (native) --------------------------------------

func FixedTrySignedToSigned[To SignedFixed](v int64, bits uint) Variant {
	lo, hi := fixedSignedBounds(bits)
	if v < lo || v > hi {
		return None()
	}
	return Some(To(v))
}

func FixedTrySignedToUnsigned[To UnsignedFixed](v int64, bits uint) Variant {
	if v < 0 || uint64(v) > fixedUnsignedMax(bits) {
		return None()
	}
	return Some(To(uint64(v)))
}

func FixedTryUnsignedToSigned[To SignedFixed](v uint64, bits uint) Variant {
	_, hi := fixedSignedBounds(bits)
	if v > uint64(hi) {
		return None()
	}
	return Some(To(int64(v)))
}

func FixedTryUnsignedToUnsigned[To UnsignedFixed](v uint64, bits uint) Variant {
	if v > fixedUnsignedMax(bits) {
		return None()
	}
	return Some(To(v))
}

// --- Portable multi-limb 128-bit integers ----------------------------------

type I128 struct {
	Hi uint64
	Lo uint64
}

type U128 struct {
	Hi uint64
	Lo uint64
}

func I128FromBits(hi, lo uint64) I128 { return I128{Hi: hi, Lo: lo} }
func U128FromBits(hi, lo uint64) U128 { return U128{Hi: hi, Lo: lo} }

func I128FromInt64(value int64) I128 {
	if value < 0 {
		return I128{Hi: ^uint64(0), Lo: uint64(value)}
	}
	return I128{Hi: 0, Lo: uint64(value)}
}

func I128FromUint64(value uint64) I128 { return I128{Hi: 0, Lo: value} }

func U128FromInt64(value int64) U128 {
	if value < 0 {
		return U128{Hi: ^uint64(0), Lo: uint64(value)}
	}
	return U128{Hi: 0, Lo: uint64(value)}
}

func U128FromUint64(value uint64) U128 { return U128{Hi: 0, Lo: value} }

func I128ToU128(value I128) U128 { return U128{Hi: value.Hi, Lo: value.Lo} }
func U128ToI128(value U128) I128 { return I128{Hi: value.Hi, Lo: value.Lo} }

func u128Cmp(a, b U128) int {
	if a.Hi < b.Hi {
		return -1
	}
	if a.Hi > b.Hi {
		return 1
	}
	if a.Lo < b.Lo {
		return -1
	}
	if a.Lo > b.Lo {
		return 1
	}
	return 0
}

func i128Cmp(a, b I128) int {
	ah, bh := int64(a.Hi), int64(b.Hi)
	if ah < bh {
		return -1
	}
	if ah > bh {
		return 1
	}
	if a.Lo < b.Lo {
		return -1
	}
	if a.Lo > b.Lo {
		return 1
	}
	return 0
}

func u128IsZero(v U128) bool { return v.Hi == 0 && v.Lo == 0 }

func u128Neg(v U128) U128 {
	lo, borrow := bits.Sub64(0, v.Lo, 0)
	hi, _ := bits.Sub64(0, v.Hi, borrow)
	return U128{Hi: hi, Lo: lo}
}

func i128IsNegative(v I128) bool { return v.Hi>>63 != 0 }

func u128Add(a, b U128) (U128, bool) {
	lo, carry := bits.Add64(a.Lo, b.Lo, 0)
	hi, carry2 := bits.Add64(a.Hi, b.Hi, carry)
	return U128{Hi: hi, Lo: lo}, carry2 != 0
}

func u128Sub(a, b U128) (U128, bool) {
	lo, borrow := bits.Sub64(a.Lo, b.Lo, 0)
	hi, borrow2 := bits.Sub64(a.Hi, b.Hi, borrow)
	return U128{Hi: hi, Lo: lo}, borrow2 != 0
}

func u128Mul(a, b U128) (U128, bool) {
	al := [4]uint32{uint32(a.Lo), uint32(a.Lo >> 32), uint32(a.Hi), uint32(a.Hi >> 32)}
	bl := [4]uint32{uint32(b.Lo), uint32(b.Lo >> 32), uint32(b.Hi), uint32(b.Hi >> 32)}
	var rl [8]uint32
	for i := 0; i < 4; i++ {
		var carry uint64
		for j := 0; j < 4; j++ {
			cur := uint64(al[i])*uint64(bl[j]) + uint64(rl[i+j]) + carry
			rl[i+j] = uint32(cur)
			carry = cur >> 32
		}
		k := i + 4
		for carry != 0 && k < 8 {
			cur := uint64(rl[k]) + carry
			rl[k] = uint32(cur)
			carry = cur >> 32
			k++
		}
	}
	overflow := rl[4]|rl[5]|rl[6]|rl[7] != 0
	lo := uint64(rl[0]) | uint64(rl[1])<<32
	hi := uint64(rl[2]) | uint64(rl[3])<<32
	return U128{Hi: hi, Lo: lo}, overflow
}

func u128DivMod(num, den U128) (U128, U128) {
	var q U128
	var rem [3]uint64
	for bit := 127; bit >= 0; bit-- {
		var input uint64
		if bit >= 64 {
			input = (num.Hi >> uint(bit-64)) & 1
		} else {
			input = (num.Lo >> uint(bit)) & 1
		}
		high := (rem[2] << 1) | (rem[1] >> 63)
		mid := (rem[1] << 1) | (rem[0] >> 63)
		low := (rem[0] << 1) | input
		rem[0], rem[1], rem[2] = low, mid, high
		if rem[2] != 0 || rem[1] > den.Hi || (rem[1] == den.Hi && rem[0] >= den.Lo) {
			lo, borrow := bits.Sub64(rem[0], den.Lo, 0)
			hi, borrow2 := bits.Sub64(rem[1], den.Hi, borrow)
			rem[0], rem[1] = lo, hi
			rem[2] -= borrow2
			if bit >= 64 {
				q.Hi |= uint64(1) << uint(bit-64)
			} else {
				q.Lo |= uint64(1) << uint(bit)
			}
		}
	}
	return q, U128{Hi: rem[1], Lo: rem[0]}
}

func u128DivModSmall(v U128, divisor uint64) (U128, uint64) {
	qHi, rem := bits.Div64(0, v.Hi, divisor)
	qLo, rem := bits.Div64(rem, v.Lo, divisor)
	return U128{Hi: qHi, Lo: qLo}, rem
}

func u128Decimal(v U128) string {
	if u128IsZero(v) {
		return "0"
	}
	var digits [40]byte
	index := len(digits)
	for !u128IsZero(v) {
		var rem uint64
		v, rem = u128DivModSmall(v, 10)
		index--
		digits[index] = byte('0' + rem)
	}
	return string(digits[index:])
}

func i128Magnitude(v I128) U128 {
	if i128IsNegative(v) {
		return u128Neg(U128{Hi: v.Hi, Lo: v.Lo})
	}
	return U128{Hi: v.Hi, Lo: v.Lo}
}

func i128Decimal(v I128) string {
	if i128IsNegative(v) {
		return "-" + u128Decimal(i128Magnitude(v))
	}
	return u128Decimal(U128{Hi: v.Hi, Lo: v.Lo})
}

func (v I128) String() string    { return i128Decimal(v) }
func (v I128) LtDisplay() string { return i128Decimal(v) }
func (v I128) LtEq(other any) bool {
	o, ok := other.(I128)
	return ok && v == o
}
func (v I128) LtCmp(other any) int {
	o, ok := other.(I128)
	if !ok {
		return 0
	}
	return i128Cmp(v, o)
}

func (v U128) String() string    { return u128Decimal(v) }
func (v U128) LtDisplay() string { return u128Decimal(v) }
func (v U128) LtEq(other any) bool {
	o, ok := other.(U128)
	return ok && v == o
}
func (v U128) LtCmp(other any) int {
	o, ok := other.(U128)
	if !ok {
		return 0
	}
	return u128Cmp(v, o)
}

func U128Add(a, b U128) Variant {
	sum, overflow := u128Add(a, b)
	if overflow {
		return Err(NumErrorOverflow)
	}
	return Ok(sum)
}

func U128Sub(a, b U128) Variant {
	diff, borrow := u128Sub(a, b)
	if borrow {
		return Err(NumErrorOverflow)
	}
	return Ok(diff)
}

func U128Mul(a, b U128) Variant {
	product, overflow := u128Mul(a, b)
	if overflow {
		return Err(NumErrorOverflow)
	}
	return Ok(product)
}

func U128Div(a, b U128) Variant {
	if u128IsZero(b) {
		return Err(NumErrorDivisionByZero)
	}
	q, _ := u128DivMod(a, b)
	return Ok(q)
}

func U128Rem(a, b U128) Variant {
	if u128IsZero(b) {
		return Err(NumErrorDivisionByZero)
	}
	_, r := u128DivMod(a, b)
	return Ok(r)
}

func U128Neg(a U128) Variant {
	if u128IsZero(a) {
		return Ok(a)
	}
	return Err(NumErrorOverflow)
}

func I128Abs(a I128) Variant {
	if a.Hi>>63 == 0 { return Ok(a) }
	return I128Neg(a)
}

func U128Abs(a U128) Variant { return Ok(a) }

func I128Add(a, b I128) Variant {
	lo, carry := bits.Add64(a.Lo, b.Lo, 0)
	hi, _ := bits.Add64(a.Hi, b.Hi, carry)
	if (a.Hi^b.Hi)&(1<<63) == 0 && (hi^a.Hi)&(1<<63) != 0 {
		return Err(NumErrorOverflow)
	}
	return Ok(I128{Hi: hi, Lo: lo})
}

func I128Sub(a, b I128) Variant {
	lo, borrow := bits.Sub64(a.Lo, b.Lo, 0)
	hi, _ := bits.Sub64(a.Hi, b.Hi, borrow)
	if (a.Hi^b.Hi)&(1<<63) != 0 && (hi^a.Hi)&(1<<63) != 0 {
		return Err(NumErrorOverflow)
	}
	return Ok(I128{Hi: hi, Lo: lo})
}

func I128Mul(a, b I128) Variant {
	if a == (I128{}) || b == (I128{}) {
		return Ok(I128{})
	}
	neg := i128IsNegative(a) != i128IsNegative(b)
	product, overflow := u128Mul(i128Magnitude(a), i128Magnitude(b))
	if overflow {
		return Err(NumErrorOverflow)
	}
	if neg {
		limit := U128{Hi: 0x8000000000000000, Lo: 0}
		if u128Cmp(product, limit) > 0 {
			return Err(NumErrorOverflow)
		}
		negated := u128Neg(product)
		return Ok(I128{Hi: negated.Hi, Lo: negated.Lo})
	}
	limit := U128{Hi: 0x7fffffffffffffff, Lo: ^uint64(0)}
	if u128Cmp(product, limit) > 0 {
		return Err(NumErrorOverflow)
	}
	return Ok(I128{Hi: product.Hi, Lo: product.Lo})
}

func I128Div(a, b I128) Variant {
	if b == (I128{}) {
		return Err(NumErrorDivisionByZero)
	}
	min := I128{Hi: 0x8000000000000000, Lo: 0}
	if a == min && b == (I128{Hi: ^uint64(0), Lo: ^uint64(0)}) {
		return Err(NumErrorOverflow)
	}
	q, _ := u128DivMod(i128Magnitude(a), i128Magnitude(b))
	if i128IsNegative(a) != i128IsNegative(b) {
		q = u128Neg(q)
	}
	return Ok(I128{Hi: q.Hi, Lo: q.Lo})
}

func I128Rem(a, b I128) Variant {
	if b == (I128{}) {
		return Err(NumErrorDivisionByZero)
	}
	min := I128{Hi: 0x8000000000000000, Lo: 0}
	if a == min && b == (I128{Hi: ^uint64(0), Lo: ^uint64(0)}) {
		return Ok(I128{})
	}
	_, r := u128DivMod(i128Magnitude(a), i128Magnitude(b))
	if i128IsNegative(a) {
		r = u128Neg(r)
	}
	return Ok(I128{Hi: r.Hi, Lo: r.Lo})
}

func I128Neg(a I128) Variant {
	min := I128{Hi: 0x8000000000000000, Lo: 0}
	if a == min {
		return Err(NumErrorOverflow)
	}
	negated := u128Neg(U128{Hi: a.Hi, Lo: a.Lo})
	return Ok(I128{Hi: negated.Hi, Lo: negated.Lo})
}

func I128BitAnd(a, b I128) I128 { return I128{Hi: a.Hi & b.Hi, Lo: a.Lo & b.Lo} }
func I128BitOr(a, b I128) I128  { return I128{Hi: a.Hi | b.Hi, Lo: a.Lo | b.Lo} }
func I128BitXor(a, b I128) I128 { return I128{Hi: a.Hi ^ b.Hi, Lo: a.Lo ^ b.Lo} }
func I128BitNot(a I128) I128    { return I128{Hi: ^a.Hi, Lo: ^a.Lo} }

func U128BitAnd(a, b U128) U128 { return U128{Hi: a.Hi & b.Hi, Lo: a.Lo & b.Lo} }
func U128BitOr(a, b U128) U128  { return U128{Hi: a.Hi | b.Hi, Lo: a.Lo | b.Lo} }
func U128BitXor(a, b U128) U128 { return U128{Hi: a.Hi ^ b.Hi, Lo: a.Lo ^ b.Lo} }
func U128BitNot(a U128) U128    { return U128{Hi: ^a.Hi, Lo: ^a.Lo} }

func u128Shl(a U128, count uint64) U128 {
	shift := uint(count % 128)
	if shift == 0 {
		return a
	}
	if shift < 64 {
		return U128{Hi: (a.Hi << shift) | (a.Lo >> (64 - shift)), Lo: a.Lo << shift}
	}
	return U128{Hi: a.Lo << (shift - 64), Lo: 0}
}

func u128Shr(a U128, count uint64) U128 {
	shift := uint(count % 128)
	if shift == 0 {
		return a
	}
	if shift < 64 {
		return U128{Hi: a.Hi >> shift, Lo: (a.Lo >> shift) | (a.Hi << (64 - shift))}
	}
	return U128{Hi: 0, Lo: a.Hi >> (shift - 64)}
}

func I128Shl(a I128, count uint64) I128 {
	out := u128Shl(U128{Hi: a.Hi, Lo: a.Lo}, count)
	return I128{Hi: out.Hi, Lo: out.Lo}
}

func I128Shr(a I128, count uint64) I128 {
	shift := uint(count % 128)
	if shift == 0 {
		return a
	}
	logical := u128Shr(U128{Hi: a.Hi, Lo: a.Lo}, count)
	hi, lo := logical.Hi, logical.Lo
	if i128IsNegative(a) {
		if shift < 64 {
			hi |= ^uint64(0) << (64 - shift)
		} else {
			hi = ^uint64(0)
			rem := shift - 64
			if rem > 0 {
				lo |= ^uint64(0) << (64 - rem)
			}
		}
	}
	return I128{Hi: hi, Lo: lo}
}

func U128Shl(a U128, count uint64) U128 { return u128Shl(a, count) }
func U128Shr(a U128, count uint64) U128 { return u128Shr(a, count) }

// --- 128-bit conversions and try-conversions --------------------------------

func I128TryFromInt64(v int64) Variant   { return Some(I128FromInt64(v)) }
func I128TryFromUint64(v uint64) Variant { return Some(I128FromUint64(v)) }
func U128TryFromInt64(v int64) Variant {
	if v < 0 {
		return None()
	}
	return Some(U128FromUint64(uint64(v)))
}
func U128TryFromUint64(v uint64) Variant { return Some(U128FromUint64(v)) }

func I128TryToU128(v I128) Variant {
	if i128IsNegative(v) {
		return None()
	}
	return Some(I128ToU128(v))
}

func U128TryToI128(v U128) Variant {
	limit := U128{Hi: 0x7fffffffffffffff, Lo: ^uint64(0)}
	if u128Cmp(v, limit) > 0 {
		return None()
	}
	return Some(U128ToI128(v))
}

func I128TryToSigned[To SignedFixed](v I128, bitCount uint) Variant {
	lo, hi := fixedSignedBounds(bitCount)
	if i128Cmp(v, I128FromInt64(lo)) < 0 || i128Cmp(v, I128FromInt64(hi)) > 0 {
		return None()
	}
	return Some(To(int64(v.Lo)))
}

func I128TryToUnsigned[To UnsignedFixed](v I128, bitCount uint) Variant {
	if i128IsNegative(v) {
		return None()
	}
	max := fixedUnsignedMax(bitCount)
	if u128Cmp(U128{Hi: v.Hi, Lo: v.Lo}, U128FromUint64(max)) > 0 {
		return None()
	}
	return Some(To(v.Lo))
}

func U128TryToSigned[To SignedFixed](v U128, bitCount uint) Variant {
	_, hi := fixedSignedBounds(bitCount)
	if u128Cmp(v, U128FromUint64(uint64(hi))) > 0 {
		return None()
	}
	return Some(To(int64(v.Lo)))
}

func U128TryToUnsigned[To UnsignedFixed](v U128, bitCount uint) Variant {
	max := fixedUnsignedMax(bitCount)
	if u128Cmp(v, U128FromUint64(max)) > 0 {
		return None()
	}
	return Some(To(v.Lo))
}

// --- Bytes endian helpers ----------------------------------------------------

func bytesEndianBounds(value []byte, offset uint64, width uint) (int, int, bool) {
	if offset > uint64(len(value)) || uint64(width) > uint64(len(value))-offset {
		return 0, 0, false
	}
	start := int(offset)
	return start, start + int(width), true
}

func readEndianRaw(value []byte, start int, width int, little bool) uint64 {
	var raw uint64
	if little {
		for i := width - 1; i >= 0; i-- {
			raw = (raw << 8) | uint64(value[start+i])
		}
	} else {
		for i := 0; i < width; i++ {
			raw = (raw << 8) | uint64(value[start+i])
		}
	}
	return raw
}

func BytesGetSigned[T SignedFixed](value []byte, offset uint64, bitCount uint, little bool) Variant {
	width := int(bitCount / 8)
	start, _, ok := bytesEndianBounds(value, offset, uint(width))
	if !ok {
		return None()
	}
	raw := readEndianRaw(value, start, width, little)
	if bitCount < 64 && raw&(uint64(1)<<(bitCount-1)) != 0 {
		raw |= ^uint64(0) << bitCount
	}
	return Some(T(int64(raw)))
}

func BytesGetUnsigned[T UnsignedFixed](value []byte, offset uint64, bitCount uint, little bool) Variant {
	width := int(bitCount / 8)
	start, _, ok := bytesEndianBounds(value, offset, uint(width))
	if !ok {
		return None()
	}
	raw := readEndianRaw(value, start, width, little)
	return Some(T(raw))
}

func bytesPutRaw(value []byte, start int, width int, raw uint64, little bool) {
	for i := 0; i < width; i++ {
		byteValue := byte(raw & 0xff)
		raw >>= 8
		if little {
			value[start+i] = byteValue
		} else {
			value[start+width-1-i] = byteValue
		}
	}
}

func BytesPutSigned[T SignedFixed](value []byte, offset uint64, item T, bitCount uint, little bool) Variant {
	width := int(bitCount / 8)
	start, _, ok := bytesEndianBounds(value, offset, uint(width))
	if !ok {
		return None()
	}
	out := append([]byte(nil), value...)
	bytesPutRaw(out, start, width, uint64(int64(item)), little)
	return Some(out)
}

func BytesPutUnsigned[T UnsignedFixed](value []byte, offset uint64, item T, bitCount uint, little bool) Variant {
	width := int(bitCount / 8)
	start, _, ok := bytesEndianBounds(value, offset, uint(width))
	if !ok {
		return None()
	}
	out := append([]byte(nil), value...)
	bytesPutRaw(out, start, width, uint64(item), little)
	return Some(out)
}

func bytesReadU128(value []byte, start int, little bool) U128 {
	var limbs [16]byte
	if little {
		copy(limbs[:], value[start:start+16])
	} else {
		for i := 0; i < 16; i++ {
			limbs[15-i] = value[start+i]
		}
	}
	lo := uint64(limbs[0]) | uint64(limbs[1])<<8 | uint64(limbs[2])<<16 | uint64(limbs[3])<<24 |
		uint64(limbs[4])<<32 | uint64(limbs[5])<<40 | uint64(limbs[6])<<48 | uint64(limbs[7])<<56
	hi := uint64(limbs[8]) | uint64(limbs[9])<<8 | uint64(limbs[10])<<16 | uint64(limbs[11])<<24 |
		uint64(limbs[12])<<32 | uint64(limbs[13])<<40 | uint64(limbs[14])<<48 | uint64(limbs[15])<<56
	return U128{Hi: hi, Lo: lo}
}

func bytesWriteU128(value []byte, start int, raw U128, little bool) {
	var limbs [16]byte
	for i := 0; i < 8; i++ {
		limbs[i] = byte(raw.Lo >> uint(8*i))
		limbs[8+i] = byte(raw.Hi >> uint(8*i))
	}
	if little {
		copy(value[start:start+16], limbs[:])
	} else {
		for i := 0; i < 16; i++ {
			value[start+i] = limbs[15-i]
		}
	}
}

func BytesGetU128(value []byte, offset uint64, little bool) Variant {
	start, _, ok := bytesEndianBounds(value, offset, 16)
	if !ok {
		return None()
	}
	return Some(bytesReadU128(value, start, little))
}

func BytesGetI128(value []byte, offset uint64, little bool) Variant {
	start, _, ok := bytesEndianBounds(value, offset, 16)
	if !ok {
		return None()
	}
	raw := bytesReadU128(value, start, little)
	return Some(I128{Hi: raw.Hi, Lo: raw.Lo})
}

func BytesPutU128(value []byte, offset uint64, item U128, little bool) Variant {
	start, _, ok := bytesEndianBounds(value, offset, 16)
	if !ok {
		return None()
	}
	out := append([]byte(nil), value...)
	bytesWriteU128(out, start, item, little)
	return Some(out)
}

func BytesPutI128(value []byte, offset uint64, item I128, little bool) Variant {
	start, _, ok := bytesEndianBounds(value, offset, 16)
	if !ok {
		return None()
	}
	out := append([]byte(nil), value...)
	bytesWriteU128(out, start, U128{Hi: item.Hi, Lo: item.Lo}, little)
	return Some(out)
}
