//! 로컬 모델의 계산기. 작은 모델은 암산에서 마지막 자리를 틀리므로 셈은 앱이 한다.

/// `320 / 3,880 * 100` 같은 식 하나. 사칙연산·괄호·앞 부호, 수 안의 쉼표와 뒤의 `%`(글자로만 본다).
pub fn evaluate(text: &str) -> Result<f64, String> {
    let chars: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | '%' | '='))
        .map(|c| match c {
            '×' | 'x' => '*',
            '÷' => '/',
            '−' | '–' => '-',
            c => c,
        })
        .collect();
    if chars.len() > 400 {
        return Err("the expression is too long".into());
    }
    let mut parser = Parser { chars, at: 0, depth: 0 };
    let value = parser.sum()?;
    if let Some(left) = parser.peek() {
        return Err(format!("unexpected \"{left}\""));
    }
    if value.is_finite() {
        Ok(value)
    } else {
        Err("division by zero or a number that is too large".into())
    }
}

/// 모델이 옮겨 적을 글: 값과 흔히 쓰는 자리의 반올림.
pub fn answer(expression: &str) -> String {
    match evaluate(expression) {
        Ok(v) => format!(
            "{expression} = {} (one decimal: {}, two decimals: {}, whole: {})",
            plain(v, 6).trim_end_matches('0').trim_end_matches('.'),
            plain(v, 1),
            plain(v, 2),
            plain(v, 0)
        ),
        Err(why) => format!("{expression}: {why}. Use only numbers, + - * / and parentheses."),
    }
}

/// 반올림은 0에서 먼 쪽으로(1.25 → 1.3). 이진 소수의 찌꺼기에 흔들리지 않게 아주 조금 민다.
fn plain(value: f64, places: i32) -> String {
    let scale = 10f64.powi(places);
    let scaled = value * scale;
    let rounded = (scaled + scaled.signum() * scaled.abs().max(1.0) * 1e-12).round() / scale;
    format!("{:.*}", places as usize, if rounded == 0.0 { 0.0 } else { rounded })
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn take(&mut self, wanted: &[char]) -> Option<char> {
        let c = self.peek().filter(|c| wanted.contains(c))?;
        self.at += 1;
        Some(c)
    }

    fn sum(&mut self) -> Result<f64, String> {
        let mut value = self.product()?;
        while let Some(sign) = self.take(&['+', '-']) {
            let next = self.product()?;
            value = if sign == '+' { value + next } else { value - next };
        }
        Ok(value)
    }

    fn product(&mut self) -> Result<f64, String> {
        let mut value = self.factor()?;
        while let Some(sign) = self.take(&['*', '/']) {
            let next = self.factor()?;
            value = if sign == '*' { value * next } else { value / next };
        }
        Ok(value)
    }

    fn factor(&mut self) -> Result<f64, String> {
        let mut negative = false;
        while let Some(sign) = self.take(&['+', '-']) {
            negative ^= sign == '-';
        }
        let value = if self.take(&['(']).is_some() {
            self.depth += 1;
            if self.depth > 40 {
                return Err("too many parentheses".into());
            }
            let value = self.sum()?;
            self.take(&[')']).ok_or("a parenthesis is not closed")?;
            self.depth -= 1;
            value
        } else {
            let from = self.at;
            while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                self.at += 1;
            }
            let number: String = self.chars[from..self.at].iter().collect();
            number.parse().map_err(|_| match self.peek() {
                Some(c) if number.is_empty() => format!("unexpected \"{c}\""),
                _ => "a number is missing".to_string(),
            })?
        };
        Ok(if negative { -value } else { value })
    }
}
