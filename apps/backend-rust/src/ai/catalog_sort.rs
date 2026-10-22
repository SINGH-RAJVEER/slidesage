// Derived from Go src/sort/zsortfunc.go, Copyright 2022 The Go Authors.
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are met:
// * Redistributions of source code must retain the above copyright notice,
//   this list of conditions and the following disclaimer.
// * Redistributions in binary form must reproduce the above copyright notice,
//   this list of conditions and the following disclaimer in the documentation
//   and/or other materials provided with the distribution.
// * Neither the name of Google Inc. nor the names of its contributors may be
//   used to endorse or promote products derived from this software without
//   specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
// LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
// POSSIBILITY OF SUCH DAMAGE.
// Retain Go sort.Slice's tie ordering for OpenAI model catalogs.

pub(super) fn sort<T, F: Fn(&T, &T) -> bool>(data: &mut [T], less: F) {
	let limit = usize::BITS - data.len().leading_zeros();
	pdqsort(data, 0, data.len(), limit, &less);
}
fn insertion<T, F: Fn(&T, &T) -> bool>(data: &mut [T], a: usize, b: usize, less: &F) {
	for i in a + 1..b {
		let mut j = i;
		while j > a && less(&data[j], &data[j - 1]) {
			data.swap(j, j - 1);
			j -= 1;
		}
	}
}
fn sift<T, F: Fn(&T, &T) -> bool>(
	data: &mut [T],
	mut root: usize,
	hi: usize,
	first: usize,
	less: &F,
) {
	loop {
		let mut child = 2 * root + 1;
		if child >= hi {
			break;
		}
		if child + 1 < hi && less(&data[first + child], &data[first + child + 1]) {
			child += 1;
		}
		if !less(&data[first + root], &data[first + child]) {
			return;
		}
		data.swap(first + root, first + child);
		root = child;
	}
}
fn heap<T, F: Fn(&T, &T) -> bool>(data: &mut [T], a: usize, b: usize, less: &F) {
	let hi = b - a;
	for i in (0..=(hi - 1) / 2).rev() {
		sift(data, i, hi, a, less);
	}
	for i in (0..hi).rev() {
		data.swap(a, a + i);
		sift(data, 0, i, a, less);
	}
}
fn pdqsort<T, F: Fn(&T, &T) -> bool>(
	data: &mut [T],
	mut a: usize,
	mut b: usize,
	mut limit: u32,
	less: &F,
) {
	let mut balanced = true;
	let mut partitioned = true;
	loop {
		let len = b - a;
		if len <= 12 {
			insertion(data, a, b, less);
			return;
		}
		if limit == 0 {
			heap(data, a, b, less);
			return;
		}
		if !balanced {
			break_patterns(data, a, b);
			limit -= 1;
		}
		let (mut pivot, mut hint) = choose_pivot(data, a, b, less);
		if hint == -1 {
			data[a..b].reverse();
			pivot = b - 1 - (pivot - a);
			hint = 1;
		}
		if balanced && partitioned && hint == 1 && partial_insertion(data, a, b, less) {
			return;
		}
		if a > 0 && !less(&data[a - 1], &data[pivot]) {
			a = partition_equal(data, a, b, pivot, less);
			continue;
		}
		let (mid, already) = partition(data, a, b, pivot, less);
		partitioned = already;
		let left = mid - a;
		let right = b - mid;
		let threshold = len / 8;
		if left < right {
			balanced = left >= threshold;
			pdqsort(data, a, mid, limit, less);
			a = mid + 1;
		} else {
			balanced = right >= threshold;
			pdqsort(data, mid + 1, b, limit, less);
			b = mid;
		}
	}
}
fn partition<T, F: Fn(&T, &T) -> bool>(
	data: &mut [T],
	a: usize,
	b: usize,
	pivot: usize,
	less: &F,
) -> (usize, bool) {
	data.swap(a, pivot);
	let mut i = a + 1;
	let mut j = b - 1;
	while i <= j && less(&data[i], &data[a]) {
		i += 1;
	}
	while i <= j && !less(&data[j], &data[a]) {
		j -= 1;
	}
	if i > j {
		data.swap(j, a);
		return (j, true);
	}
	data.swap(i, j);
	i += 1;
	j -= 1;
	loop {
		while i <= j && less(&data[i], &data[a]) {
			i += 1;
		}
		while i <= j && !less(&data[j], &data[a]) {
			j -= 1;
		}
		if i > j {
			break;
		}
		data.swap(i, j);
		i += 1;
		j -= 1;
	}
	data.swap(j, a);
	(j, false)
}
fn partition_equal<T, F: Fn(&T, &T) -> bool>(
	data: &mut [T],
	a: usize,
	b: usize,
	pivot: usize,
	less: &F,
) -> usize {
	data.swap(a, pivot);
	let mut i = a + 1;
	let mut j = b - 1;
	loop {
		while i <= j && !less(&data[a], &data[i]) {
			i += 1;
		}
		while i <= j && less(&data[a], &data[j]) {
			j -= 1;
		}
		if i > j {
			return i;
		}
		data.swap(i, j);
		i += 1;
		j -= 1;
	}
}
fn partial_insertion<T, F: Fn(&T, &T) -> bool>(
	data: &mut [T],
	a: usize,
	b: usize,
	less: &F,
) -> bool {
	let mut i = a + 1;
	for _ in 0..5 {
		while i < b && !less(&data[i], &data[i - 1]) {
			i += 1;
		}
		if i == b {
			return true;
		}
		if b - a < 50 {
			return false;
		}
		data.swap(i, i - 1);
		if i - a >= 2 {
			let mut j = i - 1;
			while j >= 1 && less(&data[j], &data[j - 1]) {
				data.swap(j, j - 1);
				j -= 1;
			}
		}
		if b - i >= 2 {
			for j in i + 1..b {
				if !less(&data[j], &data[j - 1]) {
					break;
				}
				data.swap(j, j - 1);
			}
		}
	}
	false
}
fn break_patterns<T>(data: &mut [T], a: usize, b: usize) {
	let len = b - a;
	if len >= 8 {
		let mut random = len as u64;
		let modulus = 1usize << (usize::BITS - len.leading_zeros());
		for index in a + (len / 4) * 2 - 1..=a + (len / 4) * 2 + 1 {
			random ^= random << 13;
			random ^= random >> 7;
			random ^= random << 17;
			let mut other = random as usize & (modulus - 1);
			if other >= len {
				other -= len;
			}
			data.swap(index, a + other);
		}
	}
}
fn choose_pivot<T, F: Fn(&T, &T) -> bool>(data: &[T], a: usize, b: usize, less: &F) -> (usize, i8) {
	let len = b - a;
	let mut swaps = 0;
	let mut i = a + len / 4;
	let mut j = a + len / 4 * 2;
	let mut k = a + len / 4 * 3;
	if len >= 8 {
		if len >= 50 {
			i = median(data, i - 1, i, i + 1, &mut swaps, less);
			j = median(data, j - 1, j, j + 1, &mut swaps, less);
			k = median(data, k - 1, k, k + 1, &mut swaps, less);
		}
		j = median(data, i, j, k, &mut swaps, less);
	}
	(
		j,
		if swaps == 0 {
			1
		} else if swaps == 12 {
			-1
		} else {
			0
		},
	)
}
fn order<T, F: Fn(&T, &T) -> bool>(
	data: &[T],
	a: usize,
	b: usize,
	swaps: &mut u8,
	less: &F,
) -> (usize, usize) {
	if less(&data[b], &data[a]) {
		*swaps += 1;
		(b, a)
	} else {
		(a, b)
	}
}
fn median<T, F: Fn(&T, &T) -> bool>(
	data: &[T],
	a: usize,
	b: usize,
	c: usize,
	swaps: &mut u8,
	less: &F,
) -> usize {
	let (a, b) = order(data, a, b, swaps, less);
	let (b, c) = order(data, b, c, swaps, less);
	let (_, b) = order(data, a, b, swaps, less);
	let _ = c;
	b
}

#[cfg(test)]
mod tests {
	#[test]
	fn sorts_many_duplicate_keys_without_losing_entries() {
		for count in [0, 1, 12, 13, 49, 50, 100, 1000] {
			let mut data: Vec<_> = (0..count).map(|index| (index * 73 % 19, index)).collect();
			super::sort(&mut data, |a, b| a.0 > b.0);
			assert!(data.windows(2).all(|pair| pair[0].0 >= pair[1].0));
			let mut ids: Vec<_> = data.iter().map(|item| item.1).collect();
			ids.sort_unstable();
			assert_eq!(ids, (0..count).collect::<Vec<_>>());
		}
	}
}
