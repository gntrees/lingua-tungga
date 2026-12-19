// Package lt is the Lingua Tungga runtime (JSON number domain).
package lt

import "strings"

// JsonNumber stores the exact validated JSON number lexeme.
type JsonNumber string

func jsonNumberValid(raw string) bool {
	index := 0
	if index < len(raw) && raw[index] == '-' {
		index++
	}
	if index >= len(raw) {
		return false
	}
	if raw[index] == '0' {
		index++
	} else if raw[index] >= '1' && raw[index] <= '9' {
		index++
		for index < len(raw) && raw[index] >= '0' && raw[index] <= '9' {
			index++
		}
	} else {
		return false
	}
	if index < len(raw) && raw[index] == '.' {
		index++
		start := index
		for index < len(raw) && raw[index] >= '0' && raw[index] <= '9' {
			index++
		}
		if index == start {
			return false
		}
	}
	if index < len(raw) && (raw[index] == 'e' || raw[index] == 'E') {
		index++
		if index < len(raw) && (raw[index] == '+' || raw[index] == '-') {
			index++
		}
		start := index
		for index < len(raw) && raw[index] >= '0' && raw[index] <= '9' {
			index++
		}
		if index == start {
			return false
		}
	}
	return index == len(raw)
}

func JsonNumberValid(text string) bool { return jsonNumberValid(text) }

func JsonNumberParse(text string) Variant {
	if !jsonNumberValid(text) {
		return None()
	}
	return Some(JsonNumber(text))
}

func (value JsonNumber) LtDisplay() string { return string(value) }
func (value JsonNumber) String() string    { return string(value) }
func (value JsonNumber) LtEq(other any) bool {
	peer, ok := other.(JsonNumber)
	return ok && value == peer
}
func (value JsonNumber) LtCmp(other any) int {
	peer, ok := other.(JsonNumber)
	if !ok {
		return 0
	}
	return strings.Compare(string(value), string(peer))
}

func ValidateJsonNumber(value JsonNumber) {
	if !jsonNumberValid(string(value)) {
		panic("invalid JsonNumber")
	}
}
