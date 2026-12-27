/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::rc::Rc;

use atomic_refcell::AtomicRefCell;
use base64::Engine as _;
use cssparser::Parser;
use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix, local_name, ns};
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use layout_api::SVGElementData;
use net_traits::image_cache::{PendingImageId, RasterizationResult};
use servo_url::ServoUrl;
use style::attr::{AttrValue, parse_double};
use style::color::AbsoluteColor;
use style::parser::ParserContext;
use style::properties::{
    ComputedValues, LonghandId, PropertyDeclarationBlock, PropertyDeclarationId,
};
use style::servo_arc::Arc as ServoArc;
use style::str::char_is_whitespace;
use style::stylesheets::Origin;
use style::values::computed::{Display, SVGPaint};
use style::values::generics::svg::SVGPaintKind;
use style::values::specified::LengthPercentage;
use style_traits::{ParsingMode, ToCss};
use uuid::Uuid;
use webrender_api::units::DeviceIntSize;
use xml5ever::serialize::TraversalScope;

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::NodeBinding::NodeMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, LayoutDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::console::Console;
use crate::dom::document::Document;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, Element};
use crate::dom::iterators::ShadowIncluding;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::node::{
    ChildrenMutation, CloneChildrenFlag, Node, NodeDamage, NodeTraits, UnbindContext,
};
use crate::dom::svg::svggraphicselement::SVGGraphicsElement;

/// Aegis patch 24: what a drawing takes from the styles of the page. The last value is the usual
/// one of a style that parts do not inherit.
const PAGE_STYLES: [(&str, LonghandId, Option<&str>); 15] = [
    ("color", LonghandId::Color, None),
    ("fill", LonghandId::Fill, None),
    ("fill-opacity", LonghandId::FillOpacity, None),
    ("fill-rule", LonghandId::FillRule, None),
    ("stroke", LonghandId::Stroke, None),
    ("stroke-width", LonghandId::StrokeWidth, None),
    ("stroke-opacity", LonghandId::StrokeOpacity, None),
    ("stroke-linecap", LonghandId::StrokeLinecap, None),
    ("stroke-linejoin", LonghandId::StrokeLinejoin, None),
    ("stroke-miterlimit", LonghandId::StrokeMiterlimit, None),
    ("stroke-dasharray", LonghandId::StrokeDasharray, None),
    ("stroke-dashoffset", LonghandId::StrokeDashoffset, None),
    ("visibility", LonghandId::Visibility, None),
    ("opacity", LonghandId::Opacity, Some("1")),
    ("display", LonghandId::Display, Some("inline")),
];

/// Aegis patch 24: a style of the page as the library that draws SVG can read it, so without
/// `currentColor`, variables, or kinds of colors that it does not know.
fn page_style(style: &ComputedValues, id: LonghandId) -> String {
    let current = style.get_inherited_text().color;
    let color = |color: AbsoluteColor| color.into_srgb_legacy().to_css_string();
    let paint = |paint: &SVGPaint| match &paint.kind {
        SVGPaintKind::Color(paint) => color(paint.resolve_to_absolute(&current)),
        SVGPaintKind::PaintServer(url) => url
            .url()
            .and_then(|url| url.fragment())
            .map_or("none".to_owned(), |id| format!("url(#{id})")),
        _ => "none".to_owned(),
    };
    match id {
        LonghandId::Color => color(current),
        LonghandId::Fill => paint(&style.get_inherited_svg().fill),
        LonghandId::Stroke => paint(&style.get_inherited_svg().stroke),
        LonghandId::Display if style.get_box().display != Display::None => "inline".to_owned(),
        _ => style.computed_value_to_string(PropertyDeclarationId::Longhand(id)),
    }
}

/// Aegis patch 24: the styles of all parts of a drawing, in the order of the tree. What the page
/// does not show has none.
type PartStyles = Vec<Option<ServoArc<ComputedValues>>>;

#[dom_struct]
pub(crate) struct SVGSVGElement {
    svggraphicselement: SVGGraphicsElement,
    #[no_trace]
    uuid: Uuid,
    viewbox_ratio: Cell<Option<f32>>,
    // The XML source of subtree rooted at this SVG element, serialized into
    // a base64 encoded `data:` url. This is cached to avoid recomputation
    // on each layout and must be invalidated when the subtree changes.
    #[no_trace]
    cached_serialized_data_url: AtomicRefCell<Option<Result<ServoUrl, ()>>>,
    /// Aegis patch 24: the picture with new colors, until it is ready to be shown.
    #[no_trace]
    next_picture: AtomicRefCell<Option<(PendingImageId, ServoUrl)>>,
    /// Aegis patch 24: the size in which the layout last asked for a picture.
    #[no_trace]
    picture_size: Cell<Option<DeviceIntSize>>,
    /// Aegis patch 24: the styles that the newest picture was made with.
    #[no_trace]
    #[ignore_malloc_size_of = "Shared with the parts of the drawing"]
    drawn_styles: AtomicRefCell<PartStyles>,
}

impl SVGSVGElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> SVGSVGElement {
        SVGSVGElement {
            svggraphicselement: SVGGraphicsElement::new_inherited(local_name, prefix, document),
            uuid: Uuid::new_v4(),
            viewbox_ratio: Default::default(),
            cached_serialized_data_url: Default::default(),
            next_picture: Default::default(),
            picture_size: Default::default(),
            drawn_styles: Default::default(),
        }
    }

    #[cfg_attr(crown, allow(crown::unrooted_must_root))]
    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<SVGSVGElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(SVGSVGElement::new_inherited(local_name, prefix, document)),
            document,
            proto,
        )
    }

    pub(crate) fn serialize_and_cache_subtree(&self, cx: &mut js::context::JSContext) {
        // shortcut: a drawing that a script moves to another window keeps its colors there until
        // something in it changes. Watch it again there if a site does that.
        if self.drawn_styles.borrow().is_empty() {
            self.owner_window().watch_drawing(self);
        }
        let url = self.serialize_subtree(cx);
        *self.cached_serialized_data_url.borrow_mut() = Some(url);
    }

    /// Aegis patch 24: this was a part of `serialize_and_cache_subtree`.
    fn serialize_subtree(&self, cx: &mut js::context::JSContext) -> Result<ServoUrl, ()> {
        let styles = self.part_styles(cx.no_gc());
        *self.drawn_styles.borrow_mut() = styles.clone();

        let document_fragment = self.owner_document().CreateDocumentFragment(cx);
        let cloned_node = Node::clone(
            cx,
            self.upcast(),
            None,
            CloneChildrenFlag::CloneChildren,
            None,
        );
        if document_fragment
            .upcast::<Node>()
            .AppendChild(cx, &cloned_node)
            .is_err()
        {
            error!("Unable to clone SVG tree");
            return Err(());
        }

        self.write_page_styles(cx, &cloned_node, &styles);
        self.process_use_elements(cx, &cloned_node);

        let xml_source: String = cloned_node
            .xml_serialize(TraversalScope::IncludeNode)
            .map_err(|_| ())?
            .into();
        let base64_encoded_source = base64::engine::general_purpose::STANDARD.encode(xml_source);
        // The id makes the address different from that of an equal drawing. They would share one
        // picture, which is deleted for all of them when one changes or leaves the page.
        let data_url = format!(
            "data:image/svg+xml;base64,{base64_encoded_source}#{}",
            self.uuid
        );
        ServoUrl::parse(&data_url)
            .map_err(|error| error!("Unable to parse serialized SVG data url: {error}"))
    }

    /// Aegis patch 24.
    fn part_styles(&self, no_gc: &NoGC) -> PartStyles {
        self.upcast::<Node>()
            .traverse_preorder_unrooted(no_gc, ShadowIncluding::No)
            .filter_map(|node| node.downcast::<Element>().map(Element::style_without_reflow))
            .collect()
    }

    /// Aegis patch 24: the library that draws the picture knows only what is in the drawing. This
    /// writes into the copy of it what its parts get from the page. A part that only inherits gets
    /// nothing, so that a `<style>` in the drawing, which only that library reads, still counts.
    fn write_page_styles(&self, cx: &mut JSContext, copy: &Node, styles: &PartStyles) {
        let lock = self.owner_document().style_shared_author_lock().clone();
        let elements = |root: &Node| {
            root.traverse_preorder(ShadowIncluding::No)
                .filter_map(DomRoot::downcast::<Element>)
        };
        let parts = elements(self.upcast()).zip(elements(copy)).zip(styles);
        for ((part, copy), style) in parts {
            let Some(style) = style else { continue };
            let is_root = &*part == self.upcast::<Element>();
            let parent = part
                .upcast::<Node>()
                .GetParentElement()
                .filter(|_| !is_root)
                .and_then(|parent| parent.style_without_reflow());
            let mut more_style = String::new();
            for (name, id, usual) in PAGE_STYLES {
                // These work on the whole box of the drawing, which the engine draws itself.
                if is_root && (usual.is_some() || id == LonghandId::Visibility) {
                    continue;
                }
                let name = LocalName::from(name);
                let in_style = part.style_attribute().borrow().as_ref().is_some_and(|block| {
                    block
                        .read_with(&lock.read())
                        .contains(PropertyDeclarationId::Longhand(id))
                });
                let is_own = in_style || part.has_attribute(&name);
                let value = page_style(style, id);
                let is_usual = match usual {
                    Some(usual) => value == usual,
                    None => parent
                        .as_ref()
                        .is_some_and(|parent| value == page_style(parent, id)),
                };
                // An address in the drawing is already written as the library needs it.
                if (is_usual && !is_own) || (is_own && value.starts_with("url(")) {
                    continue;
                }
                if in_style {
                    more_style.push_str(&format!(";{name}:{value}"));
                } else {
                    copy.set_attribute(cx, &name, AttrValue::String(value));
                }
            }
            if !more_style.is_empty() {
                let style = part.get_string_attribute(&local_name!("style"));
                // As a declaration, because the rules of the page for `style` as text (CSP) would
                // refuse and report it.
                let value = AttrValue::Declaration {
                    block: ServoArc::new(lock.wrap(PropertyDeclarationBlock::new())),
                    lock: lock.clone(),
                    serialization: (String::from(style) + &more_style).into(),
                };
                copy.set_attribute(cx, &local_name!("style"), value);
            }
        }
    }

    /// Aegis patch 24: whether the page now gives this drawing other styles than its picture has.
    pub(crate) fn is_restyled(&self, no_gc: &NoGC) -> bool {
        if self.cached_serialized_data_url.borrow().is_none() ||
            self.next_picture.borrow().is_some()
        {
            return false;
        }
        let styles = self.part_styles(no_gc);
        // The page does not show it now.
        if styles.first().is_none_or(Option::is_none) {
            return false;
        }
        let is_restyled = {
            let drawn = self.drawn_styles.borrow();
            drawn.len() != styles.len() ||
                drawn.iter().zip(&styles).any(|styles| match styles {
                    (Some(old), Some(new)) => {
                        !ServoArc::ptr_eq(old, new) &&
                            PAGE_STYLES
                                .iter()
                                .any(|(_, id, _)| page_style(old, *id) != page_style(new, *id))
                    },
                    (old, new) => old.is_some() != new.is_some(),
                })
        };
        if !is_restyled {
            *self.drawn_styles.borrow_mut() = styles;
        }
        is_restyled
    }

    /// Aegis patch 24: makes a picture with the new styles. The old one stays until it is ready,
    /// or the drawing would blink.
    pub(crate) fn redraw(&self, cx: &mut JSContext) {
        let Ok(url) = self.serialize_subtree(cx) else {
            return;
        };
        if self.cached_serialized_data_url.borrow().as_ref() != Some(&Ok(url.clone())) {
            match self.owner_window().load_drawing(self, &url) {
                Some(id) => *self.next_picture.borrow_mut() = Some((id, url)),
                // An earlier picture with these colors is still known, but may not be complete.
                None => self
                    .invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc()),
            }
        }
    }

    /// Aegis patch 24.
    pub(crate) fn set_picture_size(&self, size: DeviceIntSize) {
        self.picture_size.set(Some(size));
    }

    /// Aegis patch 24: the new picture is loaded. It is drawn before it takes the old one's place.
    pub(crate) fn draw_next(&self, no_gc: &NoGC, id: PendingImageId) {
        if !self.is_next(id) {
            return;
        }
        let window = self.owner_window();
        match self.picture_size.get() {
            Some(size)
                if matches!(
                    window
                        .image_cache()
                        .rasterize_vector_image(id, size, Some(self.uuid)),
                    RasterizationResult::PendingRasterization
                ) =>
            {
                window.wait_for_rasterization(self.upcast(), id, size)
            },
            _ => self.show_next(no_gc, id),
        }
    }

    /// Aegis patch 24: the new picture is drawn.
    pub(crate) fn show_next(&self, no_gc: &NoGC, id: PendingImageId) {
        if self.is_next(id) {
            self.forget_cached_url();
            *self.cached_serialized_data_url.borrow_mut() =
                self.next_picture.borrow_mut().take().map(|(_, url)| Ok(url));
            self.upcast::<Node>().dirty(no_gc, NodeDamage::Other);
        }
    }

    fn is_next(&self, id: PendingImageId) -> bool {
        self.next_picture
            .borrow()
            .as_ref()
            .is_some_and(|(next, _)| *next == id)
    }

    fn process_use_elements(&self, cx: &mut JSContext, root_node: &Node) {
        for node in root_node.traverse_preorder(ShadowIncluding::No) {
            if let Some(element) = node.downcast::<Element>() &&
                element.local_name() == &local_name!("use")
            {
                self.process_single_use_element(cx, element, root_node)
            }
        }
    }

    fn process_single_use_element(
        &self,
        cx: &mut JSContext,
        use_element: &Element,
        root_node: &Node,
    ) {
        let href = use_element.get_string_attribute(&local_name!("href"));
        let Some(id_string) = href.str().strip_prefix("#").map(DOMString::from) else {
            return;
        };

        let document = self.upcast::<Node>().owner_doc();
        let Some(referenced_element) = document.GetElementById(cx, id_string) else {
            return;
        };
        let referenced_node = referenced_element.upcast::<Node>();

        // Don't use this node if it doesn't have an `<svg>` ancestor.
        if !referenced_node
            .inclusive_ancestors_unrooted(cx.no_gc(), ShadowIncluding::No)
            .any(|ancestor| ancestor.is::<SVGSVGElement>())
        {
            return;
        };

        // Don't use this node if it already exists within the same `<svg>` element.
        if referenced_node
            .inclusive_ancestors_unrooted(cx.no_gc(), ShadowIncluding::No)
            .any(|ancestor| *ancestor == self.upcast())
        {
            return;
        };

        let cloned_node = Node::clone(
            cx,
            referenced_node,
            None,
            CloneChildrenFlag::CloneChildren,
            None,
        );
        let _ = root_node.AppendChild(cx, &cloned_node);
    }

    /// Aegis patch 20. Without a kept picture there is nothing to renew.
    pub(crate) fn contents_changed(&self, no_gc: &NoGC) {
        if self.cached_serialized_data_url.borrow().is_some() {
            self.invalidate_cached_serialized_subtree_and_rasterization_result(no_gc);
        }
    }

    fn invalidate_cached_serialized_subtree_and_rasterization_result(&self, no_gc: &NoGC) {
        self.owner_window()
            .image_cache()
            .evict_rasterized_image(&self.uuid);
        self.forget_cached_url();
        *self.next_picture.borrow_mut() = None;
        self.upcast::<Node>().dirty(no_gc, NodeDamage::Other);
    }

    /// Aegis patch 24: this was a part of the function above.
    fn forget_cached_url(&self) {
        let owner_window = self.owner_window();
        if let Some(Ok(url)) = &*self.cached_serialized_data_url.borrow() {
            owner_window.layout_mut().remove_cached_image(url);
            owner_window.image_cache().evict_completed_image(
                url,
                owner_window.origin().immutable(),
                &None,
            );
        }

        *self.cached_serialized_data_url.borrow_mut() = None;
    }

    /// <https://www.w3.org/TR/SVG11/coords.html#ViewBoxAttribute>
    pub fn ratio_from_view_box(&self, view_box: Option<&DOMString>) -> Option<f32> {
        let view_box = view_box?;

        let view_box_str = view_box.str();
        let mut iter = view_box_str
            .split(|c| char_is_whitespace(c) || c == ',')
            .filter(|part| !part.is_empty());
        let _min_x = iter.next().and_then(|string| parse_double(string).ok())?;
        let _min_y = iter.next().and_then(|string| parse_double(string).ok())?;

        let width = iter.next().and_then(|string| parse_double(string).ok())?;
        if width == 0f64 {
            return None;
        }
        let height = iter.next().and_then(|string| parse_double(string).ok())?;
        if height == 0f64 {
            return None;
        }
        if width < 0f64 || height < 0f64 {
            Console::error_to_console(
                &self.global(),
                "ViewBox does not have valid dimension".into(),
            );
            return None;
        }

        if iter.next().is_none() {
            Some(width as f32 / height as f32)
        } else {
            None
        }
    }
}

impl<'dom> LayoutDom<'dom, SVGSVGElement> {
    pub(crate) fn data(self) -> SVGElementData<'dom> {
        let svg_id = self.unsafe_get().uuid;
        let element = self.upcast::<Element>();
        let width = element.get_attr_for_layout(&ns!(), &local_name!("width"));
        let height = element.get_attr_for_layout(&ns!(), &local_name!("height"));
        let view_box_ratio = self.unsafe_get().viewbox_ratio.get();
        SVGElementData {
            source: self
                .unsafe_get()
                .cached_serialized_data_url
                .borrow()
                .clone(),
            width,
            height,
            view_box_ratio,
            svg_id,
        }
    }
}

impl VirtualMethods for SVGSVGElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<SVGGraphicsElement>() as &dyn VirtualMethods)
    }

    fn attribute_mutated(
        &self,
        cx: &mut js::context::JSContext,
        attr: AttrRef<'_>,
        mutation: AttributeMutation,
    ) {
        self.super_type()
            .unwrap()
            .attribute_mutated(cx, attr, mutation);

        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
    }

    fn attribute_affects_presentational_hints(&self, attr: AttrRef<'_>) -> bool {
        match attr.local_name() {
            &local_name!("width") | &local_name!("height") => true,
            _ => self
                .super_type()
                .unwrap()
                .attribute_affects_presentational_hints(attr),
        }
    }

    fn parse_plain_attribute(&self, name: &LocalName, value: DOMString) -> AttrValue {
        match *name {
            local_name!("width") | local_name!("height") => {
                let value = &value.str();
                let parser = &mut Parser::new(value);
                let doc = self.owner_document();
                let url = doc.url().into_url().into();
                let context = ParserContext::new(
                    Origin::Author,
                    &url,
                    None,
                    ParsingMode::ALLOW_UNITLESS_LENGTH,
                    doc.quirks_mode(),
                    /* namespaces = */ Default::default(),
                    None,
                    None,
                    /* attr_taint = */ Default::default(),
                );
                let val = LengthPercentage::parse_quirky(
                    &context,
                    parser,
                    style::values::specified::AllowQuirks::Always,
                );
                AttrValue::LengthPercentage(value.to_string(), val.ok())
            },

            local_name!("viewBox") => {
                let viewbox_ratio = self.ratio_from_view_box(Some(&value));
                self.viewbox_ratio.set(viewbox_ratio);
                self.super_type()
                    .unwrap()
                    .parse_plain_attribute(name, value)
            },
            _ => self
                .super_type()
                .unwrap()
                .parse_plain_attribute(name, value),
        }
    }

    fn children_changed(&self, cx: &mut JSContext, mutation: &ChildrenMutation) {
        if let Some(super_type) = self.super_type() {
            super_type.children_changed(cx, mutation);
        }

        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
    }

    fn unbind_from_tree(&self, cx: &mut js::context::JSContext, context: &UnbindContext<'_>) {
        if let Some(s) = self.super_type() {
            s.unbind_from_tree(cx, context);
        }

        self.invalidate_cached_serialized_subtree_and_rasterization_result(cx.no_gc());
    }
}
