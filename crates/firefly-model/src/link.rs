#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub ctrl: [u8; 4],
    pub command: String,
    pub name: String,
    pub props: u32,
    pub extra: u8,
    pub params: Vec<FieldParam>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldParam {
    pub kind: ParamKind,
    pub name: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Integer,
    String,
    Boolean,
}

pub const HYPERLINK: [u8; 4] = *b"%hlk";
pub const BOOKMARK: [u8; 4] = *b"bokm";
pub const CLICK_HERE: [u8; 4] = *b"%clk";

pub const LINK_WEB: u32 = 1;
pub const LINK_MAIL: u32 = 2;

const FIELD_TYPES: [([u8; 4], &str); 10] = [
    (*b"%hlk", "HYPERLINK"),
    (*b"%dte", "DATE"),
    (*b"%pat", "PATH"),
    (*b"%xrf", "CROSSREF"),
    (*b"%clk", "CLICK_HERE"),
    (*b"%ddt", "DOC_DATE"),
    (*b"%usr", "USER_INFO"),
    (*b"%fmu", "FORMULA"),
    (*b"%smr", "SUMMARY"),
    (*b"%mmg", "MAILMERGE"),
];

pub fn field_type(ctrl: [u8; 4]) -> Option<&'static str> {
    FIELD_TYPES.iter().find(|(c, _)| *c == ctrl).map(|(_, n)| *n)
}

pub fn field_ctrl(name: &str) -> Option<[u8; 4]> {
    FIELD_TYPES.iter().find(|(_, n)| *n == name).map(|(c, _)| *c)
}
pub fn fixed_props(ctrl: [u8; 4]) -> u32 {
    match &ctrl {
        b"%hlk" => 0x2800,
        b"%xrf" => 0x2,
        _ => 0,
    }
}

impl Field {
    pub fn new(ctrl: [u8; 4], command: &str) -> Self {
        let (props, extra) = match &ctrl {
            b"%hlk" => (0xA800, 0),
            b"%clk" => (1, 9),
            b"%xrf" => (2, 0),
            b"%dte" | b"%ddt" | b"%pat" | b"%usr" | b"%fmu" => (0, 8),
            _ => (0, 0),
        };
        Field { ctrl, command: command.into(), name: String::new(), props, extra, params: Vec::new() }
    }

    pub fn hyperlink(target: &str, kind: u32) -> Self {
        let mut command = String::with_capacity(target.len() + 8);
        for c in target.chars() {
            if matches!(c, '\\' | ':' | '?' | ';') {
                command.push('\\');
            }
            command.push(c);
        }
        command.push_str(&format!(";{kind};0;0;"));
        Field::new(HYPERLINK, &command)
    }

    pub fn bookmark(name: &str) -> Self {
        Field { name: name.into(), ..Field::new(BOOKMARK, "") }
    }

    pub fn is_hyperlink(&self) -> bool {
        self.ctrl == HYPERLINK
    }

    pub fn editable(&self) -> bool {
        self.props & 1 != 0
    }

    pub fn dirty(&self) -> bool {
        self.props & 0x8000 != 0
    }

    pub fn props_from(ctrl: [u8; 4], editable: bool, dirty: bool) -> u32 {
        u32::from(editable) | u32::from(dirty) << 15 | fixed_props(ctrl)
    }

    pub fn command_set(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        let Some(i) = self.command.find(":set:") else { return out };
        let rest = &self.command[i + 5..];
        let Some(colon) = rest.find(':') else { return out };
        let mut s: Vec<char> = rest[colon + 1..].chars().collect();
        s.reverse();
        let take_until = |s: &mut Vec<char>| -> Option<String> {
            let mut w = String::new();
            loop {
                match s.pop()? {
                    ':' => return Some(w),
                    c => w.push(c),
                }
            }
        };
        while let (Some(name), Some(kind), Some(len)) = (take_until(&mut s), take_until(&mut s), take_until(&mut s)) {
            let Ok(n) = len.trim().parse::<usize>() else { break };
            let value: String = (0..n).filter_map(|_| s.pop()).collect();
            out.push((name.trim().to_string(), kind, value));
            if s.last() == Some(&' ') {
                s.pop();
            }
        }
        out
    }
    fn split(&self) -> Option<usize> {
        let mut esc = false;
        for (i, c) in self.command.char_indices() {
            match c {
                _ if esc => esc = false,
                '\\' => esc = true,
                ';' => return Some(i),
                _ => {}
            }
        }
        None
    }

    pub fn target(&self) -> String {
        let end = self.split().unwrap_or(self.command.len());
        let mut out = String::with_capacity(end);
        let mut esc = false;
        for c in self.command[..end].chars() {
            if !esc && c == '\\' {
                esc = true;
                continue;
            }
            esc = false;
            out.push(c);
        }
        out
    }

    pub fn kind(&self) -> u32 {
        let rest = self.split().map_or("", |i| &self.command[i + 1..]);
        rest.split(';').next().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_like_hangul_writes_them() {
        let l = Field::new(HYPERLINK, r"https\://example.org/page\?id=7;1;0;0;");
        assert_eq!(l.target(), "https://example.org/page?id=7");
        assert_eq!(l.kind(), LINK_WEB);
        assert_eq!(Field::hyperlink("https://example.org/page?id=7", LINK_WEB), l);
        let m = Field::hyperlink("mailto:tester@example.com", LINK_MAIL);
        assert_eq!(m.command, r"mailto\:tester@example.com;2;0;0;");
        assert_eq!((m.target().as_str(), m.kind()), ("mailto:tester@example.com", LINK_MAIL));
        let s = Field::hyperlink(r"a;b\c", LINK_WEB);
        assert_eq!(s.target(), r"a;b\c");
        assert_eq!(Field::new(HYPERLINK, "nothing").kind(), 0);
        assert_eq!(l.props, 0xA800);
        assert!(!l.editable() && l.dirty());
        assert_eq!(Field::props_from(HYPERLINK, false, true), 0xA800);
        let c = Field::new(CLICK_HERE, "Clickhere:set:59:Direction:wstring:9:type here HelpState:wstring:8:memo one  ");
        assert_eq!(
            c.command_set(),
            vec![
                ("Direction".into(), "wstring".into(), "type here".into()),
                ("HelpState".into(), "wstring".into(), "memo one".into())
            ]
        );
        assert_eq!(field_type(*b"%dte"), Some("DATE"));
        assert_eq!(field_ctrl("CROSSREF"), Some(*b"%xrf"));
    }
}
