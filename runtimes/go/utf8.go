// Package lt is the Lingua Tungga runtime (text/utf8).
package lt

import (
	"fmt"
	"math/big"
	"strconv"
	"strings"
	"unicode/utf8"
)

// --- Encoded text type methods ---------------------------------------------

func (v Ascii) LtDisplay() string { return string(v) }
func (v Ascii) String() string    { return string(v) }
func (v Utf8) LtDisplay() string  { return string(v) }
func (v Utf8) String() string     { return string(v) }
func (v Utf16) LtDisplay() string { return utf16_display(v) }
func (v Utf16) String() string    { return utf16_display(v) }
func (v Utf32) LtDisplay() string { return utf32_display(v) }
func (v Utf32) String() string    { return utf32_display(v) }

func utf16_display(value Utf16) string {
	points := make([]rune, 0, len(value))
	for index := 0; index < len(value); index++ {
		unit := value[index]
		if unit >= 0xD800 && unit <= 0xDBFF && index+1 < len(value) && value[index+1] >= 0xDC00 && value[index+1] <= 0xDFFF {
			cp := 0x10000 + (rune(unit-0xD800) << 10) + rune(value[index+1]-0xDC00)
			points = append(points, cp)
			index++
			continue
		}
		if unit >= 0xD800 && unit <= 0xDFFF {
			points = append(points, 0xFFFD)
		} else {
			points = append(points, rune(unit))
		}
	}
	return string(points)
}

func utf32_display(value Utf32) string {
	points := make([]rune, 0, len(value))
	for _, cp := range value {
		if cp < 0 || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF) {
			points = append(points, 0xFFFD)
		} else {
			points = append(points, cp)
		}
	}
	return string(points)
}

// --- Unit operations -------------------------------------------------------

func AsciiLen(value Ascii) uint64 { return uint64(len(value)) }

func clampRange(length, start, end uint64) (uint64, uint64) {
	if start > length {
		start = length
	}
	if end > length {
		end = length
	}
	if start > end {
		start = end
	}
	return start, end
}

func AsciiSlice(value Ascii, start, end uint64) Ascii {
	from, to := clampRange(uint64(len(value)), start, end)
	return Ascii(string(value[from:to]))
}

func AsciiGet(value Ascii, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(uint8(value[index]))
}

func AsciiIndex(value Ascii, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(Ascii(value[index : index+1]))
}

func AsciiChars(value Ascii) []Ascii {
	out := make([]Ascii, len(value))
	for index := range value {
		out[index] = Ascii(value[index : index+1])
	}
	return out
}

func Utf16Len(value Utf16) uint64 { return uint64(len(value)) }

func Utf16Slice(value Utf16, start, end uint64) Utf16 {
	from, to := clampRange(uint64(len(value)), start, end)
	out := make(Utf16, to-from)
	copy(out, value[from:to])
	return out
}

func Utf16Get(value Utf16, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(uint16(value[index]))
}

func Utf16Index(value Utf16, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(Utf16{value[index]})
}

func Utf16Chars(value Utf16) []Utf16 {
	out := make([]Utf16, len(value))
	for index, unit := range value {
		out[index] = Utf16{unit}
	}
	return out
}

func Utf32Len(value Utf32) uint64 { return uint64(len(value)) }

func Utf32Slice(value Utf32, start, end uint64) Utf32 {
	from, to := clampRange(uint64(len(value)), start, end)
	out := make(Utf32, to-from)
	copy(out, value[from:to])
	return out
}

func Utf32Get(value Utf32, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(uint32(value[index]))
}

func Utf32Index(value Utf32, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(Utf32{value[index]})
}

func Utf32Chars(value Utf32) []Utf32 {
	out := make([]Utf32, len(value))
	for index, cp := range value {
		out[index] = Utf32{cp}
	}
	return out
}

// --- Conversions -----------------------------------------------------------

func ascii_points(value Ascii) ([]rune, bool) {
	points := make([]rune, 0, len(value))
	for index := 0; index < len(value); index++ {
		if value[index] > 0x7F {
			return nil, false
		}
		points = append(points, rune(value[index]))
	}
	return points, true
}

func utf8_points(value Utf8) ([]rune, bool) {
	if !utf8.ValidString(string(value)) {
		return nil, false
	}
	return []rune(string(value)), true
}

func utf16_points(value Utf16) ([]rune, bool) {
	points := make([]rune, 0, len(value))
	for index := 0; index < len(value); index++ {
		unit := value[index]
		if unit >= 0xD800 && unit <= 0xDBFF {
			if index+1 >= len(value) || value[index+1] < 0xDC00 || value[index+1] > 0xDFFF {
				return nil, false
			}
			cp := 0x10000 + (rune(unit-0xD800) << 10) + rune(value[index+1]-0xDC00)
			points = append(points, cp)
			index++
			continue
		}
		if unit >= 0xDC00 && unit <= 0xDFFF {
			return nil, false
		}
		points = append(points, rune(unit))
	}
	return points, true
}

func utf32_points(value Utf32) ([]rune, bool) {
	points := make([]rune, 0, len(value))
	for _, cp := range value {
		if cp < 0 || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF) {
			return nil, false
		}
		points = append(points, cp)
	}
	return points, true
}

func points_utf16(points []rune) Utf16 {
	out := make(Utf16, 0, len(points))
	for _, cp := range points {
		if cp <= 0xFFFF {
			out = append(out, uint16(cp))
		} else {
			cp -= 0x10000
			out = append(out, uint16(0xD800+(cp>>10)), uint16(0xDC00+(cp&0x3FF)))
		}
	}
	return out
}

func text_points(kind string, value any) ([]rune, bool) {
	switch kind {
	case "ascii":
		if v, ok := value.(Ascii); ok {
			return ascii_points(v)
		}
		if v, ok := value.(string); ok {
			return ascii_points(Ascii(v))
		}
	case "utf8":
		if v, ok := value.(Utf8); ok {
			return utf8_points(v)
		}
		if v, ok := value.(string); ok {
			return utf8_points(Utf8(v))
		}
	case "utf16":
		if v, ok := value.(Utf16); ok {
			return utf16_points(v)
		}
	case "utf32":
		if v, ok := value.(Utf32); ok {
			return utf32_points(v)
		}
	}
	return nil, false
}

func TextConvert(from, to string, value any) Variant {
	if from == "utf16" && to == "utf16" {
		if v, ok := value.(Utf16); ok {
			out := make(Utf16, len(v))
			copy(out, v)
			return Some(out)
		}
	}
	points, ok := text_points(from, value)
	if !ok {
		return None()
	}
	if to == "ascii" {
		for _, cp := range points {
			if cp > 0x7F {
				return None()
			}
		}
		var b strings.Builder
		for _, cp := range points {
			b.WriteByte(byte(cp))
		}
		return Some(Ascii(b.String()))
	}
	if to == "utf16" {
		return Some(points_utf16(points))
	}
	text := string(points)
	if to == "utf32" {
		return Some(Utf32(points))
	}
	return Some(Utf8(text))
}

func text_to_bytes_raw(source, endian string, value any) ([]byte, bool) {
	little := endian != "be"
	if source == "utf16" {
		// Utf16 preserves unpaired surrogates, so serialize its code units
		// directly instead of routing through scalar validation.
		units, ok := value.(Utf16)
		if !ok {
			return nil, false
		}
		out := make([]byte, 0, len(units)*2)
		for _, unit := range units {
			if little {
				out = append(out, byte(unit), byte(unit>>8))
			} else {
				out = append(out, byte(unit>>8), byte(unit))
			}
		}
		return out, true
	}
	points, ok := text_points(source, value)
	if !ok {
		return nil, false
	}
	switch source {
	case "ascii":
		out := make([]byte, 0, len(points))
		for _, cp := range points {
			out = append(out, byte(cp))
		}
		return out, true
	case "utf8":
		return []byte(string(points)), true
	default:
		out := make([]byte, 0, len(points)*4)
		for _, cp := range points {
			raw := uint32(cp)
			if little {
				out = append(out, byte(raw), byte(raw>>8), byte(raw>>16), byte(raw>>24))
			} else {
				out = append(out, byte(raw>>24), byte(raw>>16), byte(raw>>8), byte(raw))
			}
		}
		return out, true
	}
}

func TextToBytesRaw(source, endian string, value any) []byte {
	out, ok := text_to_bytes_raw(source, endian, value)
	if !ok {
		panic("invalid text value in bytes conversion")
	}
	return out
}

func TextToBytes(source, endian string, value any) Variant {
	out, ok := text_to_bytes_raw(source, endian, value)
	if !ok {
		return None()
	}
	return Some(out)
}

func BytesToText(target, endian string, value []byte) Variant {
	little := endian != "be"
	switch target {
	case "ascii":
		for _, byte := range value {
			if byte > 0x7F {
				return None()
			}
		}
		return Some(Ascii(string(value)))
	case "utf8":
		if !utf8.Valid(value) {
			return None()
		}
		return Some(Utf8(string(value)))
	case "utf16":
		if len(value)%2 != 0 {
			return None()
		}
		out := make(Utf16, 0, len(value)/2)
		for index := 0; index < len(value); index += 2 {
			var unit uint16
			if little {
				unit = uint16(value[index]) | uint16(value[index+1])<<8
			} else {
				unit = uint16(value[index])<<8 | uint16(value[index+1])
			}
			out = append(out, unit)
		}
		return Some(out)
	default:
		if len(value)%4 != 0 {
			return None()
		}
		out := make(Utf32, 0, len(value)/4)
		for index := 0; index < len(value); index += 4 {
			var raw uint32
			if little {
				raw = uint32(value[index]) | uint32(value[index+1])<<8 | uint32(value[index+2])<<16 | uint32(value[index+3])<<24
			} else {
				raw = uint32(value[index])<<24 | uint32(value[index+1])<<16 | uint32(value[index+2])<<8 | uint32(value[index+3])
			}
			if raw > 0x10FFFF || (raw >= 0xD800 && raw <= 0xDFFF) {
				return None()
			}
			out = append(out, rune(raw))
		}
		return Some(out)
	}
}

// --- Full text operations on Utf8 -----------------------------------------

func Utf8Len(value Utf8) uint64 { return uint64(len([]rune(string(value)))) }

func Utf8Slice(value Utf8, start, end uint64) Utf8 {
	runes := []rune(string(value))
	from, to := clampRange(uint64(len(runes)), start, end)
	return Utf8(string(runes[from:to]))
}

func Utf8Get(value Utf8, index uint64) Variant {
	runes := []rune(string(value))
	if index >= uint64(len(runes)) {
		return None()
	}
	return Some(uint32(runes[index]))
}

func Utf8Chars(value Utf8) []Utf8 {
	runes := []rune(string(value))
	out := make([]Utf8, len(runes))
	for index, cp := range runes {
		out[index] = Utf8(string(cp))
	}
	return out
}

func Utf8Index(value Utf8, index uint64) Variant {
	runes := []rune(string(value))
	if index >= uint64(len(runes)) {
		return None()
	}
	return Some(Utf8(string(runes[index])))
}

func TrimAsciiWhitespace(value string) string {
	return strings.Trim(value, " \t\n\r")
}

func isUnicodeWhitespace(r rune) bool {
	return (r >= 0x0009 && r <= 0x000D) ||
		r == 0x0020 || r == 0x0085 || r == 0x00A0 || r == 0x1680 ||
		(r >= 0x2000 && r <= 0x200A) ||
		r == 0x2028 || r == 0x2029 || r == 0x202F || r == 0x205F || r == 0x3000
}

func isBlankLine(line string) bool {
	for _, r := range line {
		if !isUnicodeWhitespace(r) {
			return false
		}
	}
	return true
}

func leadingWhitespaceCount(line string) int {
	count := 0
	for _, r := range line {
		if !isUnicodeWhitespace(r) {
			break
		}
		count++
	}
	return count
}

func Utf8Trim(value Utf8) Utf8 { return Utf8(TrimAsciiWhitespace(string(value))) }
func Utf8Lower(value Utf8) Utf8 {
	return Utf8(strings.Map(func(r rune) rune {
		if r >= 'A' && r <= 'Z' {
			return r + 32
		}
		return r
	}, string(value)))
}
func Utf8Upper(value Utf8) Utf8 {
	return Utf8(strings.Map(func(r rune) rune {
		if r >= 'a' && r <= 'z' {
			return r - 32
		}
		return r
	}, string(value)))
}

func Utf8TrimIndent(value Utf8) Utf8 {
	lines := strings.Split(string(value), "\n")
	if len(lines) > 0 && lines[0] == "" {
		lines = lines[1:]
	}
	for len(lines) > 0 && isBlankLine(lines[len(lines)-1]) {
		lines = lines[:len(lines)-1]
	}
	common := -1
	for _, line := range lines {
		if isBlankLine(line) {
			continue
		}
		width := leadingWhitespaceCount(line)
		if common < 0 || width < common {
			common = width
		}
	}
	if common < 0 {
		common = 0
	}
	out := make([]string, 0, len(lines))
	for _, line := range lines {
		runes := []rune(line)
		if common < len(runes) {
			out = append(out, string(runes[common:]))
		} else {
			out = append(out, "")
		}
	}
	return Utf8(strings.Join(out, "\n"))
}

func Utf8Split(value Utf8, separator Utf8) []Utf8 {
	parts := strings.Split(string(value), string(separator))
	out := make([]Utf8, len(parts))
	for index, part := range parts {
		out[index] = Utf8(part)
	}
	return out
}

func Utf8StartsWith(value Utf8, prefix Utf8) bool {
	return strings.HasPrefix(string(value), string(prefix))
}
func Utf8EndsWith(value Utf8, suffix Utf8) bool {
	return strings.HasSuffix(string(value), string(suffix))
}
func Utf8Contains(value Utf8, needle Utf8) bool {
	return strings.Contains(string(value), string(needle))
}
func Utf8Replace(value Utf8, old Utf8, replacement Utf8) Utf8 {
	if string(old) == "" {
		return value
	}
	return Utf8(strings.ReplaceAll(string(value), string(old), string(replacement)))
}

func Utf8ByteLen(value Utf8) uint64 { return uint64(len(string(value))) }

func Utf8Utf16Len(value Utf8) uint64 {
	var count uint64
	for _, r := range string(value) {
		if r > 0xFFFF { count += 2 } else { count += 1 }
	}
	return count
}

func Utf8Find(value Utf8, needle Utf8) Variant {
	if len(needle) == 0 { return Some(uint64(0)) }
	index := strings.Index(string(value), string(needle))
	if index < 0 { return None() }
	return Some(uint64(len([]rune(string(value)[:index]))))
}

func Utf8Lines(value Utf8) []Utf8 {
	if len(value) == 0 { return []Utf8{} }
	text := string(value)
	parts := strings.Split(text, "\n")
	if strings.HasSuffix(text, "\n") { parts = parts[:len(parts)-1] }
	out := make([]Utf8, len(parts))
	for index, line := range parts {
		out[index] = Utf8(strings.TrimSuffix(line, "\r"))
	}
	return out
}

func Utf8Repeat(value Utf8, count uint64) Utf8 {
	if count == 0 || len(value) == 0 {
		return Utf8("")
	}
	const maxRepeatBytes = (uint64(1) << 53) - 1
	length := uint64(len(value))
	if count > maxRepeatBytes/length {
		panic("utf8.repeat length overflow")
	}
	total := count * length
	if total > uint64(^uint(0)>>1) {
		panic("utf8.repeat length overflow")
	}
	return Utf8(strings.Repeat(string(value), int(count)))
}

func Utf8ParseInt(value Utf8) Variant {
	text := TrimAsciiWhitespace(string(value))
	if text == "" {
		return None()
	}
	parsed, err := strconv.ParseInt(text, 10, 64)
	if err != nil {
		return None()
	}
	return Some(parsed)
}

func JoinUtf8List(items []Utf8, separator Utf8) Utf8 {
	parts := make([]string, len(items))
	for index, item := range items {
		parts[index] = string(item)
	}
	return Utf8(strings.Join(parts, string(separator)))
}

func Utf8Debug(value Utf8) string { return fmt.Sprint(string(value)) }


func Utf8ParseBool(value Utf8) Variant {
	text := TrimAsciiWhitespace(string(value))
	switch text {
	case "true":
		return Some(true)
	case "false":
		return Some(false)
	}
	return None()
}

func Utf8ParseFixed(value Utf8, bitCount uint, signed bool) Variant {
	text := TrimAsciiWhitespace(string(value))
	if text == "" {
		return None()
	}
	negative := false
	body := text
	if body[0] == '+' || body[0] == '-' {
		negative = body[0] == '-'
		body = body[1:]
	}
	if body == "" || !signed && negative {
		return None()
	}
	for _, ch := range body {
		if ch < '0' || ch > '9' {
			return None()
		}
	}
	significant := strings.TrimLeft(body, "0")
	if significant == "" {
		significant = "0"
	}
	n := new(big.Int)
	if _, ok := n.SetString(significant, 10); !ok {
		return None()
	}
	if negative {
		n.Neg(n)
	}
	one := big.NewInt(1)
	limit := new(big.Int).Lsh(one, bitCount)
	if signed {
		half := new(big.Int).Lsh(one, bitCount-1)
		min := new(big.Int).Neg(new(big.Int).Set(half))
		max := new(big.Int).Sub(half, one)
		if n.Cmp(min) < 0 || n.Cmp(max) > 0 {
			return None()
		}
		if bitCount <= 64 {
			v := n.Int64()
			switch bitCount {
			case 8:
				return Some(int8(v))
			case 16:
				return Some(int16(v))
			case 32:
				return Some(int32(v))
			default:
				return Some(v)
			}
		}
		twos := new(big.Int).Mod(n, limit)
		hi := new(big.Int).Rsh(twos, 64).Uint64()
		loMask := new(big.Int).Sub(new(big.Int).Lsh(one, 64), one)
		lo := new(big.Int).And(twos, loMask).Uint64()
		return Some(I128{Hi: hi, Lo: lo})
	}
	max := new(big.Int).Sub(limit, one)
	if n.Sign() < 0 || n.Cmp(max) > 0 {
		return None()
	}
	if bitCount <= 64 {
		v := n.Uint64()
		switch bitCount {
		case 8:
			return Some(uint8(v))
		case 16:
			return Some(uint16(v))
		case 32:
			return Some(uint32(v))
		default:
			return Some(v)
		}
	}
	hi := new(big.Int).Rsh(n, 64).Uint64()
	loMask := new(big.Int).Sub(new(big.Int).Lsh(one, 64), one)
	lo := new(big.Int).And(n, loMask).Uint64()
	return Some(U128{Hi: hi, Lo: lo})
}
