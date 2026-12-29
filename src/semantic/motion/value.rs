//! Values of CSS as numbers in a form, so that they can be compared, mixed and written shorter.

/// Stands for a number in a form. No value of CSS has it.
const HOLE: char = '\u{1}';

/// `translate(0px, 12px)` is the form `translate(_px, _px)` and the numbers 0 and 12.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub form: String,
    pub numbers: Vec<f64>,
}

impl Value {
    pub fn parse(text: &str) -> Value {
        let bytes = text.as_bytes();
        let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
        let (mut form, mut numbers) = (String::new(), Vec::new());
        let mut at = 0;
        while at < bytes.len() {
            let sign = usize::from(bytes[at] == b'-');
            let starts =
                digit(at + sign) || (bytes.get(at + sign) == Some(&b'.') && digit(at + sign + 1));
            // `h2` and `--gap-2` are names.
            let in_word =
                at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'-');
            if !starts || in_word {
                let next = text[at..].chars().next().map_or(1, char::len_utf8);
                form.push_str(&text[at..at + next]);
                at += next;
                continue;
            }
            let from = at;
            at += sign;
            while digit(at) || (bytes.get(at) == Some(&b'.') && digit(at + 1)) {
                at += 1;
            }
            if matches!(bytes.get(at), Some(b'e' | b'E')) {
                let sign = usize::from(matches!(bytes.get(at + 1), Some(b'-' | b'+')));
                if digit(at + 1 + sign) {
                    at += 1 + sign;
                    while digit(at) {
                        at += 1;
                    }
                }
            }
            numbers.push(text[from..at].parse().unwrap_or(0.0));
            form.push(HOLE);
        }
        Value { form, numbers }
    }

    pub fn text(&self) -> String {
        let mut numbers = self.numbers.iter();
        let mut out = String::new();
        for part in self.form.split_inclusive(HOLE) {
            match (part.strip_suffix(HOLE), numbers.next()) {
                (Some(before), Some(n)) => {
                    out.push_str(before);
                    out.push_str(&short(*n));
                }
                _ => out.push_str(part),
            }
        }
        out
    }

    pub fn is_like(&self, other: &Value) -> bool {
        self.form == other.form && self.numbers.len() == other.numbers.len()
    }

    /// The largest difference between two that are alike.
    pub fn distance(&self, other: &Value) -> f64 {
        let pairs = self.numbers.iter().zip(&other.numbers);
        pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
    }

    /// Would nobody see the difference?
    pub fn is_near(&self, other: &Value) -> bool {
        let near = |(a, b): (&f64, &f64)| {
            let size = a.abs().max(b.abs());
            (a - b).abs() <= (size * 0.02).clamp(0.011, 1.5)
        };
        self.is_like(other) && self.numbers.iter().zip(&other.numbers).all(near)
    }
}

/// A number as short as it can be without anybody seeing it.
pub fn short(n: f64) -> String {
    let digits = match n.abs() {
        n if n < 10.0 => 1000.0,
        n if n < 100.0 => 100.0,
        _ => 10.0,
    };
    let n = (n * digits).round() / digits;
    // No `-0`.
    format!("{}", if n == 0.0 { 0.0 } else { n })
}

fn hex(colour: [f64; 3]) -> String {
    let [r, g, b] = colour.map(|n| n.round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Opaque colours as they are usually written: `rgb(31, 35, 40)` is `#1f2328`.
pub fn colours(text: &str) -> String {
    let value = Value::parse(text);
    match (value.form.strip_prefix("rgb("), value.numbers.as_slice()) {
        (None, &[r, g, b, 1.0]) if value.form.starts_with("rgba(") => hex([r, g, b]),
        (Some(_), &[r, g, b]) if [r, g, b].iter().all(|n| (0.0..=255.0).contains(n)) => {
            hex([r, g, b])
        }
        _ => text.to_owned(),
    }
}

/// The values that a property takes, all in one form where that can be: `none` as what it is.
pub fn alike(property: &str, values: &[&str]) -> Vec<Value> {
    match property {
        "transform" => transforms(values),
        "translate" | "scale" => {
            let most = values.iter().map(|v| v.split_whitespace().count()).max();
            let rest = if property == "scale" { "1" } else { "0px" };
            let full = |v: &&str| {
                let mut parts: Vec<&str> = v.split_whitespace().filter(|p| *p != "none").collect();
                // One number of `scale` is for both directions.
                let fill = if property == "scale" {
                    parts.first().copied()
                } else {
                    None
                };
                parts.resize(most.unwrap_or(1), fill.unwrap_or(rest));
                Value::parse(&parts.join(" "))
            };
            values.iter().map(full).collect()
        }
        // A colour that is partly to be seen at one place is mixed with one that is not.
        _ if values.iter().any(|v| v.contains("rgba(")) => values
            .iter()
            .map(|v| Value::parse(&with_alpha(v)))
            .collect(),
        _ => {
            let mut all: Vec<Value> = values.iter().map(|v| Value::parse(v)).collect();
            // Nothing is nothing in any unit.
            let is_zero = |v: &Value| v.numbers.iter().all(|n| *n == 0.0);
            if let Some(form) = all.iter().find(|v| !is_zero(v)).map(|v| v.form.clone()) {
                for value in all.iter_mut().filter(|v| is_zero(v)) {
                    if without_units(&value.form) == without_units(&form) {
                        value.form.clone_from(&form);
                    }
                }
            }
            all
        }
    }
}

/// The form of lengths and shares, whatever they are counted in.
fn without_units(form: &str) -> String {
    let mut out = String::new();
    let mut parts = form.split(HOLE);
    out.extend(parts.next());
    for part in parts {
        out.push(HOLE);
        let unit = |c: char| c.is_ascii_alphabetic() || c == '%';
        out.push_str(part.trim_start_matches(unit));
    }
    out
}

/// `rgb(1, 2, 3)` as `rgba(1, 2, 3, 1)`.
fn with_alpha(text: &str) -> String {
    let mut parts = text.split("rgb(");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match part.split_once(')') {
            Some((numbers, rest)) => out.push_str(&format!("rgba({numbers}, 1){rest}")),
            None => out.push_str(&format!("rgb({part}")),
        }
    }
    out
}

/// `matrix(1, 0, 0, 1, 0, 12)` is `translateY(12px)`.
fn transforms(values: &[&str]) -> Vec<Value> {
    let parsed: Vec<Option<[f64; 4]>> = values.iter().map(|v| upright(v)).collect();
    let Some(all) = parsed.into_iter().collect::<Option<Vec<_>>>() else {
        let flat = values.iter().map(|v| match *v {
            "none" => Value::parse("matrix(1, 0, 0, 1, 0, 0)"),
            v => Value::parse(v),
        });
        return flat.collect();
    };
    let any = |i: usize, rest: f64| all.iter().any(|m| (m[i] - rest).abs() > 1e-4);
    let (x, y) = (any(0, 0.0), any(1, 0.0));
    let (wide, high) = (any(2, 1.0), any(3, 1.0));
    let even = all.iter().all(|m| (m[2] - m[3]).abs() < 1e-4);
    let mut form = Vec::new();
    let mut which: Vec<usize> = Vec::new();
    match (x, y) {
        (true, true) => (form.push("translate(#px, #px)"), which.extend([0, 1])),
        (true, false) => (form.push("translateX(#px)"), which.push(0)),
        (false, true) => (form.push("translateY(#px)"), which.push(1)),
        _ => ((), ()),
    };
    match (wide, high) {
        (true, true) if even => (form.push("scale(#)"), which.push(2)),
        (true, true) => (form.push("scale(#, #)"), which.extend([2, 3])),
        (true, false) => (form.push("scaleX(#)"), which.push(2)),
        (false, true) => (form.push("scaleY(#)"), which.push(3)),
        _ => ((), ()),
    };
    if form.is_empty() {
        form.push("none");
    }
    let form = form.join(" ").replace('#', &HOLE.to_string());
    let value = |m: &[f64; 4]| Value {
        form: form.clone(),
        numbers: which.iter().map(|i| m[*i]).collect(),
    };
    all.iter().map(value).collect()
}

/// How far a matrix moves and how much it scales, if it does nothing else.
fn upright(value: &str) -> Option<[f64; 4]> {
    if value == "none" {
        return Some([0.0, 0.0, 1.0, 1.0]);
    }
    let value = Value::parse(value);
    match value.numbers.as_slice() {
        &[a, 0.0, 0.0, d, x, y] if value.form.starts_with("matrix(") => Some([x, y, a, d]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(property: &str, values: &[&str]) -> Vec<String> {
        alike(property, values).iter().map(Value::text).collect()
    }

    #[test]
    fn a_matrix_is_written_as_what_it_does() {
        let moved = ["matrix(1, 0, 0, 1, 0, 12)", "none"];
        assert_eq!(
            texts("transform", &moved),
            ["translateY(12px)", "translateY(0px)"]
        );
        let grown = ["matrix(0.04, 0, 0, 0.07, 0, 0)", "none"];
        assert_eq!(
            texts("transform", &grown),
            ["scale(0.04, 0.07)", "scale(1, 1)"]
        );
        let turned = ["matrix(0, 1, -1, 0, 0, 0)", "none"];
        assert_eq!(texts("transform", &turned)[1], "matrix(1, 0, 0, 1, 0, 0)");
        assert_eq!(texts("transform", &["none", "none"]), ["none", "none"]);
    }

    #[test]
    fn values_of_a_property_get_one_form() {
        assert_eq!(
            texts("translate", &["0px 12px", "none"]),
            ["0px 12px", "0px 0px"]
        );
        assert_eq!(
            texts("background-color", &["rgba(0, 0, 0, 0)", "rgb(17, 17, 17)"]),
            ["rgba(0, 0, 0, 0)", "rgba(17, 17, 17, 1)"]
        );
        assert_eq!(colours("rgba(17, 17, 17, 1)"), "#111111");
        assert_eq!(texts("width", &["0px", "0.5%", "100%"])[0], "0%");
        assert_eq!(texts("scale", &["0.5", "none"]), ["0.5", "1"]);
        let path = Value::parse("path(\"M 0 272 C 1e-05 -3.25149 .5 8\")");
        assert_eq!(path.numbers, [0.0, 272.0, 1e-5, -3.25149, 0.5, 8.0]);
        assert_eq!(path.text(), "path(\"M 0 272 C 0 -3.251 0.5 8\")");
        assert_eq!(Value::parse("var(--gap-2)").numbers, [0.0; 0]);
    }
}
