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

func BytesLen(value []byte) int64 { return int64(len(value)) }

func BytesGet(value []byte, index int64) Variant {
	if index < 0 || index >= int64(len(value)) {
		return None()
	}
	return Some(int64(value[index]))
}

func BytesSlice(value []byte, start int64, end int64) []byte {
	length := int64(len(value))
	if start < 0 {
		if start < -length {
			start = 0
		} else {
			start += length
		}
	}
	if end < 0 {
		if end < -length {
			end = 0
		} else {
			end += length
		}
	}
	if start < 0 {
		start = 0
	}
	if end > length {
		end = length
	}
	if end < 0 {
		end = 0
	}
	if start > length {
		start = length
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
