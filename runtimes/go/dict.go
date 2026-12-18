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
	Key   string
	Value V
}

type Dict[V any] struct {
	Entries []DictEntry[V]
	Index   map[string]V
}

func NewDict[V any](entries []DictEntry[V]) Dict[V] {
	ordered := make([]DictEntry[V], 0, len(entries))
	positions := make(map[string]int, len(entries))
	for _, entry := range entries {
		if position, ok := positions[entry.Key]; ok {
			// Updating a key keeps its original position, like a Python dict.
			ordered[position] = entry
		} else {
			positions[entry.Key] = len(ordered)
			ordered = append(ordered, entry)
		}
	}
	index := make(map[string]V, len(ordered))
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
		if step := strings.Compare(left[index].Key, right[index].Key); step != 0 {
			return step
		}
		if step := Cmp(left[index].Value, right[index].Value); step != 0 {
			return step
		}
	}
	return len(left) - len(right)
}

func (d Dict[V]) Len() int64 { return int64(len(d.Entries)) }

func (d Dict[V]) Get(key string) Variant {
	if value, ok := d.Index[key]; ok {
		return Some(value)
	}
	return None()
}

func (d Dict[V]) Insert(key string, value V) Dict[V] {
	return NewDict(append(append([]DictEntry[V]{}, d.Entries...), DictEntry[V]{Key: key, Value: value}))
}

func (d Dict[V]) Remove(key string) Dict[V] {
	kept := make([]DictEntry[V], 0, len(d.Entries))
	for _, entry := range d.Entries {
		if entry.Key != key {
			kept = append(kept, entry)
		}
	}
	return NewDict(kept)
}

func (d Dict[V]) Keys() []string {
	keys := make([]string, len(d.Entries))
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

func (d Dict[V]) ContainsKey(key string) bool {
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
		parts[index] = entry.Key + ": " + Disp(entry.Value)
	}
	return "Dict(" + strings.Join(parts, ", ") + ")"
}

// DictEntries pairs every key with its value, in insertion order.
func DictEntries[V any, P any](d Dict[V], pair func(string, V) P) []P {
	out := make([]P, len(d.Entries))
	for index, entry := range d.Entries {
		out[index] = pair(entry.Key, entry.Value)
	}
	return out
}
