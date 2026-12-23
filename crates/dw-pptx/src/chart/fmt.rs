//! Number formats (`c:formatCode`) and value-axis scaling.

/// Shortest plain decimal for `v` (up to 6 fraction digits), like Excel's General.
pub fn general(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    if v.abs() >= 1e15 {
        return (v.round() as i128).to_string();
    }
    if v.abs() < 1e-6 {
        return "0".into();
    }
    let neg = v < 0.0;
    let scaled = (v.abs() * 1e6).round() as u128;
    let (int, frac) = (scaled / 1_000_000, scaled % 1_000_000);
    let mut s = String::new();
    if neg && scaled != 0 {
        s.push('-');
    }
    s.push_str(&int.to_string());
    if frac != 0 {
        let f = format!("{frac:06}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    s
}

#[derive(Default)]
struct Spec {
    prefix: String,
    suffix: String,
    decimals: usize,
    min_int: usize,
    thousands: bool,
    percent: bool,
    scale_k: u32,
    has_digits: bool,
}

/// Split a format code into sections on `;` outside quotes.
fn sections(code: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut q, mut start, mut esc) = (false, 0, false);
    for (i, c) in code.char_indices() {
        if esc {
            esc = false;
            continue;
        }
        match c {
            '\\' => esc = true,
            '"' => q = !q,
            ';' if !q => {
                out.push(&code[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&code[start..]);
    out
}

fn is_date_code(sec: &str) -> bool {
    let mut q = false;
    let mut br = false;
    let mut esc = false;
    for c in sec.chars() {
        if esc {
            esc = false;
            continue;
        }
        match c {
            '\\' => esc = true,
            '"' => q = !q,
            '[' if !q => br = true,
            ']' if !q => br = false,
            'y' | 'Y' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' | 'm' | 'M' if !q && !br => return true,
            _ => {}
        }
    }
    false
}

fn spec(sec: &str) -> Spec {
    let mut sp = Spec::default();
    let cs: Vec<char> = sec.chars().collect();
    let mut i = 0;
    let mut after_digits = false;
    let mut in_frac = false;
    let mut last_digit_pos: Option<usize> = None;
    // first pass: find position of the last digit placeholder to know which commas scale
    for (j, c) in cs.iter().enumerate() {
        if matches!(c, '0' | '#' | '?') {
            last_digit_pos = Some(j);
        }
    }
    while i < cs.len() {
        let c = cs[i];
        match c {
            '"' => {
                let mut lit = String::new();
                i += 1;
                while i < cs.len() && cs[i] != '"' {
                    lit.push(cs[i]);
                    i += 1;
                }
                if after_digits {
                    sp.suffix.push_str(&lit)
                } else {
                    sp.prefix.push_str(&lit)
                }
            }
            '\\' => {
                i += 1;
                if let Some(&l) = cs.get(i) {
                    if after_digits {
                        sp.suffix.push(l)
                    } else {
                        sp.prefix.push(l)
                    }
                }
            }
            '[' => {
                let mut cur = String::new();
                i += 1;
                while i < cs.len() && cs[i] != ']' {
                    cur.push(cs[i]);
                    i += 1;
                }
                // `[$₩-412]` currency tag: keep the symbol
                if let Some(rest) = cur.strip_prefix('$') {
                    let sym = rest.split('-').next().unwrap_or("");
                    if after_digits {
                        sp.suffix.push_str(sym)
                    } else {
                        sp.prefix.push_str(sym)
                    }
                }
            }
            '_' | '*' => i += 1,
            '0' | '#' | '?' => {
                sp.has_digits = true;
                if in_frac {
                    sp.decimals += 1;
                } else if c == '0' {
                    sp.min_int += 1;
                }
                if Some(i) == last_digit_pos {
                    after_digits = true;
                }
            }
            '.' if !after_digits || !in_frac => {
                if sp.has_digits || cs[i + 1..].iter().any(|c| matches!(c, '0' | '#' | '?')) {
                    in_frac = true;
                } else if after_digits {
                    sp.suffix.push('.')
                } else {
                    sp.prefix.push('.')
                }
            }
            ',' => {
                if sp.has_digits && last_digit_pos.map(|l| i > l).unwrap_or(true) {
                    sp.scale_k += 1;
                } else if sp.has_digits || cs[i + 1..].iter().any(|c| matches!(c, '0' | '#' | '?'))
                {
                    sp.thousands = true;
                }
            }
            '%' => {
                sp.percent = true;
                if after_digits {
                    sp.suffix.push('%')
                } else {
                    sp.prefix.push('%')
                }
            }
            'E' | 'e' => {
                // scientific codes are rare in charts: fall back to a plain number
            }
            c => {
                if after_digits {
                    sp.suffix.push(c)
                } else {
                    sp.prefix.push(c)
                }
            }
        }
        i += 1;
    }
    sp
}

/// Format `v` with an Excel-style code. Unknown or date codes fall back to General.
pub fn format_number(v: f64, code: &str) -> String {
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") || code == "@" {
        return general(v);
    }
    let secs = sections(code);
    let (sec, own_sign) = if v < 0.0 && secs.len() >= 2 {
        (secs[1], true)
    } else if v == 0.0 && secs.len() >= 3 {
        (secs[2], false)
    } else {
        (secs[0], false)
    };
    if is_date_code(sec) {
        return general(v);
    }
    let sp = spec(sec);
    if !sp.has_digits {
        return format!("{}{}", sp.prefix, sp.suffix);
    }
    let mut x = v.abs();
    if sp.percent {
        x *= 100.0;
    }
    for _ in 0..sp.scale_k {
        x /= 1000.0;
    }
    let p = 10f64.powi(sp.decimals as i32);
    let scaled = (x * p + 1e-9 * x.max(1.0)).round() as u128;
    let (int, frac) = (scaled / p as u128, scaled % p as u128);
    let mut int_s = int.to_string();
    if int == 0 && sp.min_int == 0 && sp.decimals > 0 {
        int_s.clear();
    }
    while int_s.len() < sp.min_int {
        int_s.insert(0, '0');
    }
    if sp.thousands {
        let b = int_s.as_bytes();
        let mut o = String::new();
        for (k, ch) in b.iter().enumerate() {
            if k > 0 && (b.len() - k) % 3 == 0 {
                o.push(',');
            }
            o.push(*ch as char);
        }
        int_s = o;
    }
    let mut s = String::new();
    let neg = v < 0.0 && scaled != 0 && !own_sign;
    if neg {
        s.push('-');
    }
    s.push_str(&sp.prefix);
    s.push_str(&int_s);
    if sp.decimals > 0 {
        s.push('.');
        s.push_str(&format!("{:0width$}", frac, width = sp.decimals));
    }
    s.push_str(&sp.suffix);
    s
}

/// Value-axis scale: `min`, `max`, `step`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Scale {
    pub fn ticks(&self) -> Vec<f64> {
        let mut out = Vec::new();
        if self.step.is_nan() || self.step <= 0.0 || !self.step.is_finite() {
            return vec![self.min, self.max];
        }
        let n = ((self.max - self.min) / self.step + 1e-9).floor() as usize;
        for i in 0..=n.min(200) {
            let v = self.min + self.step * i as f64;
            out.push(if v.abs() < self.step * 1e-9 { 0.0 } else { v });
        }
        out
    }
}

fn nice_step(range: f64, max_intervals: f64) -> f64 {
    if range.is_nan() || range <= 0.0 {
        return 1.0;
    }
    let mut k = range.log10().floor() as i32 - 2;
    loop {
        for m in [1.0, 2.0, 5.0] {
            let s = m * 10f64.powi(k);
            if range / s <= max_intervals + 1e-9 {
                return s;
            }
        }
        k += 1;
    }
}

/// Excel-like automatic scale for data in `[dmin, dmax]`, with the author's fixed values winning.
pub fn auto_scale(
    dmin: f64,
    dmax: f64,
    min: Option<f64>,
    max: Option<f64>,
    major: Option<f64>,
    percent: bool,
) -> Scale {
    let (mut dmin, mut dmax) = (dmin, dmax);
    if !dmin.is_finite() || !dmax.is_finite() {
        dmin = 0.0;
        dmax = 1.0;
    }
    let mut lo = dmin.min(dmax);
    let mut hi = dmax.max(dmin);
    if percent && min.is_none() && max.is_none() {
        let step = major.unwrap_or(0.1);
        return Scale {
            min: 0.0,
            max: 1.0,
            step,
        };
    }
    // Excel's rule: include zero unless the data sits far from it.
    let (mut zero_lo, mut zero_hi) = (false, false);
    if lo >= 0.0 && lo <= hi * 5.0 / 6.0 {
        lo = 0.0;
        zero_lo = true;
    } else if hi <= 0.0 && hi >= lo * 5.0 / 6.0 {
        hi = 0.0;
        zero_hi = true;
    }
    if hi - lo < 1e-12 {
        if hi == 0.0 {
            hi = 1.0;
        } else {
            let pad = hi.abs() * 0.1;
            lo -= pad;
            hi += pad;
        }
    }
    let range = hi - lo;
    let t_lo = if zero_lo { lo } else { lo - range * 0.05 };
    let t_hi = if zero_hi { hi } else { hi + range * 0.05 };
    let a_lo = min.unwrap_or(t_lo);
    let a_hi = max.unwrap_or(t_hi);
    let step = major
        .filter(|s| *s > 0.0)
        .unwrap_or_else(|| nice_step((a_hi - a_lo).abs(), 10.0));
    let smin = min.unwrap_or_else(|| (t_lo / step + 1e-9).floor() * step);
    let smax = max.unwrap_or_else(|| (t_hi / step - 1e-9).ceil() * step);
    let (smin, smax) = if smax > smin {
        (smin, smax)
    } else {
        (smin, smin + step)
    };
    Scale {
        min: smin,
        max: smax,
        step,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_number(12.0, "General"), "12");
        assert_eq!(format_number(0.1234, "0.00"), "0.12");
        assert_eq!(format_number(1234567.891, "#,##0"), "1,234,568");
        assert_eq!(format_number(0.256, "0%"), "26%");
        assert_eq!(format_number(0.256, "0.0%"), "25.6%");
        assert_eq!(format_number(5.0, "\"₩\"#,##0"), "₩5");
        assert_eq!(format_number(-5.0, "0"), "-5");
        assert_eq!(format_number(1500.0, "0,"), "2");
        assert_eq!(format_number(3.5, "0\"점\""), "4점");
        assert_eq!(format_number(-3.0, "0;(0)"), "(3)");
        assert_eq!(general(2.5), "2.5");
        assert_eq!(general(0.0), "0");
    }

    #[test]
    fn scales_like_excel() {
        let s = auto_scale(5.0, 22.0, None, None, None, false);
        assert_eq!((s.min, s.max, s.step), (0.0, 25.0, 5.0));
        let s = auto_scale(0.0, 25.0, None, None, None, false);
        assert_eq!((s.min, s.max, s.step), (0.0, 30.0, 5.0));
        let s = auto_scale(10.0, 100.0, None, None, None, false);
        assert_eq!((s.min, s.max, s.step), (0.0, 120.0, 20.0));
        let s = auto_scale(0.0, 1.0, None, None, None, true);
        assert_eq!((s.min, s.max, s.step), (0.0, 1.0, 0.1));
        let s = auto_scale(-5.0, 12.0, None, None, None, false);
        assert!(s.min <= -5.0 && s.max >= 12.0 && s.step > 0.0);
        let s = auto_scale(95.0, 105.0, None, None, None, false);
        assert!(s.min > 0.0 && s.min <= 95.0 && s.max >= 105.0);
        let s = auto_scale(0.0, 22.0, Some(0.0), Some(40.0), None, false);
        assert_eq!((s.min, s.max), (0.0, 40.0));
        assert_eq!(s.ticks().len() as f64, 40.0 / s.step + 1.0);
    }
}
