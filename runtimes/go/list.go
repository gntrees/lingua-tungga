// Package lt is the Lingua Tungga runtime (list).
package lt

import (
	"sort"
	"strings"
)

func compareItems[T any](left []T, right []T) int {
	limit := len(left)
	if len(right) < limit {
		limit = len(right)
	}
	for index := 0; index < limit; index++ {
		if step := Cmp(left[index], right[index]); step != 0 {
			return step
		}
	}
	return len(left) - len(right)
}

// --- List<T>: native slice --------------------------------------------------

func ListLen[T any](items []T) uint64 { return uint64(len(items)) }

func ListGet[T any](items []T, index uint64) Variant {
	if index >= uint64(len(items)) {
		return None()
	}
	return Some(items[index])
}

func ListPush[T any](items []T, value T) []T {
	out := make([]T, 0, len(items)+1)
	out = append(out, items...)
	return append(out, value)
}

// ListPushMut appends in place; only emitted when ownership analysis proves
// the slice has a single owner.
func ListPushMut[T any](items []T, value T) []T {
	return append(items, value)
}

func ListPop[T any](items []T) Variant {
	if len(items) == 0 {
		return None()
	}
	return Some(items[len(items)-1])
}

func MapList[T any, U any](items []T, f func(T) U) []U {
	mapped := make([]U, len(items))
	for index, item := range items {
		mapped[index] = f(item)
	}
	return mapped
}

func ListFilter[T any](items []T, f func(T) bool) []T {
	kept := make([]T, 0, len(items))
	for _, item := range items {
		if f(item) {
			kept = append(kept, item)
		}
	}
	return kept
}

func FoldList[T any, A any](items []T, init A, f func(A, T) A) A {
	result := init
	for _, item := range items {
		result = f(result, item)
	}
	return result
}

func ListAny[T any](items []T, f func(T) bool) bool {
	for _, item := range items {
		if f(item) {
			return true
		}
	}
	return false
}

func ListAll[T any](items []T, f func(T) bool) bool {
	for _, item := range items {
		if !f(item) {
			return false
		}
	}
	return true
}

func ListSort[T any](items []T) []T {
	sorted := append([]T{}, items...)
	sort.SliceStable(sorted, func(i, j int) bool {
		return Cmp(sorted[i], sorted[j]) < 0
	})
	return sorted
}

// ListEnumerate pairs each element with its index.
func ListEnumerate[T any, P any](items []T, pair func(uint64, T) P) []P {
	out := make([]P, len(items))
	for index, item := range items {
		out[index] = pair(uint64(index), item)
	}
	return out
}

// ListZip pairs elements positionally, stopping at the shorter list.
func ListZip[A any, B any, P any](left []A, right []B, pair func(A, B) P) []P {
	limit := len(left)
	if len(right) < limit {
		limit = len(right)
	}
	out := make([]P, 0, limit)
	for index := 0; index < limit; index++ {
		out = append(out, pair(left[index], right[index]))
	}
	return out
}

// SortBy orders the list by the key each element maps to. It is a free
// function because Go methods cannot introduce their own type parameters.
func SortBy[T any, K any](items []T, key func(T) K) []T {
	sorted := append([]T{}, items...)
	sort.SliceStable(sorted, func(i, j int) bool {
		return Cmp(key(sorted[i]), key(sorted[j])) < 0
	})
	return sorted
}

// OrderingOf maps a Cmp result onto the prelude's Ordering variants.
func OrderingOf(result int, less Variant, equal Variant, greater Variant) Variant {
	if result < 0 {
		return less
	}
	if result > 0 {
		return greater
	}
	return equal
}

func ListReverse[T any](items []T) []T {
	reversed := make([]T, len(items))
	for index, item := range items {
		reversed[len(items)-1-index] = item
	}
	return reversed
}

func ListConcat[T any](left []T, right []T) []T {
	out := make([]T, 0, len(left)+len(right))
	out = append(out, left...)
	out = append(out, right...)
	return out
}

func ListContains[T any](items []T, value T) bool {
	for _, item := range items {
		if Eq(item, value) {
			return true
		}
	}
	return false
}

func ListIndexOf[T any](items []T, value T) Variant {
	for index, item := range items {
		if Eq(item, value) {
			return Some(uint64(index))
		}
	}
	return None()
}

func JoinList(l []string, separator string) string {
	return strings.Join(l, separator)
}

func listClampIndex(index uint64, length int) uint64 {
	limit := uint64(length)
	if index > limit {
		return limit
	}
	return index
}

func ListSlice[T any](items []T, start uint64, end uint64) []T {
	first := listClampIndex(start, len(items))
	last := listClampIndex(end, len(items))
	if first > last {
		return []T{}
	}
	out := make([]T, last-first)
	copy(out, items[first:last])
	return out
}

func ListTake[T any](items []T, count uint64) []T {
	last := listClampIndex(count, len(items))
	out := make([]T, last)
	copy(out, items[:last])
	return out
}

func ListDrop[T any](items []T, count uint64) []T {
	first := listClampIndex(count, len(items))
	out := make([]T, uint64(len(items))-first)
	copy(out, items[first:])
	return out
}

func ListFlatMap[T any, U any](items []T, f func(T) []U) []U {
	out := []U{}
	for _, item := range items {
		out = append(out, f(item)...)
	}
	return out
}

func ListUnique[T any](items []T) []T {
	out := make([]T, 0, len(items))
	for _, item := range items {
		seen := false
		for _, existing := range out {
			if Eq(existing, item) {
				seen = true
				break
			}
		}
		if !seen {
			out = append(out, item)
		}
	}
	return out
}

func ListMin[T any](items []T) Variant {
	if len(items) == 0 {
		return None()
	}
	best := items[0]
	for _, item := range items[1:] {
		if Cmp(item, best) < 0 {
			best = item
		}
	}
	return Some(best)
}

func ListMax[T any](items []T) Variant {
	if len(items) == 0 {
		return None()
	}
	best := items[0]
	for _, item := range items[1:] {
		if Cmp(item, best) > 0 {
			best = item
		}
	}
	return Some(best)
}
