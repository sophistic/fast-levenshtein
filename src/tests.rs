//! Correctness tests.
//!
//! Three independent references: `strsim` (the implementation this one replaces), a textbook full-matrix
//! implementation written here, and `rapidfuzz` (dev-dependency). Every internal code path
//! (ASCII / Unicode × one word / many words) is also driven directly, not only via the dispatcher.

use super::{
    FIRST_BAND_EXTRA, ascii_block, ascii_single, banded_attempt, chars_block, chars_single, full_block,
    levenshtein, strip_common_affixes,
};

fn naive(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i][j] = if i == 0 {
                j
            } else if j == 0 {
                i
            } else {
                let substitute = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                substitute.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1)
            };
        }
    }
    d[a.len()][b.len()]
}

fn rapid(a: &str, b: &str) -> usize {
    rapidfuzz::distance::levenshtein::distance(a.chars(), b.chars())
}

/// Checks the public function and every internal path that is valid for this input.
fn check_against(a: &str, b: &str, want: usize) {
    let ctx = || format!("a={a:?} b={b:?}");
    assert_eq!(levenshtein(a, b), want, "{}", ctx());
    assert_eq!(levenshtein(b, a), want, "swapped {}", ctx());
    for (pattern, text) in [(a, b), (b, a)] {
        let m = pattern.chars().count();
        if m == 0 {
            continue;
        }
        let n = text.chars().count();
        assert_eq!(chars_block(pattern, m, text, n), want, "chars_block {}", ctx());
        assert_eq!(full_block(pattern, text, true), want, "full_block dense {}", ctx());
        assert_eq!(full_block(pattern, text, false), want, "full_block sparse {}", ctx());
        if m <= 64 {
            assert_eq!(chars_single(pattern, m, text), want, "chars_single {}", ctx());
        }
        if pattern.is_ascii() && text.is_ascii() {
            assert_eq!(ascii_block(pattern.as_bytes(), text.as_bytes()), want, "ascii_block {}", ctx());
            if m <= 64 {
                assert_eq!(ascii_single(pattern.as_bytes(), text.as_bytes()), want, "ascii_single {}", ctx());
            }
        }
    }
}

/// Full check: all three references must agree with each other and with the rewrite.
fn check(a: &str, b: &str) -> usize {
    let want = naive(a, b);
    assert_eq!(strsim::levenshtein(a, b), want, "strsim disagrees with naive: a={a:?} b={b:?}");
    assert_eq!(rapid(a, b), want, "rapidfuzz disagrees with naive: a={a:?} b={b:?}");
    check_against(a, b, want);
    want
}

// --- deterministic input generation -----------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn char_in(&mut self, lo: u32, count: usize) -> char {
        char::from_u32(lo + self.below(count) as u32).unwrap()
    }
}

type Alphabet = fn(&mut Rng) -> char;

const ALPHABETS: &[(&str, Alphabet)] = &[
    ("binary", |r| ['a', 'b'][r.below(2)]),
    ("dna", |r| ['A', 'C', 'G', 'T'][r.below(4)]),
    ("ascii", |r| r.char_in(0x20, 95)),
    // 1-, 2-, 3- and 4-byte characters, several sharing leading or trailing UTF-8 bytes.
    ("tiny-unicode", |r| ['a', 'é', 'è', 'ĩ', '香', '馚', '覙', '😀', '😁', '🙀'][r.below(10)]),
    ("mostly-ascii", |r| if r.below(10) == 0 { r.char_in(0xC0, 64) } else { r.char_in(0x61, 26) }),
    ("mixed", |r| match r.below(6) {
        0 => r.char_in(0x61, 26),
        1 => r.char_in(0xC0, 64),
        2 => r.char_in(0x410, 64),
        3 => r.char_in(0x300, 112), // combining marks
        4 => r.char_in(0x4E00, 3000),
        _ => r.char_in(0x1F600, 80),
    }),
    ("wide-cjk", |r| r.char_in(0x4E00, 20_000)),
];

fn random_string(rng: &mut Rng, alphabet: Alphabet, len: usize) -> String {
    (0..len).map(|_| alphabet(rng)).collect()
}

/// Applies `edits` random insertions, deletions, substitutions, swaps or chunk removals.
fn mutate(rng: &mut Rng, alphabet: Alphabet, s: &str, edits: usize) -> String {
    let mut chars: Vec<char> = s.chars().collect();
    for _ in 0..edits {
        let at = rng.below(chars.len() + 1);
        match rng.below(5) {
            0 => chars.insert(at, alphabet(rng)),
            1 if at < chars.len() => {
                chars.remove(at);
            }
            2 if at < chars.len() => chars[at] = alphabet(rng),
            3 if at + 1 < chars.len() => chars.swap(at, at + 1),
            4 if at < chars.len() => {
                let end = (at + rng.below(40)).min(chars.len());
                chars.drain(at..end);
            }
            _ => {}
        }
    }
    chars.into_iter().collect()
}

// --- tests --------------------------------------------------------------------------------------

#[test]
fn strsim_upstream_cases() {
    let long_a = "The quick brown fox jumped over the angry dog.";
    let long_b = "Lorem ipsum dolor sit amet, dicta latine an eam.";
    let cases = [
        ("", "", 0),
        ("levenshtein", "levenshtein", 0),
        ("kitten", "sitting", 3),
        ("hello, world", "bye, world", 5),
        ("öঙ香", "abc", 3),
        ("abc", "öঙ香", 3),
        (long_a, long_b, 37),
        ("", "sitting", 7),
        ("kitten", "", 6),
    ];
    for (a, b, want) in cases {
        assert_eq!(check(a, b), want, "a={a:?} b={b:?}");
    }
}

#[test]
fn exhaustive_small_strings() {
    fn all_strings(alphabet: &[char], max_len: usize) -> Vec<String> {
        let mut out = vec![String::new()];
        let mut start = 0;
        for _ in 0..max_len {
            let end = out.len();
            for i in start..end {
                for &c in alphabet {
                    let mut s = out[i].clone();
                    s.push(c);
                    out.push(s);
                }
            }
            start = end;
        }
        out
    }
    for (alphabet, max_len) in [(&['a', 'b'][..], 6), (&['a', 'b', 'c'], 4), (&['a', 'é', '香', '😀'], 3)] {
        let strings = all_strings(alphabet, max_len);
        for a in &strings {
            for b in &strings {
                check(a, b);
            }
        }
    }
}

/// Every length combination around the 64-symbol word boundaries, for every alphabet.
#[test]
fn lengths_across_word_boundaries() {
    let lengths = [0, 1, 2, 5, 31, 32, 33, 63, 64, 65, 66, 100, 127, 128, 129, 130, 191, 192, 193, 256, 257];
    let mut rng = Rng(0x5EED_0001);
    for &(_, alphabet) in ALPHABETS {
        for &la in &lengths {
            for &lb in &lengths {
                let a = random_string(&mut rng, alphabet, la);
                let b = random_string(&mut rng, alphabet, lb);
                check(&a, &b);
            }
        }
    }
}

/// Related strings (a few edits apart): exercises affix stripping and small distances.
#[test]
fn mutated_copies() {
    let mut rng = Rng(0x5EED_0002);
    for round in 0..4_000 {
        let alphabet = ALPHABETS[round % ALPHABETS.len()].1;
        let len = rng.below(if round % 10 == 0 { 400 } else { 90 });
        let a = random_string(&mut rng, alphabet, len);
        let edits = rng.below(6);
        let b = mutate(&mut rng, alphabet, &a, edits);
        let d = check(&a, &b);
        assert!(d <= edits * 40, "distance {d} exceeds what {edits} edits can cause");
    }
}

/// One string ASCII and the other not, plus alphabets mixed inside one pair.
#[test]
fn mixed_alphabet_pairs() {
    let mut rng = Rng(0x5EED_0003);
    for _ in 0..1_500 {
        let (x, y) = (ALPHABETS[rng.below(ALPHABETS.len())].1, ALPHABETS[rng.below(ALPHABETS.len())].1);
        let (la, lb) = (rng.below(150), rng.below(150));
        let a = random_string(&mut rng, x, la);
        let tail = random_string(&mut rng, y, lb);
        // Half the time splice the two together so both alphabets occur in both strings.
        let b = if rng.below(2) == 0 { tail } else { mutate(&mut rng, y, &format!("{a}{tail}"), 3) };
        check(&a, &b);
    }
}

/// Characters that share leading or trailing UTF-8 bytes must not be half-stripped.
#[test]
fn utf8_boundaries_in_common_affixes() {
    // é=C3A9 è=C3A8 ĩ=C4A9 ©=C2A9 | 香=E9A699 馚=E9A69A 覙=E8A699 | 😀=F09F9880 😁=F09F9881 🙀=F09F9980
    let tricky = ['a', '\u{7f}', '\u{80}', 'é', 'è', 'ĩ', '©', '香', '馚', '覙', '😀', '😁', '🙀', '\u{10FFFF}'];
    let frames = [("", ""), ("x", ""), ("", "y"), ("é", "香"), ("😀x", "é😁"), ("abcdefgh", "ijklmnopq")];
    for &c1 in &tricky {
        for &c2 in &tricky {
            for (pre, post) in frames {
                let (a, b) = (format!("{pre}{c1}{post}"), format!("{pre}{c2}{post}"));
                assert_eq!(check(&a, &b), usize::from(c1 != c2), "a={a:?} b={b:?}");
                // One side missing the character entirely, and doubled.
                assert_eq!(check(&a, &format!("{pre}{post}")), 1);
                assert_eq!(check(&a, &format!("{pre}{c1}{c2}{post}")), 1);
            }
        }
    }
}

#[test]
fn strip_common_affixes_is_sound_and_maximal() {
    let mut rng = Rng(0x5EED_0004);
    for round in 0..6_000 {
        let alphabet = ALPHABETS[round % ALPHABETS.len()].1;
        let len = rng.below(60);
        let a = random_string(&mut rng, alphabet, len);
        let b = if round % 3 == 0 {
            let len = rng.below(60);
            random_string(&mut rng, alphabet, len)
        } else {
            mutate(&mut rng, alphabet, &a, 2)
        };
        let (x, y) = strip_common_affixes(&a, &b);
        assert_eq!(a.len() - x.len(), b.len() - y.len(), "stripped different amounts: {a:?} {b:?}");
        assert_eq!(naive(x, y), naive(&a, &b), "stripping changed the distance: {a:?} {b:?}");
        if !x.is_empty() && !y.is_empty() {
            assert_ne!(x.chars().next(), y.chars().next(), "common prefix left: {a:?} {b:?}");
            assert_ne!(x.chars().last(), y.chars().last(), "common suffix left: {a:?} {b:?}");
        }
    }
}

/// Identity, symmetry, length bounds and the triangle inequality.
#[test]
fn metric_properties() {
    let mut rng = Rng(0x5EED_0005);
    for round in 0..3_000 {
        let alphabet = ALPHABETS[round % ALPHABETS.len()].1;
        let lens = [rng.below(120), rng.below(120), rng.below(120)];
        let a = random_string(&mut rng, alphabet, lens[0]);
        let b = if round % 2 == 0 { random_string(&mut rng, alphabet, lens[1]) } else { mutate(&mut rng, alphabet, &a, 4) };
        let c = if round % 4 < 2 { random_string(&mut rng, alphabet, lens[2]) } else { mutate(&mut rng, alphabet, &b, 4) };
        let (ab, bc, ac) = (levenshtein(&a, &b), levenshtein(&b, &c), levenshtein(&a, &c));

        assert_eq!(levenshtein(&a, &a), 0);
        assert_eq!(ab == 0, a == b);
        assert_eq!(ab, levenshtein(&b, &a));
        let (la, lb) = (a.chars().count(), b.chars().count());
        assert!(ab >= la.abs_diff(lb) && ab <= la.max(lb), "bounds: {a:?} {b:?} -> {ab}");
        assert!(ac <= ab + bc, "triangle: {a:?} {b:?} {c:?}");
    }
}

/// Thousands of distinct characters: stresses the hash tables and the sparse match-mask chains.
#[test]
fn many_distinct_characters() {
    let distinct = |lo: u32, n: usize| -> String { (0..n as u32).filter_map(|i| char::from_u32(lo + i)).collect() };

    // Exactly 64 and 65 distinct non-ASCII characters: fills the one-word table, then spills over.
    for n in [63, 64, 65, 128, 129] {
        let a = distinct(0x4E00, n);
        let reversed: String = a.chars().rev().collect();
        check(&a, &reversed);
        check(&a, &distinct(0x4E00 + n as u32 / 2, n));
        check(&a, &distinct(0x3041, n)); // nothing in common
    }

    // 30 000 distinct characters on both sides: far beyond any dense table.
    let a = distinct(0x4E00, 30_000);
    let mut rng = Rng(0x5EED_0006);
    let b = mutate(&mut rng, |r| r.char_in(0x1F600, 80), &a, 400);
    let (a, b) = (format!("ж{a}"), format!("я{b}щ")); // keep the affixes from being stripped away
    let want = rapid(&a, &b);
    assert!(want > 100);
    check_against(&a, &b, want);

    // All-distinct against its own rotation: every character matches, just 7 000 places away.
    let a = distinct(0x4E00, 20_000);
    let rotated: String = a.chars().skip(7_000).chain(a.chars().take(7_000)).collect();
    let want = rapid(&a, &rotated);
    assert_eq!(want, 14_000);
    check_against(&a, &rotated, want);
}

/// Long inputs, checked against both library references (the naive matrix would be too slow).
#[test]
fn long_strings() {
    let mut rng = Rng(0x5EED_0007);
    for &(name, alphabet) in ALPHABETS {
        for (la, lb) in [(3_000, 3_300), (4_097, 4_096), (70, 5_000), (5_000, 1)] {
            let a = random_string(&mut rng, alphabet, la);
            let b = if la == 3_000 { mutate(&mut rng, alphabet, &a, 60) } else { random_string(&mut rng, alphabet, lb) };
            let want = strsim::levenshtein(&a, &b);
            assert_eq!(rapid(&a, &b), want, "references disagree on {name} {la}x{lb}");
            check_against(&a, &b, want);
        }
    }
}

/// The contract of one banded attempt, for every limit `k` from the smallest legal one upwards:
/// never below the truth, exact whenever the truth fits the limit, and it only gives up when the
/// truth really is above the limit.
#[test]
fn banded_attempt_contract() {
    let mut rng = Rng(0x5EED_0008);
    let mut exact = 0;
    let mut gave_up = 0;
    for round in 0..2_500 {
        let alphabet = ALPHABETS[round % ALPHABETS.len()].1;
        let m = 1 + rng.below(if round % 5 == 0 { 700 } else { 200 });
        let pattern = random_string(&mut rng, alphabet, m);
        let mut text = match round % 4 {
            0 => {
                let len = m + rng.below(100);
                random_string(&mut rng, alphabet, len)
            }
            _ => {
                let edits = rng.below(12);
                mutate(&mut rng, alphabet, &pattern, edits)
            }
        };
        // The band needs the text to be at least as long as the pattern.
        while text.chars().count() < m {
            let at = rng.below(text.chars().count() + 1);
            let byte_at = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
            text.insert(byte_at, alphabet(&mut rng));
        }
        let n = text.chars().count();
        let truth = strsim::levenshtein(&pattern, &text);
        let smallest = n - m;
        for k in [smallest, smallest + 1, smallest + 2, smallest + rng.below(40), truth.max(smallest), truth + 1, truth + rng.below(200), 3 * n] {
            let k = k.max(smallest);
            let outcome = banded_attempt(&pattern, &text, k, true);
            assert_eq!(banded_attempt(&pattern, &text, k, false), outcome, "layouts disagree: k={k} p={pattern:?} t={text:?}");
            match outcome {
                Ok(d) => {
                    assert!(d >= truth, "below the truth: {d} < {truth}, k={k} p={pattern:?} t={text:?}");
                    if truth <= k {
                        assert_eq!(d, truth, "not exact within the limit: k={k} p={pattern:?} t={text:?}");
                        exact += 1;
                    }
                }
                Err(estimate) => {
                    assert!(truth > k, "gave up although {truth} <= {k}: p={pattern:?} t={text:?}");
                    assert!(estimate > k);
                    gave_up += 1;
                }
            }
        }
    }
    // Make sure both outcomes were actually exercised.
    assert!(exact > 5_000 && gave_up > 200, "exact={exact} gave_up={gave_up}");
}

/// Long related strings: the dispatcher takes the banded route, possibly over several widenings.
#[test]
fn long_similar_strings_take_the_band() {
    let mut rng = Rng(0x5EED_0009);
    let sizes: &[usize] = if cfg!(debug_assertions) { &[385, 700, 1_500] } else { &[385, 700, 1_500, 4_000, 9_000] };
    for round in 0..(sizes.len() * ALPHABETS.len() * 6) {
        let alphabet = ALPHABETS[round % ALPHABETS.len()].1;
        let extra = rng.below(64);
        let len = sizes[round / ALPHABETS.len() % sizes.len()] + extra;
        let a = random_string(&mut rng, alphabet, len);
        // From identical-but-for-one-edit up to heavily edited (forcing a fall back to the full table).
        let edits = [1, 3, 10, 40, 150, 600][round % 6];
        let mut b = mutate(&mut rng, alphabet, &a, edits);
        if round % 7 == 0 {
            // Edits only near the end: the first, narrow band survives longest here.
            let keep: String = a.chars().take(len * 9 / 10).collect();
            let tail = random_string(&mut rng, alphabet, len / 10);
            b = format!("{keep}{tail}");
        }
        // Stop the affix stripping from hiding the middle.
        let (a, b) = (format!("<{a}>"), format!("[{b}]"));
        let want = strsim::levenshtein(&a, &b);
        assert_eq!(rapid(&a, &b), want, "references disagree, round {round}");
        assert_eq!(levenshtein(&a, &b), want, "round {round} len {len} edits {edits}");
        assert_eq!(levenshtein(&b, &a), want, "round {round} swapped");
        assert_eq!(full_block(&a, &b, round % 2 == 0), want, "round {round} full block");
    }
}

/// A chunk moved to the end forces the best alignment far off the diagonal, so the first, narrow
/// band returns an overestimate above its limit. The dispatcher must widen the band, not return it.
#[test]
fn band_overestimates_are_never_returned() {
    let mut rng = Rng(0x5EED_000A);
    let mut overestimated = 0;
    for round in 0..3_000 {
        let alphabet = ALPHABETS[round % 3].1; // binary, dna, ascii: many competing alignments
        let len = 385 + rng.below(700);
        let chars: Vec<char> = random_string(&mut rng, alphabet, len).chars().collect();
        let shift = 10 + rng.below(30);
        let cut = rng.below(len - shift);
        let moved: String = chars[..cut].iter().chain(&chars[cut + shift..]).chain(&chars[cut..cut + shift]).collect();
        let edits = rng.below(4);
        let b = mutate(&mut rng, alphabet, &moved, edits);
        let (a, b) = (format!("<{}>", chars.iter().collect::<String>()), format!("[{b}]"));

        let truth = strsim::levenshtein(&a, &b);
        assert_eq!(levenshtein(&a, &b), truth, "round {round}: len {len} shift {shift} cut {cut}");
        assert_eq!(levenshtein(&b, &a), truth, "round {round} swapped");

        let (pattern, text) = if a.chars().count() <= b.chars().count() { (&a, &b) } else { (&b, &a) };
        let first_limit = text.chars().count() - pattern.chars().count() + FIRST_BAND_EXTRA;
        overestimated += usize::from(banded_attempt(pattern, text, first_limit, true).is_ok_and(|d| d > truth));
    }
    assert!(overestimated >= 10, "inputs no longer provoke overestimates ({overestimated}); the test lost its teeth");
}

/// The benchmark inputs themselves.
#[test]
fn benchmark_cases_agree_with_all_references() {
    for (label, a, b) in crate::common::inputs() {
        let want = strsim::levenshtein(&a, &b);
        assert_eq!(rapid(&a, &b), want, "references disagree on {label}");
        check_against(&a, &b, want);
    }
}

/// Not a correctness test: what widening the band costs on inputs chosen to defeat it, compared
/// with computing the full table straight away.
/// `cargo test --release band_worst_cases -- --ignored --nocapture`
#[test]
#[ignore]
fn band_worst_cases() {
    use crate::common::{fmt_ns, measure};
    use std::hint::black_box;
    use std::time::Duration;

    let mut rng = Rng(0x5EED_000B);
    let ascii = ALPHABETS[2].1;
    let n = 20_000;
    let base = random_string(&mut rng, ascii, n);
    let other = random_string(&mut rng, ascii, n);
    let head = |s: &str, chars: usize| -> String { s.chars().take(chars).collect() };
    let tail = |s: &str, chars: usize| -> String { s.chars().skip(chars).collect() };
    let cases = [
        ("unrelated", other.clone()),
        ("0.2% typos", mutate(&mut rng, ascii, &base, 40)),
        ("3% typos", mutate(&mut rng, ascii, &base, 600)),
        ("10% typos", mutate(&mut rng, ascii, &base, 2_000)),
        ("similar 95%, then unrelated", format!("{}{}", mutate(&mut rng, ascii, &head(&base, 19_000), 30), tail(&other, 19_000))),
        ("unrelated 5%, then similar", format!("{}{}", head(&other, 1_000), mutate(&mut rng, ascii, &tail(&base, 1_000), 30))),
        ("rotated by 300", format!("{}{}", tail(&base, 300), head(&base, 300))),
        ("rotated by 3000", format!("{}{}", tail(&base, 3_000), head(&base, 3_000))),
    ];
    let budget = Duration::from_millis(300);
    println!("{:<30} {:>9} {:>12} {:>12} {:>8}", "20k chars vs", "distance", "full table", "with band", "ratio");
    for (label, b) in &cases {
        let (a, b) = (format!("<{base}>"), format!("[{b}]"));
        let (pattern, text) = if a.chars().count() <= b.chars().count() { (&a, &b) } else { (&b, &a) };
        let full = measure(|| full_block(black_box(pattern), black_box(text), true), budget).median_ns;
        let banded = measure(|| levenshtein(black_box(&a), black_box(&b)), budget).median_ns;
        println!("{label:<30} {:>9} {:>12} {:>12} {:>7.2}x", levenshtein(&a, &b), fmt_ns(full), fmt_ns(banded), full / banded);
    }
}

/// Long random soak against both library references. Not part of the default run:
/// `LEV_SOAK_ROUNDS=500000 LEV_SOAK_SEED=7 cargo test --release soak -- --ignored --nocapture`
#[test]
#[ignore]
fn soak() {
    let env = |name: &str, default: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (rounds, seed) = (env("LEV_SOAK_ROUNDS", 200_000), env("LEV_SOAK_SEED", 1));
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
    let (mut longest, mut multiword) = (0, 0u64);
    for round in 0..rounds {
        let alphabet = ALPHABETS[rng.below(ALPHABETS.len())].1;
        let len = match rng.below(100) {
            0 => rng.below(3_000),
            1..=9 => rng.below(500),
            10..=39 => rng.below(140),
            _ => rng.below(40),
        };
        let a = random_string(&mut rng, alphabet, len);
        let b = match rng.below(4) {
            0 => {
                let other = ALPHABETS[rng.below(ALPHABETS.len())].1;
                let len = rng.below(len + 20);
                random_string(&mut rng, other, len)
            }
            1 if len > 2 => {
                // Move a chunk to the end, then a couple of typos.
                let chars: Vec<char> = a.chars().collect();
                let cut = rng.below(len - 1);
                let end = (cut + 1 + rng.below(60)).min(len);
                let moved: String = chars[..cut].iter().chain(&chars[end..]).chain(&chars[cut..end]).collect();
                mutate(&mut rng, alphabet, &moved, 2)
            }
            _ => {
                let edits = rng.below(1 + len / 8);
                mutate(&mut rng, alphabet, &a, edits)
            }
        };
        let want = strsim::levenshtein(&a, &b);
        assert_eq!(rapid(&a, &b), want, "references disagree: round {round} a={a:?} b={b:?}");
        assert_eq!(levenshtein(&a, &b), want, "round {round} seed {seed} a={a:?} b={b:?}");
        assert_eq!(levenshtein(&b, &a), want, "round {round} seed {seed} swapped a={a:?} b={b:?}");
        longest = longest.max(len);
        multiword += u64::from(a.chars().count().min(b.chars().count()) > 64);
    }
    println!("soak: {rounds} rounds, seed {seed}, longest input {longest} chars, {multiword} multi-word pairs — all agree");
}
