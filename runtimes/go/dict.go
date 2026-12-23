// Package lt is the Lingua Tungga runtime (dict).
package lt

import (
	"sort"
	"strings"
)

// Dict is the required insertion-ordered wrapper: Go's native maps do not
// preserve insertion order. LtEq ignores order; LtCmp is canonical (entries
// compared by key) so equal dicts always compare equal.
type DictEntry[V any] struct {
	Key   Utf8
	Value V
}

type Dict[V any] struct {
	Entries []DictEntry[V]
	Index   map[Utf8]V
}

func NewDict[V any](entries []DictEntry[V]) Dict[V] {
	ordered := make([]DictEntry[V], 0, len(entries))
	positions := make(map[Utf8]int, len(entries))
	for _, entry := range entries {
		if position, ok := positions[entry.Key]; ok {
			// Updating a key keeps its original position, like a Python dict.
			ordered[position] = entry
		} else {
			positions[entry.Key] = len(ordered)
			ordered = append(ordered, entry)
		}
	}
	index := make(map[Utf8]V, len(ordered))
	for _, entry := range ordered {
		index[entry.Key] = entry.Value
	}
	return Dict[V]{Entries: ordered, Index: index}
}

func compareDictEntries[V any](left []DictEntry[V], right []DictEntry[V]) int {
	limit := len(left)
	if len(right) < limit {
		limit = len(right)
	}
	for index := 0; index < limit; index++ {
		if step := strings.Compare(string(left[index].Key), string(right[index].Key)); step != 0 {
			return step
		}
		if step := Cmp(left[index].Value, right[index].Value); step != 0 {
			return step
		}
	}
	return len(left) - len(right)
}

func (d Dict[V]) Len() uint64 { return uint64(len(d.Entries)) }

func (d Dict[V]) Get(key Utf8) Variant {
	if value, ok := d.Index[key]; ok {
		return Some(value)
	}
	return None()
}

func (d Dict[V]) Insert(key Utf8, value V) Dict[V] {
	return NewDict(append(append([]DictEntry[V]{}, d.Entries...), DictEntry[V]{Key: key, Value: value}))
}

// InsertMut updates the wrapper in place; only emitted when ownership analysis
// proves the Dict has a single owner.
func (d Dict[V]) InsertMut(key Utf8, value V) Dict[V] {
	for index := range d.Entries {
		if d.Entries[index].Key == key {
			d.Entries[index].Value = value
			if d.Index != nil {
				d.Index[key] = value
			}
			return d
		}
	}
	d.Entries = append(d.Entries, DictEntry[V]{Key: key, Value: value})
	if d.Index == nil {
		d.Index = make(map[Utf8]V)
	}
	d.Index[key] = value
	return d
}

func (d Dict[V]) RemoveMut(key Utf8) Dict[V] {
	position := -1
	for index := range d.Entries {
		if d.Entries[index].Key == key {
			position = index
			break
		}
	}
	if position < 0 {
		return d
	}
	copy(d.Entries[position:], d.Entries[position+1:])
	var zero DictEntry[V]
	d.Entries[len(d.Entries)-1] = zero
	d.Entries = d.Entries[:len(d.Entries)-1]
	if d.Index != nil {
		delete(d.Index, key)
	}
	return d
}

func (d Dict[V]) Remove(key Utf8) Dict[V] {
	kept := make([]DictEntry[V], 0, len(d.Entries))
	for _, entry := range d.Entries {
		if entry.Key != key {
			kept = append(kept, entry)
		}
	}
	return NewDict(kept)
}

func (d Dict[V]) Keys() []Utf8 {
	keys := make([]Utf8, len(d.Entries))
	for index, entry := range d.Entries {
		keys[index] = entry.Key
	}
	return keys
}

func (d Dict[V]) Values() []V {
	values := make([]V, len(d.Entries))
	for index, entry := range d.Entries {
		values[index] = entry.Value
	}
	return values
}

func (d Dict[V]) ContainsKey(key Utf8) bool {
	_, ok := d.Index[key]
	return ok
}

func (d Dict[V]) LtEq(other any) bool {
	o, ok := other.(Dict[V])
	if !ok || len(o.Entries) != len(d.Entries) {
		return false
	}
	for _, entry := range d.Entries {
		value, found := o.Index[entry.Key]
		if !found || !Eq(entry.Value, value) {
			return false
		}
	}
	return true
}

func (d Dict[V]) LtCmp(other any) int {
	o, ok := other.(Dict[V])
	if !ok {
		return 0
	}
	left := append([]DictEntry[V]{}, d.Entries...)
	right := append([]DictEntry[V]{}, o.Entries...)
	sort.SliceStable(left, func(i, j int) bool { return left[i].Key < left[j].Key })
	sort.SliceStable(right, func(i, j int) bool { return right[i].Key < right[j].Key })
	return compareDictEntries(left, right)
}

func (d Dict[V]) String() string { return d.LtDisplay() }

func (d Dict[V]) LtDisplay() string {
	parts := make([]string, len(d.Entries))
	for index, entry := range d.Entries {
		parts[index] = string(entry.Key) + ": " + Disp(entry.Value)
	}
	return "Dict(" + strings.Join(parts, ", ") + ")"
}

// DictEntries pairs every key with its value, in insertion order.
func DictEntries[V any, P any](d Dict[V], pair func(Utf8, V) P) []P {
	out := make([]P, len(d.Entries))
	for index, entry := range d.Entries {
		out[index] = pair(entry.Key, entry.Value)
	}
	return out
}
