//! Shared by the `compare` example and the crate's tests: benchmark inputs and a small timer.

use std::hint::black_box;
use std::time::{Duration, Instant};

/// Deterministic benchmark inputs: (label, a, b).
pub fn inputs() -> Vec<(&'static str, String, String)> {
    const ENGLISH: &[&str] = &[
        "the", "of", "and", "to", "in", "is", "that", "for", "it", "as", "was", "with", "be", "by", "on", "not",
        "he", "this", "are", "or", "his", "from", "at", "which", "but", "have", "an", "had", "they", "you", "were",
        "there", "one", "all", "we", "can", "her", "has", "been", "would", "make", "about", "between", "people",
        "through", "system", "because", "different", "government", "important", "development", "information",
        "distance", "string", "algorithm", "measure", "search", "language", "result", "number",
    ];
    const RUSSIAN: &[&str] = &[
        "и", "в", "не", "на", "я", "что", "он", "с", "как", "это", "по", "но", "они", "к", "у", "мы", "за", "вы",
        "так", "же", "от", "бы", "для", "о", "только", "ещё", "когда", "уже", "человек", "время", "очень",
        "сказать", "который", "может", "после", "жизнь", "работа", "слово", "место", "вопрос", "расстояние",
        "строка", "алгоритм", "результат", "система", "государство", "информация", "развитие",
    ];

    let mut seed = 0x00C0_FFEE_u64;
    let mut next = move || {
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize
    };

    // Running text of exactly `chars` characters.
    let mut prose = |words: &[&str], chars: usize| -> String {
        let mut out = String::new();
        let mut len = 0;
        while len < chars {
            let word = words[next() % words.len()];
            out.push_str(word);
            out.push(if next() % 12 == 0 { ',' } else { ' ' });
            len += word.chars().count() + 1;
        }
        out.chars().take(chars).collect()
    };
    let english_2k = prose(ENGLISH, 2_000);
    let other_english_2k = prose(ENGLISH, 2_000);
    let russian_2k = prose(RUSSIAN, 2_000);
    let paragraph = prose(ENGLISH, 300);
    let document = prose(ENGLISH, 10_000);

    // A copy with roughly one typo (dropped, doubled or replaced letter) every `every` characters.
    let mut typos = |text: &str, every: usize| -> String {
        let mut out = String::new();
        for c in text.chars() {
            if next() % every != 0 {
                out.push(c);
                continue;
            }
            match next() % 3 {
                0 => {}
                1 => out.extend([c, c]),
                _ => out.push(if c.is_ascii() { 'x' } else { 'ы' }),
            }
        }
        out
    };
    let paragraph_typos = typos(&paragraph, 40);
    let russian_typos = typos(&russian_2k, 30);
    let document_typos = typos(&document, 100);
    let document_one_typo = document.replacen("algorithm", "algorthm", 1);
    assert_ne!(document, document_one_typo);

    let owned = |s: &str| s.to_owned();
    vec![
        ("kitten / sitting", owned("kitten"), owned("sitting")),
        ("names, 20 chars", owned("Jonathan Livingstone"), owned("Johnathon Levingston")),
        ("accents, 20 chars", owned("Müller-Lüdenscheidt"), owned("Mueller-Luedenscheid")),
        (
            "sentence, 60 chars",
            owned("The quick brown fox jumps over the lazy dog near the river"),
            owned("A quick brown dog jumped over the lazy fox near a river bank"),
        ),
        ("paragraph 300, typos", paragraph, paragraph_typos),
        ("word vs text 2k", owned("distance"), english_2k.clone()),
        ("unrelated texts 2k", english_2k, other_english_2k),
        ("cyrillic 2k, typos", russian_2k, russian_typos),
        ("doc 10k, 1% typos", document.clone(), document_typos),
        ("doc 10k, one typo", document, document_one_typo),
    ]
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub median_ns: f64,
}

/// Time `f`, returning nanoseconds per call. `budget` is the rough wall time to spend sampling.
pub fn measure<R>(mut f: impl FnMut() -> R, budget: Duration) -> Stats {
    const TARGET: Duration = Duration::from_millis(5);

    let t = Instant::now();
    black_box(f());
    let mut batch = t.elapsed();

    // Grow the batch until one batch takes long enough to time reliably.
    let mut iters = 1u64;
    while batch < TARGET && iters < 1 << 32 {
        let ratio = TARGET.as_nanos() as f64 / batch.as_nanos().max(1) as f64;
        iters = ((iters as f64 * ratio * 1.2).ceil() as u64).max(iters * 2);
        let t = Instant::now();
        for _ in 0..iters {
            black_box(f());
        }
        batch = t.elapsed();
    }

    let samples = ((budget.as_nanos() / batch.as_nanos().max(1)) as usize).clamp(5, 41);
    let mut times: Vec<f64> = (0..samples)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..iters {
                black_box(f());
            }
            t.elapsed().as_nanos() as f64 / iters as f64
        })
        .collect();
    times.sort_by(|a, b| a.total_cmp(b));

    Stats {
        median_ns: times[samples / 2],
    }
}

pub fn fmt_ns(ns: f64) -> String {
    if ns < 1e3 {
        format!("{ns:.1} ns")
    } else if ns < 1e6 {
        format!("{:.2} µs", ns / 1e3)
    } else if ns < 1e9 {
        format!("{:.2} ms", ns / 1e6)
    } else {
        format!("{:.2} s", ns / 1e9)
    }
}
