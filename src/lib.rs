//! Levenshtein distance between two strings, counted in Unicode characters (scalar values).
//!
//! ```
//! use fast_levenshtein::levenshtein;
//!
//! assert_eq!(levenshtein("kitten", "sitting"), 3);
//! assert_eq!(levenshtein("Müller", "Mueller"), 2);
//! ```
//!
//! Same answers as `strsim::levenshtein`, computed with Myers' bit-parallel algorithm (in
//! Hyyrö's edit-distance formulation) instead of filling the table cell by cell:
//!
//! * A common prefix and suffix never change the distance, so they are stripped first.
//! * The shorter remainder is the "pattern". One `u64` holds 64 cells of a table column as
//!   +1 / -1 differences, so a text symbol costs a few word operations per 64 pattern symbols.
//! * For long patterns only a diagonal band of the table is computed (Ukkonen's cut-off), widened
//!   until the result is proven exact, so similar strings cost O(n · distance / 64).
//! * Worst case O(n · ⌈m / 64⌉) time, O(m) memory, no `unsafe`.

#![forbid(unsafe_code)]

#[cfg(test)]
#[allow(dead_code)]
#[path = "../examples/common/mod.rs"]
mod common;
#[cfg(test)]
mod tests;

/// Number of single-character insertions, deletions and substitutions needed to turn `a` into `b`.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b) = strip_common_affixes(a, b);
    if a.is_ascii() && b.is_ascii() {
        let (a, b) = (a.as_bytes(), b.as_bytes());
        let (pattern, text) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        match pattern.len() {
            0 => text.len(),
            1..=64 => ascii_single(pattern, text),
            _ => ascii_block(pattern, text),
        }
    } else {
        let (a_len, b_len) = (a.chars().count(), b.chars().count());
        let (pattern, m, text, n) = if a_len <= b_len { (a, a_len, b, b_len) } else { (b, b_len, a, a_len) };
        match m {
            0 => n,
            1..=64 => chars_single(pattern, m, text),
            _ => chars_block(pattern, m, text, n),
        }
    }
}

/// Drops the longest common prefix and suffix, cutting only on character boundaries.
///
/// Bytes are compared, then the cut is moved off any half-matched multi-byte character. Because
/// the bytes on the matched side are identical in both strings, a boundary in `a` is one in `b`.
fn strip_common_affixes<'a, 'b>(a: &'a str, b: &'b str) -> (&'a str, &'b str) {
    let mut prefix = common_prefix(a.as_bytes(), b.as_bytes());
    while !a.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let (a, b) = (&a[prefix..], &b[prefix..]);

    let mut suffix = common_suffix(a.as_bytes(), b.as_bytes());
    while !a.is_char_boundary(a.len() - suffix) {
        suffix -= 1;
    }
    (&a[..a.len() - suffix], &b[..b.len() - suffix])
}

fn common_prefix(x: &[u8], y: &[u8]) -> usize {
    let whole = x.chunks_exact(8).zip(y.chunks_exact(8)).take_while(|(p, q)| p == q).count() * 8;
    whole + x[whole..].iter().zip(&y[whole..]).take_while(|(p, q)| p == q).count()
}

fn common_suffix(x: &[u8], y: &[u8]) -> usize {
    let whole = x.rchunks_exact(8).zip(y.rchunks_exact(8)).take_while(|(p, q)| p == q).count() * 8;
    let (x, y) = (&x[..x.len() - whole], &y[..y.len() - whole]);
    whole + x.iter().rev().zip(y.iter().rev()).take_while(|(p, q)| p == q).count()
}

/// Advances one 64-cell word of the table by one text symbol.
///
/// `vp` / `vn` mark the cells that are one more / one less than the cell above them. `eq` marks
/// the pattern positions equal to the text symbol. `hp_in` / `hn_in` say whether the cell just
/// above this word grew / shrank by one from the previous column. Returns the same horizontal
/// differences for every cell of the word (bit 63 feeds the next word).
#[inline(always)]
fn advance(vp: &mut u64, vn: &mut u64, eq: u64, hp_in: u64, hn_in: u64) -> (u64, u64) {
    // Textbook form:  d0 = (((eq & vp) + vp) ^ vp) | eq | vn;  hp = vn | !(d0 | vp);  hn = d0 & vp.
    // `hp` and `hn` are rewritten below to read `sum` directly instead of `d0`, which shortens
    // the dependency chain from one column (and one word) to the next. The rewrite relies on
    // `vp & vn == 0` — a cell is never both one more and one less than the cell above.
    let eq = eq | hn_in;
    let sum = (eq & *vp).wrapping_add(*vp);
    let d0 = (sum ^ *vp) | eq | *vn;
    let hp = *vn | !(sum | *vp | eq);
    let hn = *vp & (eq | !sum);
    let hp_shifted = (hp << 1) | hp_in;
    let hn_shifted = (hn << 1) | hn_in;
    *vp = hn_shifted | !(d0 | hp_shifted);
    *vn = hp_shifted & d0;
    (hp, hn)
}

// ---------------------------------------------------------------------------------------------
// Pattern of 1..=64 symbols: the whole column fits in one word.
// ---------------------------------------------------------------------------------------------

/// `eq_masks` yields, for each text symbol, the bitmask of pattern positions holding that symbol.
#[inline(always)]
fn single_word(m: usize, eq_masks: impl Iterator<Item = u64>) -> usize {
    debug_assert!((1..=64).contains(&m));
    let top = 1u64 << (m - 1);
    let (mut vp, mut vn) = (!0u64, 0u64); // column 0 is 0, 1, 2, …: every cell one more than the one above
    let mut dist = m;
    for eq in eq_masks {
        // The top row is 0, 1, 2, … as well, so the cell above the word always grows by one.
        let (hp, hn) = advance(&mut vp, &mut vn, eq, 1, 0);
        dist += usize::from(hp & top != 0);
        dist -= usize::from(hn & top != 0);
    }
    dist
}

fn ascii_single(pattern: &[u8], text: &[u8]) -> usize {
    // Clearing the lookup table dominates on short words, so patterns up to 32 use a half-size one.
    if pattern.len() <= 32 {
        let mut masks = [0u32; 128];
        for (i, &c) in pattern.iter().enumerate() {
            masks[usize::from(c & 127)] |= 1 << i;
        }
        single_word(pattern.len(), text.iter().map(|&c| u64::from(masks[usize::from(c & 127)])))
    } else {
        let mut masks = [0u64; 128];
        for (i, &c) in pattern.iter().enumerate() {
            masks[usize::from(c & 127)] |= 1 << i;
        }
        single_word(pattern.len(), text.iter().map(|&c| masks[usize::from(c & 127)]))
    }
}

/// `m` must be the number of characters in `pattern` (1..=64).
fn chars_single(pattern: &str, m: usize, text: &str) -> usize {
    // Open-addressing tables with twice as many slots as there can be distinct pattern characters.
    if m <= 32 {
        let (mut keys, mut masks) = ([EMPTY; 64], [0u32; 64]);
        for (i, c) in pattern.chars().enumerate() {
            let slot = probe(&keys, c);
            keys[slot] = c as u32;
            masks[slot] |= 1 << i;
        }
        single_word(m, text.chars().map(|c| u64::from(masks[probe(&keys, c)])))
    } else {
        let (mut keys, mut masks) = ([EMPTY; 128], [0u64; 128]);
        for (i, c) in pattern.chars().enumerate() {
            let slot = probe(&keys, c);
            keys[slot] = c as u32;
            masks[slot] |= 1 << i;
        }
        single_word(m, text.chars().map(|c| masks[probe(&keys, c)]))
    }
}

/// Marks a free slot; `u32::MAX` is not a Unicode scalar value.
const EMPTY: u32 = u32::MAX;

/// Open-addressing lookup in a power-of-two table that is never full: returns the slot that
/// holds `c`, or the empty slot where it belongs.
#[inline]
fn probe(keys: &[u32], c: char) -> usize {
    debug_assert!(keys.len().is_power_of_two() && keys.len() >= 2);
    let key = c as u32;
    let mut slot = (key.wrapping_mul(0x9E37_79B9) >> (32 - keys.len().trailing_zeros())) as usize;
    while keys[slot] != key && keys[slot] != EMPTY {
        slot = (slot + 1) & (keys.len() - 1);
    }
    slot
}

// ---------------------------------------------------------------------------------------------
// Longer patterns: one word per 64 pattern symbols, with carries between neighbouring words.
// ---------------------------------------------------------------------------------------------

/// Where each symbol occurs in a multi-word pattern. Symbols are identified by a table slot
/// (the byte value for ASCII, a hash-table slot for other text).
trait MatchMasks {
    type Cursor;
    /// Called before each pass over the text.
    fn rewind(&mut self);
    /// Starts reading the masks of `slot` at `first_word`. Within one pass `first_word` never decreases.
    fn seek(&mut self, slot: usize, first_word: usize) -> Self::Cursor;
    /// Pattern positions inside `word` that hold the symbol. Words must be asked for in ascending order.
    fn eq(&self, cursor: &mut Self::Cursor, word: usize) -> u64;
}

/// One row of masks per distinct symbol: the fast layout, used whenever it is small enough.
struct Dense {
    table: Vec<u64>,
    /// Slot → offset of its row. Row 0 is all zeros and serves every symbol absent from the pattern.
    rows: Vec<usize>,
}

impl Dense {
    /// `None` if the table would need more than `max_entries` words.
    fn new(pattern_slots: impl Iterator<Item = usize> + Clone, slot_count: usize, words: usize, max_entries: usize) -> Option<Self> {
        let mut rows = vec![0usize; slot_count];
        let mut distinct = 0usize;
        for slot in pattern_slots.clone() {
            if rows[slot] == 0 {
                distinct += 1;
                rows[slot] = distinct.checked_mul(words)?;
            }
        }
        let entries = (distinct + 1).checked_mul(words).filter(|&entries| entries <= max_entries)?;
        let mut table = vec![0u64; entries];
        for (i, slot) in pattern_slots.enumerate() {
            table[rows[slot] + i / 64] |= 1 << (i % 64);
        }
        Some(Dense { table, rows })
    }
}

impl MatchMasks for Dense {
    type Cursor = usize;
    fn rewind(&mut self) {}
    #[inline(always)]
    fn seek(&mut self, slot: usize, _first_word: usize) -> usize {
        self.rows[slot]
    }
    #[inline(always)]
    fn eq(&self, row: &mut usize, word: usize) -> u64 {
        self.table[*row + word]
    }
}

/// The pattern positions of one symbol inside one 64-symbol word.
struct Run {
    word: usize,
    mask: u64,
    next: usize,
}

/// Per symbol, a chain of runs in ascending word order: O(m) memory however many distinct
/// symbols the pattern has. Slower than `Dense`, so only used when that would be too large.
struct Sparse {
    /// Run 0 is a sentinel that never matches a word and links to itself; it ends every chain
    /// and stands for symbols absent from the pattern.
    runs: Vec<Run>,
    first_runs: Vec<usize>,
    /// Slot → its first run that is not above the band (advanced by `seek`, reset by `rewind`).
    heads: Vec<usize>,
}

impl Sparse {
    fn new(pattern_slots: impl Iterator<Item = usize>, slot_count: usize) -> Self {
        let mut first_runs = vec![0usize; slot_count];
        let mut tails = vec![0usize; slot_count];
        let mut runs = vec![Run { word: usize::MAX, mask: 0, next: 0 }];
        for (i, slot) in pattern_slots.enumerate() {
            let (word, bit) = (i / 64, 1u64 << (i % 64));
            let tail = tails[slot];
            if runs[tail].word == word {
                runs[tail].mask |= bit;
            } else {
                let new = runs.len();
                runs.push(Run { word, mask: bit, next: 0 });
                if tail == 0 {
                    first_runs[slot] = new;
                } else {
                    runs[tail].next = new;
                }
                tails[slot] = new;
            }
        }
        Sparse { runs, heads: first_runs.clone(), first_runs }
    }
}

impl MatchMasks for Sparse {
    type Cursor = usize;
    fn rewind(&mut self) {
        self.heads.copy_from_slice(&self.first_runs);
    }
    #[inline(always)]
    fn seek(&mut self, slot: usize, first_word: usize) -> usize {
        // Runs above the band are skipped for good: each is passed at most once per pass.
        let mut run = self.heads[slot];
        while self.runs[run].word < first_word {
            run = self.runs[run].next;
        }
        self.heads[slot] = run;
        run
    }
    #[inline(always)]
    fn eq(&self, cursor: &mut usize, word: usize) -> u64 {
        let run = &self.runs[*cursor];
        let hit = run.word == word;
        *cursor = if hit { run.next } else { *cursor };
        if hit { run.mask } else { 0 }
    }
}

/// The first band allows this many edits beyond the unavoidable length difference.
const FIRST_BAND_EXTRA: usize = 32;

/// A dense table may take this many words, or 4 per pattern symbol if that is more (which
/// always covers ASCII and any pattern with up to 255 distinct characters).
const DENSE_ENTRIES: usize = 1 << 18;

/// Distance between a pattern of `m >= 1` symbols and a text of `n` symbols, both given as
/// table slots below `slot_count`.
fn block_distance(
    m: usize,
    n: usize,
    pattern_slots: impl Iterator<Item = usize> + Clone,
    slot_count: usize,
    text_slots: impl Iterator<Item = usize> + Clone,
) -> usize {
    let limit = DENSE_ENTRIES.max(m.saturating_mul(4));
    match Dense::new(pattern_slots.clone(), slot_count, m.div_ceil(64), limit) {
        Some(mut masks) => block_search(m, n, &mut masks, text_slots),
        None => block_search(m, n, &mut Sparse::new(pattern_slots, slot_count), text_slots),
    }
}

fn block_search<M: MatchMasks>(m: usize, n: usize, masks: &mut M, text_slots: impl Iterator<Item = usize> + Clone) -> usize {
    let words = m.div_ceil(64);
    if n >= m {
        // Try a narrow band first and widen it until the answer is proven. A band for limit `k`
        // spans about k + 1 diagonals; stop once that is no longer well below the whole column.
        let mut k = (n - m).saturating_add(FIRST_BAND_EXTRA);
        while (k.saturating_add(1) / 64 + 2).saturating_mul(3) <= words {
            match block_banded(m, n, k, masks, text_slots.clone()) {
                Ok(dist) if dist <= k => return dist,
                // An upper bound above the limit: the true distance lies in (k, bound].
                Ok(bound) => k = bound.min(k.saturating_mul(2)),
                // Jump towards the extrapolated distance, but at most 8-fold: a bad start (say, a
                // different heading) must not write off texts that are similar further on.
                Err(estimate) => {
                    let target = estimate.saturating_add(estimate / 4);
                    k = target.clamp(k.saturating_mul(2), k.saturating_mul(8));
                }
            }
        }
    }
    block_full(m, masks, text_slots)
}

/// Every word of every column.
fn block_full<M: MatchMasks>(m: usize, masks: &mut M, text_slots: impl Iterator<Item = usize>) -> usize {
    let top = 1u64 << ((m - 1) % 64);
    let mut columns = vec![(!0u64, 0u64); m.div_ceil(64)]; // (vp, vn) per word
    let mut dist = m;
    masks.rewind();
    for slot in text_slots {
        let mut cursor = masks.seek(slot, 0);
        let (mut hp_in, mut hn_in) = (1u64, 0u64);
        let (mut hp_top, mut hn_top) = (0u64, 0u64);
        for (word, (vp, vn)) in columns.iter_mut().enumerate() {
            let eq = masks.eq(&mut cursor, word);
            (hp_top, hn_top) = advance(vp, vn, eq, hp_in, hn_in);
            (hp_in, hn_in) = (hp_top >> 63, hn_top >> 63);
        }
        dist += usize::from(hp_top & top != 0);
        dist -= usize::from(hn_top & top != 0);
    }
    dist
}

/// Computes only the words that can lie on an alignment costing at most `k`.
///
/// Requires `m <= n` and `k >= n - m`. After `c` text symbols such an alignment has consumed
/// between `c - (n - m) - slack` and `c + slack` pattern symbols, where `slack = (k - (n - m)) / 2`.
/// Cells outside that band are never needed; wherever the computation touches them it assumes
/// "one more than the neighbour", which can only overestimate. Therefore:
///
/// * `Ok(d)` — `d` is never below the true distance, and is exactly it whenever `d <= k`;
/// * `Err(estimate)` — the true distance is certainly above `k`; `estimate` extrapolates it.
fn block_banded<M: MatchMasks>(
    m: usize,
    n: usize,
    k: usize,
    masks: &mut M,
    text_slots: impl Iterator<Item = usize>,
) -> Result<usize, usize> {
    debug_assert!(1 <= m && m <= n && k >= n - m);
    let words = m.div_ceil(64);
    let rows_in = |word: usize| if word + 1 == words { m - 64 * (words - 1) } else { 64 };
    let delta = n - m;
    let slack = (k - delta) / 2;

    let mut columns = vec![(!0u64, 0u64); words];
    let mut last = 0; // lowest word computed so far
    let mut score = rows_in(0); // table value in the bottom row of word `last`, current column
    masks.rewind();

    for (column, slot) in (1usize..).zip(text_slots) {
        let first = (column.saturating_sub(delta.saturating_add(slack)).max(1) - 1) / 64;
        let lowest_needed = (column.saturating_add(slack).min(m) - 1) / 64;
        while last < lowest_needed {
            // An untouched word still says "each cell one more than the one above" — a valid overestimate.
            last += 1;
            score += rows_in(last);
        }

        // Above the band, assume the neighbouring cell grew by one (overestimate; exact for row 0).
        let mut cursor = masks.seek(slot, first);
        let (mut hp_in, mut hn_in) = (1u64, 0u64);
        let (mut hp_top, mut hn_top) = (0u64, 0u64);
        for (word, (vp, vn)) in (first..).zip(&mut columns[first..=last]) {
            let eq = masks.eq(&mut cursor, word);
            (hp_top, hn_top) = advance(vp, vn, eq, hp_in, hn_in);
            (hp_in, hn_in) = (hp_top >> 63, hn_top >> 63);
        }
        let bottom = 1u64 << (rows_in(last) - 1);
        score += usize::from(hp_top & bottom != 0);
        score -= usize::from(hn_top & bottom != 0);

        // Values never decrease along a diagonal, so the cell on the diagonal that ends in the
        // final cell is a lower bound for the answer. Once it passes `k`, this band is hopeless.
        if column % 64 == 0 && column > delta {
            let row = column - delta;
            // Walk up from the bottom row of `last` to `row`, undoing the vertical differences.
            let (mut plus, mut minus) = (0usize, 0usize);
            for (word, &(vp, vn)) in columns.iter().enumerate().take(last + 1).skip(row / 64) {
                let mut rows = !0u64;
                if word == row / 64 {
                    rows <<= row % 64;
                }
                if word + 1 == words && !m.is_multiple_of(64) {
                    rows &= (1 << (m % 64)) - 1;
                }
                plus += (vp & rows).count_ones() as usize;
                minus += (vn & rows).count_ones() as usize;
            }
            let on_diagonal = score + minus - plus;
            if on_diagonal > k {
                let growth = (on_diagonal - delta) as u128 * n as u128 / column as u128;
                return Err(delta.saturating_add(usize::try_from(growth).unwrap_or(usize::MAX)));
            }
        }
    }
    Ok(score)
}

fn ascii_block(pattern: &[u8], text: &[u8]) -> usize {
    block_distance(pattern.len(), text.len(), ascii_slots(pattern), 128, ascii_slots(text))
}

/// `m` and `n` must be the number of characters in `pattern` (at least 1) and in `text`.
fn chars_block(pattern: &str, m: usize, text: &str, n: usize) -> usize {
    let keys = char_table(pattern, m);
    block_distance(m, n, char_slots(&keys, pattern), keys.len(), char_slots(&keys, text))
}

fn ascii_slots(s: &[u8]) -> impl Iterator<Item = usize> + Clone + '_ {
    s.iter().map(|&c| usize::from(c & 127))
}

fn char_slots<'a>(keys: &'a [u32], s: &'a str) -> impl Iterator<Item = usize> + Clone + 'a {
    s.chars().map(move |c| probe(keys, c))
}

/// Hash table holding the distinct characters of a pattern of `m` characters.
fn char_table(pattern: &str, m: usize) -> Vec<u32> {
    // At most min(m, 0x11_0000) distinct scalar values: the table stays at most half full.
    let mut keys = vec![EMPTY; (2 * m.clamp(1, 0x11_0000)).next_power_of_two()];
    for c in pattern.chars() {
        let slot = probe(&keys, c);
        keys[slot] = c as u32;
    }
    keys
}

/// Test hooks: the full-table and single-band routines on arbitrary strings, with either mask layout.
#[cfg(test)]
fn full_block(pattern: &str, text: &str, dense: bool) -> usize {
    let m = pattern.chars().count();
    let keys = char_table(pattern, m);
    if dense {
        let mut masks = Dense::new(char_slots(&keys, pattern), keys.len(), m.div_ceil(64), usize::MAX).unwrap();
        block_full(m, &mut masks, char_slots(&keys, text))
    } else {
        block_full(m, &mut Sparse::new(char_slots(&keys, pattern), keys.len()), char_slots(&keys, text))
    }
}

#[cfg(test)]
fn banded_attempt(pattern: &str, text: &str, k: usize, dense: bool) -> Result<usize, usize> {
    let (m, n) = (pattern.chars().count(), text.chars().count());
    let keys = char_table(pattern, m);
    if dense {
        let mut masks = Dense::new(char_slots(&keys, pattern), keys.len(), m.div_ceil(64), usize::MAX).unwrap();
        block_banded(m, n, k, &mut masks, char_slots(&keys, text))
    } else {
        block_banded(m, n, k, &mut Sparse::new(char_slots(&keys, pattern), keys.len()), char_slots(&keys, text))
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn dense_table_respects_its_size_limit() {
        // 300 distinct symbols over 1000 positions: 16 words per row, plus the all-zero row.
        let slots = || (0..1000usize).map(|i| i % 300);
        let words = 1000usize.div_ceil(64);
        let needed = 301 * words;
        assert!(Dense::new(slots(), 300, words, needed).is_some());
        assert!(Dense::new(slots(), 300, words, needed - 1).is_none());
        assert!(Dense::new(slots(), 300, usize::MAX / 2, usize::MAX).is_none(), "size overflow must not wrap");
    }

    #[test]
    fn dense_and_sparse_hold_the_same_masks() {
        let pattern: Vec<usize> = (0..777usize).map(|i| (i * i + i / 7) % 40).collect();
        let words = pattern.len().div_ceil(64);
        let mut dense = Dense::new(pattern.iter().copied(), 64, words, usize::MAX).unwrap();
        let mut sparse = Sparse::new(pattern.iter().copied(), 64);
        for slot in 0..64 {
            let (mut d, mut s) = (dense.seek(slot, 0), sparse.seek(slot, 0));
            for word in 0..words {
                let expected = (0..64).filter(|bit| pattern.get(word * 64 + bit) == Some(&slot)).fold(0u64, |m, bit| m | 1 << bit);
                assert_eq!(dense.eq(&mut d, word), expected, "dense slot {slot} word {word}");
                assert_eq!(sparse.eq(&mut s, word), expected, "sparse slot {slot} word {word}");
            }
        }
    }
}
