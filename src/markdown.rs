//! Read-only projections of an explicitly selected Markdown directory.
//! No OKF frontmatter or workflow files are generated or edited.
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Format {
    #[default]
    Okf,
    Markdown,
}

impl Format {
    // A NUL cannot occur in a real path. Give each projection a different
    // catalog revision, posting list and vector scope, even for one directory.
    pub fn key(self, root: &Path) -> Cow<'_, [u8]> {
        let path = root.as_os_str().as_encoded_bytes();
        match self {
            Self::Okf => Cow::Borrowed(path),
            Self::Markdown => Cow::Owned([b"\0md-v2\0".as_slice(), path].concat()),
        }
    }
    // Skip package trees below the selected root. A caller can still
    // inspect one of these directories explicitly by making it the root.
    pub fn generated(self, name: &std::ffi::OsStr) -> bool {
        self == Self::Markdown && (name == "node_modules" || name == "target")
    }

    pub fn eligible(self, path: &Path) -> bool {
        eligible(path)
            || self == Self::Markdown && path.file_name().is_some_and(|n| n == "index.md")
    }
    pub fn parse<'a>(self, raw: &'a str, name: &str) -> Result<Option<(Meta, &'a str)>> {
        if self == Self::Okf {
            return parse(raw, name);
        }
        let body = body(raw);
        let rows = sections(body);
        let mut headings = rows.iter().map(|&(_, _, s)| s).filter(|s| !s.is_empty());
        let fallback = name
            .rsplit('/')
            .next()
            .unwrap_or(name)
            .trim_end_matches(".md");
        let title = headings
            .next()
            .unwrap_or(fallback)
            .chars()
            .take(180)
            .collect();
        // Do not copy a paragraph, secrets in a header, or examples into the index.
        let description = headings
            .take(24)
            .flat_map(|h| h.chars().chain([' ']))
            .take(512)
            .collect::<String>()
            .trim_end()
            .to_owned();
        Ok(Some((
            Meta {
                kind: "Markdown".into(),
                title,
                description,
                ..Default::default()
            },
            body,
        )))
    }
}

fn body(raw: &str) -> &str {
    let raw = raw.trim_start_matches('\u{feff}');
    let mut lines = raw.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return raw;
    }
    let mut offset = raw.find('\n').map_or(raw.len(), |i| i + 1);
    // Accept a delimited YAML header without interpreting its values. Keep
    // leading Markdown horizontal rules when there is no key/value header.
    let mut fields = false;
    for line in lines {
        offset += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return if fields { &raw[offset..] } else { raw };
        }
        if !fields && !line.trim().is_empty() && !line.trim_start().starts_with('#') {
            if !line.split_once(':').is_some_and(|(k, _)| {
                !k.trim().is_empty() && !k.trim().contains(char::is_whitespace)
            }) {
                return raw;
            }
            fields = true;
        }
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_uses_headings_not_body_or_examples() {
        let input = "\u{feff}---\r\nauthor: name\r\n---\r\n# 검색\r\nprivate\r\n```sh\r\n# fake\r\n```\r\n## Restart\r\n";
        let (m, b) = Format::Markdown.parse(input, "guide.md").unwrap().unwrap();
        assert_eq!(m.title, "검색");
        assert_eq!(m.description, "Restart");
        assert!(b.starts_with("# 검색"));
        assert_eq!(body("---\nPlain prose\n---\n"), "---\nPlain prose\n---\n");
        assert!(Format::Okf.parse(input, "guide.md").unwrap().is_none());
        assert_eq!(
            Format::Markdown
                .parse("plain", "api/limits.md")
                .unwrap()
                .unwrap()
                .0
                .title,
            "limits"
        );
    }
}
