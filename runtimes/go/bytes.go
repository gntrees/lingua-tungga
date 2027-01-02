// Package lt is the Lingua Tungga runtime (bytes).
package lt

import "unicode/utf8"

// --- Bytes helpers ---------------------------------------------------------

func BytesEmpty() []byte { return []byte{} }

func BytesCopy(value []byte) []byte {
	out := make([]byte, len(value))
	copy(out, value)
	return out
}

func BytesFromStr(value string) []byte { return []byte(value) }

func BytesToStr(value []byte) Variant {
	for _, byte := range value {
		if byte == 0 {
			return None()
		}
	}
	if !utf8.Valid(value) {
		return None()
	}
	return Some(string(value))
}

func BytesLen(value []byte) uint64 { return uint64(len(value)) }

func BytesGet(value []byte, index uint64) Variant {
	if index >= uint64(len(value)) {
		return None()
	}
	return Some(value[index])
}

func BytesSlice(value []byte, start uint64, end uint64) []byte {
	length := uint64(len(value))
	if start > length {
		start = length
	}
	if end > length {
		end = length
	}
	if start > end {
		start = end
	}
	out := make([]byte, end-start)
	copy(out, value[start:end])
	return out
}

func BytesConcat(left []byte, right []byte) []byte {
	out := make([]byte, len(left)+len(right))
	copy(out, left)
	copy(out[len(left):], right)
	return out
}


const hexDigits = "0123456789abcdef"

func HexEncode(value []byte) Utf8 {
	out := make([]byte, 0, len(value)*2)
	for _, b := range value {
		out = append(out, hexDigits[b>>4], hexDigits[b&0x0f])
	}
	return Utf8(out)
}

func hexNibble(b byte) int {
	switch {
	case b >= '0' && b <= '9':
		return int(b - '0')
	case b >= 'a' && b <= 'f':
		return int(b - 'a' + 10)
	case b >= 'A' && b <= 'F':
		return int(b - 'A' + 10)
	}
	return -1
}

func HexDecode(value Utf8) Variant {
	text := string(value)
	if len(text)%2 != 0 {
		return None()
	}
	out := make([]byte, len(text)/2)
	for i := 0; i < len(out); i++ {
		hi := hexNibble(text[i*2])
		lo := hexNibble(text[i*2+1])
		if hi < 0 || lo < 0 {
			return None()
		}
		out[i] = byte((hi << 4) | lo)
	}
	return Some(out)
}

const b64Alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

func Base64Encode(value []byte) Utf8 {
	out := make([]byte, 0, ((len(value)+2)/3)*4)
	for i := 0; i < len(value); i += 3 {
		b0 := value[i]
		has1 := i+1 < len(value)
		has2 := i+2 < len(value)
		b1 := byte(0)
		b2 := byte(0)
		if has1 {
			b1 = value[i+1]
		}
		if has2 {
			b2 = value[i+2]
		}
		out = append(out, b64Alphabet[b0>>2], b64Alphabet[((b0&3)<<4)|(b1>>4)])
		if has1 {
			out = append(out, b64Alphabet[((b1&15)<<2)|(b2>>6)])
		} else {
			out = append(out, '=')
		}
		if has2 {
			out = append(out, b64Alphabet[b2&63])
		} else {
			out = append(out, '=')
		}
	}
	return Utf8(out)
}

func b64Value(b byte) int {
	switch {
	case b >= 'A' && b <= 'Z':
		return int(b - 'A')
	case b >= 'a' && b <= 'z':
		return int(b-'a') + 26
	case b >= '0' && b <= '9':
		return int(b-'0') + 52
	case b == '+':
		return 62
	case b == '/':
		return 63
	}
	return -1
}

func Base64Decode(value Utf8) Variant {
	text := string(value)
	if len(text)%4 != 0 {
		return None()
	}
	out := make([]byte, 0, len(text)/4*3)
	for i := 0; i < len(text); i += 4 {
		last := i+4 == len(text)
		c0 := b64Value(text[i])
		c1 := b64Value(text[i+1])
		ch2 := text[i+2]
		ch3 := text[i+3]
		pad2 := ch2 == '='
		pad3 := ch3 == '='
		if c0 < 0 || c1 < 0 {
			return None()
		}
		if pad2 && !pad3 {
			return None()
		}
		if (pad2 || pad3) && !last {
			return None()
		}
		if pad2 {
			if c1&0x0f != 0 {
				return None()
			}
			out = append(out, byte((c0<<2)|(c1>>4)))
			continue
		}
		c2 := b64Value(ch2)
		if c2 < 0 {
			return None()
		}
		if pad3 {
			if c2&0x03 != 0 {
				return None()
			}
			out = append(out, byte((c0<<2)|(c1>>4)), byte(((c1&0x0f)<<4)|(c2>>2)))
			continue
		}
		c3 := b64Value(ch3)
		if c3 < 0 {
			return None()
		}
		out = append(out, byte((c0<<2)|(c1>>4)), byte(((c1&0x0f)<<4)|(c2>>2)), byte(((c2&0x03)<<6)|c3))
	}
	return Some(out)
}
