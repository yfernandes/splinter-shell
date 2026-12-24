//! Helpers over `BaseDocument`: names, node ids as JS numbers, rects and text inputs.

use blitz_dom::{
    BaseDocument, LocalName, NodeId, QualName,
    node::{NodeData, TextInputData},
    ns,
};

/// The tag of the detached element that stands in for a `DocumentFragment`. Svelte uses
/// fragments as offscreen holders and walks them like any parent, so a real (detached)
/// Rust node answers `getParent`/`getFirstChild`/... with no JS-side bookkeeping.
pub(super) const FRAGMENT_TAG: &str = "blitz-fragment";

/// Element names live in the HTML namespace.
pub(crate) fn qual(name: &str) -> QualName {
    QualName::new(None, ns!(html), LocalName::from(name))
}

/// Attribute names live in the null namespace. Using `ns!(html)` here makes `class`
/// invisible to selector matching: the element gets no classes and no error is raised.
pub(crate) fn attr_qual(name: &str) -> QualName {
    QualName::new(None, ns!(), LocalName::from(name))
}

/// A node's border box in surface coordinates with CSS transforms applied, like the DOM's
/// `getBoundingClientRect()`. Blitz's `get_client_bounding_rect` leaves transforms out.
pub fn transformed_rect(doc: &BaseDocument, id: NodeId) -> Option<kurbo::Rect> {
    let to_rect =
        |r: blitz_dom::BoundingRect| kurbo::Rect::from_origin_size((r.x, r.y), (r.width, r.height));
    apply_transforms(doc, id, to_rect(doc.get_client_bounding_rect(id)?))
}

/// Move `rect`, laid out inside the node, to where the CSS transforms on the node and its
/// ancestors put it.
fn apply_transforms(doc: &BaseDocument, id: NodeId, rect: kurbo::Rect) -> Option<kurbo::Rect> {
    Some(transforms(doc, id)?.transform_rect_bbox(rect))
}

/// The CSS transforms on the node and its ancestors, as a map from where layout put things inside
/// the node to where they are in the surface.
pub fn transforms(doc: &BaseDocument, id: NodeId) -> Option<kurbo::Affine> {
    let scale = doc.viewport().scale_f64();
    let mut total = kurbo::Affine::IDENTITY;
    let mut current = Some(id);
    while let Some(id) = current {
        let node = doc.get_node(id)?;
        if let Some(transform) = node.transform().as_deref()
            && let Some(own) = doc.get_client_bounding_rect(id)
        {
            // Blitz stores the transform in device pixels, relative to the node's own box.
            let origin = kurbo::Vec2::new(own.x, own.y);
            let local =
                kurbo::Affine::scale(1.0 / scale) * *transform * kurbo::Affine::scale(scale);
            total = kurbo::Affine::translate(origin)
                * local
                * kurbo::Affine::translate(-origin)
                * total;
        }
        current = node.parent;
    }
    Some(total)
}

/// A `NodeId` as a JS number. `NodeId` packs a 32-bit slot index and a 32-bit version,
/// and a double holds integers exactly up to 2^53, which leaves 21 bits of version: a
/// slot can be reused about two million times before its ids stop fitting. Past that
/// this panics rather than hand JS an id that rounds onto another node.
pub(super) fn js_id(id: NodeId) -> f64 {
    let raw = id.as_u64();
    assert!(raw < 1 << 53, "{id} no longer fits a JS number exactly");
    raw as f64
}

pub(super) fn rust_id(id: f64) -> NodeId {
    NodeId::from_u64(id as u64)
}

/// Resolve a JS id to a live node. Stale ids (their slot was reused) and garbage fail
/// here instead of panicking inside blitz, which indexes its node storage directly.
pub(super) fn live(doc: &BaseDocument, id: f64) -> Result<NodeId, String> {
    let id = rust_id(id);
    doc.get_node(id)
        .map(|_| id)
        .ok_or_else(|| format!("no live node with id {id}"))
}

/// Write an input's `value`. If that changes its text, put the caret at the end and scroll to
/// it, as browsers do. Blitz leaves the caret at its old offset and the old scroll position.
pub(super) fn set_input_value(doc: &mut BaseDocument, id: NodeId, value: &str) {
    let text = |doc: &BaseDocument| Some(text_input(doc, id)?.editor.raw_text().to_owned());
    let before = text(doc);
    // Writing back the live text, preedit included, is no change. Blitz compares with the text
    // without the preedit, so it would end the composition.
    if before.as_deref() == Some(value) && is_composing(doc, id) {
        return;
    }
    doc.mutate().set_attribute(id, attr_qual("value"), value);
    // No text means no editor yet: the first layout makes one from the attribute.
    if before.is_none() || before == text(doc) {
        return;
    }
    doc.with_text_input(id, |mut driver| driver.move_to_text_end());
    scroll_to_caret(doc, id);
}

pub(super) fn text_input(doc: &BaseDocument, id: NodeId) -> Option<&TextInputData> {
    doc.get_node(id)?.element_data()?.text_input_data()
}

pub(super) fn is_composing(doc: &BaseDocument, id: NodeId) -> bool {
    text_input(doc, id).is_some_and(|input| input.editor.is_composing())
}

/// Scroll a text input so its caret shows. Blitz does this after the events it handles, but not
/// after edits the host makes itself.
pub(super) fn scroll_to_caret(doc: &mut BaseDocument, id: NodeId) {
    let Some(node) = doc.get_node_mut(id) else {
        return;
    };
    let layout = *node.final_layout();
    let (width, height) = (layout.content_box_width(), layout.content_box_height());
    if let Some(input) = node
        .element_data_mut()
        .and_then(|el| el.text_input_data_mut())
    {
        input.clamp_scroll_offset(width, height);
    }
}

/// The box around the text being edited, in whole surface pixels `(x, y, width, height)`. Blitz
/// only reports the whole field, and only on focus. This follows `draw_text_input_text` in
/// blitz-paint.
pub(super) fn caret_area(
    doc: &BaseDocument,
    id: NodeId,
    input: &TextInputData,
) -> Option<(i32, i32, i32, i32)> {
    let node = doc.get_node(id)?;
    let layout = node.final_layout();
    let field = doc.get_client_bounding_rect(id)?;
    let content = kurbo::Rect::from_origin_size(
        (
            field.x + f64::from(layout.border.left + layout.padding.left),
            field.y + f64::from(layout.border.top + layout.padding.top),
        ),
        (
            f64::from(layout.content_box_width()),
            f64::from(layout.content_box_height()),
        ),
    );
    let scroll = f64::from(input.scroll_offset);
    let (scroll_x, scroll_y) = match input.is_multiline {
        true => (0.0, scroll),
        false => (scroll, 0.0),
    };
    let scale = f64::from(input.editor.get_scale());
    let caret = input.editor.ime_cursor_area();
    let caret = kurbo::Rect::new(caret.x0, caret.y0, caret.x1, caret.y1)
        .scale_from_origin(1.0 / scale)
        + kurbo::Vec2::new(
            content.x0 - scroll_x,
            content.y0 - scroll_y + node.text_input_v_centering_offset(),
        );
    // A long preedit reaches past the field, and an unusually tall line above and below it.
    let clamp = |x: f64, y: f64| {
        kurbo::Point::new(
            x.clamp(content.x0, content.x1.max(content.x0)),
            y.clamp(content.y0, content.y1.max(content.y0)),
        )
    };
    let visible = kurbo::Rect::from_points(clamp(caret.x0, caret.y0), clamp(caret.x1, caret.y1));
    let area = apply_transforms(doc, id, visible)?.expand();
    Some((
        area.x0 as i32,
        area.y0 as i32,
        area.width() as i32,
        area.height() as i32,
    ))
}

pub(super) fn node_type(doc: &BaseDocument, id: NodeId) -> &'static str {
    match &doc.get_node(id).map(|n| &n.data) {
        Some(NodeData::Text(_)) => "text",
        Some(NodeData::Comment { .. }) => "comment",
        Some(NodeData::Element(el)) if &*el.name.local == FRAGMENT_TAG => "fragment",
        _ => "element",
    }
}
