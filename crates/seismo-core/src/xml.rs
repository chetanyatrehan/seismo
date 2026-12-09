//! A small XML reader for the XML that Windows itself writes: event log records and Task
//! Scheduler task definitions. It reads elements, attributes, text, CDATA and the standard
//! entities, and skips the prolog, comments and processing instructions. Namespace
//! prefixes are dropped from names. It is not a validating parser: bad input gives `None`,
//! never a panic.

/// An element with its attributes and children.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Element {
    /// The local name, without a namespace prefix.
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
}

/// Elements nested deeper than this are treated as bad input.
const MAX_DEPTH: usize = 128;

impl Element {
    /// The value of an attribute, by local name.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Child elements with this name.
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter_map(move |n| match n {
            Node::Element(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    /// The first child element with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find_map(|n| match n {
            Node::Element(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    /// Follows a path of child names, for example `["System", "EventID"]`.
    pub fn path(&self, names: &[&str]) -> Option<&Element> {
        names.iter().try_fold(self, |e, n| e.child(n))
    }

    /// The text directly inside this element, trimmed.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            if let Node::Text(t) = n {
                s.push_str(t);
            }
        }
        s.trim().to_string()
    }

    /// Every element below this one with this name, depth first.
    pub fn descendants<'a>(&'a self, name: &'a str) -> Vec<&'a Element> {
        let mut out = Vec::new();
        let mut stack: Vec<&Element> = vec![self];
        while let Some(e) = stack.pop() {
            for n in e.children.iter().rev() {
                if let Node::Element(c) = n {
                    stack.push(c);
                }
            }
            if !std::ptr::eq(e, self) && e.name == name {
                out.push(e);
            }
        }
        out
    }
}

/// Parses a document and returns its root element.
pub fn parse(input: &str) -> Option<Element> {
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let mut rest = input;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after.find("]]>")?;
            stack
                .last_mut()?
                .children
                .push(Node::Text(after[..end].to_string()));
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<?") {
            rest = &after[after.find("?>")? + 2..];
        } else if let Some(after) = rest.strip_prefix("<!") {
            rest = &after[after.find('>')? + 1..];
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>')?;
            let name = local(after[..end].trim());
            let done = stack.pop()?;
            if done.name != name {
                return None;
            }
            rest = &after[end + 1..];
            match stack.last_mut() {
                Some(parent) => parent.children.push(Node::Element(done)),
                None => {
                    if root.is_some() {
                        return None;
                    }
                    root = Some(done);
                }
            }
        } else if let Some(after) = rest.strip_prefix('<') {
            let end = tag_end(after)?;
            let tag = &after[..end];
            rest = &after[end + 1..];
            let (tag, self_closing) = match tag.strip_suffix('/') {
                Some(t) => (t, true),
                None => (tag, false),
            };
            let element = start_tag(tag)?;
            if self_closing {
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Element(element)),
                    None => {
                        if root.is_some() {
                            return None;
                        }
                        root = Some(element);
                    }
                }
            } else {
                if stack.len() >= MAX_DEPTH {
                    return None;
                }
                stack.push(element);
            }
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = &rest[..end];
            match stack.last_mut() {
                Some(e) => e.children.push(Node::Text(decode(text)?)),
                // Only whitespace may sit outside the root element.
                None if text.trim().is_empty() => {}
                None => return None,
            }
            rest = &rest[end..];
        }
    }
    if !stack.is_empty() {
        return None;
    }
    root
}

/// The end of a start tag: the first `>` outside a quoted attribute value.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// The name and attributes of a start tag (without `<` and `>`).
fn start_tag(tag: &str) -> Option<Element> {
    let tag = tag.trim();
    let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
    let name = &tag[..name_end];
    if name.is_empty() {
        return None;
    }
    let mut element = Element {
        name: local(name).to_string(),
        ..Default::default()
    };
    let mut rest = tag[name_end..].trim_start();
    while !rest.is_empty() {
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let quote = after.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let close = after[1..].find(quote)? + 1;
        let value = decode(&after[1..close])?;
        // Namespace declarations are not attributes of the data.
        if key != "xmlns" && !key.starts_with("xmlns:") {
            element.attributes.push((local(key).to_string(), value));
        }
        rest = after[close + 1..].trim_start();
    }
    Some(element)
}

/// `ns:Name` becomes `Name`.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Replaces entity and character references.
fn decode(s: &str) -> Option<String> {
    if !s.contains('&') {
        return Some(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find(';')?;
        let entity = &after[..end];
        let c = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = entity.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    entity.strip_prefix('#')?.parse().ok()?
                };
                char::from_u32(code)?
            }
        };
        out.push(c);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An event as the Windows event log renders it, shortened.
    const EVENT: &str = r#"<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Kernel-Boot' Guid='{15ca44ff-4d7a-4baa-bba5-0998955e531e}'/><EventID>30</EventID><TimeCreated SystemTime='2026-12-09T05:08:41.7241234Z'/></System><EventData><Data Name='ResetEndStart'>0</Data><Data Name='LoadOSImageStart'>2694</Data><Data Name='ExitBootServicesExit'>4072</Data><Data Name='Note'>a &lt;b&gt; &amp; &#x41;&#66;</Data></EventData></Event>"#;

    #[test]
    fn reads_an_event_record() {
        let e = parse(EVENT).unwrap();
        assert_eq!(e.name, "Event");
        assert_eq!(e.path(&["System", "EventID"]).unwrap().text(), "30");
        assert_eq!(
            e.path(&["System", "Provider"]).unwrap().attr("Name"),
            Some("Microsoft-Windows-Kernel-Boot")
        );
        assert_eq!(
            e.path(&["System", "TimeCreated"])
                .unwrap()
                .attr("SystemTime"),
            Some("2026-12-09T05:08:41.7241234Z")
        );
        let data: Vec<(&str, String)> = e
            .child("EventData")
            .unwrap()
            .children_named("Data")
            .map(|d| (d.attr("Name").unwrap(), d.text()))
            .collect();
        assert_eq!(data[2], ("ExitBootServicesExit", "4072".to_string()));
        assert_eq!(data[3].1, "a <b> & AB");
    }

    #[test]
    fn reads_a_task_definition_with_prolog_comments_and_prefixes() {
        let task = r#"<?xml version="1.0" encoding="UTF-16"?>
<!-- a comment -->
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled><Delay>PT60S</Delay></LogonTrigger></Triggers>
  <Actions Context="Author"><Exec><Command>"C:\Program Files\App\app.exe"</Command><Arguments><![CDATA[--x <y>]]></Arguments></Exec></Actions>
  <x:Other xmlns:x="urn:x" x:flag='1'/>
</Task>"#;
        let t = parse(task).unwrap();
        assert!(t.path(&["Triggers", "LogonTrigger"]).is_some());
        assert_eq!(
            t.path(&["Actions", "Exec", "Command"]).unwrap().text(),
            r#""C:\Program Files\App\app.exe""#
        );
        assert_eq!(
            t.path(&["Actions", "Exec", "Arguments"]).unwrap().text(),
            "--x <y>"
        );
        let other = t.child("Other").unwrap();
        assert_eq!(other.attr("flag"), Some("1"));
        assert_eq!(t.descendants("Enabled").len(), 1);
        assert_eq!(t.descendants("Exec")[0].name, "Exec");
    }

    #[test]
    fn bad_input_gives_none() {
        for bad in [
            "",
            "text only",
            "<a>",
            "<a></b>",
            "<a><b></a></b>",
            "<a x=1/>",
            "<a>&bogus;</a>",
            "<a>&#xZZ;</a>",
            "<a/><b/>",
            "<a",
            "<!-- unterminated",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn quotes_may_hold_a_greater_than_sign() {
        let e = parse(r#"<a title="x > y" other='1'/>"#).unwrap();
        assert_eq!(e.attr("title"), Some("x > y"));
    }

    #[test]
    fn deep_nesting_is_refused_not_a_stack_overflow() {
        let deep = format!("{}{}", "<a>".repeat(10_000), "</a>".repeat(10_000));
        assert_eq!(parse(&deep), None);
        let ok = format!("{}{}", "<a>".repeat(50), "</a>".repeat(50));
        assert!(parse(&ok).is_some());
    }

    #[test]
    fn random_input_never_panics() {
        let pieces = [
            "<", ">", "/", "a", "=", "\"", "'", "&", ";", "#", "x", "!", "?", "-", "[", "]", " ",
            "é",
        ];
        let mut seed = 7u64;
        for _ in 0..3_000 {
            let mut s = String::new();
            for _ in 0..(seed % 40) {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                s.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            seed = seed.wrapping_add(11);
            let _ = parse(&s);
        }
    }
}
