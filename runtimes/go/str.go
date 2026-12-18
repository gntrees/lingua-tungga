// Package lt is the Lingua Tungga runtime (str).
package lt

import (
	"strconv"
	"strings"
)

// --- Str helpers (indexing is by Unicode code point) -----------------------

func StrLen(value string) int64 { return int64(len([]rune(value))) }

func StrTrim(value string) string { return strings.TrimSpace(value) }

func StrLower(value string) string { return strings.ToLower(value) }

func StrUpper(value string) string { return strings.ToUpper(value) }

func StrStartsWith(value string, prefix string) bool { return strings.HasPrefix(value, prefix) }

func StrEndsWith(value string, suffix string) bool { return strings.HasSuffix(value, suffix) }

func StrContains(value string, needle string) bool { return strings.Contains(value, needle) }

func StrSlice(value string, start int64, end int64) string {
	runes := []rune(value)
	length := int64(len(runes))
	// A negative index counts from the end, as the other targets do.
	if start < 0 {
		start += length
	}
	if end < 0 {
		end += length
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
	if start > end {
		start = end
	}
	return string(runes[start:end])
}

func StrChars(value string) []string {
	runes := []rune(value)
	chars := make([]string, len(runes))
	for index, char := range runes {
		chars[index] = string(char)
	}
	return chars
}

func StrTrimIndent(value string) string {
	lines := strings.Split(value, "\n")
	if len(lines) > 0 && strings.TrimSpace(lines[0]) == "" {
		lines = lines[1:]
	}
	for len(lines) > 0 && strings.TrimSpace(lines[len(lines)-1]) == "" {
		lines = lines[:len(lines)-1]
	}
	common := -1
	for _, line := range lines {
		if strings.TrimSpace(line) == "" {
			continue
		}
		width := len(line) - len(strings.TrimLeft(line, " \t"))
		if common < 0 || width < common {
			common = width
		}
	}
	if common <= 0 {
		return strings.Join(lines, "\n")
	}
	for index, line := range lines {
		if len(line) >= common {
			lines[index] = line[common:]
		}
	}
	return strings.Join(lines, "\n")
}

func StrSplit(value string, separator string) []string {
	return strings.Split(value, separator)
}

func StrReplace(value string, old string, new string) string {
	if old == "" {
		return value
	}
	return strings.ReplaceAll(value, old, new)
}

func StrParseInt(value string) Variant {
	text := strings.TrimSpace(value)
	if text == "" {
		return None()
	}
	parsed, err := strconv.ParseInt(text, 10, 64)
	if err != nil {
		return None()
	}
	return Some(parsed)
}
