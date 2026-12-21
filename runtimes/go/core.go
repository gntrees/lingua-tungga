// Package lt is the Lingua Tungga runtime (core).
package lt

import (
	"fmt"
	"reflect"
	"sort"
	"strconv"
	"strings"
	"unicode/utf8"
)

// --- Variant: enums, Option and Result -------------------------------------

type Variant struct {
	Tag   string
	Order int
	// Type is the enum that declared Tag; empty for Option and Result, whose
	// names are fixed. Package disambiguates same-named enums across packages.
	Type    string
	Package string
	Values  []any
}

type Cmper interface {
	LtCmp(any) int
}

// LtDisplay renders the variant structurally: the value carries no renderer,
// only the name of the enum that owns it, so one implementation covers every
// enum.
func (v Variant) String() string { return v.LtDisplay() }

var displayOverrides = map[string]func(Variant) string{}

// RegisterDisplay installs a user `to_string` override for an enum type.
func RegisterDisplay(packageName string, typeName string, fn func(Variant) string) {
	displayOverrides[packageName+"."+typeName] = fn
}

func (v Variant) LtDisplay() string {
	if v.Type != "" {
		if fn, ok := displayOverrides[v.Package+"."+v.Type]; ok {
			return fn(v)
		}
	}
	head := v.Tag
	switch {
	case v.Type != "":
		head = v.Type + "." + v.Tag
	default:
		if name, ok := builtinVariant[v.Tag]; ok {
			head = name
		}
	}
	if len(v.Values) == 0 {
		return head
	}
	parts := make([]string, len(v.Values))
	for index, value := range v.Values {
		parts[index] = Disp(value)
	}
	return head + "(" + strings.Join(parts, ", ") + ")"
}

var builtinVariant = map[string]string{
	"some": "Some",
	"none": "None",
	"ok":   "Ok",
	"err":  "Err",
}

func (v Variant) LtEq(other any) bool {
	o, ok := other.(Variant)
	if !ok || o.Tag != v.Tag || len(o.Values) != len(v.Values) {
		return false
	}
	for index := range v.Values {
		if !Eq(v.Values[index], o.Values[index]) {
			return false
		}
	}
	return true
}

type Eqer interface {
	LtEq(any) bool
}

type Displayer interface {
	LtDisplay() string
}

func bytesDisplay(value []byte) string {
	parts := make([]string, len(value))
	for index, byte := range value {
		parts[index] = strconv.Itoa(int(byte))
	}
	return "Bytes(" + strings.Join(parts, ", ") + ")"
}

func bytesEq(left []byte, right []byte) bool {
	if len(left) != len(right) {
		return false
	}
	for index := range left {
		if left[index] != right[index] {
			return false
		}
	}
	return true
}

func bytesCmp(left []byte, right []byte) int {
	limit := len(left)
	if len(right) < limit {
		limit = len(right)
	}
	for index := 0; index < limit; index++ {
		if left[index] != right[index] {
			if left[index] < right[index] {
				return -1
			}
			return 1
		}
	}
	return compareOrdered(len(left) < len(right), len(left) > len(right))
}

func Eq(a, b any) bool {
	if left, ok := a.([]byte); ok {
		right, ok := b.([]byte)
		return ok && bytesEq(left, right)
	}
	if _, ok := b.([]byte); ok {
		return false
	}
	if left, ok := a.(Eqer); ok {
		return left.LtEq(b)
	}
	if right, ok := b.(Eqer); ok {
		return right.LtEq(a)
	}
	if a == nil || b == nil {
		return a == nil && b == nil
	}
	left, right := reflect.ValueOf(a), reflect.ValueOf(b)
	if left.Kind() != right.Kind() {
		return false
	}
	switch left.Kind() {
	case reflect.Array:
		return eqArray(left, right)
	case reflect.Slice:
		return eqSlice(left, right)
	case reflect.Map:
		return eqMap(left, right)
	}
	if left.Type() != right.Type() {
		return false
	}
	return left.Interface() == right.Interface()
}

func eqArray(a, b reflect.Value) bool {
	if a.Len() != b.Len() {
		return false
	}
	for index := 0; index < a.Len(); index++ {
		if !Eq(a.Index(index).Interface(), b.Index(index).Interface()) {
			return false
		}
	}
	return true
}

func eqSlice(a, b reflect.Value) bool {
	if a.Len() != b.Len() {
		return false
	}
	for index := 0; index < a.Len(); index++ {
		if !Eq(a.Index(index).Interface(), b.Index(index).Interface()) {
			return false
		}
	}
	return true
}

func eqMap(a, b reflect.Value) bool {
	if a.Type() != b.Type() || a.Len() != b.Len() {
		return false
	}
	for _, key := range a.MapKeys() {
		value := b.MapIndex(key)
		if !value.IsValid() || !Eq(a.MapIndex(key).Interface(), value.Interface()) {
			return false
		}
	}
	return true
}

func isSetMap(t reflect.Type) bool {
	return t.Kind() == reflect.Map &&
		t.Elem().Kind() == reflect.Struct &&
		t.Elem().NumField() == 0 &&
		t.Elem().Name() == ""
}

func Print(value any) {
	fmt.Println(Disp(value))
}

func Disp(value any) string {
	if value == nil {
		return "None"
	}
	if bytes, ok := value.([]byte); ok {
		return bytesDisplay(bytes)
	}
	if displayer, ok := value.(Displayer); ok {
		return displayer.LtDisplay()
	}
	switch v := value.(type) {
	case bool:
		if v {
			return "true"
		}
		return "false"
	case int8:
		return strconv.FormatInt(int64(v), 10)
	case int16:
		return strconv.FormatInt(int64(v), 10)
	case int32:
		return strconv.FormatInt(int64(v), 10)
	case int64:
		return strconv.FormatInt(v, 10)
	case int:
		return strconv.FormatInt(int64(v), 10)
	case uint8:
		return strconv.FormatUint(uint64(v), 10)
	case uint16:
		return strconv.FormatUint(uint64(v), 10)
	case uint32:
		return strconv.FormatUint(uint64(v), 10)
	case uint64:
		return strconv.FormatUint(v, 10)
	case uint:
		return strconv.FormatUint(uint64(v), 10)
	case string:
		return v
	}
	reflected := reflect.ValueOf(value)
	switch reflected.Kind() {
	case reflect.Array:
		parts := make([]string, reflected.Len())
		for index := 0; index < reflected.Len(); index++ {
			parts[index] = Disp(reflected.Index(index).Interface())
		}
		return "Array(" + strings.Join(parts, ", ") + ")"
	case reflect.Slice:
		parts := make([]string, reflected.Len())
		for index := 0; index < reflected.Len(); index++ {
			parts[index] = Disp(reflected.Index(index).Interface())
		}
		return "List(" + strings.Join(parts, ", ") + ")"
	case reflect.Map:
		keys := sortedMapKeys(reflected)
		parts := make([]string, len(keys))
		if isSetMap(reflected.Type()) {
			for index, key := range keys {
				parts[index] = Disp(key)
			}
			return "Set(" + strings.Join(parts, ", ") + ")"
		}
		for index, key := range keys {
			parts[index] = Disp(key) + ": " + Disp(reflected.MapIndex(reflect.ValueOf(key)).Interface())
		}
		return "Map(" + strings.Join(parts, ", ") + ")"
	}
	return fmt.Sprint(value)
}

// DispDesc renders a value with its static type descriptor. Go represents
// both Bytes and List<U8> as []byte, so the descriptor disambiguates them
// through nested containers without changing their wire types.
func DispDesc(value any, desc string) string {
	parser := dispDescParser{text: desc}
	return dispDescValue(value, parser.parse())
}

type dispDesc struct {
	kind       byte
	children   []*dispDesc
	variants   map[string][]*dispDesc
	structName string
	fieldNames []string
}

type dispDescParser struct {
	text  string
	pos   int
	named []*dispDesc
}

func (p *dispDescParser) number() int {
	start := p.pos
	for p.pos < len(p.text) && p.text[p.pos] >= '0' && p.text[p.pos] <= '9' {
		p.pos = p.pos + 1
	}
	value, err := strconv.Atoi(p.text[start:p.pos])
	if err != nil || p.pos >= len(p.text) || p.text[p.pos] != ':' {
		return 0
	}
	p.pos = p.pos + 1
	return value
}

func (p *dispDescParser) parse() *dispDesc {
	if p.pos >= len(p.text) {
		return &dispDesc{kind: 'p'}
	}
	kind := p.text[p.pos]
	p.pos = p.pos + 1
	parsed := &dispDesc{kind: kind}
	switch kind {
	case 'l', 'a', 's', 'd', 'o':
		parsed.children = []*dispDesc{p.parse()}
	case 'm', 'r':
		first := p.parse()
		second := p.parse()
		parsed.children = []*dispDesc{first, second}
	case 'e':
		p.named = append(p.named, parsed)
		count := p.number()
		parsed.variants = make(map[string][]*dispDesc, count)
		for index := 0; index < count; index++ {
			nameLen := p.number()
			if p.pos+nameLen > len(p.text) {
				return &dispDesc{kind: 'p'}
			}
			name := p.text[p.pos : p.pos+nameLen]
			p.pos += nameLen
			arity := p.number()
			children := make([]*dispDesc, arity)
			for child := 0; child < arity; child++ {
				children[child] = p.parse()
			}
			parsed.variants[name] = children
		}
	case 't':
		p.named = append(p.named, parsed)
		nameLen := p.number()
		if p.pos+nameLen > len(p.text) {
			return &dispDesc{kind: 'p'}
		}
		parsed.structName = p.text[p.pos : p.pos+nameLen]
		p.pos += nameLen
		count := p.number()
		parsed.children = make([]*dispDesc, count)
		parsed.fieldNames = make([]string, count)
		for index := 0; index < count; index++ {
			fieldLen := p.number()
			if p.pos+fieldLen > len(p.text) {
				return &dispDesc{kind: 'p'}
			}
			parsed.fieldNames[index] = p.text[p.pos : p.pos+fieldLen]
			p.pos += fieldLen
			parsed.children[index] = p.parse()
		}
	case '#':
		index := p.number()
		if index >= len(p.named) {
			return &dispDesc{kind: 'p'}
		}
		return p.named[index]
	}
	return parsed
}

func dispDescValue(value any, desc *dispDesc) string {
	if value == nil {
		return "None"
	}
	switch desc.kind {
	case 'b':
		if bytes, ok := value.([]byte); ok {
			return bytesDisplay(bytes)
		}
	case 'l':
		reflected := reflect.ValueOf(value)
		if reflected.Kind() == reflect.Slice {
			parts := make([]string, reflected.Len())
			for index := 0; index < reflected.Len(); index++ {
				parts[index] = dispDescValue(reflected.Index(index).Interface(), desc.children[0])
			}
			return "List(" + strings.Join(parts, ", ") + ")"
		}
	case 'a':
		reflected := reflect.ValueOf(value)
		if reflected.Kind() == reflect.Array {
			parts := make([]string, reflected.Len())
			for index := 0; index < reflected.Len(); index++ {
				parts[index] = dispDescValue(reflected.Index(index).Interface(), desc.children[0])
			}
			return "Array(" + strings.Join(parts, ", ") + ")"
		}
	case 's':
		reflected := reflect.ValueOf(value)
		if reflected.Kind() == reflect.Map {
			keys := sortedMapKeys(reflected)
			parts := make([]string, len(keys))
			for index, key := range keys {
				parts[index] = dispDescValue(key, desc.children[0])
			}
			return "Set(" + strings.Join(parts, ", ") + ")"
		}
		if reflected.Kind() == reflect.Struct {
			items := reflected.FieldByName("Items")
			if items.IsValid() && items.Kind() == reflect.Slice {
				parts := make([]string, items.Len())
				for index := 0; index < items.Len(); index++ {
					parts[index] = dispDescValue(items.Index(index).Interface(), desc.children[0])
				}
				return "Set(" + strings.Join(parts, ", ") + ")"
			}
		}
	case 'm':
		reflected := reflect.ValueOf(value)
		if reflected.Kind() == reflect.Map {
			keys := sortedMapKeys(reflected)
			parts := make([]string, len(keys))
			for index, key := range keys {
				item := reflected.MapIndex(reflect.ValueOf(key)).Interface()
				parts[index] = dispDescValue(key, desc.children[0]) + ": " + dispDescValue(item, desc.children[1])
			}
			return "Map(" + strings.Join(parts, ", ") + ")"
		}
		if reflected.Kind() == reflect.Struct {
			entries := reflected.FieldByName("Entries")
			if entries.IsValid() && entries.Kind() == reflect.Slice {
				parts := make([]string, entries.Len())
				for index := 0; index < entries.Len(); index++ {
					entry := entries.Index(index)
					key := entry.FieldByName("Key").Interface()
					item := entry.FieldByName("Value").Interface()
					parts[index] = dispDescValue(key, desc.children[0]) + ": " + dispDescValue(item, desc.children[1])
				}
				return "Map(" + strings.Join(parts, ", ") + ")"
			}
		}
	case 'd':
		reflected := reflect.ValueOf(value)
		if reflected.Kind() == reflect.Struct {
			entries := reflected.FieldByName("Entries")
			if entries.IsValid() && entries.Kind() == reflect.Slice {
				parts := make([]string, entries.Len())
				for index := 0; index < entries.Len(); index++ {
					entry := entries.Index(index)
					key := entry.FieldByName("Key").String()
					item := entry.FieldByName("Value").Interface()
					parts[index] = key + ": " + dispDescValue(item, desc.children[0])
				}
				return "Dict(" + strings.Join(parts, ", ") + ")"
			}
		}
	case 'o':
		if variant, ok := value.(Variant); ok {
			if variant.Tag == "none" {
				return "None"
			}
			if len(variant.Values) > 0 {
				return "Some(" + dispDescValue(variant.Values[0], desc.children[0]) + ")"
			}
		}
	case 'r':
		if variant, ok := value.(Variant); ok {
			if variant.Tag == "ok" && len(variant.Values) > 0 {
				return "Ok(" + dispDescValue(variant.Values[0], desc.children[0]) + ")"
			}
			if variant.Tag == "err" && len(variant.Values) > 0 {
				return "Err(" + dispDescValue(variant.Values[0], desc.children[1]) + ")"
			}
		}
	case 't':
		if len(desc.children) == 0 {
			return desc.structName
		}
		reflected := reflect.ValueOf(value)
		if reflected.Kind() == reflect.Ptr && !reflected.IsNil() {
			reflected = reflected.Elem()
		}
		if reflected.Kind() == reflect.Struct {
			parts := make([]string, 0, len(desc.children))
			for index, child := range desc.children {
				if index >= reflected.NumField() {
					break
				}
				parts = append(parts, desc.fieldNames[index]+": "+dispDescValue(reflected.Field(index).Interface(), child))
			}
			return desc.structName + "(" + strings.Join(parts, ", ") + ")"
		}
	case 'e':
		if variant, ok := value.(Variant); ok {
			if variant.Type != "" {
				if fn, found := displayOverrides[variant.Package+"."+variant.Type]; found {
					return fn(variant)
				}
			}
			head := variant.Tag
			switch {
			case variant.Type != "":
				head = variant.Type + "." + variant.Tag
			default:
				if name, found := builtinVariant[variant.Tag]; found {
					head = name
				}
			}
			if len(variant.Values) == 0 {
				return head
			}
			children := desc.variants[variant.Tag]
			parts := make([]string, len(variant.Values))
			for index, item := range variant.Values {
				if index < len(children) {
					parts[index] = dispDescValue(item, children[index])
				} else {
					parts[index] = Disp(item)
				}
			}
			return head + "(" + strings.Join(parts, ", ") + ")"
		}
	}
	return Disp(value)
}

func sortedMapKeys(value reflect.Value) []any {
	keys := make([]any, 0, value.Len())
	for _, key := range value.MapKeys() {
		keys = append(keys, key.Interface())
	}
	sort.SliceStable(keys, func(left, right int) bool {
		return Cmp(keys[left], keys[right]) < 0
	})
	return keys
}

func cmpArray(a, b reflect.Value) int {
	limit := a.Len()
	if b.Len() < limit {
		limit = b.Len()
	}
	for index := 0; index < limit; index++ {
		if step := Cmp(a.Index(index).Interface(), b.Index(index).Interface()); step != 0 {
			return step
		}
	}
	return a.Len() - b.Len()
}

func cmpSlice(a, b reflect.Value) int {
	limit := a.Len()
	if b.Len() < limit {
		limit = b.Len()
	}
	for index := 0; index < limit; index++ {
		if step := Cmp(a.Index(index).Interface(), b.Index(index).Interface()); step != 0 {
			return step
		}
	}
	return a.Len() - b.Len()
}

func cmpMap(a, b reflect.Value) int {
	if a.Type() != b.Type() {
		return strings.Compare(Disp(a.Interface()), Disp(b.Interface()))
	}
	leftKeys := sortedMapKeys(a)
	rightKeys := sortedMapKeys(b)
	limit := len(leftKeys)
	if len(rightKeys) < limit {
		limit = len(rightKeys)
	}
	isSet := isSetMap(a.Type())
	for index := 0; index < limit; index++ {
		if step := Cmp(leftKeys[index], rightKeys[index]); step != 0 {
			return step
		}
		if !isSet {
			leftValue := a.MapIndex(reflect.ValueOf(leftKeys[index])).Interface()
			rightValue := b.MapIndex(reflect.ValueOf(rightKeys[index])).Interface()
			if step := Cmp(leftValue, rightValue); step != 0 {
				return step
			}
		}
	}
	return len(leftKeys) - len(rightKeys)
}

func Cmp(a, b any) int {
	if left, ok := a.(Cmper); ok {
		return left.LtCmp(b)
	}
	if leftBytes, ok := a.([]byte); ok {
		if rightBytes, ok := b.([]byte); ok {
			return bytesCmp(leftBytes, rightBytes)
		}
	}
	if left, right := reflect.ValueOf(a), reflect.ValueOf(b); left.IsValid() && right.IsValid() {
		if left.Kind() == reflect.Array && right.Kind() == reflect.Array {
			return cmpArray(left, right)
		}
		if left.Kind() == reflect.Slice && right.Kind() == reflect.Slice {
			return cmpSlice(left, right)
		}
		if left.Kind() == reflect.Map && right.Kind() == reflect.Map {
			return cmpMap(left, right)
		}
	}
	if left, ok := a.(Variant); ok {
		if right, ok := b.(Variant); ok {
			if left.Order != right.Order {
				return compareOrdered(left.Order < right.Order, left.Order > right.Order)
			}
			limit := len(left.Values)
			if len(right.Values) < limit {
				limit = len(right.Values)
			}
			for index := 0; index < limit; index++ {
				if step := Cmp(left.Values[index], right.Values[index]); step != 0 {
					return step
				}
			}
			return len(left.Values) - len(right.Values)
		}
	}
	switch left := a.(type) {
	case int8:
		if right, ok := b.(int8); ok {
			return compareOrdered(left < right, left > right)
		}
	case int16:
		if right, ok := b.(int16); ok {
			return compareOrdered(left < right, left > right)
		}
	case int32:
		if right, ok := b.(int32); ok {
			return compareOrdered(left < right, left > right)
		}
	case int64:
		if right, ok := b.(int64); ok {
			return compareOrdered(left < right, left > right)
		}
	case uint8:
		if right, ok := b.(uint8); ok {
			return compareOrdered(left < right, left > right)
		}
	case uint16:
		if right, ok := b.(uint16); ok {
			return compareOrdered(left < right, left > right)
		}
	case uint32:
		if right, ok := b.(uint32); ok {
			return compareOrdered(left < right, left > right)
		}
	case uint64:
		if right, ok := b.(uint64); ok {
			return compareOrdered(left < right, left > right)
		}
	case string:
		if right, ok := b.(string); ok {
			return strings.Compare(left, right)
		}
	case bool:
		if right, ok := b.(bool); ok {
			if left == right {
				return 0
			}
			if !left {
				return -1
			}
			return 1
		}
	}
	return strings.Compare(Disp(a), Disp(b))
}

func compareOrdered(less, greater bool) int {
	if less {
		return -1
	}
	if greater {
		return 1
	}
	return 0
}

// Copy deep-copies mutable host containers while preserving opaque pointers.
func Copy[T any](value T) T {
	if !reflect.ValueOf(&value).Elem().IsValid() {
		var zero T
		return zero
	}
	return deepCopy(reflect.ValueOf(value)).Interface().(T)
}

func deepCopy(value reflect.Value) reflect.Value {
	if !value.IsValid() {
		return value
	}
	switch value.Kind() {
	case reflect.Interface:
		if value.IsNil() {
			return reflect.Zero(value.Type())
		}
		copied := deepCopy(value.Elem())
		out := reflect.New(value.Type()).Elem()
		out.Set(copied)
		return out
	case reflect.Slice:
		if value.IsNil() {
			return reflect.Zero(value.Type())
		}
		out := reflect.MakeSlice(value.Type(), value.Len(), value.Len())
		for index := 0; index < value.Len(); index++ {
			out.Index(index).Set(deepCopy(value.Index(index)))
		}
		return out
	case reflect.Array:
		out := reflect.New(value.Type()).Elem()
		for index := 0; index < value.Len(); index++ {
			out.Index(index).Set(deepCopy(value.Index(index)))
		}
		return out
	case reflect.Map:
		if value.IsNil() {
			return reflect.Zero(value.Type())
		}
		out := reflect.MakeMapWithSize(value.Type(), value.Len())
		iter := value.MapRange()
		for iter.Next() {
			out.SetMapIndex(deepCopy(iter.Key()), deepCopy(iter.Value()))
		}
		return out
	case reflect.Ptr:
		return value
	case reflect.Struct:
		out := reflect.New(value.Type()).Elem()
		for index := 0; index < value.NumField(); index++ {
			field := out.Field(index)
			if !field.CanSet() {
				continue
			}
			field.Set(deepCopy(value.Field(index)))
		}
		return out
	default:
		return value
	}
}

// --- Encoded text type declarations ----------------------------------------

type Ascii string
type Utf8 string
type Utf16 []uint16
type Utf32 []rune

func ValidateAscii(value Ascii) {
	for index := 0; index < len(value); index++ {
		if value[index] > 0x7F {
			panic("invalid Ascii: byte above 0x7F")
		}
	}
}

func ValidateUtf8(value Utf8) {
	if !utf8.ValidString(string(value)) {
		panic("invalid Utf8: not valid UTF-8")
	}
}

func ValidateUtf16(value Utf16) {
	_ = value
}

func ValidateUtf32(value Utf32) {
	for _, cp := range value {
		if cp < 0 || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF) {
			panic("invalid Utf32: lone surrogate or out-of-range scalar")
		}
	}
}

// ValidateStr rejects host strings that do not satisfy the LT Str invariant.
func ValidateStr(value string) {
	if !utf8.ValidString(value) || strings.IndexByte(value, 0) >= 0 {
		panic("invalid Str: expected valid UTF-8 without U+0000")
	}
}

// ValidateAny validates a value whose generic type parameter is erased at the
// Go API boundary, mirroring Rust's `T: LtValidate` bound.
func ValidateAny(value any) {
	validateAnyValue(reflect.ValueOf(value), make(map[uintptr]bool))
}

func validateAnyValue(value reflect.Value, seen map[uintptr]bool) {
	if !value.IsValid() {
		return
	}
	if value.CanInterface() {
		switch typed := value.Interface().(type) {
		case Ascii:
			ValidateAscii(typed)
			return
		case Utf8:
			ValidateUtf8(typed)
			return
		case Utf16:
			ValidateUtf16(typed)
			return
		case Utf32:
			ValidateUtf32(typed)
			return
		}
	}
	switch value.Kind() {
	case reflect.Interface:
		if !value.IsNil() {
			validateAnyValue(value.Elem(), seen)
		}
	case reflect.Pointer:
		if value.IsNil() {
			return
		}
		ptr := value.Pointer()
		if seen[ptr] {
			return
		}
		seen[ptr] = true
		validateAnyValue(value.Elem(), seen)
	case reflect.String:
		if value.Type().Name() == "JsonNumber" {
			if !boundaryJsonNumberValid(value.String()) {
				panic("invalid JsonNumber")
			}
			return
		}
		ValidateUtf8(Utf8(value.String()))
	case reflect.Slice:
		if value.IsNil() || value.Type().Elem().Kind() == reflect.Uint8 {
			return
		}
		ptr := value.Pointer()
		if ptr != 0 {
			if seen[ptr] {
				return
			}
			seen[ptr] = true
		}
		for index := 0; index < value.Len(); index++ {
			validateAnyValue(value.Index(index), seen)
		}
	case reflect.Array:
		for index := 0; index < value.Len(); index++ {
			validateAnyValue(value.Index(index), seen)
		}
	case reflect.Map:
		if value.IsNil() {
			return
		}
		ptr := value.Pointer()
		if ptr != 0 {
			if seen[ptr] {
				return
			}
			seen[ptr] = true
		}
		iter := value.MapRange()
		for iter.Next() {
			validateAnyValue(iter.Key(), seen)
			validateAnyValue(iter.Value(), seen)
		}
	case reflect.Struct:
		for index := 0; index < value.NumField(); index++ {
			field := value.Field(index)
			if field.CanInterface() {
				validateAnyValue(field, seen)
			}
		}
	}
}

// --- Boundary parameter conversion -----------------------------------------

func ConvertAscii(value Ascii) Ascii {
	var out []rune
	for _, ch := range string(value) {
		if ch <= 0x7F {
			out = append(out, ch)
		} else {
			out = append(out, '?')
		}
	}
	return Ascii(string(out))
}

func ConvertUtf8(value Utf8) Utf8 {
	var out []rune
	for _, ch := range string(value) {
		if ch == utf8.RuneError {
			// A literal U+FFFD and invalid bytes both decode here; re-encode
			// valid replacement characters unchanged and invalid bytes as U+FFFD.
			out = append(out, ch)
		} else {
			out = append(out, ch)
		}
	}
	// Fix invalid bytes specifically by decoding byte by byte.
	text := string(value)
	if utf8.ValidString(text) {
		return value
	}
	var b strings.Builder
	for len(text) > 0 {
		r, size := utf8.DecodeRuneInString(text)
		if r == utf8.RuneError && size == 1 {
			b.WriteRune(utf8.RuneError)
			text = text[1:]
		} else {
			b.WriteRune(r)
			text = text[size:]
		}
	}
	return Utf8(b.String())
}

func ConvertUtf16(value Utf16) Utf16 { return value }

func ConvertUtf32(value Utf32) Utf32 {
	out := make(Utf32, len(value))
	for index, cp := range value {
		if cp < 0 || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF) {
			out[index] = 0xFFFD
		} else {
			out[index] = cp
		}
	}
	return out
}

// Boundary recursively converts host API parameter values under convert mode.
func Boundary[T any](value T, mode string) T {
	return boundaryValue(reflect.ValueOf(value), mode).Interface().(T)
}

func boundaryValue(value reflect.Value, mode string) reflect.Value {
	if !value.IsValid() {
		return value
	}
	if value.CanInterface() {
		if value.Type().Name() == "JsonNumber" {
			text := value.String()
			if !boundaryJsonNumberValid(text) {
				panic("invalid JsonNumber")
			}
			return value
		}
		switch typed := value.Interface().(type) {
		case Ascii:
			if mode == "trap" {
				ValidateAscii(typed)
				return value
			}
			return reflect.ValueOf(ConvertAscii(typed))
		case Utf8:
			if mode == "trap" {
				ValidateUtf8(typed)
				return value
			}
			return reflect.ValueOf(ConvertUtf8(typed))
		case Utf16:
			if mode == "trap" {
				ValidateUtf16(typed)
				return value
			}
			return reflect.ValueOf(ConvertUtf16(typed))
		case Utf32:
			if mode == "trap" {
				ValidateUtf32(typed)
				return value
			}
			return reflect.ValueOf(ConvertUtf32(typed))
		}
	}
	switch value.Kind() {
	case reflect.Interface:
		if value.IsNil() {
			return value
		}
		out := reflect.New(value.Type()).Elem()
		out.Set(boundaryValue(value.Elem(), mode))
		return out
	case reflect.Slice:
		if value.IsNil() {
			return value
		}
		out := reflect.MakeSlice(value.Type(), value.Len(), value.Len())
		for index := 0; index < value.Len(); index++ {
			out.Index(index).Set(boundaryValue(value.Index(index), mode))
		}
		return out
	case reflect.Array:
		out := reflect.New(value.Type()).Elem()
		for index := 0; index < value.Len(); index++ {
			out.Index(index).Set(boundaryValue(value.Index(index), mode))
		}
		return out
	case reflect.Map:
		if value.IsNil() {
			return value
		}
		out := reflect.MakeMapWithSize(value.Type(), value.Len())
		iter := value.MapRange()
		for iter.Next() {
			out.SetMapIndex(boundaryValue(iter.Key(), mode), boundaryValue(iter.Value(), mode))
		}
		return out
	case reflect.Ptr:
		return value
	case reflect.Struct:
		out := reflect.New(value.Type()).Elem()
		for index := 0; index < value.NumField(); index++ {
			field := out.Field(index)
			if !field.CanSet() {
				continue
			}
			field.Set(boundaryValue(value.Field(index), mode))
		}
		return out
	default:
		return value
	}
}


func boundaryJsonNumberValid(raw string) bool {
	index := 0
	if index < len(raw) && raw[index] == '-' {
		index++
	}
	if index >= len(raw) {
		return false
	}
	if raw[index] == '0' {
		index++
		if index < len(raw) && raw[index] >= '0' && raw[index] <= '9' {
			return false
		}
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
