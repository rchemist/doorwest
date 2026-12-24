//! Which words of two texts differ. Offsets are character indexes.

use std::collections::HashMap;

use crate::diff;

pub type Span = (usize, usize);

struct Token {
    start: usize,
    end: usize,
    /// Not punctuation.
    word: bool,
}

/// Scripts written without spaces between words: each character counts as a word.
fn stands_alone(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// Words split at white space; a number (with its separators) is a word of its own, and so is
/// each punctuation mark.
fn tokens(text: &[char]) -> Vec<Token> {
    let letter = |c: char| c.is_alphabetic() && !stands_alone(c);
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let c = text[at];
        let start = at;
        at += 1;
        if c.is_whitespace() {
            continue;
        }
        let mut word = true;
        if c.is_numeric() {
            while at < text.len()
                && (text[at].is_numeric()
                    || (matches!(text[at], '.' | ',')
                        && text.get(at + 1).is_some_and(|n| n.is_numeric())))
            {
                at += 1;
            }
        } else if letter(c) {
            while at < text.len() && letter(text[at]) {
                at += 1;
            }
        } else {
            word = stands_alone(c);
        }
        out.push(Token {
            start,
            end: at,
            word,
        });
    }
    out
}

/// One number per distinct word.
fn keys<'a>(text: &'a [char], tokens: &[Token], ids: &mut HashMap<&'a [char], u32>) -> Vec<u32> {
    tokens
        .iter()
        .map(|t| {
            let next = ids.len() as u32;
            *ids.entry(&text[t.start..t.end]).or_insert(next)
        })
        .collect()
}

/// The changed words of each side. Neighbouring changed words make one span; unchanged text
/// between two changes stays outside. When the sentences have almost no word in common, each
/// side is one span.
pub fn changed(a: &[char], b: &[char]) -> (Vec<Span>, Vec<Span>) {
    let (x, y) = (tokens(a), tokens(b));
    let mut ids = HashMap::new();
    let (i, j) = (keys(a, &x, &mut ids), keys(b, &y, &mut ids));
    let matched = diff::matches(&i, &j);

    let words = |t: &[Token]| t.iter().filter(|t| t.word).count();
    let shared = matched.iter().filter(|&&(i, _)| x[i].word).count();
    let (less, more) = (words(&x).min(words(&y)), words(&x).max(words(&y)));
    let unrelated = shared * 5 < more && shared * 2 < less.max(1);

    let spans = |tokens: &[Token], kept: Vec<usize>| -> Vec<Span> {
        if unrelated {
            return match (tokens.first(), tokens.last()) {
                (Some(first), Some(last)) => vec![(first.start, last.end)],
                _ => Vec::new(),
            };
        }
        let mut same = vec![false; tokens.len()];
        for k in kept {
            same[k] = true;
        }
        let mut out: Vec<Span> = Vec::new();
        for (k, token) in tokens.iter().enumerate() {
            if same[k] {
                continue;
            }
            match out.last_mut() {
                Some(last) if k > 0 && !same[k - 1] => last.1 = token.end,
                _ => out.push((token.start, token.end)),
            }
        }
        out
    };
    (
        spans(&x, matched.iter().map(|m| m.0).collect()),
        spans(&y, matched.iter().map(|m| m.1).collect()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each side with its changed parts in brackets.
    fn marked(a: &str, b: &str) -> (String, String) {
        let a: Vec<char> = a.chars().collect();
        let b: Vec<char> = b.chars().collect();
        let (x, y) = changed(&a, &b);
        let show = |text: &[char], spans: &[Span]| {
            let mut out = String::new();
            for (k, c) in text.iter().enumerate() {
                if spans.iter().any(|s| s.0 == k) {
                    out.push('[');
                }
                out.push(*c);
                if spans.iter().any(|s| s.1 == k + 1) {
                    out.push(']');
                }
            }
            out
        };
        (show(&a, &x), show(&b, &y))
    }

    fn check(a: &str, b: &str, want_a: &str, want_b: &str) {
        assert_eq!(marked(a, b), (want_a.to_string(), want_b.to_string()));
    }

    #[test]
    fn unchanged_words_between_two_changes_stay_unmarked() {
        check(
            "일시는 10월 10일, 참여 인원은 200명입니다.",
            "일시는 10월 17일, 참여 인원은 250명입니다.",
            "일시는 10월 [10]일, 참여 인원은 [200]명입니다.",
            "일시는 10월 [17]일, 참여 인원은 [250]명입니다.",
        );
    }

    #[test]
    fn a_particle_change_marks_the_whole_word() {
        check(
            "이 문서를 보냅니다",
            "이 문서가 보냅니다",
            "이 [문서를] 보냅니다",
            "이 [문서가] 보냅니다",
        );
    }

    #[test]
    fn a_replaced_sentence_is_marked_as_a_whole() {
        check(
            "비가 오면 행사를 취소합니다.",
            "참가비는 현장에서 받지 않습니다.",
            "[비가 오면 행사를 취소합니다.]",
            "[참가비는 현장에서 받지 않습니다.]",
        );
    }

    #[test]
    fn numbers_next_to_hangul_are_not_split() {
        check(
            "예산 1,800,000원",
            "예산 2,150,000원",
            "예산 [1,800,000]원",
            "예산 [2,150,000]원",
        );
        check("제10조", "제17조", "제[10]조", "제[17]조");
    }

    #[test]
    fn mixed_latin_and_hangul() {
        check(
            "회의는 Zoom으로 진행합니다",
            "회의는 Teams으로 진행합니다",
            "회의는 [Zoom으로] 진행합니다",
            "회의는 [Teams으로] 진행합니다",
        );
    }

    #[test]
    fn only_an_insertion_or_a_deletion() {
        check(
            "천막 8동과 의자",
            "천막 8동과 큰 탁자 의자",
            "천막 8동과 의자",
            "천막 8동과 [큰 탁자] 의자",
        );
        check(
            "천막 8동과 큰 탁자 의자",
            "천막 8동과 의자",
            "천막 8동과 [큰 탁자] 의자",
            "천막 8동과 의자",
        );
        check("가", "가 나 다 라 마 바 사", "가", "가 [나 다 라 마 바 사]");
    }
}
