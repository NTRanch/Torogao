//! The quad-lingual `Text/` corpus model.
//!
//! Each file is a sequence of language blocks: a tag line
//! (`[JP]`, `[ENG]`, `[CN]`, `[KR]`) followed by content lines.
//! The model is *lossless by construction*: [`parse_text`] records
//! the BOM, the line-ending style, and whether the file ends with
//! a final line ending, and [`render_text`] must reproduce the
//! input byte-for-byte. The converter asserts that identity on
//! every one of the 397 files; a file whose shape the model cannot
//! represent (mixed line endings, invalid UTF-8, a bare CR) fails
//! the conversion instead of being normalised silently.

use serde::{Deserialize, Serialize};

use crate::codec::{BundleCodec, Reader, Writer};
use crate::error::{DataError, DataResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEnding {
    CrLf,
    Lf,
}

impl LineEnding {
    fn as_str(self) -> &'static str {
        match self {
            LineEnding::CrLf => "\r\n",
            LineEnding::Lf => "\n",
        }
    }
    fn tag(self) -> u8 {
        match self {
            LineEnding::CrLf => 0,
            LineEnding::Lf => 1,
        }
    }
    fn from_tag(v: u8) -> DataResult<Self> {
        match v {
            0 => Ok(LineEnding::CrLf),
            1 => Ok(LineEnding::Lf),
            other => Err(DataError::InvalidTag {
                what: "line ending",
                value: u64::from(other),
            }),
        }
    }
}

/// One language block: the tag (`JP`/`ENG`/`CN`/`KR`) or `None`
/// for lines before the first tag, then the block's content lines
/// (without line endings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBlock {
    pub lang: Option<String>,
    pub lines: Vec<String>,
}

/// One parsed Text file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextFile {
    /// Path relative to the Text corpus root, `/`-separated.
    pub path: String,
    pub bom: bool,
    pub ending: LineEnding,
    /// Whether the file's last line is terminated.
    pub trailing_ending: bool,
    pub blocks: Vec<TextBlock>,
}

const TAG_PREFIX: &[&str] = &["JP", "ENG", "CN", "KR"];

fn tag_of(line: &str) -> Option<&str> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    if TAG_PREFIX.contains(&inner) {
        Some(inner)
    } else {
        None
    }
}

/// Parse one Text file's bytes into the model.
pub fn parse_text(path: &str, bytes: &[u8]) -> DataResult<TextFile> {
    let (bom, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let text = match std::str::from_utf8(body) {
        Ok(t) => t,
        Err(_) => return Err(DataError::InvalidUtf8 { what: "text file" }),
    };
    // Determine the line-ending style and reject mixtures: the
    // model has one style per file, so a mixture is exactly the
    // shape it cannot represent.
    let has_crlf = text.contains("\r\n");
    let mut ending = LineEnding::Lf;
    if has_crlf {
        ending = LineEnding::CrLf;
        let stripped = text.replace("\r\n", "");
        if stripped.contains('\n') || stripped.contains('\r') {
            return Err(DataError::Validation {
                message: format!("{path}: mixed line endings are not representable"),
            });
        }
    } else if text.contains('\r') {
        return Err(DataError::Validation {
            message: format!("{path}: bare CR line endings are not representable"),
        });
    }
    let sep = ending.as_str();
    let trailing_ending = !text.is_empty() && text.ends_with(sep);
    let mut lines: Vec<&str> = text.split(sep).collect();
    if trailing_ending {
        lines.pop(); // the empty segment after the final ending
    }
    if text.is_empty() {
        lines.clear();
    }
    let mut blocks: Vec<TextBlock> = Vec::new();
    for line in lines {
        if let Some(tag) = tag_of(line) {
            blocks.push(TextBlock {
                lang: Some(tag.to_owned()),
                lines: Vec::new(),
            });
        } else {
            match blocks.last_mut() {
                Some(b) => b.lines.push(line.to_owned()),
                None => blocks.push(TextBlock {
                    lang: None,
                    lines: vec![line.to_owned()],
                }),
            }
        }
    }
    Ok(TextFile {
        path: path.to_owned(),
        bom,
        ending,
        trailing_ending,
        blocks,
    })
}

/// Render a parsed file back to bytes. For any input
/// [`parse_text`] accepted, `render_text(parse_text(b)) == b`.
pub fn render_text(f: &TextFile) -> Vec<u8> {
    let sep = f.ending.as_str();
    let mut lines: Vec<String> = Vec::new();
    for b in &f.blocks {
        if let Some(tag) = &b.lang {
            lines.push(format!("[{tag}]"));
        }
        lines.extend(b.lines.iter().cloned());
    }
    let mut out = String::new();
    if f.bom {
        out.push('\u{FEFF}');
    }
    out.push_str(&lines.join(sep));
    if f.trailing_ending && !lines.is_empty() {
        out.push_str(sep);
    }
    out.into_bytes()
}

impl BundleCodec for TextFile {
    fn encode(&self, w: &mut Writer) {
        self.path.encode(w);
        w.boolean(self.bom);
        w.u8(self.ending.tag());
        w.boolean(self.trailing_ending);
        self.blocks.encode(w);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok(Self {
            path: String::decode(r)?,
            bom: r.boolean()?,
            ending: LineEnding::from_tag(r.u8()?)?,
            trailing_ending: r.boolean()?,
            blocks: Vec::<TextBlock>::decode(r)?,
        })
    }
}

impl BundleCodec for TextBlock {
    fn encode(&self, w: &mut Writer) {
        self.lang.encode(w);
        self.lines.encode(w);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok(Self {
            lang: Option::<String>::decode(r)?,
            lines: Vec::<String>::decode(r)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_bom_roundtrip_is_byte_identical() {
        let raw = "\u{FEFF}[JP]\r\nあいう\r\n\r\n[ENG]\r\nAt last.\r\n".as_bytes();
        let f = parse_text("ED/test.txt", raw).unwrap();
        assert!(f.bom);
        assert_eq!(f.ending, LineEnding::CrLf);
        assert!(f.trailing_ending);
        assert_eq!(f.blocks.len(), 2);
        assert_eq!(f.blocks[0].lines, vec!["あいう".to_string(), String::new()]);
        assert_eq!(render_text(&f), raw);
    }

    #[test]
    fn preamble_and_no_trailing_newline() {
        let raw = b"note\n[JP]\ntext";
        let f = parse_text("x.txt", raw).unwrap();
        assert_eq!(f.blocks.len(), 2);
        assert_eq!(f.blocks[0].lang, None);
        assert!(!f.trailing_ending);
        assert_eq!(render_text(&f), raw);
    }

    #[test]
    fn mixed_endings_are_rejected() {
        let raw = b"[JP]\r\nline\n";
        assert!(parse_text("x.txt", raw).is_err());
    }

    #[test]
    fn codec_roundtrip() {
        let raw = "\u{FEFF}[JP]\r\nあ\r\n[ENG]\r\nA\r\n".as_bytes();
        let f = parse_text("ED/test.txt", raw).unwrap();
        let mut w = Writer::new();
        f.encode(&mut w);
        let bytes = w.finish().unwrap();
        let mut r = Reader::new(&bytes, "text file");
        let back = TextFile::decode(&mut r).unwrap();
        r.finish().unwrap();
        assert_eq!(f, back);
    }
}
