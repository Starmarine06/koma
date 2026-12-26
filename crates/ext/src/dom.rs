//! HTML parsing and CSS selection, kept in Rust. Scripts hold integer handles.
use ego_tree::{NodeId, iter::Edge};
use scraper::{ElementRef, Html, Selector};
use std::collections::HashMap;

struct Doc {
    html: Html,
    ids: Vec<NodeId>,
    index: HashMap<NodeId, usize>,
}

/// Parsed documents one script run may hold. Parsed trees live in Rust memory, which the JS heap limit does not cover.
pub const MAX_DOCS: usize = 256;
/// Total HTML a script run may parse.
pub const MAX_DOC_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub struct Arena {
    docs: Vec<Doc>,
    bytes: usize,
}

const BLOCKS: &[&str] = &[
    "p",
    "div",
    "br",
    "li",
    "ul",
    "ol",
    "tr",
    "td",
    "th",
    "table",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "section",
    "article",
    "header",
    "footer",
    "blockquote",
    "pre",
    "hr",
    "dt",
    "dd",
    "dl",
];

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Arena {
    pub fn new_doc(&mut self, html: &str) -> Result<usize, String> {
        if self.docs.len() >= MAX_DOCS || self.bytes + html.len() > MAX_DOC_BYTES {
            return Err("this extension has parsed too many pages".into());
        }
        self.bytes += html.len();
        let h = Html::parse_document(html);
        let root = h.root_element().id();
        let mut index = HashMap::new();
        index.insert(root, 0);
        self.docs.push(Doc {
            html: h,
            ids: vec![root],
            index,
        });
        Ok(self.docs.len() - 1)
    }

    fn el(&self, doc: usize, node: usize) -> Result<ElementRef<'_>, String> {
        let d = self.docs.get(doc).ok_or("bad document")?;
        let id = *d.ids.get(node).ok_or("bad node")?;
        d.html
            .tree
            .get(id)
            .and_then(ElementRef::wrap)
            .ok_or_else(|| "not an element".to_string())
    }

    pub fn select(
        &mut self,
        doc: usize,
        node: usize,
        sel: &str,
        first: bool,
    ) -> Result<Vec<usize>, String> {
        let selector = Selector::parse(sel).map_err(|e| format!("bad selector '{sel}': {e}"))?;
        let found: Vec<NodeId> = {
            let el = self.el(doc, node)?;
            let it = el.select(&selector).map(|e| e.id());
            if first {
                it.take(1).collect()
            } else {
                it.collect()
            }
        };
        let d = &mut self.docs[doc];
        Ok(found
            .into_iter()
            .map(|id| {
                *d.index.entry(id).or_insert_with(|| {
                    d.ids.push(id);
                    d.ids.len() - 1
                })
            })
            .collect())
    }

    pub fn attr(&self, doc: usize, node: usize, name: &str) -> Result<String, String> {
        Ok(self
            .el(doc, node)?
            .value()
            .attr(name)
            .unwrap_or("")
            .to_owned())
    }

    pub fn text(&self, doc: usize, node: usize) -> Result<String, String> {
        let el = self.el(doc, node)?;
        let mut out = String::new();
        for edge in el.traverse() {
            match edge {
                Edge::Open(n) => match n.value() {
                    scraper::Node::Text(t) => out.push_str(t),
                    scraper::Node::Element(e) if BLOCKS.contains(&e.name()) => out.push(' '),
                    _ => {}
                },
                Edge::Close(n) => {
                    if let scraper::Node::Element(e) = n.value()
                        && BLOCKS.contains(&e.name())
                    {
                        out.push(' ');
                    }
                }
            }
        }
        Ok(collapse(&out))
    }

    pub fn outer_html(&self, doc: usize, node: usize) -> Result<String, String> {
        Ok(self.el(doc, node)?.html())
    }

    pub fn inner_html(&self, doc: usize, node: usize) -> Result<String, String> {
        Ok(self.el(doc, node)?.inner_html())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_attr_text() {
        let mut a = Arena::default();
        let d = a.new_doc("<div class='a'><p>one</p><p>two <b>x</b>y</p><a href='/u' data-src='s.png'>link</a></div>").unwrap();
        let ps = a.select(d, 0, "p", false).unwrap();
        assert_eq!(ps.len(), 2);
        assert_eq!(a.text(d, ps[0]).unwrap(), "one");
        assert_eq!(a.text(d, ps[1]).unwrap(), "two xy");
        let div = a.select(d, 0, "div.a", true).unwrap()[0];
        assert_eq!(a.text(d, div).unwrap(), "one two xy link");
        let l = a.select(d, div, "a", true).unwrap()[0];
        assert_eq!(a.attr(d, l, "href").unwrap(), "/u");
        assert_eq!(a.attr(d, l, "nope").unwrap(), "");
        assert!(a.select(d, 0, "span", true).unwrap().is_empty());
        assert!(a.select(d, 0, "!!", true).is_err());
        assert!(a.new_doc(&"x".repeat(MAX_DOC_BYTES)).is_err(), "byte budget is per arena");
        // same node returns the same handle
        assert_eq!(a.select(d, 0, "a", true).unwrap()[0], l);
    }
}
