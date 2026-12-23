// Package lt is the Lingua Tungga runtime (map).
package lt

import (
	"sort"
	"strings"
)

// --- Native Map<K,V>: map[K]V with sorted helpers ---------------------------

func MapLen[K comparable, V any](value map[K]V) uint64 { return uint64(len(value)) }

func MapGet[K comparable, V any](value map[K]V, key K) Variant {
	if item, ok := value[key]; ok {
		return Some(item)
	}
	return None()
}

func MapInsert[K comparable, V any](value map[K]V, key K, item V) map[K]V {
	out := make(map[K]V, len(value)+1)
	for entryKey, entryValue := range value {
		out[entryKey] = entryValue
	}
	out[key] = item
	return out
}

func MapInsertMut[K comparable, V any](value map[K]V, key K, item V) map[K]V {
	value[key] = item
	return value
}

func MapRemoveMut[K comparable, V any](value map[K]V, key K) map[K]V {
	delete(value, key)
	return value
}

func MapRemove[K comparable, V any](value map[K]V, key K) map[K]V {
	out := make(map[K]V, len(value))
	for entryKey, entryValue := range value {
		if entryKey != key {
			out[entryKey] = entryValue
		}
	}
	return out
}

func MapKeys[K comparable, V any](value map[K]V) []K {
	keys := make([]K, 0, len(value))
	for key := range value {
		keys = append(keys, key)
	}
	sort.SliceStable(keys, func(i, j int) bool { return Cmp(keys[i], keys[j]) < 0 })
	return keys
}

func MapValues[K comparable, V any](value map[K]V) []V {
	keys := MapKeys(value)
	values := make([]V, len(keys))
	for index, key := range keys {
		values[index] = value[key]
	}
	return values
}

func MapContainsKey[K comparable, V any](value map[K]V, key K) bool {
	_, ok := value[key]
	return ok
}

func NativeMapFrom[K comparable, V any, E any](entries []E, key func(E) K, value func(E) V) map[K]V {
	out := make(map[K]V, len(entries))
	for _, entry := range entries {
		out[key(entry)] = value(entry)
	}
	return out
}

func NativeMapEntries[K comparable, V any, P any](value map[K]V, pair func(K, V) P) []P {
	keys := MapKeys(value)
	out := make([]P, len(keys))
	for index, key := range keys {
		out[index] = pair(key, value[key])
	}
	return out
}

// --- Ordered-entry fallback for non-comparable/composite keys ---------------

func compareEntries[K any, V any](left []Entry[K, V], right []Entry[K, V]) int {
	limit := len(left)
	if len(right) < limit {
		limit = len(right)
	}
	for index := 0; index < limit; index++ {
		if step := Cmp(left[index].Key, right[index].Key); step != 0 {
			return step
		}
		if step := Cmp(left[index].Value, right[index].Value); step != 0 {
			return step
		}
	}
	return len(left) - len(right)
}

type Entry[K any, V any] struct {
	Key   K
	Value V
}

type Map[K any, V any] struct {
	Entries []Entry[K, V]
}

func NewMap[K any, V any]() Map[K, V] { return Map[K, V]{} }

func mapOf[K any, V any](entries []Entry[K, V]) Map[K, V] {
	sorted := append([]Entry[K, V]{}, entries...)
	sort.SliceStable(sorted, func(i, j int) bool {
		return Cmp(sorted[i].Key, sorted[j].Key) < 0
	})
	// Sorted keys make equal keys adjacent, so one pass replaces the old O(n^2)
	// scan. The later entry wins, which keeps `insert` last-wins.
	unique := make([]Entry[K, V], 0, len(sorted))
	for _, entry := range sorted {
		last := len(unique) - 1
		if last >= 0 && Eq(unique[last].Key, entry.Key) {
			unique[last] = entry
		} else {
			unique = append(unique, entry)
		}
	}
	return Map[K, V]{Entries: unique}
}

func (m Map[K, V]) Len() uint64 { return uint64(len(m.Entries)) }

func (m Map[K, V]) slot(key K) int {
	low, high := 0, len(m.Entries)-1
	for low <= high {
		middle := (low + high) / 2
		step := Cmp(m.Entries[middle].Key, key)
		if step == 0 {
			return middle
		}
		if step < 0 {
			low = middle + 1
		} else {
			high = middle - 1
		}
	}
	return -1
}

func (m Map[K, V]) Get(key K) Variant {
	if slot := m.slot(key); slot >= 0 && Eq(m.Entries[slot].Key, key) {
		return Some(m.Entries[slot].Value)
	}
	for _, entry := range m.Entries {
		if Eq(entry.Key, key) {
			return Some(entry.Value)
		}
	}
	return None()
}

func (m Map[K, V]) Insert(key K, value V) Map[K, V] {
	return mapOf(append(append([]Entry[K, V]{}, m.Entries...), Entry[K, V]{Key: key, Value: value}))
}

func (m Map[K, V]) Remove(key K) Map[K, V] {
	kept := make([]Entry[K, V], 0, len(m.Entries))
	for _, entry := range m.Entries {
		if !Eq(entry.Key, key) {
			kept = append(kept, entry)
		}
	}
	return mapOf(kept)
}

func (m Map[K, V]) Keys() []K {
	keys := make([]K, len(m.Entries))
	for index, entry := range m.Entries {
		keys[index] = entry.Key
	}
	return keys
}

func (m Map[K, V]) Values() []V {
	values := make([]V, len(m.Entries))
	for index, entry := range m.Entries {
		values[index] = entry.Value
	}
	return values
}

func (m Map[K, V]) ContainsKey(key K) bool {
	if slot := m.slot(key); slot >= 0 && Eq(m.Entries[slot].Key, key) {
		return true
	}
	for _, entry := range m.Entries {
		if Eq(entry.Key, key) {
			return true
		}
	}
	return false
}

func (m Map[K, V]) LtCmp(other any) int {
	o, ok := other.(Map[K, V])
	if !ok {
		return 0
	}
	return compareEntries(m.Entries, o.Entries)
}

func (m Map[K, V]) LtEq(other any) bool {
	o, ok := other.(Map[K, V])
	if !ok || len(o.Entries) != len(m.Entries) {
		return false
	}
	for index := range m.Entries {
		if !Eq(m.Entries[index].Key, o.Entries[index].Key) ||
			!Eq(m.Entries[index].Value, o.Entries[index].Value) {
			return false
		}
	}
	return true
}

func MapFrom[K any, V any, E any](entries []E, key func(E) K, value func(E) V) Map[K, V] {
	pairs := make([]Entry[K, V], 0, len(entries))
	for _, entry := range entries {
		pairs = append(pairs, Entry[K, V]{Key: key(entry), Value: value(entry)})
	}
	return mapOf(pairs)
}

// MapEntries pairs every key with its value, in key order.
func MapEntries[K any, V any, P any](m Map[K, V], pair func(K, V) P) []P {
	out := make([]P, len(m.Entries))
	for index, entry := range m.Entries {
		out[index] = pair(entry.Key, entry.Value)
	}
	return out
}

func (m Map[K, V]) String() string { return m.LtDisplay() }

func (m Map[K, V]) LtDisplay() string {
	parts := make([]string, len(m.Entries))
	for index, entry := range m.Entries {
		parts[index] = Disp(entry.Key) + ": " + Disp(entry.Value)
	}
	return "Map(" + strings.Join(parts, ", ") + ")"
}
