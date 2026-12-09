# fast-levenshtein

A faster Levenshtein distance for Rust. It gives the same answers as
[`strsim::levenshtein`](https://crates.io/crates/strsim), which is what most Rust code reaches
for, and gets there between 2.5 and about 900 times sooner depending on the input.

```rust
use fast_levenshtein::levenshtein;

assert_eq!(levenshtein("kitten", "sitting"), 3);
assert_eq!(levenshtein("Müller", "Mueller"), 2);
```

The distance is counted in Unicode characters, not bytes, the same as `strsim`. There is one
function, no dependencies and no `unsafe`.

## How much faster

Median time for one call on a MacBook Pro with an M5 Pro. `strsim` is version 0.11.1 and
[`rapidfuzz`](https://crates.io/crates/rapidfuzz) is 0.5.0, both exactly as published.

| input | strsim | this crate | rapidfuzz | vs strsim |
|---|---|---|---|---|
| "kitten" / "sitting" | 58.2 ns | 23.7 ns | 97.8 ns | 2.5× |
| two names, 20 characters | 365.8 ns | 71.9 ns | 146.9 ns | 5.1× |
| two names with accents, 20 characters | 354.5 ns | 83.3 ns | 129.9 ns | 4.3× |
| two sentences, 60 characters | 3.10 µs | 236.3 ns | 412.4 ns | 13× |
| 300-character paragraph with typos | 92.24 µs | 2.98 µs | 5.22 µs | 31× |
| one word against 2,000 characters of text | 17.19 µs | 6.64 µs | 8.24 µs | 2.6× |
| two unrelated 2,000-character texts | 4.21 ms | 150.24 µs | 183.37 µs | 28× |
| 2,000 characters of Russian with typos | 4.90 ms | 31.60 µs | 177.26 µs | 155× |
| 10,000-character document, 1% typos | 105.75 ms | 112.68 µs | 4.16 ms | 939× |
| 10,000-character document, one typo | 105.65 ms | 670.2 ns | 11.33 µs | 157,600× |

How to read that:

- The last row is flattering. The two documents differ by one typo, so almost everything is
  discarded as a shared beginning and end before any real work happens. That is a common
  situation, but it shouldn't be averaged in with the others. Without it, the typical gain over
  `strsim` is around 18×.
- Short words gain the least. At six letters most of the time is fixed setup, and there isn't
  much left to save.
- The more alike two long texts are, the bigger the gain.
- `rapidfuzz` is the fair fight, because it already uses the same core trick. It was called
  through its plain `distance` function here; it has other entry points (score cut-offs,
  prepared patterns) that this comparison doesn't exercise.

Your machine will give different absolute times. To measure it yourself:

```
cargo run --release --example compare
```

## What it does differently

`strsim` fills in the classic edit table one cell at a time. This crate does three things
instead.

1. It skips whatever the two strings share at the start and at the end. That part can't change
   the answer.
2. It packs 64 cells of the table into one machine word and updates them together with a few
   bit operations. This is Gene Myers' bit-parallel algorithm, in the form Heikki Hyyrö gave it
   for edit distance.
3. For long inputs it computes only a narrow diagonal strip of the table, the part an answer
   with few edits has to pass through. If the result fits inside what the strip can prove, it's
   exact and we're done. If not, the strip is widened and the pass repeated. This is Esko
   Ukkonen's cut-off idea, and it is why similar texts are so much cheaper than unrelated ones.

Time is proportional to the text length times the pattern length divided by 64 in the worst
case, and memory to the pattern length.

## Is it correct?

A fast wrong answer is worthless, so most of the work went here.

- Every result is compared with three independent implementations: `strsim`, a textbook version
  written inside the tests, and `rapidfuzz`.
- The tests cover every short string over small alphabets, every length combination around the
  64-character boundaries, emoji and combining marks, characters that share bytes in UTF-8, and
  strings with tens of thousands of distinct characters.
- A soak run of 1.2 million random pairs agreed with both libraries.
- The code was broken on purpose in 27 different ways to see whether the tests would notice. A
  few got through at first, which led to new tests. Now all 27 are caught: 26 by the normal run
  and one only in debug builds, where arithmetic overflow is checked. One earlier, narrower
  variant (accepting a banded result up to 3 above its proven limit) was never caught, because
  we couldn't find an input where it gives a wrong answer. The script that did this was a
  throwaway and isn't in the repository.
- The strip from point 3 above was timed on inputs chosen to defeat it, such as unrelated or
  heavily shuffled 20,000-character texts. It cost nothing measurable there.

```
cargo test              # about a minute, with overflow checks on
cargo test --release    # a few seconds
LEV_SOAK_ROUNDS=400000 cargo test --release soak -- --ignored --nocapture
cargo test --release band_worst_cases -- --ignored --nocapture
```

## Using it

It isn't on crates.io. Point Cargo at the repository:

```toml
[dependencies]
fast-levenshtein = { git = "https://github.com/sophistic/fast-levenshtein" }
```

## Credits

- Gene Myers (1999) for the bit-parallel algorithm, Heikki Hyyrö (2003) for the edit-distance
  form of it, and Esko Ukkonen (1985) for the cut-off.
- `strsim` and `rapidfuzz` serve as the baseline and the reference. They are only needed for
  the tests and the comparison, not to use the crate.
- Written with Claude (Fable 5.2).
