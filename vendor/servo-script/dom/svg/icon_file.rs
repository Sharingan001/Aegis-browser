/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Aegis patch 103: files with icons, for `<use href="icons.svg#name">`.
//!
//! Such a file never becomes a page. It is read with the libraries that also draw the pictures, and
//! what is kept of it is one text without scripts, without addresses of other files and without a
//! style sheet. So nothing in it can run or load anything.

use std::ops::Range;
use std::rc::Rc;

use bytes::Bytes;
use data_url::mime::Mime;
use encoding_rs::UTF_8;
use js::context::JSContext;
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::request::{Destination, RequestBuilder, RequestId, RequestMode};
use net_traits::{FetchMetadata, NetworkError, ResourceFetchTiming};
use roxmltree::{Node, ParsingOptions};
use rustc_hash::FxHashMap;
use servo_url::ServoUrl;
use simplecss::{AttributeOperator, DeclarationTokenizer, PseudoClass, StyleSheet};

use crate::dom::bindings::refcounted::Trusted;
use crate::dom::csp::{GlobalCspReporting, Violation};
use crate::dom::document::Document;
use crate::dom::globalscope::GlobalScope;
use crate::dom::node::NodeTraits;
use crate::dom::performance::performanceresourcetiming::InitiatorType;
use crate::event_loop::document_loader::LoadType;
use crate::fetch::fetch::RequestWithGlobalScope;
use crate::fetch::network_listener::{
    FetchResponseListener, ResourceTimingListener, submit_timing,
};
use crate::mime::MimeExt;

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// The files of a page. `None` is one that is on its way, or that cannot be used.
pub(crate) type IconFiles = FxHashMap<ServoUrl, Option<Rc<IconFile>>>;

/// A file with icons, ready to be put into drawings of the page.
pub(crate) struct IconFile {
    /// Comes before each id, so that the ids of this file are not those of the page.
    prefix: String,
    text: Box<str>,
    /// Where the part with an id is in `text`.
    parts: FxHashMap<Box<str>, Range<usize>>,
    /// Where `text` names the id of another part, in the order of `text`.
    references: Vec<Range<usize>>,
}

impl IconFile {
    fn read(source: &[u8], number: usize) -> Option<Self> {
        let (source, ..) = UTF_8.decode(source);
        let options = ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let file = roxmltree::Document::parse_with_options(&source, options).ok()?;
        let root = file.root_element();
        if !root.has_tag_name((SVG, "svg")) {
            return None;
        }
        let styles: Vec<String> = file
            .descendants()
            .filter(|node| node.has_tag_name((SVG, "style")))
            .map(|node| node.children().filter_map(|child| child.text()).collect())
            .collect();
        let mut sheet = StyleSheet::new();
        for style in &styles {
            sheet.parse_more(style);
        }

        let mut writer = Writer {
            prefix: format!("aegis-file-{number}-"),
            text: String::new(),
            parts: Default::default(),
            references: Vec::new(),
        };
        // Without recursion, because a file can be as deep as it likes.
        let mut open = Vec::new();
        let mut node = root;
        'file: loop {
            if is_drawn(node) {
                open.push(writer.text.len());
                writer.start(node, &sheet);
                if let Some(child) = node.first_child() {
                    node = child;
                    continue;
                }
                writer.end(node, open.pop());
            } else if node.is_text() && node.parent().is_some_and(has_text) {
                writer.escape(node.text().unwrap_or_default());
            }
            loop {
                if node == root {
                    break 'file;
                }
                if let Some(next) = node.next_sibling() {
                    node = next;
                    break;
                }
                let Some(parent) = node.parent() else {
                    break 'file;
                };
                node = parent;
                writer.end(node, open.pop());
            }
        }
        Some(Self {
            prefix: writer.prefix,
            text: writer.text.into(),
            parts: writer.parts,
            references: writer.references,
        })
    }

    /// The address of a part inside of a drawing that has it.
    pub(crate) fn address(&self, id: &str) -> String {
        format!("#{}{}", self.prefix, simple(id))
    }

    /// The parts with these ids, and what they need of the file, as a text for a drawing.
    pub(crate) fn parts(&self, ids: &[String]) -> String {
        let ids: Vec<String> = ids.iter().map(|id| simple(id)).collect();
        let mut waiting: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut ranges: Vec<&Range<usize>> = Vec::new();
        let is_in = |part: &Range<usize>, whole: &Range<usize>| {
            whole.start <= part.start && part.end <= whole.end
        };
        while let Some(id) = waiting.pop() {
            let Some(range) = self.parts.get(id) else {
                continue;
            };
            if ranges.iter().any(|known| is_in(range, known)) {
                continue;
            }
            ranges.retain(|known| !is_in(known, range));
            ranges.push(range);
            let first = self
                .references
                .partition_point(|reference| reference.start < range.start);
            waiting.extend(
                self.references[first..]
                    .iter()
                    .take_while(|reference| reference.end <= range.end)
                    .map(|reference| &self.text[reference.clone()]),
            );
        }
        if ranges.is_empty() {
            return String::new();
        }
        let parts: String = ranges
            .into_iter()
            .map(|range| &self.text[range.clone()])
            .collect();
        format!("<defs xmlns=\"{SVG}\">{parts}</defs>")
    }
}

/// Whether a drawing can show this. The styles are written into the parts themselves.
fn is_drawn(node: Node) -> bool {
    let name = node.tag_name();
    node.is_element() &&
        name.namespace() == Some(SVG) &&
        !matches!(
            name.name(),
            "script" | "style" | "foreignObject" | "metadata" | "title" | "desc"
        )
}

/// An attribute without a namespace. `Node::attribute` also finds `xlink:href` for `href`.
fn plain<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.namespace().is_none() && attribute.name() == name)
        .map(|attribute| attribute.value())
}

fn has_text(node: Node) -> bool {
    matches!(node.tag_name().name(), "text" | "tspan" | "textPath" | "a")
}

fn escaped(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\n' => result.push_str("&#10;"),
            '\r' => result.push_str("&#13;"),
            '\t' => result.push_str("&#9;"),
            _ => result.push(letter),
        }
    }
    result
}

/// An id in letters that mean nothing in an address. The library that draws ends one at a space.
fn simple(id: &str) -> String {
    let mut result = String::with_capacity(id.len());
    for letter in id.chars() {
        match letter {
            '-' | '.' => result.push(letter),
            _ if letter.is_alphanumeric() => result.push(letter),
            _ => result.push_str(&format!("_{:x}_", u32::from(letter))),
        }
    }
    result
}

struct Writer {
    prefix: String,
    text: String,
    parts: FxHashMap<Box<str>, Range<usize>>,
    references: Vec<Range<usize>>,
}

impl Writer {
    fn escape(&mut self, text: &str) {
        self.text.push_str(&escaped(text));
    }

    fn start(&mut self, node: Node, sheet: &StyleSheet) {
        self.text.push('<');
        self.text.push_str(node.tag_name().name());
        for attribute in node.attributes() {
            let (name, value) = (attribute.name(), attribute.value());
            let name = match attribute.namespace() {
                None if matches!(name, "class" | "style") || name.starts_with("on") => continue,
                None => name.to_owned(),
                Some(XLINK) if name == "href" && plain(node, "href").is_none() => "href".to_owned(),
                Some(XML) => format!("xml:{name}"),
                _ => continue,
            };
            let is_address = name == "href";
            // A picture inside the file is fine, another file is not.
            if is_address && !value.starts_with('#') && !value.starts_with("data:") {
                continue;
            }
            self.text.push_str(&format!(" {name}=\""));
            match value.strip_prefix('#') {
                Some(id) if is_address => self.reference(id),
                _ if name == "id" => {
                    self.text.push_str(&self.prefix);
                    self.text.push_str(&simple(value));
                },
                _ if is_address => self.escape(value),
                _ => self.value(value),
            }
            self.text.push('"');
        }
        self.style(node, sheet);
        self.text.push('>');
    }

    fn end(&mut self, node: Node, start: Option<usize>) {
        self.text
            .push_str(&format!("</{}>", node.tag_name().name()));
        if let (Some(start), Some(id)) = (start, plain(node, "id")) {
            let range = start..self.text.len();
            // As in a page, the first part in the file with an id has it. Parts around it end later.
            self.parts
                .entry(simple(id).into())
                .and_modify(|known| {
                    if range.start < known.start {
                        *known = range.clone();
                    }
                })
                .or_insert(range);
        }
    }

    /// Writes what the style sheet of the file and the part itself say. The last one counts, so
    /// what is important comes at the end.
    fn style(&mut self, node: Node, sheet: &StyleSheet) {
        let element = StyledNode(node);
        let rules = sheet
            .rules
            .iter()
            .filter(|rule| rule.selector.matches(&element))
            .flat_map(|rule| rule.declarations.iter().copied());
        let own = DeclarationTokenizer::from(plain(node, "style").unwrap_or_default());
        let (important, others): (Vec<_>, Vec<_>) =
            rules.chain(own).partition(|style| style.important);
        if important.is_empty() && others.is_empty() {
            return;
        }
        self.text.push_str(" style=\"");
        for style in others.into_iter().chain(important) {
            self.escape(style.name);
            self.text.push(':');
            self.value(style.value);
            self.text.push(';');
        }
        self.text.push('"');
    }

    /// Writes a value. `url(#id)` in it gets the prefix.
    fn value(&mut self, mut value: &str) {
        while let Some((before, after)) = value.split_once("url(") {
            self.escape(before);
            self.text.push_str("url(");
            value = after;
            let id = after
                .trim_start()
                .trim_start_matches(['"', '\''])
                .strip_prefix('#');
            if let Some((id, rest)) = id.and_then(|id| id.split_once(')')) {
                self.text.push('#');
                self.reference_id(id.trim_end().trim_end_matches(['"', '\'']));
                self.text.push(')');
                value = rest;
            }
        }
        self.escape(value);
    }

    fn reference(&mut self, id: &str) {
        self.text.push('#');
        self.reference_id(id);
    }

    fn reference_id(&mut self, id: &str) {
        self.text.push_str(&self.prefix);
        let start = self.text.len();
        self.text.push_str(&simple(id));
        self.references.push(start..self.text.len());
    }
}

/// The same as in the library that draws (`usvg`), so an icon looks as in a picture of its own.
struct StyledNode<'a, 'input>(Node<'a, 'input>);

impl simplecss::Element for StyledNode<'_, '_> {
    fn parent_element(&self) -> Option<Self> {
        self.0.parent_element().map(StyledNode)
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        self.0.prev_sibling_element().map(StyledNode)
    }

    fn has_local_name(&self, name: &str) -> bool {
        self.0.tag_name().name() == name
    }

    fn attribute_matches(&self, name: &str, operator: AttributeOperator<'_>) -> bool {
        plain(self.0, name).is_some_and(|value| operator.matches(value))
    }

    fn pseudo_class_matches(&self, class: PseudoClass<'_>) -> bool {
        class == PseudoClass::FirstChild && self.prev_sibling_element().is_none()
    }
}

impl Document {
    /// A file with icons of this page, if it is there. The first question for it loads it, once.
    /// As in other browsers it has to be from the same place as the page.
    pub(crate) fn icon_file(&self, url: &ServoUrl) -> Option<Rc<IconFile>> {
        if let Some(file) = self.icon_files().borrow().get(url) {
            return file.clone();
        }
        if *self.origin().immutable() != url.origin() {
            return None;
        }
        self.icon_files().borrow_mut().insert(url.clone(), None);

        let global = self.owner_global();
        let request = RequestBuilder::new(
            Some(self.webview_id()),
            UrlWithBlobClaim::from_url_without_having_claimed_blob(url.clone()),
            global.get_referrer(),
        )
        .destination(Destination::Image)
        .mode(RequestMode::SameOrigin)
        .with_global_scope(&global);
        let listener = IconFileListener {
            document: Trusted::new(self),
            url: url.clone(),
            number: self.icon_files().borrow().len(),
            source: None,
        };
        self.fetch_blocking(LoadType::Image(url.clone()), request, listener);
        None
    }
}

struct IconFileListener {
    document: Trusted<Document>,
    url: ServoUrl,
    number: usize,
    /// Nothing if the answer is not a drawing.
    source: Option<Vec<u8>>,
}

impl FetchResponseListener for IconFileListener {
    fn process_request_body(&mut self, _: &GlobalScope, _: RequestId) {}

    fn process_response(
        &mut self,
        _: &mut JSContext,
        _: &GlobalScope,
        _: RequestId,
        metadata: Result<FetchMetadata, NetworkError>,
    ) {
        let Ok(metadata) = metadata else { return };
        let metadata = metadata.metadata();
        let is_drawing = metadata.content_type.as_ref().is_some_and(|kind| {
            let kind = Mime::from_ct(kind.clone().into_inner());
            (kind.type_ == "image" && kind.subtype == "svg+xml") ||
                (matches!(&*kind.type_, "text" | "application") && kind.subtype == "xml")
        });
        if metadata.status.is_success() && is_drawing {
            self.source = Some(Vec::new());
        }
    }

    fn process_response_chunk(
        &mut self,
        _: &mut JSContext,
        _: &GlobalScope,
        _: RequestId,
        chunk: Bytes,
    ) {
        if let Some(source) = &mut self.source {
            source.extend_from_slice(&chunk);
        }
    }

    fn process_response_eof(
        mut self,
        cx: &mut JSContext,
        global: &GlobalScope,
        _: RequestId,
        response: Result<(), NetworkError>,
        timing: ResourceFetchTiming,
    ) {
        let document = self.document.root();
        let source = self.source.take().filter(|_| response.is_ok());
        if let Some(file) = source.and_then(|source| IconFile::read(&source, self.number)) {
            document
                .icon_files()
                .borrow_mut()
                .insert(self.url.clone(), Some(Rc::new(file)));
            document.window().redraw_restyled_drawings(cx);
        }
        submit_timing(cx, global, &self, &response, &timing);
        document.finish_load(LoadType::Image(self.url), cx);
    }

    fn process_csp_violations(
        &mut self,
        cx: &mut JSContext,
        global: &GlobalScope,
        _: RequestId,
        violations: Vec<Violation>,
    ) {
        global.report_csp_violations(cx, violations, None, None);
    }
}

impl ResourceTimingListener for IconFileListener {
    fn resource_timing_information(&self) -> (InitiatorType, ServoUrl) {
        (InitiatorType::LocalName("use".into()), self.url.clone())
    }
}
