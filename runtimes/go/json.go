// Package lt is the Lingua Tungga runtime (json).
package lt

import (
	"fmt"
	"strconv"
	"strings"
)

// --- JSON -------------------------------------------------------------------

// ValueFactory is the generated Value enum's constructor set. Passing it in keeps
// the runtime independent of that type.
type ValueFactory struct {
	Null    Variant
	Bool    func(bool) Variant
	Int     func(int64) Variant
	Number  func(JsonNumber) Variant
	Decimal func(Decimal) Variant
	Str     func(Utf8) Variant
	Array   func([]Variant) Variant
	Object  func(Dict[Variant]) Variant
}

type jsonError string

type jsonReader struct {
	text  []rune
	pos   int
	make  ValueFactory
	depth int
}

func (r *jsonReader) fail(message string) {
	panic(jsonError(fmt.Sprintf("%s at offset %d", message, r.pos)))
}

func (r *jsonReader) space() {
	for r.pos < len(r.text) {
		switch r.text[r.pos] {
		case ' ', '\t', '\n', '\r':
			r.pos++
		default:
			return
		}
	}
}

func (r *jsonReader) take() rune {
	if r.pos >= len(r.text) {
		r.fail("unexpected end of input")
	}
	ch := r.text[r.pos]
	r.pos++
	return ch
}

func (r *jsonReader) expect(want rune) {
	if r.take() != want {
		r.fail("expected `" + string(want) + "`")
	}
}

func (r *jsonReader) has(prefix string) bool {
	runes := []rune(prefix)
	if r.pos+len(runes) > len(r.text) {
		return false
	}
	for index, ch := range runes {
		if r.text[r.pos+index] != ch {
			return false
		}
	}
	return true
}

func (r *jsonReader) value() Variant {
	r.depth++
	if r.depth > 128 {
		r.fail("nesting is too deep")
	}
	defer func() { r.depth-- }()
	r.space()
	if r.pos >= len(r.text) {
		r.fail("unexpected end of input")
	}
	switch r.text[r.pos] {
	case '{':
		return r.object()
	case '[':
		return r.array()
	case '"':
		return r.make.Str(Utf8(r.str()))
	case '-':
		return r.number()
	}
	if r.text[r.pos] >= '0' && r.text[r.pos] <= '9' {
		return r.number()
	}
	if r.has("true") {
		r.pos += 4
		return r.make.Bool(true)
	}
	if r.has("false") {
		r.pos += 5
		return r.make.Bool(false)
	}
	if r.has("null") {
		r.pos += 4
		return r.make.Null
	}
	r.fail("expected a value")
	return Variant{}
}

func (r *jsonReader) object() Variant {
	r.expect('{')
	entries := make([]DictEntry[Variant], 0, 8)
	r.space()
	if r.pos < len(r.text) && r.text[r.pos] == '}' {
		r.pos++
		return r.make.Object(NewDict(entries))
	}
	for {
		r.space()
		if r.pos >= len(r.text) || r.text[r.pos] != '"' {
			r.fail("expected a key")
		}
		key := r.str()
		r.space()
		r.expect(':')
		entries = append(entries, DictEntry[Variant]{Key: key, Value: r.value()})
		r.space()
		switch r.take() {
		case '}':
			return r.make.Object(NewDict(entries))
		case ',':
		default:
			r.fail("expected `,` or `}`")
		}
	}
}

func (r *jsonReader) array() Variant {
	r.expect('[')
	items := make([]Variant, 0, 8)
	r.space()
	if r.pos < len(r.text) && r.text[r.pos] == ']' {
		r.pos++
		return r.make.Array(items)
	}
	for {
		items = append(items, r.value())
		r.space()
		switch r.take() {
		case ']':
			return r.make.Array(items)
		case ',':
		default:
			r.fail("expected `,` or `]`")
		}
	}
}

func (r *jsonReader) number() Variant {
	start := r.pos
	if r.text[r.pos] == '-' {
		r.pos++
	}
	digits := 0
	for r.pos < len(r.text) && r.text[r.pos] >= '0' && r.text[r.pos] <= '9' {
		r.pos++
		digits++
	}
	if digits == 0 {
		r.pos = start
		r.fail("invalid number")
	}
	isInteger := true
	if r.pos < len(r.text) && r.text[r.pos] == '.' {
		isInteger = false
		r.pos++
		fractionDigits := 0
		for r.pos < len(r.text) && r.text[r.pos] >= '0' && r.text[r.pos] <= '9' {
			r.pos++
			fractionDigits++
		}
		if fractionDigits == 0 {
			r.pos = start
			r.fail("invalid number")
		}
	}
	if r.pos < len(r.text) && (r.text[r.pos] == 'e' || r.text[r.pos] == 'E') {
		isInteger = false
		r.pos++
		if r.pos < len(r.text) && (r.text[r.pos] == '+' || r.text[r.pos] == '-') {
			r.pos++
		}
		exponentDigits := 0
		for r.pos < len(r.text) && r.text[r.pos] >= '0' && r.text[r.pos] <= '9' {
			r.pos++
			exponentDigits++
		}
		if exponentDigits == 0 {
			r.pos = start
			r.fail("invalid number")
		}
	}
	raw := string(r.text[start:r.pos])
	if !jsonNumberOK(raw) {
		r.pos = start
		r.fail("invalid number")
	}
	if isInteger {
		if value, err := strconv.ParseInt(raw, 10, 64); err == nil {
			return r.make.Int(value)
		}
	}
	return r.make.Number(JsonNumber(raw))
}

func jsonNumberOK(raw string) bool {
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

func (r *jsonReader) str() string {
	r.expect('"')
	var out []rune
	for {
		ch := r.take()
		if ch == '"' {
			return string(out)
		}
		if ch != '\\' {
			if ch < ' ' {
				r.fail("control character in a string")
			}
			out = append(out, ch)
			continue
		}
		escape := r.take()
		switch escape {
		case '"':
			out = append(out, '"')
		case '\\':
			out = append(out, '\\')
		case '/':
			out = append(out, '/')
		case 'b':
			out = append(out, '\b')
		case 'f':
			out = append(out, '\f')
		case 'n':
			out = append(out, '\n')
		case 'r':
			out = append(out, '\r')
		case 't':
			out = append(out, '\t')
		case 'u':
			unit := r.hex4()
			// A surrogate pair is one code point; lone surrogates are invalid.
			if unit >= 0xD800 && unit <= 0xDBFF {
				if !(r.pos+2 <= len(r.text) && r.text[r.pos] == '\\' && r.text[r.pos+1] == 'u') {
					r.fail("unpaired surrogate")
				}
				r.pos += 2
				low := r.hex4()
				if low < 0xDC00 || low > 0xDFFF {
					r.fail("unpaired surrogate")
				}
				unit = 0x10000 + (unit-0xD800)<<10 + (low - 0xDC00)
			} else if unit >= 0xDC00 && unit <= 0xDFFF {
				r.fail("unpaired surrogate")
			}
			out = append(out, unit)
		default:
			r.fail("invalid escape")
		}
	}
}

func (r *jsonReader) hex4() rune {
	if r.pos+4 > len(r.text) {
		r.fail("invalid escape")
	}
	value := 0
	for _, ch := range r.text[r.pos : r.pos+4] {
		value <<= 4
		switch {
		case ch >= '0' && ch <= '9':
			value += int(ch - '0')
		case ch >= 'a' && ch <= 'f':
			value += int(ch-'a') + 10
		case ch >= 'A' && ch <= 'F':
			value += int(ch-'A') + 10
		default:
			r.fail("invalid escape")
		}
	}
	r.pos += 4
	return rune(value)
}

func JSONParse(text Utf8, make ValueFactory) Variant {
	defer func() {
		// recovered below
	}()
	reader := &jsonReader{text: []rune(string(text)), make: make}
	var value Variant
	var failure string
	func() {
		defer func() {
			if recovered := recover(); recovered != nil {
				if message, ok := recovered.(jsonError); ok {
					failure = string(message)
					return
				}
				panic(recovered)
			}
		}()
		value = reader.value()
		reader.space()
		if reader.pos != len(reader.text) {
			reader.fail("trailing characters")
		}
	}()
	if failure != "" {
		return Err(Utf8(failure))
	}
	return Ok(value)
}

// jsonQuote escapes a string for JSON the way the other targets do: only the
// characters JSON requires, never `<`, `>`, `&`, U+2028 or U+2029.
func jsonQuote(value string) string {
	const digits = "0123456789abcdef"
	var out strings.Builder
	out.WriteByte('"')
	for index := 0; index < len(value); index++ {
		ch := value[index]
		switch ch {
		case '"':
			out.WriteString("\\\"")
		case '\\':
			out.WriteString("\\\\")
		case '\b':
			out.WriteString("\\b")
		case '\f':
			out.WriteString("\\f")
		case '\n':
			out.WriteString("\\n")
		case '\r':
			out.WriteString("\\r")
		case '\t':
			out.WriteString("\\t")
		default:
			if ch < 0x20 {
				out.WriteString("\\u00")
				out.WriteByte(digits[ch>>4])
				out.WriteByte(digits[ch&0xF])
				continue
			}
			out.WriteByte(ch)
		}
	}
	out.WriteByte('"')
	return out.String()
}

func JSONStringify(value Variant) Utf8 {
	return Utf8(jsonStringifyString(value))
}

func jsonStringifyString(value Variant) string {
	switch value.Tag {
	case "Null":
		return "null"
	case "Bool":
		if value.Values[0].(bool) {
			return "true"
		}
		return "false"
	case "Int":
		return strconv.FormatInt(value.Values[0].(int64), 10)
	case "Number":
		return string(value.Values[0].(JsonNumber))
	case "Decimal":
		return DecimalJSONString(value.Values[0].(Decimal))
	case "Str":
		return jsonQuote(string(value.Values[0].(Utf8)))
	case "Array":
		items := value.Values[0].([]Variant)
		parts := make([]string, len(items))
		for index, item := range items {
			parts[index] = jsonStringifyString(item)
		}
		return "[" + strings.Join(parts, ",") + "]"
	case "Object":
		entries := value.Values[0].(Dict[Variant]).Entries
		parts := make([]string, len(entries))
		for index, entry := range entries {
			parts[index] = jsonQuote(entry.Key) + ":" + jsonStringifyString(entry.Value)
		}
		return "{" + strings.Join(parts, ",") + "}"
	}
	panic("json.stringify needs a Value, found " + value.Tag)
}

// StrChar returns one code point; out of range is None.
func StrChar(value string, index int64) Variant {
	chars := []rune(value)
	if index < 0 || index >= int64(len(chars)) {
		return None()
	}
	return Some(string(chars[index]))
}

func jsonPrettyAt(value Variant, unit string, depth int) string {
	inner := strings.Repeat(unit, depth+1)
	outer := strings.Repeat(unit, depth)
	switch value.Tag {
	case "Array":
		items := value.Values[0].([]Variant)
		if len(items) == 0 {
			return "[]"
		}
		parts := make([]string, len(items))
		for index, item := range items {
			parts[index] = inner + jsonPrettyAt(item, unit, depth+1)
		}
		return "[\n" + strings.Join(parts, ",\n") + "\n" + outer + "]"
	case "Object":
		entries := value.Values[0].(Dict[Variant]).Entries
		if len(entries) == 0 {
			return "{}"
		}
		parts := make([]string, len(entries))
		for index, entry := range entries {
			parts[index] = inner + jsonQuote(entry.Key) + ": " + jsonPrettyAt(entry.Value, unit, depth+1)
		}
		return "{\n" + strings.Join(parts, ",\n") + "\n" + outer + "}"
	}
	return jsonStringifyString(value)
}

// JSONPretty renders indented JSON; indent is the number of spaces per level.
func JSONPretty(value Variant, indent uint64) Utf8 {
	return Utf8(jsonPrettyString(value, indent))
}

func jsonPrettyString(value Variant, indent uint64) string {
	width := int(indent)
	if width < 0 {
		width = 0
	}
	return jsonPrettyAt(value, strings.Repeat(" ", width), 0)
}
