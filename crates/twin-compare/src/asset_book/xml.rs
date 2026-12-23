//! Small bounded XML trees. Reject active structures even within ancillary
//! properties, which are never consulted for cell values or identities.
use ::xml::reader::{ParserConfig2, XmlEvent};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

pub(super) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(super) const RID: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct Node {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    pub fn attr(&self, name: &str) -> Result<&str> {
        self.get(name).context("missing workbook attribute")
    }
    pub fn get(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }
    pub fn child(&self, name: &str) -> Result<&Node> {
        let mut found = self.children.iter().filter(|c| c.name == name);
        let only = found.next().context("missing workbook element")?;
        ensure!(found.next().is_none(), "duplicate workbook element");
        Ok(only)
    }
    pub fn attributes(&self, allowed: &[&str]) -> Result<()> {
        ensure!(
            self.attrs.keys().all(|k| allowed.contains(&k.as_str())),
            "unexpected workbook attribute"
        );
        Ok(())
    }
    pub fn elements(&self, allowed: &[&str]) -> Result<()> {
        ensure!(
            self.children
                .iter()
                .all(|c| allowed.contains(&c.name.as_str())),
            "unexpected workbook element"
        );
        Ok(())
    }
}

pub(super) fn parse(bytes: &[u8], root: &str, ns: &str) -> Result<Node> {
    let raw = std::str::from_utf8(bytes)?;
    ensure!(
        !raw.contains("<!") && !raw.contains('\0'),
        "unsupported XML declaration"
    );
    let reader = ParserConfig2::new()
        .allow_multiple_root_elements(false)
        .max_attributes(24)
        .max_attribute_length(512)
        .max_name_length(96)
        .max_data_length(1024)
        .max_entity_expansion_depth(2)
        .max_entity_expansion_length(1024)
        .whitespace_to_characters(true)
        .create_reader(bytes);
    let mut stack = vec![Node::default()];
    let mut nodes = 0;
    let properties = matches!(root, "coreProperties" | "Properties" | "theme");
    for event in reader {
        match event.context("invalid workbook XML")? {
            XmlEvent::StartDocument { encoding, .. } => {
                ensure!(encoding.eq_ignore_ascii_case("utf-8"), "expected UTF-8 XML")
            }
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                nodes += 1;
                ensure!(
                    nodes <= 3072 && stack.len() <= 16,
                    "workbook XML structure limit"
                );
                ensure!(
                    (root == "coreProperties" && stack.len() > 1)
                        || name.namespace.as_deref() == Some(ns),
                    "unexpected workbook namespace"
                );
                ensure!(
                    !matches!(
                        name.local_name.as_str(),
                        "f" | "formula"
                            | "formula1"
                            | "formula2"
                            | "definedName"
                            | "externalReference"
                            | "externalLink"
                            | "hyperlink"
                            | "oleObject"
                            | "ddeLink"
                    ),
                    "active workbook content refused"
                );
                let mut node = Node {
                    name: name.local_name,
                    ..Node::default()
                };
                for a in attributes {
                    let key = match (a.name.namespace.as_deref(), a.name.local_name.as_str()) {
                        (None, k) if k != "TargetMode" => k,
                        (Some(RID), "id") if node.name == "sheet" => "r:id",
                        (Some("http://www.w3.org/XML/1998/namespace"), "space")
                            if node.name == "t" =>
                        {
                            "xml:space"
                        }
                        (Some("http://www.w3.org/2001/XMLSchema-instance"), "type")
                            if root == "coreProperties" =>
                        {
                            "xsi:type"
                        }
                        _ => bail!("unsupported workbook attribute or relationship"),
                    };
                    ensure!(
                        node.attrs.insert(key.into(), a.value).is_none(),
                        "duplicate XML attribute"
                    );
                }
                stack.push(node);
            }
            XmlEvent::EndElement { .. } => {
                let node = stack.pop().context("unexpected closing element")?;
                stack
                    .last_mut()
                    .context("missing XML parent")?
                    .children
                    .push(node);
            }
            XmlEvent::Characters(text) => {
                let node = stack.last_mut().context("missing XML element")?;
                if matches!(node.name.as_str(), "t" | "v") {
                    ensure!(node.text.len() + text.len() <= 64, "oversized cell");
                    node.text.push_str(&text);
                } else {
                    ensure!(
                        properties || text.trim().is_empty(),
                        "unexpected workbook text"
                    );
                }
            }
            XmlEvent::EndDocument => {}
            _ => bail!("unsupported XML content"),
        }
    }
    ensure!(
        stack.len() == 1 && stack[0].children.len() == 1,
        "invalid XML document"
    );
    let doc = stack[0].children.pop().context("missing XML document")?;
    ensure!(doc.name == root, "unexpected workbook root");
    Ok(doc)
}
