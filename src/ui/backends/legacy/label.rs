//! Safe subset of WeaselUI's swprintf_s(buffer[128], format, label.c_str()).
//! Parse once during style resolution, not on every fullscreen font probe.

const MAX_UNITS: usize = 127;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelFormat {
    source: String,
    literal: String,
    insert_at: Option<usize>,
    left: bool,
    width: usize,
    precision: usize,
}

impl Default for LabelFormat {
    fn default() -> Self {
        Self::parse("%s.").unwrap()
    }
}

impl LabelFormat {
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.contains('\0') || source.encode_utf16().count() > 128 {
            return Err("label_format must contain at most 128 UTF-16 units and no NUL".into());
        }
        let mut chars = source.chars().peekable();
        let mut literal = String::new();
        let mut insert_at = None;
        let mut left = false;
        let mut width = 0;
        let mut precision = MAX_UNITS;
        while let Some(ch) = chars.next() {
            if ch != '%' || chars.next_if_eq(&'%').is_some() {
                literal.push(ch);
                continue;
            }
            if insert_at.replace(literal.len()).is_some() {
                return Err("label_format accepts only one string argument".into());
            }
            left = chars.next_if_eq(&'-').is_some();
            width = number(&mut chars)?;
            if chars.next_if_eq(&'.').is_some() {
                precision = number(&mut chars)?;
            }
            // MSVC wide printf accepts %s, %ls and %ws for a wide string.
            chars.next_if(|c| matches!(c, 'l' | 'w'));
            if chars.next() != Some('s') {
                return Err("label_format expects %s, %ls, %ws or %%".into());
            }
        }
        let available = MAX_UNITS
            .checked_sub(literal.encode_utf16().count())
            .filter(|&n| n >= width)
            .ok_or("label_format exceeds 127 UTF-16 units after padding")?;
        Ok(Self {
            source: source.to_owned(),
            literal,
            insert_at,
            left,
            width,
            precision: precision.min(available),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.source
    }

    pub fn is_empty(&self) -> bool {
        self.literal.is_empty()
            && (self.insert_at.is_none() || (self.width == 0 && self.precision == 0))
    }

    pub(super) fn render(&self, label: &str) -> String {
        let Some(at) = self.insert_at else {
            return self.literal.clone();
        };
        let mut units = 0;
        let mut end = 0;
        for ch in label.chars() {
            if units + ch.len_utf16() > self.precision {
                break;
            }
            units += ch.len_utf16();
            end += ch.len_utf8();
        }
        let padding = self.width.saturating_sub(units);
        let (prefix, suffix) = self.literal.split_at(at);
        let mut result = String::with_capacity(self.literal.len() + end + padding);
        result.push_str(prefix);
        if !self.left {
            result.extend(std::iter::repeat_n(' ', padding));
        }
        result.push_str(&label[..end]);
        if self.left {
            result.extend(std::iter::repeat_n(' ', padding));
        }
        result.push_str(suffix);
        result
    }
}

fn number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<usize, String> {
    let mut n = 0;
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        n = n * 10 + (c as usize - '0' as usize);
        if n > MAX_UNITS {
            return Err("label_format width and precision must be at most 127".into());
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_string_padding_precision_and_escapes_respect_utf16() {
        for (fmt, expected) in [
            ("【%s】", "【😀甲】"),
            ("%%[%4ls]%%", "%[ 😀甲]%"),
            ("%-4.2ws.", "😀  ."),
            ("%.1s.", "."),
            ("%%s", "%s"),
            ("固定", "固定"),
        ] {
            assert_eq!(LabelFormat::parse(fmt).unwrap().render("😀甲"), expected);
        }
        assert!(LabelFormat::parse("%.0s").unwrap().is_empty());
        let long = LabelFormat::parse("[%s]")
            .unwrap()
            .render(&"😀".repeat(128));
        assert_eq!(long, format!("[{}]", "😀".repeat(62)));
    }

    #[test]
    fn invalid_or_unbounded_label_formats_fail_at_load_time() {
        for fmt in [
            "%",
            "%s%s",
            "%d",
            "%n",
            "%*s",
            "%hs",
            "%99999999999999s",
            "%127s.",
            "x\0",
        ] {
            assert!(LabelFormat::parse(fmt).is_err(), "{fmt}");
        }
    }
}
