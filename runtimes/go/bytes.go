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
