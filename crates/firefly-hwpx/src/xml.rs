use std::borrow::Cow;
use std::fmt;

#[derive(Debug)]
pub struct XmlError {
    pub pos: usize,
    pub msg: &'static str,
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "XML 오류 ({}바이트): {}", self.pos, self.msg)
    }
}

pub fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

#[derive(Clone, Copy, Debug)]
pub struct Tag<'a> {
    pub name: &'a str,
    attrs: &'a str,
    pub empty: bool,
    pub start: usize,
    pub end: usize,
}

impl<'a> Tag<'a> {
    pub fn local(&self) -> &'a str {
        local(self.name)
    }

    pub fn attrs(&self) -> AttrIter<'a> {
        AttrIter { s: self.attrs }
    }

    pub fn get(&self, key: &str) -> Option<Cow<'a, str>> {
        self.attrs().find(|(k, _)| local(k) == key).map(|(_, v)| unescape(v))
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.trim().parse::<i64>().ok())
    }

    pub fn int_or(&self, key: &str, default: i64) -> i64 {
        self.int(key).unwrap_or(default)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.get(key).is_some_and(|v| v == "1" || v == "true")
    }
}

pub struct AttrIter<'a> {
    s: &'a str,
}

impl<'a> Iterator for AttrIter<'a> {
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let s = self.s.trim_start();
        let eq = s.find('=')?;
        let key = s[..eq].trim_end();
        let rest = s[eq + 1..].trim_start();
        let q = rest.chars().next()?;
        if q != '"' && q != '\'' {
            self.s = "";
            return None;
        }
        let close = rest[1..].find(q)?;
        let val = &rest[1..1 + close];
        self.s = &rest[close + 2..];
        Some((key, val))
    }
}

pub enum Event<'a> {
    Start(Tag<'a>),
    End(&'a str),
    Text(Cow<'a, str>),
    Eof,
}

pub struct Parser<'a> {
    src: &'a str,
    pos: usize,
    pending_end: Option<&'a str>,
}

impl<'a> Parser<'a> {
    pub fn new(src: &'a str) -> Self {
        let pos = if src.starts_with('\u{FEFF}') { 3 } else { 0 };
        Parser { src, pos, pending_end: None }
    }

    pub fn src(&self) -> &'a str {
        self.src
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    fn err(&self, msg: &'static str) -> XmlError {
        XmlError { pos: self.pos, msg }
    }

    fn skip_past(&mut self, pat: &str, msg: &'static str) -> Result<(), XmlError> {
        match self.src[self.pos..].find(pat) {
            Some(i) => {
                self.pos += i + pat.len();
                Ok(())
            }
            None => Err(self.err(msg)),
        }
    }

    pub fn next(&mut self) -> Result<Event<'a>, XmlError> {
        if let Some(name) = self.pending_end.take() {
            return Ok(Event::End(name));
        }
        loop {
            let rest = &self.src[self.pos..];
            if rest.is_empty() {
                return Ok(Event::Eof);
            }
            if !rest.starts_with('<') {
                let n = rest.find('<').unwrap_or(rest.len());
                self.pos += n;
                return Ok(Event::Text(unescape(&rest[..n])));
            }
            if rest.starts_with("<?") {
                self.skip_past("?>", "끝나지 않은 처리 명령")?;
            } else if rest.starts_with("<!--") {
                self.skip_past("-->", "끝나지 않은 주석")?;
            } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
                let n = body.find("]]>").ok_or_else(|| self.err("끝나지 않은 CDATA"))?;
                self.pos += 9 + n + 3;
                return Ok(Event::Text(Cow::Borrowed(&body[..n])));
            } else if rest.starts_with("<!") {
                self.skip_past(">", "끝나지 않은 선언")?;
            } else if let Some(body) = rest.strip_prefix("</") {
                let n = body.find('>').ok_or_else(|| self.err("끝나지 않은 끝 태그"))?;
                self.pos += 2 + n + 1;
                return Ok(Event::End(body[..n].trim_end()));
            } else {
                return self.start_tag();
            }
        }
    }

    fn start_tag(&mut self) -> Result<Event<'a>, XmlError> {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        let mut i = start + 1;
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
            i += 1;
        }
        let name = &self.src[start + 1..i];
        if name.is_empty() {
            return Err(self.err("이름 없는 태그"));
        }
        let attr_start = i;
        let mut quote = 0u8;
        while i < bytes.len() {
            let b = bytes[i];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                break;
            }
            i += 1;
        }
        if i >= bytes.len() {
            return Err(self.err("끝나지 않은 시작 태그"));
        }
        let empty = bytes[i - 1] == b'/';
        let attrs = &self.src[attr_start..if empty { i - 1 } else { i }];
        self.pos = i + 1;
        if empty {
            self.pending_end = Some(name);
        }
        Ok(Event::Start(Tag { name, attrs, empty, start, end: self.pos }))
    }

    pub fn skip(&mut self, tag: &Tag<'a>) -> Result<usize, XmlError> {
        if tag.empty {
            self.pending_end = None;
            return Ok(tag.end);
        }
        let mut depth = 0usize;
        loop {
            match self.next()? {
                Event::Start(_) => depth += 1,
                Event::End(_) if depth == 0 => return Ok(self.pos),
                Event::End(_) => depth -= 1,
                Event::Text(_) => {}
                Event::Eof => return Err(self.err("끝 태그 없이 끝남")),
            }
        }
    }
}

pub fn unescape(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';').filter(|&n| n <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..semi];
        let c = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

pub fn escape_text(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

pub fn escape_attr(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_and_positions() {
        let src = r#"<?xml version="1.0"?><a:r x="1" y='&lt;2'><b/>t&amp;x<![CDATA[<c>]]></a:r>"#;
        let mut p = Parser::new(src);
        let Event::Start(r) = p.next().unwrap() else { panic!() };
        assert_eq!((r.name, r.local(), r.start), ("a:r", "r", 21));
        assert_eq!(r.get("y").as_deref(), Some("<2"));
        assert_eq!(r.int("x"), Some(1));
        let Event::Start(b) = p.next().unwrap() else { panic!() };
        assert!(b.empty);
        assert!(matches!(p.next().unwrap(), Event::End("b")));
        let Event::Text(t) = p.next().unwrap() else { panic!() };
        assert_eq!(t, "t&x");
        let Event::Text(t) = p.next().unwrap() else { panic!() };
        assert_eq!(t, "<c>");
        assert!(matches!(p.next().unwrap(), Event::End("a:r")));
        assert!(matches!(p.next().unwrap(), Event::Eof));
    }

    #[test]
    fn skip_returns_end_of_element() {
        let src = "<p><x><y/><z>q</z></x><w/></p>";
        let mut p = Parser::new(src);
        p.next().unwrap();
        let Event::Start(x) = p.next().unwrap() else { panic!() };
        let end = p.skip(&x).unwrap();
        assert_eq!(&src[x.start..end], "<x><y/><z>q</z></x>");
        let Event::Start(w) = p.next().unwrap() else { panic!() };
        assert_eq!(w.name, "w");
    }

    #[test]
    fn unescape_numeric() {
        assert_eq!(unescape("&#44032;&#xAC01;&bogus; & x"), "가각&bogus; & x");
    }
}
