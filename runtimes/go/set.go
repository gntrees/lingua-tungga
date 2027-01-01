// Package lt is the Lingua Tungga runtime (set).
package lt

import (
	"sort"
	"strings"
)

// --- Native Set<T>: map[T]struct{} with sorted helpers ----------------------

func SetLen[T comparable](value map[T]struct{}) uint64 { return uint64(len(value)) }

func SetInsert[T comparable](value map[T]struct{}, item T) map[T]struct{} {
	out := make(map[T]struct{}, len(value)+1)
	for entry := range value {
		out[entry] = struct{}{}
	}
	out[item] = struct{}{}
	return out
}

func SetRemove[T comparable](value map[T]struct{}, item T) map[T]struct{} {
	out := make(map[T]struct{}, len(value))
	for entry := range value {
		if entry != item {
			out[entry] = struct{}{}
		}
	}
	return out
}

func SetContains[T comparable](value map[T]struct{}, item T) bool {
	_, ok := value[item]
	return ok
}

func SetUnion[T comparable](left map[T]struct{}, right map[T]struct{}) map[T]struct{} {
	out := make(map[T]struct{}, len(left)+len(right))
	for item := range left {
		out[item] = struct{}{}
	}
	for item := range right {
		out[item] = struct{}{}
	}
	return out
}

func SetIntersect[T comparable](left map[T]struct{}, right map[T]struct{}) map[T]struct{} {
	out := make(map[T]struct{})
	for item := range left {
		if _, ok := right[item]; ok {
			out[item] = struct{}{}
		}
	}
	return out
}

func SetDifference[T comparable](left map[T]struct{}, right map[T]struct{}) map[T]struct{} {
	out := make(map[T]struct{})
	for item := range left {
		if _, ok := right[item]; !ok {
			out[item] = struct{}{}
		}
	}
	return out
}

func SetIsSubset[T comparable](left map[T]struct{}, right map[T]struct{}) bool {
	for item := range left {
		if _, ok := right[item]; !ok { return false }
	}
	return true
}

func SetIsSuperset[T comparable](left map[T]struct{}, right map[T]struct{}) bool {
	return SetIsSubset(right, left)
}

func SetSymmetricDifference[T comparable](left map[T]struct{}, right map[T]struct{}) map[T]struct{} {
	out := make(map[T]struct{})
	for item := range left {
		if _, ok := right[item]; !ok { out[item] = struct{}{} }
	}
	for item := range right {
		if _, ok := left[item]; !ok { out[item] = struct{}{} }
	}
	return out
}

func SetItems[T comparable](value map[T]struct{}) []T {
	items := make([]T, 0, len(value))
	for item := range value {
		items = append(items, item)
	}
	sort.SliceStable(items, func(i, j int) bool { return Cmp(items[i], items[j]) < 0 })
	return items
}

// --- Ordered-entry fallback for non-comparable/composite elements -----------

type Set[T any] struct {
	Items []T
}

func NewSet[T any]() Set[T] { return Set[T]{} }

func setOf[T any](values []T) Set[T] {
	unique := make([]T, 0, len(values))
	for _, value := range values {
		found := false
		for _, existing := range unique {
			if Eq(existing, value) {
				found = true
				break
			}
		}
		if !found {
			unique = append(unique, value)
		}
	}
	sort.SliceStable(unique, func(i, j int) bool { return Cmp(unique[i], unique[j]) < 0 })
	return Set[T]{Items: unique}
}

func (s Set[T]) Len() uint64 { return uint64(len(s.Items)) }

func (s Set[T]) Insert(value T) Set[T] { return setOf(append(append([]T{}, s.Items...), value)) }

func (s Set[T]) Remove(value T) Set[T] {
	kept := make([]T, 0, len(s.Items))
	for _, item := range s.Items {
		if !Eq(item, value) {
			kept = append(kept, item)
		}
	}
	return setOf(kept)
}

func (s Set[T]) Contains(value T) bool {
	for _, item := range s.Items {
		if Eq(item, value) {
			return true
		}
	}
	return false
}

func (s Set[T]) Union(other Set[T]) Set[T] {
	return setOf(append(append([]T{}, s.Items...), other.Items...))
}

func (s Set[T]) Intersect(other Set[T]) Set[T] {
	kept := make([]T, 0, len(s.Items))
	for _, item := range s.Items {
		if other.Contains(item) {
			kept = append(kept, item)
		}
	}
	return setOf(kept)
}

func (s Set[T]) Difference(other Set[T]) Set[T] {
	kept := make([]T, 0, len(s.Items))
	for _, item := range s.Items {
		if !other.Contains(item) {
			kept = append(kept, item)
		}
	}
	return setOf(kept)
}

func (s Set[T]) IsSubset(other Set[T]) bool {
	for _, item := range s.Items {
		if !other.Contains(item) { return false }
	}
	return true
}

func (s Set[T]) IsSuperset(other Set[T]) bool { return other.IsSubset(s) }

func (s Set[T]) SymmetricDifference(other Set[T]) Set[T] {
	out := make([]T, 0, len(s.Items)+len(other.Items))
	for _, item := range s.Items {
		if !other.Contains(item) { out = append(out, item) }
	}
	for _, item := range other.Items {
		if !s.Contains(item) { out = append(out, item) }
	}
	return setOf(out)
}

func (s Set[T]) LtEq(other any) bool {
	o, ok := other.(Set[T])
	if !ok || len(o.Items) != len(s.Items) {
		return false
	}
	for index := range s.Items {
		if !Eq(s.Items[index], o.Items[index]) {
			return false
		}
	}
	return true
}

func (s Set[T]) LtCmp(other any) int {
	o, ok := other.(Set[T])
	if !ok {
		return 0
	}
	return compareItems(s.Items, o.Items)
}

func (s Set[T]) String() string { return s.LtDisplay() }

func (s Set[T]) LtDisplay() string {
	parts := make([]string, len(s.Items))
	for index, item := range s.Items {
		parts[index] = Disp(item)
	}
	return "Set(" + strings.Join(parts, ", ") + ")"
}
